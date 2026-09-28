//! gallery's react email templates. `emails.json` holds each template rendered by gallery's own code
//! with marker values (`dev/gallery-emails.mjs`), imora fills the markers the way react would. the plain
//! text comes from the filled html through html-to-text, like `render(component, { plainText: true })`.

use std::{collections::HashMap, sync::LazyLock};

use serde_json::Value;

use crate::html_to_text::html_to_text;

/// `IMORAMARK<name>END`, a value slot in a golden.
fn marker(name: &str) -> String {
    format!("IMORAMARK{name}END")
}

// `PREVIEW_MAX_LENGTH` and `whiteSpaceCodes` from `@react-email/preview`.
const PREVIEW_MAX: usize = 150;
const WHITE_SPACE: &str = "\u{a0}\u{200c}\u{200b}\u{200d}\u{200e}\u{200f}\u{feff}";

static GOLDENS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let raw: HashMap<String, Value> = serde_json::from_str(include_str!("emails.json")).expect("emails.json");
    // the custom content's preview is rendered with the padding for the marker's own length, it becomes
    // one `preview` slot that pads for the real text.
    let custom = marker("custom");
    let padded = format!("{custom}<div>{}</div>", WHITE_SPACE.repeat(PREVIEW_MAX - custom.len()));
    raw.into_iter()
        .map(|(key, value)| (key, value["html"].as_str().unwrap_or_default().replacen(&padded, &marker("preview"), 1)))
        .collect()
});

/// react dom's `escapeTextForBrowser`, for text children and attributes alike.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#x27;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// `<Preview>`: the first 150 utf-16 units, then invisible padding up to that length.
fn preview(text: &str) -> String {
    let mut units = 0;
    let mut cut = String::new();
    for c in text.chars() {
        if units + c.len_utf16() > PREVIEW_MAX {
            break;
        }
        units += c.len_utf16();
        cut.push(c);
    }
    let mut out = escape(&cut);
    if units < PREVIEW_MAX {
        out.push_str(&format!("<div>{}</div>", WHITE_SPACE.repeat(PREVIEW_MAX - units)));
    }
    out
}

/// `\s` in a javascript regular expression.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `stripImagePreloadLinks` from `@react-email/render`: `/<link\b[^>]*\/?>/gi` tags whose `rel` is `preload` and
/// `as` is `image` go, custom content can hold them too.
fn strip_image_preload_links(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut rest = 0;
    let mut at = 0;
    while let Some(found) = bytes[at..].windows(5).position(|w| w.eq_ignore_ascii_case(b"<link")) {
        let start = at + found;
        let after = start + 5;
        let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let end =
            bytes.get(after).filter(|b| !is_word(**b)).and_then(|_| html[after..].find('>')).map(|gt| after + gt + 1);
        let Some(end) = end else {
            at = start + 1;
            continue;
        };
        out.push_str(&html[rest..start]);
        let tag = &html[start..end];
        if !is_image_preload_link(tag) {
            out.push_str(tag);
        }
        rest = end;
        at = end;
    }
    out.push_str(&html[rest..]);
    out
}

/// `parseAttributes` with `/([a-z][a-z0-9-]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/gi`, the last value of a
/// name wins.
fn is_image_preload_link(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    let name_char = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    // `tag.replace(/^<[a-z][a-z0-9-]*/i, "")`.
    let mut i = 2;
    while i < bytes.len() && name_char(bytes[i]) {
        i += 1;
    }
    let (mut rel, mut r#as) = (None, None);
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let name_start = i;
        while i < bytes.len() && name_char(bytes[i]) {
            i += 1;
        }
        let name = tag[name_start..i].to_ascii_lowercase();
        let mut value = "";
        let skip_spaces = |mut j: usize| {
            while let Some(c) = tag[j..].chars().next().filter(|c| is_js_space(*c)) {
                j += c.len_utf8();
            }
            j
        };
        let j = skip_spaces(i);
        if bytes.get(j) == Some(&b'=') {
            let j = skip_spaces(j + 1);
            match bytes.get(j) {
                Some(&quote @ (b'"' | b'\'')) => {
                    if let Some(close) = tag[j + 1..].find(quote as char) {
                        value = &tag[j + 1..j + 1 + close];
                        i = j + close + 2;
                    }
                }
                Some(_) => {
                    let len = tag[j..]
                        .find(|c: char| is_js_space(c) || matches!(c, '"' | '\'' | '>'))
                        .unwrap_or(tag.len() - j);
                    if len > 0 {
                        value = &tag[j..j + len];
                        i = j + len;
                    }
                }
                None => {}
            }
        }
        match name.as_str() {
            "rel" => rel = Some(value),
            "as" => r#as = Some(value),
            _ => {}
        }
    }
    rel == Some("preload") && r#as == Some("image")
}

