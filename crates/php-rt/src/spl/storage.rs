use std::collections::HashMap;

use super::{given, is_native_method, members, public, restore_members, runtime, with};
use crate::class::{ClassDef, MethodFn, insert_class};
use crate::fs::{arg, native};
use crate::{Array, Error, MethodInfo, Result, Value};

#[derive(Clone)]
struct Entry {
    key: String,
    obj: Value,
    inf: Value,
}

#[derive(Clone, Default)]
pub struct Store {
    slots: Vec<Option<Entry>>,
    index: HashMap<String, usize>,
    pos: usize,
    idx: i64,
}

impl Store {
    fn valid_from(&self, from: usize) -> usize {
        (from..self.slots.len()).find(|i| self.slots[*i].is_some()).unwrap_or(self.slots.len())
    }

    fn current(&self) -> Option<&Entry> {
        self.slots.get(self.valid_from(self.pos)).and_then(Option::as_ref)
    }

    fn attach(&mut self, key: String, obj: Value, inf: Value) {
        if let Some(at) = self.index.get(&key) {
            if let Some(entry) = self.slots[*at].as_mut() {
                entry.inf = inf;
            }
            return;
        }
        self.index.insert(key.clone(), self.slots.len());
        self.slots.push(Some(Entry { key, obj, inf }));
    }

