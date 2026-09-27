//! gallery's react email templates. `emails.json` holds each template rendered by gallery's own code
//! with marker values (`dev/gallery-emails.mjs`), imora fills the markers the way react would.

use std::{collections::HashMap, sync::LazyLock};

use serde_json::Value;

/// `IMORAMARK<name>END`, a value slot in a golden.
fn marker(name: &str) -> String {
    format!("IMORAMARK{name}END")
}

// `PREVIEW_MAX_LENGTH` and `whiteSpaceCodes` from `@react-email/preview`.
const PREVIEW_MAX: usize = 150;
const WHITE_SPACE: &str = "\u{a0}\u{200c}\u{200b}\u{200d}\u{200e}\u{200f}\u{feff}";

struct Golden {
    html: String,
    text: String,
}

static GOLDENS: LazyLock<HashMap<String, Golden>> = LazyLock::new(|| {
    let raw: HashMap<String, Value> = serde_json::from_str(include_str!("emails.json")).expect("emails.json");
    // the custom content's preview is rendered with the padding for the marker's own length, it becomes
    // one `preview` slot that pads for the real text.
    let custom = marker("custom");
    let padded = format!("{custom}<div>{}</div>", WHITE_SPACE.repeat(PREVIEW_MAX - custom.len()));
    raw.into_iter()
        .map(|(key, value)| {
            let html = value["html"].as_str().unwrap_or_default().replacen(&padded, &marker("preview"), 1);
            (key, Golden { html, text: value["text"].as_str().unwrap_or_default().to_string() })
        })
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

/// html-to-text keeps the text of custom html, imora strips its tags.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    // html-to-text collapses its `whitespaceCharacters` in inline text, non breaking spaces stay.
    decoded
        .split([' ', '\t', '\r', '\n', '\u{c}', '\u{200b}'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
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
pub fn render(template: &Template, data: &[(&str, Option<&str>)], custom: &str) -> Rendered {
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
    let golden = &GOLDENS[&key];

    let (mut html, mut text) = (golden.html.clone(), golden.text.clone());
    if !custom.is_empty() {
        let variables: Vec<(&str, Option<&str>)> =
            template.variables().iter().map(|name| (*name, value(name))).collect();
        let content = replace_template_tags(custom, &variables);
        html = html.replacen(&marker("preview"), &preview(&content), 1);
        html = html.replace(&marker("custom"), &content);
        text = text.replace(&marker("custom"), &strip_tags(&content));
    }
    for (name, value) in data {
        let value = value.unwrap_or_default();
        html = html.replace(&marker(name), &escape(value));
        text = text.replace(&marker(name), value);
    }
    Rendered { html, text }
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
        );
        assert!(!rendered.html.contains("IMORAMARK") && !rendered.text.contains("IMORAMARK"));
        assert!(rendered.html.contains("Trip &amp; &lt;friends&gt;"));
        assert!(rendered.text.contains("Trip & <friends>"));
    }
}
