use super::calendar::UNSET;
use super::time::{Rel, Time, ZONE_ABBR, ZONE_ID, ZONE_OFFSET};
use super::zone;
use crate::class::{class, put};
use crate::{Error, Result, Value};

const NATIVE: [&str; 5] = ["DateTime", "DateTimeImmutable", "DateTimeZone", "DateInterval", "DatePeriod"];

pub fn uninitialized(class_name: &str) -> Error {
    let suffix = "has not been correctly initialized by calling parent::__construct() in its constructor";
    if NATIVE.iter().any(|n| n.eq_ignore_ascii_case(class_name)) {
        return Error::of("DateObjectError", format!("Object of type {class_name} {suffix}"));
    }
    let base = crate::class::ancestry(class_name).into_iter().map(|d| d.name).find(|n| NATIVE.contains(n)).unwrap_or("DateTime");
    Error::of("DateObjectError", format!("Object of type {class_name} (inheriting {base}) {suffix}"))
}

fn class_of(value: &Value) -> String {
    value.object().map_or_else(|| "DateTime".to_owned(), |o| o.class().to_owned())
}

pub fn load(value: &Value) -> Result<Time> {
    let zone_type = value.prop("__tzt");
    if zone_type.is_null() {
        return Err(uninitialized(&class_of(value)));
    }
    let fields = value.prop("__f");
    let field = |i: i64| fields.index(i).to_int();
    let mut t = Time {
        y: field(0),
        m: field(1),
        d: field(2),
        h: field(3),
        i: field(4),
        s: field(5),
        us: value.prop("__us").to_int(),
        sse: value.prop("__ts").to_int(),
        z: value.prop("__z").to_int(),
        dst: value.prop("__dst").to_int(),
        zone_type: zone_type.to_int() as u8,
        is_localtime: true,
        have_zone: 1,
        relative: Rel::new(),
        ..Time::default()
    };
    let name = value.prop("__tz").to_php_string();
    match t.zone_type {
        ZONE_ID => t.tz = zone::find(&name),
        ZONE_ABBR => t.abbr = Some(name),
        _ => {}
    }
    Ok(t)
}

pub fn store(value: &Value, t: &Time) {
    put(value, "__ts", Value::Int(t.sse));
    put(value, "__us", Value::Int(t.us));
    put(value, "__f", Value::from(vec![Value::Int(t.y), Value::Int(t.m), Value::Int(t.d), Value::Int(t.h), Value::Int(t.i), Value::Int(t.s)]));
    put(value, "__tzt", Value::Int(i64::from(t.zone_type)));
    put(value, "__z", Value::Int(t.z));
    put(value, "__dst", Value::Int(t.dst));
    let name = match t.zone_type {
        ZONE_ID => t.tz_name().to_owned(),
        ZONE_ABBR => t.abbr.clone().unwrap_or_default(),
        _ => String::new(),
    };
    put(value, "__tz", Value::Str(name));
}

pub async fn new_object(class_name: &str, t: &Time) -> Result<Value> {
    let def = class(class_name).ok_or_else(|| Error::of("Error", format!("Class \"{class_name}\" not found")))?;
    let object = crate::class::bare(def).await?;
    store(&object, t);
    Ok(object)
}

#[derive(Clone, Debug)]
pub struct ZoneSpec {
    pub zone_type: u8,
    pub tz: Option<zone::Tz>,
    pub abbr: String,
    pub offset: i64,
    pub dst: i64,
}

impl ZoneSpec {
    pub fn of_time(t: &Time) -> ZoneSpec {
        ZoneSpec {
            zone_type: t.zone_type,
            tz: t.tz.clone(),
            abbr: t.abbr.clone().unwrap_or_default(),
            offset: t.z,
            dst: t.dst,
        }
    }

    pub fn name(&self) -> String {
        match self.zone_type {
            ZONE_ID => self.tz.as_ref().map_or_else(String::new, |t| t.name.to_string()),
            ZONE_ABBR => self.abbr.clone(),
            _ => super::format::offset_name(self.offset),
        }
    }
}

pub fn load_zone(value: &Value) -> Result<ZoneSpec> {
    let zone_type = value.prop("__tzt");
    if zone_type.is_null() {
        return Err(uninitialized(&class_of(value)));
    }
    let zone_type = zone_type.to_int() as u8;
    let name = value.prop("__tz").to_php_string();
    Ok(ZoneSpec {
        zone_type,
        tz: if zone_type == ZONE_ID { zone::find(&name) } else { None },
        abbr: if zone_type == ZONE_ABBR { name } else { String::new() },
        offset: value.prop("__z").to_int(),
        dst: value.prop("__dst").to_int(),
    })
}

