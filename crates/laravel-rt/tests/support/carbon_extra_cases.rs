use super::expr::*;

fn parse(text: &str) -> Expr {
    st("Carbon", "parse", [s(text)])
}

fn full(expr: Expr) -> Expr {
    expr.m("format", [s("Y-m-d H:i:s.u P")])
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(parse_cases());
    v.extend(human_cases());
    v.extend(zone_cases());
    v.extend(diff_cases());
    v.extend(calendar_cases());
    v
}

fn parse_cases() -> Vec<Case> {
    let inputs = [
        "last day of next month", "first day of this month", "first day of last month", "last day of last month", "first day of next year",
        "last day of december", "first day of february 2023", "last day of february 2023", "next week", "last week", "this week", "next month",
        "this month", "last month", "this year", "last day", "this day", "next hour", "last minute", "this friday", "last monday", "next sunday",
        "saturday", "wednesday", "tuesday 14:00", "next monday 9am", "tomorrow 14:30", "yesterday 08:15:30", "today 5pm", "midnight tomorrow",
        "+1 week ago", "2 days ago", "1 month ago", "1 year ago", "5 minutes ago", "30 seconds ago", "+30 seconds", "+1 hour 30 minutes",
        "+2 days 3 hours", "-1 week 2 days", "2024-02-30", "2024-02-31 12:00", "2023-02-29", "2024-04-31", "2024-1-5", "2024-01-05 5:07",
        "2024-01-05 05:07:09pm", "2024-01-05 12:00 am", "2024-01-05 12:30 pm", "2024-01-05 00:00:00 +0100", "2024-01-05T00:00:00-0800",
        "2024-01-05T23:59:59.999Z", "2024-01-05 23:59:59.1", "2024-01-05 01:02:03.123456789", "Jan 5 2024", "January 5th, 2024", "5th January 2024",
        "5 jan 2024 08:00", "Jan 5", "january 2024", "Sept 3 2020", "1 Dec 1999", "31 december 1999 23:59", "2024-06-15 noon", "2024-06-15 midnight",
        "2024-06-15 +1 week", "2024-06-15 -1 month", "2024-01-31 +1 month", "2024-03-31 -1 month", "2024-06-15 next monday", "2024-06-15 first day of next month",
        "12/31/1999", "1/2/2003", "31.12.1999", "31-12-1999", "1999/12/31 10:00", "19991231", "19991231T101010", "@0", "@-86400", "@1700000000.5",
        "1700000000", "tomorrow midnight", "yesterday noon", "now +1 day", "NOW", "Today", "TOMORROW", "  2024-01-05  ", "2024-01-05  10:00",
        "10", "10:00", "9:05pm", "12am", "12pm", "0:00", "24:00", "23:59:59", "next year", "last year", "+1 fortnight", "1 fortnight ago",
        "2024-12-31 23:59:60", "9999-12-31", "0001-01-01", "1970-01-01", "1969-12-31 23:59:59", "2038-01-19 03:14:08", "2100-02-28 +1 day",
    ];
    inputs.iter().map(|i| case(&format!("parse {i:?}"), full(parse(i)))).collect()
}

