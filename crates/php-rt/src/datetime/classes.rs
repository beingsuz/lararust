use super::calendar::{UNSET, daynr_from_weeknr};
use super::scan::Errors;
use super::state::{self, ZoneSpec, load, store};
use super::time::{Rel, Time, ZONE_ABBR, ZONE_ID, ZONE_OFFSET};
use super::{default_tz, format, from_format, interval, last_errors, scan, serialize, set_last_errors};
use crate::class::{ClassDef, Ctx, MethodFn, MethodInfo, Visibility, insert_class};
use crate::object::BoxFuture;
use crate::{Array, Error, Result, Value, arg};

macro_rules! native {
    ($f:path) => {
        (|ctx: Ctx, args: Vec<Value>| -> BoxFuture<'static, Result<Value>> { Box::pin($f(ctx, args)) }) as MethodFn
    };
}

pub(super) use native;

pub fn given(value: &Value) -> String {
    match value {
        Value::Object(o) => o.class().to_owned(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        other => other.type_name().into(),
    }
}

pub fn zone_arg(method: &str, args: &[Value], index: usize, name: &str) -> Result<Option<ZoneSpec>> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(v @ Value::Object(o)) if o.instance_of("DateTimeZone") => state::load_zone(v).map(Some),
        Some(other) => Err(Error::type_error(format!(
            "{method}(): Argument #{} (${name}) must be of type ?DateTimeZone, {} given",
            index + 1,
            given(other)
        ))),
    }
}

pub fn date_arg(method: &str, args: &[Value], index: usize, name: &str) -> Result<Time> {
    match args.get(index) {
        Some(v @ Value::Object(o)) if o.instance_of("DateTimeInterface") => load(v),
        other => Err(Error::type_error(format!(
            "{method}(): Argument #{} (${name}) must be of type DateTimeInterface, {} given",
            index + 1,
            other.map_or_else(|| "null".to_owned(), given)
        ))),
    }
}

fn first_error(errors: &Errors) -> Option<(usize, char, String)> {
    errors.first_error().map(|(pos, c, msg)| (*pos, if *c == 0 { ' ' } else { *c as char }, msg.clone()))
}

pub fn now_in(zone: &Option<ZoneSpec>, fallback: Option<&super::zone::Tz>) -> Time {
    let mut now = Time::default();
    match zone {
        Some(spec) if spec.zone_type == ZONE_OFFSET => {
            now.zone_type = ZONE_OFFSET;
            now.z = spec.offset;
        }
        Some(spec) if spec.zone_type == ZONE_ABBR => {
            now.zone_type = ZONE_ABBR;
            now.z = spec.offset;
            now.dst = spec.dst;
            now.abbr = Some(spec.abbr.clone());
        }
        Some(spec) => {
            now.zone_type = ZONE_ID;
            now.tz = spec.tz.clone();
        }
        None => {
            now.zone_type = ZONE_ID;
            now.tz = Some(fallback.cloned().unwrap_or_else(default_tz));
        }
    }
    let (sec, usec) = crate::clock::now();
    now.unixtime_to_local(sec);
    now.us = i64::from(usec);
    now
}

pub fn initialize(time_str: &str, format: Option<&str>, zone: Option<ZoneSpec>, ctor: bool) -> Result<Option<Time>> {
    let time_str = if format.is_none() && time_str.is_empty() { "now" } else { time_str };
    let (mut t, errors) = match format {
        Some(f) => from_format::parse_from_format(f, time_str),
        None => scan::strtotime(time_str),
    };
    let failure = first_error(&errors);
    set_last_errors(Some(errors));
    if let Some((pos, c, msg)) = failure {
        if ctor {
            return Err(Error::of(
                "DateMalformedStringException",
                format!("Failed to parse time string ({time_str}) at position {pos} ({c}): {msg}"),
            ));
        }
        return Ok(None);
    }
    let tzi = match &zone {
        Some(spec) if spec.zone_type == ZONE_ID => spec.tz.clone(),
        Some(_) => None,
        None => Some(t.tz.clone().unwrap_or_else(default_tz)),
    };
    let now = now_in(&zone, tzi.as_ref());
    if format.is_none() && time_str == "now" {
        return Ok(Some(now));
    }
    t.fill_holes(&now, format.is_some());
    t.update_ts(tzi.as_ref());
    t.update_from_sse();
    t.have_relative = false;
    Ok(Some(t))
}

