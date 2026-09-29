//! a port of busboy 1.6, the multipart parser multer feeds gallery's uploads through.
//!
//! header values are latin1 strings in node, so they are handled as bytes here and turned
//! into a `String` with one char per byte where busboy would hand out a string.

use memchr::memmem;
use std::collections::HashMap;

use base64::Engine;

const MAX_HEADER_PAIRS: usize = 2000;
const MAX_HEADER_SIZE: usize = 16 * 1024;
/// busboy's default `limits.fieldSize`, multer sets no limits.
pub const FIELD_SIZE_LIMIT: usize = 1024 * 1024;

pub const MALFORMED_PART_HEADER: &str = "Malformed part header";
pub const UNEXPECTED_END_OF_FORM: &str = "Unexpected end of form";
pub const BOUNDARY_NOT_FOUND: &str = "Multipart: Boundary not found";

fn is_token(c: u32) -> bool {
    matches!(c, 0x21 | 0x23..=0x27 | 0x2a | 0x2b | 0x2d | 0x2e | 0x30..=0x39 | 0x41..=0x5a | 0x5e..=0x7a | 0x7c | 0x7e)
}

fn is_qdtext(c: u32) -> bool {
    matches!(c, 0x09 | 0x20 | 0x21 | 0x23..=0x5b | 0x5d..=0x7e | 0x80..=0xff)
}

fn is_charset(c: u32) -> bool {
    matches!(c, 0x21 | 0x23..=0x26 | 0x2b | 0x2d | 0x30..=0x39 | 0x41..=0x5a | 0x5e..=0x60 | 0x61..=0x7b | 0x7d | 0x7e)
}

fn is_extended_value(c: u32) -> bool {
    matches!(c, 0x21 | 0x23 | 0x24 | 0x26 | 0x2b | 0x2d | 0x2e | 0x30..=0x39 | 0x41..=0x5a | 0x5e..=0x7a | 0x7c | 0x7e)
}

fn is_field_vchar(b: u8) -> bool {
    b == 0x09 || (0x20..=0x7e).contains(&b) || b >= 0x80
}

fn hex_value(c: u32) -> Option<u32> {
    char::from_u32(c).and_then(|c| c.to_digit(16))
}

/// node's latin1 view of bytes.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// `Buffer.from(string, 'latin1')`: each utf-16 code unit keeps its low byte.
pub fn latin1_bytes(value: &str) -> Vec<u8> {
    value.encode_utf16().map(|unit| unit as u8).collect()
}

fn slice(chars: &[u32], from: usize, to: usize) -> String {
    chars[from..to].iter().filter_map(|&c| char::from_u32(c)).collect()
}

fn js_lower(value: &str) -> String {
    value.to_lowercase()
}

pub struct ContentType {
    pub kind: String,
    pub subtype: String,
    pub params: HashMap<String, String>,
}

/// `parseContentType`.
pub fn parse_content_type(value: &str) -> Option<ContentType> {
    let chars: Vec<u32> = value.chars().map(u32::from).collect();
    if chars.is_empty() {
        return None;
    }

    let mut params = HashMap::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_token(chars[i]) {
            if chars[i] != u32::from('/') || i == 0 {
                return None;
            }
            break;
        }
        i += 1;
    }
    if i == chars.len() {
        return None;
    }
    let kind = js_lower(&slice(&chars, 0, i));

    i += 1;
    let subtype_start = i;
    while i < chars.len() {
        if !is_token(chars[i]) {
            if i == subtype_start {
                return None;
            }
            parse_params(&chars, i, &mut params, false)?;
            break;
        }
        i += 1;
    }
    if i == subtype_start {
        return None;
    }
    let subtype = js_lower(&slice(&chars, subtype_start, i));

    Some(ContentType { kind, subtype, params })
}

/// `parseDisposition` with busboy's latin1 `defParamCharset`.
pub fn parse_disposition(value: &str) -> Option<(String, HashMap<String, String>)> {
    let chars: Vec<u32> = value.chars().map(u32::from).collect();
    if chars.is_empty() {
        return None;
    }

    let mut params = HashMap::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_token(chars[i]) {
            parse_params(&chars, i, &mut params, true)?;
            break;
        }
        i += 1;
    }

    Some((js_lower(&slice(&chars, 0, i)), params))
}

