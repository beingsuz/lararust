use php_rt::{Result, Value};

use crate::carbon::{Carbon, invalid_format, moment_of, now_moment, set_test_now};
use crate::carbon_ops::parse_zone;
use crate::carbon_query::parse_string;
use crate::datetime::{DAY_NAMES, Fields, MONTH_NAMES, Moment};
use crate::util::{arg, has_arg, opt_int, text};

pub fn call(method: &str, a: &[Value]) -> Option<Result<Value>> {
    match method {
        "now" => Some(zoned_now(a, 0)),
        "today" => Some(zoned_now(a, 0).map(|v| day_start(&v))),
        "tomorrow" => Some(zoned_now(a, 0).map(|v| shifted_day(&v, 1))),
        "yesterday" => Some(zoned_now(a, 0).map(|v| shifted_day(&v, -1))),
        "parse" | "make" | "instance" => Some(parse(a)),
        "createFromTimestamp" | "createFromTimestampUTC" => Some(from_timestamp(a, 1)),
        "createFromTimestampMs" => Some(from_timestamp(a, 1000)),
        "create" | "createSafe" | "createStrict" => Some(Ok(create(a))),
        "createFromDate" | "createMidnightDate" => Some(Ok(create_from_date(a, method == "createMidnightDate"))),
        "createFromTime" => Some(Ok(create_from_time(a))),
        "createFromFormat" | "createFromIsoFormat" => Some(create_from_format(a)),
        "setTestNow" => Some(set_now(a)),
        "getTestNow" => Some(Ok(crate::carbon::test_now().map_or(Value::Null, crate::carbon::carbon_from_timestamp))),
        "hasTestNow" => Some(Ok(Value::Bool(crate::carbon::test_now().is_some()))),
        _ => None,
    }
}

fn zoned_now(a: &[Value], tz_at: usize) -> Result<Value> {
    let mut m = now_moment();
    if has_arg(a, tz_at) && !arg(a, tz_at).is_null() {
        let (offset, zone) = parse_zone(&arg(a, tz_at))?;
        m = Moment { offset, zone, ..m };
    }
    Ok(Carbon::make(m))
}

fn day_start(v: &Value) -> Value {
    Carbon::make(moment_of(v).map(|m| m.start_of_day()).unwrap_or_else(|| now_moment().start_of_day()))
}

fn shifted_day(v: &Value, days: i64) -> Value {
    let m = moment_of(v).unwrap_or_else(now_moment).start_of_day();
    Carbon::make(m.add_seconds(days * 86_400))
}

fn parse(a: &[Value]) -> Result<Value> {
    let source = arg(a, 0);
    if let Some(m) = moment_of(&source) {
        return Ok(Carbon::make(m));
    }
    let mut anchor = now_moment();
    if has_arg(a, 1) && !arg(a, 1).is_null() {
        let (offset, zone) = parse_zone(&arg(a, 1))?;
        anchor = Moment { offset, zone, ..anchor };
    }
    let text = match &source {
        Value::Null => String::new(),
        other => other.to_php_string(),
    };
    let parsed = crate::date_parse::parse(&text, &anchor).ok_or_else(|| parse_string(&text).unwrap_err())?;
    Ok(Carbon::make(parsed))
}

fn from_timestamp(a: &[Value], divisor: i64) -> Result<Value> {
    let raw = arg(a, 0);
    let (ts, micro) = match raw {
        Value::Float(f) => {
            let whole = f.div_euclid(divisor as f64);
            let frac = f.rem_euclid(divisor as f64) / divisor as f64;
            (whole as i64, (frac * 1e6).round() as i64)
        }
        other => (other.to_int().div_euclid(divisor), other.to_int().rem_euclid(divisor) * (1_000_000 / divisor)),
    };
    let mut moment = Moment { ts, micro, offset: 0, zone: "+00:00".into() };
    if has_arg(a, 1) && !arg(a, 1).is_null() {
        let (offset, zone) = parse_zone(&arg(a, 1))?;
        moment = Moment { offset, zone, ..moment };
    }
    Ok(Carbon::make(moment))
}

