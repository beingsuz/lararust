use super::ty::Ty;

#[derive(Clone, Copy, PartialEq)]
pub enum Arg {
    Text,
    Int,
    Num,
    Same,
}

pub struct Binding {
    pub php: &'static str,
    pub args: &'static [Arg],
    pub rust: &'static str,
    pub ret: Ret,
    pub uses: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub enum Ret {
    Str,
    StrRef,
    Bool,
    Int,
    Zoned,
    Uuid,
    Ulid,
    Ip,
    OptStrRef,
    OptStr,
    Receiver,
    First,
}

impl Ret {
    pub fn ty(self, receiver: Option<&Ty>, first: Option<&Ty>) -> Ty {
        match self {
            Ret::Str => Ty::Str,
            Ret::StrRef => Ty::StrRef,
            Ret::Bool => Ty::Bool,
            Ret::Int => Ty::Int("i64"),
            Ret::Zoned => Ty::Zoned,
            Ret::Uuid => Ty::Uuid,
            Ret::Ulid => Ty::Ulid,
            Ret::Ip => Ty::Ip,
            Ret::OptStrRef => Ty::Opt(Box::new(Ty::StrRef)),
            Ret::OptStr => Ty::Opt(Box::new(Ty::Str)),
            Ret::Receiver => receiver.cloned().unwrap_or(Ty::Infer),
            Ret::First => first.cloned().unwrap_or(Ty::Infer),
        }
    }
}

const STR: &str = "laravel::str::Str as _";
const DATES: &str = "laravel::time::Dates as _";
const SPAN: &str = "laravel::time::ToSpan as _";

macro_rules! bind {
    ($php:expr, [$($arg:ident),*], $rust:expr, $ret:ident $(, $use:expr)*) => {
        Binding { php: $php, args: &[$(Arg::$arg),*], rust: $rust, ret: Ret::$ret, uses: &[$($use),*] }
    };
}

pub const FUNCTIONS: &[Binding] = &[
    bind!("strtoupper", [Text], "{0}.to_ascii_uppercase()", Str),
    bind!("strtolower", [Text], "{0}.to_ascii_lowercase()", Str),
    bind!("mb_strtoupper", [Text], "{0}.to_uppercase()", Str),
    bind!("mb_strtolower", [Text], "{0}.to_lowercase()", Str),
    bind!("ucfirst", [Text], "crate::support::ucfirst(&{0})", Str),
    bind!("lcfirst", [Text], "crate::support::lcfirst(&{0})", Str),
    bind!("ucwords", [Text], "{0}.title()", Str, STR),
    bind!("trim", [Text], "{0}.trim()", StrRef),
    bind!("ltrim", [Text], "{0}.trim_start()", StrRef),
    bind!("rtrim", [Text], "{0}.trim_end()", StrRef),
    bind!("abs", [Num], "{0}.abs()", First),
    bind!("now", [], "crate::clock::now()", Zoned),
    bind!("str_starts_with", [Text, Text], "{0}.starts_with({1})", Bool),
    bind!("str_ends_with", [Text, Text], "{0}.ends_with({1})", Bool),
    bind!("str_contains", [Text, Text], "{0}.contains({1})", Bool),
    bind!("md5", [Text], "format!(\"{:x}\", md5::compute({0}.as_bytes()))", Str),
    bind!("sha1", [Text], "hex::encode(<sha1::Sha1 as sha1::Digest>::digest({0}.as_bytes()))", Str),
    bind!("urlencode", [Text], "form_urlencoded::byte_serialize({0}.as_bytes()).collect::<String>()", Str),
];

pub const STATICS: &[Binding] = &[
    bind!("Carbon::now", [], "crate::clock::now()", Zoned),
    bind!("Str::slug", [Text], "{0}.slug()", Str, STR),
    bind!("Str::upper", [Text], "{0}.to_uppercase()", Str),
    bind!("Str::lower", [Text], "{0}.to_lowercase()", Str),
    bind!("Str::title", [Text], "{0}.title()", Str, STR),
    bind!("Str::headline", [Text], "{0}.headline()", Str, STR),
    bind!("Str::snake", [Text], "{0}.snake()", Str, STR),
    bind!("Str::kebab", [Text], "{0}.kebab()", Str, STR),
    bind!("Str::studly", [Text], "{0}.studly()", Str, STR),
    bind!("Str::camel", [Text], "{0}.camel()", Str, STR),
    bind!("Str::plural", [Text], "{0}.plural()", Str, STR),
    bind!("Str::singular", [Text], "{0}.singular()", Str, STR),
    bind!("Str::ucfirst", [Text], "{0}.upper_first()", Str, STR),
    bind!("Str::limit", [Text, Int], "{0}.limit({1})", Str, STR),
    bind!("Str::random", [Int], "laravel::str::random({0})", Str),
    bind!("Str::uuid", [], "laravel::str::uuid()", Uuid),
    bind!("Str::ulid", [], "laravel::str::ulid()", Ulid),
    bind!("Str::contains", [Text, Text], "{0}.contains({1})", Bool),
    bind!("Str::endsWith", [Text, Text], "{0}.ends_with({1})", Bool),
];

pub const DATE_METHODS: &[Binding] = &[
    bind!("diffForHumans", [], "{r}.for_humans()", Str, DATES),
    bind!("isFuture", [], "{r}.is_future()", Bool, DATES),
    bind!("isPast", [], "{r}.is_past()", Bool, DATES),
    bind!("isToday", [], "{r}.is_today()", Bool, DATES),
    bind!("isTomorrow", [], "{r}.is_tomorrow()", Bool, DATES),
    bind!("isYesterday", [], "{r}.is_yesterday()", Bool, DATES),
    bind!("isWeekend", [], "{r}.is_weekend()", Bool, DATES),
    bind!("isWeekday", [], "{r}.is_weekday()", Bool, DATES),
    bind!("copy", [], "{r}", Receiver),
    bind!("subDay", [], "{r}.minus(1.days())", Receiver, DATES, SPAN),
    bind!("subWeek", [], "{r}.minus(1.weeks())", Receiver, DATES, SPAN),
    bind!("addDay", [], "{r}.plus(1.days())", Receiver, DATES, SPAN),
    bind!("addWeek", [], "{r}.plus(1.weeks())", Receiver, DATES, SPAN),
    bind!("subSeconds", [Int], "{r}.minus({0}.seconds())", Receiver, DATES, SPAN),
    bind!("subMinutes", [Int], "{r}.minus({0}.minutes())", Receiver, DATES, SPAN),
    bind!("subHours", [Int], "{r}.minus({0}.hours())", Receiver, DATES, SPAN),
    bind!("subDays", [Int], "{r}.minus({0}.days())", Receiver, DATES, SPAN),
    bind!("subWeeks", [Int], "{r}.minus({0}.weeks())", Receiver, DATES, SPAN),
    bind!("addSeconds", [Int], "{r}.plus({0}.seconds())", Receiver, DATES, SPAN),
    bind!("addMinutes", [Int], "{r}.plus({0}.minutes())", Receiver, DATES, SPAN),
    bind!("addHours", [Int], "{r}.plus({0}.hours())", Receiver, DATES, SPAN),
    bind!("addDays", [Int], "{r}.plus({0}.days())", Receiver, DATES, SPAN),
    bind!("addWeeks", [Int], "{r}.plus({0}.weeks())", Receiver, DATES, SPAN),
    bind!("diffInSeconds", [Same], "{r}.diff_in_seconds(&{0})", Int, DATES),
    bind!("diffInMinutes", [Same], "{r}.diff_in_minutes(&{0})", Int, DATES),
    bind!("diffInHours", [Same], "{r}.diff_in_hours(&{0})", Int, DATES),
    bind!("diffInDays", [Same], "{r}.diff_in_days(&{0})", Int, DATES),
];

pub const REQUEST: &str = "&laravel::http::Request";

pub const REQUEST_METHODS: &[Binding] = &[
    bind!("ip", [], "{r}.ip()", Ip),
    bind!("userAgent", [], "{r}.header(\"user-agent\")", OptStrRef),
    bind!("header", [Text], "{r}.header({0})", OptStrRef),
    bind!("header", [Text, Text], "{r}.header({0}).unwrap_or({1})", StrRef),
    bind!("has", [Text], "crate::support::request_has({r}, {0})", Bool),
    bind!("input", [Text], "crate::support::request_input({r}, {0})", OptStr),
    bind!("bearerToken", [], "{r}.bearer_token()", OptStrRef),
    bind!("path", [], "{r}.path()", StrRef),
    bind!("url", [], "{r}.url()", Str),
    bind!("fullUrl", [], "{r}.full_url()", Str),
    bind!("host", [], "{r}.host()", Str),
    bind!("isSecure", [], "{r}.is_secure()", Bool),
    bind!("ajax", [], "{r}.ajax()", Bool),
    bind!("wantsJson", [], "{r}.wants_json()", Bool),
];

pub fn config(key: &str) -> Option<(&'static str, Ty)> {
    match key {
        "session.lifetime" => Some(("*laravel::config().session.lifetime", Ty::Duration)),
        "session.encrypt" => Some(("laravel::config().session.encrypt", Ty::Bool)),
        "session.expire_on_close" => Some(("laravel::config().session.expire_on_close", Ty::Bool)),
        _ => None,
    }
}

pub fn date_format(php: &str) -> Option<String> {
    let mut out = String::new();
    for c in php.chars() {
        let directive = match c {
            'd' => "%d",
            'j' => "%-d",
            'D' => "%a",
            'l' => "%A",
            'N' => "%u",
            'm' => "%m",
            'n' => "%-m",
            'M' => "%b",
            'F' => "%B",
            'Y' => "%Y",
            'y' => "%y",
            'H' => "%H",
            'G' => "%-H",
            'h' => "%I",
            'g' => "%-I",
            'i' => "%M",
            's' => "%S",
            'A' => "%p",
            'a' => "%P",
            'e' => "%Q",
            'T' => "%Z",
            'P' => "%:z",
            'O' => "%z",
            'U' => "%s",
            c if c.is_ascii_alphabetic() || c == '\\' => return None,
            '%' => "%%",
            c => {
                out.push(c);
                continue;
            }
        };
        out.push_str(directive);
    }
    Some(out)
}

pub const ELOQUENT_TERMINALS: &[(&str, &str)] = &[
    ("first", "first"),
    ("firstOrFail", "first_or_fail"),
    ("get", "get"),
    ("count", "count"),
    ("exists", "exists"),
    ("doesntExist", "exists"),
    ("delete", "delete"),
];

pub const FRAMEWORK_HOOKS: &[&str] = &[
    "uniqueIds",
    "booted",
    "boot",
    "casts",
    "newEloquentBuilder",
    "newQuery",
    "getRouteKey",
    "getRouteKeyName",
    "resolveRouteBinding",
    "getAttributeModifiers",
    "newCollection",
];

pub const RELATIONS: &[&str] = &[
    "belongsTo",
    "hasMany",
    "hasOne",
    "belongsToMany",
    "morphTo",
    "morphMany",
    "morphOne",
    "morphToMany",
    "morphedByMany",
    "hasManyThrough",
    "hasOneThrough",
];

pub const GENERATED_METHODS: &[&str] = &[
    "query", "find", "find_or_fail", "find_many", "first_where", "all", "create", "update",
    "delete", "delete_quietly", "fresh", "refresh", "insert", "upsert", "increment", "decrement",
    "load", "load_missing", "is", "is_not", "replicate", "save",
];

pub const MODEL_METHODS: &[&str] = &[
    "is", "isNot", "save", "update", "delete", "fresh", "refresh", "load", "replicate", "toArray", "toJson", "getKey",
];
