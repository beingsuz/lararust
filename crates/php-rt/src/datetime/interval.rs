use std::cmp::Ordering;

use super::calendar::SECS_PER_DAY;
use super::time::{Rel, Time, ZONE_ID, do_range_limit, hms_to_seconds, rel_normalize};
use super::zone::offset_info;

fn fields(t: &Time) -> (i64, i64, i64, i64, i64, i64, i64) {
    (t.y, t.m, t.d, t.h, t.i, t.s, t.us)
}

fn sort<'a>(one: &'a Time, two: &'a Time, rt: &mut Rel) -> (&'a Time, &'a Time) {
    let swap = if one.zone_type == ZONE_ID && two.zone_type == ZONE_ID && one.tz_name() == two.tz_name() {
        fields(one) > fields(two)
    } else {
        (one.sse, one.us) > (two.sse, two.us)
    };
    if swap {
        rt.invert = true;
        (two, one)
    } else {
        (one, two)
    }
}

fn decimal_hour(t: &Time) -> f64 {
    let (h, i, s, us) = (t.h as f64, t.i as f64, t.s as f64, t.us as f64);
    if t.h >= 0 { h + i / 60.0 + s / 3600.0 + us / 3_600_000_000.0 } else { h - i / 60.0 - s / 3600.0 - us / 3_600_000_000.0 }
}

pub fn diff_days(one: &Time, two: &Time) -> i64 {
    if one.same_timezone(two) {
        let (earliest, latest) = if one.compare(two) == Ordering::Less { (one, two) } else { (two, one) };
        let mut days = (one.epoch_days() - two.epoch_days()).abs();
        if decimal_hour(latest) < decimal_hour(earliest) && days > 0 {
            days -= 1;
        }
        days
    } else {
        (((one.sse - two.sse) as f64).floor() / 86_400.0).abs() as i64
    }
}

fn base_normalize(base: &Time, rt: &mut Rel) {
    let (mut y, mut m) = (base.y, base.m);
    rel_normalize(&mut y, &mut m, rt);
}

fn diff_with_tzid(one: &Time, two: &Time) -> Rel {
    let mut rt = Rel::new();
    let (one, two) = sort(one, two, &mut rt);
    let mut dst_corr = two.z - one.z;
    let dst_h_corr = dst_corr / 3600;
    let dst_m_corr = (dst_corr % 3600) / 60;
    rt.y = two.y - one.y;
    rt.m = two.m - one.m;
    rt.d = two.d - one.d;
    rt.h = two.h - one.h;
    rt.i = two.i - one.i;
    rt.s = two.s - one.s;
    rt.us = two.us - one.us;
    rt.days = diff_days(one, two);
    if two.sse < one.sse {
        let flipped = (rt.i * 60 + rt.s - dst_corr).abs();
        rt.h = flipped / 3600;
        rt.i = (flipped - rt.h * 3600) / 60;
        rt.s = flipped % 60;
        rt.invert = !rt.invert;
    }
    base_normalize(if rt.invert { one } else { two }, &mut rt);
    let tz = two.tz.as_ref();
    if one.dst == 1 && two.dst == 0 {
        if tz.is_some() && two.sse - one.sse + dst_corr < SECS_PER_DAY {
            rt.h -= dst_h_corr;
            rt.i -= dst_m_corr;
        }
    } else if one.dst == 0 && two.dst == 1 {
        if let Some(tz) = tz {
            let trans = offset_info(tz, two.sse).transition;
            if !(one.sse + SECS_PER_DAY > trans && one.sse + SECS_PER_DAY <= trans + dst_corr)
                && two.sse >= trans
                && (two.sse - one.sse + dst_corr) % SECS_PER_DAY > two.sse - trans
            {
                rt.h -= dst_h_corr;
                rt.i -= dst_m_corr;
            }
        }
    } else if two.sse - one.sse >= SECS_PER_DAY
        && let Some(tz) = tz
    {
        let info = offset_info(tz, two.sse - two.z);
        dst_corr = one.z - info.offset;
        if two.sse >= info.transition - dst_corr && two.sse < info.transition {
            rt.d -= 1;
            rt.h = 24;
        }
    }
    rt
}

