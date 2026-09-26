//! a minimal openid connect relying party: discovery, authorization code flow
//! with pkce, id token verification and back-channel logout tokens.

use std::{
    collections::HashMap,
    str::FromStr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use jsonwebtoken::{Algorithm, DecodingKey, Validation, jwk::JwkSet};
use serde::Deserialize;
use serde_json::{Map, Value};
use url::Url;

use super::crypto;
use crate::system_config::OAuthConfig;

const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const BACKCHANNEL_LOGOUT_EVENT: &str = "http://schemas.openid.net/event/backchannel-logout";

#[derive(Debug, thiserror::Error)]
pub enum OAuthError {
    #[error("{0}")]
    Invalid(String),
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
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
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

struct Cached<T> {
    value: Arc<T>,
    fetched_at: Instant,
}

impl<T> Cached<T> {
    fn fresh(&self) -> Option<Arc<T>> {
        (self.fetched_at.elapsed() < CACHE_TTL).then(|| self.value.clone())
    }
}

#[derive(Default)]
pub struct OAuthClient {
    http: reqwest::Client,
    discovery: Mutex<HashMap<String, Cached<ProviderMetadata>>>,
    jwks: Mutex<HashMap<String, Cached<JwkSet>>>,
}

fn discovery_url(issuer_url: &str) -> String {
    if issuer_url.contains("/.well-known/") {
        issuer_url.to_string()
    } else {
        format!("{}/.well-known/openid-configuration", issuer_url.trim_end_matches('/'))
    }
}

impl OAuthClient {
    async fn get_json<T: serde::de::DeserializeOwned>(&self, config: &OAuthConfig, url: &str) -> Result<T, OAuthError> {
        self.check_url(config, url)?;
        let http_error = |source| OAuthError::Http { url: url.to_string(), source };

        self.http
            .get(url)
            .timeout(Duration::from_millis(config.timeout))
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

    pub async fn metadata(&self, config: &OAuthConfig) -> Result<Arc<ProviderMetadata>, OAuthError> {
        let url = discovery_url(&config.issuer_url);
        if let Some(metadata) = self.discovery.lock().unwrap().get(&url).and_then(Cached::fresh) {
            return Ok(metadata);
        }

        let metadata = Arc::new(self.get_json::<ProviderMetadata>(config, &url).await?);
        self.discovery.lock().unwrap().insert(url, Cached { value: metadata.clone(), fetched_at: Instant::now() });

        Ok(metadata)
    }

    async fn jwks(&self, config: &OAuthConfig, uri: &str, refresh: bool) -> Result<Arc<JwkSet>, OAuthError> {
        if !refresh {
            if let Some(jwks) = self.jwks.lock().unwrap().get(uri).and_then(Cached::fresh) {
                return Ok(jwks);
            }
        }

        let jwks = Arc::new(self.get_json::<JwkSet>(config, uri).await?);
        self.jwks.lock().unwrap().insert(uri.to_string(), Cached { value: jwks.clone(), fetched_at: Instant::now() });

        Ok(jwks)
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

        let mut url = Url::parse(&metadata.authorization_endpoint)
            .map_err(|e| invalid(format!("invalid authorization endpoint: {e}")))?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("client_id", &config.client_id)
                .append_pair("response_type", "code")
                .append_pair("redirect_uri", redirect_uri)
                .append_pair("scope", &config.scope)
                .append_pair("state", &state);

            if !config.prompt.is_empty() {
                query.append_pair("prompt", &config.prompt);
            }

            if metadata.supports_pkce() {
                query.append_pair("code_challenge", &code_challenge).append_pair("code_challenge_method", "S256");
            }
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

        self.check_url(config, &metadata.token_endpoint)?;
        let mut request = self.http.post(&metadata.token_endpoint).timeout(Duration::from_millis(config.timeout));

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

        let http_error = |source| OAuthError::Http { url: metadata.token_endpoint.clone(), source };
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
            .timeout(Duration::from_millis(config.timeout))
            .bearer_auth(access_token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(http_error)?;

        let is_jwt = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/jwt"));

        if is_jwt {
            let token = response.text().await.map_err(http_error)?;
            let algorithm = parse_algorithm(&config.profile_signing_algorithm)?;
            return self.verify_jwt(config, metadata, &token, algorithm, |_| {}).await;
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
        self.verify_jwt(config, metadata, token, algorithm, |validation| {
            validation.set_required_spec_claims(&["exp", "iat", "iss", "aud", "sub"]);
        })
        .await
    }

    pub async fn verify_logout_token(&self, config: &OAuthConfig, token: &str) -> Result<LogoutClaims, OAuthError> {
        let metadata = self.metadata(config).await?;
        let algorithm = parse_algorithm(&config.signing_algorithm)?;

        let claims = self
            .verify_jwt(config, &metadata, token, algorithm, |validation| {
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
                let mut jwks = self.jwks(config, uri, false).await?;
                if find_key(&jwks, header.kid.as_deref()).is_none() {
                    // the provider may have rotated its keys since we cached them.
                    jwks = self.jwks(config, uri, true).await?;
                }
                let jwk = find_key(&jwks, header.kid.as_deref()).ok_or_else(|| invalid("no matching key in JWKS"))?;
                DecodingKey::from_jwk(jwk)?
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
    fn builds_discovery_url() {
        assert_eq!(
            discovery_url("https://id.example.com/.well-known/openid-configuration"),
            "https://id.example.com/.well-known/openid-configuration"
        );
        assert_eq!(discovery_url("https://id.example.com/"), "https://id.example.com/.well-known/openid-configuration");
    }
}
