use laravel::time::{Timestamp, ZonedDateTime, civil, fmt::strtime, tz::TimeZone};
use serde_json::{Map, Value, json};

use crate::synth::{split, tuple};
use crate::wire::{Wire, WireError};

const ATOM: &str = "%Y-%m-%dT%H:%M:%S%:z";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CarbonType {
    Native,
    NativeImmutable,
    Carbon,
    CarbonImmutable,
    #[default]
    Illuminate,
}

impl CarbonType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::NativeImmutable => "nativeImmutable",
            Self::Carbon => "carbon",
            Self::CarbonImmutable => "carbonImmutable",
            Self::Illuminate => "illuminate",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Native, Self::NativeImmutable, Self::Carbon, Self::CarbonImmutable, Self::Illuminate]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Carbon<T = ZonedDateTime> {
    pub value: T,
    pub kind: CarbonType,
}

impl<T> Carbon<T> {
    pub const fn new(value: T, kind: CarbonType) -> Self {
        Self { value, kind }
    }
}

pub trait DateValue: Sized + Send + Sync {
    fn to_atom(&self) -> String;

    fn from_zoned(zoned: ZonedDateTime) -> Self;
}

impl DateValue for ZonedDateTime {
    fn to_atom(&self) -> String {
        self.strftime(ATOM).to_string()
    }

    fn from_zoned(zoned: ZonedDateTime) -> Self {
        zoned
    }
}

impl DateValue for Timestamp {
    fn to_atom(&self) -> String {
        self.to_zoned_datetime(TimeZone::UTC).strftime(ATOM).to_string()
    }

    fn from_zoned(zoned: ZonedDateTime) -> Self {
        zoned.timestamp()
    }
}

impl DateValue for civil::Date {
    fn to_atom(&self) -> String {
        self.to_datetime(civil::Time::midnight()).strftime("%Y-%m-%dT%H:%M:%S+00:00").to_string()
    }

    fn from_zoned(zoned: ZonedDateTime) -> Self {
        zoned.date()
    }
}

pub fn parse(text: &str) -> Result<ZonedDateTime, WireError> {
    let text = text.trim();
    let invalid = WireError::Type("a date");
    if let Ok(parsed) = strtime::parse(ATOM, text) {
        return parsed.to_zoned_datetime().map_err(|_| invalid);
    }
    if let Ok(timestamp) = text.parse::<Timestamp>() {
        return Ok(timestamp.to_zoned_datetime(TimeZone::UTC));
    }
    if let Ok(datetime) = text.replacen(' ', "T", 1).parse::<civil::DateTime>() {
        return datetime.to_zoned_datetime(TimeZone::UTC).map_err(|_| invalid);
    }
    let date: civil::Date = text.parse().map_err(|_| invalid)?;
    date.to_zoned_datetime(TimeZone::UTC).map_err(|_| WireError::Type("a date"))
}

fn plain_date<T: DateValue>(value: Value) -> Result<T, WireError> {
    match split(value).0 {
        Value::Null => Err(WireError::Empty),
        Value::String(s) if s.is_empty() => Err(WireError::Empty),
        Value::String(s) => parse(&s).map(T::from_zoned),
        _ => Err(WireError::Type("a date")),
    }
}

fn meta(kind: CarbonType) -> Map<String, Value> {
    [("type".to_owned(), json!(kind.name()))].into_iter().collect()
}

impl<T: DateValue> Wire for Carbon<T> {
    fn dehydrate(&self) -> Value {
        tuple("cbn", Value::String(self.value.to_atom()), meta(self.kind))
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        let (_, meta) = split(value.clone());
        let kind = match meta.get("type").and_then(Value::as_str) {
            Some(name) => CarbonType::from_name(name).ok_or(WireError::Type("a valid DateTime type"))?,
            None => CarbonType::default(),
        };
        Ok(Self { value: plain_date(value)?, kind })
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        Self::hydrate(value)
    }

    fn update(&mut self, path: &[&str], value: Value) -> Result<(), WireError> {
        if !path.is_empty() {
            return Err(WireError::Path(path.join(".")));
        }
        self.value = plain_date(value)?;
        Ok(())
    }
}

macro_rules! dates {
    ($($ty:ty),*) => {$(
        impl Wire for $ty {
            fn dehydrate(&self) -> Value {
                tuple("cbn", Value::String(self.to_atom()), meta(CarbonType::Illuminate))
            }

            fn hydrate(value: Value) -> Result<Self, WireError> {
                plain_date(value)
            }

            fn from_plain(value: Value) -> Result<Self, WireError> {
                plain_date(value)
            }
        }
    )*};
}

dates!(Timestamp, ZonedDateTime, civil::Date);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::php_json::encode;

    #[test]
    fn dates_match_php_carbon_synth() {
        let created: Timestamp = "2026-11-01T10:00:00Z".parse().unwrap();
        assert_eq!(encode(&created.dehydrate()), r#"["2026-11-01T10:00:00+00:00",{"type":"illuminate","s":"cbn"}]"#);
        let due: civil::Date = "2026-12-20".parse().unwrap();
        assert_eq!(encode(&due.dehydrate()), r#"["2026-12-20T00:00:00+00:00",{"type":"illuminate","s":"cbn"}]"#);
        assert_eq!(Timestamp::hydrate(created.dehydrate()).unwrap(), created);
        let shifted = Carbon::<ZonedDateTime>::hydrate(json!(["2026-11-01T10:00:00-05:00", {"type": "carbon", "s": "cbn"}])).unwrap();
        assert_eq!(encode(&shifted.dehydrate()), r#"["2026-11-01T10:00:00-05:00",{"type":"carbon","s":"cbn"}]"#);
        assert_eq!(Option::<Timestamp>::from_plain(json!("")).unwrap(), None);
        assert_eq!(Timestamp::from_plain(json!("2026-01-02")).unwrap().to_string(), "2026-01-02T00:00:00Z");
        assert_eq!(Timestamp::from_plain(json!("2026-01-02 05:06:07")).unwrap().to_string(), "2026-01-02T05:06:07Z");
    }
}
