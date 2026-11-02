mod attestation;
mod auth_data;
mod authentication;
mod cbor;
#[cfg(test)]
mod ceremony;
mod cose;
mod registration;
#[cfg(any(test, feature = "soft"))]
pub mod soft;

use base64::{
    Engine, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use rand::Rng;
use serde_json::{Value, json};

pub use authentication::{StoredCredential, verify_authentication};
pub use registration::{VerifiedRegistration, verify_registration};

/// `getDefaultSupportedAlgorithmIDs` on a runtime with ml-dsa, as node 24 is: ML-DSA-44, EdDSA,
/// ES256 and RS256.
pub const SUPPORTED_ALGORITHMS: [i64; 4] = [-48, -8, -7, -257];

const TIMEOUT: u64 = 60_000;

/// a failed check, worded like simplewebauthn's errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn error<T>(message: impl Into<String>) -> Result<T> {
    Err(Error(message.into()))
}

const URL_SAFE_LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

pub fn base64url(bytes: &[u8]) -> String {
    URL_SAFE_LENIENT.encode(bytes)
}

/// `isoBase64URL.toBuffer`, which also takes the standard alphabet and padding.
pub fn from_base64url(text: &str) -> Option<Vec<u8>> {
    let url_safe: String = text
        .chars()
        .map(|c| {
            if c == '+' {
                '-'
            } else if c == '/' {
                '_'
            } else {
                c
            }
        })
        .collect();
    URL_SAFE_LENIENT.decode(url_safe.trim_end_matches('=')).ok()
}

/// `isoBase64URL.isBase64URL`: `^[A-Za-z0-9_-]*={0,2}$` after trimming the padding.
pub(crate) fn is_base64url(text: &str) -> bool {
    text.trim_end_matches('=').bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `generateChallenge`: 32 random bytes.
fn challenge() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    base64url(&bytes)
}

/// a credential the user already has, which the browser must not register again.
pub struct ExistingCredential {
    pub id: String,
    pub transports: Vec<String>,
}

pub struct RegistrationRequest<'a> {
    pub rp_name: &'a str,
    pub rp_id: &'a str,
    pub user_id: &'a [u8],
    pub user_name: &'a str,
    pub user_display_name: &'a str,
    pub exclude_credentials: Vec<ExistingCredential>,
}

/// `generateRegistrationOptions` with immich's choices: no attestation, a discoverable credential
/// and user verification required.
pub fn registration_options(request: RegistrationRequest<'_>) -> Value {
    let pub_key_cred_params: Vec<Value> =
        SUPPORTED_ALGORITHMS.iter().map(|alg| json!({ "alg": alg, "type": "public-key" })).collect();
    let exclude: Vec<Value> = request
        .exclude_credentials
        .iter()
        .map(|cred| json!({ "id": cred.id.trim_end_matches('='), "transports": cred.transports, "type": "public-key" }))
        .collect();
    json!({
        "challenge": challenge(),
        "rp": { "name": request.rp_name, "id": request.rp_id },
        "user": { "id": base64url(request.user_id), "name": request.user_name, "displayName": request.user_display_name },
        "pubKeyCredParams": pub_key_cred_params,
        "timeout": TIMEOUT,
        "attestation": "none",
        "excludeCredentials": exclude,
        "authenticatorSelection": { "residentKey": "required", "userVerification": "required", "requireResidentKey": true },
        "extensions": { "credProps": true },
        "hints": []
    })
}

/// `generateAuthenticationOptions` with user verification required and no allowed credentials, so
/// the browser offers every passkey of the relying party.
pub fn authentication_options(rp_id: &str) -> Value {
    json!({ "rpId": rp_id, "challenge": challenge(), "timeout": TIMEOUT, "userVerification": "required" })
}

/// `convertAAGUIDToString`.
pub(crate) fn aaguid_string(aaguid: &[u8]) -> String {
    let hex: String = aaguid.iter().map(|b| format!("{b:02x}")).collect();
    if hex.len() != 32 {
        return hex;
    }
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// the authenticator names immich takes from the `aaguids` package 0.0.71 by darthmaim, MIT licensed.
pub fn authenticator_name(aaguid: &str) -> Option<&'static str> {
    static NAMES: std::sync::LazyLock<serde_json::Map<String, Value>> =
        std::sync::LazyLock::new(|| serde_json::from_str(include_str!("aaguids.json")).unwrap_or_default());
    NAMES.get(aaguid).and_then(Value::as_str).filter(|name| !name.is_empty())
}

/// what `decodeClientDataJSON` reads.
pub(crate) struct ClientData {
    pub json: Value,
    pub bytes: Vec<u8>,
}

impl ClientData {
    pub fn decode(encoded: &Value) -> Result<Self> {
        let Some(bytes) = encoded.as_str().and_then(from_base64url) else {
            return error("Credential response clientDataJSON could not be decoded");
        };
        let text = String::from_utf8_lossy(&bytes);
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return error("Credential response clientDataJSON was not valid JSON");
        };
        Ok(Self { json, bytes })
    }

    pub fn get(&self, key: &str) -> &Value {
        &self.json[key]
    }

    /// a field printed like a javascript template string would.
    pub fn show(&self, key: &str) -> String {
        match self.get(key) {
            Value::Null if self.json.get(key).is_none() => "undefined".into(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    }
}

/// `toHash`, sha-256.
pub(crate) fn sha256(data: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    sha2::Sha256::digest(data).to_vec()
}

/// a javascript truthiness check on a json value, `undefined` included.
pub(crate) fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_have_immich_shape() {
        let options = registration_options(RegistrationRequest {
            rp_name: "Imora",
            rp_id: "localhost",
            user_id: b"609feb56-6739-46d7-a93b-84ff0db5e491",
            user_name: "admin@example.com",
            user_display_name: "Admin",
            exclude_credentials: vec![ExistingCredential { id: "abc".into(), transports: vec!["internal".into()] }],
        });
        let keys: Vec<&str> = options.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "challenge",
                "rp",
                "user",
                "pubKeyCredParams",
                "timeout",
                "attestation",
                "excludeCredentials",
                "authenticatorSelection",
                "extensions",
                "hints"
            ]
        );
        assert_eq!(options["user"]["id"], "NjA5ZmViNTYtNjczOS00NmQ3LWE5M2ItODRmZjBkYjVlNDkx");
        assert_eq!(options["challenge"].as_str().unwrap().len(), 43);
        assert_eq!(
            options["excludeCredentials"][0].to_string(),
            r#"{"id":"abc","transports":["internal"],"type":"public-key"}"#
        );
        let auth = authentication_options("localhost");
        assert_eq!(
            auth.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["rpId", "challenge", "timeout", "userVerification"]
        );
    }

    #[test]
    fn names_authenticators() {
        assert_eq!(authenticator_name("fbfc3007-154e-4ecc-8c0b-6e020557d7bd"), Some("Apple Passwords"));
        assert_eq!(authenticator_name("00000000-0000-0000-0000-000000000000"), None);
        assert_eq!(aaguid_string(&[0xab; 16]), "abababab-abab-abab-abab-abababababab");
    }
}