pub fn diff(one: &Time, two: &Time) -> Rel {
    if one.zone_type == ZONE_ID && two.zone_type == ZONE_ID && one.tz_name() == two.tz_name() {
        return diff_with_tzid(one, two);
    }
    let mut rt = Rel::new();
    let (one, two) = sort(one, two, &mut rt);
    rt.y = two.y - one.y;
    rt.m = two.m - one.m;
    rt.d = two.d - one.d;
    rt.h = two.h - one.h;
    if one.zone_type != ZONE_ID {
        rt.h += one.dst;
    }
    if two.zone_type != ZONE_ID {
        rt.h -= two.dst;
    }
    rt.i = two.i - one.i;
    rt.s = two.s - one.s - two.z + one.z;
    rt.us = two.us - one.us;
    rt.days = diff_days(one, two);
    base_normalize(if rt.invert { one } else { two }, &mut rt);
    rt
}

fn special(interval: &Rel) -> bool {
    interval.have_weekday_relative || interval.have_special_relative
}

fn signed(interval: &Rel, bias: i64) -> Rel {
    Rel {
        y: interval.y * bias,
        m: interval.m * bias,
        d: interval.d * bias,
        h: interval.h * bias,
        i: interval.i * bias,
        s: interval.s * bias,
        us: interval.us * bias,
        ..Rel::default()
    }
}

pub fn add(old: &Time, interval: &Rel) -> Time {
    let mut t = old.clone();
    if special(interval) {
        t.relative = interval.clone();
    } else {
        t.relative = signed(interval, if interval.invert { -1 } else { 1 });
    }
    t.have_relative = true;
    t.update_ts(None);
    t.update_from_sse();
    t.have_relative = false;
    t
}

pub fn sub(old: &Time, interval: &Rel) -> Time {
    let mut t = old.clone();
    t.relative = signed(interval, if interval.invert { 1 } else { -1 });
    t.have_relative = true;
    t.update_ts(None);
    t.update_from_sse();
    t.have_relative = false;
    t
}

fn wall(old: &Time, interval: &Rel, direction: i64) -> Time {
    let mut t = old.clone();
    t.have_relative = true;
    if special(interval) {
        t.relative = interval.clone();
        t.update_ts(None);
        t.update_from_sse();
    } else {
        let bias = if interval.invert { -1 } else { 1 } * direction;
        t.relative = Rel { y: interval.y * bias, m: interval.m * bias, d: interval.d * bias, ..Rel::default() };
        if t.relative.y != 0 || t.relative.m != 0 || t.relative.d != 0 {
            t.update_ts(None);
        }
        if interval.us == 0 {
            t.sse += bias * hms_to_seconds(interval.h, interval.i, interval.s);
            t.update_from_sse();
        } else {
            let mut temp = interval.clone();
            do_range_limit(0, 1_000_000, 1_000_000, &mut temp.us, &mut temp.s);
            t.sse += bias * hms_to_seconds(temp.h, temp.i, temp.s);
            t.update_from_sse();
            t.us += temp.us * bias;
            t.normalize();
            t.update_ts(None);
        }
        t.normalize();
    }
    if t.zone_type == ZONE_ID
        && let Some(tz) = t.tz.clone()
    {
        t.set_timezone(&tz);
    }
    t.have_relative = false;
    t
}

pub fn add_wall(old: &Time, interval: &Rel) -> Time {
    wall(old, interval, 1)
}

pub fn sub_wall(old: &Time, interval: &Rel) -> Time {
    wall(old, interval, -1)
}

