use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    auth::{
        Auth, AuthContext, LoginDetails,
        cookies::{self, SetCookies},
        perm,
    },
    db::User,
    dto::LoginResponse,
    error::{ApiError, ApiResult, ok},
    http::{Body, Dto, Id, Query, Validator, validate},
    passkeys::{self, NewPasskey, Passkey},
    state::AppState,
    system_config::{PasskeyConfig, SystemConfig},
    users::{self, NewSession},
};
use imora_js::iso;
use imora_webauthn as webauthn;

const RP_NAME: &str = "Imora";

/// the relying party of immich's mobile apps, which send no origin header.
const MOBILE_RP_ID: &str = "my.immich.app";

/// android apps sign their requests with these certificates, as `my.immich.app/.well-known/assetlinks.json` lists.
const ANDROID_CERTIFICATE_FINGERPRINTS: [&str; 2] = [
    "86:C5:C4:55:DF:AF:49:85:92:3A:8F:35:AD:B3:1D:0C:9E:0B:95:7D:7F:94:C2:D2:AF:6A:24:38:AA:96:00:20",
    "5A:22:C1:83:47:54:05:F5:49:C4:EB:9F:B2:6C:2E:93:A3:EF:9C:57:66:15:0A:7A:F3:8C:8D:3F:E5:15:CC:D6",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/registration/start", post(start_registration))
        .route("/registration/finish", post(finish_registration))
        .route("/authentication/start", post(start_authentication))
        .route("/authentication/finish", post(finish_authentication))
        .route("/", get(search))
        .route("/{id}", get(get_one).patch(update).delete(delete))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PasskeyResponse {
    id: Uuid,
    name: Option<String>,
    created_at: String,
    updated_at: String,
    used_at: Option<String>,
}

impl From<&Passkey> for PasskeyResponse {
    fn from(passkey: &Passkey) -> Self {
        Self {
            id: passkey.id,
            name: passkey.name.clone(),
            created_at: iso(passkey.created_at),
            updated_at: iso(passkey.updated_at),
            used_at: passkey.used_at.map(iso),
        }
    }
}

/// the origins a mobile app signs with: ios apps send `https://` and the relying party id.
fn mobile_origins() -> Vec<String> {
    let android = ANDROID_CERTIFICATE_FINGERPRINTS.iter().map(|fingerprint| {
        let hex = fingerprint.replace(':', "");
        let bytes: Vec<u8> =
            (0..hex.len()).step_by(2).filter_map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect();
        format!("android:apk-key-hash:{}", webauthn::base64url(&bytes))
    });
    std::iter::once(format!("https://{MOBILE_RP_ID}")).chain(android).collect()
}

struct RelyingParty {
    origins: Vec<String>,
    rp_id: String,
}

/// `getRelyingParty`: the origin header names the relying party unless the admin set a domain, then
/// the origin must be on that domain or be one of the additional ones.
fn relying_party(config: &PasskeyConfig, headers: &HeaderMap) -> ApiResult<RelyingParty> {
    let origin = headers
        .get(header::ORIGIN)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
        .filter(|origin| !origin.is_empty());
    let Some(origin) = origin else {
        return Ok(RelyingParty { origins: mobile_origins(), rp_id: MOBILE_RP_ID.into() });
    };
    let Ok(url) = url::Url::parse(&origin) else { return Err(ApiError::bad_request("Origin header is invalid")) };
    let hostname = url.host_str().unwrap_or_default().to_owned();

    let Some(domain) = config.domain.as_deref().filter(|domain| !domain.is_empty()) else {
        return Ok(RelyingParty { origins: vec![origin], rp_id: hostname });
    };
    let rp_id = url::Url::parse(domain).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
    let additional =
        |value: &String| url::Url::parse(value).is_ok_and(|url| url.origin().ascii_serialization() == origin);
    if hostname != rp_id && !config.additional_domains.iter().any(additional) {
        return Err(ApiError::bad_request("Origin is not trusted"));
    }
    Ok(RelyingParty { origins: vec![origin], rp_id })
}

/// `requireEnabled`, on the freshly read config.
async fn require_enabled(state: &AppState) -> ApiResult<PasskeyConfig> {
    let config = SystemConfig::load(&mut state.db()).await?;
    if !config.passkey.enabled {
        return Err(ApiError::bad_request("Passkeys are disabled"));
    }
    Ok(config.passkey)
}

fn require_session(auth: &AuthContext) -> ApiResult<()> {
    if auth.session.is_none() {
        return Err(ApiError::bad_request("This endpoint can only be used with a session token"));
    }
    Ok(())
}

async fn start_registration(
    State(state): State<AppState>,
    auth: Auth<perm::Any>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    require_session(&auth)?;
    let config = require_enabled(&state).await?;
    let party = relying_party(&config, &headers)?;

    let mut db = state.db();
    let existing = Passkey::search(&mut db, auth.user.id, None).await?;
    let user_id = auth.user.id.to_string();
    let options = webauthn::registration_options(webauthn::RegistrationRequest {
        rp_name: RP_NAME,
        rp_id: &party.rp_id,
        user_id: user_id.as_bytes(),
        user_name: &auth.user.email,
        user_display_name: &auth.user.name,
        exclude_credentials: existing
            .into_iter()
            .map(|passkey| webauthn::ExistingCredential { id: passkey.credential_id, transports: passkey.transports })
            .collect(),
    });
    let challenge = options["challenge"].as_str().unwrap_or_default();
    passkeys::create_challenge(&mut db, passkeys::REGISTRATION, challenge, Some(auth.user.id)).await?;
    ok(options)
}

struct RegistrationFinish {
    name: Option<String>,
    response: Value,
}

impl Dto for RegistrationFinish {
    fn validate(v: &mut Validator) -> Self {
        let name = v.optional_string("name");
        let response = v.raw_field("response").unwrap_or_else(|| {
            v.push_issue(json!({
                "code": "invalid_type",
                "expected": "nonoptional",
                "path": v.path("response"),
                "message": "Invalid input: expected nonoptional, received undefined"
            }));
            Value::Null
        });
        Self { name, response }
    }
}

async fn finish_registration(
    State(state): State<AppState>,
    auth: Auth<perm::Any>,
    headers: HeaderMap,
    details: LoginDetails,
    Body(body): Body<RegistrationFinish>,
) -> ApiResult<(StatusCode, Json<PasskeyResponse>)> {
    require_session(&auth)?;
    let config = require_enabled(&state).await?;
    let party = relying_party(&config, &headers)?;

    let user_id = auth.user.id;
    let challenges = state.db();
    let consume = move |challenge: String| async move {
        let mut db = challenges;
        match passkeys::consume_challenge(&mut db, passkeys::REGISTRATION, &challenge).await {
            Ok(record) => record.is_some_and(|owner| owner == Some(user_id)),
            Err(error) => {
                tracing::warn!("could not consume a passkey challenge: {error}");
                false
            }
        }
    };
    let registration = match webauthn::verify_registration(&body.response, consume, &party.origins, &party.rp_id).await
    {
        Ok(registration) => registration,
        Err(error) => {
            tracing::warn!("Passkey registration failed for user {user_id}: {error}");
            return Err(ApiError::bad_request("Passkey registration failed"));
        }
    };

    let mut db = state.db();
    if Passkey::by_credential_id(&mut db, &registration.credential_id).await?.is_some() {
        return Err(ApiError::bad_request("Passkey is already registered"));
    }
    let device = [details.device.device_type.as_str(), details.device.device_os.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" on ");
    let name = body
        .name
        .filter(|name| !name.is_empty())
        .or_else(|| webauthn::authenticator_name(&registration.aaguid).map(str::to_owned))
        .or_else(|| Some(device).filter(|device| !device.is_empty()))
        .unwrap_or_else(|| "Passkey".into());
    let passkey = Passkey::create(
        &mut db,
        &NewPasskey {
            user_id,
            name: &name,
            credential_id: &registration.credential_id,
            public_key: &registration.public_key,
            counter: i64::from(registration.counter),
            transports: &registration.transports,
            backed_up: registration.backed_up,
            device_type: registration.device_type,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(PasskeyResponse::from(&passkey))))
}

async fn start_authentication(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let config = require_enabled(&state).await?;
    let party = relying_party(&config, &headers)?;
    let options = webauthn::authentication_options(&party.rp_id);
    let challenge = options["challenge"].as_str().unwrap_or_default();
    passkeys::create_challenge(&mut state.db(), passkeys::AUTHENTICATION, challenge, None).await?;
    ok(options)
}

struct AuthenticationFinish {
    response: Value,
}

/// `z.base64url()`: the url alphabet, and a length base64 can have.
fn is_base64url(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && text.len() % 4 != 1
}

fn base64url_field(v: &mut Validator, value: Option<&Value>, path: Value) {
    match value {
        Some(Value::String(text)) if is_base64url(text) => {}
        Some(Value::String(_)) => v.push_issue(json!({
            "code": "invalid_format",
            "format": "base64url",
            "path": path,
            "message": "Invalid base64url-encoded string"
        })),
        other => v.push_issue(validate::invalid_type_issue("string", path, other)),
    }
}

impl Dto for AuthenticationFinish {
    fn validate(v: &mut Validator) -> Self {
        let response = v.raw_field("response");
        match &response {
            Some(Value::Object(credential)) => {
                base64url_field(v, credential.get("id"), json!(["response", "id"]));
                match credential.get("response") {
                    Some(Value::Object(assertion)) => {
                        if let Some(handle) = assertion.get("userHandle") {
                            base64url_field(v, Some(handle), json!(["response", "response", "userHandle"]));
                        }
                    }
                    other => {
                        v.push_issue(validate::invalid_type_issue("object", json!(["response", "response"]), other))
                    }
                }
            }
            other => v.push_issue(validate::invalid_type_issue("object", v.path("response"), other.as_ref())),
        }
        Self { response: response.unwrap_or_default() }
    }
}

async fn finish_authentication(
    State(state): State<AppState>,
    headers: HeaderMap,
    details: LoginDetails,
    Body(body): Body<AuthenticationFinish>,
) -> ApiResult<(StatusCode, SetCookies, Json<LoginResponse>)> {
    let config = require_enabled(&state).await?;
    let party = relying_party(&config, &headers)?;
    let invalid = || ApiError::unauthorized("Invalid passkey");

    let mut db = state.db();
    let credential_id = body.response["id"].as_str().unwrap_or_default();
    let passkey = Passkey::by_credential_id(&mut db, credential_id).await?;
    let user_handle = body.response["response"]["userHandle"]
        .as_str()
        .filter(|handle| !handle.is_empty())
        .map(|handle| String::from_utf8_lossy(&webauthn::from_base64url(handle).unwrap_or_default()).into_owned());
    let Some(passkey) =
        passkey.filter(|passkey| user_handle.as_ref().is_none_or(|user| *user == passkey.user_id.to_string()))
    else {
        tracing::warn!("Failed passkey login attempt from ip address {}", details.client_ip);
        return Err(invalid());
    };

    let challenges = state.db();
    let consume = move |challenge: String| async move {
        let mut db = challenges;
        match passkeys::consume_challenge(&mut db, passkeys::AUTHENTICATION, &challenge).await {
            Ok(record) => record.is_some(),
            Err(error) => {
                tracing::warn!("could not consume a passkey challenge: {error}");
                false
            }
        }
    };
    let stored = webauthn::StoredCredential { public_key: &passkey.public_key, counter: passkey.counter };
    let counter =
        match webauthn::verify_authentication(&body.response, consume, &party.origins, &party.rp_id, stored).await {
            Ok(counter) => counter,
            Err(error) => {
                tracing::warn!("Failed passkey login attempt from ip address {}: {error}", details.client_ip);
                return Err(invalid());
            }
        };

    let Some(user) = User::find(&mut db, passkey.user_id).await?.filter(|user| user.deleted_at.is_none()) else {
        return Err(invalid());
    };
    Passkey::used(&mut db, passkey.id, i64::from(counter)).await?;

    let session = NewSession { device: &details.device, oauth_sid: None, oauth_bearer_token: None };
    let response = users::login(&mut db, &user, session).await?;
    let cookies = SetCookies::default().login(&response.access_token, cookies::AUTH_TYPE_PASSKEY, details.is_secure);
    Ok((StatusCode::CREATED, cookies, Json(response)))
}

struct Search {
    id: Option<Uuid>,
}

impl Dto for Search {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.optional_uuid("id") }
    }
}

