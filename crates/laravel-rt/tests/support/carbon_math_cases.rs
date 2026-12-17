use super::expr::*;

fn parse(text: &str) -> Expr {
    st("Carbon", "parse", [s(text)])
}

fn out(expr: Expr) -> Expr {
    expr.m0("toDateTimeString")
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(adding());
    v.extend(subtracting());
    v.extend(overflow());
    v.extend(boundaries());
    v.extend(setters());
    v.extend(chains());
    v
}

fn adding() -> Vec<Case> {
    let units = ["Seconds", "Minutes", "Hours", "Days", "Weeks", "Months", "Years", "Quarters", "Decades"];
    let methods: [&'static str; 9] = [
        "addSeconds", "addMinutes", "addHours", "addDays", "addWeeks", "addMonths", "addYears", "addQuarters", "addDecades",
    ];
    let mut v = Vec::new();
    for (unit, method) in units.iter().zip(methods) {
        v.push(case(&format!("add {unit} 3"), out(parse("2024-03-15 10:30:45").m(method, [n(3)]))));
        v.push(case(&format!("add {unit} 0"), out(parse("2024-03-15 10:30:45").m(method, [n(0)]))));
        v.push(case(&format!("add {unit} 400"), out(parse("2024-03-15 10:30:45").m(method, [n(400)]))));
    }
    v.push(case("addDay default", out(parse("2024-03-15").m0("addDay"))));
    v.push(case("addHour default", out(parse("2024-03-15").m0("addHour"))));
    v.push(case("addMonth default", out(parse("2024-03-15").m0("addMonth"))));
    v.push(case("addYear default", out(parse("2024-03-15").m0("addYear"))));
    v.push(case("addWeek default", out(parse("2024-03-15").m0("addWeek"))));
    v.push(case("addMinute default", out(parse("2024-03-15").m0("addMinute"))));
    v.push(case("addSecond default", out(parse("2024-03-15").m0("addSecond"))));
    v.push(case("addDays negative", out(parse("2024-03-15").m("addDays", [n(-20)]))));
    v.push(case("addMonths negative", out(parse("2024-03-15").m("addMonths", [n(-14)]))));
    v.push(case("addWeekdays", out(parse("2024-03-15").m("addWeekdays", [n(3)]))));
    v.push(case("addWeekdays from weekend", out(parse("2024-03-16").m("addWeekdays", [n(1)]))));
    v.push(case("subWeekdays", out(parse("2024-03-18").m("subWeekdays", [n(1)]))));
    v.push(case("addMilliseconds", parse("2024-03-15 10:30:45").m("addMilliseconds", [n(1500)]).m("format", [s("H:i:s.v")])));
    v.push(case("addMicroseconds", parse("2024-03-15 10:30:45").m("addMicroseconds", [n(2500000)]).m("format", [s("H:i:s.u")])));
    v.push(case("add from now", out(func("now", []).m("addDays", [n(3)]))));
    v.push(case("now addDays dateString", func("now", []).m("addDays", [n(3)]).m0("toDateString")));
    v.push(case("now addMonth iso", func("now", []).m0("addMonth").m0("toIso8601String")));
    v
}

fn subtracting() -> Vec<Case> {
    let methods = ["subSeconds", "subMinutes", "subHours", "subDays", "subWeeks", "subMonths", "subYears", "subQuarters", "subDecades"];
    let mut v = Vec::new();
    for method in methods {
        v.push(case(&format!("{method} 3"), out(parse("2024-03-15 10:30:45").m(method, [n(3)]))));
        v.push(case(&format!("{method} 100"), out(parse("2024-03-15 10:30:45").m(method, [n(100)]))));
    }
    v.push(case("subDay default", out(parse("2024-03-15").m0("subDay"))));
    v.push(case("subMonth default", out(parse("2024-03-15").m0("subMonth"))));
    v.push(case("subYear default", out(parse("2024-03-15").m0("subYear"))));
    v.push(case("subHour default", out(parse("2024-03-15").m0("subHour"))));
    v.push(case("subDays negative", out(parse("2024-03-15").m("subDays", [n(-2)]))));
    v
}

