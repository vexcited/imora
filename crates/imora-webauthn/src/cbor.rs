use ciborium::Value;

use crate::{Result, error};

/// `isoCBOR.decodeFirst`: the first item of `bytes` and how many bytes it took.
pub fn decode_first(bytes: &[u8]) -> Result<(Value, usize)> {
    let mut rest = bytes;
    match ciborium::from_reader::<Value, _>(&mut rest) {
        Ok(value) => Ok((value, bytes.len() - rest.len())),
        Err(err) => error(format!("Could not decode CBOR: {err}")),
    }
}

/// `Map.get` on a decoded cbor map, by text key.
pub fn text_key<'a>(map: &'a Value, key: &str) -> Option<&'a Value> {
    map.as_map()?.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v)
}

/// `Map.get` on a decoded cbor map, by integer key.
pub fn int_key(map: &Value, key: i64) -> Option<&Value> {
    map.as_map()?.iter().find(|(k, _)| as_int(k) == Some(key)).map(|(_, v)| v)
}

pub fn as_int(value: &Value) -> Option<i64> {
    value.as_integer().and_then(|i| i64::try_from(i).ok())
}

/// a javascript truthiness check on a decoded value, `undefined` included.
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Integer(i)) => i128::from(*i) != 0,
        Some(Value::Float(f)) => *f != 0.0 && !f.is_nan(),
        Some(Value::Text(t)) => !t.is_empty(),
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_first_item() {
        // {1: 2} followed by two stray bytes.
        let (value, used) = decode_first(&[0xa1, 0x01, 0x02, 0xff, 0x00]).unwrap();
        assert_eq!(used, 3);
        assert_eq!(int_key(&value, 1).and_then(as_int), Some(2));
    }
}
