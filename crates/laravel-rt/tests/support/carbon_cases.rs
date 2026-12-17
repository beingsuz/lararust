use super::expr::*;

fn cn() -> Expr {
    func("now", [])
}

fn parse(text: &str) -> Expr {
    st("Carbon", "parse", [s(text)])
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(construction());
    v.extend(parsing());
    v.extend(formats());
    v.extend(properties());
    v.extend(comparisons());
    v.extend(diffs());
    v.extend(humans());
    v
}

fn construction() -> Vec<Case> {
    vec![
        case("now", cn().m0("toDateTimeString")),
        case("now static", st("Carbon", "now", []).m0("toDateTimeString")),
        case("today helper", func("today", []).m0("toDateTimeString")),
        case("today static", st("Carbon", "today", []).m0("toDateTimeString")),
        case("tomorrow", st("Carbon", "tomorrow", []).m0("toDateTimeString")),
        case("yesterday", st("Carbon", "yesterday", []).m0("toDateTimeString")),
        case("now timestamp", cn().m0("getTimestamp")),
        case("now timestamp prop", cn().p("timestamp")),
        case("createFromTimestamp", st("Carbon", "createFromTimestamp", [n(1700000000)]).m0("toDateTimeString")),
        case("createFromTimestamp zero", st("Carbon", "createFromTimestamp", [n(0)]).m0("toIso8601String")),
        case("createFromTimestamp tz", st("Carbon", "createFromTimestamp", [n(1700000000)]).m("format", [s("e T P")])),
        case("createFromTimestamp negative", st("Carbon", "createFromTimestamp", [n(-86400)]).m0("toDateTimeString")),
        case("createFromTimestamp float", st("Carbon", "createFromTimestamp", [f(1700000000.5)]).m("format", [s("Y-m-d H:i:s.u")])),
        case("createFromTimestampUTC", st("Carbon", "createFromTimestampUTC", [n(1700000000)]).m("format", [s("e")])),
        case("createFromTimestampMs", st("Carbon", "createFromTimestampMs", [n(1700000000123)]).m("format", [s("Y-m-d H:i:s.v")])),
        case("create full", st("Carbon", "create", [n(2024), n(5), n(6), n(7), n(8), n(9)]).m0("toDateTimeString")),
        case("create year only", st("Carbon", "create", [n(2020)]).m0("toDateTimeString")),
        case("create year month", st("Carbon", "create", [n(2020), n(7)]).m0("toDateTimeString")),
        case("create overflow", st("Carbon", "create", [n(2024), n(2), n(30)]).m0("toDateTimeString")),
        case("createFromDate", st("Carbon", "createFromDate", [n(2020), n(2), n(29)]).m0("toDateTimeString")),
        case("createFromTime", st("Carbon", "createFromTime", [n(5), n(6), n(7)]).m0("toDateTimeString")),
        case("createFromFormat basic", st("Carbon", "createFromFormat", [s("Y-m-d H:i:s"), s("2021-02-03 04:05:06")]).m0("toDateTimeString")),
        case("createFromFormat date only", st("Carbon", "createFromFormat", [s("Y-m-d"), s("2021-02-03")]).m("format", [s("Y-m-d")])),
        case("createFromFormat reset", st("Carbon", "createFromFormat", [s("!Y-m-d"), s("2021-02-03")]).m0("toDateTimeString")),
        case("createFromFormat d/m/Y", st("Carbon", "createFromFormat", [s("d/m/Y"), s("25/12/2022")]).m("format", [s("Y-m-d")])),
        case("createFromFormat time only", st("Carbon", "createFromFormat", [s("H:i"), s("13:45")]).m0("toDateTimeString")),
        case("createFromFormat 12h", st("Carbon", "createFromFormat", [s("Y-m-d h:i A"), s("2021-02-03 04:05 PM")]).m0("toDateTimeString")),
        case("createFromFormat month name", st("Carbon", "createFromFormat", [s("d M Y"), s("03 Feb 2021")]).m("format", [s("Y-m-d")])),
        case("createFromFormat timestamp", st("Carbon", "createFromFormat", [s("U"), s("1700000000")]).m0("toDateTimeString")),
        case("createFromFormat micro", st("Carbon", "createFromFormat", [s("Y-m-d H:i:s.u"), s("2021-02-03 04:05:06.123456")]).m("format", [s("u")])),
        case("createFromFormat invalid", st("Carbon", "createFromFormat", [s("Y-m-d"), s("nope")]).m0("toDateTimeString")),
        case("copy independent", bind("a", cn(), bind("b", var("a").m0("copy").m("addDay", []), var("a").m0("toDateTimeString")))),
        case("mutation shared", bind("a", cn(), bind("b", var("a").m("addDay", []), var("a").m0("toDateTimeString")))),
        case("parse carbon", st("Carbon", "parse", [cn()]).m0("toDateTimeString")),
    ]
}

