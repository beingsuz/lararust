use php_rt::{Result, Value};

use crate::util::{arg, opt_int, text};

pub fn format_integer(n: i64) -> String {
    group_digits(&n.abs().to_string(), n < 0)
}

fn group_digits(digits: &str, negative: bool) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if negative { format!("-{out}") } else { out }
}

fn round_half_even(int_part: &str, frac: &str, places: usize) -> (String, String) {
    if frac.len() <= places {
        return (int_part.to_owned(), frac.to_owned());
    }
    let mut digits: Vec<u8> = int_part.bytes().chain(frac.bytes().take(places)).map(|b| b - b'0').collect();
    let next = frac.as_bytes()[places] - b'0';
    let rest_nonzero = frac.as_bytes()[places + 1..].iter().any(|b| *b != b'0');
    let last_odd = digits.last().is_some_and(|d| d % 2 == 1);
    if next > 5 || (next == 5 && (rest_nonzero || last_odd)) {
        increment(&mut digits);
    }
    let int_len = digits.len() - places;
    let as_text: String = digits.iter().map(|d| (b'0' + d) as char).collect();
    (as_text[..int_len].to_owned(), as_text[int_len..].to_owned())
}

fn increment(digits: &mut Vec<u8>) {
    for d in digits.iter_mut().rev() {
        if *d == 9 {
            *d = 0;
        } else {
            *d += 1;
            return;
        }
    }
    digits.insert(0, 1);
}

pub fn format_decimal(value: f64, min_fraction: usize, max_fraction: usize) -> String {
    let plain = format!("{}", value.abs());
    let (int_part, frac) = plain.split_once('.').unwrap_or((&plain, ""));
    let (int_part, frac) = round_half_even(int_part, frac, max_fraction);
    let mut frac = frac.trim_end_matches('0').to_owned();
    while frac.len() < min_fraction {
        frac.push('0');
    }
    let body = if frac.is_empty() { group_digits(&int_part, false) } else { format!("{}.{frac}", group_digits(&int_part, false)) };
    let is_zero = body.chars().all(|c| matches!(c, '0' | '.' | ','));
    if value < 0.0 && !is_zero { format!("-{body}") } else { body }
}

struct Precision {
    min: usize,
    max: usize,
    requested: i64,
}

fn precision_of(a: &[Value], precision_at: usize, max_at: usize, default_precision: Option<usize>) -> Precision {
    let requested = opt_int(a, precision_at).or(default_precision.map(|d| d as i64)).unwrap_or(0);
    if let Some(max) = opt_int(a, max_at) {
        return Precision { min: 0, max: max.max(0) as usize, requested };
    }
    match opt_int(a, precision_at).map(|p| p.max(0) as usize).or(default_precision) {
        Some(p) => Precision { min: p, max: p, requested },
        None => Precision { min: 0, max: 3, requested },
    }
}

fn number_arg(a: &[Value], i: usize) -> f64 {
    arg(a, i).to_float()
}

fn plain_format(n: f64, p: &Precision) -> String {
    if !n.is_finite() {
        return if n.is_nan() { "NaN".into() } else if n > 0.0 { "∞".into() } else { "-∞".into() };
    }
    format_decimal(n, p.min, p.max)
}

fn currency_entry(code: &str) -> (String, usize) {
    match crate::currency_table::CURRENCIES.binary_search_by_key(&code, |(c, _, _)| *c) {
        Ok(i) => {
            let (_, symbol, digits) = crate::currency_table::CURRENCIES[i];
            (symbol.to_owned(), digits)
        }
        Err(_) => (format!("{code}\u{a0}"), 2),
    }
}

fn currency(a: &[Value]) -> String {
    let n = number_arg(a, 0);
    let code = match text(a, 1).as_str() {
        "" => "USD".to_owned(),
        other => other.to_uppercase(),
    };
    let (symbol, default_digits) = currency_entry(&code);
    let digits = opt_int(a, 3).map(|p| p.max(0) as usize).unwrap_or(default_digits);
    let body = format_decimal(n.abs(), digits, digits);
    let is_zero = body.chars().all(|c| matches!(c, '0' | '.' | ','));
    let sign = if n < 0.0 && !is_zero { "-" } else { "" };
    format!("{sign}{symbol}{body}")
}

