use php_rt::{Result, Value};

use crate::carbon::{Carbon, now_moment};
use crate::carbon_ops::apply_unit;
use crate::carbon_query::resolve_moment;
use crate::datetime::Moment;
use crate::util::{arg, has_arg, int_or};

type Outcome = Option<Result<Value>>;

const MICROS_PER_DAY: i128 = 86_400_000_000;

pub fn call(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    if method == "diffForHumans" {
        return Some(diff_for_humans(c, a));
    }
    let unit = method.strip_prefix("diffIn")?;
    let other = match resolve_moment(&arg(a, 0)) {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    let absolute = arg(a, 1).truthy();
    let start = c.moment();
    let value = match unit {
        "Microseconds" => (other.micros() - start.micros()) as f64,
        "Milliseconds" => (other.micros() - start.micros()) as f64 / 1000.0,
        "Seconds" => seconds(&start, &other),
        "Minutes" => seconds(&start, &other) / 60.0,
        "Hours" => seconds(&start, &other) / 60.0 / 60.0,
        "Days" => days(&start, &other, absolute),
        "Weeks" => days(&start, &other, absolute) / 7.0,
        "Months" => months(&start, &other, absolute),
        "Quarters" => months(&start, &other, absolute) / 3.0,
        "Years" => years(&start, &other, absolute),
        _ => return None,
    };
    let signed = if absolute && !matches!(unit, "Days" | "Weeks" | "Months" | "Quarters" | "Years") { value.abs() } else { value };
    Some(Ok(Value::Float(signed)))
}

fn seconds(start: &Moment, end: &Moment) -> f64 {
    let micros = (end.micros() - start.micros()) as f64;
    micros / 1000.0 / 1000.0
}

fn days(start: &Moment, end: &Moment, absolute: bool) -> f64 {
    let negative = end.micros() < start.micros();
    let (from, to) = if negative { (end, start) } else { (start, end) };
    let span = to.micros() - from.micros();
    let whole = span.div_euclid(MICROS_PER_DAY);
    let remainder = span.rem_euclid(MICROS_PER_DAY);
    let magnitude = (whole * MICROS_PER_DAY + remainder) as f64 / MICROS_PER_DAY as f64;
    if negative && !absolute { -magnitude } else { magnitude }
}

fn tail_key(m: &Moment) -> (i64, i64, i64, i64, i64) {
    let f = m.fields();
    (f.day, f.hour, f.minute, f.second, m.micro)
}

fn months(start: &Moment, end: &Moment, absolute: bool) -> f64 {
    let (fs, fe) = (start.fields(), end.fields());
    let mut diff = (fe.year - fs.year) * 12 + fe.month - fs.month;
    if diff > 0 && tail_key(start) > tail_key(end) {
        diff -= 1;
    } else if diff < 0 && tail_key(start) < tail_key(end) {
        diff += 1;
    }
    let ascending = start.micros() <= end.micros();
    let sign = if absolute || ascending { 1.0 } else { -1.0 };
    let diff = diff.abs();
    let (from, to) = if ascending { (start, end) } else { (end, start) };
    let floor_end = apply_unit(from, "month", diff, false);
    if floor_end.micros() >= to.micros() {
        return sign * diff as f64;
    }
    let ceil_end = apply_unit(from, "month", diff + 1, false);
    let to_floor = days(&floor_end, to, false);
    let to_ceil = days(to, &ceil_end, false);
    sign * (diff as f64 + to_floor / (to_ceil + to_floor))
}

fn whole_months_between(from: &Moment, to: &Moment) -> i64 {
    let (a, b) = (from.fields(), to.fields());
    let mut months = ((b.year - a.year) * 12 + b.month - a.month).max(0);
    while months > 0 && apply_unit(from, "month", months, false).micros() > to.micros() {
        months -= 1;
    }
    while apply_unit(from, "month", months + 1, false).micros() <= to.micros() {
        months += 1;
    }
    months
}

fn whole_months_backward(earlier: &Moment, later: &Moment) -> i64 {
    let (a, b) = (earlier.fields(), later.fields());
    let mut months = ((b.year - a.year) * 12 + b.month - a.month).max(0);
    while months > 0 && apply_unit(later, "month", -months, false).micros() < earlier.micros() {
        months -= 1;
    }
    while apply_unit(later, "month", -(months + 1), false).micros() >= earlier.micros() {
        months += 1;
    }
    months
}

fn full_years(from: &Moment, to: &Moment) -> i64 {
    whole_months_between(from, to) / 12
}

fn years(start: &Moment, end: &Moment, absolute: bool) -> f64 {
    let ascending = start.micros() <= end.micros();
    let sign = if absolute || ascending { 1.0 } else { -1.0 };
    let (from, to) = if ascending { (start, end) } else { (end, start) };
    let whole = full_years(from, to);
    let floor_end = apply_unit(from, "year", whole, false);
    if floor_end.micros() >= to.micros() {
        return sign * whole as f64;
    }
    let ceil_end = apply_unit(from, "year", whole + 1, false);
    let to_floor = days(&floor_end, to, false);
    let to_ceil = days(to, &ceil_end, false);
    sign * (whole as f64 + to_floor / (to_ceil + to_floor))
}

struct Interval {
    years: i64,
    months: i64,
    days: i64,
    hours: i64,
    minutes: i64,
    seconds: i64,
}

fn calendar_diff(this: &Moment, other: &Moment) -> Interval {
    if this.micros() <= other.micros() {
        let months = whole_months_between(this, other);
        let rest = other.micros() - apply_unit(this, "month", months, false).micros();
        return interval_from(months, rest);
    }
    let months = whole_months_backward(other, this);
    let rest = apply_unit(this, "month", -months, false).micros() - other.micros();
    interval_from(months, rest)
}

fn interval_from(months: i64, remainder_micros: i128) -> Interval {
    let total_seconds = (remainder_micros / 1_000_000) as i64;
    Interval {
        years: months / 12,
        months: months % 12,
        days: total_seconds / 86_400,
        hours: total_seconds % 86_400 / 3600,
        minutes: total_seconds % 3600 / 60,
        seconds: total_seconds % 60,
    }
}

fn unit_label(count: i64, name: &str) -> String {
    format!("{count} {name}{}", if count == 1 { "" } else { "s" })
}

fn largest_unit(i: &Interval) -> String {
    let weeks = i.days / 7;
    let candidates = [
        (i.years, "year"),
        (i.months, "month"),
        (weeks, "week"),
        (i.days, "day"),
        (i.hours, "hour"),
        (i.minutes, "minute"),
        (i.seconds, "second"),
    ];
    let picked = candidates.iter().find(|(n, _)| *n > 0).copied().unwrap_or((0, "second"));
    unit_label(picked.0, picked.1)
}

fn diff_for_humans(c: &Carbon, a: &[Value]) -> Result<Value> {
    let me = c.moment();
    let has_other = has_arg(a, 0) && !arg(a, 0).is_null();
    let other = if has_other { resolve_moment(&arg(a, 0))? } else { now_moment() };
    let syntax = arg(a, 1);
    let mode = match syntax {
        Value::Bool(true) => 1,
        Value::Int(i) => i,
        _ => if has_other { 3 } else { 2 },
    };
    let text = largest_unit(&calendar_diff(&me, &other));
    let me_is_earlier = me.micros() <= other.micros();
    let suffix = match (mode, me_is_earlier, has_other) {
        (1, _, _) => String::new(),
        (_, true, false) => " ago".to_owned(),
        (_, false, false) => " from now".to_owned(),
        (_, true, true) => " before".to_owned(),
        (_, false, true) => " after".to_owned(),
    };
    let _ = int_or(a, 3, 1);
    Ok(Value::Str(format!("{text}{suffix}")))
}
