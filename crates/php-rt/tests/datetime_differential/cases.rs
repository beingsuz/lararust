fn q(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

const LETTERS: &[&str] = &[
    "d", "D", "j", "l", "N", "S", "w", "z", "W", "F", "m", "M", "n", "t", "L", "o", "X", "x", "Y", "y", "a", "A", "B", "g",
    "G", "h", "H", "i", "s", "u", "v", "e", "I", "O", "P", "p", "T", "Z", "c", "r", "U", r"\Y\m\d", "jS F Y, g:i a",
    r"l \t\h\e jS", "D, d M Y H:i:s", "Y-m-d\\TH:i:s.vP",
];

const FORMAT_DATES: &[&str] = &[
    "2021-01-01 00:00:00",
    "2020-02-29 13:05:09.123456",
    "2024-12-30 23:59:59",
    "2021-03-28 03:30:00",
    "2021-10-31 02:30:00",
    "1999-12-31 12:00:00 America/New_York",
    "2008-12-29 08:00",
    "2010-01-03 11:11",
    "1969-12-31 23:59:59 UTC",
    "0099-05-05 05:05:05",
    "2021-07-04 07:08:09 +05:30",
    "2021-11-07 01:30:00 EST",
    "2021-06-15 12:00:00 Asia/Kolkata",
    "2027-01-01 00:00:00 Australia/Sydney",
    "2021-08-12T21:00:00Z",
];

pub fn formats() -> Vec<String> {
    let mut out = Vec::new();
    for date in FORMAT_DATES {
        for letter in LETTERS {
            out.push(format!("new DateTime({})->format({})", q(date), q(letter)));
        }
    }
    for c in ["ATOM", "COOKIE", "ISO8601", "ISO8601_EXPANDED", "RFC822", "RFC850", "RFC1036", "RFC1123", "RFC7231", "RFC2822", "RFC3339", "RFC3339_EXTENDED", "RSS", "W3C"] {
        out.push(format!("DateTimeInterface::{c}"));
        out.push(format!("new DateTimeImmutable('2022-05-06 07:08:09.5 Europe/Paris')->format(DateTime::{c})"));
    }
    out
}

const PARSE: &[&str] = &[
    "2021-05-06",
    "2021-05-06 10:11:12",
    "2021-05-06T10:11:12",
    "2021-05-06T10:11:12.345678",
    "2021-05-06T10:11:12+02:00",
    "2021-05-06T10:11:12.5-0330",
    "2021-05-06T10:11:12Z",
    "2021-05-06 10:11:12 UTC",
    "2021-05-06 10:11:12 Europe/London",
    "2021-05-06 10:11:12 America/Los_Angeles",
    "2021-05-06 10:11:12 PST",
    "2021-05-06 10:11:12 CEST",
    "2021-05-06 10:11:12 GMT+2",
    "20210506",
    "20210506T101112",
    "2021/05/06",
    "05/06/2021",
    "5/6/21",
    "06.05.2021",
    "06-05-2021",
    "6 May 2021",
    "6th May 2021 3pm",
    "May 6, 2021",
    "May 6 2021 10:00",
    "Thu, 06 May 2021 10:11:12 +0000",
    "Thursday, 06-May-21 10:11:12 UTC",
    "2021-W18-4",
    "2021W18",
    "2021.126",
    "@1620295872",
    "@1620295872.25",
    "@-1",
    "1 January 1970",
    "February 2021",
    "2021-02-29",
    "2021-04-31 10:00",
    "2021-13-01",
    "24:00",
    "2021-05-06 24:00:00",
    "10/Oct/2000:13:55:36 -0700",
    "2021-05-06 10am",
    "2021-05-06 12am",
    "2021-05-06 12:30pm",
    "2021-05-06 noon",
    "2021-05-06 midnight",
    "2021-05-06 tomorrow",
    "2021-05-06 +1 week 2 days",
    "2021-05-06 next monday",
    "2021-05-06 last day of",
    "first monday of january 2022",
    "last friday of next month",
    "garbage",
    "2021-05-06 10:11:12 Mars/Phobos",
    "",
    "   2021-05-06   ",
    "2021-05-06 10:11:12.999999999",
    "+10000-01-01",
    "-0044-03-15",
];

pub fn parsing() -> Vec<String> {
    let mut out = Vec::new();
    for s in PARSE {
        if !s.is_empty() && !s.contains("tomorrow") && !s.contains("next") && !s.contains("last") && !s.contains("first") && !["24:00"].contains(s) {
            out.push(format!("new DateTime({})", q(s)));
            out.push(format!("new DateTimeImmutable({}, new DateTimeZone('Asia/Tokyo'))", q(s)));
        }
        for base in [1_620_295_872i64, 1_616_893_200, 1_609_459_199] {
            out.push(format!("strtotime({}, {base})", q(s)));
        }
    }
    out
}

const MODIFY: &[&str] = &[
    "+1 day",
    "-1 day",
    "+1 month",
    "-1 month",
    "+1 year",
    "+13 months",
    "-2 weeks",
    "+1 week 2 days 4 hours 2 seconds",
    "+90 minutes",
    "+1 hour",
    "-1 hour",
    "+24 hours",
    "+1 fortnight",
    "+500 ms",
    "+1500000 usec",
    "3 days ago",
    "-3 days ago",
    "tomorrow",
    "yesterday",
    "today",
    "midnight",
    "noon",
    "now",
    "next monday",
    "last monday",
    "this monday",
    "monday",
    "sunday",
    "saturday this week",
    "monday next week",
    "sunday last week",
    "this week",
    "next week",
    "last week",
    "next month",
    "last year",
    "first day of this month",
    "last day of this month",
    "first day of next month",
    "last day of next month",
    "last day of previous month",
    "first day of january next year",
    "last day of february",
    "first monday of next month",
    "last friday of this month",
    "second tuesday of january 2022",
    "third wednesday of",
    "+3 weekdays",
    "-3 weekdays",
    "+5 weekdays",
    "+0 weekdays",
    "weekday",
    "10:30",
    "10:30:45.5",
    "23:59:59",
    "2022-02-02",
    "2022-02-02 13:14",
    "@0",
    "@86400",
    "back of 7pm",
    "front of 7",
    "first sat of July 2008",
    "+1 month -1 day",
    "last day of +1 month",
    "Monday 8am",
    "next year +2 days",
    "+2 hours 30 minutes ago",
    "bogus",
    "+1 bogus",
    "",
];

const MODIFY_BASES: &[&str] = &[
    "2021-01-31 10:00:00",
    "2021-03-27 01:30:00",
    "2021-03-28 01:30:00",
    "2021-10-31 01:30:00",
    "2024-02-29 23:59:59.75",
    "2021-12-26 00:00:00",
    "2021-05-02 12:00:00 UTC",
    "2021-03-13 22:00:00 America/New_York",
    "2021-11-06 23:30:00 America/New_York",
    "2021-05-06 10:00:00 +03:00",
];

pub fn modify() -> Vec<String> {
    let mut out = Vec::new();
    for base in MODIFY_BASES {
        for m in MODIFY {
            out.push(format!("new DateTime({})->modify({})", q(base), q(m)));
        }
    }
    out
}

const DIFF_PAIRS: &[(&str, &str)] = &[
    ("2021-01-01", "2021-12-31"),
    ("2021-01-31", "2021-03-01"),
    ("2021-03-01", "2021-01-31"),
    ("2020-02-29", "2021-02-28"),
    ("2020-02-29", "2024-02-29"),
    ("2021-01-15 10:00", "2021-02-14 09:00"),
    ("2021-03-27 12:00", "2021-03-28 12:00"),
    ("2021-03-28 01:00", "2021-03-28 04:00"),
    ("2021-03-28 00:00", "2021-03-29 00:00"),
    ("2021-10-30 12:00", "2021-10-31 12:00"),
    ("2021-10-31 01:00", "2021-10-31 04:00"),
    ("2021-10-31 00:00", "2021-11-01 00:00"),
    ("2021-10-31 03:00", "2021-10-30 22:00"),
    ("2021-05-06 10:00:00.5", "2021-05-06 10:00:01.25"),
    ("2021-05-06 10:00:01.25", "2021-05-06 10:00:00.5"),
    ("2000-01-01", "2030-06-15 13:14:15"),
    ("2021-01-31 23:59:59", "2021-02-01 00:00:00"),
    ("2021-12-31", "2021-01-01"),
    ("2021-05-06 10:00 UTC", "2021-05-06 10:00 Europe/Paris"),
    ("2021-05-06 10:00 +02:00", "2021-05-07 09:30 -05:00"),
    ("2021-03-27 12:00 America/New_York", "2021-03-28 12:00 Europe/Paris"),
    ("2021-03-13 12:00 America/New_York", "2021-03-14 12:00 America/New_York"),
    ("2021-11-06 12:00 America/New_York", "2021-11-07 12:00 America/New_York"),
    ("2021-03-14 01:00 America/New_York", "2021-03-14 03:00 America/New_York"),
    ("2021-11-07 00:30 America/New_York", "2021-11-07 01:30 EST"),
    ("2021-01-01 EST", "2021-07-01 EDT"),
];

const INTERVAL_FORMAT: &str = "%y %Y %m %M %d %D %h %H %i %I %s %S %f %F %a %R %r %% %x";

pub fn diffs() -> Vec<String> {
    let mut out = Vec::new();
    for (a, b) in DIFF_PAIRS {
        out.push(format!("new DateTime({})->diff(new DateTime({}))", q(a), q(b)));
        out.push(format!("new DateTimeImmutable({})->diff(new DateTime({}), true)->format({})", q(a), q(b), q(INTERVAL_FORMAT)));
        out.push(format!("new DateTime({}) < new DateTime({})", q(a), q(b)));
        out.push(format!("new DateTime({}) == new DateTimeImmutable({})", q(a), q(b)));
        out.push(format!("new DateTime({}) <=> new DateTime({})", q(a), q(b)));
    }
    out
}

const INTERVALS: &[&str] = &[
    "P1D", "P1M", "P1Y", "PT1H", "PT1M", "PT1S", "P1Y2M3DT4H5M6S", "P2W", "P1W3D", "PT36H", "P0D", "PT0S", "P1M1D", "PT90M",
    "P1Y1M", "P10Y", "P0000-01-02T03:04:05", "P1X", "PT", "1D", "", "P1DT", "R5/2008-03-01T13:00:00Z/P1Y2M10DT2H30M",
];

const ADD_BASES: &[&str] = &[
    "2021-01-31 10:00:00",
    "2021-03-27 02:30:00",
    "2021-03-28 01:30:00",
    "2021-10-30 02:30:00",
    "2020-02-29 00:00:00",
    "2021-03-13 02:30:00 America/New_York",
    "2021-05-06 10:00:00 +01:00",
];

pub fn intervals() -> Vec<String> {
    let mut out = Vec::new();
    for spec in INTERVALS {
        out.push(format!("new DateInterval({})", q(spec)));
        out.push(format!("new DateInterval({})->format({})", q(spec), q(INTERVAL_FORMAT)));
        for base in ADD_BASES {
            out.push(format!("new DateTime({})->add(new DateInterval({}))", q(base), q(spec)));
            out.push(format!("new DateTimeImmutable({})->sub(new DateInterval({}))", q(base), q(spec)));
        }
    }
    for s in ["1 day", "3 days ago", "+1 month", "1 year + 2 hours", "next monday", "last day of next month", "+2 weekdays", "2021-01-01", "foo", "10:00", "1 hour 30 minutes", "-1 week"] {
        out.push(format!("DateInterval::createFromDateString({})", q(s)));
        out.push(format!("new DateTime('2021-05-06 10:00')->add(DateInterval::createFromDateString({}))", q(s)));
        out.push(format!("new DateTime('2021-05-06 10:00')->sub(DateInterval::createFromDateString({}))", q(s)));
    }
    out.push("$i = new DateInterval('P1D'); $i->invert = 1; new DateTime('2021-05-06')->add($i)".into());
    out.push("$i = new DateInterval('PT1H'); $i->d = 2; $i->f = 0.5; new DateTime('2021-05-06')->add($i)".into());
    out.push("$i = new DateTime('2021-01-01')->diff(new DateTime('2021-03-05 06:07:08')); new DateTime('2022-01-01')->add($i)".into());
    out.push("$i = new DateTime('2021-03-05')->diff(new DateTime('2021-01-01')); new DateTime('2022-01-01')->sub($i)".into());
    out
}

pub fn mutability() -> Vec<String> {
    vec![
        "$a = new DateTime('2021-05-06 10:00'); $b = $a->modify('+1 day'); [$a, $b, $a === $b]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); $b = $a->modify('+1 day'); [$a, $b, $a === $b]".into(),
        "$a = new DateTime('2021-05-06 10:00'); $b = $a->add(new DateInterval('PT1H')); [$a, $b === $a]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); $b = $a->add(new DateInterval('PT1H')); [$a, $b]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); $b = $a->sub(new DateInterval('P1M')); [$a, $b]".into(),
        "$a = new DateTime('2021-05-06 10:00'); $a->setDate(2020, 2, 30); $a".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); $b = $a->setDate(2020, 14, 1); [$a, $b]".into(),
        "$a = new DateTime('2021-05-06 10:00'); $a->setTime(25, 61, 61, 5); $a".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); [$a->setTime(-1, 0), $a]".into(),
        "$a = new DateTime('2021-05-06 10:00'); $a->setISODate(2021, 1); $a".into(),
        "$a = new DateTime('2021-05-06 10:00'); $a->setISODate(2020, 53, 7); $a".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); [$a->setISODate(2021, 52, 0), $a]".into(),
        "$a = new DateTime('2021-05-06 10:00:00.5'); $a->setTimestamp(1700000000); $a".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00 America/New_York'); [$a->setTimestamp(0), $a->getTimestamp()]".into(),
        "$a = new DateTime('2021-05-06 10:00'); $a->setTimezone(new DateTimeZone('Asia/Tokyo')); [$a, $a->getOffset(), $a->getTimezone()]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); [$a->setTimezone(new DateTimeZone('-03:30')), $a]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00'); [$a->setTimezone(new DateTimeZone('EDT')), $a->setTimezone(new DateTimeZone('EDT'))->getOffset()]".into(),
        "$a = new DateTime('2021-03-28 01:59:59'); $a->modify('+1 second'); [$a, $a->getOffset()]".into(),
        "$a = new DateTime('2021-03-28 12:00'); $a->setTime(2, 30); $a".into(),
        "$a = new DateTime('2021-10-31 12:00'); $a->setTime(2, 30); $a".into(),
        "$a = new DateTime('2021-10-31 00:00'); $a->setTimestamp(1635643800); $a".into(),
        "$a = new DateTime('2021-10-31 00:00'); $a->setTimestamp(1635647400); $a".into(),
        "$a = new DateTime('2021-05-06 10:00:00.123456'); [$a->getMicrosecond(), $a->setMicrosecond(42)]".into(),
        "$a = new DateTimeImmutable('2021-05-06 10:00:00.123456'); [$a->setMicrosecond(7), $a]".into(),
        "DateTime::createFromImmutable(new DateTimeImmutable('2021-05-06 10:00 Europe/Rome'))".into(),
        "DateTimeImmutable::createFromMutable(new DateTime('2021-05-06 10:00 +01:00'))".into(),
        "DateTimeImmutable::createFromInterface(new DateTime('2021-05-06 10:00 EST'))".into(),
        "DateTime::createFromInterface(new DateTimeImmutable('2021-05-06 10:00'))".into(),
        "DateTime::createFromTimestamp(1700000000)".into(),
        "DateTimeImmutable::createFromTimestamp(1700000000.25)".into(),
        "DateTimeImmutable::createFromTimestamp(-1.5)".into(),
        "$a = new DateTime('2021-05-06'); $b = clone $a; $b->modify('+1 day'); [$a, $b]".into(),
        "new DateTime('2021-05-06 10:00')->getTimezone()".into(),
        "new DateTime('2021-05-06 10:00 +05:45')->getTimezone()".into(),
        "new DateTime('2021-05-06 10:00 CEST')->getTimezone()".into(),
        "new DateTime('2021-05-06 10:00 CEST')->getOffset()".into(),
        "new DateTime('2021-05-06 10:00', new DateTimeZone('UTC'))->getTimestamp()".into(),
        "new DateTime('2021-05-06 10:00 Europe/Paris', new DateTimeZone('UTC'))".into(),
        "new DateTime('@1620295872', new DateTimeZone('Asia/Tokyo'))".into(),
        "new DateTime('2021-05-06', 'Europe/Paris')".into(),
        "new DateTime('2021-05-06')->add('P1D')".into(),
        "new DateTime('2021-05-06')->sub(DateInterval::createFromDateString('next monday'))".into(),
        "new DateTime('2021-05-06')->modify('bogus')".into(),
        "new DateTimeImmutable('2021-05-06')->modify('+1 day +1 bogus')".into(),
        "new DateTime('bogus')".into(),
        "new DateTimeImmutable('2021-02-30 25:00')".into(),
        "get_class(new MyDate('2021-05-06')->modify('+1 day'))".into(),
        "new MyDate('2021-05-06 10:00')->modify('+1 day')".into(),
        "new MyDate('2021-05-06 10:00')->hello()".into(),
        "new MyDate('2021-05-06 10:00')->extra".into(),
        "MyDate::createFromFormat('Y-m-d H:i', '2021-05-06 11:12')".into(),
        "MyDate::createFromFormat('Y-m-d H:i', 'nope')".into(),
        "MyDate::createFromInterface(new DateTimeImmutable('2021-05-06 10:00'))".into(),
        "MyImm::createFromMutable(new DateTime('2021-05-06 10:00'))".into(),
        "$a = new MyImm('2021-05-06 10:00'); $b = $a->tomorrow(); [$a, $b, get_class($b)]".into(),
        "$a = new MyImm('2021-05-06 10:00'); [$a->add(new DateInterval('P1D')), $a->setTimezone(new DateTimeZone('UTC')), $a->setDate(2000, 1, 1)]".into(),
        "new MyImm('2021-05-06 10:00')->diff(new MyDate('2022-01-01'))".into(),
        "new MyDate('2021-05-06') instanceof DateTimeInterface".into(),
        "is_a(new MyImm('2021-05-06'), 'DateTimeImmutable')".into(),
        "new MyDate('2021-05-06') == new DateTime('2021-05-06')".into(),
        "new MyDate('2021-05-06') > new DateTimeImmutable('2021-05-05 23:59:59.999999')".into(),
        "DateTime::getLastErrors()".into(),
        "new Lazy()->format('Y')".into(),
        "new Lazy()->modify('+1 day')".into(),
        "new DateTime('2021-01-01')->diff(new Lazy())".into(),
        "new DateTime('2021-02-30'); DateTime::getLastErrors()".into(),
        "DateTime::createFromFormat('Y-m-d', '2021-02-30'); DateTime::getLastErrors()".into(),
        "DateTime::createFromFormat('Y-m-d', '2021-02-01x'); DateTime::getLastErrors()".into(),
        "DateTimeImmutable::createFromFormat('Y-m-d', '2021-02-01'); DateTimeImmutable::getLastErrors()".into(),
    ]
}

