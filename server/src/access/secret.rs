//! Random secrets, handed out once and remembered only as hashes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Clone, Serialize, Deserialize)]
pub struct SecretHash([u8; 32]);

impl SecretHash {
    /// Takes the same time however much of `secret` is right.
    pub fn matches(&self, secret: &str) -> bool {
        self.0.ct_eq(&Self::of(secret).0).into()
    }

    fn of(secret: &str) -> Self {
        Self(Sha256::digest(secret).into())
    }
}

/// Makes a secret with 128 random bits, and the hash to remember it by.
pub fn new_secret() -> (String, SecretHash) {
    let mut bits = [0; 16];
    getrandom::fill(&mut bits).expect("the operating system provides random numbers");
    let secret = format!("{:032x}", u128::from_ne_bytes(bits));
    let hash = SecretHash::of(&secret);
    (secret, hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_matches_only_its_own_secret() {
        let (secret, hash) = new_secret();
        let (other, _) = new_secret();
        assert!(hash.matches(&secret));
        for wrong in ["", &secret[1..], &format!("{secret} "), &other] {
            assert!(!hash.matches(wrong), "{wrong}");
        }
    }

    #[test]
    fn every_secret_has_all_its_digits() {
        for _ in 0..100 {
            assert_eq!(new_secret().0.len(), 32);
        }
    }
}
