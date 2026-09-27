use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use rand::Rng;
use sha2::{Digest, Sha256};

pub const SALT_ROUNDS: u32 = 10;

/// bcrypt hash compared against when an email is unknown, so failed logins take
/// the same time whether or not the account exists.
const DUMMY_HASH: &str = "$2b$10$abcdefghijklmnopqrstuuABCDEFGHIJKLMNOPQRSTUVWXYZabcde";

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

/// base64 of random bytes with non word characters stripped, the token format
/// immich uses for sessions and api keys.
pub fn random_token() -> String {
    STANDARD.encode(random_bytes::<32>()).chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
}

pub fn random_url_safe() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes::<32>())
}

pub fn sha256(value: impl AsRef<[u8]>) -> Vec<u8> {
    Sha256::digest(value).to_vec()
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}

pub fn hash_secret(secret: &str) -> Result<String, bcrypt::BcryptError> {
    bcrypt::hash(secret, SALT_ROUNDS)
}

pub fn verify_secret(secret: &str, hash: Option<&str>) -> bool {
    match hash {
        Some(hash) => bcrypt::verify(secret, hash).unwrap_or(false),
        None => false,
    }
}

/// runs bcrypt even without a stored hash to keep response times constant.
pub fn verify_login(secret: &str, hash: Option<&str>) -> bool {
    let matched = bcrypt::verify(secret, hash.unwrap_or(DUMMY_HASH)).unwrap_or(false);
    matched && hash.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_word_characters() {
        // 32 bytes are 43 base64 characters, minus any `+` and `/` gallery strips too.
        let token = random_token();
        assert!(!token.is_empty() && token.len() <= 43);
        assert!(token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }

    #[test]
    fn pkce_matches_rfc_example() {
        // rfc 7636 appendix b.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn verifies_bcrypt_hashes() {
        let hash = bcrypt::hash("password", 4).unwrap();
        assert!(verify_secret("password", Some(&hash)));
        assert!(!verify_secret("nope", Some(&hash)));
        assert!(!verify_login("password", None));
    }
}