const FROM_FORMAT: &[(&str, &str)] = &[
    ("Y-m-d", "2021-05-06"),
    ("!Y-m-d", "2021-05-06"),
    ("Y-m-d|", "2021-05-06"),
    ("Y-m-d H:i:s", "2021-05-06 10:11:12"),
    ("!d/m/Y", "06/05/2021"),
    ("!j.n.y", "6.5.21"),
    ("!D, d M Y", "Thu, 06 May 2021"),
    ("!l jS F Y", "Thursday 6th May 2021"),
    ("!Y-m-d H:i:s.u", "2021-05-06 10:11:12.123"),
    ("!Y-m-d H:i:s.v", "2021-05-06 10:11:12.12"),
    ("!Y-m-d g:i A", "2021-05-06 3:04 PM"),
    ("!Y-m-d h:i a", "2021-05-06 12:04 am"),
    ("!U", "1620295872"),
    ("!U.u", "1620295872.5"),
    ("!Y-m-d H:i:s P", "2021-05-06 10:11:12 +02:00"),
    ("!Y-m-d H:i:s O", "2021-05-06 10:11:12 -0430"),
    ("!Y-m-d H:i:s T", "2021-05-06 10:11:12 EST"),
    ("!Y-m-d H:i:s e", "2021-05-06 10:11:12 Europe/Berlin"),
    ("!Y-m-d\\TH:i:sP", "2021-05-06T10:11:12Z"),
    ("!Y z", "2021 125"),
    ("!z Y", "125 2021"),
    ("!Y-m-d+", "2021-05-06 trailing"),
    ("!Y-m-d", "2021-05-06 trailing"),
    ("!Y-m-d H", "2021-05-06"),
    ("!Y#m#d", "2021/05.06"),
    ("!Y-m-d ?? H", "2021-05-06 xx 10"),
    ("!Y-m-d * H", "2021-05-06 junk 10"),
    ("!H\\h i\\m", "10h 30m"),
    ("Y-m-d", "2021-13-45"),
    ("!m/d/Y", "02/30/2021"),
    ("!Y-m-d G:i", "2021-05-06 24:30"),
    ("!Y-m-d H:i", "2021-05-06 7:30"),
    ("!y", "69"),
    ("!y", "70"),
    ("!Y", "21"),
    ("!d M Y", "06 Foo 2021"),
    ("H:i", "10:30"),
];