fn create(a: &[Value]) -> Value {
    let now = now_moment();
    if a.is_empty() || a.iter().all(Value::is_null) {
        return Carbon::make(now);
    }
    let fields = Fields {
        year: opt_int(a, 0).unwrap_or(now.fields().year),
        month: opt_int(a, 1).unwrap_or(1),
        day: opt_int(a, 2).unwrap_or(1),
        hour: opt_int(a, 3).unwrap_or(0),
        minute: opt_int(a, 4).unwrap_or(0),
        second: opt_int(a, 5).unwrap_or(0),
    };
    Carbon::make(Moment { micro: 0, ..now.with_fields(fields) })
}

fn create_from_date(a: &[Value], midnight: bool) -> Value {
    let now = now_moment();
    let f = now.fields();
    let fields = Fields {
        year: opt_int(a, 0).unwrap_or(f.year),
        month: opt_int(a, 1).unwrap_or(f.month),
        day: opt_int(a, 2).unwrap_or(f.day),
        ..if midnight { Fields { hour: 0, minute: 0, second: 0, ..f } } else { f }
    };
    let micro = if midnight { 0 } else { now.micro };
    Carbon::make(Moment { micro, ..now.with_fields(fields) })
}

fn create_from_time(a: &[Value]) -> Value {
    let now = now_moment();
    let f = now.fields();
    let fields = Fields {
        hour: opt_int(a, 0).unwrap_or(f.hour),
        minute: opt_int(a, 1).unwrap_or(0),
        second: opt_int(a, 2).unwrap_or(0),
        ..f
    };
    Carbon::make(Moment { micro: 0, ..now.with_fields(fields) })
}

fn set_now(a: &[Value]) -> Result<Value> {
    match arg(a, 0) {
        Value::Null => set_test_now(None),
        other => {
            let m = match moment_of(&other) {
                Some(m) => m,
                None => parse_string(&other.to_php_string())?,
            };
            set_test_now(Some(m.ts));
        }
    }
    Ok(Value::Null)
}

#[derive(Default)]
struct FormatState {
    year: Option<i64>,
    month: Option<i64>,
    day: Option<i64>,
    hour: Option<i64>,
    minute: Option<i64>,
    second: Option<i64>,
    micro: Option<i64>,
    pm: Option<bool>,
    timestamp: Option<i64>,
    zone: Option<(i64, String)>,
    reset: bool,
}

struct Input {
    chars: Vec<char>,
    pos: usize,
}

impl Input {
    fn number(&mut self, min: usize, max: usize) -> Option<i64> {
        let mut end = self.pos;
        while end < self.chars.len() && end - self.pos < max && self.chars[end].is_ascii_digit() {
            end += 1;
        }
        if end - self.pos < min {
            return None;
        }
        let value: String = self.chars[self.pos..end].iter().collect();
        self.pos = end;
        value.parse().ok()
    }

