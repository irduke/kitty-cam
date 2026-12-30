//! Says to a push service who sends a message (VAPID, RFC 8292).

use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    error::Unspecified,
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use base64ct::{Base64UrlUnpadded, Encoding};
use serde_json::json;
use url::Url;

use crate::private_files::PrivateFiles;

const KEY_FILE: &str = "notifications.key";
/// Apple takes tokens that last at most a day, and asks not to make new ones more than hourly.
const LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
const REUSED_FOR: Duration = Duration::from_secs(6 * 60 * 60);

/// Holds the key that phones know this server by.
pub struct Signer {
    key: EcdsaKeyPair,
    /// One for each push service.
    tokens: Mutex<HashMap<String, Token>>,
}

struct Token {
    signed: String,
    made_at: SystemTime,
}

impl Token {
    /// Not once the clock was set back, or so far forward that the token may have expired.
    fn is_reusable(&self, now: SystemTime) -> bool {
        let age = now.duration_since(self.made_at);
        age.is_ok_and(|age| age < REUSED_FOR)
    }
}

impl Signer {
    /// Loads the key from `data_dir`, or makes it. A key that cannot be used stays as it is.
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        Self::load(data_dir).map_err(|error| format!("{KEY_FILE} cannot be used: {error}"))
    }

    fn load(data_dir: &Path) -> io::Result<Self> {
        let files = PrivateFiles::in_directory(data_dir)?;
        let saved = match files.read(KEY_FILE)? {
            Some(saved) => saved,
            None => {
                let made = new_key().map_err(io::Error::other)?;
                files.write(KEY_FILE, &made)?;
                made
            }
        };
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &saved);
        let key = key.map_err(io::Error::other)?;
        Ok(Self {
            key,
            tokens: Mutex::default(),
        })
    }

    pub fn public_key(&self) -> String {
        Base64UrlUnpadded::encode_string(self.key.public_key().as_ref())
    }

    /// The `Authorization` header for a message to `endpoint`. The push service may write to
    /// `contact` about it.
    pub fn authorization(
        &self,
        endpoint: &Url,
        contact: &Url,
        now: SystemTime,
    ) -> Result<String, Unspecified> {
        let audience = endpoint.origin().ascii_serialization();
        let mut tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        tokens.retain(|_, token| token.is_reusable(now));
        let signed = match tokens.get(&audience) {
            Some(token) => token.signed.clone(),
            None => {
                let signed = self.sign(&audience, contact, now)?;
                let token = Token {
                    signed: signed.clone(),
                    made_at: now,
                };
                tokens.insert(audience, token);
                signed
            }
        };
        Ok(format!("vapid t={signed}, k={}", self.public_key()))
    }

    /// A JSON Web Token.
    fn sign(&self, audience: &str, contact: &Url, now: SystemTime) -> Result<String, Unspecified> {
        let expiry = now.duration_since(UNIX_EPOCH).unwrap_or_default() + LIFETIME;
        let header = json!({ "typ": "JWT", "alg": "ES256" });
        let claims = json!({ "aud": audience, "exp": expiry.as_secs(), "sub": contact.as_str() });
        let encode = |part: &[u8]| Base64UrlUnpadded::encode_string(part);
        let signed = [header, claims]
            .map(|part| encode(part.to_string().as_bytes()))
            .join(".");
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes())?;
        Ok(format!("{signed}.{}", encode(signature.as_ref())))
    }
}

fn new_key() -> Result<Vec<u8>, Unspecified> {
    let algorithm = &ECDSA_P256_SHA256_FIXED_SIGNING;
    let key = EcdsaKeyPair::generate_pkcs8(algorithm, &SystemRandom::new())?;
    Ok(key.as_ref().to_vec())
}
