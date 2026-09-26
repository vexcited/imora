use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use jiff::SignedDuration;

pub const ACCESS_TOKEN: &str = "immich_access_token";
pub const AUTH_TYPE: &str = "immich_auth_type";
pub const IS_AUTHENTICATED: &str = "immich_is_authenticated";
pub const OAUTH_STATE: &str = "immich_oauth_state";
pub const OAUTH_CODE_VERIFIER: &str = "immich_oauth_code_verifier";

pub const AUTH_TYPE_PASSWORD: &str = "password";
pub const AUTH_TYPE_OAUTH: &str = "oauth";

const MAX_AGE: SignedDuration = SignedDuration::from_hours(400 * 24);

pub fn set(jar: CookieJar, name: &'static str, value: impl Into<String>, secure: bool) -> CookieJar {
    let cookie = Cookie::build((name, value.into()))
        .path("/")
        .same_site(SameSite::Lax)
        // the web app reads this one to know whether it is logged in.
        .http_only(name != IS_AUTHENTICATED)
        .secure(secure)
        .max_age(time::Duration::seconds(MAX_AGE.as_secs()));

    jar.add(cookie)
}

pub fn clear(jar: CookieJar, names: &[&'static str]) -> CookieJar {
    names.iter().fold(jar, |jar, name| jar.remove(Cookie::build(*name).path("/")))
}

/// sets the cookies that make up a logged in web session.
pub fn login(jar: CookieJar, token: &str, auth_type: &'static str, secure: bool) -> CookieJar {
    let jar = set(jar, ACCESS_TOKEN, token, secure);
    let jar = set(jar, AUTH_TYPE, auth_type, secure);
    set(jar, IS_AUTHENTICATED, "true", secure)
}
