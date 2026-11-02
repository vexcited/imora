use std::fmt::Write;

use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::crypto;

/// the custom url scheme of imora's apps, the only one a code is handed to.
pub const SCHEME: &str = "app.imora";

const TTL_SECONDS: u64 = 5 * 60;
const KEY_PREFIX: &str = "imora_app_code:";

/// what a one time code stands for, stored in redis under the hash of the code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCode {
    pub user_id: Uuid,
    pub code_challenge: String,
    pub redirect_uri: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RedeemError {
    InvalidCode,
    RedirectMismatch,
    VerifierMismatch,
}

impl RedeemError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::InvalidCode => "Invalid or expired code",
            Self::RedirectMismatch => "Redirect uri does not match",
            Self::VerifierMismatch => "Code verifier does not match",
        }
    }
}

pub fn is_app_redirect(uri: &str) -> bool {
    url::Url::parse(uri).is_ok_and(|url| url.scheme() == SCHEME)
}

/// a S256 challenge: the 43 base64url characters of a sha256 digest.
pub fn is_challenge(challenge: &str) -> bool {
    challenge.len() == 43 && challenge.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// rfc 7636: 43 to 128 unreserved characters.
fn is_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

pub fn verifies(verifier: &str, challenge: &str) -> bool {
    is_verifier(verifier) && crypto::pkce_challenge(verifier) == challenge
}

fn key(code: &str) -> String {
    crypto::sha256(code).iter().fold(KEY_PREFIX.to_owned(), |mut key, byte| {
        let _ = write!(key, "{byte:02x}");
        key
    })
}

pub async fn issue(conn: &mut impl AsyncCommands, record: &AppCode) -> redis::RedisResult<String> {
    let code = crypto::random_url_safe();
    let value = serde_json::to_string(record).expect("a code record serializes");
    let _: () = conn.set_ex(key(&code), value, TTL_SECONDS).await?;
    Ok(code)
}

/// takes the code out of redis in one `GETDEL`, so a code is redeemed once even across processes.
pub async fn take(conn: &mut impl AsyncCommands, code: &str) -> redis::RedisResult<Option<AppCode>> {
    let raw: Option<String> = conn.get_del(key(code)).await?;
    Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok()))
}

/// checks a taken code against the token request and answers its user.
pub fn redeem(record: Option<AppCode>, verifier: &str, redirect_uri: &str) -> Result<Uuid, RedeemError> {
    let record = record.ok_or(RedeemError::InvalidCode)?;
    if record.redirect_uri != redirect_uri {
        return Err(RedeemError::RedirectMismatch);
    }
    if !verifies(verifier, &record.code_challenge) {
        return Err(RedeemError::VerifierMismatch);
    }
    Ok(record.user_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    const REDIRECT: &str = "app.imora:///oauth-callback";

    fn record() -> AppCode {
        AppCode { user_id: Uuid::nil(), code_challenge: CHALLENGE.into(), redirect_uri: REDIRECT.into() }
    }

    #[test]
    fn checks_s256() {
        assert!(is_challenge(CHALLENGE));
        assert!(verifies(VERIFIER, CHALLENGE));
        assert!(!verifies(&VERIFIER.replace('d', "e"), CHALLENGE));
        assert!(!verifies(CHALLENGE, CHALLENGE));
        assert!(!is_challenge("plain"));
        assert!(!is_challenge(&format!("{}=", &CHALLENGE[..42])));
        // a verifier too short for rfc 7636 is refused even when it hashes right.
        assert!(!verifies("short", &crypto::pkce_challenge("short")));
    }

    #[test]
    fn accepts_only_the_app_scheme() {
        assert!(is_app_redirect(REDIRECT));
        assert!(is_app_redirect("APP.IMORA://callback"));
        assert!(!is_app_redirect("https://example.com/callback"));
        assert!(!is_app_redirect("app.imora.evil:///oauth-callback"));
        assert!(!is_app_redirect("javascript:alert(1)"));
        assert!(!is_app_redirect("/auth/login"));
    }

    #[test]
    fn redeems_a_code_once() {
        assert_eq!(redeem(Some(record()), VERIFIER, REDIRECT), Ok(Uuid::nil()));
        // a taken code is gone, the second redemption sees nothing.
        assert_eq!(redeem(None, VERIFIER, REDIRECT), Err(RedeemError::InvalidCode));
        assert_eq!(redeem(Some(record()), "x".repeat(43).as_str(), REDIRECT), Err(RedeemError::VerifierMismatch));
        assert_eq!(redeem(Some(record()), VERIFIER, "app.imora:///other"), Err(RedeemError::RedirectMismatch));
    }

    #[test]
    fn keys_hide_the_code() {
        let hash = key("code").strip_prefix(KEY_PREFIX).unwrap().to_owned();
        assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    /// `take` against a real redis in `IMORA_TEST_REDIS_URL`, such as `redis://localhost:6379`.
    #[tokio::test]
    #[ignore = "needs a redis in IMORA_TEST_REDIS_URL"]
    async fn takes_a_code_once_from_redis() {
        let url = std::env::var("IMORA_TEST_REDIS_URL").expect("IMORA_TEST_REDIS_URL");
        let client = redis::Client::open(url).unwrap();
        let mut conn = client.get_multiplexed_async_connection().await.unwrap();

        let code = issue(&mut conn, &record()).await.unwrap();
        let ttl: i64 = conn.ttl(key(&code)).await.unwrap();
        assert!((1..=300).contains(&ttl));

        let (mut a, mut b) = (conn.clone(), conn.clone());
        let (first, second) = tokio::join!(take(&mut a, &code), take(&mut b, &code));
        let taken: Vec<_> = [first.unwrap(), second.unwrap()].into_iter().flatten().collect();
        assert_eq!(taken, [record()]);
        assert_eq!(take(&mut conn, "unknown").await.unwrap(), None);
    }
}
