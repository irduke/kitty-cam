//! Random secrets, handed out once and remembered only as hashes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const BITS: usize = 128;
/// Every secret is written in hexadecimal digits.
const LENGTH: usize = BITS / 4;

/// Comparing takes the same time however much is equal.
#[derive(Clone, Serialize, Deserialize)]
pub struct SecretHash([u8; 32]);

impl SecretHash {
    /// Returns nothing if this cannot be a secret, without spending time on it.
    pub fn of(secret: &str) -> Option<Self> {
        (secret.len() == LENGTH).then(|| Self(Sha256::digest(secret).into()))
    }
}

impl PartialEq for SecretHash {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

/// Makes a secret with 128 random bits, and the hash to remember it by.
pub fn new_secret() -> (String, SecretHash) {
    let mut bits = [0; BITS / 8];
    getrandom::fill(&mut bits).expect("the operating system provides random numbers");
    let secret = format!("{:0LENGTH$x}", u128::from_ne_bytes(bits));
    let hash = SecretHash(Sha256::digest(&secret).into());
    (secret, hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_matches_only_its_own_secret() {
        let (secret, hash) = new_secret();
        let (other, _) = new_secret();
        assert!(SecretHash::of(&secret) == Some(hash.clone()));
        assert!(SecretHash::of(&other) != Some(hash));
    }

    #[test]
    fn anything_that_is_not_as_long_as_a_secret_is_not_even_hashed() {
        let (secret, _) = new_secret();
        for wrong in [
            "",
            &secret[1..],
            &format!("{secret} "),
            &secret.repeat(1000),
        ] {
            assert!(SecretHash::of(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn every_secret_has_all_its_digits() {
        for _ in 0..100 {
            assert_eq!(new_secret().0.len(), LENGTH);
        }
    }
}
