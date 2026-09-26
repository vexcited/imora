//! a minimal openid connect relying party: discovery, authorization code flow
//! with pkce, id token verification and back-channel logout tokens.

use std::{collections::HashMap, str::FromStr, sync::Arc, time::Duration};

use jsonwebtoken::{Algorithm, DecodingKey, Validation, jwk::JwkSet};
use serde::Deserialize;
use serde_json::{Map, Value};
use url::Url;

use super::crypto;
use crate::system_config::OAuthConfig;

const BACKCHANNEL_LOGOUT_EVENT: &str = "http://schemas.openid.net/event/backchannel-logout";

#[derive(Debug, thiserror::Error)]
pub enum OAuthError {
    #[error("{0}")]
    Invalid(String),
    /// the provider metadata could not be fetched, gallery reports these apart.
    /// the text is what `${error}` prints for the error openid-client throws.
    #[error("{0}")]
    Discovery(String),
    #[error("request to {url} failed: {source}")]
    Http { url: String, source: reqwest::Error },
    #[error("jwt validation failed: {0}")]
    Jwt(#[from] jsonwebtoken::errors::Error),
}

fn invalid(message: impl Into<String>) -> OAuthError {
    OAuthError::Invalid(message.into())
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderMetadata {
    #[serde(default)]
    pub issuer: String,
    pub authorization_endpoint: Option<String>,
    pub token_endpoint: Option<String>,
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: Option<String>,
    pub end_session_endpoint: Option<String>,
    #[serde(default)]
    pub code_challenge_methods_supported: Vec<String>,
}

impl ProviderMetadata {
    fn supports_pkce(&self) -> bool {
        self.code_challenge_methods_supported.iter().any(|m| m == "S256")
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    id_token: Option<String>,
}

pub struct Authorization {
    pub url: String,
    pub state: String,
    pub code_verifier: Option<String>,
}

/// claims describing the logged in user, from the id token or userinfo.
#[derive(Debug, Clone)]
pub struct Profile {
    pub claims: Map<String, Value>,
    pub sid: Option<String>,
    pub id_token: Option<String>,
}

impl Profile {
    pub fn sub(&self) -> &str {
        self.claim_str("sub").unwrap_or_default()
    }

    pub fn claim(&self, key: &str) -> Option<&Value> {
        self.claims.get(key)
    }

    pub fn claim_str(&self, key: &str) -> Option<&str> {
        self.claims.get(key).and_then(Value::as_str)
    }
}

pub struct LogoutClaims {
    pub sub: Option<String>,
    pub sid: Option<String>,
}

/// how long jose's `createRemoteJWKSet` trusts keys, and waits before refetching for an unknown key id.
const JWKS_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(600);
const JWKS_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

pub struct OAuthClient {
    http: reqwest::Client,
    /// logout tokens are checked against keys gallery keeps per jwks address for the process lifetime.
    logout_keys: std::sync::Mutex<std::collections::HashMap<String, (JwkSet, std::time::Instant)>>,
}

impl Default for OAuthClient {
    fn default() -> Self {
        // openid-client sends every request with `redirect: "manual"`.
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().expect("http client");
        Self { http, logout_keys: Default::default() }
    }
}

/// gallery passes its timeout in milliseconds, openid-client reads it as seconds.
fn timeout(config: &OAuthConfig) -> Duration {
    Duration::from_secs(config.timeout)
}

/// the error openid-client reports for a failed request, as `${error}` prints it.
fn fetch_error(error: &reqwest::Error) -> String {
    if error.is_timeout() { "ClientError: operation timed out".into() } else { "TypeError: fetch failed".into() }
}

/// `url.pathname = `${url.pathname}/${suffix}`.replace('//', '/')` from oauth4webapi.
fn append_well_known(url: &mut Url) {
    let path = format!("{}/.well-known/openid-configuration", url.path()).replacen("//", "/", 1);
    url.set_path(&path);
}

/// the url and the `ClientError` / `OperationProcessingError` wording openid-client
/// uses when the issuer url is refused before any request is made.
fn check_protocol(url: &Url, enforce_https: bool, wrapped: bool) -> Result<(), String> {
    let (https, protocol) = if wrapped {
        ("ClientError: only requests to HTTPS are allowed", "ClientError: only requests to HTTP or HTTPS are allowed")
    } else {
        (
            "OperationProcessingError: only requests to HTTPS are allowed",
            "OperationProcessingError: only HTTP and HTTPS requests are allowed",
        )
    };
    if enforce_https && url.scheme() != "https" {
        return Err(https.into());
    }
    if url.scheme() != "https" && url.scheme() != "http" {
        return Err(protocol.into());
    }
    Ok(())
}

/// an endpoint from the provider metadata, checked when it is used like openid-client does.
fn endpoint(config: &OAuthConfig, value: Option<&str>, name: &str) -> Result<Url, OAuthError> {
    let url = value
        .and_then(|v| Url::parse(v).ok())
        .ok_or_else(|| invalid(format!("authorization server metadata does not contain a valid \"as.{name}\"")))?;
    if !config.allow_insecure_requests && url.scheme() != "https" {
        return Err(invalid("only requests to HTTPS are allowed"));
    }
    Ok(url)
}

impl OAuthClient {
    async fn get_json<T: serde::de::DeserializeOwned>(&self, config: &OAuthConfig, url: &str) -> Result<T, OAuthError> {
        self.check_url(config, url)?;
        let http_error = |source| OAuthError::Http { url: url.to_string(), source };

        self.http
            .get(url)
            .timeout(timeout(config))
            .header("accept", "application/json")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(http_error)?
            .json()
            .await
            .map_err(http_error)
    }

    fn check_url(&self, config: &OAuthConfig, url: &str) -> Result<(), OAuthError> {
        let parsed = Url::parse(url).map_err(|e| invalid(format!("invalid url {url}: {e}")))?;
        if parsed.scheme() != "https" && !config.allow_insecure_requests {
            return Err(invalid(format!(
                "refusing insecure request to {url}, enable allowInsecureRequests to allow it"
            )));
        }
        Ok(())
    }

    /// provider discovery as openid-client 6 does it, fetched again on every call
    /// like gallery, which builds a new client for each request.
    pub async fn metadata(&self, config: &OAuthConfig) -> Result<Arc<ProviderMetadata>, OAuthError> {
        self.discover(config).await.map(Arc::new).map_err(OAuthError::Discovery)
    }

    async fn discover(&self, config: &OAuthConfig) -> Result<ProviderMetadata, String> {
        let server = Url::parse(&config.issuer_url).map_err(|_| "TypeError: Invalid URL".to_string())?;
        let resolve = !server.as_str().contains("/.well-known/");

        check_protocol(&server, !config.allow_insecure_requests, resolve)?;
        let mut url = server.clone();
        if resolve {
            append_well_known(&mut url);
        }

        let response = self
            .http
            .get(url)
            .timeout(timeout(config))
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|e| fetch_error(&e))?;

        if response.status() != reqwest::StatusCode::OK {
            return Err("ClientError: unexpected HTTP response status code".into());
        }

        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or_default().to_string());
        let body = response.bytes().await.map_err(|e| fetch_error(&e))?;
        let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&body);

        let json: Value = serde_json::from_slice(body).map_err(|_| {
            if content_type.as_deref() == Some("application/json") {
                "ClientError: parsing error occured".to_string()
            } else {
                "ClientError: unexpected response content-type".to_string()
            }
        })?;

        let invalid_response = || "ClientError: invalid response encountered".to_string();
        let issuer = match &json {
            Value::Object(object) => object.get("issuer").and_then(Value::as_str).filter(|i| !i.is_empty()),
            _ => None,
        }
        .ok_or_else(invalid_response)?;

        if resolve {
            let issuer = Url::parse(issuer).map_err(|_| "TypeError: Invalid URL".to_string())?;
            // openid-client accepts any issuer from microsoft entra and azure b2c.
            let exempt = server.origin().ascii_serialization() == "https://login.microsoftonline.com"
                || server.host_str().is_some_and(|host| host.ends_with(".b2clogin.com"));
            if issuer.as_str() != server.as_str() && !exempt {
                return Err("ClientError: discovered metadata issuer does not match the expected issuer".into());
            }
        }

        serde_json::from_value(json).map_err(|_| invalid_response())
    }

