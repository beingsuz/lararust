use super::calendar::{
    DAY_NAMES, MONTH_NAMES, UNSET, day_of_week, day_of_year, days_in_month, is_leap, iso_day_of_week, iso_week_from_date,
};
use super::time::{Rel, Time, ZONE_ABBR, ZONE_ID, ZONE_OFFSET};
use super::zone::offset_info;

struct Offset {
    offset: i64,
    is_dst: bool,
    abbr: String,
}

fn english_suffix(n: i64) -> &'static str {
    if (10..=19).contains(&n) {
        return "th";
    }
    match n % 10 {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

fn offset_of(t: &Time) -> Offset {
    match t.zone_type {
        ZONE_ABBR => Offset { offset: t.z + t.dst * 3600, is_dst: t.dst != 0, abbr: t.abbr.clone().unwrap_or_default() },
        ZONE_OFFSET => Offset {
            offset: t.z,
            is_dst: false,
            abbr: format!(
                "GMT{}{:02}{:02}",
                if t.z < 0 { '-' } else { '+' },
                (t.z / 3600).abs(),
                ((t.z % 3600) / 60).abs()
            ),
        },
        ZONE_ID => match &t.tz {
            Some(tz) => {
                let info = offset_info(tz, t.sse);
                Offset { offset: info.offset, is_dst: info.is_dst, abbr: info.abbr }
            }
            None => Offset { offset: 0, is_dst: false, abbr: String::new() },
        },
        _ => Offset { offset: 0, is_dst: false, abbr: String::new() },
    }
}

fn day_name(t: &Time) -> &'static str {
    DAY_NAMES[day_of_week(t.y, t.m, t.d) as usize]
}

fn month_name(m: i64) -> &'static str {
    MONTH_NAMES.get((m - 1).clamp(0, 11) as usize).copied().unwrap_or("")
}

fn signed_offset(localtime: bool, o: &Offset, colon: bool) -> String {
    if !localtime {
        return if colon { "+00:00".into() } else { "+0000".into() };
    }
    format!(
        "{}{:02}{}{:02}",
        if o.offset < 0 { '-' } else { '+' },
        (o.offset / 3600).abs(),
        if colon { ":" } else { "" },
        ((o.offset % 3600) / 60).abs()
    )
}

fn padded_year(y: i64, sign: &str) -> String {
    format!("{sign}{:04}", y.unsigned_abs())
}