pub fn from_format() -> Vec<String> {
    let mut out = Vec::new();
    for (f, s) in FROM_FORMAT {
        if !f.starts_with('!') && !f.ends_with('|') {
            out.push(format!("DateTime::createFromFormat({}, {}) instanceof DateTime", q(f), q(s)));
            out.push(format!("DateTime::getLastErrors()"));
            continue;
        }
        out.push(format!("DateTime::createFromFormat({}, {})", q(f), q(s)));
        out.push(format!("DateTimeImmutable::createFromFormat({}, {}, new DateTimeZone('America/Chicago'))", q(f), q(s)));
        out.push("DateTime::getLastErrors()".into());
    }
    out
}

pub fn zones() -> Vec<String> {
    let mut out = Vec::new();
    for name in [
        "UTC", "utc", "GMT", "Z", "EST", "edt", "CEST", "+02:00", "-0530", "+5", "-12:45", "+14", "Europe/Paris", "europe/paris",
        "America/New_York", "Asia/Kolkata", "Australia/Lord_Howe", "US/Eastern", "Mars/Base", "", "+99:00", "Europe/Paris ",
    ] {
        out.push(format!("new DateTimeZone({})", q(name)));
        out.push(format!("new DateTimeZone({})->getName()", q(name)));
        for date in ["2021-01-15 12:00 UTC", "2021-07-15 12:00 UTC", "1950-06-01 UTC"] {
            out.push(format!("new DateTimeZone({})->getOffset(new DateTime({}))", q(name), q(date)));
            out.push(format!("new DateTime({})->setTimezone(new DateTimeZone({}))", q(date), q(name)));
        }
    }
    for (name, begin, end) in [("Europe/Paris", 1_609_459_200i64, 1_672_531_200i64), ("America/New_York", 1_600_000_000, 1_650_000_000), ("Asia/Kolkata", 0, 1_000_000_000), ("Australia/Sydney", 1_700_000_000, 1_750_000_000)] {
        out.push(format!("new DateTimeZone({})->getTransitions({begin}, {end})", q(name)));
    }
    out.push("new DateTimeZone('+02:00')->getTransitions()".into());
    out.push("count(DateTimeZone::listIdentifiers(DateTimeZone::EUROPE)) > 50".into());
    out.push("in_array('Europe/Paris', DateTimeZone::listIdentifiers())".into());
    out.push("in_array('UTC', DateTimeZone::listIdentifiers())".into());
    out.push("in_array('Europe/Paris', DateTimeZone::listIdentifiers(DateTimeZone::ASIA))".into());
    out.push("DateTimeZone::EUROPE".into());
    out
}

