//! the device names immich stores on sessions: `getUserAgentDetails` over ua-parser-js 2.0.10,
//! ported with its own regex tables and javascript regex semantics.

mod js_regex;
mod rules;

use std::sync::LazyLock;

use http::HeaderMap;
use js_regex::{Input, Regex};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeviceDetails {
    pub device_type: String,
    pub device_os: String,
    pub app_version: Option<String>,
}

pub fn device_details(headers: &HeaderMap) -> DeviceDetails {
    let ua = headers.get("user-agent").map(|v| latin1(v.as_bytes()));
    let known = ua.as_deref().map(known).unwrap_or_default();
    let (parsed, app_version) = (&known.0, &known.1);

    DeviceDetails {
        device_type: [parsed.browser.clone(), parsed.device.clone(), Some(joined(headers, "devicemodel"))]
            .into_iter()
            .flatten()
            .find(|v| !v.is_empty())
            .unwrap_or_default(),
        device_os: [parsed.os.clone(), Some(joined(headers, "devicetype"))]
            .into_iter()
            .flatten()
            .find(|v| !v.is_empty())
            .unwrap_or_default(),
        app_version: app_version.clone(),
    }
}

/// what an agent parses to, and the app version in it.
type Known = std::sync::Arc<(Parsed, Option<String>)>;

/// the agents parsed so far: every request of a session carries its client's agent, and parsing
/// one runs every rule. the table starts over once it holds [`KNOWN_LIMIT`] agents.
const KNOWN_LIMIT: usize = 1024;

fn known(ua: &str) -> Known {
    use std::{collections::HashMap, sync::RwLock};
    static KNOWN: LazyLock<RwLock<HashMap<String, Known>>> = LazyLock::new(Default::default);

    if let Some(known) = KNOWN.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(ua) {
        return known.clone();
    }
    let known: Known = std::sync::Arc::new((parse(ua), app_version(ua)));
    let mut table = KNOWN.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    if table.len() >= KNOWN_LIMIT {
        table.clear();
    }
    table.insert(ua.to_owned(), known.clone());
    known
}

/// node decodes header bytes as latin1.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// node keeps the first `user-agent` but joins repeated custom headers.
fn joined(headers: &HeaderMap, name: &str) -> String {
    headers.get_all(name).iter().map(|v| latin1(v.as_bytes())).collect::<Vec<_>>().join(", ")
}