fn overflow() -> Vec<Case> {
    vec![
        case("jan31 +1 month", out(parse("2024-01-31").m("addMonth", []))),
        case("jan31 +1 month non leap", out(parse("2023-01-31").m("addMonth", []))),
        case("jan31 +2 months", out(parse("2024-01-31").m("addMonths", [n(2)]))),
        case("mar31 -1 month", out(parse("2024-03-31").m("subMonth", []))),
        case("oct31 +4 months", out(parse("2024-10-31").m("addMonths", [n(4)]))),
        case("feb29 +1 year", out(parse("2024-02-29").m("addYear", []))),
        case("feb29 +4 years", out(parse("2024-02-29").m("addYears", [n(4)]))),
        case("feb29 -1 year", out(parse("2024-02-29").m("subYear", []))),
        case("dec31 +2 months", out(parse("2024-12-31").m("addMonths", [n(2)]))),
        case("jan31 +1 month no overflow", out(parse("2024-01-31").m("addMonthsNoOverflow", [n(1)]))),
        case("mar31 -1 month no overflow", out(parse("2024-03-31").m("subMonthsNoOverflow", [n(1)]))),
        case("feb29 +1 year no overflow", out(parse("2024-02-29").m("addYearsNoOverflow", [n(1)]))),
        case("jan31 +13 months", out(parse("2024-01-31").m("addMonths", [n(13)]))),
        case("may31 +1 month", out(parse("2024-05-31").m("addMonth", []))),
        case("jan30 +1 month", out(parse("2024-01-30").m("addMonth", []))),
        case("jan29 +1 month non leap", out(parse("2023-01-29").m("addMonth", []))),
        case("negative months crossing year", out(parse("2024-01-15").m("subMonths", [n(2)]))),
        case("add 12 months", out(parse("2024-02-29").m("addMonths", [n(12)]))),
    ]
}

fn boundaries() -> Vec<Case> {
    let methods = [
        "startOfDay", "endOfDay", "startOfMonth", "endOfMonth", "startOfYear", "endOfYear", "startOfWeek", "endOfWeek",
        "startOfHour", "endOfHour", "startOfMinute", "endOfMinute", "startOfQuarter", "endOfQuarter", "startOfDecade", "endOfDecade",
        "startOfSecond", "endOfSecond",
    ];
    let dates = ["2024-03-15 10:30:45.5", "2024-02-29 23:59:59", "2023-12-31 00:00:00", "2024-03-17 12:00:00", "2024-03-18 12:00:00"];
    let mut v = Vec::new();
    for method in methods {
        for date in dates {
            v.push(case(&format!("{method} {date}"), parse(date).m0(method).m("format", [s("Y-m-d H:i:s.u")])));
        }
    }
    v.push(case("startOfWeek sunday", out(parse("2024-03-15").m("startOfWeek", [n(0)]))));
    v.push(case("endOfWeek saturday", out(parse("2024-03-15").m("endOfWeek", [n(6)]))));
    v.push(case("now startOfDay", out(func("now", []).m0("startOfDay"))));
    v.push(case("now endOfMonth", out(func("now", []).m0("endOfMonth"))));
    v
}

