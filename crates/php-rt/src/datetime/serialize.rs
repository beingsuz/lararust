use super::calendar::UNSET;
use super::classes::initialize;
use super::state::{self, ZoneSpec, load, store};
use super::time::{Rel, ZONE_ABBR, ZONE_ID, ZONE_OFFSET};
use super::{format, timezone_class, zone};
use crate::class::{Ctx, put};
use crate::{Array, Error, Key, Result, Value, arg};

const DATE_HIDDEN: &[&str] = &["__ts", "__us", "__f", "__tzt", "__z", "__dst", "__tz"];
const INTERVAL_HIDDEN: &[&str] = &["__wd", "__wb", "__fl", "__st", "__sa", "__hw", "__hs", "__wall"];
const PERIOD_HIDDEN: &[&str] = &["__start_class"];

fn invalid(kind: &str) -> Error {
    Error::of("Error", format!("Invalid serialization data for {kind} object"))
}

fn common_properties(object: &Value, out: &mut Array, hidden: &[&str]) {
    let Some(props) = object.object().and_then(|o| o.to_array()) else { return };
    for (key, value) in props.to_array().iter() {
        if let Key::Str(name) = key
            && hidden.contains(&name.as_ref())
        {
            continue;
        }
        if out.get_key(key).is_none() {
            out.insert_key(key.clone(), value.clone());
        }
    }
}

fn restore_properties(object: &Value, data: &Value, internal: &[&str]) {
    let Some(items) = data.as_array() else { return };
    for (key, value) in items.iter() {
        if let Key::Str(name) = key
            && !internal.contains(&name.as_ref())
            && !DATE_HIDDEN.contains(&name.as_ref())
        {
            put(object, name, value.clone());
        }
    }
}

pub fn date_hash(object: &Value) -> Result<Array> {
    let t = load(object)?;
    let mut out = Array::new();
    out.insert(Value::from("date"), Value::Str(format::format("Y-m-d H:i:s.u", &t, true)));
    out.insert(Value::from("timezone_type"), Value::Int(i64::from(t.zone_type)));
    let name = match t.zone_type {
        ZONE_OFFSET => format::offset_name(t.z),
        ZONE_ABBR => t.abbr.clone().unwrap_or_default(),
        _ => t.tz_name().to_owned(),
    };
    out.insert(Value::from("timezone"), Value::Str(name));
    Ok(out)
}

fn date_from_hash(object: &Value, data: &Value) -> Result<bool> {
    let (Value::Str(date), Value::Int(kind), Value::Str(zone_name)) = (data.prop("date"), data.prop("timezone_type"), data.prop("timezone")) else {
        return Ok(false);
    };
    let t = match kind as u8 {
        ZONE_OFFSET | ZONE_ABBR => initialize(&format!("{date} {zone_name}"), None, None, false)?,
        ZONE_ID => {
            let Some(tz) = zone::find(&zone_name) else { return Ok(false) };
            let spec = ZoneSpec { zone_type: ZONE_ID, tz: Some(tz), abbr: String::new(), offset: 0, dst: 0 };
            initialize(&date, None, Some(spec), false)?
        }
        _ => return Ok(false),
    };
    match t {
        Some(t) => {
            store(object, &t);
            Ok(true)
        }
        None => Ok(false),
    }
}

fn date_kind(ctx: &Ctx) -> &'static str {
    if ctx.class == "DateTimeImmutable" { "DateTimeImmutable" } else { "DateTime" }
}

pub async fn date_serialize(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let mut out = date_hash(&ctx.this)?;
    common_properties(&ctx.this, &mut out, DATE_HIDDEN);
    Ok(Value::from(out))
}

pub async fn date_unserialize(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let data = arg(&args, 0);
    if !date_from_hash(&ctx.this, &data)? {
        return Err(invalid(date_kind(&ctx)));
    }
    restore_properties(&ctx.this, &data, &["date", "timezone_type", "timezone"]);
    Ok(Value::Null)
}

