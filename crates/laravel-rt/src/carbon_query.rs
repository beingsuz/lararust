use php_rt::{Error, Result, Value};

use crate::carbon::{Carbon, invalid_format, moment_of, now_moment};
use crate::datetime::Moment;
use crate::date_format;
use crate::util::{arg, flag, text};

type Outcome = Option<Result<Value>>;

pub fn call(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    if let Some(r) = formatting(c, method, a) {
        return Some(Ok(r));
    }
    if let Some(r) = comparing(c, method, a) {
        return Some(r);
    }
    predicates(c, method, a)
}

pub fn resolve_moment(value: &Value) -> Result<Moment> {
    if let Some(m) = moment_of(value) {
        return Ok(m);
    }
    match value {
        Value::Null => Ok(now_moment()),
        Value::Str(s) => parse_string(s),
        other => Err(Error::of(
            "Carbon\\Exceptions\\InvalidFormatException",
            format!("Could not parse {}", other.to_php_string()),
        )),
    }
}

pub fn parse_string(s: &str) -> Result<Moment> {
    crate::date_parse::parse(s, &now_moment())
        .ok_or_else(|| invalid_format(format!("Failed to parse time string ({s}) at position 0 ({}): The timezone could not be found in the database", s.chars().next().unwrap_or(' '))))
}

fn formatting(c: &Carbon, method: &str, a: &[Value]) -> Option<Value> {
    let m = c.moment();
    let utc = || Moment { offset: 0, zone: "UTC".into(), ..m.clone() };
    let out = match method {
        "format" => c.format(&text(a, 0)),
        "toDateTimeString" | "__toString" => c.format("Y-m-d H:i:s"),
        "toDateString" => c.format("Y-m-d"),
        "toTimeString" => c.format("H:i:s"),
        "toDateTimeLocalString" => c.format("Y-m-d\\TH:i:s"),
        "toIso8601String" | "toAtomString" | "toW3cString" | "toRfc3339String" => c.format("Y-m-d\\TH:i:sP"),
        "toIso8601ZuluString" => date_format::format(&utc(), "Y-m-d\\TH:i:s\\Z"),
        "toISOString" | "toJSON" | "jsonSerialize" => date_format::format(&utc(), "Y-m-d\\TH:i:s.u\\Z"),
        "toRfc2822String" | "toRfc822String" | "toRssString" => c.format("D, d M Y H:i:s O"),
        "toCookieString" => c.format("l, d-M-Y H:i:s T"),
        "toRfc7231String" => date_format::format(&utc(), "D, d M Y H:i:s \\G\\M\\T"),
        "toDayDateTimeString" => c.format("D, M j, Y g:i A"),
        "toFormattedDateString" => c.format("M j, Y"),
        "toFormattedDayDateString" => c.format("D, M j, Y"),
        "getTimezone" | "getTimezoneName" => return Some(Value::Str(m.zone.clone())),
        "getOffset" => return Some(Value::Int(m.offset)),
        "getTimestamp" | "unix" => return Some(Value::Int(m.ts)),
        "getTimestampMs" | "valueOf" => return Some(Value::Int(m.ts * 1000 + m.micro / 1000)),
        "getPreciseTimestamp" => return Some(Value::Float(m.ts as f64 + m.micro as f64 / 1e6)),
        "copy" | "clone" | "toImmutable" | "toMutable" | "avoidMutation" | "toDate" => return Some(Carbon::make(m)),
        _ => return None,
    };
    Some(Value::Str(out))
}

