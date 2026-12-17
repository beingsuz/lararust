use crate::datetime::{DAY_NAMES, Fields, MONTH_NAMES, Moment, days_in_month};

#[derive(Default)]
struct Parsed {
    date: Option<(i64, i64, i64)>,
    time: Option<(i64, i64, i64, i64)>,
    zone: Option<(i64, String)>,
    years: i64,
    months: i64,
    days: i64,
    hours: i64,
    minutes: i64,
    seconds: i64,
    weekday: Option<(i64, i64)>,
    week_start: bool,
    first_last: Option<bool>,
    pending_month: Option<i64>,
    reset_time: bool,
}

fn month_from_name(token: &str) -> Option<i64> {
    let lower = token.trim_end_matches(['.', ',']).to_lowercase();
    MONTH_NAMES
        .iter()
        .position(|m| {
            let m = m.to_lowercase();
            m == lower || (lower.len() >= 3 && m.starts_with(&lower) && lower.len() == 3) || (lower == "sept" && m == "september")
        })
        .map(|i| i as i64 + 1)
}

fn weekday_from_name(token: &str) -> Option<i64> {
    let lower = token.to_lowercase();
    DAY_NAMES
        .iter()
        .position(|d| {
            let d = d.to_lowercase();
            d == lower || (lower.len() == 3 && d.starts_with(&lower))
        })
        .map(|i| i as i64)
}

fn unit_of(token: &str) -> Option<&'static str> {
    let lower = token.trim_end_matches(',').to_lowercase();
    Some(match lower.trim_end_matches('s') {
        "sec" | "second" => "second",
        "min" | "minute" => "minute",
        "hour" => "hour",
        "day" => "day",
        "week" => "week",
        "fortnight" => "fortnight",
        "month" => "month",
        "year" => "year",
        _ => return None,
    })
}