    fn detach(&mut self, key: &str) {
        let Some(at) = self.index.remove(key) else { return };
        self.slots[at] = None;
        while matches!(self.slots.last(), Some(None)) {
            self.slots.pop();
        }
        if self.slots.len() > 32 && self.slots.len() > self.index.len() * 2 {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let before = self.slots[..self.pos.min(self.slots.len())].iter().filter(|s| s.is_some()).count();
        self.slots.retain(Option::is_some);
        self.index = self.slots.iter().flatten().enumerate().map(|(i, e)| (e.key.clone(), i)).collect();
        self.pos = if self.pos >= self.slots.len() + 1 { self.slots.len() } else { before };
    }

    fn entries(&self) -> Vec<Entry> {
        self.slots.iter().flatten().cloned().collect()
    }

    fn advance(&mut self) {
        if self.pos < self.slots.len() {
            self.pos = self.valid_from(self.pos + 1);
        }
        self.idx += 1;
    }

    fn rewind(&mut self) {
        self.pos = self.valid_from(0);
        self.idx = 0;
    }
}

fn object_hash(obj: &Value) -> String {
    let Value::Object(o) = obj else { return String::new() };
    format!("{:032x}", std::sync::Arc::as_ptr(&o.0) as *const () as usize as i64)
}

async fn hash(this: &Value, obj: &Value) -> Result<String> {
    if is_native_method(this, "gethash", &["SplObjectStorage"]) {
        return Ok(object_hash(obj));
    }
    match this.call("getHash", vec![obj.clone()]).await? {
        Value::Str(text) => Ok(text),
        _ => Err(runtime("Hash needs to be a string")),
    }
}

fn object_arg(method: &str, args: &[Value], at: usize) -> Result<Value> {
    match arg(args, at) {
        object @ Value::Object(_) => Ok(object),
        other => Err(Error::type_error(format!(
            "SplObjectStorage::{method}(): Argument #{} ($object) must be of type object, {} given",
            at + 1,
            given(&other)
        ))),
    }
}

fn storage_arg(method: &str, args: &[Value]) -> Result<Value> {
    match arg(args, 0) {
        Value::Object(o) if o.instance_of("SplObjectStorage") => Ok(Value::Object(o)),
        other => Err(Error::type_error(format!(
            "SplObjectStorage::{method}(): Argument #1 ($storage) must be of type SplObjectStorage, {} given",
            given(&other)
        ))),
    }
}

fn entries_of(storage: &Value) -> Vec<Entry> {
    with::<Store, _>(storage, |s| s.entries())
}

fn count_of(this: &Value) -> i64 {
    with::<Store, _>(this, |s| s.index.len() as i64)
}

async fn attach(this: &Value, obj: Value, inf: Value) -> Result<()> {
    let key = hash(this, &obj).await?;
    with::<Store, _>(this, |s| s.attach(key, obj, inf));
    Ok(())
}

async fn detach(this: &Value, obj: &Value) -> Result<()> {
    let key = hash(this, obj).await?;
    with::<Store, _>(this, |s| s.detach(&key));
    Ok(())
}

async fn contains(this: &Value, obj: &Value) -> Result<bool> {
    let key = hash(this, obj).await?;
    Ok(with::<Store, _>(this, |s| s.index.contains_key(&key)))
}

fn invalid_data(message: &str) -> Error {
    Error::of("UnexpectedValueException", message)
}

fn debug_info(this: &Value) -> Value {
    let mut storage = Array::new();
    for entry in entries_of(this) {
        let mut item = Array::new();
        item.insert(Value::from("obj"), entry.obj);
        item.insert(Value::from("inf"), entry.inf);
        storage.push(Value::from(item));
    }
    let mut out = members(this);
    out.insert(Value::from("\0SplObjectStorage\0storage"), Value::from(storage));
    Value::from(out)
}

fn storage_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "attach" => native!(|ctx, args| {
            attach(&ctx.this, object_arg("attach", &args, 0)?, arg(&args, 1)).await?;
            Ok(Value::Null)
        }),
        "offsetset" => native!(|ctx, args| {
            attach(&ctx.this, object_arg("offsetSet", &args, 0)?, arg(&args, 1)).await?;
            Ok(Value::Null)
        }),
        "detach" => native!(|ctx, args| {
            detach(&ctx.this, &object_arg("detach", &args, 0)?).await?;
            Ok(Value::Null)
        }),
        "offsetunset" => native!(|ctx, args| {
            detach(&ctx.this, &object_arg("offsetUnset", &args, 0)?).await?;
            Ok(Value::Null)
        }),
        "contains" => native!(|ctx, args| {
            Ok(Value::Bool(contains(&ctx.this, &object_arg("contains", &args, 0)?).await?))
        }),
        "offsetexists" => native!(|ctx, args| {
            Ok(Value::Bool(contains(&ctx.this, &object_arg("offsetExists", &args, 0)?).await?))
        }),
        "offsetget" => native!(|ctx, args| {
            let key = hash(&ctx.this, &object_arg("offsetGet", &args, 0)?).await?;
            with::<Store, _>(&ctx.this, |s| {
                let at = s.index.get(&key).copied();
                at.and_then(|i| s.slots[i].as_ref()).map(|e| e.inf.clone())
            })
            .ok_or_else(|| invalid_data("Object not found"))
        }),
        "addall" => native!(|ctx, args| {
            let other = storage_arg("addAll", &args)?;
            for entry in entries_of(&other) {
                attach(&ctx.this, entry.obj, entry.inf).await?;
            }
            Ok(Value::Int(count_of(&ctx.this)))
        }),
        "removeall" => native!(|ctx, args| {
            let other = storage_arg("removeAll", &args)?;
            for entry in entries_of(&other) {
                detach(&ctx.this, &entry.obj).await?;
            }
            with::<Store, _>(&ctx.this, |s| s.idx = 0);
            Ok(Value::Int(count_of(&ctx.this)))
        }),
        "removeallexcept" => native!(|ctx, args| {
            let other = storage_arg("removeAllExcept", &args)?;
            for entry in entries_of(&ctx.this) {
                if !contains(&other, &entry.obj).await? {
                    detach(&ctx.this, &entry.obj).await?;
                }
            }
            with::<Store, _>(&ctx.this, |s| s.idx = 0);
            Ok(Value::Int(count_of(&ctx.this)))
        }),
        "getinfo" => native!(|ctx, _a| Ok(with::<Store, _>(&ctx.this, |s| s.current().map(|e| e.inf.clone()))
            .unwrap_or_default())),
        "setinfo" => native!(|ctx, args| {
            with::<Store, _>(&ctx.this, |s| {
                let at = s.valid_from(s.pos);
                if let Some(Some(entry)) = s.slots.get_mut(at) {
                    entry.inf = arg(&args, 0);
                }
            });
            Ok(Value::Null)
        }),
        "count" => native!(|ctx, _a| Ok(Value::Int(count_of(&ctx.this)))),
        "rewind" => native!(|ctx, _a| {
            with::<Store, _>(&ctx.this, |s| s.rewind());
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(Value::Bool(with::<Store, _>(&ctx.this, |s| s.current().is_some())))),
        "key" => native!(|ctx, _a| Ok(Value::Int(with::<Store, _>(&ctx.this, |s| s.idx)))),
        "current" => native!(|ctx, _a| with::<Store, _>(&ctx.this, |s| s.current().map(|e| e.obj.clone()))
            .ok_or_else(|| runtime("Called current() on invalid iterator"))),
        "next" => native!(|ctx, _a| {
            with::<Store, _>(&ctx.this, |s| s.advance());
            Ok(Value::Null)
        }),
        "seek" => native!(|ctx, args| {
            let target = arg(&args, 0).to_int();
            with::<Store, _>(&ctx.this, |s| {
                if target < 0 || target as usize >= s.index.len() {
                    return Err(Error::of("OutOfBoundsException", format!("Seek position {target} is out of range")));
                }
                let exhausted = s.current().is_none();
                s.rewind();
                if exhausted && target >= 2 {
                    s.pos = s.slots.len();
                    s.idx = target;
                } else {
                    for _ in 0..target {
                        s.advance();
                    }
                }
                Ok(Value::Null)
            })
        }),
        "gethash" => native!(|_c, args| Ok(Value::Str(object_hash(&object_arg("getHash", &args, 0)?)))),
        "__serialize" => native!(|ctx, _a| {
            let mut flat = Array::new();
            for entry in entries_of(&ctx.this) {
                flat.push(entry.obj);
                flat.push(entry.inf);
            }
            Ok(Value::from(vec![Value::from(flat), Value::from(members(&ctx.this))]))
        }),
        "__unserialize" => native!(|ctx, args| {
            let data = arg(&args, 0);
            let (Value::Array(flat), Value::Array(_)) = (data.index(0), data.index(1)) else {
                return Err(invalid_data("Incomplete or ill-typed serialization data"));
            };
            if flat.len() % 2 != 0 {
                return Err(invalid_data("Odd number of elements"));
            }
            let values: Vec<Value> = flat.values().cloned().collect();
            for pair in values.chunks(2) {
                if !matches!(pair[0], Value::Object(_)) {
                    return Err(invalid_data("Non-object key"));
                }
                attach(&ctx.this, pair[0].clone(), pair[1].clone()).await?;
            }
            restore_members(&ctx.this, &data.index(1));
            Ok(Value::Null)
        }),
        "serialize" => native!(|ctx, _a| {
            let mut out = format!("x:i:{};", count_of(&ctx.this));
            for entry in entries_of(&ctx.this) {
                out.push_str(&crate::builtins::serial::serialize(&[entry.obj]).await?.to_php_string());
                out.push(',');
                out.push_str(&crate::builtins::serial::serialize(&[entry.inf]).await?.to_php_string());
                out.push(';');
            }
            out.push_str("m:");
            out.push_str(&crate::builtins::serial::serialize(&[Value::from(members(&ctx.this))]).await?.to_php_string());
            Ok(Value::Str(out))
        }),
        "__debuginfo" => native!(|ctx, _a| Ok(debug_info(&ctx.this))),
        _ => return None,
    };
    public("SplObjectStorage", func)
}

static STORAGE: ClassDef = ClassDef {
    interfaces: &["Countable", "SeekableIterator", "Serializable", "ArrayAccess"],
    methods: storage_method,
    ..ClassDef::new("SplObjectStorage")
};

pub fn register() {
    insert_class(&STORAGE);
}