/// `parseContentTypeParams` and `parseDispositionParams`, which only differ in the
/// extended `name*` values dispositions accept.
fn parse_params(chars: &[u32], mut i: usize, params: &mut HashMap<String, String>, disposition: bool) -> Option<()> {
    let is_ws = |c: u32| c == 0x20 || c == 0x09;
    while i < chars.len() {
        while i < chars.len() && is_ws(chars[i]) {
            i += 1;
        }
        if i == chars.len() {
            break;
        }
        if chars[i] != u32::from(';') {
            return None;
        }
        i += 1;
        while i < chars.len() && is_ws(chars[i]) {
            i += 1;
        }
        if i == chars.len() {
            return None;
        }

        let name_start = i;
        while i < chars.len() {
            if !is_token(chars[i]) {
                if chars[i] != u32::from('=') {
                    return None;
                }
                break;
            }
            i += 1;
        }
        if i == chars.len() {
            return None;
        }
        let name = slice(chars, name_start, i);

        let value = if disposition && name.ends_with('*') {
            i += 1;
            let charset_start = i;
            while i < chars.len() {
                if !is_charset(chars[i]) {
                    if chars[i] != u32::from('\'') {
                        return None;
                    }
                    break;
                }
                i += 1;
            }
            if i == chars.len() {
                return None;
            }
            let charset = slice(chars, charset_start, i);
            i += 1;
            while i < chars.len() && chars[i] != u32::from('\'') {
                i += 1;
            }
            if i == chars.len() {
                return None;
            }
            i += 1;
            if i == chars.len() {
                return None;
            }

            let mut value = String::new();
            let mut value_start = i;
            let mut hint = 0;
            while i < chars.len() {
                let c = chars[i];
                if !is_extended_value(c) {
                    if c == u32::from('%') {
                        let digits = (i + 2 < chars.len())
                            .then(|| hex_value(chars[i + 1]).zip(hex_value(chars[i + 2])))
                            .flatten();
                        if let Some((upper, lower)) = digits {
                            let byte = (upper << 4) + lower;
                            value.push_str(&slice(chars, value_start, i));
                            value.push(char::from_u32(byte).expect("latin1"));
                            i += 2;
                            value_start = i + 1;
                            if byte >= 128 {
                                hint = 2;
                            } else if hint == 0 {
                                hint = 1;
                            }
                            i += 1;
                            continue;
                        }
                        return None;
                    }
                    break;
                }
                i += 1;
            }
            value.push_str(&slice(chars, value_start, i));
            decode_string(&value, &charset, hint)?
        } else {
            i += 1;
            if i == chars.len() {
                return None;
            }
            if chars[i] == u32::from('"') {
                i += 1;
                let (value, end) = quoted(chars, i)?;
                i = end;
                value
            } else {
                let value_start = i;
                while i < chars.len() {
                    if !is_token(chars[i]) {
                        if i == value_start {
                            return None;
                        }
                        break;
                    }
                    i += 1;
                }
                slice(chars, value_start, i)
            }
        };

        params.entry(name.to_lowercase()).or_insert(value);
    }
    Some(())
}

/// a quoted value starting after its opening quote, with the index after the closing one.
fn quoted(chars: &[u32], mut i: usize) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut value_start = i;
    let mut escaping = false;
    while i < chars.len() {
        let c = chars[i];
        if c == u32::from('\\') {
            if escaping {
                value_start = i;
                escaping = false;
            } else {
                value.push_str(&slice(chars, value_start, i));
                escaping = true;
            }
            i += 1;
            continue;
        }
        if c == u32::from('"') {
            if escaping {
                value_start = i;
                escaping = false;
                i += 1;
                continue;
            }
            value.push_str(&slice(chars, value_start, i));
            break;
        }
        if escaping {
            value_start = i - 1;
            escaping = false;
        }
        if !is_qdtext(c) {
            return None;
        }
        i += 1;
    }
    if i == chars.len() {
        return None;
    }
    Some((value, i + 1))
}

enum Decoder {
    Utf8,
    Latin1,
    Utf16Le,
    Base64,
    Other,
}