fn is_immutable(value: &Value) -> bool {
    value.object().is_some_and(|o| o.instance_of("DateTimeImmutable"))
}

async fn target(ctx: &Ctx) -> Result<Value> {
    if is_immutable(&ctx.this) { ctx.this.clone_value().await } else { Ok(ctx.this.clone()) }
}

async fn mutate(ctx: &Ctx, f: impl FnOnce(&mut Time) -> Result<()>) -> Result<Value> {
    let mut t = load(&ctx.this)?;
    f(&mut t)?;
    let out = target(ctx).await?;
    store(&out, &t);
    Ok(out)
}

fn method_name(ctx: &Ctx, name: &str) -> String {
    format!("{}::{name}", ctx.class)
}

async fn construct(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let zone = zone_arg(&method_name(&ctx, "__construct"), &args, 1, "timezone")?;
    let text = if args.is_empty() { "now".to_owned() } else { arg(&args, 0).to_php_string() };
    if let Some(t) = initialize(&text, None, zone, true)? {
        store(&ctx.this, &t);
    }
    Ok(Value::Null)
}

async fn format_method(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let t = load(&ctx.this)?;
    Ok(Value::Str(format::format(&arg(&args, 0).to_php_string(), &t, t.is_localtime)))
}

pub fn modify_time(t: &mut Time, text: &str) -> std::result::Result<(), (usize, char, String)> {
    let (tmp, errors) = scan::strtotime(text);
    let failure = first_error(&errors);
    set_last_errors(Some(errors));
    if let Some(f) = failure {
        return Err(f);
    }
    t.relative = tmp.relative.clone();
    t.have_relative = tmp.have_relative;
    if tmp.y != UNSET {
        t.y = tmp.y;
    }
    if tmp.m != UNSET {
        t.m = tmp.m;
    }
    if tmp.d != UNSET {
        t.d = tmp.d;
    }
    if tmp.h != UNSET {
        t.h = tmp.h;
        if tmp.i != UNSET {
            t.i = tmp.i;
            t.s = if tmp.s != UNSET { tmp.s } else { 0 };
        } else {
            t.i = 0;
            t.s = 0;
        }
    }
    if tmp.us != UNSET {
        t.us = tmp.us;
    }
    if tmp.y == 1970
        && tmp.m == 1
        && tmp.d == 1
        && tmp.h == 0
        && tmp.i == 0
        && tmp.s == 0
        && tmp.us == 0
        && tmp.have_zone != 0
        && tmp.zone_type == ZONE_OFFSET
        && tmp.z == 0
        && tmp.dst == 0
    {
        t.set_timezone_from_offset(0);
    }
    t.update_ts(None);
    t.update_from_sse();
    t.have_relative = false;
    t.relative = Rel::default();
    Ok(())
}

async fn modify(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let text = arg(&args, 0).to_php_string();
    let prefix = method_name(&ctx, "modify");
    mutate(&ctx, |t| {
        modify_time(t, &text).map_err(|(pos, c, msg)| {
            Error::of(
                "DateMalformedStringException",
                format!("{prefix}(): Failed to parse time string ({text}) at position {pos} ({c}): {msg}"),
            )
        })
    })
    .await
}

fn interval_arg(method: &str, args: &[Value]) -> Result<(Rel, bool)> {
    match args.first() {
        Some(v @ Value::Object(o)) if o.instance_of("DateInterval") => state::load_interval(v),
        other => Err(Error::type_error(format!(
            "{method}(): Argument #1 ($interval) must be of type DateInterval, {} given",
            other.map_or_else(|| "null".to_owned(), given)
        ))),
    }
}

async fn add(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (rel, wall) = interval_arg(&method_name(&ctx, "add"), &args)?;
    mutate(&ctx, |t| {
        *t = if wall { interval::add_wall(t, &rel) } else { interval::add(t, &rel) };
        Ok(())
    })
    .await
}

async fn sub(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let name = method_name(&ctx, "sub");
    let (rel, wall) = interval_arg(&name, &args)?;
    if rel.have_weekday_relative || rel.have_special_relative {
        return Err(Error::of(
            "DateInvalidOperationException",
            format!("{name}(): Only non-special relative time specifications are supported for subtraction"),
        ));
    }
    mutate(&ctx, |t| {
        *t = if wall { interval::sub_wall(t, &rel) } else { interval::sub(t, &rel) };
        Ok(())
    })
    .await
}

async fn get_timestamp(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Int(load(&ctx.this)?.sse))
}

