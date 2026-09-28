//! cookies written exactly like express `res.cookie` and `res.clearCookie`.

use axum::{
    http::{HeaderValue, header::SET_COOKIE},
    response::{IntoResponseParts, ResponseParts},
};
use jiff::{SignedDuration, Timestamp};

pub const ACCESS_TOKEN: &str = "immich_access_token";
pub const AUTH_TYPE: &str = "immich_auth_type";
pub const IS_AUTHENTICATED: &str = "immich_is_authenticated";
pub const OAUTH_STATE: &str = "immich_oauth_state";
pub const OAUTH_CODE_VERIFIER: &str = "immich_oauth_code_verifier";
pub const SHARED_LINK_TOKEN: &str = "immich_shared_link_token";
pub const MAINTENANCE_TOKEN: &str = "immich_maintenance_token";

pub const AUTH_TYPE_PASSWORD: &str = "password";
pub const AUTH_TYPE_OAUTH: &str = "oauth";

const MAX_AGE: SignedDuration = SignedDuration::from_hours(400 * 24);
const SHARED_LINK_MAX_AGE: SignedDuration = SignedDuration::from_hours(24);

/// `Set-Cookie` headers, appended in order.
#[derive(Default)]
pub struct SetCookies(Vec<String>);

impl IntoResponseParts for SetCookies {
    type Error = std::convert::Infallible;

    fn into_response_parts(self, mut res: ResponseParts) -> Result<ResponseParts, Self::Error> {
        for cookie in self.0 {
            if let Ok(value) = HeaderValue::from_str(&cookie) {
                res.headers_mut().append(SET_COOKIE, value);
            }
        }
        Ok(res)
    }
}

/// javascript `encodeURIComponent`.
fn encode_component(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn http_date(timestamp: Timestamp) -> String {
    timestamp.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

impl SetCookies {
    /// sets a cookie, `None` is written as express serializes `null`.
    pub fn set(mut self, name: &str, value: Option<&str>, secure: bool) -> Self {
        let value = match value {
            Some(value) => encode_component(value),
            None => encode_component("j:null"),
        };
        let max_age =
            if name == SHARED_LINK_TOKEN || name == MAINTENANCE_TOKEN { SHARED_LINK_MAX_AGE } else { MAX_AGE };
        let expires = http_date(Timestamp::now() + max_age);
        let http_only = if name == IS_AUTHENTICATED { "" } else { "; HttpOnly" };
        let secure = if secure { "; Secure" } else { "" };

        self.0.push(format!(
            "{name}={value}; Max-Age={}; Path=/; Expires={expires}{http_only}{secure}; SameSite=Lax",
            max_age.as_secs()
        ));
        self
    }

    pub fn clear(mut self, names: &[&str]) -> Self {
        for name in names {
            self.0.push(format!("{name}=; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT"));
        }
        self
    }

    /// the cookies that make up a logged in web session.
    pub fn login(self, token: &str, auth_type: &str, secure: bool) -> Self {
        self.set(ACCESS_TOKEN, Some(token), secure).set(AUTH_TYPE, Some(auth_type), secure).set(
            IS_AUTHENTICATED,
            Some("true"),
            secure,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_express_cookies() {
        let cookies = SetCookies::default().set(OAUTH_CODE_VERIFIER, None, true).clear(&[OAUTH_STATE]);
        assert!(cookies.0[0].starts_with("immich_oauth_code_verifier=j%3Anull; Max-Age=34560000; Path=/; Expires="));
        assert!(cookies.0[0].ends_with(" GMT; HttpOnly; Secure; SameSite=Lax"));
        assert_eq!(cookies.0[1], "immich_oauth_state=; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    }
}