    async fn jwks(&self, config: &OAuthConfig, uri: &str) -> Result<JwkSet, OAuthError> {
        self.get_json(config, uri).await
    }

    async fn fetch_logout_keys(&self, config: &OAuthConfig, uri: &str) -> Result<JwkSet, OAuthError> {
        let jwks = self.jwks(config, uri).await?;
        self.logout_keys.lock().unwrap().insert(uri.to_string(), (jwks.clone(), std::time::Instant::now()));
        Ok(jwks)
    }

    /// the key for a logout token like jose's remote key set: cached, refreshed once stale or
    /// when the key id is unknown and the last fetch is older than the cooldown.
    async fn logout_key(
        &self,
        config: &OAuthConfig,
        uri: &str,
        kid: Option<&str>,
    ) -> Result<jsonwebtoken::jwk::Jwk, OAuthError> {
        let cached = self.logout_keys.lock().unwrap().get(uri).cloned();
        let (jwks, fetched) = match cached {
            Some((jwks, fetched)) if fetched.elapsed() < JWKS_MAX_AGE => (jwks, fetched),
            _ => (self.fetch_logout_keys(config, uri).await?, std::time::Instant::now()),
        };
        if let Some(jwk) = find_key(&jwks, kid) {
            return Ok(jwk.clone());
        }
        if fetched.elapsed() < JWKS_COOLDOWN {
            return Err(invalid("no matching key in JWKS"));
        }
        let jwks = self.fetch_logout_keys(config, uri).await?;
        find_key(&jwks, kid).cloned().ok_or_else(|| invalid("no matching key in JWKS"))
    }

