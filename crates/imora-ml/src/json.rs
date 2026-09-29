// orjson's float text: the shortest digits that round trip, plain with a `.0` on whole numbers for
// exponents up to 15 and down to -6 for float32, -5 for python floats, `1e-7` and `1e+16` style
// otherwise. float32 values print their own shortest digits like numpy arrays do.

use std::fmt::Write;

/// the decimal digits and the exponent of the first one, `0.00123` is `("123", -3)`.
fn digits(text: &str) -> (String, i32) {
    let (mantissa, exponent) = match text.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (text, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let leading = all.len() - all.trim_start_matches('0').len();
    let digits = all.trim_start_matches('0').trim_end_matches('0').to_string();
    if digits.is_empty() {
        return ("0".into(), 0);
    }
    (digits, exponent + int.len() as i32 - 1 - leading as i32)
}

fn write(out: &mut String, negative: bool, text: &str, lowest: i32) {
    if negative {
        out.push('-');
    }
    let (digits, exponent) = digits(text);
    if digits == "0" {
        out.push_str("0.0");
        return;
    }
    if (lowest..16).contains(&exponent) {
        if exponent < 0 {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-exponent - 1) as usize));
            out.push_str(&digits);
        } else if digits.len() as i32 > exponent + 1 {
            let (int, frac) = digits.split_at(exponent as usize + 1);
            let _ = write!(out, "{int}.{frac}");
        } else {
            out.push_str(&digits);
            out.extend(std::iter::repeat_n('0', (exponent + 1 - digits.len() as i32) as usize));
            out.push_str(".0");
        }
        return;
    }
    let (first, rest) = digits.split_at(1);
    out.push_str(first);
    if !rest.is_empty() {
        let _ = write!(out, ".{rest}");
    }
    let _ = write!(out, "e{}{}", if exponent > 0 { "+" } else { "-" }, exponent.abs());
}

pub fn f32(out: &mut String, value: f32) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    let mut buffer = ryu::Buffer::new();
    write(out, value.is_sign_negative(), buffer.format_finite(value.abs()), -6);
}

pub fn f64(out: &mut String, value: f64) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    let mut buffer = ryu::Buffer::new();
    write(out, value.is_sign_negative(), buffer.format_finite(value.abs()), -5);
}

/// `serialize_np_array`: a float32 array as the json text orjson gives it.
pub fn f32_array(values: &[f32]) -> String {
    let mut out = String::with_capacity(values.len() * 12);
    out.push('[');
    for (i, value) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        f32(&mut out, *value);
    }
    out.push(']');
    out
}

/// a raw json value, written as is into a response.
#[derive(Clone, Debug)]
pub struct Raw(pub String);

impl Raw {
    pub fn f32(value: f32) -> Self {
        let mut out = String::new();
        f32(&mut out, value);
        Raw(out)
    }

    pub fn f64(value: f64) -> Self {
        let mut out = String::new();
        f64(&mut out, value);
        Raw(out)
    }

    pub fn string(value: &str) -> Self {
        Raw(serde_json::to_string(value).unwrap_or_default())
    }

    pub fn object(fields: &[(&str, Raw)]) -> Self {
        let mut out = String::from("{");
        for (i, (key, value)) in fields.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&serde_json::to_string(key).unwrap_or_default());
            out.push(':');
            out.push_str(&value.0);
        }
        out.push('}');
        Raw(out)
    }

    pub fn array(items: impl IntoIterator<Item = Raw>) -> Self {
        let mut out = String::from("[");
        for (i, item) in items.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&item.0);
        }
        out.push(']');
        Raw(out)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_orjson() {
        let values: [f32; 17] = [
            0.1,
            1e-5,
            1e-7,
            1.5e-10,
            123456789.0,
            1e16,
            1e17,
            3.0,
            -0.0,
            0.0,
            12.5,
            1e21,
            1e22,
            1e-30,
            0.3,
            2.5e-5,
            0.000123,
        ];
        assert_eq!(
            super::f32_array(&values),
            "[0.1,0.00001,1e-7,1.5e-10,123456790.0,1e+16,1e+17,3.0,-0.0,0.0,12.5,1e+21,1e+22,1e-30,0.3,0.000025,0.000123]"
        );
        assert_eq!(super::f32_array(&[3.909824e-6]), "[0.000003909824]");
        let doubles: Vec<String> = values
            .iter()
            .map(|v| {
                let mut out = String::new();
                super::f64(&mut out, *v as f64);
                out
            })
            .collect();
        assert_eq!(
            doubles.join(","),
            "0.10000000149011612,9.999999747378752e-6,1.0000000116860974e-7,1.4999999853326784e-10,123456792.0,1.0000000272564224e+16,9.999999843067494e+16,3.0,-0.0,0.0,12.5,1.0000000200408773e+21,9.999999778196308e+21,1.0000000031710769e-30,0.30000001192092896,0.00002499999936844688,0.0001230000052601099"
        );
    }
}