    fn word(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.chars.len() && self.chars[self.pos].is_alphabetic() {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn token(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.chars.len() && !self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }
}

fn month_index(word: &str) -> Option<i64> {
    let lower = word.to_lowercase();
    MONTH_NAMES.iter().position(|m| m.to_lowercase() == lower || m[..3].to_lowercase() == lower).map(|i| i as i64 + 1)
}

fn read_letter(letter: char, input: &mut Input, s: &mut FormatState) -> Option<()> {
    match letter {
        'd' | 'j' => s.day = Some(input.number(1, 2)?),
        'm' | 'n' => s.month = Some(input.number(1, 2)?),
        'Y' => s.year = Some(input.number(4, 4)?),
        'y' => {
            let yy = input.number(2, 2)?;
            s.year = Some(if yy >= 70 { 1900 + yy } else { 2000 + yy });
        }
        'H' | 'G' | 'h' | 'g' => s.hour = Some(input.number(1, 2)?),
        'i' => s.minute = Some(input.number(2, 2)?),
        's' => s.second = Some(input.number(2, 2)?),
        'u' => s.micro = Some(read_fraction(input, 6)?),
        'v' => s.micro = Some(read_fraction(input, 3)?),
        'A' | 'a' => s.pm = Some(input.word().to_lowercase() == "pm"),
        'D' | 'l' => {
            let word = input.word();
            DAY_NAMES.iter().any(|d| d.to_lowercase().starts_with(&word.to_lowercase())).then_some(())?;
        }
        'M' | 'F' => s.month = Some(month_index(&input.word())?),
        'U' => {
            let negative = input.chars.get(input.pos) == Some(&'-');
            if negative {
                input.pos += 1;
            }
            let n = input.number(1, 20)?;
            s.timestamp = Some(if negative { -n } else { n });
        }
        'e' | 'T' | 'P' | 'O' | 'p' => s.zone = Some(parse_zone(&Value::Str(input.token())).ok()?),
        _ => return None,
    }
    Some(())
}

fn read_fraction(input: &mut Input, digits: usize) -> Option<i64> {
    let start = input.pos;
    let n = input.number(1, digits)?;
    let used = (input.pos - start) as u32;
    Some(n * 10i64.pow(6 - used.min(6)))
}

fn parse_with_format(pattern: &str, source: &str) -> Option<FormatState> {
    let mut input = Input { chars: source.chars().collect(), pos: 0 };
    let mut state = FormatState::default();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '!' | '|' => state.reset = true,
            '\\' => {
                let lit = chars.next()?;
                (input.chars.get(input.pos) == Some(&lit)).then_some(())?;
                input.pos += 1;
            }
            '?' => input.pos += 1,
            '*' => {
                while input.pos < input.chars.len() && !matches!(input.chars[input.pos], ' ' | ',' | ';' | ':' | '/' | '.' | '-' | '(' | ')') {
                    input.pos += 1;
                }
            }
            c if c.is_ascii_alphabetic() => read_letter(c, &mut input, &mut state)?,
            lit => {
                (input.chars.get(input.pos) == Some(&lit)).then_some(())?;
                input.pos += 1;
            }
        }
    }
    (input.pos >= input.chars.len()).then_some(state)
}

fn build_from_state(s: FormatState, now: &Moment) -> Moment {
    if let Some(ts) = s.timestamp {
        return Moment { ts, micro: s.micro.unwrap_or(0), offset: 0, zone: "+00:00".into() };
    }
    let (offset, zone) = s.zone.clone().unwrap_or((now.offset, now.zone.clone()));
    let anchor = Moment { offset, zone: zone.clone(), ..now.clone() };
    let base = if s.reset { Moment { ts: -offset, micro: 0, ..anchor.clone() } } else { anchor.clone() }.fields();
    let time_given = s.hour.is_some() || s.minute.is_some() || s.second.is_some() || s.micro.is_some();
    let pick = |value: Option<i64>, fallback: i64| value.unwrap_or(if time_given { 0 } else { fallback });
    let mut hour = pick(s.hour, base.hour);
    if let (Some(pm), true) = (s.pm, s.hour.is_some()) {
        hour = hour % 12 + if pm { 12 } else { 0 };
    }
    let fields = Fields {
        year: s.year.unwrap_or(base.year),
        month: s.month.unwrap_or(base.month),
        day: s.day.unwrap_or(base.day),
        hour,
        minute: pick(s.minute, base.minute),
        second: pick(s.second, base.second),
    };
    let micro = if time_given || s.reset { s.micro.unwrap_or(0) } else { now.micro };
    Moment { micro, ..anchor.with_fields(fields) }
}

fn create_from_format(a: &[Value]) -> Result<Value> {
    let pattern = text(a, 0);
    let source = text(a, 1);
    let state = parse_with_format(&pattern, &source).ok_or_else(|| {
        invalid_format(format!("Trailing data or mismatch while parsing '{source}' with format '{pattern}'"))
    })?;
    let mut now = now_moment();
    if has_arg(a, 2) && !arg(a, 2).is_null() {
        let (offset, zone) = parse_zone(&arg(a, 2))?;
        now = Moment { offset, zone, ..now };
    }
    Ok(Carbon::make(build_from_state(state, &now)))
}