    pub async fn authorize(
        &self,
        config: &OAuthConfig,
        redirect_uri: &str,
        state: Option<String>,
        code_challenge: Option<String>,
    ) -> Result<Authorization, OAuthError> {
        let metadata = self.metadata(config).await?;
        let state = state.unwrap_or_else(crypto::random_url_safe);

        // mobile clients bring their own challenge and keep the verifier.
        let (code_verifier, code_challenge) = match code_challenge {
            Some(challenge) => (None, challenge),
            None => {
                let verifier = crypto::random_url_safe();
                let challenge = crypto::pkce_challenge(&verifier);
                (Some(verifier), challenge)
            }
        };

        let mut url = endpoint(config, metadata.authorization_endpoint.as_deref(), "authorization_endpoint")?;
        {
            // same parameter order as openid-client, the client fields come last.
            let mut query = url.query_pairs_mut();
            query
                .append_pair("redirect_uri", redirect_uri)
                .append_pair("scope", &config.scope)
                .append_pair("state", &state);

            if !config.prompt.is_empty() {
                query.append_pair("prompt", &config.prompt);
            }

            if metadata.supports_pkce() {
                query.append_pair("code_challenge", &code_challenge).append_pair("code_challenge_method", "S256");
            }

            query.append_pair("client_id", &config.client_id).append_pair("response_type", "code");
        }

        Ok(Authorization { url: url.into(), state, code_verifier })
    }

    pub async fn end_session_endpoint(&self, config: &OAuthConfig) -> Result<Option<String>, OAuthError> {
        Ok(self.metadata(config).await?.end_session_endpoint.clone())
    }

    /// exchanges the code found in the callback `url` and returns the user profile.
    pub async fn callback(
        &self,
        config: &OAuthConfig,
        url: &str,
        expected_state: &str,
        code_verifier: &str,
    ) -> Result<Profile, OAuthError> {
        let metadata = self.metadata(config).await?;

        let mut callback = Url::parse(url).map_err(|e| invalid(format!("invalid callback url: {e}")))?;
        let params: HashMap<String, String> = callback.query_pairs().into_owned().collect();

        if let Some(error) = params.get("error") {
            let description = params.get("error_description").map(String::as_str).unwrap_or_default();
            return Err(invalid(format!("authorization server returned {error}: {description}")));
        }

        if params.get("state").map(String::as_str) != Some(expected_state) {
            return Err(invalid("unexpected state parameter"));
        }

        if let Some(iss) = params.get("iss") {
            if iss != &metadata.issuer {
                return Err(invalid("unexpected iss parameter"));
            }
        }

        let code = params.get("code").ok_or_else(|| invalid("missing code parameter"))?.clone();

        callback.set_query(None);
        callback.set_fragment(None);

        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", code),
            ("redirect_uri", callback.to_string()),
        ];

