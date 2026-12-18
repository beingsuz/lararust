use super::classes::{date_arg, native};
use super::state::{self, ZoneSpec};
use super::time::{ZONE_ABBR, ZONE_ID, ZONE_OFFSET};
use super::{functions, scan, serialize, zone};
use crate::class::{ClassDef, Ctx, MethodFn, MethodInfo, Visibility, insert_class};
use crate::object::BoxFuture;
use crate::{Array, Error, Result, Value, arg};

pub fn parse_spec(name: &str) -> std::result::Result<ZoneSpec, String> {
    if name.contains('\0') {
        return Err("Timezone must not contain null bytes".into());
    }
    let bad = || format!("Unknown or bad timezone ({name})");
    let Some((t, complete)) = scan::parse_zone_name(name) else { return Err(bad()) };
    if t.z >= 100 * 3600 || t.z <= -100 * 3600 {
        return Err(format!("Timezone offset is out of range ({name})"));
    }
    if !complete {
        return Err(bad());
    }
    let spec = match t.zone_type {
        ZONE_ID => ZoneSpec { zone_type: ZONE_ID, tz: t.tz.clone(), abbr: String::new(), offset: 0, dst: 0 },
        ZONE_ABBR => ZoneSpec {
            zone_type: ZONE_ABBR,
            tz: None,
            abbr: t.abbr.clone().unwrap_or_default(),
            offset: t.z,
            dst: t.dst,
        },
        _ => ZoneSpec { zone_type: ZONE_OFFSET, tz: None, abbr: String::new(), offset: t.z, dst: 0 },
    };
    Ok(spec)
}

async fn construct(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let name = arg(&args, 0).to_php_string();
    let spec = parse_spec(&name)
        .map_err(|msg| Error::of("DateInvalidTimeZoneException", format!("DateTimeZone::__construct(): {msg}")))?;
    state::store_zone(&ctx.this, &spec);
    Ok(Value::Null)
}

async fn get_name(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Str(state::load_zone(&ctx.this)?.name()))
}

async fn get_offset(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let spec = state::load_zone(&ctx.this)?;
    let t = date_arg("DateTimeZone::getOffset", &args, 0, "datetime")?;
    Ok(Value::Int(match spec.zone_type {
        ZONE_ID => spec.tz.as_ref().map_or(0, |tz| zone::offset_info(tz, t.sse).offset),
        ZONE_ABBR => spec.offset + spec.dst * 3600,
        _ => spec.offset,
    }))
}

fn transition(ts: i64, offset: i64, is_dst: bool, abbr: &str) -> Value {
    let mut a = Array::new();
    a.insert(Value::from("ts"), Value::Int(ts));
    a.insert(Value::from("time"), Value::Str(functions::format_timestamp(r"x-m-d\TH:i:sP", ts, false)));
    a.insert(Value::from("offset"), Value::Int(offset));
    a.insert(Value::from("isdst"), Value::Bool(is_dst));
    a.insert(Value::from("abbr"), Value::from(abbr));
    Value::from(a)
}

async fn get_transitions(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let spec = state::load_zone(&ctx.this)?;
    let Some(tz) = spec.tz.filter(|_| spec.zone_type == ZONE_ID) else { return Ok(Value::Bool(false)) };
    let begin = if args.is_empty() { i64::MIN } else { arg(&args, 0).to_int() };
    let end = if args.len() > 1 { arg(&args, 1).to_int() } else { i64::from(i32::MAX) };
    let mut out = Vec::new();
    let start = if begin == i64::MIN { -(1i64 << 59) } else { begin };
    let first = zone::offset_info(&tz, start);
    out.push(transition(begin, first.offset, first.is_dst, &first.abbr));
    for (ts, info) in zone::transitions(&tz, start, end) {
        out.push(transition(ts, info.offset, info.is_dst, &info.abbr));
    }
    Ok(Value::from(out))
}

async fn get_location(_: Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Bool(false))
}

const GROUPS: [(&str, i64); 10] = [
    ("Africa/", 1),
    ("America/", 2),
    ("Antarctica/", 4),
    ("Arctic/", 8),
    ("Asia/", 16),
    ("Atlantic/", 32),
    ("Australia/", 64),
    ("Europe/", 128),
    ("Indian/", 256),
    ("Pacific/", 512),
];

pub fn identifiers_in(group: i64) -> Vec<String> {
    zone::identifiers()
        .into_iter()
        .filter(|name| super::canonical_zones::CANONICAL.binary_search(&name.as_str()).is_ok())
        .filter(|name| {
            if name == "UTC" {
                return group & 1024 != 0;
            }
            GROUPS.iter().any(|(prefix, bit)| name.starts_with(prefix) && group & bit != 0)
        })
        .collect()
}

async fn list_identifiers(_: Ctx, args: Vec<Value>) -> Result<Value> {
    let group = if args.is_empty() { 2047 } else { arg(&args, 0).to_int() };
    Ok(Value::from(identifiers_in(group).into_iter().map(Value::Str).collect::<Vec<_>>()))
}

fn zone_constant(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move {
        let value = match name.as_str() {
            "AFRICA" => 1,
            "AMERICA" => 2,
            "ANTARCTICA" => 4,
            "ARCTIC" => 8,
            "ASIA" => 16,
            "ATLANTIC" => 32,
            "AUSTRALIA" => 64,
            "EUROPE" => 128,
            "INDIAN" => 256,
            "PACIFIC" => 512,
            "UTC" => 1024,
            "ALL" => 2047,
            "ALL_WITH_BC" => 4095,
            "PER_COUNTRY" => 4096,
            _ => return Ok(None),
        };
        Ok(Some(Value::Int(value)))
    })
}

fn zone_methods(name: &str) -> Option<MethodInfo> {
    let (func, is_static): (MethodFn, bool) = match name {
        "__construct" => (native!(construct), false),
        "getname" => (native!(get_name), false),
        "getoffset" => (native!(get_offset), false),
        "gettransitions" => (native!(get_transitions), false),
        "getlocation" => (native!(get_location), false),
        "listidentifiers" => (native!(list_identifiers), true),
        "__serialize" => (native!(serialize::zone_serialize), false),
        "__unserialize" => (native!(serialize::zone_unserialize), false),
        "__set_state" => (native!(serialize::zone_set_state), true),
        _ => return None,
    };
    Some(MethodInfo { func, is_static, visibility: Visibility::Public, class: "DateTimeZone" })
}

static DATE_TIME_ZONE: ClassDef =
    ClassDef { methods: zone_methods, constants: zone_constant, ..ClassDef::new("DateTimeZone") };

pub fn register() {
    insert_class(&DATE_TIME_ZONE);
}
