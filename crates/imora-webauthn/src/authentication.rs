use std::future::Future;

use serde_json::Value;

use crate::{
    ClientData, Result, auth_data, cose, error, from_base64url, is_base64url, registration::show, sha256, truthy,
};

/// the passkey row the response claims to come from.
pub struct StoredCredential<'a> {
    pub public_key: &'a [u8],
    pub counter: i64,
}

/// `verifyAuthenticationResponse`, answering the new signature counter. `expected_challenge`
/// consumes the challenge like in [`crate::verify_registration`].
pub async fn verify_authentication<F, Fut>(
    response: &Value,
    expected_challenge: F,
    expected_origins: &[String],
    expected_rp_id: &str,
    credential: StoredCredential<'_>,
) -> Result<u32>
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
    let assertion = &response["response"];
    if !assertion["clientDataJSON"].is_string() {
        return error("Credential response clientDataJSON was not a string");
    }

    let client_data = ClientData::decode(&assertion["clientDataJSON"])?;
    if client_data.get("type").as_str() != Some("webauthn.get") {
        return error(format!("Unexpected authentication response type: {}", client_data.show("type")));
    }

    let shown = client_data.show("challenge");
    let verified = match client_data.get("challenge").as_str() {
        Some(challenge) => expected_challenge(challenge.to_owned()).await,
        None => false,
    };
    if !verified {
        return error(format!(
            "Custom challenge verifier returned false for registration response challenge \"{shown}\""
        ));
    }

    let top_origin = client_data.json.get("topOrigin");
    if truthy(client_data.json.get("crossOrigin")) {
        if truthy(top_origin) {
            return error(format!(
                "Detected cross-origin authentication response from top origin of \"{}\", but a value for `expectedTopOrigin` was not specified when calling `verifyAuthenticationResponse()`",
                client_data.show("topOrigin")
            ));
        }
    } else if truthy(top_origin) {
        return error(format!(
            "Unexpected top origin of \"{}\" within a non-cross-origin authentication response",
            client_data.show("topOrigin")
        ));
    }

    let origin = client_data.get("origin").as_str();
    if !origin.is_some_and(|origin| expected_origins.iter().any(|expected| expected == origin)) {
        return error(format!(
            "Unexpected authentication response origin \"{}\", expected one of: {}",
            client_data.show("origin"),
            expected_origins.join(", ")
        ));
    }

    let Some(authenticator_data) = assertion["authenticatorData"].as_str().filter(|data| is_base64url(data)) else {
        return error("Credential response authenticatorData was not a base64url string");
    };
    let Some(signature) = assertion["signature"].as_str().filter(|sig| is_base64url(sig)) else {
        return error("Credential response signature was not a base64url string");
    };
    if truthy(assertion.get("userHandle")) && !assertion["userHandle"].is_string() {
        return error("Credential response userHandle was not a string");
    }

    let token_binding = client_data.json.get("tokenBinding");
    if truthy(token_binding) {
        let Some(binding) = token_binding.filter(|binding| binding.is_object()) else {
            return error("ClientDataJSON tokenBinding was not an object");
        };
        let status = binding["status"].as_str().unwrap_or_default();
        if !["present", "supported", "notSupported"].contains(&status) {
            return error(format!("Unexpected tokenBinding status {status}"));
        }
    }

    let auth_data_bytes = from_base64url(authenticator_data).unwrap_or_default();
    let parsed = auth_data::parse(&auth_data_bytes)?;
    auth_data::match_rp_id(&parsed.rp_id_hash, expected_rp_id)?;

    if !parsed.flags.up {
        return error("User not present during authentication");
    }
    if !parsed.flags.uv {
        return error("User verification required, but user could not be verified");
    }

    let signature_base = [auth_data_bytes.as_slice(), &sha256(&client_data.bytes)].concat();
    let signature = from_base64url(signature).unwrap_or_default();

    let counter = parsed.counter;
    if (counter > 0 || credential.counter > 0) && i64::from(counter) <= credential.counter {
        return error(format!("Response counter value {counter} was lower than expected {}", credential.counter));
    }

    let key = cose::Key::decode(credential.public_key)?;
    if key.alg().is_none() {
        return error("Credential public key was missing numeric alg");
    }
    auth_data::backup_flags(&parsed.flags)?;

    if !key.verify(&signature, &signature_base, None)? {
        return error("Signature verification failed");
    }
    Ok(counter)
}