/// mobile apps send `immich-ios/1.2.3`, older builds `Immich_iOS_1.2.3`.
fn app_version(ua: &str) -> Option<String> {
    static PATTERNS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        [r"^immich-(?:android|ios|unknown)\/(.+)$", r"^Immich_(?:Android|iOS|Unknown)_(.+)$"]
            .map(|source| Regex::new(source, "").unwrap())
    });

    let ua: Vec<u16> = ua.encode_utf16().collect();
    PATTERNS.iter().find_map(|regex| {
        let (start, end) = regex.exec(&ua)?[1]?;
        Some(String::from_utf16_lossy(&ua[start..end]))
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Parsed {
    browser: Option<String>,
    device: Option<String>,
    os: Option<String>,
}

/// `browser.name`, `device.type` and `os.name` from `UAParser(ua)`.
fn parse(ua: &str) -> Parsed {
    static COMPILED: LazyLock<[Vec<Vec<Regex>>; 3]> =
        LazyLock::new(|| [rules::BROWSER, rules::DEVICE, rules::OS].map(compile));

    const UA_MAX_LENGTH: usize = 500;
    let units: Vec<u16> = ua.encode_utf16().skip_while(|&u| js_regex::is_space(u)).take(UA_MAX_LENGTH).collect();
    if units.is_empty() {
        return Parsed::default();
    }

    let [browser, device, os] = &*COMPILED;
    let input = Input::new(&units);
    Parsed {
        browser: map(&input, rules::BROWSER, browser),
        device: map(&input, rules::DEVICE, device),
        os: map(&input, rules::OS, os),
    }
}

struct Group {
    regexes: &'static [(&'static str, &'static str)],
    props: &'static [(usize, Prop)],
}

/// the prop shapes rgxMapper handles, as far as the generated rules use them.
enum Prop {
    Capture,
    Fixed(&'static str),
    Replace(&'static str, &'static str, &'static str),
    Map(&'static [(&'static str, &'static [&'static str])], Option<&'static str>),
    Test(&'static str, &'static str, &'static str, &'static str),
}

fn compile(groups: &[Group]) -> Vec<Vec<Regex>> {
    let regex = |&(source, flags): &(&str, &str)| Regex::new(source, flags).unwrap();
    groups.iter().map(|group| group.regexes.iter().map(regex).collect()).collect()
}

/// `rgxMapper`: the first matching regex decides, later groups are never tried.
fn map(input: &Input, groups: &[Group], compiled: &[Vec<Regex>]) -> Option<String> {
    let ua = input.units();
    for (group, regexes) in groups.iter().zip(compiled) {
        for regex in regexes {
            let Some(captures) = regex.exec_input(input, 0) else { continue };
            let mut value = None;
            for (index, prop) in group.props {
                let capture = captures.get(*index).copied().flatten().map(|(s, e)| &ua[s..e]).filter(|m| !m.is_empty());
                value = apply(prop, capture);
            }
            return value;
        }
    }
    None
}

fn apply(prop: &Prop, capture: Option<&[u16]>) -> Option<String> {
    match *prop {
        Prop::Fixed(value) => Some(value.to_string()),
        Prop::Capture => capture.map(String::from_utf16_lossy),
        Prop::Replace(source, flags, replacement) => {
            capture.map(|m| String::from_utf16_lossy(&cached(source, flags).replace(m, replacement)))
        }
        Prop::Map(entries, fallback) => {
            let capture = String::from_utf16_lossy(capture?);
            let lower = capture.to_lowercase();
            for (key, values) in entries {
                if values.iter().any(|v| v.to_lowercase() == lower) {
                    return (*key != "?").then(|| key.to_string());
                }
            }
            Some(fallback.map_or(capture, str::to_string))
        }
        Prop::Test(source, flags, if_true, if_false) => {
            let matched = cached(source, flags).exec(capture?).is_some();
            Some(if matched { if_true } else { if_false }.to_string())
        }
    }
}

/// the regexes of `Replace` and `Test` props, compiled once each.
fn cached(source: &'static str, flags: &'static str) -> &'static Regex {
    type Cache = std::sync::Mutex<std::collections::HashMap<(&'static str, &'static str), &'static Regex>>;
    static CACHE: LazyLock<Cache> = LazyLock::new(Default::default);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.entry((source, flags)).or_insert_with(|| Box::leak(Box::new(Regex::new(source, flags).unwrap())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;
    use serde_json::Value;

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

    #[test]
    fn reads_headers_like_node() {
        let mut headers = HeaderMap::new();
        headers.append("user-agent", HeaderValue::from_bytes(b"Dart/3.5 (dart:io) \xe9").unwrap());
        headers.append("user-agent", HeaderValue::from_static("immich-ios/1.0.0"));
        headers.append("devicemodel", HeaderValue::from_static("Pixel 9"));
        headers.append("devicemodel", HeaderValue::from_static("Pixel 10"));

        assert_eq!(
            device_details(&headers),
            DeviceDetails { device_type: "Pixel 9, Pixel 10".into(), device_os: String::new(), app_version: None }
        );
        assert_eq!(device_details(&HeaderMap::new()), DeviceDetails::default());
    }

    /// gallery's `UAParser` and `getAppVersionFromUA` over the ua-parser-js 2.0.10 test agents, common and app
    /// agents, edge cases and seeded mutations.
    #[test]
    fn matches_ua_parser_js() {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("cases.json.gz")[..]).read_to_string(&mut text).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
        let string = |value: &Value| value.as_str().map(str::to_string);
        let mut failures = Vec::new();
        for case in &cases {
            let ua = case[0].as_str().unwrap();
            let expected = (
                Parsed { browser: string(&case[1]), device: string(&case[2]), os: string(&case[3]) },
                string(&case[4]),
            );
            let got = (parse(ua), app_version(ua));
            if got != expected {
                failures.push(format!("{ua:?}\n  gallery: {expected:?}\n  imora:   {got:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {} differ, first:\n{}",
            failures.len(),
            cases.len(),
            failures.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}