        if metadata.supports_pkce() {
            form.push(("code_verifier", code_verifier.to_string()));
        }

        let token_endpoint = endpoint(config, metadata.token_endpoint.as_deref(), "token_endpoint")?;
        let mut request = self.http.post(token_endpoint.clone()).timeout(timeout(config));

        match (config.client_secret.as_str(), config.token_endpoint_auth_method.as_str()) {
            ("", _) => form.push(("client_id", config.client_id.clone())),
            (secret, "client_secret_basic") => {
                let encode = |v: &str| url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>();
                request = request.basic_auth(encode(&config.client_id), Some(encode(secret)));
            }
            (secret, _) => {
                form.push(("client_id", config.client_id.clone()));
                form.push(("client_secret", secret.to_string()));
            }
        }

        let http_error = |source| OAuthError::Http { url: token_endpoint.to_string(), source };
        let response = request.form(&form).send().await.map_err(http_error)?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(invalid(format!("token endpoint returned {status}: {body}")));
        }
        let tokens: TokenResponse = response.json().await.map_err(http_error)?;

        let id_claims = match &tokens.id_token {
            Some(id_token) => Some(self.verify_id_token(config, &metadata, id_token).await?),
            None => None,
        };

        let claims = match &id_claims {
            Some(claims) if claims.contains_key("email") => claims.clone(),
            _ => self.userinfo(config, &metadata, &tokens.access_token).await?,
        };

        if claims.get("sub").and_then(Value::as_str).is_none_or(str::is_empty) {
            return Err(invalid("unexpected profile response, no `sub`"));
        }

        let sid = id_claims.as_ref().and_then(|c| c.get("sid")).and_then(Value::as_str).map(str::to_string);

        Ok(Profile { claims, sid, id_token: tokens.id_token })
    }

    async fn userinfo(
        &self,
        config: &OAuthConfig,
        metadata: &ProviderMetadata,
        access_token: &str,
    ) -> Result<Map<String, Value>, OAuthError> {
        let endpoint =
            metadata.userinfo_endpoint.as_deref().ok_or_else(|| invalid("provider has no userinfo endpoint"))?;
        self.check_url(config, endpoint)?;

        let http_error = |source| OAuthError::Http { url: endpoint.to_string(), source };
        let response = self
            .http
            .get(endpoint)
            .timeout(timeout(config))
            .bearer_auth(access_token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(http_error)?;

        // oauth4webapi compares the media type exactly, parameters aside.
        let is_jwt = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some("application/jwt"));
        let expects_jwt = config.profile_signing_algorithm != "none";

        if is_jwt {
            if !expects_jwt {
                return Err(invalid(
                    "missing client or server configuration to verify used JWT \"alg\" header parameter",
                ));
            }
            let token = response.text().await.map_err(http_error)?;
            let algorithm = parse_algorithm(&config.profile_signing_algorithm)?;
            // userinfo jwts may omit every registered claim, audience and issuer are checked when present.
            let claims = self
                .verify_jwt(config, metadata, &token, algorithm, false, |validation| {
                    validation.required_spec_claims.clear();
                })
                .await?;
            return Ok(claims);
        }

        if expects_jwt {
            return Err(invalid("JWT UserInfo Response expected"));
        }

        response.json().await.map_err(http_error)
    }

    async fn verify_id_token(
        &self,
        config: &OAuthConfig,
        metadata: &ProviderMetadata,
        token: &str,
    ) -> Result<Map<String, Value>, OAuthError> {
        let algorithm = parse_algorithm(&config.signing_algorithm)?;
        self.verify_jwt(config, metadata, token, algorithm, false, |validation| {
            validation.set_required_spec_claims(&["exp", "iat", "iss", "aud", "sub"]);
        })
        .await
    }

    pub async fn verify_logout_token(&self, config: &OAuthConfig, token: &str) -> Result<LogoutClaims, OAuthError> {
        let metadata = self.metadata(config).await?;
        let algorithm = parse_algorithm(&config.signing_algorithm)?;

        let claims = self
            .verify_jwt(config, &metadata, token, algorithm, true, |validation| {
                validation.set_required_spec_claims(&["iat", "iss", "aud"]);
                validation.validate_exp = false;
                validation.leeway = 5;
            })
            .await?;

        let issued_at = claims.get("iat").and_then(Value::as_i64).ok_or_else(|| invalid("missing iat claim"))?;
        if jiff::Timestamp::now().as_second() - issued_at > 120 + 5 {
            return Err(invalid("logout token is too old"));
        }

        let has_event = claims
            .get("events")
            .and_then(Value::as_object)
            .is_some_and(|events| events.contains_key(BACKCHANNEL_LOGOUT_EVENT));
        if !has_event {
            return Err(invalid("missing backchannel-logout event claim"));
        }

        if claims.contains_key("nonce") {
            return Err(invalid("logout token must not contain a nonce"));
        }

        let string_claim = |key: &str| claims.get(key).and_then(Value::as_str).map(str::to_string);
        Ok(LogoutClaims { sub: string_claim("sub"), sid: string_claim("sid") })
    }

    async fn verify_jwt(
        &self,
        config: &OAuthConfig,
        metadata: &ProviderMetadata,
        token: &str,
        algorithm: Algorithm,
        cached_keys: bool,
        customize: impl FnOnce(&mut Validation),
    ) -> Result<Map<String, Value>, OAuthError> {
        let header = jsonwebtoken::decode_header(token)?;
        if header.alg != algorithm {
            return Err(invalid(format!("unexpected JWT alg received, expected {algorithm:?}, got {:?}", header.alg)));
        }

        let key = match algorithm {
            Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512 => {
                DecodingKey::from_secret(config.client_secret.as_bytes())
            }
            _ => {
                let uri = metadata.jwks_uri.as_deref().ok_or_else(|| invalid("unable to get JWKS URI"))?;
                let jwk = if cached_keys {
                    self.logout_key(config, uri, header.kid.as_deref()).await?
                } else {
                    let jwks = self.jwks(config, uri).await?;
                    find_key(&jwks, header.kid.as_deref()).cloned().ok_or_else(|| invalid("no matching key in JWKS"))?
                };
                DecodingKey::from_jwk(&jwk)?
            }
        };

        let mut validation = Validation::new(algorithm);
        validation.set_issuer(&[&metadata.issuer]);
        validation.set_audience(&[&config.client_id]);
        validation.leeway = 30;
        customize(&mut validation);

        Ok(jsonwebtoken::decode::<Map<String, Value>>(token, &key, &validation)?.claims)
    }
}

fn find_key<'a>(jwks: &'a JwkSet, kid: Option<&str>) -> Option<&'a jsonwebtoken::jwk::Jwk> {
    match kid {
        Some(kid) => jwks.find(kid),
        None => jwks.keys.first(),
    }
}

fn parse_algorithm(value: &str) -> Result<Algorithm, OAuthError> {
    Algorithm::from_str(value).map_err(|_| invalid(format!("unsupported signing algorithm {value}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_the_well_known_path_like_oauth4webapi() {
        let resolve = |issuer: &str| {
            let mut url = Url::parse(issuer).unwrap();
            append_well_known(&mut url);
            url.to_string()
        };
        assert_eq!(resolve("https://id.example.com"), "https://id.example.com/.well-known/openid-configuration");
        assert_eq!(resolve("https://id.example.com/"), "https://id.example.com/.well-known/openid-configuration");
        assert_eq!(
            resolve("https://id.example.com/realm"),
            "https://id.example.com/realm/.well-known/openid-configuration"
        );
        assert_eq!(
            resolve("https://id.example.com/realm/"),
            "https://id.example.com/realm/.well-known/openid-configuration"
        );
    }
}
