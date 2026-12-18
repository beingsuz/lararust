use super::{given, int_index, members, public, restore_members, static_method, with};
use crate::class::{ClassDef, MethodFn, insert_class, instantiate};
use crate::fs::{arg, native};
use crate::{Array, Error, Key, MethodInfo, Result, Value};

#[derive(Clone, Default)]
pub struct Items(Vec<Value>);

#[derive(Clone, Default)]
pub struct Cursor {
    array: Value,
    at: i64,
}

fn out_of_bounds() -> Error {
    Error::of("OutOfBoundsException", "Index invalid or out of range")
}

fn type_name(value: &Value) -> String {
    match value {
        Value::Object(o) => o.class().to_owned(),
        other => other.type_name().to_owned(),
    }
}

fn offset(value: &Value) -> Result<i64> {
    int_index(value)
        .ok_or_else(|| Error::type_error(format!("Cannot access offset of type {} on SplFixedArray", type_name(value))))
}

fn slot(this: &Value, index: &Value) -> Result<usize> {
    let at = offset(index)?;
    let size = with::<Items, _>(this, |i| i.0.len());
    if at < 0 || at as usize >= size {
        return Err(out_of_bounds());
    }
    Ok(at as usize)
}

fn size_error(method: &str, size: i64) -> Option<Error> {
    (size < 0).then(|| {
        Error::of(
            "ValueError",
            format!("SplFixedArray::{method}(): Argument #1 ($size) must be greater than or equal to 0"),
        )
    })
}

fn to_array(this: &Value) -> Value {
    Value::from(Array::from_values(with::<Items, _>(this, |i| i.0.clone())))
}

fn fixed_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let size = if args.is_empty() { 0 } else { arg(&args, 0).to_int() };
            if let Some(error) = size_error("__construct", size) {
                return Err(error);
            }
            with::<Items, _>(&ctx.this, |i| i.0 = vec![Value::Null; size as usize]);
            Ok(Value::Null)
        }),
        "__wakeup" => native!(|_c, _a| Ok(Value::Null)),
        "count" | "getsize" => native!(|ctx, _a| Ok(Value::Int(with::<Items, _>(&ctx.this, |i| i.0.len() as i64)))),
        "toarray" | "jsonserialize" => native!(|ctx, _a| Ok(to_array(&ctx.this))),
        "setsize" => native!(|ctx, args| {
            let size = arg(&args, 0).to_int();
            if let Some(error) = size_error("setSize", size) {
                return Err(error);
            }
            with::<Items, _>(&ctx.this, |i| i.0.resize(size as usize, Value::Null));
            Ok(Value::Bool(true))
        }),
        "offsetexists" => native!(|ctx, args| {
            let at = offset(&arg(&args, 0))?;
            Ok(Value::Bool(with::<Items, _>(&ctx.this, |i| {
                at >= 0 && i.0.get(at as usize).is_some_and(|v| !v.is_null())
            })))
        }),
        "offsetget" => native!(|ctx, args| {
            let at = slot(&ctx.this, &arg(&args, 0))?;
            Ok(with::<Items, _>(&ctx.this, |i| i.0[at].clone()))
        }),
        "offsetset" => native!(|ctx, args| {
            if arg(&args, 0).is_null() {
                return Err(Error::of("Error", "[] operator not supported for SplFixedArray"));
            }
            let at = slot(&ctx.this, &arg(&args, 0))?;
            with::<Items, _>(&ctx.this, |i| i.0[at] = arg(&args, 1));
            Ok(Value::Null)
        }),
        "offsetunset" => native!(|ctx, args| {
            let at = slot(&ctx.this, &arg(&args, 0))?;
            with::<Items, _>(&ctx.this, |i| i.0[at] = Value::Null);
            Ok(Value::Null)
        }),
        "getiterator" => native!(|ctx, _a| {
            let iterator = instantiate("InternalIterator", vec![]).await?;
            with::<Cursor, _>(&iterator, |c| *c = Cursor { array: ctx.this.clone(), at: 0 });
            Ok(iterator)
        }),
        "__serialize" => native!(|ctx, _a| {
            let mut out = Array::from_values(with::<Items, _>(&ctx.this, |i| i.0.clone()));
            for (key, value) in members(&ctx.this).iter() {
                out.insert_key(key.clone(), value.clone());
            }
            Ok(Value::from(out))
        }),
        "__unserialize" => native!(|ctx, args| {
            let data = arg(&args, 0);
            let Value::Array(entries) = &data else {
                return Err(Error::type_error(format!(
                    "SplFixedArray::__unserialize(): Argument #1 ($data) must be of type array, {} given",
                    given(&data)
                )));
            };
            let mut values = Vec::new();
            let mut props = Array::new();
            for (key, value) in entries.iter() {
                match key {
                    Key::Int(_) => values.push(value.clone()),
                    Key::Str(_) => props.insert_key(key.clone(), value.clone()),
                }
            }
            with::<Items, _>(&ctx.this, |i| i.0 = values);
            restore_members(&ctx.this, &Value::from(props));
            Ok(Value::Null)
        }),
        _ => return None,
    };
    public("SplFixedArray", func)
}

