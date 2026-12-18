use super::calendar::{UNSET, date_from_isodate, valid_date, valid_time};
use super::scan::{Errors, Ptr};
use super::time::{Time, ZONE_OFFSET};

fn reset_all(t: &mut Time) {
    t.y = 1970;
    t.m = 1;
    t.d = 1;
    t.h = 0;
    t.i = 0;
    t.s = 0;
    t.us = 0;
    t.tz = None;
}

fn reset_unset(t: &mut Time) {
    for (field, default) in [(&mut t.y, 1970), (&mut t.m, 1), (&mut t.d, 1), (&mut t.h, 0), (&mut t.i, 0), (&mut t.s, 0), (&mut t.us, 0)] {
        if *field == UNSET {
            *field = default;
        }
    }
}

fn is_separator(c: u8) -> bool {
    matches!(c, b';' | b':' | b'/' | b'.' | b',' | b'-' | b'(' | b')')
}

pub fn parse_from_format(format: &str, input: &str) -> (Time, Errors) {
    let mut t = Time::unset();
    let mut errors = Errors::default();
    let fmt = format.as_bytes();
    let mut buf = input.as_bytes().to_vec();
    buf.push(0);
    let mut p = Ptr::new(&buf);
    let mut fi = 0;
    let mut allow_extra = false;
    let (iso_year, iso_week, iso_day) = (UNSET, UNSET, UNSET);
    let at = |p: &Ptr| (p.i, p.cur());
    macro_rules! fail {
        ($begin:expr, $msg:expr) => {{
            let begin: usize = $begin;
            errors.errors.push((begin, buf.get(begin).copied().unwrap_or(0), $msg.to_string()));
        }};
    }
    while fi < fmt.len() && p.cur() != 0 {
        let begin = p.i;
        let spec = fmt[fi];
        let check_number = |p: &Ptr| p.cur().is_ascii_digit();
        match spec {
            b'D' | b'l' => match p.lookup_relunit() {
                Some((_, mult)) => {
                    t.have_relative = true;
                    t.relative.have_weekday_relative = true;
                    t.relative.weekday = mult;
                    t.relative.weekday_behavior = 1;
                }
                None => fail!(begin, "A textual day could not be found"),
            },
            b'd' | b'j' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                t.d = p.get_nr(2);
                if t.d == UNSET {
                    fail!(begin, "A two digit day could not be found");
                } else {
                    t.have_date = 1;
                }
            }
            b'S' => p.skip_day_suffix(),
            b'z' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                if t.y == UNSET {
                    fail!(begin, "A 'day of year' can only come after a year has been found");
                }
                let tmp = p.get_nr(3);
                if tmp == UNSET {
                    fail!(begin, "A three digit day-of-year could not be found");
                } else if t.y != UNSET {
                    t.have_date = 1;
                    t.m = 1;
                    t.d = tmp + 1;
                    t.normalize();
                }
            }
            b'm' | b'n' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                t.m = p.get_nr(2);
                if t.m == UNSET {
                    fail!(begin, "A two digit month could not be found");
                } else {
                    t.have_date = 1;
                }
            }
            b'M' | b'F' => {
                let tmp = p.lookup_month();
                if tmp == 0 {
                    fail!(begin, "A textual month could not be found");
                } else {
                    t.have_date = 1;
                    t.m = tmp;
                }
            }
            b'y' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                let (y, len) = p.get_nr_ex(2);
                if y == UNSET {
                    fail!(begin, "A two digit year could not be found");
                    t.y = y;
                } else {
                    t.have_date = 1;
                    t.y = if len >= 4 { y } else if y < 70 { y + 2000 } else if y < 100 { y + 1900 } else { y };
                }
            }
            b'Y' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                t.y = p.get_nr(4);
                if t.y == UNSET {
                    fail!(begin, "A four digit year could not be found");
                } else {
                    t.have_date = 1;
                }
            }
            b'x' | b'X' => {
                if !(p.cur().is_ascii_digit() || p.cur() == b'+' || p.cur() == b'-') {
                    fail!(begin, "Unexpected data found.");
                }
                let mut errs = Vec::new();
                t.y = p.get_signed_nr(19, &mut errs);
                for e in errs {
                    fail!(begin, e);
                }
                t.have_date = 1;
            }
            b'h' | b'g' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                t.h = p.get_nr(2);
                if t.h == UNSET {
                    fail!(begin, "A two digit hour could not be found");
                } else if t.h > 12 {
                    fail!(begin, "Hour cannot be higher than 12");
                } else {
                    t.have_time = 1;
                }
            }
            b'H' | b'G' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                t.h = p.get_nr(2);
                if t.h == UNSET {
                    fail!(begin, "A two digit hour could not be found");
                } else {
                    t.have_time = 1;
                }
            }
            b'a' | b'A' => {
                if t.h == UNSET {
                    fail!(begin, "Meridian can only come after an hour has been found");
                }
                match p.meridian_with_check(t.h) {
                    None => fail!(begin, "A meridian could not be found"),
                    Some(tmp) => {
                        t.have_time = 1;
                        if t.h != UNSET {
                            t.h += tmp;
                        }
                    }
                }
            }
            b'i' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                let (min, len) = p.get_nr_ex(2);
                if min == UNSET || len != 2 {
                    fail!(begin, "A two digit minute could not be found");
                } else {
                    t.have_time = 1;
                    t.i = min;
                }
            }
            b's' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                let (sec, len) = p.get_nr_ex(2);
                if sec == UNSET || len != 2 {
                    fail!(begin, "A two digit second could not be found");
                } else {
                    t.have_time = 1;
                    t.s = sec;
                }
            }
            b'u' | b'v' => {
                if !check_number(&p) {
                    fail!(begin, "Unexpected data found.");
                }
                let max = if spec == b'u' { 6 } else { 3 };
                let start = p.i;
                let f = p.get_nr(max);
                let len = (p.i - start) as i32;
                if f == UNSET || len < 1 {
                    let msg = if spec == b'u' { "A six digit microsecond could not be found" } else { "A three digit millisecond could not be found" };
                    fail!(begin, msg);
                } else if spec == b'u' {
                    t.us = (f as f64 * 10f64.powi(6 - len)) as i64;
                } else {
                    t.us = (f as f64 * 10f64.powi(3 - len) * 1000.0) as i64;
                }
            }
            b' ' => p.eat_spaces(),
            b'U' => {
                if !(p.cur().is_ascii_digit() || p.cur() == b'+' || p.cur() == b'-') {
                    fail!(begin, "Unexpected data found.");
                }
                let mut errs = Vec::new();
                let tmp = p.get_signed_nr(24, &mut errs);
                for e in errs {
                    fail!(begin, e);
                }
                t.have_zone = 1;
                t.sse = tmp;
                t.is_localtime = true;
                t.zone_type = ZONE_OFFSET;
                t.z = 0;
                t.dst = 0;
                t.update_from_sse();
            }
            b'#' => {
                if is_separator(p.cur()) {
                    p.bump();
                } else {
                    fail!(begin, "The separation symbol ([;:/.,-]) could not be found");
                }
            }
            b';' | b':' | b'/' | b'.' | b',' | b'-' | b'(' | b')' => {
                if p.cur() == spec {
                    p.bump();
                } else {
                    fail!(begin, "The separation symbol could not be found");
                }
            }
            b'!' => reset_all(&mut t),
            b'|' => reset_unset(&mut t),
            b'?' => p.bump(),
            b'\\' => {
                if fi + 1 >= fmt.len() {
                    fail!(begin, "Escaped character expected");
                } else {
                    fi += 1;
                    if p.cur() == fmt[fi] {
                        p.bump();
                    } else {
                        fail!(begin, "The escaped character could not be found");
                    }
                }
            }
            b'*' => p.eat_until_separator(),
            b'+' => allow_extra = true,
            b'e' | b'P' | b'p' | b'T' | b'O' => {
                let (z, found) = p.parse_zone(&mut t);
                t.z = z;
                if found {
                    t.have_zone = 1;
                } else {
                    fail!(begin, "The timezone could not be found in the database");
                }
            }
            _ => {
                if spec != p.cur() {
                    fail!(begin, "The format separator does not match");
                }
                p.bump();
            }
        }
        fi += 1;
    }
    if p.cur() != 0 {
        let (pos, c) = at(&p);
        if allow_extra {
            errors.warnings.push((pos, c, "Trailing data".into()));
        } else {
            errors.errors.push((pos, c, "Trailing data".into()));
        }
    }
    while fi < fmt.len() {
        match fmt[fi] {
            b'!' => reset_all(&mut t),
            b'|' => reset_unset(&mut t),
            b'+' => {}
            _ => {
                let (pos, c) = at(&p);
                errors.errors.push((pos, c, "Not enough data available to satisfy format".into()));
                break;
            }
        }
        fi += 1;
    }
    if t.h != UNSET || t.i != UNSET || t.s != UNSET || t.us != UNSET {
        for field in [&mut t.h, &mut t.i, &mut t.s, &mut t.us] {
            if *field == UNSET {
                *field = 0;
            }
        }
    }
    if iso_year != UNSET {
        (t.y, t.m, t.d) = date_from_isodate(iso_year, iso_week.max(1), iso_day.max(1));
    }
    let (pos, c) = at(&p);
    if t.h != UNSET && t.i != UNSET && t.s != UNSET && !valid_time(t.h, t.i, t.s) {
        errors.warnings.push((pos, c, "The parsed time was invalid".into()));
    }
    if t.y != UNSET && t.m != UNSET && t.d != UNSET && !valid_date(t.y, t.m, t.d) {
        errors.warnings.push((pos, c, "The parsed date was invalid".into()));
    }
    (t, errors)
}