fn human_cases() -> Vec<Case> {
    let offsets = [
        "-26 days", "-27 days", "-28 days", "-29 days", "-30 days", "-31 days", "-45 days", "-59 days", "-60 days", "-300 days", "-364 days",
        "-365 days", "-366 days", "-400 days", "-800 days", "-23 hours", "-24 hours", "-47 hours", "-48 hours", "-59 minutes", "-60 minutes",
        "-119 minutes", "-59 seconds", "-60 seconds", "-119 seconds", "+26 days", "+30 days", "+45 days", "+400 days", "+59 minutes",
        "-13 days", "-8 days", "-15 days", "-21 days", "-22 days", "-1 month -1 day", "-1 year -1 month", "-2 years -5 months",
        "-1 month -20 days", "-1 hour -59 minutes",
    ];
    let mut v: Vec<Case> = offsets.iter().map(|o| case(&format!("human {o}"), parse(o).m0("diffForHumans"))).collect();
    for (a, b2) in [
        ("2024-01-01", "2024-01-31"), ("2024-01-31", "2024-03-01"), ("2024-02-29", "2025-02-28"), ("2020-02-29", "2024-02-29"),
        ("2024-03-15 10:00:00", "2024-03-15 10:00:01"), ("2023-12-31 23:59:59", "2024-01-01 00:00:00"), ("2024-01-01", "2024-01-08"),
        ("2024-01-01", "2024-01-15"), ("2024-01-01", "2024-02-01"), ("2024-01-31", "2024-02-28"), ("2024-05-31", "2024-06-30"),
    ] {
        v.push(case(&format!("human {a} vs {b2}"), parse(a).m("diffForHumans", [parse(b2)])));
        v.push(case(&format!("human abs {a} vs {b2}"), parse(b2).m("diffForHumans", [parse(a), b(true)])));
    }
    v
}

fn zone_cases() -> Vec<Case> {
    vec![
        case("zone add day", full(parse("2024-03-15T23:30:00+02:00").m("addDay", []))),
        case("zone add month", full(parse("2024-01-31T23:30:00-05:00").m("addMonth", []))),
        case("zone startOfDay", full(parse("2024-03-15T23:30:00+02:00").m0("startOfDay"))),
        case("zone endOfMonth", full(parse("2024-03-15T23:30:00-03:30").m0("endOfMonth"))),
        case("zone toDateTimeString", parse("2024-03-15T23:30:00+02:00").m0("toDateTimeString")),
        case("zone toIso8601String", parse("2024-03-15T23:30:00+02:00").m0("toIso8601String")),
        case("zone toISOString", parse("2024-03-15T23:30:00+02:00").m0("toISOString")),
        case("zone toJSON", parse("2024-03-15T23:30:00+02:00").m0("toJSON")),
        case("zone getTimestamp", parse("2024-03-15T23:30:00+02:00").m0("getTimestamp")),
        case("zone format c", parse("2024-03-15T23:30:00+02:00").m("format", [s("c")])),
        case("zone format r", parse("2024-03-15T23:30:00+02:00").m("format", [s("r")])),
        case("zone format D jS", parse("2024-03-15T23:30:00-09:00").m("format", [s("D jS M Y H:i P")])),
        case("zone eq across", parse("2024-03-15T12:00:00+02:00").m("eq", [parse("2024-03-15T10:00:00Z")])),
        case("zone gt across", parse("2024-03-15T12:00:00+02:00").m("gt", [parse("2024-03-15T09:00:00Z")])),
        case("zone isSameDay", parse("2024-03-15T23:30:00-05:00").m("isSameDay", [parse("2024-03-16T04:30:00Z")])),
        case("zone diffInHours", parse("2024-03-15T12:00:00+02:00").m("diffInHours", [parse("2024-03-15T12:00:00Z")])),
        case("zone diffInDays", parse("2024-03-15T00:00:00+02:00").m("diffInDays", [parse("2024-03-18T00:00:00Z")])),
        case("zone setTimezone format", parse("2024-03-15T12:00:00Z").m("setTimezone", [s("-05:00")]).m("format", [s("Y-m-d H:i:s P e T")])),
        case("zone setTimezone +0530", parse("2024-03-15T12:00:00Z").m("setTimezone", [s("+0530")]).m("format", [s("Y-m-d H:i:s P e")])),
        case("zone setTimezone then startOfDay", parse("2024-03-15T23:00:00Z").m("setTimezone", [s("+05:00")]).m0("startOfDay").m("format", [s("c")])),
        case("zone setTimezone then add", parse("2024-03-15T23:00:00Z").m("setTimezone", [s("+05:00")]).m("addHours", [n(2)]).m("format", [s("c")])),
        case("zone copy keeps", parse("2024-03-15T12:00:00+04:00").m0("copy").m("format", [s("c")])),
        case("zone property hour", parse("2024-03-15T23:30:00+02:00").p("hour")),
        case("zone property offset", parse("2024-03-15T23:30:00-03:30").p("offset")),
        case("zone property timestamp", parse("2024-03-15T23:30:00-03:30").p("timestamp")),
        case("zone tzName", parse("2024-03-15T23:30:00-03:30").p("tzName")),
        case("zone min", parse("2024-03-15T12:00:00+02:00").m("min", [parse("2024-03-15T11:00:00Z")]).m("format", [s("c")])),
        case("zone createFromTimestamp tz", st("Carbon", "createFromTimestamp", [n(1700000000), s("+02:00")]).m("format", [s("c e")])),
        case("zone parse tz arg", st("Carbon", "parse", [s("2024-03-15 10:00"), s("+03:00")]).m("format", [s("c")])),
        case("zone now tz arg", st("Carbon", "now", [s("+03:00")]).m("format", [s("c")])),
        case("zone invalid", parse("2024-03-15T12:00:00Z").m("setTimezone", [s("Nowhere/Land")]).m("format", [s("c")])),
        case("zone createFromFormat tz", st("Carbon", "createFromFormat", [s("Y-m-d H:i:s P"), s("2024-03-15 10:00:00 +02:00")]).m("format", [s("c U")])),
    ]
}

