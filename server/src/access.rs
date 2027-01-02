//! Who may watch: paired phones, their logins, and the codes that pair new ones.

mod pairing_code;
mod pending_logins;
mod phone;
mod phone_file;
mod secret;
mod visitor_log;

use std::{
    io::{self, ErrorKind},
    ops::AddAssign,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use url::Url;
use webauthn_rs::{
    Webauthn, WebauthnBuilder,
    prelude::{
        CreationChallengeResponse, DiscoverableAuthentication, PublicKeyCredential,
        RegisterPublicKeyCredential, RequestChallengeResponse, WebauthnError,
    },
};
use webauthn_rs_proto::ResidentKeyRequirement;

pub use self::{RevokeError::NoSuchPhone, phone::SESSION_LIFETIME, visitor_log::Log};
use self::{
    pairing_code::{Attempt, PairingCode},
    pending_logins::PendingLogins,
    phone::{Phone, usable_name},
    phone_file::PhoneFile,
    secret::SecretHash,
    visitor_log::VisitorLog,
};
use crate::{notifications::Subscription, pass::Pass, source::Source};

const SERVICE_NAME: &str = "kitty-cam";

/// Tells the time. Tests use one they control.
pub type Clock = Arc<dyn Fn() -> Moment + Send + Sync>;

/// The time, told in two ways.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// For what must still be right after a restart. It can jump when the clock is set, which
    /// happens after every start of a server whose clock has no battery.
    pub date: SystemTime,
    /// For everything else. It never jumps.
    pub elapsed: Instant,
}

impl Moment {
    pub fn now() -> Self {
        Self {
            date: SystemTime::now(),
            elapsed: Instant::now(),
        }
    }
}

impl AddAssign<Duration> for Moment {
    fn add_assign(&mut self, time: Duration) {
        self.date += time;
        self.elapsed += time;
    }
}

/// Why revoking a phone did not succeed.
#[derive(Debug, PartialEq, Eq)]
pub enum RevokeError {
    /// No phone has this name.
    NoSuchPhone,
    /// The phone is locked out, but will be back after a restart unless revoking it again works.
    NotSaved(ErrorKind),
}

#[derive(Debug)]
pub(crate) enum SubscribeError {
    /// No phone has this pass.
    NoSuchPhone,
    /// This phone changed its subscription too often of late.
    TooOften,
    NotSaved(io::Error),
}

#[derive(Debug)]
pub enum PairingError {
    /// The code or the passkey was not accepted.
    Refused,
    UnusableName,
    NameTaken,
    NotSaved(io::Error),
}

#[derive(Debug)]
pub enum LoginError {
    /// The attempt is unknown, expired or already finished.
    Expired,
    /// The passkey was not accepted.
    Refused,
    NotSaved(io::Error),
}

impl From<WebauthnError> for PairingError {
    fn from(_: WebauthnError) -> Self {
        Self::Refused
    }
}

impl From<WebauthnError> for LoginError {
    fn from(_: WebauthnError) -> Self {
        Self::Refused
    }
}

/// Decides who may watch. Clones refer to the same phones.
#[derive(Clone)]
pub struct Access {
    origin: Url,
    webauthn: Arc<Webauthn>,
    clock: Clock,
    visitors: Arc<VisitorLog>,
    state: Arc<Mutex<State>>,
}

struct State {
    file: PhoneFile,
    phones: Vec<Phone>,
    /// The names of revoked phones that are still in the file.
    revoked: Vec<String>,
    code: Option<PairingCode>,
    logins: PendingLogins<DiscoverableAuthentication>,
}

impl Access {
    /// Loads the paired phones from `data_dir`, which is created if needed.
    /// `origin` is the address that phones open, and passkeys only work there.
    pub fn open(data_dir: &Path, origin: &Url, clock: Clock) -> io::Result<Self> {
        let webauthn = webauthn_for(origin).ok_or_else(|| {
            let message = format!("Passkeys need an address with a domain name, unlike {origin}");
            io::Error::new(ErrorKind::InvalidInput, message)
        })?;
        let file = PhoneFile::in_directory(data_dir)?;
        let state = State {
            phones: file.load()?,
            file,
            revoked: vec![],
            code: None,
            logins: PendingLogins::new(),
        };
        Ok(Self {
            origin: origin.clone(),
            webauthn: Arc::new(webauthn),
            clock,
            visitors: Arc::default(),
            state: Arc::new(Mutex::new(state)),
        })
    }

    /// Tells `log` who got in and who was refused, instead of the error output.
    #[must_use]
    pub fn logging_to(mut self, log: Log) -> Self {
        self.visitors = Arc::new(VisitorLog::new(log));
        self
    }

    /// The address that phones open.
    pub fn origin(&self) -> &Url {
        &self.origin
    }

    /// Tells the log `what` the phone with this pass did.
    pub(crate) fn tell(&self, pass: &Pass, what: &str) {
        let state = self.state();
        let phone = state.phones.iter().find(|phone| phone.holds(pass));
        // It may have been revoked a moment ago.
        let name = phone.map_or("a revoked phone", |phone| phone.name.as_str());
        self.visitors.did(name, what);
    }

