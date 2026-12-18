use super::classes::{date_arg, native};
use super::serialize;
use super::state::{self, load, load_interval};
use super::time::{Rel, Time};
use crate::class::{ClassDef, Ctx, MethodFn, MethodInfo, Visibility, insert_class, put};
use crate::object::BoxFuture;
use crate::{Error, Result, Value, arg};

const MAX_RECURRENCES: i64 = i32::MAX as i64 - 8;
const SIGNATURE: &str = "DatePeriod::__construct() accepts (DateTimeInterface, DateInterval, int [, int]), or (DateTimeInterface, DateInterval, DateTime [, int]), or (string [, int]) as arguments";

fn is_date(v: &Value) -> bool {
    v.object().is_some_and(|o| o.instance_of("DateTimeInterface"))
}

fn is_interval(v: &Value) -> bool {
    v.object().is_some_and(|o| o.instance_of("DateInterval"))
}

fn base_class(class_name: &str) -> &'static str {
    if crate::class::is_a(class_name, "DateTimeImmutable") { "DateTimeImmutable" } else { "DateTime" }
}

async fn construct(ctx: Ctx, args: Vec<Value>) -> Result<Value> {
    let (start, interval, third) = (arg(&args, 0), arg(&args, 1), arg(&args, 2));
    if !is_date(&start) || !is_interval(&interval) || !(matches!(third, Value::Int(_)) || is_date(&third)) {
        return Err(Error::type_error(SIGNATURE));
    }
    let options = arg(&args, 3).to_int();
    let start_time = load(&start)?;
    let (rel, _) = load_interval(&interval)?;
    let end = if is_date(&third) { Some(date_arg("DatePeriod::__construct", &args, 2, "end")?) } else { None };
    let mut recurrences = if end.is_some() { 0 } else { third.to_int() };
    if end.is_none() && !(1..=MAX_RECURRENCES).contains(&recurrences) {
        return Err(Error::of(
            "DateMalformedPeriodStringException",
            format!("DatePeriod::__construct(): Recurrence count must be greater or equal to 1 and lower than {}", MAX_RECURRENCES + 1),
        ));
    }
    let include_start = options & 1 == 0;
    let include_end = options & 2 != 0;
    recurrences += i64::from(include_start) + i64::from(include_end);
    let start_class = start.object().map(|o| o.class().to_owned()).unwrap_or_else(|| "DateTime".into());
    put(&ctx.this, "start", state::new_object(&start_class, &start_time).await?);
    put(&ctx.this, "current", Value::Null);
    put(&ctx.this, "end", match &end {
        Some(t) => state::new_object(&start_class, t).await?,
        None => Value::Null,
    });
    put(&ctx.this, "interval", state::new_interval(&rel, false, None).await?);
    put(&ctx.this, "recurrences", Value::Int(recurrences));
    put(&ctx.this, "include_start_date", Value::Bool(include_start));
    put(&ctx.this, "include_end_date", Value::Bool(include_end));
    put(&ctx.this, "__start_class", Value::Str(start_class));
    Ok(Value::Null)
}

fn advance(t: &mut Time, rel: &Rel) {
    t.have_relative = true;
    t.relative = rel.clone();
    t.update_ts(None);
    t.update_from_sse();
}

fn require_init(ctx: &Ctx) -> Result<()> {
    if ctx.this.prop("__start_class").is_null() {
        let class_name = ctx.this.object().map_or_else(|| "DatePeriod".to_owned(), |o| o.class().to_owned());
        return Err(state::uninitialized(&class_name));
    }
    Ok(())
}

async fn dates(ctx: &Ctx) -> Result<Vec<Value>> {
    require_init(ctx)?;
    let start = load(&ctx.this.prop("start"))?;
    let end = match ctx.this.prop("end") {
        Value::Null => None,
        v => Some(load(&v)?),
    };
    let (rel, _) = load_interval(&ctx.this.prop("interval"))?;
    let recurrences = ctx.this.prop("recurrences").to_int();
    let include_end = ctx.this.prop("include_end_date").truthy();
    let class_name = base_class(&ctx.this.prop("__start_class").to_php_string());
    let mut current = start.clone();
    if !ctx.this.prop("include_start_date").truthy() {
        advance(&mut current, &rel);
    }
    let mut out = Vec::new();
    let mut index = 0i64;
    loop {
        let valid = match &end {
            Some(end) if current.sse == end.sse => {
                if include_end { current.us <= end.us } else { current.us < end.us }
            }
            Some(end) => current.sse < end.sse,
            None => index < recurrences,
        };
        if !valid || out.len() >= 1_000_000 {
            break;
        }
        out.push(state::new_object(class_name, &current).await?);
        advance(&mut current, &rel);
        index += 1;
    }
    Ok(out)
}

async fn get_iterator(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    let items = dates(&ctx).await?;
    crate::class::instantiate("ArrayIterator", vec![Value::from(items)]).await
}

async fn copy_date(ctx: &Ctx, prop: &str) -> Result<Value> {
    require_init(ctx)?;
    match ctx.this.prop(prop) {
        Value::Null => Ok(Value::Null),
        v => {
            let t = load(&v)?;
            state::new_object(&ctx.this.prop("__start_class").to_php_string(), &t).await
        }
    }
}

async fn get_start_date(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    copy_date(&ctx, "start").await
}

async fn get_end_date(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    copy_date(&ctx, "end").await
}

async fn get_date_interval(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    require_init(&ctx)?;
    let (rel, wall) = load_interval(&ctx.this.prop("interval"))?;
    state::new_interval(&rel, wall, None).await
}

async fn get_recurrences(ctx: Ctx, _: Vec<Value>) -> Result<Value> {
    require_init(&ctx)?;
    let extra = i64::from(ctx.this.prop("include_start_date").truthy()) + i64::from(ctx.this.prop("include_end_date").truthy());
    let value = ctx.this.prop("recurrences").to_int() - extra;
    Ok(if value == 0 { Value::Null } else { Value::Int(value) })
}

fn period_constant(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move {
        Ok(match name.as_str() {
            "EXCLUDE_START_DATE" => Some(Value::Int(1)),
            "INCLUDE_END_DATE" => Some(Value::Int(2)),
            _ => None,
        })
    })
}

fn period_methods(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "__construct" => native!(construct),
        "getiterator" => native!(get_iterator),
        "getstartdate" => native!(get_start_date),
        "getenddate" => native!(get_end_date),
        "getdateinterval" => native!(get_date_interval),
        "getrecurrences" => native!(get_recurrences),
        "__serialize" => native!(serialize::period_serialize),
        "__unserialize" => native!(serialize::period_unserialize),
        "__set_state" => native!(serialize::period_set_state),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: name == "__set_state", visibility: Visibility::Public, class: "DatePeriod" })
}

static DATE_PERIOD: ClassDef = ClassDef {
    interfaces: &["IteratorAggregate"],
    methods: period_methods,
    constants: period_constant,
    ..ClassDef::new("DatePeriod")
};

pub fn register() {
    insert_class(&DATE_PERIOD);
}