/// `getDecoder`, with charsets node's `TextDecoder` would need left undecodable.
fn decoder(charset: &str) -> Decoder {
    match charset.to_lowercase().as_str() {
        "utf-8" | "utf8" => Decoder::Utf8,
        "latin1" | "ascii" | "us-ascii" | "iso-8859-1" | "iso8859-1" | "iso88591" | "iso_8859-1" | "windows-1252"
        | "iso_8859-1:1987" | "cp1252" | "x-cp1252" => Decoder::Latin1,
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => Decoder::Utf16Le,
        "base64" => Decoder::Base64,
        _ => Decoder::Other,
    }
}

fn decode_bytes(bytes: &[u8], charset: &str) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    match decoder(charset) {
        Decoder::Utf8 => Some(String::from_utf8_lossy(bytes).into_owned()),
        Decoder::Latin1 => Some(latin1(bytes)),
        Decoder::Utf16Le => {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
            Some(String::from_utf16_lossy(&units))
        }
        Decoder::Base64 => Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
        Decoder::Other => None,
    }
}

/// `convertToUTF8` on a latin1 string, `hint` 2 meaning it holds bytes above ascii.
fn decode_string(value: &str, charset: &str, hint: u8) -> Option<String> {
    if value.is_empty() {
        return Some(String::new());
    }
    match decoder(charset) {
        Decoder::Utf8 if hint < 2 => Some(value.to_owned()),
        Decoder::Latin1 => Some(value.to_owned()),
        _ => decode_bytes(&latin1_bytes(value), charset),
    }
}

/// busboy's `basename`, keeping the part after the last slash or backslash.
pub fn basename(path: &str) -> String {
    let tail = match path.rfind(['/', '\\']) {
        Some(index) => &path[index + 1..],
        None => path,
    };
    if tail == ".." || tail == "." { String::new() } else { tail.to_owned() }
}

type Header = HashMap<String, Vec<String>>;

#[derive(PartialEq)]
enum HeaderState {
    Name,
    PreOws,
    Value,
}

/// `HeaderParser`.
struct HeaderParser {
    header: Header,
    pairs: usize,
    bytes: usize,
    state: HeaderState,
    name: Vec<u8>,
    value: Vec<u8>,
    crlf: u8,
}

enum HeaderResult {
    More,
    Done(Header, usize),
    Malformed,
}

impl HeaderParser {
    fn new() -> Self {
        Self {
            header: Header::new(),
            pairs: 0,
            bytes: 0,
            state: HeaderState::Name,
            name: Vec::new(),
            value: Vec::new(),
            crlf: 0,
        }
    }

    fn push(&mut self, chunk: &[u8], mut pos: usize) -> HeaderResult {
        let end = chunk.len();
        let mut start = pos;
        while pos < end {
            if self.state == HeaderState::Name {
                let mut done = false;
                while pos < end {
                    if self.bytes == MAX_HEADER_SIZE {
                        return HeaderResult::Malformed;
                    }
                    self.bytes += 1;
                    let code = chunk[pos];
                    if !is_token(u32::from(code)) {
                        if code != b':' {
                            return HeaderResult::Malformed;
                        }
                        self.name.extend_from_slice(&chunk[start..pos]);
                        if self.name.is_empty() {
                            return HeaderResult::Malformed;
                        }
                        pos += 1;
                        done = true;
                        self.state = HeaderState::PreOws;
                        break;
                    }
                    pos += 1;
                }
                if !done {
                    self.name.extend_from_slice(&chunk[start..pos]);
                    break;
                }
            }
            if self.state == HeaderState::PreOws {
                let mut done = false;
                while pos < end {
                    if self.bytes == MAX_HEADER_SIZE {
                        return HeaderResult::Malformed;
                    }
                    self.bytes += 1;
                    let code = chunk[pos];
                    if code != b' ' && code != b'\t' {
                        start = pos;
                        done = true;
                        self.state = HeaderState::Value;
                        break;
                    }
                    pos += 1;
                }
                if !done {
                    break;
                }
            }
            match self.crlf {
                0 => {
                    while pos < end {
                        if self.bytes == MAX_HEADER_SIZE {
                            return HeaderResult::Malformed;
                        }
                        self.bytes += 1;
                        let code = chunk[pos];
                        if !is_field_vchar(code) {
                            if code != b'\r' {
                                return HeaderResult::Malformed;
                            }
                            self.crlf += 1;
                            break;
                        }
                        pos += 1;
                    }
                    self.value.extend_from_slice(&chunk[start..pos]);
                    pos += 1;
                }
                1 => {
                    if self.bytes == MAX_HEADER_SIZE {
                        return HeaderResult::Malformed;
                    }
                    self.bytes += 1;
                    let code = chunk[pos];
                    pos += 1;
                    if code != b'\n' {
                        return HeaderResult::Malformed;
                    }
                    self.crlf += 1;
                }
                2 => {
                    if self.bytes == MAX_HEADER_SIZE {
                        return HeaderResult::Malformed;
                    }
                    self.bytes += 1;
                    let code = chunk[pos];
                    if code == b' ' || code == b'\t' {
                        start = pos;
                        self.crlf = 0;
                    } else {
                        self.pairs += 1;
                        if self.pairs < MAX_HEADER_PAIRS {
                            let name = latin1(&self.name).to_lowercase();
                            self.header.entry(name).or_default().push(latin1(&self.value));
                        }
                        if code == b'\r' {
                            self.crlf += 1;
                            pos += 1;
                        } else {
                            start = pos;
                            self.crlf = 0;
                            self.state = HeaderState::Name;
                            self.name.clear();
                            self.value.clear();
                        }
                    }
                }
                _ => {
                    if self.bytes == MAX_HEADER_SIZE {
                        return HeaderResult::Malformed;
                    }
                    self.bytes += 1;
                    let code = chunk[pos];
                    pos += 1;
                    if code != b'\n' {
                        return HeaderResult::Malformed;
                    }
                    let header = std::mem::take(&mut self.header);
                    *self = Self::new();
                    return HeaderResult::Done(header, pos);
                }
            }
        }
        HeaderResult::More
    }
}

