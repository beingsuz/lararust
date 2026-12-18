use super::calendar::valid_date;
use super::time::{Time, ZONE_ID};
use super::{default_tz, format, scan};
use crate::{Error, Result, Value, arg};

fn optional_int(args: &[Value], i: usize) -> Option<i64> {
    match args.get(i) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.to_int()),
    }
}

fn require(name: &str, args: &[Value], min: usize) -> Result<()> {
    if args.len() < min {
        let noun = if min == 1 { "argument" } else { "arguments" };
        return Err(Error::of("ArgumentCountError", format!("{name}() expects at least {min} {noun}, {} given", args.len())));
    }
    Ok(())
}

pub fn local_time(ts: i64) -> Time {
    let mut t = Time { tz: Some(default_tz()), zone_type: ZONE_ID, ..Time::default() };
    t.unixtime_to_local(ts);
    t
}

pub fn format_timestamp(pattern: &str, ts: i64, localtime: bool) -> String {
    if localtime {
        format::format(pattern, &local_time(ts), true)
    } else {
        let mut t = Time::default();
        t.unixtime_to_gmt(ts);
        format::format(pattern, &t, false)
    }
}

pub fn date(args: &[Value]) -> Result<Value> {
    require("date", args, 1)?;
    let ts = optional_int(args, 1).unwrap_or_else(|| crate::clock::now().0);
    Ok(Value::Str(format_timestamp(&arg(args, 0).to_php_string(), ts, true)))
}

pub fn gmdate(args: &[Value]) -> Result<Value> {
    require("gmdate", args, 1)?;
    let ts = optional_int(args, 1).unwrap_or_else(|| crate::clock::now().0);
    Ok(Value::Str(format_timestamp(&arg(args, 0).to_php_string(), ts, false)))
}

fn make_time(name: &str, args: &[Value], gmt: bool) -> Result<Value> {
    require(name, args, 1)?;
    let now = crate::clock::now().0;
    let mut t = if gmt {
        let mut t = Time::default();
        t.unixtime_to_gmt(now);
        t
    } else {
        local_time(now)
    };
    t.h = arg(args, 0).to_int();
    if let Some(i) = optional_int(args, 1) {
        t.i = i;
    }
    if let Some(s) = optional_int(args, 2) {
        t.s = s;
    }
    if let Some(m) = optional_int(args, 3) {
        t.m = m;
    }
    if let Some(d) = optional_int(args, 4) {
        t.d = d;
    }
    if let Some(mut y) = optional_int(args, 5) {
        if (0..70).contains(&y) {
            y += 2000;
        } else if (70..=100).contains(&y) {
            y += 1900;
        }
        t.y = y;
    }
    let tz = default_tz();
    t.update_ts(if gmt { None } else { Some(&tz) });
    Ok(Value::Int(t.sse))
}

pub fn mktime(args: &[Value]) -> Result<Value> {
    make_time("mktime", args, false)
}

pub fn gmmktime(args: &[Value]) -> Result<Value> {
    make_time("gmmktime", args, true)
}

pub fn checkdate(args: &[Value]) -> Result<Value> {
    if args.len() != 3 {
        return Err(Error::of("ArgumentCountError", format!("checkdate() expects exactly 3 arguments, {} given", args.len())));
    }
    let (m, d, y) = (arg(args, 0).to_int(), arg(args, 1).to_int(), arg(args, 2).to_int());
    Ok(Value::Bool((1..=32767).contains(&y) && valid_date(y, m, d)))
}

pub fn strtotime_at(text: &str, base: i64) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    let tz = default_tz();
    let now = local_time(base);
    let (mut t, errors) = scan::strtotime(text);
    if !errors.errors.is_empty() {
        return None;
    }
    t.fill_holes(&now, false);
    t.update_ts(Some(&tz));
    Some(t.sse)
}

pub fn strtotime(args: &[Value]) -> Result<Value> {
    require("strtotime", args, 1)?;
    let base = optional_int(args, 1).unwrap_or_else(|| crate::clock::now().0);
    Ok(strtotime_at(&arg(args, 0).to_php_string(), base).map_or(Value::Bool(false), Value::Int))
}

pub fn date_default_timezone_get(_args: &[Value]) -> Result<Value> {
    Ok(Value::Str(super::default_timezone()))
}

pub fn date_default_timezone_set(args: &[Value]) -> Result<Value> {
    require("date_default_timezone_set", args, 1)?;
    Ok(Value::Bool(super::set_default_timezone(&arg(args, 0).to_php_string())))
}