async fn search(
    State(state): State<AppState>,
    auth: Auth<perm::PasskeyRead>,
    Query(query): Query<Search>,
) -> ApiResult<Json<Vec<PasskeyResponse>>> {
    let passkeys = Passkey::search(&mut state.db(), auth.user.id, query.id).await?;
    ok(passkeys.iter().map(PasskeyResponse::from).collect())
}

/// `requireAccess` for the passkeys of the current user.
async fn require_owner(state: &AppState, auth: &AuthContext, id: Uuid, permission: &str) -> ApiResult<()> {
    if passkeys::owned(&mut state.db(), auth.user.id, id).await? {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("Not found or no {permission} access")))
    }
}

async fn get_one(
    State(state): State<AppState>,
    auth: Auth<perm::PasskeyRead>,
    Id(id): Id,
) -> ApiResult<Json<PasskeyResponse>> {
    require_owner(&state, &auth, id, "passkey.read").await?;
    let passkey =
        Passkey::find(&mut state.db(), id).await?.ok_or_else(|| ApiError::bad_request("Passkey not found"))?;
    ok(PasskeyResponse::from(&passkey))
}

struct UpdatePasskey {
    name: Option<String>,
}

impl Dto for UpdatePasskey {
    fn validate(v: &mut Validator) -> Self {
        let path = v.path("name");
        let name = match v.raw_field("name") {
            Some(Value::Null) => None,
            Some(Value::String(name)) if name.is_empty() => {
                v.push_issue(validate::too_small_issue("string", 1, path));
                None
            }
            Some(Value::String(name)) => Some(name),
            other => {
                v.push_issue(validate::invalid_type_issue("string", path, other.as_ref()));
                None
            }
        };
        Self { name }
    }
}