/// what a part turned into, like busboy's `field` and `file` events.
#[derive(Debug, PartialEq)]
pub enum Event {
    Field {
        name: Option<String>,
        value: Option<String>,
        truncated: bool,
    },
    File {
        name: Option<String>,
        filename: Option<String>,
        encoding: String,
        mime: String,
    },
    /// bytes of the file opened last.
    Data(Vec<u8>),
    FileEnd,
    Error(&'static str),
}

enum Body {
    None,
    File,
    Field(Vec<u8>),
}

/// busboy's `Multipart` writable.
pub struct Multipart {
    /// the boundary with its leading `\r\n--`, searched with simd.
    finder: memmem::Finder<'static>,
    /// the tail that may start a boundary, streamsearch's lookbehind.
    pending: Vec<u8>,
    hparser: Option<HeaderParser>,
    match_post_boundary: u8,
    skip_part: bool,
    body: Body,
    part_name: Option<String>,
    part_charset: String,
    part_truncated: bool,
    complete: bool,
    failed: bool,
    events: Vec<Event>,
}

impl Multipart {
    /// `new Multipart(cfg)`, failing like busboy without a boundary.
    pub fn new(content_type: &ContentType) -> Result<Self, &'static str> {
        let boundary = content_type.params.get("boundary").ok_or(BOUNDARY_NOT_FOUND)?;
        let mut needle = b"\r\n--".to_vec();
        needle.extend_from_slice(boundary.as_bytes());

        let mut parser = Self {
            finder: memmem::Finder::new(&needle).into_owned(),
            pending: Vec::new(),
            hparser: None,
            match_post_boundary: 0,
            skip_part: false,
            body: Body::None,
            part_name: None,
            part_charset: "utf8".into(),
            part_truncated: false,
            complete: false,
            failed: false,
            events: Vec::new(),
        };
        parser.write(b"\r\n");
        Ok(parser)
    }

    /// feeds a chunk of the body, returning the events it completed.
    pub fn write(&mut self, chunk: &[u8]) -> Vec<Event> {
        if !self.complete && !self.failed {
            self.search(chunk);
        }
        std::mem::take(&mut self.events)
    }

    /// the end of the body, `_final`.
    pub fn finish(&mut self) -> Vec<Event> {
        if !self.complete && !self.failed {
            let pending = std::mem::take(&mut self.pending);
            if !pending.is_empty() {
                self.on_data(&pending);
            }
            self.events.push(Event::Error(UNEXPECTED_END_OF_FORM));
        }
        std::mem::take(&mut self.events)
    }

    /// streamsearch: hands data between boundaries to `on_data`, then each match to `on_match`.
    fn search(&mut self, chunk: &[u8]) {
        if self.pending.is_empty() {
            self.scan(chunk);
        } else {
            // a boundary may span the tail kept from the last chunk and this one.
            let mut data = std::mem::take(&mut self.pending);
            data.extend_from_slice(chunk);
            self.scan(&data);
        }
    }