fn diff_cases() -> Vec<Case> {
    let pairs = [
        ("2024-01-01", "2024-01-31"), ("2024-01-31", "2024-03-01"), ("2024-02-29", "2025-02-28"), ("2024-01-15", "2024-04-20 12:00"),
        ("2024-03-15 10:30:45", "2024-03-15 10:30:46.250"), ("2023-12-31 23:00", "2024-01-01 01:00"), ("2020-02-29", "2024-02-29"),
        ("2024-05-31", "2024-06-30"), ("2024-06-30", "2024-05-31"), ("2024-01-01", "2023-01-01"), ("2024-03-01", "2024-02-01"),
    ];
    let mut v = Vec::new();
    for (a, b2) in pairs {
        for unit in ["Seconds", "Minutes", "Hours", "Days", "Weeks", "Months", "Years"] {
            let method: &'static str = match unit {
                "Seconds" => "diffInSeconds",
                "Minutes" => "diffInMinutes",
                "Hours" => "diffInHours",
                "Days" => "diffInDays",
                "Weeks" => "diffInWeeks",
                "Months" => "diffInMonths",
                _ => "diffInYears",
            };
            v.push(case(&format!("{method} {a} -> {b2}"), parse(a).m(method, [parse(b2)])));
        }
    }
    v.push(case("diffInDays absolute reversed", parse("2024-06-01").m("diffInDays", [parse("2024-01-01"), b(true)])));
    v.push(case("diffInMonths absolute reversed", parse("2024-06-01").m("diffInMonths", [parse("2024-01-01"), b(true)])));
    v.push(case("diffInYears absolute reversed", parse("2024-06-01").m("diffInYears", [parse("2020-01-01"), b(true)])));
    v.push(case("diffInSeconds string arg", parse("2024-03-15 10:30:45").m("diffInSeconds", [s("2024-03-15 10:31:45")])));
    v.push(case("diffInDays default now", parse("2024-03-25 10:30:45").m0("diffInDays")));
    v.push(case("diffInHours default now", parse("2024-03-15 08:30:45").m0("diffInHours")));
    v
}

