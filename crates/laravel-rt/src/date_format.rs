use crate::datetime::{DAY_NAMES, Fields, MONTH_NAMES, Moment, days_in_month, format_offset, is_leap};

fn ordinal_suffix(day: i64) -> &'static str {
    match (day % 100, day % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

fn hour12(hour: i64) -> i64 {
    match hour % 12 {
        0 => 12,
        h => h,
    }
}

fn zone_abbreviation(m: &Moment) -> String {
    match m.zone.as_str() {
        "UTC" => "UTC".to_owned(),
        "+00:00" => "GMT+0000".to_owned(),
        _ => format!("GMT{}", format_offset(m.offset, false)),
    }
}

fn swatch(m: &Moment) -> String {
    let beats = ((m.ts + 3600).rem_euclid(86_400) as f64 / 86.4).floor() as i64;
    format!("{beats:03}")
}

fn letter(c: char, m: &Moment, f: &Fields) -> Option<String> {
    let day_name = DAY_NAMES[f.weekday() as usize];
    let month_name = MONTH_NAMES[(f.month - 1) as usize];
    let (iso_week, iso_year) = f.iso_week_and_year();
    Some(match c {
        'd' => format!("{:02}", f.day),
        'D' => day_name[..3].to_owned(),
        'j' => f.day.to_string(),
        'l' => day_name.to_owned(),
        'N' => f.iso_weekday().to_string(),
        'S' => ordinal_suffix(f.day).to_owned(),
        'w' => f.weekday().to_string(),
        'z' => f.day_of_year().to_string(),
        'W' => format!("{iso_week:02}"),
        'F' => month_name.to_owned(),
        'm' => format!("{:02}", f.month),
        'M' => month_name[..3].to_owned(),
        'n' => f.month.to_string(),
        't' => days_in_month(f.year, f.month).to_string(),
        'L' => i64::from(is_leap(f.year)).to_string(),
        'o' => iso_year.to_string(),
        'Y' => format!("{:04}", f.year),
        'x' => format!("{:04}", f.year),
        'X' => format!("{}{:04}", if f.year < 0 { '-' } else { '+' }, f.year.abs()),
        'y' => format!("{:02}", f.year.rem_euclid(100)),
        'a' => if f.hour < 12 { "am" } else { "pm" }.to_owned(),
        'A' => if f.hour < 12 { "AM" } else { "PM" }.to_owned(),
        'B' => swatch(m),
        'g' => hour12(f.hour).to_string(),
        'G' => f.hour.to_string(),
        'h' => format!("{:02}", hour12(f.hour)),
        'H' => format!("{:02}", f.hour),
        'i' => format!("{:02}", f.minute),
        's' => format!("{:02}", f.second),
        'u' => format!("{:06}", m.micro),
        'v' => format!("{:03}", m.micro / 1000),
        'e' => m.zone.clone(),
        'I' => "0".to_owned(),
        'O' => format_offset(m.offset, false),
        'P' => format_offset(m.offset, true),
        'p' => if m.offset == 0 { "Z".to_owned() } else { format_offset(m.offset, true) },
        'T' => zone_abbreviation(m),
        'Z' => m.offset.to_string(),
        'U' => m.ts.to_string(),
        _ => return None,
    })
}

fn composite(c: char, m: &Moment) -> Option<String> {
    match c {
        'c' => Some(format(m, "Y-m-d\\TH:i:sP")),
        'r' => Some(format(m, "D, d M Y H:i:s O")),
        _ => None,
    }
}

pub fn format(m: &Moment, pattern: &str) -> String {
    let f = m.fields();
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.extend(chars.next());
            continue;
        }
        match composite(c, m).or_else(|| letter(c, m, &f)) {
            Some(text) => out.push_str(&text),
            None => out.push(c),
        }
    }
    out
}