fn setters() -> Vec<Case> {
    vec![
        case("setDate", out(parse("2024-03-15 10:30:45").m("setDate", [n(2020), n(1), n(2)]))),
        case("setDate overflow", out(parse("2024-03-15 10:30:45").m("setDate", [n(2024), n(2), n(31)]))),
        case("setTime", out(parse("2024-03-15 10:30:45").m("setTime", [n(1), n(2), n(3)]))),
        case("setTime two args", out(parse("2024-03-15 10:30:45").m("setTime", [n(1), n(2)]))),
        case("setDateTime", out(parse("2024-03-15 10:30:45").m("setDateTime", [n(2000), n(1), n(1), n(1), n(1), n(1)]))),
        case("setTimestamp", out(parse("2024-03-15 10:30:45").m("setTimestamp", [n(1700000000)]))),
        case("setYear", out(parse("2024-03-15 10:30:45").m("setYear", [n(1999)]))),
        case("setMonth", out(parse("2024-03-15 10:30:45").m("setMonth", [n(11)]))),
        case("setDay", out(parse("2024-03-15 10:30:45").m("setDay", [n(1)]))),
        case("setHour", out(parse("2024-03-15 10:30:45").m("setHour", [n(23)]))),
        case("setMinute", out(parse("2024-03-15 10:30:45").m("setMinute", [n(0)]))),
        case("setSecond", out(parse("2024-03-15 10:30:45").m("setSecond", [n(59)]))),
        case("year fluent", out(parse("2024-03-15 10:30:45").m("year", [n(2001)]))),
        case("month fluent", out(parse("2024-03-15 10:30:45").m("month", [n(2)]))),
        case("day fluent", out(parse("2024-03-15 10:30:45").m("day", [n(2)]))),
        case("hour fluent", out(parse("2024-03-15 10:30:45").m("hour", [n(2)]))),
        case("setTimezone offset", parse("2024-03-15 10:30:45").m("setTimezone", [s("+02:00")]).m("format", [s("Y-m-d H:i:s P e")])),
        case("setTimezone utc", parse("2024-03-15T10:30:45+02:00").m("setTimezone", [s("UTC")]).m("format", [s("Y-m-d H:i:s P e")])),
        case("utc()", parse("2024-03-15T10:30:45+02:00").m0("utc").m("format", [s("Y-m-d H:i:s P e")])),
        case("shiftTimezone", parse("2024-03-15 10:30:45").m("shiftTimezone", [s("+03:00")]).m("format", [s("Y-m-d H:i:s P U")])),
        case("setTimezone then add", parse("2024-03-15 23:30:00").m("setTimezone", [s("+02:00")]).m("addHour", []).m("format", [s("Y-m-d H:i:s P")])),
    ]
}

fn chains() -> Vec<Case> {
    vec![
        case("chain add sub", out(parse("2024-03-15").m("addDays", [n(10)]).m("subDays", [n(3)]).m("addHours", [n(5)]))),
        case("chain startOfDay addDay", out(parse("2024-03-15 10:00:00").m0("startOfDay").m("addDay", []))),
        case("chain endOfMonth addDay", out(parse("2024-02-10").m0("endOfMonth").m("addDay", []))),
        case("chain startOfMonth subDay", out(parse("2024-03-10").m0("startOfMonth").m("subDay", []))),
        case("chain copy add", out(parse("2024-03-15").m0("copy").m("addMonth", []))),
        case("original after copy add", bind("a", parse("2024-03-15"), bind("b", var("a").m0("copy").m("addMonth", []), out(var("a"))))),
        case("copy result", bind("a", parse("2024-03-15"), bind("b", var("a").m0("copy").m("addMonth", []), out(var("b"))))),
        case("prop set year", bind("a", parse("2024-03-15"), out(var("a")))),
        case("timestamp after add", parse("2024-03-15").m("addDay", []).m0("getTimestamp")),
        case("isPast after sub", func("now", []).m("subSecond", []).m0("isPast")),
        case("isFuture after add", func("now", []).m("addSecond", []).m0("isFuture")),
        case("diff after add", func("now", []).m("addDays", [n(2)]).m("diffInDays", [])),
        case("diff after add hours", func("now", []).m("addHours", [n(5)]).m("diffInHours", [])),
        case("json via collection", func("collect", [j("[1]")]).m("push", [func("now", [])]).arr()),
        case("diffForHumans after add", func("now", []).m("addDays", [n(3)]).m0("diffForHumans")),
        case("diffForHumans after sub", func("now", []).m("subHours", [n(3)]).m0("diffForHumans")),
        case("now sub months", out(func("now", []).m("subMonths", [n(1)]))),
        case("unknown method", parse("2024-03-15").m0("noSuchThing")),
    ]
}