async fn set_timestamp(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let ts = arg(&args, 0).to_int();
    mutate(&ctx, |t| {
        t.unixtime_to_local(ts);
        t.update_ts(None);
        t.us = 0;
        Ok(())
    })
    .await
}

async fn get_microsecond(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Int(load(&ctx.this)?.us))
}

async fn set_microsecond(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let us = arg(&args, 0).to_int();
    if !(0..=999_999).contains(&us) {
        return Err(Error::of(
            "DateRangeError",
            format!("{}(): Argument #1 ($microsecond) must be between 0 and 999999, {us} given", method_name(&ctx, "setMicrosecond")),
        ));
    }
    mutate(&ctx, |t| {
        t.us = us;
        Ok(())
    })
    .await
}

async fn get_timezone(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let t = load(&ctx.this)?;
    if !t.is_localtime {
        return Ok(Value::Bool(false));
    }
    state::new_zone(&ZoneSpec::of_time(&t)).await
}

async fn set_timezone(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let spec = match args.first() {
        Some(v @ Value::Object(o)) if o.instance_of("DateTimeZone") => state::load_zone(v)?,
        other => {
            return Err(Error::type_error(format!(
                "{}(): Argument #1 ($timezone) must be of type DateTimeZone, {} given",
                method_name(&ctx, "setTimezone"),
                other.map_or_else(|| "null".to_owned(), given)
            )));
        }
    };
    mutate(&ctx, |t| {
        state::apply_zone(t, &spec);
        let sse = t.sse;
        t.unixtime_to_local(sse);
        Ok(())
    })
    .await
}

async fn get_offset(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let t = load(&ctx.this)?;
    Ok(Value::Int(if t.is_localtime { t.current_offset() } else { 0 }))
}

async fn set_time(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (h, i, s, us) = (arg(&args, 0).to_int(), arg(&args, 1).to_int(), arg(&args, 2).to_int(), arg(&args, 3).to_int());
    mutate(&ctx, |t| {
        t.h = h;
        t.i = i;
        t.s = s;
        t.us = us;
        t.update_ts(None);
        t.update_from_sse();
        Ok(())
    })
    .await
}

async fn set_date(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (y, m, d) = (arg(&args, 0).to_int(), arg(&args, 1).to_int(), arg(&args, 2).to_int());
    mutate(&ctx, |t| {
        t.y = y;
        t.m = m;
        t.d = d;
        t.update_ts(None);
        Ok(())
    })
    .await
}

async fn set_iso_date(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (y, w) = (arg(&args, 0).to_int(), arg(&args, 1).to_int());
    let d = if args.len() > 2 { arg(&args, 2).to_int() } else { 1 };
    mutate(&ctx, |t| {
        t.y = y;
        t.m = 1;
        t.d = 1;
        t.relative = Rel::default();
        t.relative.d = daynr_from_weeknr(y, w, d);
        t.have_relative = true;
        t.update_ts(None);
        Ok(())
    })
    .await
}

async fn diff(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let one = load(&ctx.this)?;
    let two = date_arg(&method_name(&ctx, "diff"), &args, 0, "targetObject")?;
    let mut rel = interval::diff(&one, &two);
    if arg(&args, 1).truthy() {
        rel.invert = false;
    }
    state::new_interval(&rel, false, None).await
}

fn static_target(ctx: &Ctx) -> String {
    ctx.static_class.to_string()
}

async fn create_from_format(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let zone = zone_arg(&method_name(&ctx, "createFromFormat"), &args, 2, "timezone")?;
    let format = arg(&args, 0).to_php_string();
    let text = arg(&args, 1).to_php_string();
    match initialize(&text, Some(&format), zone, false)? {
        Some(t) => state::new_object(&static_target(&ctx), &t).await,
        None => Ok(Value::Bool(false)),
    }
}

async fn create_from_interface(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let t = date_arg(&method_name(&ctx, "createFromInterface"), &args, 0, "object")?;
    state::new_object(&static_target(&ctx), &t).await
}

