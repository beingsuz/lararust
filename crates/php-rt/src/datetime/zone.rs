use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::abbr::{FALLBACK_MAP, TIMEZONE_MAP};

#[derive(Clone, Debug)]
pub struct Tz {
    pub name: Arc<str>,
    pub zone: TimeZone,
}

pub struct OffsetInfo {
    pub offset: i64,
    pub is_dst: bool,
    pub abbr: String,
    pub transition: i64,
}

static CACHE: RwLock<Option<HashMap<String, Option<TimeZone>>>> = RwLock::new(None);

fn lookup(name: &str) -> Option<TimeZone> {
    let key = name.to_ascii_lowercase();
    if let Some(found) = CACHE.read().expect("tz cache").as_ref().and_then(|m| m.get(&key).cloned()) {
        return found;
    }
    let zone = if key == "utc" { Some(TimeZone::UTC) } else { jiff::tz::db().get(name).ok() };
    CACHE.write().expect("tz cache").get_or_insert_with(HashMap::new).insert(key, zone.clone());
    zone
}

pub fn find(name: &str) -> Option<Tz> {
    if name.is_empty() || name.len() > 64 || name.contains(char::is_whitespace) {
        return None;
    }
    lookup(name).map(|zone| Tz { name: Arc::from(name), zone })
}

fn timestamp(ts: i64) -> Timestamp {
    let clamped = ts.clamp(Timestamp::MIN.as_second(), Timestamp::MAX.as_second());
    Timestamp::from_second(clamped).unwrap_or(Timestamp::UNIX_EPOCH)
}

pub fn offset_info(tz: &Tz, ts: i64) -> OffsetInfo {
    let at = timestamp(ts);
    let info = tz.zone.to_offset_info(at);
    let transition = tz
        .zone
        .preceding(timestamp(ts.saturating_add(1)))
        .next()
        .map_or(i64::MIN, |t| t.timestamp().as_second());
    OffsetInfo {
        offset: i64::from(info.offset().seconds()),
        is_dst: info.dst().is_dst(),
        abbr: info.abbreviation().to_owned(),
        transition,
    }
}

pub fn transitions(tz: &Tz, after: i64, before: i64) -> Vec<(i64, OffsetInfo)> {
    let mut out = Vec::new();
    for t in tz.zone.following(timestamp(after)) {
        let ts = t.timestamp().as_second();
        if ts >= before || out.len() > 10_000 {
            break;
        }
        out.push((
            ts,
            OffsetInfo {
                offset: i64::from(t.offset().seconds()),
                is_dst: t.dst().is_dst(),
                abbr: t.abbreviation().to_owned(),
                transition: ts,
            },
        ));
    }
    out
}

fn abbr_search(word: &str, gmtoffset: i64, isdst: i64) -> Option<(&'static str, i64, i64, &'static str)> {
    let lower = word.to_ascii_lowercase();
    if lower == "utc" || lower == "gmt" {
        return Some(("utc", 0, 0, "UTC"));
    }
    let mut first = None;
    for entry in TIMEZONE_MAP.iter().filter(|e| e.0 == lower) {
        if first.is_none() {
            first = Some(*entry);
            if gmtoffset == -1 {
                return first;
            }
        }
        if entry.2 == gmtoffset {
            return Some(*entry);
        }
    }
    if first.is_some() {
        return first;
    }
    FALLBACK_MAP.iter().find(|e| e.2 == gmtoffset && e.1 == isdst).copied()
}

pub fn abbreviation(word: &str) -> Option<(i64, i64)> {
    abbr_search(word, -1, 0).map(|(_, dst, offset, _)| (dst, offset))
}

pub fn id_from_abbr(word: &str, gmtoffset: i64, isdst: i64) -> Option<&'static str> {
    abbr_search(word, gmtoffset, isdst).map(|e| e.3).filter(|id| !id.is_empty())
}

pub fn identifiers() -> Vec<String> {
    const REGIONS: [&str; 10] =
        ["Africa/", "America/", "Antarctica/", "Arctic/", "Asia/", "Atlantic/", "Australia/", "Europe/", "Indian/", "Pacific/"];
    let mut names: Vec<String> = jiff::tz::db()
        .available()
        .map(|n| n.as_str().to_owned())
        .filter(|n| REGIONS.iter().any(|r| n.starts_with(r)))
        .collect();
    names.push("UTC".into());
    names.sort();
    names.dedup();
    names
}