fn errors_into(out: &mut crate::Array, errors: &super::scan::Errors) {
    let list = |items: &Vec<(usize, u8, String)>| {
        let mut a = crate::Array::new();
        for (pos, _, msg) in items {
            a.insert(Value::Int(*pos as i64), Value::from(msg.as_str()));
        }
        Value::from(a)
    };
    out.insert(Value::from("warning_count"), Value::Int(errors.warnings.len() as i64));
    out.insert(Value::from("warnings"), list(&errors.warnings));
    out.insert(Value::from("error_count"), Value::Int(errors.errors.len() as i64));
    out.insert(Value::from("errors"), list(&errors.errors));
}

fn parsed_array(t: &Time, errors: &super::scan::Errors) -> Value {
    use super::calendar::UNSET;
    use super::time::{FIRST_DAY_OF_MONTH, SPECIAL_WEEKDAY, ZONE_ABBR, ZONE_OFFSET};
    let mut out = crate::Array::new();
    let field = |v: i64| if v == UNSET { Value::Bool(false) } else { Value::Int(v) };
    for (name, v) in [("year", t.y), ("month", t.m), ("day", t.d), ("hour", t.h), ("minute", t.i), ("second", t.s)] {
        out.insert(Value::from(name), field(v));
    }
    out.insert(Value::from("fraction"), if t.us == UNSET { Value::Bool(false) } else { Value::Float(t.us as f64 / 1_000_000.0) });
    errors_into(&mut out, errors);
    out.insert(Value::from("is_localtime"), Value::Bool(t.is_localtime));
    if t.is_localtime {
        out.insert(Value::from("zone_type"), Value::Int(i64::from(t.zone_type)));
        match t.zone_type {
            ZONE_OFFSET => {
                out.insert(Value::from("zone"), field(t.z));
                out.insert(Value::from("is_dst"), Value::Bool(t.dst != 0));
            }
            ZONE_ID => {
                if let Some(abbr) = &t.abbr {
                    out.insert(Value::from("tz_abbr"), Value::from(abbr.as_str()));
                }
                if t.tz.is_some() {
                    out.insert(Value::from("tz_id"), Value::from(t.tz_name()));
                }
            }
            ZONE_ABBR => {
                out.insert(Value::from("zone"), field(t.z));
                out.insert(Value::from("is_dst"), Value::Bool(t.dst != 0));
                out.insert(Value::from("tz_abbr"), Value::from(t.abbr.clone().unwrap_or_default()));
            }
            _ => {}
        }
    }
    if t.have_relative {
        let r = &t.relative;
        let mut rel = crate::Array::new();
        for (name, v) in [("year", r.y), ("month", r.m), ("day", r.d), ("hour", r.h), ("minute", r.i), ("second", r.s)] {
            rel.insert(Value::from(name), Value::Int(v));
        }
        if r.have_weekday_relative {
            rel.insert(Value::from("weekday"), Value::Int(r.weekday));
        }
        if r.have_special_relative && r.special_type == SPECIAL_WEEKDAY {
            rel.insert(Value::from("weekdays"), Value::Int(r.special_amount));
        }
        if r.first_last_day_of != 0 {
            let key = if r.first_last_day_of == FIRST_DAY_OF_MONTH { "first_day_of_month" } else { "last_day_of_month" };
            rel.insert(Value::from(key), Value::Bool(true));
        }
        out.insert(Value::from("relative"), Value::from(rel));
    }
    Value::from(out)
}

pub fn date_parse(args: &[Value]) -> Result<Value> {
    require("date_parse", args, 1)?;
    let (t, errors) = scan::strtotime(&arg(args, 0).to_php_string());
    Ok(parsed_array(&t, &errors))
}

pub fn date_parse_from_format(args: &[Value]) -> Result<Value> {
    require("date_parse_from_format", args, 2)?;
    let (t, errors) = super::from_format::parse_from_format(&arg(args, 0).to_php_string(), &arg(args, 1).to_php_string());
    Ok(parsed_array(&t, &errors))
}

pub fn timezone_name_from_abbr(args: &[Value]) -> Result<Value> {
    require("timezone_name_from_abbr", args, 1)?;
    let offset = if args.len() > 1 { arg(args, 1).to_int() } else { -1 };
    let dst = if args.len() > 2 { arg(args, 2).to_int() } else { -1 };
    Ok(super::zone::id_from_abbr(&arg(args, 0).to_php_string(), offset, dst).map_or(Value::Bool(false), Value::from))
}

pub fn timezone_identifiers_list(args: &[Value]) -> Result<Value> {
    let group = if args.is_empty() { 2047 } else { arg(args, 0).to_int() };
    Ok(Value::from(super::timezone_class::identifiers_in(group).into_iter().map(Value::Str).collect::<Vec<_>>()))
}
