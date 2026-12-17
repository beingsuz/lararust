use php_rt::{Error, Result, Value};

use crate::carbon::Carbon;
use crate::datetime::{Fields, Moment, days_in_month, format_offset};
use crate::util::{arg, has_arg, int_or, text};

type Outcome = Option<Result<Value>>;

pub fn call(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    if let Some(r) = arithmetic(c, method, a) {
        return Some(r);
    }
    if let Some(r) = boundaries(c, method, a) {
        return Some(r);
    }
    setters(c, method, a)
}

fn unit_from(name: &str) -> Option<(&'static str, bool)> {
    let (base, plural) = match name.strip_suffix('s') {
        Some(b) => (b, true),
        None => (name, false),
    };
    let unit = match base {
        "Second" => "second",
        "Minute" => "minute",
        "Hour" => "hour",
        "Day" => "day",
        "Week" => "week",
        "Month" => "month",
        "Quarter" => "quarter",
        "Year" => "year",
        "Decade" => "decade",
        "Century" => "century",
        "Millisecond" => "millisecond",
        "Microsecond" => "microsecond",
        "Weekday" => "weekday",
        _ => return None,
    };
    Some((unit, plural))
}

fn parse_arithmetic(method: &str) -> Option<(i64, &'static str, bool)> {
    let (sign, rest) = if let Some(r) = method.strip_prefix("add") {
        (1, r)
    } else if let Some(r) = method.strip_prefix("sub") {
        (-1, r)
    } else {
        return None;
    };
    let (rest, no_overflow) = match rest.strip_suffix("NoOverflow") {
        Some(r) => (r, true),
        None => (rest, false),
    };
    let (unit, _) = unit_from(rest)?;
    Some((sign, unit, no_overflow))
}

fn arithmetic(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    let (sign, unit, no_overflow) = parse_arithmetic(method)?;
    let amount = sign * int_or(a, 0, 1);
    let moved = apply_unit(&c.moment(), unit, amount, no_overflow);
    c.replace(moved);
    Some(Ok(c.this()))
}

pub fn apply_unit(m: &Moment, unit: &str, amount: i64, no_overflow: bool) -> Moment {
    let months = |n: i64| if no_overflow { m.add_months_no_overflow(n) } else { m.add_months(n) };
    match unit {
        "second" => m.add_seconds(amount),
        "minute" => m.add_seconds(amount * 60),
        "hour" => m.add_seconds(amount * 3600),
        "day" => m.add_seconds(amount * 86_400),
        "week" => m.add_seconds(amount * 7 * 86_400),
        "month" => months(amount),
        "quarter" => months(amount * 3),
        "year" => months(amount * 12),
        "decade" => months(amount * 120),
        "century" => months(amount * 1200),
        "millisecond" => add_micros(m, amount * 1000),
        "microsecond" => add_micros(m, amount),
        _ => add_weekdays(m, amount),
    }
}

fn add_micros(m: &Moment, delta: i64) -> Moment {
    let total = m.micro + delta;
    Moment { ts: m.ts + total.div_euclid(1_000_000), micro: total.rem_euclid(1_000_000), ..m.clone() }
}

fn add_weekdays(m: &Moment, amount: i64) -> Moment {
    let step = amount.signum();
    let mut current = m.clone();
    let mut remaining = amount.abs();
    while remaining > 0 {
        current = current.add_seconds(step * 86_400);
        if current.fields().weekday() % 6 != 0 {
            remaining -= 1;
        }
    }
    current
}

fn boundaries(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    let m = c.moment();
    let moved = match method {
        "startOfDay" => m.start_of_day(),
        "endOfDay" => m.end_of_day(),
        "startOfHour" => truncate(&m, 3),
        "startOfMinute" => truncate(&m, 2),
        "startOfSecond" => Moment { micro: 0, ..m.clone() },
        "endOfHour" => extend(&m, 3),
        "endOfMinute" => extend(&m, 2),
        "endOfSecond" => Moment { micro: 999_999, ..m.clone() },
        "startOfMonth" => at_month_start(&m, 0),
        "endOfMonth" => at_month_end(&m, 0),
        "startOfYear" => at_month_start(&m, 1 - m.fields().month),
        "endOfYear" => at_month_end(&m, 12 - m.fields().month),
        "startOfQuarter" => at_month_start(&m, -((m.fields().month - 1) % 3)),
        "endOfQuarter" => at_month_end(&m, 2 - (m.fields().month - 1) % 3),
        "startOfDecade" => at_year_start(&m, m.fields().year.div_euclid(10) * 10),
        "endOfDecade" => at_year_end(&m, m.fields().year.div_euclid(10) * 10 + 9),
        "startOfWeek" => week_edge(&m, int_or(a, 0, 1), true),
        "endOfWeek" => week_edge(&m, int_or(a, 0, 0), false),
        _ => return None,
    };
    c.replace(moved);
    Some(Ok(c.this()))
}

