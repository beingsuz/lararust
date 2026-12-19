use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Bool,
    Int(&'static str),
    Float,
    Str,
    StrRef,
    Decimal,
    Timestamp,
    Zoned,
    Date,
    Ulid,
    Uuid,
    Ip,
    Json,
    Duration,
    Opt(Box<Ty>),
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Enum(String),
    Model(String),
    Models(String),
    Query(String),
    Unit,
    Infer,
    Other(String),
}

impl Ty {
    pub fn from_rust(text: &str) -> Ty {
        if let Some(inner) = text.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
            return Ty::Opt(Box::new(Ty::from_rust(inner)));
        }
        if let Some(name) = text.strip_prefix("crate::enums::") {
            return Ty::Enum(name.to_owned());
        }
        match text {
            "bool" => Ty::Bool,
            "i64" => Ty::Int("i64"),
            "u64" => Ty::Int("u64"),
            "i32" => Ty::Int("i32"),
            "f64" => Ty::Float,
            "String" | "laravel::crypt::Encrypted<String>" => Ty::Str,
            "laravel::numeric::Decimal" => Ty::Decimal,
            "Timestamp" => Ty::Timestamp,
            "laravel::time::civil::Date" => Ty::Date,
            "laravel::str::Ulid" => Ty::Ulid,
            "laravel::str::Uuid" => Ty::Uuid,
            "std::net::IpAddr" => Ty::Ip,
            "serde_json::Value" => Ty::Json,
            other => Ty::Other(other.to_owned()),
        }
    }

    pub fn base(&self) -> &Ty {
        match self {
            Ty::Opt(inner) => inner.base(),
            other => other,
        }
    }

    pub fn is_opt(&self) -> bool {
        matches!(self, Ty::Opt(_))
    }

    pub fn is_copy(&self) -> bool {
        match self {
            Ty::Bool
            | Ty::Int(_)
            | Ty::Float
            | Ty::StrRef
            | Ty::Timestamp
            | Ty::Date
            | Ty::Ulid
            | Ty::Uuid
            | Ty::Ip
            | Ty::Enum(_)
            | Ty::Unit => true,
            Ty::Opt(inner) => inner.is_copy(),
            _ => false,
        }
    }

    pub fn is_str(&self) -> bool {
        matches!(self, Ty::Str | Ty::StrRef)
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Ty::Int(_) | Ty::Float | Ty::Decimal)
    }

    pub fn owned(&self) -> Ty {
        match self {
            Ty::StrRef => Ty::Str,
            Ty::Opt(inner) => Ty::Opt(Box::new(inner.owned())),
            other => other.clone(),
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Bool => write!(f, "bool"),
            Ty::Int(name) => write!(f, "{name}"),
            Ty::Float => write!(f, "f64"),
            Ty::Str => write!(f, "String"),
            Ty::StrRef => write!(f, "&str"),
            Ty::Decimal => write!(f, "laravel::numeric::Decimal"),
            Ty::Timestamp => write!(f, "Timestamp"),
            Ty::Zoned => write!(f, "laravel::time::ZonedDateTime"),
            Ty::Date => write!(f, "laravel::time::civil::Date"),
            Ty::Ulid => write!(f, "laravel::str::Ulid"),
            Ty::Uuid => write!(f, "laravel::str::Uuid"),
            Ty::Ip => write!(f, "std::net::IpAddr"),
            Ty::Json => write!(f, "serde_json::Value"),
            Ty::Duration => write!(f, "std::time::Duration"),
            Ty::Opt(inner) => write!(f, "Option<{inner}>"),
            Ty::Enum(name) => write!(f, "crate::enums::{name}"),
            Ty::List(inner) => write!(f, "Vec<{inner}>"),
            Ty::Map(k, v) => write!(f, "indexmap::IndexMap<{k}, {v}>"),
            Ty::Model(name) => write!(f, "{name}"),
            Ty::Models(name) => write!(f, "Vec<{name}>"),
            Ty::Query(name) => write!(f, "laravel::db::Builder<{name}>"),
            Ty::Unit => write!(f, "()"),
            Ty::Infer => write!(f, "_"),
            Ty::Other(text) => write!(f, "{text}"),
        }
    }
}
