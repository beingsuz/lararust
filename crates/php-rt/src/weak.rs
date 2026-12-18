use crate::class::{ClassDef, MethodInfo, Visibility, insert_class, put};
use crate::{Array, Ctx, Error, Generator, Result, Value, arg};

fn object_id(value: &Value) -> Option<i64> {
    match value {
        Value::Object(o) => Some(std::sync::Arc::as_ptr(&o.0) as *const () as usize as i64),
        _ => None,
    }
}

fn entries(ctx: &Ctx) -> Array {
    match ctx.this.prop("__entries") {
        Value::Array(items) => (*items).clone(),
        _ => Array::new(),
    }
}

fn store(ctx: &Ctx, items: Array) {
    put(&ctx.this, "__entries", Value::from(items));
}

fn key_of(key: &Value) -> Result<i64> {
    object_id(key).ok_or_else(|| Error::type_error("WeakMap key must be an object"))
}

fn pair_value(pair: &Value) -> Value {
    pair.index(1)
}

fn method(func: crate::class::MethodFn) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class: "WeakMap" })
}

fn weak_map(name: &str) -> Option<MethodInfo> {
    match name {
        "offsetget" => method(|ctx, args| Box::pin(async move {
            let key = arg(&args, 0);
            let id = key_of(&key)?;
            match entries(&ctx).get(&Value::Int(id)) {
                Some(pair) => Ok(pair_value(pair)),
                None => Err(Error::of("Error", format!("Object {}#{} not contained in WeakMap", key.object().map_or("object", |o| o.class()), id))),
            }
        })),
        "offsetset" => method(|ctx, args| Box::pin(async move {
            let key = arg(&args, 0);
            let id = key_of(&key)?;
            let mut items = entries(&ctx);
            items.insert(Value::Int(id), Value::from(vec![key, arg(&args, 1)]));
            store(&ctx, items);
            Ok(Value::Null)
        })),
        "offsetexists" => method(|ctx, args| Box::pin(async move {
            let id = key_of(&arg(&args, 0))?;
            Ok(Value::Bool(entries(&ctx).get(&Value::Int(id)).is_some_and(|pair| !pair_value(pair).is_null())))
        })),
        "offsetunset" => method(|ctx, args| Box::pin(async move {
            let id = key_of(&arg(&args, 0))?;
            let mut items = entries(&ctx);
            items.remove(&Value::Int(id));
            store(&ctx, items);
            Ok(Value::Null)
        })),
        "count" => method(|ctx, _| Box::pin(async move { Ok(Value::Int(entries(&ctx).len() as i64)) })),
        "getiterator" => method(|ctx, _| Box::pin(async move {
            let items = entries(&ctx);
            Ok(Generator::create(move |yielder| async move {
                for (_, pair) in items.iter() {
                    let _ = yielder.yield_value(Some(pair.index(0)), pair.index(1)).await;
                }
                Ok(Value::Null)
            }))
        })),
        _ => None,
    }
}

fn weak_reference(name: &str) -> Option<MethodInfo> {
    let func: crate::class::MethodFn = match name {
        "create" => |_, args| Box::pin(async move {
            let target = arg(&args, 0);
            if object_id(&target).is_none() {
                return Err(Error::type_error(format!(
                    "WeakReference::create(): Argument #1 ($object) must be of type object, {} given",
                    target.type_name()
                )));
            }
            let reference = crate::class::bare(crate::class::class("WeakReference").expect("WeakReference")).await?;
            put(&reference, "__target", target);
            Ok(reference)
        }),
        "get" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__target")) }),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: name == "create", visibility: Visibility::Public, class: "WeakReference" })
}

static WEAK_MAP: ClassDef = ClassDef {
    interfaces: &["ArrayAccess", "Countable", "IteratorAggregate"],
    is_final: true,
    methods: weak_map,
    ..ClassDef::new("WeakMap")
};

static WEAK_REFERENCE: ClassDef = ClassDef { is_final: true, methods: weak_reference, ..ClassDef::new("WeakReference") };

pub fn register() {
    insert_class(&WEAK_MAP);
    insert_class(&WEAK_REFERENCE);
}