async fn create_from_timestamp(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let value = arg(&args, 0);
    let (mut sec, mut usec) = match value {
        Value::Float(f) => {
            if !f.is_finite() || f.trunc() < i64::MIN as f64 || f.trunc() >= i64::MAX as f64 {
                return Err(Error::of(
                    "DateRangeError",
                    format!(
                        "{}(): Argument #1 ($timestamp) must be a finite number between {} and {}.999999, {} given",
                        method_name(&ctx, "createFromTimestamp"),
                        i64::MIN,
                        i64::MAX,
                        crate::builtins::shortest_float(f)
                    ),
                ));
            }
            (f.trunc() as i64, ((f % 1.0) * 1_000_000.0).round() as i64)
        }
        other => (other.to_int(), 0),
    };
    if usec.abs() == 1_000_000 {
        sec += usec.signum();
        usec = 0;
    }
    if usec < 0 {
        sec -= 1;
        usec += 1_000_000;
    }
    let mut t = Time::default();
    t.unixtime_to_gmt(sec);
    t.set_timezone_from_offset(0);
    t.unixtime_to_local(sec);
    t.is_localtime = true;
    t.us = usec;
    state::new_object(&static_target(&ctx), &t).await
}

fn errors_array(errors: &Errors) -> Value {
    let list = |items: &Vec<(usize, u8, String)>| {
        let mut a = Array::new();
        for (pos, _, msg) in items {
            a.insert(Value::Int(*pos as i64), Value::from(msg.as_str()));
        }
        Value::from(a)
    };
    let mut out = Array::new();
    out.insert(Value::from("warning_count"), Value::Int(errors.warnings.len() as i64));
    out.insert(Value::from("warnings"), list(&errors.warnings));
    out.insert(Value::from("error_count"), Value::Int(errors.errors.len() as i64));
    out.insert(Value::from("errors"), list(&errors.errors));
    Value::from(out)
}

async fn get_last_errors(_: Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(last_errors().map_or(Value::Bool(false), |e| errors_array(&e)))
}

fn date_methods(name: &str, class: &'static str) -> Option<MethodInfo> {
    let mutable = class == "DateTime";
    let (func, is_static) = match name {
        "__construct" => (native!(construct), false),
        "format" => (native!(format_method), false),
        "modify" => (native!(modify), false),
        "add" => (native!(add), false),
        "sub" => (native!(sub), false),
        "gettimestamp" => (native!(get_timestamp), false),
        "settimestamp" => (native!(set_timestamp), false),
        "getmicrosecond" => (native!(get_microsecond), false),
        "setmicrosecond" => (native!(set_microsecond), false),
        "gettimezone" => (native!(get_timezone), false),
        "settimezone" => (native!(set_timezone), false),
        "getoffset" => (native!(get_offset), false),
        "settime" => (native!(set_time), false),
        "setdate" => (native!(set_date), false),
        "setisodate" => (native!(set_iso_date), false),
        "diff" => (native!(diff), false),
        "createfromformat" => (native!(create_from_format), true),
        "createfrominterface" => (native!(create_from_interface), true),
        "createfromimmutable" if mutable => (native!(create_from_interface), true),
        "createfrommutable" if !mutable => (native!(create_from_interface), true),
        "createfromtimestamp" => (native!(create_from_timestamp), true),
        "getlasterrors" => (native!(get_last_errors), true),
        "__serialize" => (native!(serialize::date_serialize), false),
        "__unserialize" => (native!(serialize::date_unserialize), false),
        "__wakeup" => (native!(serialize::date_wakeup), false),
        "__set_state" => (native!(serialize::date_set_state), true),
        _ => return None,
    };
    Some(MethodInfo { func, is_static, visibility: Visibility::Public, class })
}

fn datetime_methods(name: &str) -> Option<MethodInfo> {
    date_methods(name, "DateTime")
}

fn immutable_methods(name: &str) -> Option<MethodInfo> {
    date_methods(name, "DateTimeImmutable")
}

fn interface_constant(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move {
        let value = match name.as_str() {
            "ATOM" | "RFC3339" | "W3C" => r"Y-m-d\TH:i:sP",
            "COOKIE" => "l, d-M-Y H:i:s T",
            "ISO8601" => r"Y-m-d\TH:i:sO",
            "ISO8601_EXPANDED" => r"X-m-d\TH:i:sP",
            "RFC822" | "RFC1036" => "D, d M y H:i:s O",
            "RFC850" => "l, d-M-y H:i:s T",
            "RFC1123" | "RFC2822" | "RSS" => "D, d M Y H:i:s O",
            "RFC7231" => r"D, d M Y H:i:s \G\M\T",
            "RFC3339_EXTENDED" => r"Y-m-d\TH:i:s.vP",
            _ => return Ok(None),
        };
        Ok(Some(Value::from(value)))
    })
}