pub fn store_zone(value: &Value, spec: &ZoneSpec) {
    put(value, "__tzt", Value::Int(i64::from(spec.zone_type)));
    let name = match spec.zone_type {
        ZONE_ID => spec.name(),
        ZONE_ABBR => spec.abbr.clone(),
        _ => String::new(),
    };
    put(value, "__tz", Value::Str(name));
    put(value, "__z", Value::Int(spec.offset));
    put(value, "__dst", Value::Int(spec.dst));
}

pub async fn new_zone(spec: &ZoneSpec) -> Result<Value> {
    let def = class("DateTimeZone").ok_or_else(|| Error::of("Error", "Class \"DateTimeZone\" not found"))?;
    let object = crate::class::bare(def).await?;
    store_zone(&object, spec);
    Ok(object)
}

pub fn apply_zone(t: &mut Time, spec: &ZoneSpec) {
    match spec.zone_type {
        ZONE_OFFSET => t.set_timezone_from_offset(spec.offset),
        ZONE_ABBR => t.set_timezone_from_abbr(&spec.abbr, spec.offset, spec.dst),
        _ => {
            if let Some(tz) = &spec.tz {
                t.set_timezone(tz);
            }
        }
    }
}

pub fn load_interval(value: &Value) -> Result<(Rel, bool)> {
    if value.prop("__wall").is_null() {
        return Err(uninitialized(&class_of(value)));
    }
    let days = value.prop("days");
    let rel = Rel {
        y: value.prop("y").to_int(),
        m: value.prop("m").to_int(),
        d: value.prop("d").to_int(),
        h: value.prop("h").to_int(),
        i: value.prop("i").to_int(),
        s: value.prop("s").to_int(),
        us: (value.prop("f").to_float() * 1_000_000.0).round() as i64,
        invert: value.prop("invert").truthy(),
        days: if matches!(days, Value::Bool(false) | Value::Null) { UNSET } else { days.to_int() },
        weekday: value.prop("__wd").to_int(),
        weekday_behavior: value.prop("__wb").to_int(),
        first_last_day_of: value.prop("__fl").to_int(),
        special_type: value.prop("__st").to_int(),
        special_amount: value.prop("__sa").to_int(),
        have_weekday_relative: value.prop("__hw").truthy(),
        have_special_relative: value.prop("__hs").truthy(),
    };
    Ok((rel, value.prop("__wall").truthy()))
}

pub fn store_interval(value: &Value, rel: &Rel, wall: bool, from_string: Option<&str>) {
    put(value, "y", Value::Int(rel.y));
    put(value, "m", Value::Int(rel.m));
    put(value, "d", Value::Int(rel.d));
    put(value, "h", Value::Int(rel.h));
    put(value, "i", Value::Int(rel.i));
    put(value, "s", Value::Int(rel.s));
    put(value, "f", Value::Float(rel.us as f64 / 1_000_000.0));
    put(value, "invert", Value::Int(i64::from(rel.invert)));
    put(value, "days", if rel.days == UNSET { Value::Bool(false) } else { Value::Int(rel.days) });
    put(value, "from_string", Value::Bool(from_string.is_some()));
    if let Some(text) = from_string {
        put(value, "date_string", Value::from(text));
    }
    put(value, "__wd", Value::Int(rel.weekday));
    put(value, "__wb", Value::Int(rel.weekday_behavior));
    put(value, "__fl", Value::Int(rel.first_last_day_of));
    put(value, "__st", Value::Int(rel.special_type));
    put(value, "__sa", Value::Int(rel.special_amount));
    put(value, "__hw", Value::Bool(rel.have_weekday_relative));
    put(value, "__hs", Value::Bool(rel.have_special_relative));
    put(value, "__wall", Value::Bool(wall));
}

pub async fn new_interval(rel: &Rel, wall: bool, from_string: Option<&str>) -> Result<Value> {
    let def = class("DateInterval").ok_or_else(|| Error::of("Error", "Class \"DateInterval\" not found"))?;
    let object = crate::class::bare(def).await?;
    store_interval(&object, rel, wall, from_string);
    Ok(object)
}