    /// Makes a code that pairs one phone within 10 minutes. Any earlier code stops working.
    pub fn new_pairing_code(&self) -> String {
        let (typed, code) = PairingCode::new(self.now().elapsed);
        self.state().code = Some(code);
        typed
    }

    /// The names of the paired phones, in the order they were paired.
    pub fn phones(&self) -> Vec<String> {
        let state = self.state();
        state
            .phones
            .iter()
            .map(|phone| phone.name.clone())
            .collect()
    }

    /// Whether anyone could be on their way in: a phone is paired, or a pairing code is live.
    pub fn expects_visitors(&self) -> bool {
        let state = self.state();
        let is_pairing = state
            .code
            .as_ref()
            .is_some_and(|code| code.is_live(self.now().elapsed));
        is_pairing || !state.phones.is_empty()
    }

    /// Forgets a phone, ends its logins and cuts its live video, even if that cannot be saved.
    pub fn revoke(&self, name: &str) -> Result<(), RevokeError> {
        let mut state = self.state();
        if let Some(index) = state.phones.iter().position(|phone| phone.name == name) {
            let phone = state.phones.remove(index);
            state.revoked.push(phone.name.clone());
            phone.lock_out();
        } else if !state.revoked.iter().any(|revoked| revoked == name) {
            return Err(NoSuchPhone);
        }
        let phones = state.phones.clone();
        let saved = state.replace_phones(phones);
        saved.map_err(|error| RevokeError::NotSaved(error.kind()))
    }

    /// Returns the options for making a passkey. The code stays usable until pairing finishes.
    pub fn start_pairing(
        &self,
        code: &str,
        name: &str,
        source: Source,
    ) -> Result<CreationChallengeResponse, PairingError> {
        let options = self.pairing_options(code, name);
        self.log_refused_pairing(options.as_ref().err(), source);
        options
    }

    fn pairing_options(
        &self,
        code: &str,
        name: &str,
    ) -> Result<CreationChallengeResponse, PairingError> {
        let mut state = self.state();
        let is_taken = state.phones.iter().any(|phone| phone.name == name.trim());
        let code = state.valid_code(code, self.now().elapsed)?;
        let name = usable_name(name).ok_or(PairingError::UnusableName)?;
        if is_taken {
            return Err(PairingError::NameTaken);
        }
        let (mut options, registration) =
            self.webauthn
                .start_passkey_registration(code.user_id, &name, &name, None)?;
        // Login finds the passkey without asking who it is for, which only these allow.
        if let Some(selection) = &mut options.public_key.authenticator_selection {
            selection.resident_key = Some(ResidentKeyRequirement::Required);
            selection.require_resident_key = true;
        }
        code.attempt = Some(Attempt { name, registration });
        Ok(options)
    }

    /// Pairs the phone, uses up the code, and returns a session token.
    pub fn finish_pairing(
        &self,
        code: &str,
        passkey: &RegisterPublicKeyCredential,
        source: Source,
    ) -> Result<String, PairingError> {
        let paired = self.pair(code, passkey);
        self.log_refused_pairing(paired.as_ref().err(), source);
        let (name, session) = paired?;
        self.visitors.let_in(&name, "was paired", source);
        Ok(session)
    }

    fn log_refused_pairing(&self, error: Option<&PairingError>, source: Source) {
        // Whoever gets any other error had the right code.
        if let Some(PairingError::Refused) = error {
            self.visitors.refused("to pair a phone", source);
        }
    }

    /// Returns the name of the phone and a session token.
    fn pair(
        &self,
        code: &str,
        passkey: &RegisterPublicKeyCredential,
    ) -> Result<(String, String), PairingError> {
        let mut state = self.state();
        let mut phones = state.phones.clone();
        let code = state.valid_code(code, self.now().elapsed)?;
        let attempt = code.attempt.take().ok_or(PairingError::Refused)?;
        let passkey = self
            .webauthn
            .finish_passkey_registration(passkey, &attempt.registration)?;

        let name = attempt.name.clone();
        let mut phone = Phone::new(attempt.name, code.user_id, passkey);
        let session = phone.log_in(self.now().date);
        phones.push(phone);
        state
            .replace_phones(phones)
            .map_err(PairingError::NotSaved)?;
        state.code = None;
        Ok((name, session))
    }

    /// Returns an id for this attempt, and the options for using a passkey.
    pub fn start_login(
        &self,
        source: Source,
    ) -> Result<(String, RequestChallengeResponse), LoginError> {
        let (options, challenge) = self.webauthn.start_discoverable_authentication()?;
        let id = self
            .state()
            .logins
            .add(challenge, source, self.now().elapsed);
        Ok((id, options))
    }

    /// Returns a session token.
    pub fn finish_login(
        &self,
        id: &str,
        passkey: &PublicKeyCredential,
        source: Source,
    ) -> Result<String, LoginError> {
        let logged_in = self.log_in(id, passkey);
        match &logged_in {
            Ok((name, _)) => self.visitors.let_in(name, "logged in", source),
            Err(LoginError::Expired) => self
                .visitors
                .refused("a login that was unknown or too late", source),
            Err(LoginError::Refused) => self.visitors.refused("a login", source),
            Err(LoginError::NotSaved(_)) => {}
        }
        logged_in.map(|(_, session)| session)
    }

