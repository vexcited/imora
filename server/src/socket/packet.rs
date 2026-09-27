//! socket.io packets as `socket.io-parser` 4 encodes and decodes them, with json printed the way
//! `JSON.stringify` prints it.

use serde_json::Value;

use crate::http::validate::js_number;

pub const CONNECT: u8 = 0;
pub const DISCONNECT: u8 = 1;
pub const EVENT: u8 = 2;
pub const ACK: u8 = 3;
pub const CONNECT_ERROR: u8 = 4;
pub const BINARY_EVENT: u8 = 5;
pub const BINARY_ACK: u8 = 6;

/// the parser's `maxAttachments`.
const MAX_ATTACHMENTS: f64 = 10.0;

const RESERVED_EVENTS: [&str; 6] =
    ["connect", "connect_error", "disconnect", "disconnecting", "newListener", "removeListener"];

#[derive(Debug, Clone, PartialEq)]
pub struct Packet {
    pub kind: u8,
    pub nsp: String,
    pub id: Option<f64>,
    pub data: Option<Value>,
    pub attachments: Option<u32>,
}

impl Packet {
    pub fn new(kind: u8, data: Option<Value>) -> Self {
        Self { kind, nsp: "/".into(), id: None, data, attachments: None }
    }

    /// `encodeAsString`, the namespace is only written when it is not the main one.
    pub fn encode(&self) -> String {
        let mut out = self.kind.to_string();
        if let Some(attachments) = self.attachments {
            out.push_str(&format!("{attachments}-"));
        }
        if !self.nsp.is_empty() && self.nsp != "/" {
            out.push_str(&self.nsp);
            out.push(',');
        }
        if let Some(id) = self.id {
            out.push_str(&js_number_string(id));
        }
        if let Some(data) = self.data.as_ref().filter(|data| !data.is_null()) {
            out.push_str(&to_js_json(data));
        }
        out
    }
}

/// an event packet on the main namespace, `["name", ...args]`.
pub fn event(name: &str, args: Vec<Value>) -> Packet {
    let mut data = vec![Value::from(name)];
    data.extend(args);
    Packet::new(EVENT, Some(Value::Array(data)))
}

/// `Number(c) == c` for one character of the packet string, true for digits, javascript
/// whitespace and the empty string past the end.
fn numeric_char(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => c.is_ascii_digit() || js_whitespace(c),
    }
}

fn js_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{feff}' | '\u{2028}' | '\u{2029}')
        || (c.is_whitespace() && !matches!(c, '\u{85}'))
}

/// `Decoder.decodeString`, any error closes the connection.
pub fn decode(input: &str) -> Result<Packet, &'static str> {
    let chars: Vec<char> = input.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let len = chars.len();
    let mut i = 0usize;

    let kind = match at(0) {
        None => 0,
        Some(c @ '0'..='6') => c as u8 - b'0',
        Some(c) if js_whitespace(c) => 0,
        Some(_) => return Err("unknown packet type"),
    };
    let mut packet = Packet { kind, nsp: "/".into(), id: None, data: None, attachments: None };

    if kind == BINARY_EVENT || kind == BINARY_ACK {
        let start = i + 1;
        loop {
            i += 1;
            if at(i) == Some('-') || i == len {
                break;
            }
        }
        let buf: String = chars[start.min(len)..i.min(len)].iter().collect();
        let n = js_number(&buf);
        if at(i) != Some('-') || n.is_nan() || n.fract() != 0.0 || n < 0.0 {
            return Err("Illegal attachments");
        }
        if n > MAX_ATTACHMENTS {
            return Err("too many attachments");
        }
        packet.attachments = Some(n as u32);
    }

    if at(i + 1) == Some('/') {
        let start = i + 1;
        loop {
            i += 1;
            if at(i) == Some(',') || i == len {
                break;
            }
        }
        packet.nsp = chars[start..i.min(len)].iter().collect();
    }

    if let Some(next) = at(i + 1).filter(|c| numeric_char(Some(*c))) {
        let _ = next;
        let start = i + 1;
        loop {
            i += 1;
            if !numeric_char(at(i)) {
                i -= 1;
                break;
            }
            if i == len {
                break;
            }
        }
        let id: String = chars[start..(i + 1).min(len)].iter().collect();
        packet.id = Some(js_number(&id));
    }

    i += 1;
    if i < len {
        let payload: String = chars[i..].iter().collect();
        let parsed = serde_json::from_str::<Value>(&payload).ok();
        if !payload_valid(kind, parsed.as_ref()) {
            return Err("invalid payload");
        }
        packet.data = parsed;
    }
    Ok(packet)
}

