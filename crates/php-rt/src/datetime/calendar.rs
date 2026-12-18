pub const UNSET: i64 = -9_999_999;
pub const SECS_PER_DAY: i64 = 86_400;
pub const DAYS_PER_ERA: i64 = 146_097;
pub const YEARS_PER_ERA: i64 = 400;
const HINNANT_EPOCH_SHIFT: i64 = 719_468;

pub const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

const DAYS_IN_MONTH_LEAP: [i64; 13] = [31, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const DAYS_IN_MONTH: [i64; 13] = [31, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const D_TABLE_COMMON: [i64; 13] = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
const D_TABLE_LEAP: [i64; 13] = [0, 0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335];

pub fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

pub fn month_days(leap: bool, m: i64) -> i64 {
    let table = if leap { &DAYS_IN_MONTH_LEAP } else { &DAYS_IN_MONTH };
    table[m.clamp(0, 12) as usize]
}

pub fn days_in_month(y: i64, m: i64) -> i64 {
    month_days(is_leap(y), m)
}

pub fn day_of_week(y: i64, m: i64, d: i64) -> i64 {
    (epoch_days(y, m, d) + 4).rem_euclid(7)
}

pub fn iso_day_of_week(y: i64, m: i64, d: i64) -> i64 {
    match day_of_week(y, m, d) {
        0 => 7,
        w => w,
    }
}

pub fn day_of_year(y: i64, m: i64, d: i64) -> i64 {
    let table = if is_leap(y) { &D_TABLE_LEAP } else { &D_TABLE_COMMON };
    table[m.clamp(0, 12) as usize] + d - 1
}

pub fn epoch_days(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / YEARS_PER_ERA;
    let year_of_era = y - era * YEARS_PER_ERA;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * DAYS_PER_ERA + day_of_era - HINNANT_EPOCH_SHIFT
}

pub fn date_from_epoch_days(epoch_days: i64) -> (i64, i64, i64) {
    let days = epoch_days + HINNANT_EPOCH_SHIFT;
    let era = (if days >= 0 { days } else { days - DAYS_PER_ERA + 1 }) / DAYS_PER_ERA;
    let day_of_era = days - era * DAYS_PER_ERA;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut y = year_of_era + era * YEARS_PER_ERA;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_portion = (5 * day_of_year + 2) / 153;
    let d = day_of_year - (153 * month_portion + 2) / 5 + 1;
    let m = month_portion + if month_portion < 10 { 3 } else { -9 };
    y += i64::from(m <= 2);
    (y, m, d)
}

pub fn unixtime_to_date(ts: i64) -> (i64, i64, i64) {
    let mut days = ts / SECS_PER_DAY;
    if ts % SECS_PER_DAY < 0 {
        days -= 1;
    }
    date_from_epoch_days(days)
}

pub fn iso_week_from_date(y: i64, m: i64, d: i64) -> (i64, i64) {
    let y_leap = is_leap(y);
    let prev_y_leap = is_leap(y - 1);
    let mut doy = day_of_year(y, m, d) + 1;
    if y_leap && m > 2 {
        doy += 1;
    }
    let jan1 = match day_of_week(y, 1, 1) {
        0 => 7,
        w => w,
    };
    let weekday = match day_of_week(y, m, d) {
        0 => 7,
        w => w,
    };
    let (mut iw, mut iy) = (0, y);
    if doy <= 8 - jan1 && jan1 > 4 {
        iy = y - 1;
        iw = if jan1 == 5 || (jan1 == 6 && prev_y_leap) { 53 } else { 52 };
    }
    if iy == y {
        let days = if y_leap { 366 } else { 365 };
        if days - (doy - i64::from(y_leap)) < 4 - weekday {
            return (1, y + 1);
        }
        let j = doy + (7 - weekday) + (jan1 - 1);
        iw = j / 7;
        if jan1 > 4 {
            iw -= 1;
        }
    }
    (iw, iy)
}

pub fn daynr_from_weeknr(iy: i64, iw: i64, id: i64) -> i64 {
    let dow = day_of_week(iy, 1, 1);
    let day = -(if dow > 4 { dow - 7 } else { dow });
    day + (iw - 1) * 7 + id
}

pub fn date_from_isodate(iy: i64, iw: i64, id: i64) -> (i64, i64, i64) {
    let mut daynr = daynr_from_weeknr(iy, iw, id) + 1;
    let mut y = iy;
    let mut leap = is_leap(y);
    while daynr <= 0 {
        y -= 1;
        leap = is_leap(y);
        daynr += if leap { 366 } else { 365 };
    }
    while daynr > if leap { 366 } else { 365 } {
        daynr -= if leap { 366 } else { 365 };
        y += 1;
        leap = is_leap(y);
    }
    let mut m = 1;
    while daynr > month_days(leap, m) {
        daynr -= month_days(leap, m);
        m += 1;
    }
    (y, m, daynr)
}

pub fn valid_time(h: i64, i: i64, s: i64) -> bool {
    (0..=23).contains(&h) && (0..=59).contains(&i) && (0..=59).contains(&s)
}

pub fn valid_date(y: i64, m: i64, d: i64) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}