pub fn periods() -> Vec<String> {
    vec![
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-31'), new DateInterval('P1M'), 4))".into(),
        "iterator_to_array(new DatePeriod(new DateTimeImmutable('2021-01-01'), new DateInterval('P1W'), new DateTime('2021-02-01')))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2021-01-05'), DatePeriod::EXCLUDE_START_DATE))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2021-01-05'), DatePeriod::INCLUDE_END_DATE))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 2, DatePeriod::INCLUDE_END_DATE | DatePeriod::EXCLUDE_START_DATE))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-03-27 02:30'), new DateInterval('PT12H'), 4))".into(),
        "iterator_to_array(new DatePeriod(new MyDate('2021-01-01'), new DateInterval('P1D'), 2))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-01'), DateInterval::createFromDateString('next monday'), 3))".into(),
        "iterator_to_array(new DatePeriod(new DateTime('2021-01-01'), DateInterval::createFromDateString('last day of next month'), 3))".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 0)".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 3)->getRecurrences()".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2021-02-01'))->getRecurrences()".into(),
        "new DatePeriod(new MyDate('2021-01-01'), new DateInterval('P1D'), 3)->getStartDate()".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2021-02-01'))->getEndDate()".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 3)->getEndDate()".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('PT36H'), 3)->getDateInterval()".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 3)->recurrences".into(),
        "new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 3)->include_start_date".into(),
        "iterator_count(new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2022-01-01')))".into(),
    ]
}