fn parsing() -> Vec<Case> {
    let inputs = [
        "2024-01-31", "2024-01-31 13:45:10", "2024-01-31T13:45:10", "2024-01-31T13:45:10Z", "2024-01-31T13:45:10+02:00",
        "2024-01-31T13:45:10-05:30", "2024-01-31 13:45:10.123456", "2024-01-31T13:45:10.5Z", "2024/02/29", "2024-01-31 13:45",
        "2024-01-31 1:05pm", "2024-01-31 12am", "now", "today", "tomorrow", "yesterday", "midnight", "noon", "tomorrow noon",
        "+1 day", "-1 day", "+2 weeks", "-3 months", "+1 year", "1 day ago", "3 hours ago", "2 weeks ago", "+1 week 2 days",
        "next day", "last week", "next month", "last year", "next year", "this week", "2024-01-31 +1 month", "2024-01-31 -1 day",
        "monday", "next monday", "last friday", "friday", "next friday", "sunday", "first day of next month",
        "last day of this month", "first day of january 2025", "last day of february 2024", "March 5, 2022", "5 March 2022",
        "March 5 2022 10:30", "Mar 5, 2022", "10:30", "10:30:15", "5pm", "@1700000000", "15 May", "May 15", "2024-03-15 00:00:00",
        "20240315", "12/25/2022", "25-12-2022", "25.12.2022", "+90 minutes", "+36 hours", "+1 month", "2024-01-31 UTC",
        "2024-01-31 10:00 GMT", "2024-12-31 23:59:59", "1999-12-31T23:59:59.999999+00:00",
    ];
    let mut v: Vec<Case> = inputs
        .iter()
        .map(|text| case(&format!("parse {text}"), parse(text).m("format", [s("Y-m-d H:i:s.u P")])))
        .collect();
    v.push(case("parse invalid", parse("not a date at all").m0("toDateTimeString")));
    v.push(case("parse empty", parse("").m0("toDateTimeString")));
    v.push(case("parse garbage month", parse("2024-13-45").m0("toDateTimeString")));
    v
}

fn formats() -> Vec<Case> {
    let fmts = [
        "d", "D", "j", "l", "N", "S", "w", "z", "W", "F", "m", "M", "n", "t", "L", "o", "Y", "y", "a", "A", "g", "G", "h", "H",
        "i", "s", "u", "v", "e", "T", "P", "O", "p", "U", "c", "r", "Z", "I", "B", "jS \\o\\f F Y", "Y-m-d\\TH:i:s", "D, d M Y",
        "l jS F Y g:ia", "\\Y\\e\\a\\r: Y", "H\\h i\\m", "W/o", "z t L",
    ];
    let mut v: Vec<Case> = fmts
        .iter()
        .map(|f| case(&format!("format {f}"), parse("2024-03-05 07:08:09.123456").m("format", [s(f)])))
        .collect();
    let edge = ["2021-01-01", "2020-12-31", "2024-12-30", "2026-01-01", "2016-01-03", "2000-02-29 23:59:59", "1999-12-31 12:00:00", "2024-03-15 00:00:00"];
    for date in edge {
        v.push(case(&format!("format week {date}"), parse(date).m("format", [s("o-\\WW-N z L t jS a g A")])));
    }
    v.push(case("toDateTimeString", cn().m0("toDateTimeString")));
    v.push(case("toDateString", cn().m0("toDateString")));
    v.push(case("toTimeString", cn().m0("toTimeString")));
    v.push(case("toIso8601String", cn().m0("toIso8601String")));
    v.push(case("toIso8601String offset", parse("2024-01-31T13:45:10+02:00").m0("toIso8601String")));
    v.push(case("toAtomString", cn().m0("toAtomString")));
    v.push(case("toRfc2822String", cn().m0("toRfc2822String")));
    v.push(case("toRfc3339String", cn().m0("toRfc3339String")));
    v.push(case("toISOString", cn().m0("toISOString")));
    v.push(case("toJSON", cn().m0("toJSON")));
    v.push(case("toIso8601ZuluString", cn().m0("toIso8601ZuluString")));
    v.push(case("toDayDateTimeString", cn().m0("toDayDateTimeString")));
    v.push(case("toFormattedDateString", cn().m0("toFormattedDateString")));
    v.push(case("toCookieString", cn().m0("toCookieString")));
    v.push(case("toDateTimeLocalString", cn().m0("toDateTimeLocalString")));
    v.push(case("__toString", cn().m0("__toString")));
    v.push(case("format tz offset", parse("2024-01-31T13:45:10+02:00").m("format", [s("e T O P Z U")])));
    v.push(case("format utc", cn().m("format", [s("e T O P Z U")])));
    v
}

