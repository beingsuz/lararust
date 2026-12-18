use super::calendar::{
    DAYS_PER_ERA, SECS_PER_DAY, UNSET, YEARS_PER_ERA, date_from_epoch_days, day_of_week, epoch_days, is_leap, month_days,
    unixtime_to_date,
};
use super::zone::{Tz, offset_info};

pub const ZONE_OFFSET: u8 = 1;
pub const ZONE_ABBR: u8 = 2;
pub const ZONE_ID: u8 = 3;

pub const SPECIAL_WEEKDAY: i64 = 1;
pub const SPECIAL_DAY_OF_WEEK_IN_MONTH: i64 = 2;
pub const SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH: i64 = 3;
pub const FIRST_DAY_OF_MONTH: i64 = 1;
pub const LAST_DAY_OF_MONTH: i64 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rel {
    pub y: i64,
    pub m: i64,
    pub d: i64,
    pub h: i64,
    pub i: i64,
    pub s: i64,
    pub us: i64,
    pub weekday: i64,
    pub weekday_behavior: i64,
    pub first_last_day_of: i64,
    pub invert: bool,
    pub days: i64,
    pub special_type: i64,
    pub special_amount: i64,
    pub have_weekday_relative: bool,
    pub have_special_relative: bool,
}

impl Rel {
    pub fn new() -> Rel {
        Rel { days: UNSET, ..Rel::default() }
    }
}

#[derive(Clone, Debug)]
pub struct Time {
    pub y: i64,
    pub m: i64,
    pub d: i64,
    pub h: i64,
    pub i: i64,
    pub s: i64,
    pub us: i64,
    pub z: i64,
    pub dst: i64,
    pub sse: i64,
    pub zone_type: u8,
    pub tz: Option<Tz>,
    pub abbr: Option<String>,
    pub have_time: i64,
    pub have_date: i64,
    pub have_zone: i64,
    pub have_relative: bool,
    pub is_localtime: bool,
    pub relative: Rel,
}

impl Default for Time {
    fn default() -> Self {
        Time {
            y: 0,
            m: 0,
            d: 0,
            h: 0,
            i: 0,
            s: 0,
            us: 0,
            z: 0,
            dst: 0,
            sse: 0,
            zone_type: 0,
            tz: None,
            abbr: None,
            have_time: 0,
            have_date: 0,
            have_zone: 0,
            have_relative: false,
            is_localtime: false,
            relative: Rel::default(),
        }
    }
}

pub fn do_range_limit(start: i64, end: i64, adj: i64, a: &mut i64, b: &mut i64) {
    if *a < start {
        let a_plus_1 = *a + 1;
        *b -= (start - a_plus_1) / adj + 1;
        *a += adj * ((start - a_plus_1) / adj);
        *a += adj;
    }
    if *a >= end {
        *b += *a / adj;
        *a -= adj * (*a / adj);
    }
}

fn inc_month(y: &mut i64, m: &mut i64) {
    *m += 1;
    if *m > 12 {
        *m -= 12;
        *y += 1;
    }
}

fn dec_month(y: &mut i64, m: &mut i64) {
    *m -= 1;
    if *m < 1 {
        *m += 12;
        *y -= 1;
    }
}

fn do_range_limit_days_relative(base_y: &mut i64, base_m: &mut i64, m: &mut i64, d: &mut i64, invert: bool) {
    do_range_limit(1, 13, 12, base_m, base_y);
    let (mut year, mut month) = (*base_y, *base_m);
    if !invert {
        while *d < 0 {
            dec_month(&mut year, &mut month);
            *d += month_days(is_leap(year), month);
            *m -= 1;
        }
    } else {
        while *d < 0 {
            *d += month_days(is_leap(year), month);
            *m -= 1;
            inc_month(&mut year, &mut month);
        }
    }
}

fn do_range_limit_days(y: &mut i64, m: &mut i64, d: &mut i64) -> bool {
    if *d >= DAYS_PER_ERA || *d <= -DAYS_PER_ERA {
        *y += YEARS_PER_ERA * (*d / DAYS_PER_ERA);
        *d -= DAYS_PER_ERA * (*d / DAYS_PER_ERA);
    }
    do_range_limit(1, 13, 12, m, y);
    let current_leap = is_leap(*y);
    let mut changed = false;
    while *d <= 0 && *m > 0 {
        let (previous_month, previous_year) = if *m - 1 < 1 { (*m - 1 + 12, *y - 1) } else { (*m - 1, *y) };
        *d += month_days(is_leap(previous_year), previous_month);
        *m -= 1;
        changed = true;
    }
    while *d > 0 && *m <= 12 && *d > month_days(current_leap, *m) {
        *d -= month_days(current_leap, *m);
        *m += 1;
        changed = true;
    }
    changed
}

