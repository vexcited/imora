use std::future::Future;

use serde_json::Value;

use crate::{
    ClientData, Result, SUPPORTED_ALGORITHMS, aaguid_string, attestation, auth_data, base64url, cbor, cose, error,
    from_base64url, sha256, truthy,
};

/// `registrationInfo`, what immich stores of a new passkey.
#[derive(Debug, Clone)]
pub struct VerifiedRegistration {
    pub fmt: String,
    pub aaguid: String,
    pub credential_id: String,
    pub public_key: Vec<u8>,
    pub counter: u32,
    pub transports: Vec<String>,
    pub device_type: &'static str,
    pub backed_up: bool,
    pub user_verified: bool,
}

/// `verifyRegistrationResponse`. `expected_challenge` is immich's callback, which consumes the
/// challenge it is handed and answers whether it was a live one.
pub async fn verify_registration<F, Fut>(
    response: &Value,
    expected_challenge: F,
    expected_origins: &[String],
    expected_rp_id: &str,
) -> Result<VerifiedRegistration>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = bool>,
{
    let id = response.get("id");
    if !truthy(id) {
        return error("Missing credential ID");
    }
    if id != response.get("rawId") {
        return error("Credential ID was not base64url-encoded");
    }
    if response.get("type").and_then(Value::as_str) != Some("public-key") {
        return error(format!("Unexpected credential type {}, expected \"public-key\"", show(response.get("type"))));
    }

    let attestation_response = &response["response"];
    let client_data = ClientData::decode(&attestation_response["clientDataJSON"])?;
    if client_data.get("type").as_str() != Some("webauthn.create") {
        return error(format!("Unexpected registration response type: {}", client_data.show("type")));
    }

    let challenge = client_data.get("challenge").as_str().map(str::to_owned);
    let shown = client_data.show("challenge");
    let verified = match challenge {
        Some(challenge) => expected_challenge(challenge).await,
        None => false,
    };
    if !verified {
        return error(format!(
            "Custom challenge verifier returned false for registration response challenge \"{shown}\""
        ));
    }

    let origin = client_data.get("origin").as_str();
    if !origin.is_some_and(|origin| expected_origins.iter().any(|expected| expected == origin)) {
        return error(format!(
            "Unexpected registration response origin \"{}\", expected one of: {}",
            client_data.show("origin"),
            expected_origins.join(", ")
        ));
    }

    let token_binding = client_data.json.get("tokenBinding");
    if truthy(token_binding) {
        let Some(binding) = token_binding.filter(|binding| binding.is_object()) else {
            return error("Unexpected value for TokenBinding");
        };
        let status = binding["status"].as_str().unwrap_or_default();
        if !["present", "supported", "not-supported"].contains(&status) {
            return error(format!("Unexpected tokenBinding.status value of \"{status}\""));
        }
    }

    let Some(attestation_object) = attestation_response["attestationObject"].as_str().and_then(from_base64url) else {
        return error("Credential response attestationObject could not be decoded");
    };
    let (decoded, _) = cbor::decode_first(&attestation_object)?;
    let fmt = cbor::text_key(&decoded, "fmt").and_then(ciborium::Value::as_text).unwrap_or_default().to_owned();
    let Some(raw_auth_data) = cbor::text_key(&decoded, "authData").and_then(ciborium::Value::as_bytes) else {
        return error("Attestation object was missing authData");
    };
    let empty = ciborium::Value::Map(Vec::new());
    let att_stmt = cbor::text_key(&decoded, "attStmt").unwrap_or(&empty);

    let parsed = auth_data::parse(raw_auth_data)?;
    auth_data::match_rp_id(&parsed.rp_id_hash, expected_rp_id)?;

    if !parsed.flags.up {
        return error("User presence was required, but user was not present");
    }
    if !parsed.flags.uv {
        return error("User verification was required, but user could not be verified");
    }
    let Some(credential_id) = &parsed.credential_id else {
        return error("No credential ID was provided by authenticator");
    };
    let Some(public_key) = &parsed.credential_public_key else {
        return error("No public key was provided by authenticator");
    };
    let Some(aaguid) = &parsed.aaguid else { return error("No AAGUID was present during registration") };

    let Some(alg) = cose::Key::decode(public_key)?.alg() else {
        return error("Credential public key was missing numeric alg");
    };
    if !SUPPORTED_ALGORITHMS.contains(&alg) {
        let supported: Vec<String> = SUPPORTED_ALGORITHMS.iter().map(i64::to_string).collect();
        return error(format!("Unexpected public key alg \"{alg}\", expected one of \"{}\"", supported.join(", ")));
    }

    let client_data_hash = sha256(&client_data.bytes);
    let verified = attestation::verify(&attestation::Statement {
        fmt: &fmt,
        att_stmt,
        auth_data: raw_auth_data,
        client_data_hash: &client_data_hash,
        credential_id,
        credential_public_key: public_key,
        rp_id_hash: &parsed.rp_id_hash,
        aaguid,
    })?;
    if !verified {
        return error("Attestation signature could not be verified");
    }

    let (device_type, backed_up) = auth_data::backup_flags(&parsed.flags)?;
    let transports = attestation_response["transports"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();

    Ok(VerifiedRegistration {
        fmt,
        aaguid: aaguid_string(aaguid),
        credential_id: base64url(credential_id),
        public_key: public_key.clone(),
        counter: parsed.counter,
        transports,
        device_type,
        backed_up,
        user_verified: parsed.flags.uv,
    })
}

pub(crate) fn show(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}