fn truncate(m: &Moment, keep: usize) -> Moment {
    let f = m.fields();
    let fields = Fields { minute: if keep >= 3 { 0 } else { f.minute }, second: 0, ..f };
    Moment { micro: 0, ..m.with_fields(fields) }
}

fn extend(m: &Moment, keep: usize) -> Moment {
    let f = m.fields();
    let fields = Fields { minute: if keep >= 3 { 59 } else { f.minute }, second: 59, ..f };
    Moment { micro: 999_999, ..m.with_fields(fields) }
}

fn at_month_start(m: &Moment, month_delta: i64) -> Moment {
    let f = m.fields();
    let target = Fields { year: f.year, month: f.month + month_delta, day: 1, hour: 0, minute: 0, second: 0 };
    Moment { micro: 0, ..m.with_fields(target) }
}

fn at_month_end(m: &Moment, month_delta: i64) -> Moment {
    let f = m.fields();
    let total = f.year * 12 + (f.month - 1) + month_delta;
    let (year, month) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let target = Fields { year, month, day: days_in_month(year, month), hour: 23, minute: 59, second: 59 };
    Moment { micro: 999_999, ..m.with_fields(target) }
}

fn at_year_start(m: &Moment, year: i64) -> Moment {
    let target = Fields { year, month: 1, day: 1, hour: 0, minute: 0, second: 0 };
    Moment { micro: 0, ..m.with_fields(target) }
}

fn at_year_end(m: &Moment, year: i64) -> Moment {
    let target = Fields { year, month: 12, day: 31, hour: 23, minute: 59, second: 59 };
    Moment { micro: 999_999, ..m.with_fields(target) }
}

fn week_edge(m: &Moment, week_boundary_day: i64, start: bool) -> Moment {
    let f = m.fields();
    let delta = if start {
        -((f.weekday() - week_boundary_day).rem_euclid(7))
    } else {
        (week_boundary_day - f.weekday()).rem_euclid(7)
    };
    let shifted = m.add_seconds(delta * 86_400);
    if start { shifted.start_of_day() } else { shifted.end_of_day() }
}

fn setters(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    let m = c.moment();
    let f = m.fields();
    let updated = match method {
        "setDate" | "setDateFrom" => m.with_fields(Fields { year: int_or(a, 0, f.year), month: int_or(a, 1, f.month), day: int_or(a, 2, f.day), ..f }),
        "setTime" => set_time(&m, a),
        "setDateTime" => set_date_time(&m, a),
        "setTimestamp" => Moment { ts: int_or(a, 0, m.ts), micro: 0, ..m.clone() },
        "setYear" | "year" if has_arg(a, 0) => m.with_fields(Fields { year: int_or(a, 0, f.year), ..f }),
        "setMonth" | "month" if has_arg(a, 0) => m.with_fields(Fields { month: int_or(a, 0, f.month), ..f }),
        "setDay" | "day" if has_arg(a, 0) => m.with_fields(Fields { day: int_or(a, 0, f.day), ..f }),
        "setHour" | "hour" if has_arg(a, 0) => m.with_fields(Fields { hour: int_or(a, 0, f.hour), ..f }),
        "setMinute" | "minute" if has_arg(a, 0) => m.with_fields(Fields { minute: int_or(a, 0, f.minute), ..f }),
        "setSecond" | "second" if has_arg(a, 0) => m.with_fields(Fields { second: int_or(a, 0, f.second), ..f }),
        "setMicrosecond" | "microsecond" => Moment { micro: int_or(a, 0, 0), ..m.clone() },
        "setMillisecond" | "millisecond" => Moment { micro: int_or(a, 0, 0) * 1000, ..m.clone() },
        "setTimezone" | "timezone" | "tz" | "setTimeZone" => return Some(retime_zone(c, &m, &arg(a, 0), true)),
        "shiftTimezone" => return Some(retime_zone(c, &m, &arg(a, 0), false)),
        "utc" | "setTimezoneUtc" => return Some(retime_zone(c, &m, &Value::from("UTC"), true)),
        "setTimeFromTimeString" => set_time_from_string(&m, &text(a, 0))?,
        _ => return None,
    };
    c.replace(updated);
    Some(Ok(c.this()))
}