pub async fn date_set_state(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let kind = date_kind(&ctx);
    let def = crate::class::class(kind).ok_or_else(|| invalid(kind))?;
    let object = crate::class::bare(def).await?;
    if !date_from_hash(&object, &arg(&args, 0))? {
        return Err(invalid(kind));
    }
    Ok(object)
}

pub async fn date_wakeup(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let data = ctx.this.object().and_then(|o| o.to_array()).unwrap_or_default();
    if !date_from_hash(&ctx.this, &data)? {
        return Err(invalid(date_kind(&ctx)));
    }
    Ok(Value::Null)
}

fn zone_hash(object: &Value) -> Result<Array> {
    let spec = state::load_zone(object)?;
    let mut out = Array::new();
    out.insert(Value::from("timezone_type"), Value::Int(i64::from(spec.zone_type)));
    out.insert(Value::from("timezone"), Value::Str(spec.name()));
    Ok(out)
}

fn zone_from_hash(object: &Value, data: &Value) -> bool {
    let (Value::Int(kind), Value::Str(name)) = (data.prop("timezone_type"), data.prop("timezone")) else { return false };
    if !(1..=3).contains(&kind) {
        return false;
    }
    match timezone_class::parse_spec(&name) {
        Ok(spec) => {
            state::store_zone(object, &spec);
            true
        }
        Err(_) => false,
    }
}

pub async fn zone_serialize(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let mut out = zone_hash(&ctx.this)?;
    common_properties(&ctx.this, &mut out, DATE_HIDDEN);
    Ok(Value::from(out))
}

pub async fn zone_unserialize(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let data = arg(&args, 0);
    if !zone_from_hash(&ctx.this, &data) {
        return Err(invalid("DateTimeZone"));
    }
    restore_properties(&ctx.this, &data, &["timezone_type", "timezone"]);
    Ok(Value::Null)
}

pub async fn zone_set_state(_: Ctx, args: Vec<Value>) -> Result<Value> {
    let def = crate::class::class("DateTimeZone").ok_or_else(|| invalid("DateTimeZone"))?;
    let object = crate::class::bare(def).await?;
    if !zone_from_hash(&object, &arg(&args, 0)) {
        return Err(invalid("DateTimeZone"));
    }
    Ok(object)
}

fn interval_hash(object: &Value) -> Result<Array> {
    let (rel, _) = state::load_interval(object)?;
    let mut out = Array::new();
    if let Value::Str(text) = object.prop("date_string")
        && object.prop("from_string").truthy()
    {
        out.insert(Value::from("from_string"), Value::Bool(true));
        out.insert(Value::from("date_string"), Value::Str(text));
        return Ok(out);
    }
    for (name, value) in [("y", rel.y), ("m", rel.m), ("d", rel.d), ("h", rel.h), ("i", rel.i), ("s", rel.s)] {
        out.insert(Value::from(name), Value::Int(value));
    }
    out.insert(Value::from("f"), Value::Float(rel.us as f64 / 1_000_000.0));
    out.insert(Value::from("invert"), Value::Int(i64::from(rel.invert)));
    out.insert(Value::from("days"), if rel.days == UNSET { Value::Bool(false) } else { Value::Int(rel.days) });
    out.insert(Value::from("from_string"), Value::Bool(false));
    Ok(out)
}

fn interval_from_hash(object: &Value, data: &Value) -> Result<()> {
    if let Value::Str(text) = data.prop("date_string") {
        let rel = super::classes::relative_from_string(&text).map_err(|_| {
            Error::of("Error", format!("Unknown or bad format ({text}) at position 0 ( ) while unserializing"))
        })?;
        state::store_interval(object, &rel, false, Some(&text));
        return Ok(());
    }
    let int = |name: &str| match data.prop(name) {
        Value::Null => 0,
        v => v.to_int(),
    };
    let days = match data.prop("days") {
        Value::Null | Value::Bool(false) => UNSET,
        v => v.to_int(),
    };
    let rel = Rel {
        y: int("y"),
        m: int("m"),
        d: int("d"),
        h: int("h"),
        i: int("i"),
        s: int("s"),
        us: (data.prop("f").to_float() * 1_000_000.0).round() as i64,
        invert: int("invert") != 0,
        days,
        ..Rel::default()
    };
    let wall = match data.prop("civil_or_wall") {
        Value::Null => false,
        v => v.to_int() == 2,
    };
    state::store_interval(object, &rel, wall, None);
    Ok(())
}

