use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use php_rt::{BoxFuture, Error, Object, ObjectRef, Result, Value};

use crate::datetime::{DAY_NAMES, MONTH_NAMES, Moment, days_in_month, format_offset};
use crate::util::CARBON_CLASS;
use crate::{carbon_diff, carbon_ops, carbon_query, date_format};

static TEST_NOW: Mutex<Option<i64>> = Mutex::new(None);

pub fn set_test_now(secs: Option<i64>) {
    *TEST_NOW.lock().expect("test now lock") = secs;
}

pub fn test_now() -> Option<i64> {
    *TEST_NOW.lock().expect("test now lock")
}

pub fn now_moment() -> Moment {
    if let Some(ts) = test_now() {
        return Moment::utc(ts, 0);
    }
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Moment::utc(elapsed.as_secs() as i64, i64::from(elapsed.subsec_micros()))
}

pub fn now_millis() -> u64 {
    let m = now_moment();
    (m.ts as u64) * 1000 + (m.micro as u64) / 1000
}

pub struct Carbon {
    moment: Mutex<Moment>,
    me: Weak<Carbon>,
}

impl Carbon {
    pub fn make(moment: Moment) -> Value {
        let arc = Arc::new_cyclic(|me| Carbon { moment: Mutex::new(moment), me: me.clone() });
        Value::Object(ObjectRef(arc))
    }

    pub fn moment(&self) -> Moment {
        self.moment.lock().expect("carbon lock").clone()
    }

    pub fn replace(&self, moment: Moment) {
        *self.moment.lock().expect("carbon lock") = moment;
    }

    pub fn this(&self) -> Value {
        match self.me.upgrade() {
            Some(arc) => Value::Object(ObjectRef(arc)),
            None => Carbon::make(self.moment()),
        }
    }

    pub fn format(&self, pattern: &str) -> String {
        date_format::format(&self.moment(), pattern)
    }
}

pub fn moment_of(value: &Value) -> Option<Moment> {
    match value {
        Value::Object(o) if o.class() == CARBON_CLASS => Some(Moment {
            ts: o.get("timestamp").to_int(),
            micro: o.get("micro").to_int(),
            offset: o.get("offset").to_int(),
            zone: o.get("timezoneName").to_php_string(),
        }),
        _ => None,
    }
}

pub fn carbon_from_timestamp(secs: i64) -> Value {
    Carbon::make(Moment { ts: secs, micro: 0, offset: 0, zone: "+00:00".into() })
}

pub fn invalid_format(message: String) -> Error {
    Error::of("Carbon\\Exceptions\\InvalidFormatException", message)
}

impl Object for Carbon {
    fn class(&self) -> &str {
        CARBON_CLASS
    }

    fn get(&self, name: &str) -> Value {
        property(&self.moment(), name)
    }

    fn set(&self, name: &str, value: Value) -> Result<()> {
        carbon_ops::set_property(self, name, &value)
    }

    fn to_string(&self) -> Option<String> {
        Some(self.format("Y-m-d H:i:s"))
    }

    fn to_array(&self) -> Option<Value> {
        None
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { dispatch(self, method, args) })
    }
}

fn dispatch(c: &Carbon, method: &str, a: Vec<Value>) -> Result<Value> {
    if let Some(r) = carbon_ops::call(c, method, &a) {
        return r;
    }
    if let Some(r) = carbon_query::call(c, method, &a) {
        return r;
    }
    if let Some(r) = carbon_diff::call(c, method, &a) {
        return r;
    }
    Err(Error::of(
        "BadMethodCallException",
        format!("Method {CARBON_CLASS}::{method} does not exist."),
    ))
}

fn property(m: &Moment, name: &str) -> Value {
    let f = m.fields();
    match name {
        "year" => Value::Int(f.year),
        "month" => Value::Int(f.month),
        "day" | "dayOfMonth" => Value::Int(f.day),
        "hour" => Value::Int(f.hour),
        "minute" => Value::Int(f.minute),
        "second" => Value::Int(f.second),
        "micro" | "microsecond" => Value::Int(m.micro),
        "milli" | "millisecond" => Value::Int(m.micro / 1000),
        "timestamp" => Value::Int(m.ts),
        "offset" => Value::Int(m.offset),
        "offsetHours" => Value::Int(m.offset / 3600),
        "dayOfWeek" => Value::Int(f.weekday()),
        "dayOfWeekIso" | "isoWeekday" => Value::Int(f.iso_weekday()),
        "dayOfYear" => Value::Int(f.day_of_year() + 1),
        "daysInMonth" => Value::Int(days_in_month(f.year, f.month)),
        "weekOfYear" | "isoWeek" => Value::Int(f.iso_week_and_year().0),
        "weekYear" | "isoWeekYear" => Value::Int(f.iso_week_and_year().1),
        "quarter" => Value::Int(f.quarter()),
        "century" => Value::Int((f.year - 1) / 100 + 1),
        "englishDayOfWeek" | "dayName" => Value::from(DAY_NAMES[f.weekday() as usize]),
        "shortEnglishDayOfWeek" | "shortDayName" => Value::from(&DAY_NAMES[f.weekday() as usize][..3]),
        "englishMonth" | "monthName" => Value::from(MONTH_NAMES[(f.month - 1) as usize]),
        "shortEnglishMonth" | "shortMonthName" => Value::from(&MONTH_NAMES[(f.month - 1) as usize][..3]),
        "timezone" | "tz" | "timezoneName" | "tzName" => Value::Str(m.zone.clone()),
        "timezoneAbbreviatedName" | "tzAbbrName" => Value::Str(date_format::format(m, "T")),
        "offsetString" => Value::Str(format_offset(m.offset, true)),
        "age" => Value::Int(age_of(m)),
        "dst" | "isDST" => Value::Bool(false),
        "utc" => Value::Bool(m.offset == 0),
        _ => Value::Null,
    }
}

fn age_of(m: &Moment) -> i64 {
    let born = m.fields();
    let today = now_moment().fields();
    let mut years = today.year - born.year;
    if (today.month, today.day) < (born.month, born.day) {
        years -= 1;
    }
    years
}
