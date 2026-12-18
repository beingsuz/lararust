use super::decimal::Dec;
use super::format::{Config, Spec};

pub enum Parsed {
    Number(Dec),
    NotANumber,
    Infinite(bool),
}

fn matches_at(text: &[char], at: usize, pattern: &str) -> Option<usize> {
    let wanted: Vec<char> = pattern.chars().collect();
    if text.len() >= at + wanted.len() && text[at..at + wanted.len()] == wanted[..] {
        Some(at + wanted.len())
    } else {
        None
    }
}

fn digit_run(text: &[char], mut at: usize) -> (String, usize) {
    let mut out = String::new();
    while let Some(c) = text.get(at).filter(|c| c.is_ascii_digit()) {
        out.push(*c);
        at += 1;
    }
    (out, at)
}

fn number(spec: &Spec, text: &[char], start: usize) -> Option<(Dec, usize)> {
    let mut at = start;
    let mut groups: Vec<String> = Vec::new();
    let (first, next) = digit_run(text, at);
    at = next;
    let mut integer = first.clone();
    let mut grouped = false;
    if !first.is_empty() {
        groups.push(first);
        while let Some(after) = matches_at(text, at, &spec.group) {
            let (run, next) = digit_run(text, after);
            if run.is_empty() {
                break;
            }
            grouped = true;
            integer.push_str(&run);
            groups.push(run);
            at = next;
        }
    }
    if grouped {
        let last = groups.len() - 1;
        let primary = spec.primary.max(1);
        let secondary = spec.secondary.max(1);
        let valid = groups.iter().enumerate().all(|(i, g)| {
            if i == 0 {
                g.len() <= secondary.max(primary)
            } else if i == last {
                g.len() == primary
            } else {
                g.len() == secondary
            }
        });
        if !valid {
            return None;
        }
    }
    let mut fraction = String::new();
    if let Some(after) = matches_at(text, at, &spec.decimal) {
        let (run, next) = digit_run(text, after);
        if !run.is_empty() || !integer.is_empty() {
            fraction = run;
            at = next;
        }
    }
    if integer.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut exponent: i32 = 0;
    let marker = spec.symbols.exponent.as_str();
    let exp_start = matches_at(text, at, marker).or_else(|| matches_at(text, at, "e")).or_else(|| matches_at(text, at, "E"));
    if let Some(after) = exp_start {
        let mut cursor = after;
        let mut negative = false;
        if let Some(next) = matches_at(text, cursor, &spec.symbols.minus).or_else(|| matches_at(text, cursor, "-")) {
            negative = true;
            cursor = next;
        } else if let Some(next) = matches_at(text, cursor, "+") {
            cursor = next;
        }
        let (run, next) = digit_run(text, cursor);
        if !run.is_empty() {
            exponent = run.parse::<i32>().unwrap_or(0);
            if negative {
                exponent = -exponent;
            }
            at = next;
        }
    }
    let mut digits: Vec<u8> = integer.bytes().chain(fraction.bytes()).map(|b| b - b'0').collect();
    let point = integer.len() as i32;
    if digits.is_empty() {
        digits.push(0);
    }
    let mut dec = Dec { neg: false, digits, point: point + exponent };
    dec.normalize();
    Some((dec, at))
}

fn attempt(spec: &Spec, text: &[char], start: usize, negative: bool) -> Option<(Parsed, usize)> {
    let (prefix, suffix) = if negative { (&spec.neg_prefix, &spec.neg_suffix) } else { (&spec.pos_prefix, &spec.pos_suffix) };
    let body_start = matches_at(text, start, prefix)?;
    if let Some(end) = matches_at(text, body_start, &spec.symbols.nan).and_then(|e| matches_at(text, e, suffix)) {
        return Some((Parsed::NotANumber, end));
    }
    if let Some(end) = matches_at(text, body_start, &spec.symbols.infinity).and_then(|e| matches_at(text, e, suffix)) {
        return Some((Parsed::Infinite(negative), end));
    }
    let (mut dec, end) = number(spec, text, body_start)?;
    let end = matches_at(text, end, suffix)?;
    dec.neg = negative;
    match spec.multiplier {
        100 => dec.shift(-2),
        1000 => dec.shift(-3),
        1 | 0 => {}
        other => {
            let value = dec.to_f64() / other as f64;
            dec = Dec::from_f64(value);
        }
    }
    Some((Parsed::Number(dec), end))
}

pub fn parse(spec: &Spec, text: &[char], start: usize) -> Option<(Parsed, usize)> {
    let positive = attempt(spec, text, start, false);
    let negative = attempt(spec, text, start, true);
    match (positive, negative) {
        (Some(p), Some(n)) => Some(if n.1 > p.1 { n } else { p }),
        (p, n) => p.or(n),
    }
}

pub fn parse_currency(config: &Config, text: &[char], start: usize) -> Option<(Parsed, usize, String)> {
    let mut codes: Vec<String> = vec![config.data.currency.to_owned()];
    codes.extend(config.data.symbols.iter().map(|(code, _)| (*code).to_owned()));
    for code in ["USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "CNY", "INR"] {
        codes.push(code.to_owned());
    }
    let mut best: Option<(Parsed, usize, String)> = None;
    for code in codes {
        if code == "XXX" {
            continue;
        }
        let spec = config.overridden(&code).spec();
        if let Some((parsed, end)) = parse(&spec, text, start)
            && best.as_ref().is_none_or(|(_, best_end, _)| end > *best_end)
        {
            best = Some((parsed, end, code));
        }
    }
    best
}