pub fn rel_normalize(base_y: &mut i64, base_m: &mut i64, rt: &mut Rel) {
    do_range_limit(0, 1_000_000, 1_000_000, &mut rt.us, &mut rt.s);
    do_range_limit(0, 60, 60, &mut rt.s, &mut rt.i);
    do_range_limit(0, 60, 60, &mut rt.i, &mut rt.h);
    do_range_limit(0, 24, 24, &mut rt.h, &mut rt.d);
    do_range_limit(0, 12, 12, &mut rt.m, &mut rt.y);
    do_range_limit_days_relative(base_y, base_m, &mut rt.m, &mut rt.d, rt.invert);
    do_range_limit(0, 12, 12, &mut rt.m, &mut rt.y);
}

pub fn hms_to_seconds(h: i64, i: i64, s: i64) -> i64 {
    h * 3600 + i * 60 + s
}

impl Time {
    pub fn unset() -> Time {
        Time {
            y: UNSET,
            m: UNSET,
            d: UNSET,
            h: UNSET,
            i: UNSET,
            s: UNSET,
            us: UNSET,
            z: UNSET,
            dst: UNSET,
            relative: Rel::new(),
            ..Time::default()
        }
    }

    pub fn normalize(&mut self) {
        if self.us != UNSET {
            do_range_limit(0, 1_000_000, 1_000_000, &mut self.us, &mut self.s);
        }
        if self.s != UNSET {
            do_range_limit(0, 60, 60, &mut self.s, &mut self.i);
            do_range_limit(0, 60, 60, &mut self.i, &mut self.h);
            do_range_limit(0, 24, 24, &mut self.h, &mut self.d);
        }
        do_range_limit(1, 13, 12, &mut self.m, &mut self.y);
        if self.y == 1970 && self.m == 1 {
            (self.y, self.m, self.d) = date_from_epoch_days(self.d - 1);
            return;
        }
        while do_range_limit_days(&mut self.y, &mut self.m, &mut self.d) {}
        do_range_limit(1, 13, 12, &mut self.m, &mut self.y);
    }

    fn adjust_for_weekday(&mut self) {
        let current_dow = day_of_week(self.y, self.m, self.d);
        if self.relative.weekday_behavior == 2 {
            if current_dow == 0 && self.relative.weekday != 0 {
                self.relative.weekday -= 7;
            }
            if self.relative.weekday == 0 && current_dow != 0 {
                self.relative.weekday = 7;
            }
            self.d -= current_dow;
            self.d += self.relative.weekday;
            return;
        }
        let mut difference = self.relative.weekday - current_dow;
        if (self.relative.d < 0 && difference < 0) || (self.relative.d >= 0 && difference <= -self.relative.weekday_behavior) {
            difference += 7;
        }
        if self.relative.weekday >= 0 {
            self.d += difference;
        } else {
            self.d -= 7 - (self.relative.weekday.abs() - current_dow);
        }
        self.relative.have_weekday_relative = false;
    }

    fn adjust_relative(&mut self) {
        if self.relative.have_weekday_relative {
            self.adjust_for_weekday();
        }
        self.normalize();
        if self.have_relative {
            self.us += self.relative.us;
            self.s += self.relative.s;
            self.i += self.relative.i;
            self.h += self.relative.h;
            self.d += self.relative.d;
            self.m += self.relative.m;
            self.y += self.relative.y;
        }
        match self.relative.first_last_day_of {
            FIRST_DAY_OF_MONTH => self.d = 1,
            LAST_DAY_OF_MONTH => {
                self.d = 0;
                self.m += 1;
            }
            _ => {}
        }
        self.normalize();
    }

    fn adjust_special_weekday(&mut self) {
        let count = self.relative.special_amount;
        let dow = day_of_week(self.y, self.m, self.d);
        self.d += (count / 5) * 7;
        let rem = count % 5;
        if count > 0 {
            if rem == 0 {
                if dow == 0 {
                    self.d -= 2;
                } else if dow == 6 {
                    self.d -= 1;
                }
            } else if dow == 6 {
                self.d += 1;
            } else if dow + rem > 5 {
                self.d += 2;
            }
        } else if rem == 0 {
            if dow == 6 {
                self.d += 2;
            } else if dow == 0 {
                self.d += 1;
            }
        } else if dow == 0 {
            self.d -= 1;
        } else if dow + rem < 1 {
            self.d -= 2;
        }
        self.d += rem;
    }