pub async fn interval_serialize(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let mut out = interval_hash(&ctx.this)?;
    if out.get(&Value::from("date_string")).is_some() {
        return Ok(Value::from(out));
    }
    common_properties(&ctx.this, &mut out, INTERVAL_HIDDEN);
    Ok(Value::from(out))
}

pub async fn interval_unserialize(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let data = arg(&args, 0);
    interval_from_hash(&ctx.this, &data)?;
    restore_properties(&ctx.this, &data, &["y", "m", "d", "h", "i", "s", "f", "invert", "days", "from_string", "date_string", "civil_or_wall"]);
    Ok(Value::Null)
}

pub async fn interval_set_state(_: Ctx, args: Vec<Value>) -> Result<Value> {
    let def = crate::class::class("DateInterval").ok_or_else(|| invalid("DateInterval"))?;
    let object = crate::class::bare(def).await?;
    interval_from_hash(&object, &arg(&args, 0))?;
    Ok(object)
}

const PERIOD_KEYS: [&str; 7] = ["start", "current", "end", "interval", "recurrences", "include_start_date", "include_end_date"];

pub async fn period_serialize(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let mut out = Array::new();
    for key in PERIOD_KEYS {
        out.insert(Value::from(key), ctx.this.prop(key));
    }
    common_properties(&ctx.this, &mut out, PERIOD_HIDDEN);
    Ok(Value::from(out))
}

fn is_date_or_null(v: &Value) -> bool {
    v.is_null() || v.object().is_some_and(|o| o.instance_of("DateTimeInterface"))
}

pub async fn period_restore(object: &Value, data: &Value) -> Result<()> {
    let start = data.prop("start");
    let end = data.prop("end");
    let current = data.prop("current");
    let interval = data.prop("interval");
    let valid = is_date_or_null(&start)
        && is_date_or_null(&end)
        && is_date_or_null(&current)
        && (interval.is_null() || interval.object().is_some_and(|o| o.instance_of("DateInterval")))
        && matches!(data.prop("recurrences"), Value::Int(r) if r >= 0)
        && matches!(data.prop("include_start_date"), Value::Bool(_))
        && matches!(data.prop("include_end_date"), Value::Bool(_));
    if !valid {
        return Err(invalid("DatePeriod"));
    }
    let start_class = start.object().map_or_else(|| "DateTime".to_owned(), |o| o.class().to_owned());
    let copy = |v: Value| async move {
        match v {
            Value::Null => Ok(Value::Null),
            v => {
                let class_name = v.object().map(|o| o.class().to_owned()).unwrap_or_default();
                state::new_object(&class_name, &load(&v)?).await
            }
        }
    };
    put(object, "start", copy(start).await?);
    put(object, "current", copy(current).await?);
    put(object, "end", copy(end).await?);
    put(object, "interval", match interval {
        Value::Null => Value::Null,
        v => {
            let (rel, wall) = state::load_interval(&v)?;
            state::new_interval(&rel, wall, None).await?
        }
    });
    for key in ["recurrences", "include_start_date", "include_end_date"] {
        put(object, key, data.prop(key));
    }
    put(object, "__start_class", Value::Str(start_class));
    Ok(())
}

pub async fn period_unserialize(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let data = arg(&args, 0);
    period_restore(&ctx.this, &data).await?;
    restore_properties(&ctx.this, &data, &PERIOD_KEYS);
    Ok(Value::Null)
}

pub async fn period_set_state(_: Ctx, args: Vec<Value>) -> Result<Value> {
    let def = crate::class::class("DatePeriod").ok_or_else(|| invalid("DatePeriod"))?;
    let object = crate::class::bare(def).await?;
    period_restore(&object, &arg(&args, 0)).await?;
    Ok(object)
}