static DATE_TIME_INTERFACE: ClassDef =
    ClassDef { is_interface: true, constants: interface_constant, ..ClassDef::new("DateTimeInterface") };

static DATE_TIME: ClassDef =
    ClassDef { interfaces: &["DateTimeInterface"], methods: datetime_methods, ..ClassDef::new("DateTime") };

static DATE_TIME_IMMUTABLE: ClassDef =
    ClassDef { interfaces: &["DateTimeInterface"], methods: immutable_methods, ..ClassDef::new("DateTimeImmutable") };

async fn interval_construct(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let spec = arg(&args, 0).to_php_string();
    match interval::parse_iso(&spec) {
        Ok(rel) => {
            state::store_interval(&ctx.this, &rel, true, None);
            Ok(Value::Null)
        }
        Err(true) => Err(Error::of("DateMalformedIntervalStringException", format!("Unknown or bad format ({spec})"))),
        Err(false) => Err(Error::of("DateMalformedIntervalStringException", format!("Failed to parse interval ({spec})"))),
    }
}

async fn interval_format(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (rel, _) = state::load_interval(&ctx.this)?;
    Ok(Value::Str(format::interval_format(&arg(&args, 0).to_php_string(), &rel)))
}

pub fn relative_from_string(text: &str) -> Result<Rel> {
    let (t, errors) = scan::strtotime(text);
    if let Some((pos, c, msg)) = first_error(&errors) {
        return Err(Error::of(
            "DateMalformedIntervalStringException",
            format!("Unknown or bad format ({text}) at position {pos} ({c}): {msg}"),
        ));
    }
    if t.have_date != 0 || t.have_time != 0 || t.have_zone != 0 {
        return Err(Error::of("DateMalformedIntervalStringException", format!("String '{text}' contains non-relative elements")));
    }
    Ok(t.relative)
}

async fn interval_from_string(_: Ctx, args: Vec<Value>) -> Result<Value> {
    let text = arg(&args, 0).to_php_string();
    let rel = relative_from_string(&text)?;
    state::new_interval(&rel, false, Some(&text)).await
}

fn interval_methods(name: &str) -> Option<MethodInfo> {
    let (func, is_static) = match name {
        "__construct" => (native!(interval_construct), false),
        "format" => (native!(interval_format), false),
        "createfromdatestring" => (native!(interval_from_string), true),
        "__serialize" => (native!(serialize::interval_serialize), false),
        "__unserialize" => (native!(serialize::interval_unserialize), false),
        "__set_state" => (native!(serialize::interval_set_state), true),
        _ => return None,
    };
    Some(MethodInfo { func, is_static, visibility: Visibility::Public, class: "DateInterval" })
}

static DATE_INTERVAL: ClassDef = ClassDef { methods: interval_methods, ..ClassDef::new("DateInterval") };

macro_rules! exception {
    ($ident:ident, $name:literal, $parent:literal) => {
        static $ident: ClassDef = ClassDef { parent: Some($parent), ..ClassDef::new($name) };
    };
}

exception!(DATE_ERROR, "DateError", "Error");
exception!(DATE_OBJECT_ERROR, "DateObjectError", "DateError");
exception!(DATE_RANGE_ERROR, "DateRangeError", "DateError");
exception!(DATE_EXCEPTION, "DateException", "Exception");
exception!(DATE_INVALID_TIMEZONE, "DateInvalidTimeZoneException", "DateException");
exception!(DATE_INVALID_OPERATION, "DateInvalidOperationException", "DateException");
exception!(DATE_MALFORMED_STRING, "DateMalformedStringException", "DateException");
exception!(DATE_MALFORMED_INTERVAL, "DateMalformedIntervalStringException", "DateException");
exception!(DATE_MALFORMED_PERIOD, "DateMalformedPeriodStringException", "DateException");

pub fn register() {
    for def in [
        &DATE_TIME_INTERFACE,
        &DATE_TIME,
        &DATE_TIME_IMMUTABLE,
        &DATE_INTERVAL,
        &DATE_ERROR,
        &DATE_OBJECT_ERROR,
        &DATE_RANGE_ERROR,
        &DATE_EXCEPTION,
        &DATE_INVALID_TIMEZONE,
        &DATE_INVALID_OPERATION,
        &DATE_MALFORMED_STRING,
        &DATE_MALFORMED_INTERVAL,
        &DATE_MALFORMED_PERIOD,
    ] {
        insert_class(def);
    }
}