    fn adjust_special(&mut self) {
        if self.relative.have_special_relative && self.relative.special_type == SPECIAL_WEEKDAY {
            self.adjust_special_weekday();
        }
        self.normalize();
        self.relative.special_type = 0;
        self.relative.special_amount = 0;
    }

    fn adjust_special_early(&mut self) {
        if self.relative.have_special_relative {
            match self.relative.special_type {
                SPECIAL_DAY_OF_WEEK_IN_MONTH => {
                    self.d = 1;
                    self.m += self.relative.m;
                    self.relative.m = 0;
                }
                SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH => {
                    self.d = 1;
                    self.m += self.relative.m + 1;
                    self.relative.m = 0;
                }
                _ => {}
            }
        }
        match self.relative.first_last_day_of {
            FIRST_DAY_OF_MONTH => self.d = 1,
            LAST_DAY_OF_MONTH => {
                self.d = 0;
                self.m += 1;
            }
            _ => {}
        }
        self.normalize();
    }

    fn adjust_timezone(&mut self, fallback: Option<&Tz>) {
        match self.zone_type {
            ZONE_OFFSET => {
                self.is_localtime = true;
                self.sse -= self.z;
                return;
            }
            ZONE_ABBR => {
                self.is_localtime = true;
                self.sse += -self.z - self.dst * 3600;
                return;
            }
            _ => {}
        }
        let tzi = if self.zone_type == ZONE_ID { self.tz.clone() } else { fallback.cloned() };
        let Some(tzi) = tzi else { return };
        let current = offset_info(&tzi, self.sse);
        let after = offset_info(&tzi, self.sse - current.offset);
        let mut actual_offset = after.offset;
        let mut actual_transition = after.transition;
        if current.offset == after.offset && self.have_zone != 0 {
            if current.offset >= 0 && self.dst != 0 && !current.is_dst {
                let earlier = offset_info(&tzi, self.sse - current.offset - 7200);
                if earlier.offset != after.offset && self.sse - earlier.offset < after.transition {
                    actual_offset = earlier.offset;
                    actual_transition = earlier.transition;
                }
            } else if current.offset <= 0 && current.is_dst && self.dst == 0 {
                let later = offset_info(&tzi, self.sse - current.offset + 7200);
                if later.offset != after.offset && self.sse - later.offset >= later.transition {
                    actual_offset = later.offset;
                    actual_transition = later.transition;
                }
            }
        }
        self.is_localtime = true;
        let in_transition = actual_transition != i64::MIN
            && self.sse - actual_offset >= actual_transition + (current.offset - actual_offset)
            && self.sse - actual_offset < actual_transition;
        let adjustment = if current.offset != actual_offset && !in_transition { -actual_offset } else { -current.offset };
        self.sse += adjustment;
        self.set_timezone(&tzi);
    }

    pub fn epoch_days(&self) -> i64 {
        epoch_days(self.y, self.m, self.d)
    }

    pub fn update_ts(&mut self, fallback: Option<&Tz>) {
        self.adjust_special_early();
        self.adjust_relative();
        self.adjust_special();
        let days = self.epoch_days();
        self.sse = hms_to_seconds(self.h, self.i, self.s)
            .wrapping_add(days.wrapping_mul(SECS_PER_DAY / 2))
            .wrapping_add(days.wrapping_mul(SECS_PER_DAY / 2));
        self.adjust_timezone(fallback);
        self.have_relative = false;
        self.relative.have_weekday_relative = false;
        self.relative.have_special_relative = false;
        self.relative.first_last_day_of = 0;
    }

    pub fn unixtime_to_gmt(&mut self, ts: i64) {
        (self.y, self.m, self.d) = unixtime_to_date(ts);
        let remainder = ts.rem_euclid(SECS_PER_DAY);
        self.h = remainder / 3600;
        self.i = (remainder - self.h * 3600) / 60;
        self.s = remainder % 60;
        self.z = 0;
        self.dst = 0;
        self.sse = ts;
        self.is_localtime = false;
    }

    pub fn current_offset(&self) -> i64 {
        match self.zone_type {
            ZONE_ABBR | ZONE_OFFSET => self.z + self.dst * 3600,
            ZONE_ID => self.tz.as_ref().map_or(0, |tz| offset_info(tz, self.sse).offset),
            _ => 0,
        }
    }

