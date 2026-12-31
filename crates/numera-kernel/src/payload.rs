//! Numbers in the payloads of MQTT messages and HTTP answers, and payloads made of numbers.
//!
//! A payload is read as a number (`21.5`), a text with a number in it (`21.5 °C`), `true` /
//! `false`, or JSON with a field to pick: `temp`, `sensors.0.value` or `sensors[0].value`.

use serde_json::{json, Value as Json};

/// The number in `payload`, from the JSON field `field` if one is given.
pub fn read_number(payload: &[u8], field: Option<&str>) -> Result<f64, String> {
    let text = std::str::from_utf8(payload).map_err(|_| "the payload is not text".to_string())?.trim();
    match field.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => {
            let v: Json = serde_json::from_str(text).map_err(|_| format!("the payload is not JSON, so it has no field `{f}`: {}", sample(text)))?;
            let at = pick(&v, f).ok_or_else(|| format!("the payload has no field `{f}`: {}", sample(text)))?;
            number_of(at).ok_or_else(|| format!("the field `{f}` is not a number: {}", sample(&at.to_string())))
        }
        None => {
            if let Ok(x) = text.parse::<f64>() {
                return Ok(x);
            }
            if let Ok(v) = serde_json::from_str::<Json>(text) {
                if let Some(x) = number_of(&v) {
                    return Ok(x);
                }
                if v.is_object() || v.is_array() {
                    return Err(format!("the payload is JSON: say which field holds the number ({})", sample(text)));
                }
            }
            first_number(text).ok_or_else(|| format!("there is no number in the payload: {}", sample(text)))
        }
    }
}

/// `w` numbers from `payload`: one as [`read_number`]; several from a JSON array (at
/// `field`, if given) of exactly `w` numbers, or a text of `w` numbers apart by commas or spaces.
pub fn read_numbers(payload: &[u8], field: Option<&str>, w: usize) -> Result<Vec<f64>, String> {
    if w <= 1 {
        return read_number(payload, field).map(|x| vec![x]);
    }
    let text = std::str::from_utf8(payload).map_err(|_| "the payload is not text".to_string())?.trim();
    let f = field.map(str::trim).filter(|f| !f.is_empty());
    let v: Option<Json> = serde_json::from_str(text).ok();
    let arr = match (&v, f) {
        (Some(v), Some(f)) => pick(v, f).ok_or_else(|| format!("the payload has no field `{f}`: {}", sample(text)))?.as_array().cloned(),
        (Some(v), None) => v.as_array().cloned(),
        (None, Some(f)) => return Err(format!("the payload is not JSON, so it has no field `{f}`: {}", sample(text))),
        (None, None) => {
            let xs: Result<Vec<f64>, _> = text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|t| !t.is_empty()).map(str::parse::<f64>).collect();
            Some(xs.map_err(|_| format!("expected {w} numbers: {}", sample(text)))?.into_iter().map(Json::from).collect())
        }
    };
    let arr = arr.ok_or_else(|| format!("expected a list of {w} numbers: {}", sample(text)))?;
    if arr.len() != w {
        return Err(format!("expected {w} numbers, the payload has {}: {}", arr.len(), sample(text)));
    }
    arr.iter().map(|x| number_of(x).ok_or_else(|| format!("not a number in the list: {}", sample(&x.to_string())))).collect()
}

/// Several numbers as a payload: one as [`write_number`]; more as a JSON array (in `field`).
pub fn write_numbers(xs: &[f64], field: Option<&str>) -> Vec<u8> {
    if xs.len() == 1 {
        return write_number(xs[0], field);
    }
    let arr = Json::Array(xs.iter().map(|x| if x.is_finite() { json!(x) } else { Json::Null }).collect());
    match field.map(str::trim).filter(|f| !f.is_empty()) {
        None => arr.to_string().into_bytes(),
        Some(f) => {
            let mut v = arr;
            for key in f.replace('[', ".").replace(']', "").rsplit('.').filter(|k| !k.is_empty()) {
                v = json!({ key: v });
            }
            v.to_string().into_bytes()
        }
    }
}

