//! Where and how to send one browser its notifications.

use base64ct::{Base64UrlUnpadded, Encoding};
use serde::{Deserialize, Serialize};
use url::{Host, Url};
use web_push_native::{Auth, p256::PublicKey};

use crate::serving::is_this_machine;

/// Where Apple's push service takes messages for iPhones.
const APPLE: &str = ".push.apple.com";
/// The length of a point on the curve, uncompressed.
const POINT_LENGTH: usize = 65;
/// Apple's endpoints are far shorter, and each one is kept on the SD card.
const LONGEST_ENDPOINT: usize = 1024;

/// A browser's `PushSubscription`, in its JSON form.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    keys: Keys,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

impl Subscription {
    /// Whether the server that phones open at `app` can send to it.
    pub fn is_usable(&self, app: &Url) -> bool {
        self.address(app).is_some() && self.keys().is_some()
    }

    /// The endpoint, if the server may send requests there. Anything else than Apple's service could
    /// lead into the home network.
    pub fn address(&self, app: &Url) -> Option<Url> {
        let address = Url::parse(&self.endpoint).ok()?;
        let is_allowed = self.endpoint.len() <= LONGEST_ENDPOINT
            && address.username().is_empty()
            && address.password().is_none()
            && (is_apples(&address) || is_for_tests(&address, app));
        is_allowed.then_some(address)
    }

    /// What the message is encrypted with.
    pub fn keys(&self) -> Option<(PublicKey, Auth)> {
        let point = Base64UrlUnpadded::decode_vec(&self.keys.p256dh).ok()?;
        let point = (point.len() == POINT_LENGTH).then_some(point)?;
        let secret = Base64UrlUnpadded::decode_vec(&self.keys.auth).ok()?;
        let secret = Auth::try_from(secret.as_slice()).ok()?;
        Some((PublicKey::from_sec1_bytes(&point).ok()?, secret))
    }
}

fn is_apples(address: &Url) -> bool {
    let is_their_host = address.domain().is_some_and(|host| host.ends_with(APPLE));
    address.scheme() == "https" && address.port().is_none() && is_their_host
}

/// A server that only this machine can open may also send to this machine.
fn is_for_tests(address: &Url, app: &Url) -> bool {
    let is_local = |url: &Url| {
        let host: Option<Host<&str>> = url.host();
        url.scheme() == "http" && host.is_some_and(|host| is_this_machine(&host))
    };
    is_local(app) && is_local(address)
}