pub fn format(pattern: &str, t: &Time, localtime: bool) -> String {
    let o = if localtime { offset_of(t) } else { Offset { offset: 0, is_dst: false, abbr: "GMT".into() } };
    let mut out = String::new();
    let mut iso: Option<(i64, i64)> = None;
    let bytes: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let mut week = || *iso.get_or_insert_with(|| iso_week_from_date(t.y, t.m, t.d));
        match c {
            'd' => out.push_str(&format!("{:02}", t.d)),
            'D' => out.push_str(&day_name(t)[..3]),
            'j' => out.push_str(&t.d.to_string()),
            'l' => out.push_str(day_name(t)),
            'S' => out.push_str(english_suffix(t.d)),
            'w' => out.push_str(&day_of_week(t.y, t.m, t.d).to_string()),
            'N' => out.push_str(&iso_day_of_week(t.y, t.m, t.d).to_string()),
            'z' => out.push_str(&day_of_year(t.y, t.m, t.d).to_string()),
            'W' => out.push_str(&format!("{:02}", week().0)),
            'o' => out.push_str(&week().1.to_string()),
            'F' => out.push_str(month_name(t.m)),
            'm' => out.push_str(&format!("{:02}", t.m)),
            'M' => out.push_str(&month_name(t.m)[..3.min(month_name(t.m).len())]),
            'n' => out.push_str(&t.m.to_string()),
            't' => out.push_str(&days_in_month(t.y, t.m).to_string()),
            'L' => out.push_str(if is_leap(t.y) { "1" } else { "0" }),
            'y' => out.push_str(&format!("{:02}", (t.y % 100) as i32)),
            'Y' => out.push_str(&padded_year(t.y, if t.y < 0 { "-" } else { "" })),
            'x' => out.push_str(&padded_year(t.y, if t.y < 0 { "-" } else if t.y >= 10_000 { "+" } else { "" })),
            'X' => out.push_str(&padded_year(t.y, if t.y < 0 { "-" } else { "+" })),
            'a' => out.push_str(if t.h >= 12 { "pm" } else { "am" }),
            'A' => out.push_str(if t.h >= 12 { "PM" } else { "AM" }),
            'B' => {
                let sse = t.sse;
                let mut retval = (sse - (sse - ((sse % 86_400) + 3600))) * 10;
                if retval < 0 {
                    retval += 864_000;
                }
                retval = (retval / 864) % 1000;
                out.push_str(&format!("{retval:03}"));
            }
            'g' => out.push_str(&(if t.h % 12 != 0 { t.h % 12 } else { 12 }).to_string()),
            'G' => out.push_str(&t.h.to_string()),
            'h' => out.push_str(&format!("{:02}", if t.h % 12 != 0 { t.h % 12 } else { 12 })),
            'H' => out.push_str(&format!("{:02}", t.h)),
            'i' => out.push_str(&format!("{:02}", t.i)),
            's' => out.push_str(&format!("{:02}", t.s)),
            'u' => out.push_str(&format!("{:06}", t.us)),
            'v' => out.push_str(&format!("{:03}", t.us / 1000)),
            'I' => out.push_str(if localtime && o.is_dst { "1" } else { "0" }),
            'p' if !localtime || o.abbr == "UTC" || o.abbr == "Z" || o.abbr == "GMT+0000" => out.push('Z'),
            'p' | 'P' => out.push_str(&signed_offset(localtime, &o, true)),
            'O' => out.push_str(&signed_offset(localtime, &o, false)),
            'T' => out.push_str(if localtime { &o.abbr } else { "GMT" }),
            'e' => {
                if !localtime {
                    out.push_str("UTC");
                } else {
                    match t.zone_type {
                        ZONE_ID => out.push_str(t.tz_name()),
                        ZONE_ABBR => out.push_str(&o.abbr),
                        ZONE_OFFSET => out.push_str(&offset_name(o.offset)),
                        _ => {}
                    }
                }
            }
            'Z' => out.push_str(&(if localtime { o.offset } else { 0 }).to_string()),
            'c' => {
                out.push_str(&format!(
                    "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}",
                    t.y,
                    t.m,
                    t.d,
                    t.h,
                    t.i,
                    t.s,
                    signed_offset(localtime, &o, true)
                ));
            }
            'r' => {
                out.push_str(&format!(
                    "{}, {:02} {} {:04} {:02}:{:02}:{:02} {}",
                    &day_name(t)[..3],
                    t.d,
                    &month_name(t.m)[..3],
                    t.y,
                    t.h,
                    t.i,
                    t.s,
                    signed_offset(localtime, &o, false)
                ));
            }
            'U' => out.push_str(&t.sse.to_string()),
            '\\' => {
                i += 1;
                if let Some(next) = bytes.get(i) {
                    out.push(*next);
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    out
}

pub fn offset_name(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let seconds = offset % 60;
    if seconds == 0 {
        format!("{sign}{:02}:{:02}", (offset / 3600).abs(), ((offset % 3600) / 60).abs())
    } else {
        format!("{sign}{:02}:{:02}:{:02}", (offset / 3600).abs(), ((offset % 3600) / 60).abs(), seconds.abs())
    }
}

pub fn interval_format(pattern: &str, t: &Rel) -> String {
    let mut out = String::new();
    let mut spec = false;
    for c in pattern.chars() {
        if !spec {
            if c == '%' {
                spec = true;
            } else {
                out.push(c);
            }
            continue;
        }
        spec = false;
        match c {
            'Y' => out.push_str(&format!("{:02}", t.y as i32)),
            'y' => out.push_str(&(t.y as i32).to_string()),
            'M' => out.push_str(&format!("{:02}", t.m as i32)),
            'm' => out.push_str(&(t.m as i32).to_string()),
            'D' => out.push_str(&format!("{:02}", t.d as i32)),
            'd' => out.push_str(&(t.d as i32).to_string()),
            'H' => out.push_str(&format!("{:02}", t.h as i32)),
            'h' => out.push_str(&(t.h as i32).to_string()),
            'I' => out.push_str(&format!("{:02}", t.i as i32)),
            'i' => out.push_str(&(t.i as i32).to_string()),
            'S' => out.push_str(&format!("{:02}", t.s)),
            's' => out.push_str(&t.s.to_string()),
            'F' => out.push_str(&format!("{:06}", t.us)),
            'f' => out.push_str(&t.us.to_string()),
            'a' => {
                if t.days as i32 != UNSET as i32 {
                    out.push_str(&(t.days as i32).to_string());
                } else {
                    out.push_str("(unknown)");
                }
            }
            'r' => out.push_str(if t.invert { "-" } else { "" }),
            'R' => out.push(if t.invert { '-' } else { '+' }),
            '%' => out.push('%'),
            other => {
                out.push('%');
                out.push(other);
            }
        }
    }
    out
}