pub fn functions() -> Vec<String> {
    let mut out = Vec::new();
    for ts in [0i64, 1_620_295_872, -86_401, 1_616_893_200, 1_635_643_800, 4_102_444_800, 951_782_400] {
        for f in ["Y-m-d H:i:s T", "D, d M Y", "c", "r", "U", "N jS z t L W o", "e I O P p Z B"] {
            out.push(format!("date({}, {ts})", q(f)));
            out.push(format!("gmdate({}, {ts})", q(f)));
        }
    }
    for args in [
        "0, 0, 0, 1, 1, 2021", "12, 30, 45, 5, 6, 2021", "25, 70, 70, 13, 32, 2021", "0, 0, 0, 2, 29, 2021", "0, 0, 0, 0, 0, 2000",
        "2, 30, 0, 3, 28, 2021", "2, 30, 0, 10, 31, 2021", "0, 0, 0, 1, 1, 69", "0, 0, 0, 1, 1, 70", "0, 0, 0, 1, 1, 100",
        "0, 0, 0, 1, 1, 101", "-1, 0, 0, 1, 1, 2021", "0, 0, 0, 12, 31, 1969",
    ] {
        out.push(format!("mktime({args})"));
        out.push(format!("gmmktime({args})"));
    }
    out.push("mktime()".into());
    for args in ["2, 29, 2020", "2, 29, 2021", "13, 1, 2021", "4, 31, 2021", "1, 1, 0", "1, 1, 32767", "1, 1, 32768", "0, 1, 2021", "12, 31, 1"] {
        out.push(format!("checkdate({args})"));
    }
    out.push("strtotime('')".into());
    out.push("date_default_timezone_get()".into());
    out.push("date_default_timezone_set('Bogus/Zone')".into());
    out.push("date_default_timezone_get()".into());
    out
}

