mod canonical_zones;
mod abbr;
pub mod calendar;
mod classes;
mod format;
mod from_format;
mod functions;
mod interval;
mod period;
mod scan;
mod serialize;
mod state;
mod time;
mod timezone_class;
mod zone;

use std::cmp::Ordering;
use std::sync::{Mutex, RwLock};

pub use functions::{
    checkdate, date, date_default_timezone_get, date_default_timezone_set, date_parse, date_parse_from_format,
    format_timestamp, gmdate, gmmktime, mktime, strtotime, strtotime_at, timezone_identifiers_list, timezone_name_from_abbr,
};

use crate::Value;
use scan::Errors;
use zone::Tz;

static DEFAULT_TZ: RwLock<Option<Tz>> = RwLock::new(None);
static LAST_ERRORS: Mutex<Option<Errors>> = Mutex::new(None);

pub fn default_timezone() -> String {
    default_tz().name.to_string()
}

pub fn set_default_timezone(name: &str) -> bool {
    match zone::find(name) {
        Some(tz) => {
            *DEFAULT_TZ.write().expect("default tz") = Some(tz);
            true
        }
        None => false,
    }
}

fn default_tz() -> Tz {
    if let Some(tz) = DEFAULT_TZ.read().expect("default tz").clone() {
        return tz;
    }
    zone::find("UTC").expect("UTC zone")
}

fn set_last_errors(errors: Option<Errors>) {
    *LAST_ERRORS.lock().expect("last errors") = errors.filter(|e| !e.errors.is_empty() || !e.warnings.is_empty());
}

fn last_errors() -> Option<Errors> {
    LAST_ERRORS.lock().expect("last errors").clone()
}

pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    let (Value::Object(x), Value::Object(y)) = (a, b) else { return None };
    if !x.instance_of("DateTimeInterface") || !y.instance_of("DateTimeInterface") {
        return None;
    }
    let (left, right) = (state::load(a).ok()?, state::load(b).ok()?);
    Some(left.compare(&right))
}

pub fn register() {
    classes::register();
    timezone_class::register();
    period::register();
}
