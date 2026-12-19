use serde::Serialize;
use serde_json::Value;

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\u0022"),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '\'' => out.push_str("\\u0027"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
}

fn encode(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            out.push('"');
            escape(s, out);
            out.push('"');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                encode(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                escape(key, out);
                out.push_str("\":");
                encode(item, out);
            }
            out.push('}');
        }
    }
}

pub fn from(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or(Value::Null);
    let mut json = String::new();
    encode(&value, &mut json);
    match value {
        Value::String(_) => format!("'{}'", &json[1..json.len() - 1]),
        Value::Array(_) | Value::Object(_) if json == "[]" || json == "{}" => json,
        Value::Array(_) | Value::Object(_) => {
            let mut wrapped = String::new();
            escape(&json, &mut wrapped);
            format!("JSON.parse('{wrapped}')")
        }
        _ => json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_laravel_js_from() {
        assert_eq!(from(&serde_json::json!({"recordKey": "11"})), "JSON.parse('{\\u0022recordKey\\u0022:\\u002211\\u0022}')");
        assert_eq!(from(&"http://x/admin"), "'http:\\/\\/x\\/admin'");
        assert_eq!(from(&Option::<String>::None), "null");
        assert_eq!(from(&vec!["image/*"]), "JSON.parse('[\\u0022image\\\\\\/*\\u0022]')");
        assert_eq!(from(&Vec::<String>::new()), "[]");
    }
}