    fn scan(&mut self, data: &[u8]) {
        let n = self.finder.needle().len();
        let mut start = 0;
        while let Some(offset) = self.finder.find(&data[start..]) {
            let at = start + offset;
            if at > start {
                self.on_data(&data[start..at]);
                if self.complete || self.failed {
                    return;
                }
            }
            self.on_match();
            if self.complete || self.failed {
                return;
            }
            start = at + n;
        }

        // keep the longest tail that could still begin a boundary.
        let needle = self.finder.needle();
        let keep = (1..n.min(data.len() - start + 1))
            .rev()
            .find(|&len| data[data.len() - len..] == needle[..len])
            .unwrap_or(0);
        let cut = data.len() - keep;
        if cut > start {
            self.on_data(&data[start..cut]);
        }
        if !self.complete && !self.failed {
            self.pending = data[cut..].to_vec();
        }
    }

    fn error(&mut self, message: &'static str) {
        self.failed = true;
        self.events.push(Event::Error(message));
    }

    /// the data half of busboy's `ssCb`.
    fn on_data(&mut self, data: &[u8]) {
        let mut start = 0;
        let end = data.len();
        loop {
            if self.complete || self.failed {
                return;
            }
            if let Some(parser) = self.hparser.as_mut() {
                match parser.push(data, start) {
                    HeaderResult::Malformed => {
                        self.hparser = None;
                        self.error(MALFORMED_PART_HEADER);
                        return;
                    }
                    HeaderResult::Done(header, next) => {
                        self.hparser = None;
                        self.on_header(header);
                        start = next;
                    }
                    HeaderResult::More => start = end,
                }
            }

            if start == end {
                return;
            }

            if self.match_post_boundary != 0 {
                if self.match_post_boundary == 1 {
                    match data[start] {
                        b'-' => {
                            self.match_post_boundary = 2;
                            start += 1;
                        }
                        b'\r' => {
                            self.match_post_boundary = 3;
                            start += 1;
                        }
                        _ => self.match_post_boundary = 0,
                    }
                    if start == end {
                        return;
                    }
                }

                if self.match_post_boundary == 2 {
                    self.match_post_boundary = 0;
                    if data[start] == b'-' {
                        self.complete = true;
                        return;
                    }
                    self.on_data(b"-");
                } else if self.match_post_boundary == 3 {
                    self.match_post_boundary = 0;
                    if data[start] == b'\n' {
                        start += 1;
                        self.hparser = Some(HeaderParser::new());
                        if start == end {
                            return;
                        }
                        continue;
                    }
                    self.on_data(b"\r");
                }
            }

            if !self.skip_part {
                match &mut self.body {
                    Body::File => self.events.push(Event::Data(data[start..end].to_vec())),
                    Body::Field(field) => {
                        let take = (end - start).min(FIELD_SIZE_LIMIT - field.len());
                        field.extend_from_slice(&data[start..start + take]);
                        if field.len() == FIELD_SIZE_LIMIT {
                            self.skip_part = true;
                            self.part_truncated = true;
                        }
                    }
                    Body::None => {}
                }
            }
            return;
        }
    }

    /// the boundary half of busboy's `ssCb`.
    fn on_match(&mut self) {
        self.match_post_boundary = 1;
        match std::mem::replace(&mut self.body, Body::None) {
            Body::File => self.events.push(Event::FileEnd),
            Body::Field(bytes) => {
                let value = decode_bytes(&bytes, &self.part_charset);
                let name = self.part_name.take();
                self.events.push(Event::Field { name, value, truncated: self.part_truncated });
            }
            Body::None => {}
        }
    }
}