fn comparing(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    let m = c.moment();
    let own = m.micros();
    let other = |i: usize| resolve_moment(&arg(a, i));
    let result = match method {
        "eq" | "equalTo" => own == other(0).ok()?.micros(),
        "ne" | "notEqualTo" => own != other(0).ok()?.micros(),
        "gt" | "greaterThan" | "isAfter" => own > other(0).ok()?.micros(),
        "gte" | "greaterThanOrEqualTo" => own >= other(0).ok()?.micros(),
        "lt" | "lessThan" | "isBefore" => own < other(0).ok()?.micros(),
        "lte" | "lessThanOrEqualTo" => own <= other(0).ok()?.micros(),
        "isSameDay" => same_part(&m, &other(0).ok()?, "Y-m-d"),
        "isSameMonth" => same_part(&m, &other(0).ok()?, if a.get(1).map(Value::truthy).unwrap_or(true) { "Y-m" } else { "m" }),
        "isSameYear" => same_part(&m, &other(0).ok()?, "Y"),
        "isSameAs" => same_part(&m, &other(1).ok()?, &text(a, 0)),
        "between" | "betweenIncluded" => between(own, a, true, method == "between")?,
        "betweenExcluded" => between(own, a, false, false)?,
        "min" | "minimum" => return Some(pick(c, a, true)),
        "max" | "maximum" => return Some(pick(c, a, false)),
        _ => return None,
    };
    Some(Ok(Value::Bool(result)))
}

fn same_part(a: &Moment, b: &Moment, pattern: &str) -> bool {
    date_format::format(a, pattern) == date_format::format(b, pattern)
}

fn between(own: i128, a: &[Value], inclusive: bool, use_flag: bool) -> Option<bool> {
    let (low, high) = (resolve_moment(&arg(a, 0)).ok()?.micros(), resolve_moment(&arg(a, 1)).ok()?.micros());
    let (low, high) = if low <= high { (low, high) } else { (high, low) };
    let inclusive = if use_flag { a.get(2).map(Value::truthy).unwrap_or(true) } else { inclusive };
    Some(if inclusive { own >= low && own <= high } else { own > low && own < high })
}

fn pick(c: &Carbon, a: &[Value], smaller: bool) -> Result<Value> {
    let m = c.moment();
    let other = resolve_moment(&arg(a, 0))?;
    let choose_other = if smaller { other.micros() < m.micros() } else { other.micros() > m.micros() };
    Ok(Carbon::make(if choose_other { other } else { m }))
}

fn predicates(c: &Carbon, method: &str, a: &[Value]) -> Outcome {
    let m = c.moment();
    let f = m.fields();
    let now = now_moment();
    let today = now.start_of_day();
    let result = match method {
        "isPast" => m.micros() < now.micros(),
        "isFuture" => m.micros() > now.micros(),
        "isToday" => same_part(&m, &now, "Y-m-d"),
        "isTomorrow" => same_part(&m, &today.add_seconds(86_400), "Y-m-d"),
        "isYesterday" => same_part(&m, &today.add_seconds(-86_400), "Y-m-d"),
        "isNowOrPast" => m.micros() <= now.micros(),
        "isNowOrFuture" => m.micros() >= now.micros(),
        "isWeekend" => matches!(f.weekday(), 0 | 6),
        "isWeekday" => !matches!(f.weekday(), 0 | 6),
        "isLeapYear" => crate::datetime::is_leap(f.year),
        "isMidnight" => f.hour == 0 && f.minute == 0 && f.second == 0,
        "isSunday" => f.weekday() == 0,
        "isMonday" => f.weekday() == 1,
        "isTuesday" => f.weekday() == 2,
        "isWednesday" => f.weekday() == 3,
        "isThursday" => f.weekday() == 4,
        "isFriday" => f.weekday() == 5,
        "isSaturday" => f.weekday() == 6,
        "isDayOfWeek" => f.weekday() == arg(a, 0).to_int(),
        "isBirthday" => {
            let other = resolve_moment(&arg(a, 0)).ok()?;
            same_part(&m, &other, "md")
        }
        "isUtc" | "isUTC" => m.offset == 0,
        "isDST" => flag(&[], 0),
        _ => return None,
    };
    Some(Ok(Value::Bool(result)))
}
