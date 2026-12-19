use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Number {
    #[default]
    Empty,
    Value(serde_json::Number),
    Text(String),
}

impl Number {
    pub fn of(value: impl Into<serde_json::Number>) -> Self {
        Number::Value(value.into())
    }

    pub fn of_f64(value: f64) -> Self {
        match serde_json::Number::from_f64(value) {
            Some(_) if value.fract() == 0.0 && value.abs() < 9.0e15 => Number::Value(serde_json::Number::from(value as i64)),
            Some(n) => Number::Value(n),
            None => Number::Empty,
        }
    }

    pub fn of_decimal(value: &impl ToString) -> Self {
        let text = value.to_string();
        match text.parse::<f64>() {
            Ok(n) if text.parse::<i64>().is_ok() => Number::Value(serde_json::Number::from(n as i64)),
            Ok(n) => serde_json::Number::from_f64(n).map_or(Number::Text(text), Number::Value),
            Err(_) => Number::Text(text),
        }
    }

    pub fn text(&self) -> Option<String> {
        match self {
            Number::Empty => None,
            Number::Value(n) => Some(n.to_string()),
            Number::Text(s) => Some(s.clone()),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text().is_none_or(|t| t.trim().is_empty())
    }

    pub fn parse<T: std::str::FromStr>(&self) -> Option<T> {
        let text = self.text()?;
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        text.parse().ok()
    }

    pub fn cast(&self) -> Value {
        let Some(text) = self.text() else { return Value::Null };
        if text.trim().is_empty() {
            return Value::Null;
        }
        match php_number(&text) {
            Some(n) if n.fract() == 0.0 && n.abs() < 9.0e15 && !text.contains(['.', 'e', 'E']) => Value::from(n as i64),
            Some(n) => serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number),
            None => Value::String(text),
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Number::Empty => Value::Null,
            Number::Value(n) => Value::Number(n.clone()),
            Number::Text(s) => Value::String(s.clone()),
        }
    }
}

pub fn php_number(text: &str) -> Option<f64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']).trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let body = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits(whole) || !digits(fraction) {
        return None;
    }
    if let Some(exponent) = exponent {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if exponent.is_empty() || !digits(exponent) {
            return None;
        }
    }
    trimmed.parse().ok()
}

impl Serialize for Number {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(deserializer)? {
            Value::Null => Number::Empty,
            Value::Number(n) => Number::Value(n),
            Value::String(s) => Number::Text(s),
            Value::Bool(b) => Number::Value(serde_json::Number::from(u8::from(b))),
            _ => return Err(serde::de::Error::custom("expected a number")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_php_is_numeric() {
        for ok in ["21", " 5.5", "5.5 ", "-1", "+2", ".5", "5.", "1e3", "1E-2"] {
            assert!(php_number(ok).is_some(), "{ok}");
        }
        for bad in ["", "abc", "1,5", "inf", "NaN", "0x1A", "1e", ".", "--1"] {
            assert!(php_number(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn keeps_the_wire_type_of_the_state() {
        assert_eq!(serde_json::to_value(Number::of_f64(10.0)).unwrap(), serde_json::json!(10));
        assert_eq!(serde_json::to_value(Number::of_f64(5.5)).unwrap(), serde_json::json!(5.5));
        assert_eq!(serde_json::to_value(Number::of_decimal(&"21")).unwrap(), serde_json::json!(21));
        assert_eq!(serde_json::from_value::<Number>(serde_json::json!("21")).unwrap(), Number::Text("21".into()));
        assert_eq!(Number::Text(" 7 ".into()).parse::<i64>(), Some(7));
        assert_eq!(Number::Text("150".into()).cast(), serde_json::json!(150));
        assert_eq!(Number::Text("2.5".into()).cast(), serde_json::json!(2.5));
        assert_eq!(Number::Text(String::new()).cast(), serde_json::Value::Null);
    }
}