/// `replaceTemplateTags`: `/{(.*?)}/g`, a tag with a missing or empty value stays as written.
pub fn replace_template_tags(template: &str, variables: &[(&str, Option<&str>)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        // `.` stops at line terminators, a tag never spans lines.
        let close = after.find(['}', '\n', '\r', '\u{2028}', '\u{2029}']);
        match close {
            Some(end) if after[end..].starts_with('}') => {
                let key = &after[..end];
                match variables.iter().find(|(name, _)| *name == key).and_then(|(_, value)| *value) {
                    Some(value) if !value.is_empty() => out.push_str(value),
                    _ => {
                        out.push('{');
                        out.push_str(key);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub enum Template {
    Test,
    Welcome,
    AlbumInvite,
    AlbumUpdate,
}

impl Template {
    /// `EmailTemplate`, the names `/admin/notifications/templates/:name` takes.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "test" => Some(Self::Test),
            "welcome" => Some(Self::Welcome),
            "album-invite" => Some(Self::AlbumInvite),
            "album-update" => Some(Self::AlbumUpdate),
            _ => None,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Welcome => "welcome",
            Self::AlbumInvite => "album-invite",
            Self::AlbumUpdate => "album-update",
        }
    }

    /// the props a custom template can use, in the component's order.
    fn variables(&self) -> &'static [&'static str] {
        match self {
            Self::Test => &[],
            Self::Welcome => &["displayName", "username", "password", "baseUrl"],
            Self::AlbumInvite => &["albumName", "recipientName", "senderName", "albumId", "baseUrl"],
            Self::AlbumUpdate => &["albumName", "recipientName", "albumId", "baseUrl"],
        }
    }
}

pub struct Rendered {
    pub html: String,
    pub text: String,
}

/// `renderEmail`: `data` holds the props, an empty or missing value is falsy like in the component.
/// fails where html-to-text throws, which fails gallery's render too.
pub fn render(template: &Template, data: &[(&str, Option<&str>)], custom: &str) -> anyhow::Result<Rendered> {
    let value = |key: &str| data.iter().find(|(name, _)| *name == key).and_then(|(_, value)| *value);
    let present = |key: &str| value(key).is_some_and(|v| !v.is_empty());
    // the test email has no custom content.
    let custom = if matches!(template, Template::Test) { "" } else { custom };

    let mut key = template.name().to_string();
    if matches!(template, Template::Welcome) && custom.is_empty() && !present("password") {
        key.push_str(".nopassword");
    }
    if !custom.is_empty() {
        key.push_str(".custom");
    }
    if matches!(template, Template::AlbumInvite | Template::AlbumUpdate) && present("cid") {
        key.push_str(".cid");
    }
    let mut html = GOLDENS[&key].clone();
    if !custom.is_empty() {
        let variables: Vec<(&str, Option<&str>)> =
            template.variables().iter().map(|name| (*name, value(name))).collect();
        let content = replace_template_tags(custom, &variables);
        html = html.replacen(&marker("preview"), &preview(&content), 1);
        html = html.replace(&marker("custom"), &content);
    }
    for (name, value) in data {
        html = html.replace(&marker(name), &escape(value.unwrap_or_default()));
    }
    let html = strip_image_preload_links(&html);
    // the doctype gallery swaps in is a declaration html-to-text skips, the text matches react's own markup.
    let text = html_to_text(&html).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(Rendered { html, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_tags_like_gallery() {
        let vars = [("name", Some("Ada")), ("empty", Some("")), ("none", None)];
        assert_eq!(replace_template_tags("Hi {name}, {empty}{none}{x}", &vars), "Hi Ada, {empty}{none}{x}");
        assert_eq!(replace_template_tags("{{name}} {na\nme} {", &vars), "{{name}} {na\nme} {");
        assert_eq!(replace_template_tags("}{name}{", &vars), "}Ada{");
    }

    #[test]
    fn previews_pad_to_150_units() {
        let short = preview("a<b");
        assert!(short.starts_with("a&lt;b<div>"));
        // `whiteSpaceCodes.repeat(150 - length)`, one byte order mark per repeat.
        assert_eq!(short.matches('\u{feff}').count(), PREVIEW_MAX - 3);
        let long = preview(&"x".repeat(200));
        assert_eq!(long, "x".repeat(150));
    }

    /// `tests/emails_text.json` holds gallery's `renderEmail` output for custom templates and values, the text in full
    /// and the html as a sha256.
    #[test]
    fn renders_like_gallery() {
        use sha2::{Digest, Sha256};

        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/emails_text.json")).expect("fixture");
        let mut failures = Vec::new();
        for case in &cases {
            let template = Template::from_name(case["template"].as_str().expect("template")).expect("known template");
            let data: Vec<(&str, Option<&str>)> = case["data"]
                .as_object()
                .expect("data")
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let custom = case["custom"].as_str().expect("custom");
            let rendered = render(&template, &data, custom);
            let Some(text) = case["text"].as_str() else {
                // gallery's render throws, so does imora's.
                assert!(rendered.is_err(), "{custom:?}");
                continue;
            };
            let rendered = rendered.expect("rendered");
            let html_sha256: String = Sha256::digest(&rendered.html).iter().map(|b| format!("{b:02x}")).collect();
            if rendered.text != text || html_sha256 != case["html_sha256"].as_str().expect("hash") {
                failures.push(format!("{} {custom:?}\nwant: {text:?}\ngot:  {:?}", case["template"], rendered.text));
            }
        }
        assert!(failures.is_empty(), "{} of {} differ\n\n{}", failures.len(), cases.len(), failures.join("\n\n"));
    }

    #[test]
    fn fills_every_marker() {
        let rendered = render(
            &Template::AlbumInvite,
            &[
                ("baseUrl", Some("https://photos.example")),
                ("albumId", Some("1")),
                ("albumName", Some("Trip & <friends>")),
                ("senderName", Some("Ada")),
                ("recipientName", Some("Bob")),
                ("cid", None),
            ],
            "",
        )
        .expect("rendered");
        assert!(!rendered.html.contains("IMORAMARK") && !rendered.text.contains("IMORAMARK"));
        assert!(rendered.html.contains("Trip &amp; &lt;friends&gt;"));
        assert!(rendered.text.contains("Trip & <friends>"));
    }
}