impl Multipart {
    fn on_header(&mut self, header: Header) {
        self.skip_part = false;
        self.part_charset = "utf8".into();
        self.part_truncated = false;
        self.part_name = None;
        let mut mime = "text/plain".to_owned();
        let mut encoding = "7bit".to_owned();
        let mut filename = None;

        let Some(disposition) = header.get("content-disposition").and_then(|v| v.first()) else {
            self.skip_part = true;
            return;
        };
        let Some((_, params)) = parse_disposition(disposition).filter(|(kind, _)| kind == "form-data") else {
            self.skip_part = true;
            return;
        };

        if let Some(name) = params.get("name").filter(|name| !name.is_empty()) {
            self.part_name = Some(name.clone());
        }
        if let Some(value) = params.get("filename*").filter(|v| !v.is_empty()) {
            filename = Some(basename(value));
        } else if let Some(value) = params.get("filename").filter(|v| !v.is_empty()) {
            filename = Some(basename(value));
        }

        if let Some(parsed) = header.get("content-type").and_then(|v| v.first()).and_then(|v| parse_content_type(v)) {
            mime = format!("{}/{}", parsed.kind, parsed.subtype);
            if let Some(charset) = parsed.params.get("charset") {
                self.part_charset = charset.to_lowercase();
            }
        }
        if let Some(value) = header.get("content-transfer-encoding").and_then(|v| v.first()) {
            encoding = value.to_lowercase();
        }

        if mime == "application/octet-stream" || filename.is_some() {
            self.body = Body::File;
            self.events.push(Event::File { name: self.part_name.clone(), filename, encoding, mime });
        } else {
            self.body = Body::Field(Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(body: &[u8], chunk: usize) -> Vec<Event> {
        let content_type = parse_content_type("multipart/form-data; boundary=XyZ").unwrap();
        let mut parser = Multipart::new(&content_type).unwrap();
        let mut events = Vec::new();
        for piece in body.chunks(chunk) {
            events.extend(parser.write(piece));
        }
        events.extend(parser.finish());
        // merge file data split across chunks.
        let mut merged: Vec<Event> = Vec::new();
        for event in events {
            match (merged.last_mut(), event) {
                (Some(Event::Data(previous)), Event::Data(next)) => previous.extend(next),
                (_, event) => merged.push(event),
            }
        }
        merged
    }

    const BODY: &[u8] = b"preamble\r\n--XyZ\r\nContent-Disposition: form-data; name=\"fileCreatedAt\"\r\n\r\n2024-01-01T00:00:00.000Z\r\n--XyZ\r\nContent-Disposition: form-data; name=\"assetData\"; filename=\"caf\xc3\xa9.jpg\"\r\nContent-Type: image/jpeg\r\n\r\nab\r\n-cd\r\n--XyZ--\r\nepilogue";

    #[test]
    fn parses_fields_and_files_whatever_the_chunks() {
        let expected = vec![
            Event::Field {
                name: Some("fileCreatedAt".into()),
                value: Some("2024-01-01T00:00:00.000Z".into()),
                truncated: false,
            },
            Event::File {
                name: Some("assetData".into()),
                filename: Some(latin1("caf\u{e9}.jpg".as_bytes())),
                encoding: "7bit".into(),
                mime: "image/jpeg".into(),
            },
            Event::Data(b"ab\r\n-cd".to_vec()),
            Event::FileEnd,
        ];
        for chunk in [1, 2, 3, 7, BODY.len()] {
            assert_eq!(parse(BODY, chunk), expected, "chunk size {chunk}");
        }
    }

    #[test]
    fn reads_filenames_like_multer() {
        let name = String::from_utf8_lossy(&latin1_bytes(&latin1("caf\u{e9}.jpg".as_bytes()))).into_owned();
        assert_eq!(name, "caf\u{e9}.jpg");
        let (_, params) = parse_disposition("form-data; name=a; filename*=UTF-8''caf%C3%A9.jpg").unwrap();
        assert_eq!(params["filename*"], "caf\u{e9}.jpg");
        assert_eq!(basename("C:\\photos\\a.jpg"), "a.jpg");
        assert_eq!(basename("dir/.."), "");
    }

    #[test]
    fn reports_busboy_errors() {
        assert_eq!(parse(b"--XyZ\r\nbad header\r\n\r\n", 4).last(), Some(&Event::Error(MALFORMED_PART_HEADER)));
        assert_eq!(
            parse(b"--XyZ\r\nContent-Disposition: form-data; name=a\r\n\r\nx", 5).last(),
            Some(&Event::Error(UNEXPECTED_END_OF_FORM))
        );
        assert_eq!(parse(b"", 1), vec![Event::Error(UNEXPECTED_END_OF_FORM)]);
        assert!(Multipart::new(&parse_content_type("multipart/form-data").unwrap()).is_err());
    }
}