/// The value at a path such as `a.b.0` or `a.b[0]` (array elements counted from 0).
pub fn pick<'a>(v: &'a Json, path: &str) -> Option<&'a Json> {
    let normal = path.replace('[', ".").replace(']', "");
    let mut at = v;
    for key in normal.split('.').filter(|k| !k.is_empty()) {
        at = match at {
            Json::Object(o) => o.get(key)?,
            Json::Array(a) => a.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(at)
}

fn number_of(v: &Json) -> Option<f64> {
    match v {
        Json::Number(n) => n.as_f64(),
        Json::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Json::String(s) => {
            let s = s.trim();
            s.parse::<f64>().ok().or_else(|| match s.to_ascii_lowercase().as_str() {
                "true" | "on" => Some(1.0),
                "false" | "off" => Some(0.0),
                _ => first_number(s),
            })
        }
        _ => None,
    }
}

/// The first number written in `text`, such as 21.5 in "temp 21.5 °C".
fn first_number(text: &str) -> Option<f64> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "on" => return Some(1.0),
        "false" | "off" => return Some(0.0),
        _ => {}
    }
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let starts = b[i].is_ascii_digit() || ((b[i] == b'-' || b[i] == b'+' || b[i] == b'.') && b.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'.'));
        if starts {
            // the longest piece from here that is a number
            let mut end = i + 1;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || matches!(b[end], b'.' | b'-' | b'+')) {
                end += 1;
            }
            for e in (i + 1..=end).rev() {
                if let Ok(x) = text[i..e].parse::<f64>() {
                    if x.is_finite() {
                        return Some(x);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// A short, safe piece of a payload for messages.
fn sample(text: &str) -> String {
    let t: String = text.chars().filter(|c| !c.is_control()).take(60).collect();
    if text.chars().count() > 60 {
        format!("\"{t}…\"")
    } else {
        format!("\"{t}\"")
    }
}

/// `x` as a payload: plain text, or JSON `{ field: x }` (nested for a dotted field).
pub fn write_number(x: f64, field: Option<&str>) -> Vec<u8> {
    let num = if x.is_finite() { json!(x) } else { Json::Null };
    match field.map(str::trim).filter(|f| !f.is_empty()) {
        None => number_text(x).into_bytes(),
        Some(f) => {
            let mut v = num;
            for key in f.replace('[', ".").replace(']', "").rsplit('.').filter(|k| !k.is_empty()) {
                v = json!({ key: v });
            }
            v.to_string().into_bytes()
        }
    }
}

/// The shortest text that reads back as `x`; integers without ".0".
pub fn number_text(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_payloads() {
        assert_eq!(read_number(b" 21.5\n", None), Ok(21.5));
        assert_eq!(read_number(b"temp 21.5 \xc2\xb0C", None), Ok(21.5));
        assert_eq!(read_number(b"-3e2", None), Ok(-300.0));
        assert_eq!(read_number(b"ON", None), Ok(1.0));
        assert_eq!(read_number(b"\"7\"", None), Ok(7.0));
        assert_eq!(read_number(b"v=-.5V", None), Ok(-0.5));
        assert!(read_number(b"{\"t\": 1}", None).unwrap_err().contains("which field"));
        assert!(read_number(b"hello", None).unwrap_err().contains("no number"));
        assert!(read_number(b"\xff\xfe", None).is_err());
    }

    #[test]
    fn fields_of_json() {
        let p = br#"{"sensors":[{"value":1.5},{"value":"2.5 bar"}],"ok":true}"#;
        assert_eq!(read_number(p, Some("sensors.0.value")), Ok(1.5));
        assert_eq!(read_number(p, Some("sensors[1].value")), Ok(2.5));
        assert_eq!(read_number(p, Some("ok")), Ok(1.0));
        assert!(read_number(p, Some("sensors.2.value")).unwrap_err().contains("no field"));
        assert!(read_number(p, Some("sensors")).unwrap_err().contains("not a number"));
        assert!(read_number(b"hello", Some("x")).unwrap_err().contains("not JSON"));
    }

    #[test]
    fn several_numbers() {
        assert_eq!(read_numbers(b"[1, 2.5, true]", None, 3), Ok(vec![1.0, 2.5, 1.0]));
        assert_eq!(read_numbers(br#"{"a":{"v":[3,4]}}"#, Some("a.v"), 2), Ok(vec![3.0, 4.0]));
        assert_eq!(read_numbers(b"1, 2", None, 2), Ok(vec![1.0, 2.0]));
        assert!(read_numbers(b"[1]", None, 2).unwrap_err().contains("expected 2 numbers"));
        assert_eq!(read_numbers(b"7", None, 1), Ok(vec![7.0]));
        assert_eq!(write_numbers(&[1.0, 2.5], None), b"[1.0,2.5]");
        assert_eq!(write_numbers(&[1.0, 2.0], Some("p.q")), br#"{"p":{"q":[1.0,2.0]}}"#);
        assert_eq!(write_numbers(&[4.0], None), b"4");
    }

    #[test]
    fn payloads_of_numbers() {
        assert_eq!(write_number(3.0, None), b"3");
        assert_eq!(write_number(0.25, None), b"0.25");
        assert_eq!(write_number(1.5, Some("heater.duty")), br#"{"heater":{"duty":1.5}}"#);
        assert_eq!(write_number(f64::NAN, Some("x")), br#"{"x":null}"#);
        for x in [0.1, -2.5e-9, 123456.789, 1e300] {
            assert_eq!(read_number(&write_number(x, None), None), Ok(x));
        }
    }
}
