//! a small user agent reader producing the same device names immich stores on
//! sessions, which come from ua-parser-js.

use axum::http::HeaderMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeviceDetails {
    pub device_type: String,
    pub device_os: String,
    pub app_version: Option<String>,
}

pub fn device_details(headers: &HeaderMap) -> DeviceDetails {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let ua = header("user-agent");

    DeviceDetails {
        device_type: first_non_empty([browser(ua), header("devicemodel")]),
        device_os: first_non_empty([os(ua), header("devicetype")]),
        app_version: app_version(ua),
    }
}

fn first_non_empty<const N: usize>(values: [&str; N]) -> String {
    values.into_iter().find(|v| !v.is_empty()).unwrap_or_default().to_string()
}

/// mobile apps send `immich-ios/1.2.3`, older builds `Immich_iOS_1.2.3`.
fn app_version(ua: &str) -> Option<String> {
    for platform in ["android", "ios", "unknown"] {
        if let Some(version) = ua.strip_prefix(&format!("immich-{platform}/")) {
            return Some(version.to_string()).filter(|v| !v.is_empty());
        }
    }

    for platform in ["Android", "iOS", "Unknown"] {
        if let Some(version) = ua.strip_prefix(&format!("Immich_{platform}_")) {
            return Some(version.to_string()).filter(|v| !v.is_empty());
        }
    }

    None
}

fn browser(ua: &str) -> &'static str {
    let mobile = ua.contains("Mobile");

    // order matters, most user agents claim to be several browsers at once.
    if ua.contains("Edg/") || ua.contains("EdgA/") || ua.contains("EdgiOS/") {
        "Edge"
    } else if ua.contains("OPR/") || ua.contains("Opera") {
        "Opera"
    } else if ua.contains("SamsungBrowser/") {
        "Samsung Internet"
    } else if ua.contains("Firefox/") || ua.contains("FxiOS/") {
        if mobile { "Mobile Firefox" } else { "Firefox" }
    } else if ua.contains("HeadlessChrome/") {
        "Chrome Headless"
    } else if ua.contains("CriOS/") || (ua.contains("Chrome/") && mobile) {
        "Mobile Chrome"
    } else if ua.contains("Chrome/") || ua.contains("Chromium/") {
        "Chrome"
    } else if ua.contains("Safari/") && ua.contains("Version/") {
        if mobile { "Mobile Safari" } else { "Safari" }
    } else {
        ""
    }
}

fn os(ua: &str) -> &'static str {
    if ua.contains("iPhone") || ua.contains("iPad") || ua.contains("iPod") {
        "iOS"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("CrOS") {
        "Chrome OS"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("Ubuntu") {
        "Ubuntu"
    } else if ua.contains("Linux") || ua.contains("X11") {
        "Linux"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn details(ua: &str) -> DeviceDetails {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", HeaderValue::from_str(ua).unwrap());
        device_details(&headers)
    }

    #[test]
    fn reads_desktop_browsers() {
        let chrome = details(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
        );
        assert_eq!((chrome.device_type.as_str(), chrome.device_os.as_str()), ("Chrome", "macOS"));

        let firefox = details("Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:143.0) Gecko/20100101 Firefox/143.0");
        assert_eq!((firefox.device_type.as_str(), firefox.device_os.as_str()), ("Firefox", "macOS"));
    }

    #[test]
    fn reads_mobile_safari() {
        let safari = details(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Mobile/15E148 Safari/604.1",
        );
        assert_eq!((safari.device_type.as_str(), safari.device_os.as_str()), ("Mobile Safari", "iOS"));
    }

    #[test]
    fn reads_mobile_app_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", HeaderValue::from_static("immich-ios/3.1.0"));
        headers.insert("devicemodel", HeaderValue::from_static("iPhone16,1"));
        headers.insert("devicetype", HeaderValue::from_static("iOS"));

        assert_eq!(
            device_details(&headers),
            DeviceDetails {
                device_type: "iPhone16,1".into(),
                device_os: "iOS".into(),
                app_version: Some("3.1.0".into()),
            }
        );
    }
}