fn set_time(m: &Moment, a: &[Value]) -> Moment {
    let f = m.fields();
    let fields = Fields { hour: int_or(a, 0, 0), minute: int_or(a, 1, 0), second: int_or(a, 2, 0), ..f };
    Moment { micro: int_or(a, 3, 0), ..m.with_fields(fields) }
}

fn set_date_time(m: &Moment, a: &[Value]) -> Moment {
    let fields = Fields {
        year: int_or(a, 0, 1970),
        month: int_or(a, 1, 1),
        day: int_or(a, 2, 1),
        hour: int_or(a, 3, 0),
        minute: int_or(a, 4, 0),
        second: int_or(a, 5, 0),
    };
    Moment { micro: 0, ..m.with_fields(fields) }
}

fn set_time_from_string(m: &Moment, s: &str) -> Option<Moment> {
    let parsed = crate::date_parse::parse(s, m)?;
    let p = parsed.fields();
    let f = m.fields();
    Some(Moment { micro: parsed.micro, ..m.with_fields(Fields { hour: p.hour, minute: p.minute, second: p.second, ..f }) })
}

pub fn parse_zone(value: &Value) -> Result<(i64, String)> {
    let name = value.to_php_string();
    let lower = name.to_lowercase();
    if matches!(lower.as_str(), "utc" | "gmt" | "z" | "" | "etc/utc" | "universal") {
        return Ok((0, "UTC".to_owned()));
    }
    if let Some(sign) = name.strip_prefix('+').map(|r| (1, r)).or_else(|| name.strip_prefix('-').map(|r| (-1, r))) {
        let body: String = sign.1.chars().filter(|c| *c != ':').collect();
        if let (true, Ok(num)) = (body.chars().all(|c| c.is_ascii_digit()), body.parse::<i64>()) {
            let (h, mi) = if body.len() <= 2 { (num, 0) } else { (num / 100, num % 100) };
            let offset = sign.0 * (h * 3600 + mi * 60);
            return Ok((offset, format_offset(offset, true)));
        }
    }
    Err(Error::of(
        "Carbon\\Exceptions\\InvalidTimeZoneException",
        format!("Unknown or bad timezone ({name})"),
    ))
}

fn retime_zone(c: &Carbon, m: &Moment, zone: &Value, keep_instant: bool) -> Result<Value> {
    let (offset, name) = parse_zone(zone)?;
    let moved = if keep_instant {
        Moment { offset, zone: name, ..m.clone() }
    } else {
        let wall = m.ts + m.offset;
        Moment { ts: wall - offset, offset, zone: name, micro: m.micro }
    };
    c.replace(moved);
    Ok(c.this())
}

pub fn set_property(c: &Carbon, name: &str, value: &Value) -> Result<()> {
    let m = c.moment();
    let f = m.fields();
    let n = value.to_int();
    let updated = match name {
        "year" => m.with_fields(Fields { year: n, ..f }),
        "month" => m.with_fields(Fields { month: n, ..f }),
        "day" => m.with_fields(Fields { day: n, ..f }),
        "hour" => m.with_fields(Fields { hour: n, ..f }),
        "minute" => m.with_fields(Fields { minute: n, ..f }),
        "second" => m.with_fields(Fields { second: n, ..f }),
        "micro" | "microsecond" => Moment { micro: n, ..m },
        "timestamp" => Moment { ts: n, ..m },
        "timezone" | "tz" => {
            let (offset, zone) = parse_zone(value)?;
            Moment { offset, zone, ..m }
        }
        other => return Err(Error::exception(format!("Unknown setter '{other}'"))),
    };
    c.replace(updated);
    Ok(())
}
