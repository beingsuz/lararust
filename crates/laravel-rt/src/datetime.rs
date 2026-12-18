pub use php_rt::datetime::calendar::{DAY_NAMES, MONTH_NAMES, days_in_month, is_leap};

pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    php_rt::datetime::calendar::epoch_days(year, month, day)
}

pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    php_rt::datetime::calendar::date_from_epoch_days(days)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fields {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl Fields {
    pub fn from_local(local: i64) -> Fields {
        let days = local.div_euclid(86_400);
        let rem = local.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        Fields { year, month, day, hour: rem / 3600, minute: rem % 3600 / 60, second: rem % 60 }
    }

    pub fn to_local(self) -> i64 {
        let year = self.year + (self.month - 1).div_euclid(12);
        let month = (self.month - 1).rem_euclid(12) + 1;
        let days = days_from_civil(year, month, 1) + self.day - 1;
        days * 86_400 + self.hour * 3600 + self.minute * 60 + self.second
    }

    pub fn weekday(&self) -> i64 {
        (days_from_civil(self.year, self.month, self.day) + 4).rem_euclid(7)
    }

    pub fn day_of_year(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day) - days_from_civil(self.year, 1, 1)
    }

    pub fn iso_weekday(&self) -> i64 {
        let w = self.weekday();
        if w == 0 { 7 } else { w }
    }

    pub fn iso_week_and_year(&self) -> (i64, i64) {
        let ordinal = self.day_of_year() + 1;
        let week = (ordinal - self.iso_weekday() + 10) / 7;
        if week < 1 {
            let prev = self.year - 1;
            return (weeks_in_iso_year(prev), prev);
        }
        if week > weeks_in_iso_year(self.year) {
            return (1, self.year + 1);
        }
        (week, self.year)
    }

    pub fn quarter(&self) -> i64 {
        (self.month - 1) / 3 + 1
    }
}

fn weeks_in_iso_year(year: i64) -> i64 {
    let jan1 = Fields { year, month: 1, day: 1, hour: 0, minute: 0, second: 0 }.weekday();
    if jan1 == 4 || (jan1 == 3 && is_leap(year)) { 53 } else { 52 }
}

#[derive(Clone, Debug)]
pub struct Moment {
    pub ts: i64,
    pub micro: i64,
    pub offset: i64,
    pub zone: String,
}

impl Moment {
    pub fn utc(ts: i64, micro: i64) -> Moment {
        Moment { ts, micro, offset: 0, zone: "UTC".into() }
    }

    pub fn fields(&self) -> Fields {
        Fields::from_local(self.ts + self.offset)
    }

    pub fn with_fields(&self, fields: Fields) -> Moment {
        Moment { ts: fields.to_local() - self.offset, ..self.clone() }
    }

    pub fn micros(&self) -> i128 {
        i128::from(self.ts) * 1_000_000 + i128::from(self.micro)
    }

    pub fn add_months(&self, months: i64) -> Moment {
        let mut f = self.fields();
        f.month += months;
        self.with_fields(f)
    }

    pub fn add_months_no_overflow(&self, months: i64) -> Moment {
        let f = self.fields();
        let total = f.year * 12 + (f.month - 1) + months;
        let (year, month) = (total.div_euclid(12), total.rem_euclid(12) + 1);
        let day = f.day.min(days_in_month(year, month));
        self.with_fields(Fields { year, month, day, ..f })
    }

    pub fn add_seconds(&self, seconds: i64) -> Moment {
        Moment { ts: self.ts + seconds, ..self.clone() }
    }

    pub fn start_of_day(&self) -> Moment {
        let f = self.fields();
        Moment { micro: 0, ..self.with_fields(Fields { hour: 0, minute: 0, second: 0, ..f }) }
    }

    pub fn end_of_day(&self) -> Moment {
        let f = self.fields();
        Moment { micro: 999_999, ..self.with_fields(Fields { hour: 23, minute: 59, second: 59, ..f }) }
    }
}

pub fn format_offset(offset: i64, colon: bool) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.abs();
    let (h, m) = (abs / 3600, abs % 3600 / 60);
    if colon { format!("{sign}{h:02}:{m:02}") } else { format!("{sign}{h:02}{m:02}") }
}
