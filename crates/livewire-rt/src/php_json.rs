use std::fmt::Write;

use serde_json::{Map, Value};

pub fn encode(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value);
    out
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(out, n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => write_list(out, items.iter()),
        Value::Object(map) if is_list(map) => write_list(out, map.values()),
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            }
            out.push('}');
        }
    }
}

fn write_list<'a>(out: &mut String, items: impl Iterator<Item = &'a Value>) {
    out.push('[');
    for (i, item) in items.enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_value(out, item);
    }
    out.push(']');
}

fn is_list(map: &Map<String, Value>) -> bool {
    map.keys().enumerate().all(|(i, key)| key.parse::<usize>().is_ok_and(|k| k == i) && (key == "0" || !key.starts_with('0')))
}

fn write_number(out: &mut String, n: &serde_json::Number) {
    if n.is_f64() {
        let f = n.as_f64().unwrap_or_default();
        if f == 0.0 {
            out.push('0');
            return;
        }
        let text = n.to_string();
        match text.split_once('e') {
            Some((mantissa, exponent)) => {
                out.push_str(mantissa);
                if !mantissa.contains('.') {
                    out.push_str(".0");
                }
                out.push('e');
                if !exponent.starts_with(['-', '+']) {
                    out.push('+');
                }
                out.push_str(exponent);
            }
            None => out.push_str(text.strip_suffix(".0").unwrap_or(&text)),
        }
    } else {
        out.push_str(&n.to_string());
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7f => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::encode;

    #[test]
    fn matches_php_json_encode() {
        assert_eq!(
            encode(&json!({"a": "x/y", "b": "\u{e9}\u{1f600}", "c": [], "d": {}})),
            r#"{"a":"x\/y","b":"\u00e9\ud83d\ude00","c":[],"d":[]}"#
        );
        assert_eq!(encode(&json!({"0": 1, "1": 2})), "[1,2]");
        assert_eq!(encode(&json!({"1": 1})), r#"{"1":1}"#);
        assert_eq!(encode(&json!([1.5, 2.0, 1e25, 0.1, 0.0, 1e-7])), "[1.5,2,1.0e+25,0.1,0,1.0e-7]");
        assert_eq!(encode(&json!("\u{7f}")), "\"\u{7f}\"");
    }
}