fn fixed_static(name: &str) -> Option<MethodInfo> {
    match name {
        "fromarray" => static_method("SplFixedArray", native!(|_c, args| {
            let Value::Array(source) = arg(&args, 0) else {
                return Err(Error::type_error(format!(
                    "SplFixedArray::fromArray(): Argument #1 ($array) must be of type array, {} given",
                    given(&arg(&args, 0))
                )));
            };
            let preserve = args.get(1).is_none_or(Value::truthy);
            let mut values: Vec<Value> = Vec::new();
            if preserve {
                for (key, value) in source.iter() {
                    let Key::Int(at) = key else { return Err(invalid_keys()) };
                    if *at < 0 {
                        return Err(invalid_keys());
                    }
                    let at = *at as usize;
                    if at >= values.len() {
                        values.resize(at + 1, Value::Null);
                    }
                    values[at] = value.clone();
                }
            } else {
                values = source.values().cloned().collect();
            }
            let created = instantiate("SplFixedArray", vec![]).await?;
            with::<Items, _>(&created, |i| i.0 = values);
            Ok(created)
        })),
        _ => None,
    }
}

fn invalid_keys() -> Error {
    Error::of("InvalidArgumentException", "array must contain only positive integer keys")
}

fn lookup(name: &str) -> Option<MethodInfo> {
    fixed_static(name).or_else(|| fixed_method(name))
}

fn iterator_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "rewind" => native!(|ctx, _a| {
            with::<Cursor, _>(&ctx.this, |c| c.at = 0);
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| {
            let (array, at) = with::<Cursor, _>(&ctx.this, |c| (c.array.clone(), c.at));
            Ok(Value::Bool(at >= 0 && (at as usize) < with::<Items, _>(&array, |i| i.0.len())))
        }),
        "key" => native!(|ctx, _a| Ok(Value::Int(with::<Cursor, _>(&ctx.this, |c| c.at)))),
        "current" => native!(|ctx, _a| {
            let (array, at) = with::<Cursor, _>(&ctx.this, |c| (c.array.clone(), c.at));
            Ok(with::<Items, _>(&array, |i| usize::try_from(at).ok().and_then(|n| i.0.get(n).cloned())).unwrap_or_default())
        }),
        "next" => native!(|ctx, _a| {
            with::<Cursor, _>(&ctx.this, |c| c.at += 1);
            Ok(Value::Null)
        }),
        _ => return None,
    };
    public("InternalIterator", func)
}

static FIXED: ClassDef = ClassDef {
    interfaces: &["IteratorAggregate", "ArrayAccess", "Countable", "JsonSerializable"],
    methods: lookup,
    ..ClassDef::new("SplFixedArray")
};

static ITERATOR: ClassDef = ClassDef {
    is_final: true,
    interfaces: &["Iterator"],
    methods: iterator_method,
    ..ClassDef::new("InternalIterator")
};

pub fn register() {
    insert_class(&FIXED);
    insert_class(&ITERATOR);
}