fn apply_unit(p: &mut Parsed, unit: &str, amount: i64) {
    match unit {
        "second" => p.seconds += amount,
        "minute" => p.minutes += amount,
        "hour" => p.hours += amount,
        "day" => p.days += amount,
        "week" => p.days += amount * 7,
        "fortnight" => p.days += amount * 14,
        "month" => p.months += amount,
        _ => p.years += amount,
    }
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

fn parse_date_token(t: &str) -> Option<(i64, i64, i64)> {
    parse_raw_date(t).filter(|(_, m, d)| (1..=12).contains(m) && (1..=31).contains(d))
}

fn parse_raw_date(t: &str) -> Option<(i64, i64, i64)> {
    for sep in ['-', '/', '.'] {
        let parts: Vec<&str> = t.split(sep).collect();
        if parts.len() != 3 {
            continue;
        }
        let nums: Option<Vec<i64>> = parts.iter().map(|p| digits(p)).collect();
        let nums = nums?;
        if parts[0].len() == 4 {
            return Some((nums[0], nums[1], nums[2]));
        }
        if parts[2].len() == 4 && sep == '/' {
            return Some((nums[2], nums[0], nums[1]));
        }
        if parts[2].len() == 4 {
            return Some((nums[2], nums[1], nums[0]));
        }
    }
    if t.len() == 8 {
        return Some((digits(&t[..4])?, digits(&t[4..6])?, digits(&t[6..])?));
    }
    None
}

fn split_zone(t: &str) -> (&str, Option<(i64, String)>) {
    if let Some(stripped) = t.strip_suffix(['z', 'Z']) {
        return (stripped, Some((0, "UTC".to_owned())));
    }
    for (i, c) in t.char_indices().rev() {
        if (c == '+' || c == '-') && i > 0 {
            if let Some(offset) = parse_offset(&t[i..]) {
                return (&t[..i], Some((offset, format_zone(offset))));
            }
            break;
        }
    }
    (t, None)
}

fn format_zone(offset: i64) -> String {
    crate::datetime::format_offset(offset, true)
}

fn parse_offset(t: &str) -> Option<i64> {
    let sign = match t.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let body: String = t[1..].chars().filter(|c| *c != ':').collect();
    let (h, m) = match body.len() {
        1 | 2 => (digits(&body)?, 0),
        4 => (digits(&body[..2])?, digits(&body[2..])?),
        _ => return None,
    };
    Some(sign * (h * 3600 + m * 60))
}

fn parse_time_token(raw: &str) -> Option<((i64, i64, i64, i64), Option<(i64, String)>, Option<bool>)> {
    let lower = raw.to_lowercase();
    let (body, meridiem) = match lower.strip_suffix("am") {
        Some(b) => (b.to_owned(), Some(false)),
        None => match lower.strip_suffix("pm") {
            Some(b) => (b.to_owned(), Some(true)),
            None => (lower.clone(), None),
        },
    };
    let (body, zone) = split_zone(&body);
    let (clock, frac) = body.split_once('.').unwrap_or((body, ""));
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() > 3 || (parts.len() == 1 && meridiem.is_none()) {
        return None;
    }
    let nums: Option<Vec<i64>> = parts.iter().map(|p| digits(p)).collect();
    let nums = nums?;
    let micro = if frac.is_empty() { 0 } else { digits(&format!("{:0<6}", &frac[..frac.len().min(6)]))? };
    let (h, i, s) = (nums[0], *nums.get(1).unwrap_or(&0), *nums.get(2).unwrap_or(&0));
    if h > 24 || i > 59 || s > 60 {
        return None;
    }
    Some(((h, i, s, micro), zone, meridiem))
}

fn apply_meridiem(hour: i64, pm: bool) -> i64 {
    match (hour % 12, pm) {
        (h, true) => h + 12,
        (h, false) => h,
    }
}

fn split_iso(token: &str) -> Vec<String> {
    if let Some(pos) = token.find(['T', 't']) {
        let (date, time) = (&token[..pos], &token[pos + 1..]);
        if parse_date_token(date).is_some() && !time.is_empty() {
            return vec![date.to_owned(), time.to_owned()];
        }
    }
    vec![token.to_owned()]
}

struct Cursor {
    tokens: Vec<String>,
    pos: usize,
}

impl Cursor {
    fn peek(&self, ahead: usize) -> Option<&str> {
        self.tokens.get(self.pos + ahead).map(String::as_str)
    }
}

pub fn parse(input: &str, now: &Moment) -> Option<Moment> {
    let input = input.trim();
    if input.is_empty() {
        return Some(now.clone());
    }
    if let Some(rest) = input.strip_prefix('@') {
        return parse_timestamp(rest);
    }
    let tokens: Vec<String> = input.split_whitespace().flat_map(split_iso).collect();
    let mut cursor = Cursor { tokens, pos: 0 };
    let mut p = Parsed::default();
    while cursor.pos < cursor.tokens.len() {
        consume(&mut cursor, &mut p)?;
    }
    Some(resolve(&p, now))
}

fn parse_timestamp(rest: &str) -> Option<Moment> {
    let (whole, frac) = rest.split_once('.').unwrap_or((rest, ""));
    let ts: i64 = whole.parse().ok()?;
    let micro = if frac.is_empty() { 0 } else { digits(&format!("{:0<6}", &frac[..frac.len().min(6)]))? };
    Some(Moment { ts, micro, offset: 0, zone: "+00:00".into() })
}

fn consume(c: &mut Cursor, p: &mut Parsed) -> Option<()> {
    let token = c.tokens[c.pos].clone();
    let lower = token.to_lowercase();
    c.pos += 1;
    if consume_keyword(&lower, p) || consume_zone_name(&lower, p) {
        return Some(());
    }
    if let Some(date) = parse_date_token(&lower) {
        p.date = Some(date);
        return Some(());
    }
    if p.date.is_some() && p.time.is_none() && lower.len() == 6 && digits(&lower).is_some() {
        p.time = Some((digits(&lower[..2])?, digits(&lower[2..4])?, digits(&lower[4..])?, 0));
        return Some(());
    }
    if let Some(done) = consume_time(&token, c, p) {
        return done.then_some(());
    }
    if consume_named_date(&lower, c, p) || consume_relative(&lower, c, p) {
        return Some(());
    }
    None
}

fn consume_keyword(lower: &str, p: &mut Parsed) -> bool {
    match lower {
        "now" => true,
        "today" | "midnight" => {
            p.time = Some((0, 0, 0, 0));
            true
        }
        "noon" => {
            p.time = Some((12, 0, 0, 0));
            true
        }
        "tomorrow" => {
            p.days += 1;
            p.reset_time = true;
            true
        }
        "yesterday" => {
            p.days -= 1;
            p.reset_time = true;
            true
        }
        _ => false,
    }
}

fn is_clock_offset(token: &str) -> bool {
    let body = token.strip_prefix(['+', '-']);
    body.is_some_and(|b| {
        let digits: String = b.chars().filter(|c| *c != ':').collect();
        digits.len() == 4 && digits.bytes().all(|c| c.is_ascii_digit())
    })
}

fn consume_zone_name(lower: &str, p: &mut Parsed) -> bool {
    if p.time.is_some() && is_clock_offset(lower) {
        p.zone = parse_offset(lower).map(|o| (o, format_zone(o)));
        return p.zone.is_some();
    }
    if matches!(lower, "utc" | "gmt" | "z") {
        p.zone = Some((0, "UTC".to_owned()));
        return true;
    }
    false
}

fn consume_time(token: &str, c: &mut Cursor, p: &mut Parsed) -> Option<bool> {
    let (mut time, zone, mut meridiem) = parse_time_token(token)?;
    if meridiem.is_none() {
        meridiem = match c.peek(0).map(str::to_lowercase).as_deref() {
            Some("am") => Some(false),
            Some("pm") => Some(true),
            _ => None,
        };
        if meridiem.is_some() {
            c.pos += 1;
        }
    }
    if let Some(pm) = meridiem {
        time.0 = apply_meridiem(time.0, pm);
    }
    p.time = Some(time);
    if zone.is_some() {
        p.zone = zone;
    }
    Some(true)
}

fn consume_named_date(lower: &str, c: &mut Cursor, p: &mut Parsed) -> bool {
    if let Some(month) = month_from_name(lower) {
        return finish_month_first(month, c, p);
    }
    let day_text = lower.trim_end_matches(['.', ',']);
    let day_digits = day_text.trim_end_matches("st").trim_end_matches("nd").trim_end_matches("rd").trim_end_matches("th");
    if let (Some(day), Some(month)) = (digits(day_digits), c.peek(0).and_then(month_from_name)) {
        if (1..=31).contains(&day) {
            c.pos += 1;
            return finish_day_first(day, month, c, p);
        }
    }
    false
}

fn finish_month_first(month: i64, c: &mut Cursor, p: &mut Parsed) -> bool {
    let (mut day, mut year) = (1, None);
    if let Some(next) = c.peek(0) {
        let cleaned = next.trim_end_matches(',').trim_end_matches("st").trim_end_matches("nd").trim_end_matches("rd").trim_end_matches("th");
        match (digits(cleaned), cleaned.len()) {
            (Some(n), 4) => {
                year = Some(n);
                c.pos += 1;
            }
            (Some(n), 1 | 2) if (1..=31).contains(&n) => {
                day = n;
                c.pos += 1;
                if let Some(y) = c.peek(0).and_then(|t| digits(t.trim_end_matches(','))).filter(|_| c.peek(0).is_some_and(|t| t.trim_end_matches(',').len() == 4)) {
                    year = Some(y);
                    c.pos += 1;
                }
            }
            _ => {}
        }
    }
    p.pending_month = None;
    p.date = Some((year.unwrap_or(-1), month, day));
    true
}

fn finish_day_first(day: i64, month: i64, c: &mut Cursor, p: &mut Parsed) -> bool {
    let mut year = -1;
    if let Some(y) = c.peek(0).filter(|t| t.len() == 4).and_then(digits) {
        year = y;
        c.pos += 1;
    }
    p.date = Some((year, month, day));
    true
}

fn consume_relative(lower: &str, c: &mut Cursor, p: &mut Parsed) -> bool {
    if lower == "first" || lower == "last" {
        if c.peek(0) == Some("day") && c.peek(1) == Some("of") {
            p.first_last = Some(lower == "first");
            c.pos += 2;
            return true;
        }
    }
    if let Some(sign) = relative_word(lower) {
        return consume_relative_word(sign, c, p);
    }
    if let Some(day) = weekday_from_name(lower) {
        p.weekday = Some((day, 0));
        p.reset_time = true;
        return true;
    }
    consume_signed_amount(lower, c, p)
}

fn relative_word(lower: &str) -> Option<i64> {
    match lower {
        "next" => Some(1),
        "last" | "previous" => Some(-1),
        "this" => Some(0),
        _ => None,
    }
}

fn consume_relative_word(sign: i64, c: &mut Cursor, p: &mut Parsed) -> bool {
    let Some(next) = c.peek(0).map(str::to_lowercase) else { return false };
    if let Some(unit) = unit_of(&next) {
        c.pos += 1;
        apply_unit(p, unit, sign);
        p.week_start |= unit == "week";
        return true;
    }
    if let Some(day) = weekday_from_name(&next) {
        c.pos += 1;
        p.weekday = Some((day, sign));
        p.reset_time = true;
        return true;
    }
    false
}

fn consume_signed_amount(lower: &str, c: &mut Cursor, p: &mut Parsed) -> bool {
    let (number_part, unit_part) = split_number_unit(lower);
    let Some(amount) = number_part else { return false };
    let unit_text = match unit_part {
        Some(u) => u,
        None => match c.peek(0).map(str::to_owned) {
            Some(next) => {
                c.pos += 1;
                next
            }
            None => return false,
        },
    };
    let Some(unit) = unit_of(&unit_text) else { return false };
    let ago = c.peek(0).map(str::to_lowercase).as_deref() == Some("ago");
    if ago {
        c.pos += 1;
    }
    apply_unit(p, unit, if ago { -amount } else { amount });
    true
}

fn split_number_unit(token: &str) -> (Option<i64>, Option<String>) {
    let sign_len = usize::from(token.starts_with(['+', '-']));
    let digit_end = token[sign_len..].bytes().take_while(u8::is_ascii_digit).count() + sign_len;
    if digit_end == sign_len {
        return (None, None);
    }
    let Ok(amount) = token[..digit_end].parse::<i64>() else { return (None, None) };
    let rest = &token[digit_end..];
    (Some(amount), (!rest.is_empty()).then(|| rest.to_owned()))
}

fn resolve(p: &Parsed, now: &Moment) -> Moment {
    let (offset, zone) = match &p.zone {
        Some((offset, name)) => (*offset, name.clone()),
        None => (now.offset, now.zone.clone()),
    };
    let anchor = Moment { offset, zone: zone.clone(), ..now.clone() };
    let base = anchor.fields();
    let (mut fields, micro) = base_fields(p, &base, now);
    apply_relative(p, &mut fields);
    let mut moment = Moment { ts: 0, micro, offset, zone };
    moment = moment.with_fields(fields);
    apply_week_start(p, &mut moment);
    apply_weekday(p, &mut moment);
    apply_first_last(p, &mut moment);
    moment
}

fn base_fields(p: &Parsed, base: &Fields, now: &Moment) -> (Fields, i64) {
    let mut fields = *base;
    let mut micro = now.micro;
    if let Some((y, m, d)) = p.date {
        fields.year = if y < 0 { base.year } else { y };
        fields.month = m;
        fields.day = d;
        if y >= 0 {
            fields.hour = 0;
            fields.minute = 0;
            fields.second = 0;
            micro = 0;
        }
    }
    if let Some((h, i, s, us)) = p.time {
        fields.hour = h;
        fields.minute = i;
        fields.second = s;
        micro = us;
    } else if p.reset_time {
        fields.hour = 0;
        fields.minute = 0;
        fields.second = 0;
        micro = 0;
    }
    (fields, micro)
}

fn apply_relative(p: &Parsed, f: &mut Fields) {
    if p.first_last.is_some() {
        f.day = 1;
    }
    f.year += p.years;
    f.month += p.months;
    f.day += p.days;
    f.hour += p.hours;
    f.minute += p.minutes;
    f.second += p.seconds;
}

fn apply_week_start(p: &Parsed, m: &mut Moment) {
    if p.week_start && p.weekday.is_none() {
        let back = (m.fields().weekday() + 6) % 7;
        m.ts -= back * 86_400;
    }
}

fn apply_weekday(p: &Parsed, m: &mut Moment) {
    let Some((target, direction)) = p.weekday else { return };
    let current = m.fields().weekday();
    let ahead = (target - current).rem_euclid(7);
    let shift = match direction {
        0 => ahead,
        d if d > 0 => if ahead == 0 { 7 } else { ahead },
        _ => -(if ahead == 0 { 7 } else { 7 - ahead }),
    };
    m.ts += shift * 86_400;
}

fn apply_first_last(p: &Parsed, m: &mut Moment) {
    let Some(first) = p.first_last else { return };
    let mut f = m.fields();
    f.day = if first { 1 } else { days_in_month(f.year, f.month) };
    m.ts = f.to_local() - m.offset;
}