fn percentage(a: &[Value]) -> String {
    let p = match opt_int(a, 2) {
        Some(max) => Precision { min: 0, max: max.max(0) as usize, requested: 0 },
        None => {
            let digits = opt_int(a, 1).unwrap_or(0).max(0) as usize;
            Precision { min: digits, max: digits, requested: digits as i64 }
        }
    };
    format!("{}%", plain_format(number_arg(a, 0), &p))
}

fn file_size(a: &[Value]) -> String {
    const UNITS: [&str; 9] = ["B", "KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
    let mut bytes = number_arg(a, 0);
    let p = precision_of(a, 1, 2, Some(0));
    if !bytes.is_finite() {
        return format!("{} B", plain_format(bytes, &p));
    }
    let mut i = 0;
    while bytes.abs() / 1024.0 > 0.9 && i < UNITS.len() - 1 {
        bytes /= 1024.0;
        i += 1;
    }
    format!("{} {}", plain_format(bytes, &p), UNITS[i])
}

fn unit_suffix(abbreviate: bool, exponent: i32) -> &'static str {
    let short = ["", "K", "M", "B", "T", "Q"];
    let long = ["", " thousand", " million", " billion", " trillion", " quadrillion"];
    let table = if abbreviate { short } else { long };
    table.get((exponent / 3) as usize).copied().unwrap_or("")
}

fn summarize(n: f64, p: &Precision, abbreviate: bool) -> String {
    if !n.is_finite() {
        return plain_format(n, p);
    }
    if n == 0.0 {
        return if p.requested > 0 { plain_format(0.0, p) } else { "0".to_owned() };
    }
    if n < 0.0 {
        let summary = summarize(-n, p, abbreviate);
        return if summary == summarize(0.0, p, abbreviate) { summary } else { format!("-{summary}") };
    }
    if n >= 1e15 {
        return format!("{}{}", summarize(n / 1e15, p, abbreviate), unit_suffix(abbreviate, 15));
    }
    let exponent = n.log10().floor() as i32;
    let mut display = (exponent - exponent % 3).max(0);
    let mut scaled = n / 10f64.powi(display);
    let mut formatted = plain_format(scaled, p);
    if formatted.replace(',', "").parse::<f64>().unwrap_or(0.0) >= 1000.0 && display + 3 <= 15 {
        scaled /= 1000.0;
        display += 3;
        formatted = plain_format(scaled, p);
    }
    format!("{formatted}{}", unit_suffix(abbreviate, display)).trim().to_owned()
}

fn ordinal(n: i64) -> String {
    let tens = n.abs() % 100;
    let suffix = match (tens, n.abs() % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{}{suffix}", format_integer(n))
}

fn clamp(a: &[Value]) -> Value {
    let (n, low, high) = (arg(a, 0), arg(a, 1), arg(a, 2));
    let raised = if n.lt(&low) { low } else { n };
    if high.lt(&raised) { high } else { raised }
}

fn trim_number(a: &[Value]) -> Value {
    match arg(a, 0) {
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Value::Int(f as i64),
        other => other,
    }
}

pub fn call(method: &str, a: &[Value]) -> Option<Result<Value>> {
    let out = match method {
        "format" => Value::Str(plain_format(number_arg(a, 0), &precision_of(a, 1, 2, None))),
        "currency" => Value::Str(currency(a)),
        "percentage" => Value::Str(percentage(a)),
        "fileSize" => Value::Str(file_size(a)),
        "abbreviate" => Value::Str(summarize(number_arg(a, 0), &precision_of(a, 1, 2, Some(0)), true)),
        "forHumans" => Value::Str(summarize(number_arg(a, 0), &precision_of(a, 1, 2, Some(0)), false)),
        "ordinal" => Value::Str(ordinal(arg(a, 0).to_int())),
        "clamp" => clamp(a),
        "trim" => trim_number(a),
        _ => return None,
    };
    Some(Ok(out))
}