fn properties() -> Vec<Case> {
    let props = [
        "year", "month", "day", "hour", "minute", "second", "micro", "timestamp", "dayOfWeek", "dayOfYear", "daysInMonth",
        "weekOfYear", "quarter", "englishDayOfWeek", "englishMonth", "shortEnglishMonth", "dayOfWeekIso", "timezoneName",
        "offset", "dayName", "monthName", "isoWeek", "weekYear", "century",
    ];
    let mut v: Vec<Case> = props.iter().map(|p| case(&format!("prop {p}"), parse("2024-03-05 07:08:09.5").p(p))).collect();
    v.push(case("prop year now", cn().p("year")));
    v.push(case("prop weekOfYear jan", parse("2021-01-03").p("weekOfYear")));
    v.push(case("prop weekOfYear dec", parse("2024-12-30").p("weekOfYear")));
    v.push(case("prop quarter dec", parse("2024-12-30").p("quarter")));
    v.push(case("getTimestamp", parse("2024-03-05").m0("getTimestamp")));
    v.push(case("getTimestampMs", parse("2024-03-05 00:00:00.5").m0("getTimestampMs")));
    v.push(case("age", parse("2000-03-15").p("age")));
    v.push(case("age before birthday", parse("2000-03-16").p("age")));
    v.push(case("tz name offset", parse("2024-01-01T00:00:00+05:30").p("timezoneName")));
    v.push(case("offset prop", parse("2024-01-01T00:00:00+05:30").p("offset")));
    v
}

fn comparisons() -> Vec<Case> {
    let a = || parse("2024-03-15 10:30:45");
    let earlier = || parse("2024-03-14 10:30:45");
    let later = || parse("2024-03-16");
    vec![
        case("eq same", a().m("eq", [parse("2024-03-15 10:30:45")])),
        case("eq different", a().m("eq", [earlier()])),
        case("equalTo", a().m("equalTo", [parse("2024-03-15 10:30:45")])),
        case("ne", a().m("ne", [earlier()])),
        case("gt", a().m("gt", [earlier()])),
        case("gt false", a().m("gt", [later()])),
        case("lt", a().m("lt", [later()])),
        case("gte equal", a().m("gte", [parse("2024-03-15 10:30:45")])),
        case("lte equal", a().m("lte", [parse("2024-03-15 10:30:45")])),
        case("isBefore", earlier().m("isBefore", [a()])),
        case("isAfter", later().m("isAfter", [a()])),
        case("isBefore string", a().m("isBefore", [s("2030-01-01")])),
        case("isAfter string", a().m("isAfter", [s("2030-01-01")])),
        case("isPast", earlier().m0("isPast")),
        case("isPast now", cn().m0("isPast")),
        case("isFuture", later().m0("isFuture")),
        case("isFuture past", earlier().m0("isFuture")),
        case("isToday", a().m0("isToday")),
        case("isToday false", earlier().m0("isToday")),
        case("isTomorrow", parse("2024-03-16 23:00:00").m0("isTomorrow")),
        case("isYesterday", earlier().m0("isYesterday")),
        case("isWeekend", parse("2024-03-16").m0("isWeekend")),
        case("isWeekend false", parse("2024-03-15").m0("isWeekend")),
        case("isWeekday", parse("2024-03-15").m0("isWeekday")),
        case("isFriday", parse("2024-03-15").m0("isFriday")),
        case("isMonday", parse("2024-03-15").m0("isMonday")),
        case("isLeapYear", parse("2024-03-15").m0("isLeapYear")),
        case("isLeapYear false", parse("2023-03-15").m0("isLeapYear")),
        case("isSameDay", a().m("isSameDay", [parse("2024-03-15 23:59:59")])),
        case("isSameDay false", a().m("isSameDay", [earlier()])),
        case("isSameMonth", a().m("isSameMonth", [parse("2024-03-01")])),
        case("isSameMonth other year", a().m("isSameMonth", [parse("2023-03-01")])),
        case("isSameYear", a().m("isSameYear", [parse("2024-12-31")])),
        case("between true", a().m("between", [earlier(), later()])),
        case("between false", a().m("between", [later(), parse("2025-01-01")])),
        case("between equal inclusive", a().m("between", [parse("2024-03-15 10:30:45"), later()])),
        case("between equal exclusive", a().m("between", [parse("2024-03-15 10:30:45"), later(), b(false)])),
        case("min", a().m("min", [earlier()]).m0("toDateTimeString")),
        case("max", a().m("max", [later()]).m0("toDateTimeString")),
    ]
}