const GRID: &[(&str, &[&str])] = &[
    (
        "Europe/Paris",
        &["2021-03-27 02:30", "2021-03-28 00:30", "2021-03-28 01:59:59", "2021-03-28 02:30", "2021-03-28 03:00", "2021-03-29 02:30", "2021-10-30 02:30", "2021-10-31 01:30", "2021-10-31 02:30", "2021-10-31 03:30", "2021-11-01 02:30", "2021-04-28 02:30"],
    ),
    (
        "America/New_York",
        &["2021-03-13 02:30", "2021-03-14 01:30", "2021-03-14 02:30", "2021-03-14 03:30", "2021-03-15 02:30", "2021-11-06 01:30", "2021-11-07 00:30", "2021-11-07 01:30", "2021-11-07 02:30", "2021-11-08 01:30", "2022-03-13 12:00"],
    ),
    (
        "Australia/Sydney",
        &["2021-04-03 02:30", "2021-04-04 02:30", "2021-04-04 03:30", "2021-10-03 01:30", "2021-10-03 02:30", "2021-10-03 03:30", "2021-10-04 02:30"],
    ),
];

pub fn grid() -> Vec<(&'static str, Vec<String>)> {
    let mut out = Vec::new();
    for (zone, times) in GRID {
        let mut cases = Vec::new();
        for a in *times {
            cases.push(format!("new DateTime({})", q(a)));
            for b in *times {
                cases.push(format!("new DateTime({})->diff(new DateTime({}))->format('%R %y %m %d %h %i %s %a')", q(a), q(b)));
            }
            for spec in ["PT1H", "PT2H", "P1D", "PT24H", "P1M", "PT30M", "P1DT1H"] {
                cases.push(format!("new DateTime({})->add(new DateInterval({}))", q(a), q(spec)));
                cases.push(format!("new DateTime({})->sub(new DateInterval({}))", q(a), q(spec)));
            }
            for m in ["+1 hour", "-1 hour", "+1 day", "-1 day", "+24 hours", "+90 minutes", "tomorrow", "midnight", "+1 month", "03:15", "02:15"] {
                cases.push(format!("new DateTime({})->modify({})", q(a), q(m)));
            }
        }
        out.push((*zone, cases));
    }
    out
}

