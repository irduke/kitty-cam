//! Notifications on the phones that asked for them, sent as Web Push.

mod delivery;
mod subscription;
mod vapid;

use std::{path::Path, sync::Arc};

use futures_util::future::join_all;
use serde_json::json;
use tokio::task::spawn_blocking;
use url::Url;

pub(crate) use self::subscription::Subscription;
use self::{delivery::Failure, vapid::Signer};
use crate::access::Access;

const LONGEST_TITLE: usize = 60;
const LONGEST_BODY: usize = 200;
/// Marks a message that the phone shows by itself (Declarative Web Push).
const DECLARATIVE: u16 = 8030;

/// What a phone shows. A tap on it always opens this app.
#[derive(Debug)]
pub struct Notification {
    title: String,
    body: String,
    is_silent: bool,
}

impl Notification {
    /// Returns why this text cannot be shown, if so.
    pub fn new(title: &str, body: &str, is_silent: bool) -> Result<Self, String> {
        if title.trim().is_empty() || title.chars().count() > LONGEST_TITLE {
            return Err(format!("The title needs 1 to {LONGEST_TITLE} characters."));
        }
        if body.chars().count() > LONGEST_BODY {
            return Err(format!(
                "The text can have at most {LONGEST_BODY} characters."
            ));
        }
        if title.chars().chain(body.chars()).any(char::is_control) {
            return Err("Line breaks and other control characters cannot be shown.".into());
        }
        Ok(Self {
            title: title.to_owned(),
            body: body.to_owned(),
            is_silent,
        })
    }

    fn message(&self, app: &Url) -> Vec<u8> {
        let message = json!({
            "web_push": DECLARATIVE,
            "notification": {
                "title": self.title,
                "body": self.body,
                "navigate": app.as_str(),
                "silent": self.is_silent,
            },
        });
        message.to_string().into_bytes()
    }
}

/// What became of a notification on its way to one phone.
#[derive(Debug, PartialEq, Eq)]
pub struct Delivery {
    pub phone: String,
    /// Whether a push service took the message, on any of the phone's subscriptions, or why none did.
    /// Taking it does not mean that it arrived.
    pub result: Result<(), String>,
}

/// Sends notifications. Clones refer to the same phones and the same key.
#[derive(Clone)]
pub struct Notifier {
    access: Access,
    signer: Arc<Signer>,
}

impl Notifier {
    /// Loads the key that phones know this Pi by from `data_dir`, or makes it.
    pub fn open(data_dir: &Path, access: Access) -> Self {
        let signer = Signer::open(data_dir).expect("the key is usable");
        let signer = Arc::new(signer);
        Self { access, signer }
    }

    /// The key that a phone needs to subscribe.
    pub fn public_key(&self) -> String {
        self.signer.public_key()
    }

    /// Sends to every phone that asked for notifications, all at once.
    pub async fn send(&self, notification: &Notification) -> Vec<Delivery> {
        let access = self.access.clone();
        let phones = spawn_blocking(move || access.subscribers()).await;
        let message = notification.message(self.access.origin());
        let sends = phones.unwrap_or_default().into_iter();
        let sends =
            sends.map(|(phone, subscriptions)| self.send_to(phone, subscriptions, &message));
        let (deliveries, gone): (Vec<_>, Vec<_>) = join_all(sends).await.into_iter().unzip();
        self.forget(gone.concat()).await;
        deliveries
    }

    /// Also returns the subscriptions that no longer exist.
    async fn send_to(
        &self,
        phone: String,
        subscriptions: Vec<Subscription>,
        message: &[u8],
    ) -> (Delivery, Vec<Subscription>) {
        let sends = subscriptions.iter().map(|subscription| {
            let (app, date) = (self.access.origin(), self.access.now().date);
            delivery::deliver(subscription, message, app, &self.signer, date)
        });
        let outcomes = join_all(sends).await;
        let mut result = Err(String::new());
        let mut gone = vec![];
        for (subscription, outcome) in subscriptions.into_iter().zip(outcomes) {
            let Err(failure) = outcome else {
                result = Ok(());
                continue;
            };
            if let Failure::Gone(_) = failure {
                gone.push(subscription);
            }
            let (Failure::Gone(reason) | Failure::Other(reason)) = failure;
            eprintln!("A notification did not reach {phone:?}: {reason}");
            result = result.map_err(|_| reason);
        }
        (Delivery { phone, result }, gone)
    }

    async fn forget(&self, gone: Vec<Subscription>) {
        let access = self.access.clone();
        if let Ok(Err(error)) = spawn_blocking(move || access.forget(&gone)).await {
            eprintln!("The paired phones could not be saved: {error}");
        }
    }
}