fn diffs() -> Vec<Case> {
    let a = || parse("2024-03-15 10:30:45");
    vec![
        case("diffInSeconds", a().m("diffInSeconds", [parse("2024-03-15 10:31:45")])),
        case("diffInSeconds negative", a().m("diffInSeconds", [parse("2024-03-15 10:29:45")])),
        case("diffInSeconds absolute", a().m("diffInSeconds", [parse("2024-03-15 10:29:45"), b(true)])),
        case("diffInMinutes", a().m("diffInMinutes", [parse("2024-03-15 11:00:45")])),
        case("diffInMinutes fractional", a().m("diffInMinutes", [parse("2024-03-15 10:31:15")])),
        case("diffInHours", a().m("diffInHours", [parse("2024-03-15 15:30:45")])),
        case("diffInHours fractional", a().m("diffInHours", [parse("2024-03-15 11:00:45")])),
        case("diffInDays", a().m("diffInDays", [parse("2024-03-20 10:30:45")])),
        case("diffInDays fractional", a().m("diffInDays", [parse("2024-03-16 22:30:45")])),
        case("diffInDays negative", a().m("diffInDays", [parse("2024-03-10 10:30:45")])),
        case("diffInDays absolute", a().m("diffInDays", [parse("2024-03-10 10:30:45"), b(true)])),
        case("diffInDays now", parse("2024-03-18 10:30:45").m("diffInDays", [])),
        case("diffInDays default now past", parse("2024-03-10 10:30:45").m("diffInDays", [])),
        case("diffInWeeks", a().m("diffInWeeks", [parse("2024-03-29 10:30:45")])),
        case("diffInMonths", a().m("diffInMonths", [parse("2024-06-15 10:30:45")])),
        case("diffInMonths partial", a().m("diffInMonths", [parse("2024-06-25 10:30:45")])),
        case("diffInMonths negative", a().m("diffInMonths", [parse("2023-12-15 10:30:45")])),
        case("diffInMonths day edge", parse("2024-01-31").m("diffInMonths", [parse("2024-02-29")])),
        case("diffInYears", a().m("diffInYears", [parse("2027-03-15 10:30:45")])),
        case("diffInYears partial", a().m("diffInYears", [parse("2027-09-15 10:30:45")])),
        case("diffInYears negative", a().m("diffInYears", [parse("2020-03-15 10:30:45")])),
        case("diffInMilliseconds", a().m("diffInMilliseconds", [parse("2024-03-15 10:30:46.5")])),
        case("diffInQuarters", a().m("diffInQuarters", [parse("2024-09-15 10:30:45")])),
    ]
}

fn humans() -> Vec<Case> {
    let offsets = [
        "-1 second", "-30 seconds", "-1 minute", "-45 minutes", "-1 hour", "-5 hours", "-1 day", "-3 days", "-6 days", "-7 days",
        "-10 days", "-14 days", "-3 weeks", "-1 month", "-2 months", "-11 months", "-1 year", "-3 years", "+1 second", "+2 hours",
        "+1 day", "+5 days", "+2 weeks", "+3 months", "+2 years", "-90 minutes", "-36 hours", "-40 days",
    ];
    let mut v: Vec<Case> = offsets
        .iter()
        .map(|o| case(&format!("diffForHumans {o}"), parse(o).m0("diffForHumans")))
        .collect();
    v.push(case("diffForHumans now", cn().m0("diffForHumans")));
    v.push(case("diffForHumans absolute", parse("-3 days").m("diffForHumans", [null(), b(true)])));
    v.push(case("diffForHumans other", parse("2024-03-10").m("diffForHumans", [parse("2024-03-15")])));
    v.push(case("diffForHumans other after", parse("2024-03-20").m("diffForHumans", [parse("2024-03-15")])));
    v.push(case("diffForHumans other absolute", parse("2024-03-20").m("diffForHumans", [parse("2024-03-15"), b(true)])));
    v.push(case("diffForHumans one second", parse("2024-03-15 10:30:44").m0("diffForHumans")));
    v
}