fn calendar_cases() -> Vec<Case> {
    let mut v = Vec::new();
    for day in ["2024-01-01", "2024-01-02", "2024-02-29", "2024-03-10", "2024-03-11", "2024-03-12", "2024-03-13", "2024-03-21", "2024-03-22", "2024-03-23", "2024-03-31"] {
        v.push(case(&format!("S suffix {day}"), parse(day).m("format", [s("jS D N w z W t L")])));
    }
    for year in ["1900-03-01", "2000-03-01", "2100-03-01", "2023-12-31", "2024-12-31", "2025-12-29", "2026-12-31", "2027-01-01", "2021-01-03", "2020-12-28", "1999-01-01", "2004-12-31"] {
        v.push(case(&format!("iso week {year}"), parse(year).m("format", [s("o-W-N L z")])));
        v.push(case(&format!("weekOfYear {year}"), parse(year).p("weekOfYear")));
        v.push(case(&format!("dayOfYear {year}"), parse(year).p("dayOfYear")));
        v.push(case(&format!("daysInMonth {year}"), parse(year).p("daysInMonth")));
    }
    for (date, h) in [("2024-01-01 00:00:00", "12 AM"), ("2024-01-01 11:59:59", "11 AM"), ("2024-01-01 12:00:00", "12 PM"), ("2024-01-01 13:00:00", "1 PM"), ("2024-01-01 23:59:59", "11 PM")] {
        v.push(case(&format!("12h {h}"), parse(date).m("format", [s("g G h H a A")])));
    }
    v.push(case("add 1 microsecond rollover", parse("2024-03-15 10:30:45.999999").m("addMicroseconds", [n(1)]).m("format", [s("H:i:s.u")])));
    v.push(case("sub 1 second at epoch", st("Carbon", "createFromTimestamp", [n(0)]).m("subSecond", []).m0("toDateTimeString")));
    v.push(case("year 1 formatting", parse("0001-01-01").m("format", [s("Y y o")])));
    v.push(case("year 9999 add day", parse("9999-12-31").m("addDay", []).m("format", [s("Y-m-d")])));
    v.push(case("month names", parse("2024-09-09").m("format", [s("F M n m")])));
    v.push(case("escaped format", parse("2024-09-09").m("format", [s("\\T\\o\\d\\a\\y \\i\\s l")])));
    v.push(case("unknown letters", parse("2024-09-09").m("format", [s("Y-m-d q x X k")])));
    v.push(case("age at birthday", parse("2000-03-15").p("age")));
    v.push(case("age next day", parse("2000-03-16").p("age")));
    v.push(case("age leap", parse("2000-02-29").p("age")));
    v.push(case("isBirthday", parse("2000-03-15").m("isBirthday", [])));
    v.push(case("copy chain startOfWeek", parse("2024-03-17").m0("copy").m0("startOfWeek").m("format", [s("Y-m-d")])));
    v.push(case("startOfWeek sunday arg", parse("2024-03-17").m("startOfWeek", [n(0)]).m("format", [s("Y-m-d")])));
    v.push(case("endOfWeek monday arg", parse("2024-03-17").m("endOfWeek", [n(1)]).m("format", [s("Y-m-d H:i:s")])));
    v.push(case("setDate then format", parse("2024-03-15 10:00").m("setDate", [n(2024), n(14), n(1)]).m("format", [s("Y-m-d")])));
    v.push(case("setTime overflow", parse("2024-03-15 10:00").m("setTime", [n(25), n(61), n(61)]).m("format", [s("Y-m-d H:i:s")])));
    v.push(case("addWeekdays over weekend", parse("2024-03-15").m("addWeekdays", [n(5)]).m("format", [s("Y-m-d D")])));
    v.push(case("subWeekdays over weekend", parse("2024-03-18").m("subWeekdays", [n(3)]).m("format", [s("Y-m-d D")])));
    v.push(case("addWeekdays negative", parse("2024-03-18").m("addWeekdays", [n(-1)]).m("format", [s("Y-m-d D")])));
    v.push(case("between swapped", parse("2024-03-15").m("between", [parse("2024-03-20"), parse("2024-03-10")])));
    v
}