pub fn parse_iso(spec: &str) -> Result<Rel, bool> {
    let s = spec.trim_matches(|c: char| c.is_ascii_whitespace());
    if s.is_empty() {
        return Err(true);
    }
    let bytes = s.as_bytes();
    let mut rel = Rel { days: super::calendar::UNSET, ..Rel::default() };
    let mut pos = 0;
    let mut have_period = false;
    let mut have_dates = 0;
    while pos < bytes.len() {
        let rest = &s[pos..];
        if let Some(len) = combined(rest) {
            let nums: Vec<i64> = rest[1..len].split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect();
            if let [y, m, d, h, i, sec] = nums[..] {
                (rel.y, rel.m, rel.d, rel.h, rel.i, rel.s) = (y, m, d, h, i, sec);
            }
            have_period = true;
            pos += len;
            continue;
        }
        if let Some(len) = period_len(rest) {
            if !fill_period(&rest[..len], &mut rel) {
                return Err(true);
            }
            have_period = true;
            pos += len;
            continue;
        }
        if let Some(len) = recurrences_len(rest) {
            pos += len;
            continue;
        }
        if let Some(len) = datetime_len(rest) {
            have_dates += 1;
            pos += len;
            continue;
        }
        if matches!(bytes[pos], b' ' | b'.' | b',' | b'\t' | b'/' | b'\n' | 0) {
            pos += 1;
            continue;
        }
        return Err(true);
    }
    if have_period {
        return Ok(rel);
    }
    let _ = have_dates;
    Err(false)
}

fn digits_len(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

fn recurrences_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'R') {
        return None;
    }
    let n = digits_len(&b[1..]);
    (n > 0).then_some(1 + n)
}

fn datetime_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let all_digits = |r: std::ops::Range<usize>| b.get(r.clone()).is_some_and(|x| x.len() == r.len() && x.iter().all(u8::is_ascii_digit));
    if b.len() >= 16 && all_digits(0..8) && b[8] == b'T' && all_digits(9..15) && b[15] == b'Z' {
        return Some(16);
    }
    if b.len() >= 20
        && all_digits(0..4)
        && b[4] == b'-'
        && all_digits(5..7)
        && b[7] == b'-'
        && all_digits(8..10)
        && b[10] == b'T'
        && all_digits(11..13)
        && b[13] == b':'
        && all_digits(14..16)
        && b[16] == b':'
        && all_digits(17..19)
        && b[19] == b'Z'
    {
        return Some(20);
    }
    None
}

fn combined(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let shape = b"P0000-00-00T00:00:00";
    if b.len() < shape.len() {
        return None;
    }
    for (i, want) in shape.iter().enumerate() {
        let ok = if *want == b'0' { b[i].is_ascii_digit() } else { b[i] == *want };
        if !ok {
            return None;
        }
    }
    let num = |r: std::ops::Range<usize>| s[r].parse::<i64>().unwrap_or(99);
    let ok = num(6..8) <= 12 && num(9..11) <= 31 && num(12..14) <= 24 && num(15..17) <= 59 && num(18..20) <= 59;
    ok.then_some(shape.len())
}

fn period_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'P') {
        return None;
    }
    let mut pos = 1;
    let mut best = 1;
    for unit in [b'Y', b'M', b'W', b'D'] {
        let n = digits_len(&b[pos..]);
        if n > 0 && b.get(pos + n) == Some(&unit) {
            pos += n + 1;
            best = pos;
        }
    }
    if b.get(pos) == Some(&b'T') {
        let mut tpos = pos + 1;
        best = best.max(tpos);
        for unit in [b'H', b'M', b'S'] {
            let n = digits_len(&b[tpos..]);
            if n > 0 && b.get(tpos + n) == Some(&unit) {
                tpos += n + 1;
                best = tpos;
            }
        }
    }
    Some(best)
}

fn fill_period(token: &str, rel: &mut Rel) -> bool {
    let b = token.as_bytes();
    let mut pos = 1;
    let mut in_time = false;
    loop {
        if b.get(pos) == Some(&b'T') {
            in_time = true;
            pos += 1;
        }
        if pos >= b.len() {
            return false;
        }
        let n = digits_len(&b[pos..]).min(12);
        let nr: i64 = token[pos..pos + n].parse().unwrap_or(0);
        pos += n;
        match b.get(pos) {
            Some(b'Y') => rel.y = nr,
            Some(b'W') => rel.d += nr * 7,
            Some(b'D') => rel.d += nr,
            Some(b'H') => rel.h = nr,
            Some(b'S') => rel.s = nr,
            Some(b'M') if in_time => rel.i = nr,
            Some(b'M') => rel.m = nr,
            _ => return false,
        }
        pos += 1;
        if pos >= b.len() {
            return true;
        }
    }
}