/// immich 3.4 validates the body before the id here.
async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::PasskeyUpdate>,
    Path(id): Path<String>,
    Body(body): Body<UpdatePasskey>,
) -> ApiResult<Json<PasskeyResponse>> {
    let id = validate::uuid_param(&id)?;
    require_owner(&state, &auth, id, "passkey.update").await?;
    let passkey = Passkey::rename(&mut state.db(), id, body.name.as_deref()).await?;
    ok(PasskeyResponse::from(&passkey))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::PasskeyDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    require_owner(&state, &auth, id, "passkey.delete").await?;
    Passkey::delete(&mut state.db(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `getWellKnown`: the origins of the passkey domains, for browsers checking related origins.
pub async fn well_known(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let config = SystemConfig::load_cached(&mut state.db()).await?;
    let passkey = config.passkey;
    let Some(domain) = passkey.domain.filter(|domain| passkey.enabled && !domain.is_empty()) else {
        return Err(ApiError::not_found());
    };
    let origins: Vec<String> = std::iter::once(&domain)
        .chain(&passkey.additional_domains)
        .filter_map(|value| url::Url::parse(value).ok())
        .map(|url| url.origin().ascii_serialization())
        .collect();
    ok(json!({ "origins": origins }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(domain: Option<&str>, additional: &[&str]) -> PasskeyConfig {
        PasskeyConfig {
            enabled: true,
            domain: domain.map(str::to_owned),
            additional_domains: additional.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    fn origin(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, value.parse().unwrap());
        headers
    }

    #[test]
    fn picks_the_relying_party_like_immich() {
        let mobile = relying_party(&config(None, &[]), &HeaderMap::new()).ok().unwrap();
        assert_eq!(mobile.rp_id, "my.immich.app");
        assert_eq!(
            mobile.origins,
            [
                "https://my.immich.app",
                "android:apk-key-hash:hsXEVd-vSYWSOo81rbMdDJ4LlX1_lMLSr2okOKqWACA",
                "android:apk-key-hash:WiLBg0dUBfVJxOufsmwuk6PvnFdmFQp684yNP-UVzNY",
            ]
        );

        let inferred = relying_party(&config(None, &[]), &origin("http://localhost:2283")).ok().unwrap();
        assert_eq!((inferred.rp_id.as_str(), inferred.origins), ("localhost", vec!["http://localhost:2283".into()]));

        let set = config(Some("https://Example.com:8443"), &["https://a.com:9443"]);
        assert_eq!(relying_party(&set, &origin("http://example.com:1234")).ok().unwrap().rp_id, "example.com");
        assert_eq!(relying_party(&set, &origin("https://a.com:9443")).ok().unwrap().rp_id, "example.com");
        assert_eq!(relying_party(&set, &origin("https://a.com")).err().unwrap().message, "Origin is not trusted");
        assert_eq!(relying_party(&set, &origin("null")).err().unwrap().message, "Origin header is invalid");
    }

    #[test]
    fn checks_base64url_like_zod() {
        assert!(is_base64url(""));
        assert!(is_base64url("abcd-_"));
        assert!(!is_base64url("a+b"));
        assert!(!is_base64url("abc="));
        assert!(!is_base64url("abcde"));
    }
}
