#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Int(i64),
    Str(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    Array(Vec<(Key, Value)>),
    Object { class: Vec<u8>, props: Vec<(Key, Value)> },
    Custom { class: Vec<u8>, data: Vec<u8> },
    Enum(Vec<u8>),
}

impl Key {
    pub fn from_text(text: &str) -> Self {
        match canonical_int(text) {
            Some(n) => Key::Int(n),
            None => Key::Str(text.as_bytes().to_vec()),
        }
    }

    pub fn to_text(&self) -> Option<String> {
        match self {
            Key::Int(n) => Some(n.to_string()),
            Key::Str(bytes) => String::from_utf8(bytes.clone()).ok(),
        }
    }
}

fn canonical_int(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" && !text.starts_with('-') || !digits.starts_with('0'));
    if canonical { text.parse().ok() } else { None }
}

impl Value {
    pub fn str(text: &str) -> Self {
        Value::Str(text.as_bytes().to_vec())
    }

    pub fn prop(&self, name: &[u8]) -> Option<&Value> {
        match self {
            Value::Object { props, .. } | Value::Array(props) => {
                props.iter().find(|(key, _)| matches!(key, Key::Str(k) if k == name)).map(|(_, v)| v)
            }
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Str(bytes) => Some(bytes),
            _ => None,
        }
    }
}