pub fn fuzz() -> Vec<String> {
    let parts = [
        "2021-02-03", "12:34", "+1 day", "next friday", "last day of", "noon", "tomorrow", "3pm", "UTC", "+0200", "ago",
        "-2 hours", "first monday of", "march", "2022", "+1 week", "yesterday", "Europe/Paris", "sat", "this week", "@100",
        "1 year", "10 sept", "midnight", "+3 weekdays",
    ];
    let mut out = Vec::new();
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..400 {
        let count = 1 + next(3);
        let phrase: Vec<&str> = (0..count).map(|_| parts[next(parts.len())]).collect();
        out.push(format!("strtotime({}, 1620295872)", q(&phrase.join(" "))));
    }
    out
}

pub fn extras() -> Vec<String> {
    let mut out = Vec::new();
    for s in [
        "2021-05-06 10:11:12.5 Europe/Paris", "next monday 3pm", "+1 week 2 days ago", "2021-05-06T10:11:12+02:00", "10 sept 2021 EST",
        "last day of next month", "+3 weekdays", "@1620295872", "garbage", "2021-02-30", "", "first sat of July 2008", "2021-05-06 UTC",
        "tomorrow noon", "monday next week",
    ] {
        out.push(format!("date_parse({})", q(s)));
    }
    for (f, s) in [("Y-m-d H:i", "2021-05-06 10:11"), ("!d/m/Y T", "06/05/2021 CEST"), ("Y-m-d", "2021-02-30x"), ("U", "1620295872")] {
        out.push(format!("date_parse_from_format({}, {})", q(f), q(s)));
    }
    for args in ["'EST'", "'est'", "'CEST'", "'', 3600, 0", "'', 3600, 1", "'', -18000, 0", "'', -18000, 1", "'bst', 3600", "'utc'", "'xyz'", "'', 12345, 0", "'ist', 19800"] {
        out.push(format!("timezone_name_from_abbr({args})"));
    }
    out.push("count(timezone_identifiers_list(DateTimeZone::AMERICA)) > 100".into());
    out.push("in_array('America/New_York', timezone_identifiers_list())".into());
    for d in ["'2021-05-06 10:11:12.5'", "'2021-05-06 10:11:12 +02:00'", "'2021-05-06 10:11:12 EDT'", "'2021-05-06 10:11:12 America/Chicago'"] {
        out.push(format!("new DateTime({d})->__serialize()"));
        out.push(format!("DateTime::__set_state(new DateTimeImmutable({d})->__serialize())"));
        out.push(format!("DateTimeImmutable::__set_state(new DateTime({d})->__serialize())"));
        out.push(format!("$a = new MyDate('2000-01-01'); $a->__unserialize(new DateTime({d})->__serialize()); [$a, get_class($a)]"));
        out.push(format!("new MyDate({d})->__serialize()"));
    }
    out.push("$a = new MyDate('2000-01-01'); $a->__unserialize(['date' => '2021-01-01 00:00:00.000000', 'timezone_type' => 3, 'timezone' => 'UTC', 'extra' => 'restored']); [$a, $a->extra]".into());
    out.push("DateTime::__set_state(['date' => 'nope', 'timezone_type' => 3, 'timezone' => 'UTC'])".into());
    out.push("DateTime::__set_state(['date' => '2021-01-01', 'timezone_type' => '3', 'timezone' => 'UTC'])".into());
    out.push("new DateTime('2021-01-01')->__unserialize([])".into());
    for z in ["'UTC'", "'+05:30'", "'EST'", "'Europe/Paris'"] {
        out.push(format!("new DateTimeZone({z})->__serialize()"));
        out.push(format!("DateTimeZone::__set_state(new DateTimeZone({z})->__serialize())"));
    }
    out.push("DateTimeZone::__set_state(['timezone_type' => 3, 'timezone' => 'Nope/Zone'])".into());
    for i in ["new DateInterval('P1Y2M3DT4H5M6S')", "new DateTime('2021-01-01')->diff(new DateTime('2021-03-04 05:06:07.5'))", "DateInterval::createFromDateString('next monday')"] {
        out.push(format!("{i}->__serialize()"));
        out.push(format!("DateInterval::__set_state({i}->__serialize())"));
        out.push(format!("$x = new DateInterval('P1D'); $x->__unserialize({i}->__serialize()); $x"));
        out.push(format!("new DateTime('2021-05-06 10:00')->add(DateInterval::__set_state({i}->__serialize()))"));
    }
    out.push("$p = new DatePeriod(new DateTimeImmutable('2021-01-01'), new DateInterval('P1D'), 3); $s = $p->__serialize(); [$s['start'], $s['end'], $s['recurrences'], $s['include_start_date'], $s['include_end_date'], $s['interval']]".into());
    out.push("$p = new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), new DateTime('2021-01-04')); iterator_to_array(DatePeriod::__set_state($p->__serialize()))".into());
    out.push("$p = new DatePeriod(new DateTime('2021-01-01'), new DateInterval('P1D'), 3); $q = new DatePeriod(new DateTime('2000-01-01'), new DateInterval('P1Y'), 1); $q->__unserialize($p->__serialize()); iterator_to_array($q)".into());
    out
}