    /// Returns the name of the phone and a session token.
    fn log_in(
        &self,
        id: &str,
        passkey: &PublicKeyCredential,
    ) -> Result<(String, String), LoginError> {
        let mut state = self.state();
        let challenge = state.logins.take(id, self.now().elapsed);
        let challenge = challenge.ok_or(LoginError::Expired)?;
        let (user_id, _) = self
            .webauthn
            .identify_discoverable_authentication(passkey)?;

        let mut phones = state.phones.clone();
        let phone = phones.iter_mut().find(|phone| phone.user_id == user_id);
        let phone = phone.ok_or(LoginError::Refused)?;
        let result = self.webauthn.finish_discoverable_authentication_v2(
            passkey,
            challenge,
            &phone.passkey,
        )?;
        phone.passkey.update_credential(&result);
        let name = phone.name.clone();
        let session = phone.log_in(self.now().date);
        state.replace_phones(phones).map_err(LoginError::NotSaved)?;
        Ok((name, session))
    }

    /// The pass of the phone that this session token was given to, for as long as the session
    /// lasts.
    pub fn pass(&self, session: &str) -> Option<Pass> {
        let token = SecretHash::of(session)?;
        let now = self.now().date;
        let state = self.state();
        state
            .phones
            .iter()
            .find_map(|phone| phone.pass(&token, now))
    }

    /// Sends notifications for the phone with this pass to `subscription`, and no longer to any
    /// other phone.
    pub(crate) fn subscribe(
        &self,
        pass: &Pass,
        subscription: Subscription,
    ) -> Result<(), SubscribeError> {
        let mut state = self.state();
        let index = state.phones.iter().position(|phone| phone.holds(pass));
        let index = index.ok_or(SubscribeError::NoSuchPhone)?;
        let phone = &mut state.phones[index];
        if phone.subscriptions.contains(&subscription) {
            return Ok(());
        }
        // Each change is written to the SD card, while others wait to log in.
        let allowed = phone.changes.try_take();
        allowed.map_err(|_| SubscribeError::TooOften)?;
        let saved = state.change_subscriptions(|phones| {
            for (other, phone) in phones.iter_mut().enumerate() {
                if other != index {
                    let endpoint = &subscription.endpoint;
                    phone.subscriptions.retain(|old| old.endpoint != *endpoint);
                }
            }
            phones[index].subscribe(subscription);
        });
        saved.map_err(SubscribeError::NotSaved)
    }

    pub(crate) fn unsubscribe(&self, pass: &Pass, endpoint: &str) -> io::Result<()> {
        self.state().change_subscriptions(|phones| {
            for phone in phones.iter_mut().filter(|phone| phone.holds(pass)) {
                phone.subscriptions.retain(|old| old.endpoint != endpoint);
            }
        })
    }

    /// Removes subscriptions that a push service says are gone.
    pub(crate) fn forget(&self, gone: &[Subscription]) -> io::Result<()> {
        self.state().change_subscriptions(|phones| {
            for phone in phones {
                phone.subscriptions.retain(|old| !gone.contains(old));
            }
        })
    }

    /// The name and subscriptions of each phone that has any.
    pub(crate) fn subscribers(&self) -> Vec<(String, Vec<Subscription>)> {
        let state = self.state();
        let phones = state.phones.iter();
        phones
            .filter(|phone| !phone.subscriptions.is_empty())
            .map(|phone| (phone.name.clone(), phone.subscriptions.clone()))
            .collect()
    }

    pub(crate) fn now(&self) -> Moment {
        (self.clock)()
    }

    /// Every change to the state is made in one step, so it is sound even after a panic.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn valid_code(&mut self, typed: &str, now: Instant) -> Result<&mut PairingCode, PairingError> {
        self.code
            .as_mut()
            .filter(|code| code.accepts(typed, now))
            .ok_or(PairingError::Refused)
    }

    /// Only saves if a subscription changed, because the app sends its own each time it opens,
    /// and SD cards wear out.
    fn change_subscriptions(&mut self, change: impl FnOnce(&mut [Phone])) -> io::Result<()> {
        let mut phones = self.phones.clone();
        change(&mut phones);
        let before = self.phones.iter().map(|phone| &phone.subscriptions);
        if before.eq(phones.iter().map(|phone| &phone.subscriptions)) {
            return Ok(());
        }
        self.replace_phones(phones)
    }

    /// Changes nothing if the phones cannot be saved.
    fn replace_phones(&mut self, phones: Vec<Phone>) -> io::Result<()> {
        self.file.save(&phones)?;
        self.phones = phones;
        self.revoked.clear();
        Ok(())
    }
}

fn webauthn_for(origin: &Url) -> Option<Webauthn> {
    WebauthnBuilder::new(origin.domain()?, origin)
        .and_then(|builder| builder.rp_name(SERVICE_NAME).build())
        .ok()
}