/// `Decoder.isPayloadValid`, a payload that fails to parse counts as `false`.
fn payload_valid(kind: u8, payload: Option<&Value>) -> bool {
    match (kind, payload) {
        (CONNECT, Some(Value::Object(_))) => true,
        (CONNECT_ERROR, Some(Value::String(_) | Value::Object(_))) => true,
        (EVENT | BINARY_EVENT, Some(Value::Array(items))) => match items.first() {
            Some(Value::Number(_)) => true,
            Some(Value::String(name)) => !RESERVED_EVENTS.contains(&name.as_str()),
            _ => false,
        },
        (ACK | BINARY_ACK, Some(Value::Array(_))) => true,
        _ => false,
    }
}

/// `JSON.stringify` of a json value, numbers printed like javascript's `Number#toString`.
pub fn to_js_json(value: &Value) -> String {
    let mut out = String::new();
    write_js_json(&mut out, value);
    out
}

fn write_js_json(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => out.push_str(&i.to_string()),
            (_, Some(u), _) => out.push_str(&u.to_string()),
            (_, _, Some(f)) if f.is_finite() => out.push_str(&js_number_string(f)),
            _ => out.push_str("null"),
        },
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_js_json(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                write_js_json(out, item);
            }
            out.push('}');
        }
    }
}

/// `Number#toString`: plain digits between 1e-7 and 1e21, the shortest exponent form otherwise.
pub fn js_number_string(number: f64) -> String {
    if number == 0.0 {
        return "0".into();
    }
    if number.is_nan() {
        return "NaN".into();
    }
    if number.is_infinite() {
        return if number > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sign = if number < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", number.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exponent.parse::<i32>().unwrap_or(0) + 1;

    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let e = if e >= 0 { format!("+{e}") } else { e.to_string() };
        if k == 1 { format!("{digits}e{e}") } else { format!("{}.{}e{e}", &digits[..1], &digits[1..]) }
    };
    format!("{sign}{body}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prints_numbers_like_javascript() {
        let cases = [
            (1.0, "1"),
            (1.5, "1.5"),
            (0.000001, "0.000001"),
            (0.0000001, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1.2345e25, "1.2345e+25"),
            (-0.5, "-0.5"),
            (-0.0, "0"),
            (48.8566, "48.8566"),
            (0.1 + 0.2, "0.30000000000000004"),
        ];
        for (number, expected) in cases {
            assert_eq!(js_number_string(number), expected, "{number}");
        }
    }

    #[test]
    fn encodes_like_socket_io_parser() {
        assert_eq!(Packet::new(CONNECT, Some(json!({ "sid": "abc" }))).encode(), r#"0{"sid":"abc"}"#);
        assert_eq!(Packet::new(DISCONNECT, None).encode(), "1");
        assert_eq!(event("error", vec![json!("unauthorized")]).encode(), r#"2["error","unauthorized"]"#);
        let mut error = Packet::new(CONNECT_ERROR, Some(json!({ "message": "Invalid namespace" })));
        error.nsp = "/admin".into();
        assert_eq!(error.encode(), r#"4/admin,{"message":"Invalid namespace"}"#);
        let mut with_ack = event("AppRestartV1", vec![json!({ "isMaintenanceMode": false })]);
        with_ack.id = Some(3.0);
        assert_eq!(with_ack.encode(), r#"23["AppRestartV1",{"isMaintenanceMode":false}]"#);
    }

    #[test]
    fn decodes_like_socket_io_parser() {
        let connect = decode("0").unwrap();
        assert_eq!((connect.kind, connect.nsp.as_str(), connect.data), (CONNECT, "/", None));
        assert_eq!(decode("").unwrap().kind, CONNECT);
        assert_eq!(decode(r#"0{"token":"x"}"#).unwrap().data, Some(json!({ "token": "x" })));
        assert_eq!(decode("0/admin,").unwrap().nsp, "/admin");
        assert_eq!(decode("0/admin").unwrap().nsp, "/admin");
        let with_id = decode(r#"212["x",1]"#).unwrap();
        assert_eq!((with_id.id, with_id.data), (Some(12.0), Some(json!(["x", 1]))));
        let ack = decode("3/admin,5[]").unwrap();
        assert_eq!((ack.nsp.as_str(), ack.id), ("/admin", Some(5.0)));
        assert_eq!(decode("51-[\"x\",{\"_placeholder\":true,\"num\":0}]").unwrap().attachments, Some(1));

        assert!(decode("7").is_err());
        assert!(decode("0[]").is_err());
        assert!(decode("1{}").is_err());
        assert!(decode(r#"2["connect"]"#).is_err());
        assert!(decode("2{}").is_err());
        assert!(decode("2[").is_err());
        assert!(decode("5x-[]").is_err());
        assert!(decode("511-[]").is_err());
    }
}
