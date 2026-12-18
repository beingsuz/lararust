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
