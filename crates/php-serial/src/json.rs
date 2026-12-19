use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use serde_json::{Map, Number, Value as Json};
use sha2::Sha256;

use crate::value::{Key, Value};

const SEALED: &str = "@php";
const SEAL_MAC: &str = "@mac";
const DATE_CLASSES: &[&str] = &[
    "Illuminate\\Support\\Carbon",
    "Carbon\\Carbon",
    "Carbon\\CarbonImmutable",
    "DateTime",
    "DateTimeImmutable",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateKind {
    pub class: String,
    pub zone: String,
}

impl DateKind {
    pub fn carbon(zone: &str) -> Self {
        Self { class: DATE_CLASSES[0].to_owned(), zone: zone.to_owned() }
    }
}

pub type Dates = BTreeMap<String, DateKind>;

pub struct Bridge {
    key: Vec<u8>,
}

impl Bridge {
    pub fn new(key: &[u8]) -> Self {
        Self { key: key.to_vec() }
    }

    fn mac(&self, bytes: &[u8]) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("HMAC accepts keys of any size");
        mac.update(b"php-serial sealed value\0");
        mac.update(bytes);
        hex(&mac.finalize().into_bytes())
    }

    fn seal(&self, value: &Value) -> Json {
        let bytes = crate::ser::serialize(value);
        let mut sealed = Map::new();
        sealed.insert(SEALED.into(), Json::String(STANDARD.encode(&bytes)));
        sealed.insert(SEAL_MAC.into(), Json::String(self.mac(&bytes)));
        Json::Object(sealed)
    }

    fn unseal(&self, object: &Map<String, Json>) -> Option<Value> {
        if object.len() != 2 {
            return None;
        }
        let bytes = STANDARD.decode(object.get(SEALED)?.as_str()?).ok()?;
        let given = object.get(SEAL_MAC)?.as_str()?;
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("HMAC accepts keys of any size");
        mac.update(b"php-serial sealed value\0");
        mac.update(&bytes);
        mac.verify_slice(&unhex(given)?).ok()?;
        crate::de::unserialize(&bytes).ok()
    }

    pub fn to_json(&self, value: &Value, path: &str, dates: &mut Dates) -> Json {
        match value {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(n) => Json::Number((*n).into()),
            Value::Float(f) => Number::from_f64(*f).map_or_else(|| self.seal(value), Json::Number),
            Value::Str(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => Json::String(text.to_owned()),
                Err(_) => self.seal(value),
            },
            Value::Array(entries) => self.entries_to_json(value, entries, path, dates),
            Value::Object { .. } => match date_to_json(value) {
                Some((text, kind)) => {
                    dates.insert(path.to_owned(), kind);
                    Json::String(text)
                }
                None => self.seal(value),
            },
            Value::Custom { .. } | Value::Enum(_) => self.seal(value),
        }
    }

    fn entries_to_json(&self, value: &Value, entries: &[(Key, Value)], path: &str, dates: &mut Dates) -> Json {
        let is_list = entries.iter().enumerate().all(|(i, (key, _))| *key == Key::Int(i as i64));
        if is_list {
            return Json::Array(entries.iter().enumerate().map(|(i, (_, v))| self.to_json(v, &join(path, &i.to_string()), dates)).collect());
        }
        let mut object = Map::new();
        let mut inner = Dates::new();
        for (key, v) in entries {
            let Some(text) = key.to_text() else { return self.seal(value) };
            let json = self.to_json(v, &join(path, &text), &mut inner);
            object.insert(text, json);
        }
        dates.extend(inner);
        Json::Object(object)
    }

    pub fn from_json(&self, json: &Json, path: &str, dates: &Dates) -> Value {
        match json {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => match (n.as_i64(), n.as_f64()) {
                (Some(i), _) => Value::Int(i),
                (None, Some(f)) => Value::Float(f),
                (None, None) => Value::str(&n.to_string()),
            },
            Json::String(text) => match dates.get(path).and_then(|kind| date_from_json(text, kind)) {
                Some(date) => date,
                None => Value::str(text),
            },
            Json::Array(items) => Value::Array(
                items.iter().enumerate().map(|(i, item)| (Key::Int(i as i64), self.from_json(item, &join(path, &i.to_string()), dates))).collect(),
            ),
            Json::Object(object) => {
                if let Some(value) = self.unseal(object) {
                    return value;
                }
                Value::Array(object.iter().map(|(text, item)| (Key::from_text(text), self.from_json(item, &join(path, text), dates))).collect())
            }
        }
    }
}

pub(crate) fn join(path: &str, segment: &str) -> String {
    if path.is_empty() { segment.to_owned() } else { format!("{path}.{segment}") }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn date_to_json(value: &Value) -> Option<(String, DateKind)> {
    let Value::Object { class, props } = value else { return None };
    let class = std::str::from_utf8(class).ok()?;
    if !DATE_CLASSES.contains(&class) || props.len() != 3 {
        return None;
    }
    let date = std::str::from_utf8(value.prop(b"date")?.as_bytes()?).ok()?;
    let zone = std::str::from_utf8(value.prop(b"timezone")?.as_bytes()?).ok()?;
    let kind = match value.prop(b"timezone_type")? {
        Value::Int(1) => offset(zone)?,
        Value::Int(3) => named(zone)?,
        _ => return None,
    };
    let civil: jiff::civil::DateTime = date.parse().ok()?;
    let instant = kind.to_timestamp(civil).ok()?;
    let rendered = kind.to_datetime(instant);
    if rendered != civil {
        return None;
    }
    let text = instant.display_with_offset(kind.to_offset(instant)).to_string();
    Some((text, DateKind { class: class.to_owned(), zone: zone.to_owned() }))
}

fn named(zone: &str) -> Option<TimeZone> {
    if zone == "UTC" { Some(TimeZone::UTC) } else { TimeZone::get(zone).ok() }
}

fn offset(zone: &str) -> Option<TimeZone> {
    let (sign, rest) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => return None,
    };
    let (hours, minutes) = rest.split_once(':')?;
    let seconds = sign * (hours.parse::<i32>().ok()? * 3600 + minutes.parse::<i32>().ok()? * 60);
    Some(TimeZone::fixed(Offset::from_seconds(seconds).ok()?))
}

fn date_from_json(text: &str, kind: &DateKind) -> Option<Value> {
    let instant: Timestamp = text.parse().ok()?;
    let (zone, zone_type) = match offset(&kind.zone) {
        Some(zone) => (zone, 1),
        None => (named(&kind.zone)?, 3),
    };
    let civil = zone.to_datetime(instant);
    let date = format!("{} {:02}:{:02}:{:02}.{:06}", civil.date(), civil.hour(), civil.minute(), civil.second(), civil.subsec_nanosecond() / 1000);
    Some(Value::Object {
        class: kind.class.as_bytes().to_vec(),
        props: vec![
            (Key::Str(b"date".to_vec()), Value::str(&date)),
            (Key::Str(b"timezone_type".to_vec()), Value::Int(zone_type)),
            (Key::Str(b"timezone".to_vec()), Value::str(&kind.zone)),
        ],
    })
}