    pub fn update_from_sse(&mut self) {
        let (sse, z, dst) = (self.sse, self.z, self.dst);
        let shift = match self.zone_type {
            ZONE_ABBR | ZONE_OFFSET => self.z + self.dst * 3600,
            ZONE_ID => self.tz.as_ref().map_or(0, |tz| offset_info(tz, self.sse).offset),
            _ => 0,
        };
        self.unixtime_to_gmt(sse.wrapping_add(shift));
        self.sse = sse;
        self.is_localtime = true;
        self.have_zone = 1;
        self.z = z;
        self.dst = dst;
    }

    pub fn unixtime_to_local(&mut self, ts: i64) {
        match self.zone_type {
            ZONE_ABBR | ZONE_OFFSET => {
                let (z, dst) = (self.z, self.dst);
                self.unixtime_to_gmt(ts + z + dst * 3600);
                self.sse = ts;
                self.z = z;
                self.dst = dst;
            }
            ZONE_ID => {
                let tz = self.tz.clone();
                let info = tz.as_ref().map(|tz| offset_info(tz, ts));
                let offset = info.as_ref().map_or(0, |i| i.offset);
                self.unixtime_to_gmt(ts + offset);
                self.sse = ts;
                self.dst = info.as_ref().map_or(0, |i| i64::from(i.is_dst));
                self.z = offset;
                self.tz = tz;
                self.abbr = info.map(|i| i.abbr.to_ascii_uppercase());
            }
            _ => {
                self.is_localtime = false;
                self.have_zone = 0;
                return;
            }
        }
        self.is_localtime = true;
        self.have_zone = 1;
    }

    pub fn set_timezone_from_offset(&mut self, offset: i64) {
        self.abbr = None;
        self.z = offset;
        self.have_zone = 1;
        self.zone_type = ZONE_OFFSET;
        self.dst = 0;
        self.tz = None;
    }

    pub fn set_timezone_from_abbr(&mut self, abbr: &str, utc_offset: i64, dst: i64) {
        self.abbr = Some(abbr.to_owned());
        self.z = utc_offset;
        self.have_zone = 1;
        self.zone_type = ZONE_ABBR;
        self.dst = dst;
        self.tz = None;
    }

    pub fn set_timezone(&mut self, tz: &Tz) {
        let info = offset_info(tz, self.sse);
        self.z = info.offset;
        self.dst = i64::from(info.is_dst);
        self.tz = Some(tz.clone());
        self.abbr = Some(info.abbr.to_ascii_uppercase());
        self.have_zone = 1;
        self.zone_type = ZONE_ID;
    }

    pub fn same_timezone(&self, other: &Time) -> bool {
        if self.zone_type != other.zone_type {
            return false;
        }
        match self.zone_type {
            ZONE_ABBR | ZONE_OFFSET => self.z + self.dst * 3600 == other.z + other.dst * 3600,
            ZONE_ID => self.tz_name() == other.tz_name(),
            _ => false,
        }
    }

    pub fn tz_name(&self) -> &str {
        self.tz.as_ref().map_or("", |t| &t.name)
    }

    pub fn compare(&self, other: &Time) -> std::cmp::Ordering {
        (self.sse, self.us).cmp(&(other.sse, other.us))
    }

    pub fn fill_holes(&mut self, now: &Time, override_time: bool) {
        if !override_time && self.have_date != 0 && self.have_time == 0 {
            self.h = 0;
            self.i = 0;
            self.s = 0;
            self.us = 0;
        }
        if self.y != UNSET || self.m != UNSET || self.d != UNSET || self.h != UNSET || self.i != UNSET || self.s != UNSET {
            if self.us == UNSET {
                self.us = 0;
            }
        } else if self.us == UNSET {
            self.us = if now.us != UNSET { now.us } else { 0 };
        }
        let pick = |own: &mut i64, theirs: i64| {
            if *own == UNSET {
                *own = if theirs != UNSET { theirs } else { 0 };
            }
        };
        pick(&mut self.y, now.y);
        pick(&mut self.m, now.m);
        pick(&mut self.d, now.d);
        pick(&mut self.h, now.h);
        pick(&mut self.i, now.i);
        pick(&mut self.s, now.s);
        if self.tz.is_none() {
            self.tz = now.tz.clone();
            pick(&mut self.z, now.z);
            pick(&mut self.dst, now.dst);
            if self.abbr.is_none() {
                self.abbr = now.abbr.clone();
            }
        }
        if self.zone_type == 0 && now.zone_type != 0 {
            self.zone_type = now.zone_type;
            self.is_localtime = true;
        }
    }
}
