use std::collections::VecDeque;

use super::{given, int_index, members, public, restore_members, runtime, with};
use crate::class::{ClassDef, MethodFn, insert_class};
use crate::fs::{arg, native};
use crate::{Array, BoxFuture, Error, MethodInfo, Result, Value};

const DELETE: i64 = 1;
const LIFO: i64 = 2;
const FIX: i64 = 4;
const MASK: i64 = 3;

#[derive(Default, Clone)]
pub struct List {
    items: VecDeque<Value>,
    flags: i64,
    pos: i64,
}

impl List {
    fn valid(&self) -> bool {
        self.pos >= 0 && (self.pos as usize) < self.items.len()
    }

    fn storage_index(&self, index: i64) -> usize {
        if self.flags & LIFO != 0 { self.items.len() - 1 - index as usize } else { index as usize }
    }

    fn in_range(&self, index: i64) -> bool {
        index >= 0 && (index as usize) < self.items.len()
    }

    fn advance(&mut self, flags: i64) {
        if !self.valid() {
            return;
        }
        if flags & LIFO != 0 {
            self.pos -= 1;
            if flags & DELETE != 0 {
                self.items.pop_back();
            }
        } else if flags & DELETE != 0 {
            self.items.pop_front();
        } else {
            self.pos += 1;
        }
    }
}

fn out_of_range(method: &str) -> Error {
    Error::of("OutOfRangeException", format!("SplDoublyLinkedList::{method}(): Argument #1 ($index) is out of range"))
}

fn index_arg(method: &str, value: &Value) -> Result<i64> {
    int_index(value).ok_or_else(|| {
        Error::type_error(format!(
            "SplDoublyLinkedList::{method}(): Argument #1 ($index) must be of type int, {} given",
            given(value)
        ))
    })
}

fn invalid_data() -> Error {
    Error::of("UnexpectedValueException", "Incomplete or ill-typed serialization data")
}

fn debug_info(this: &Value) -> Value {
    let (flags, items) = with::<List, _>(this, |l| (l.flags, Array::from_values(l.items.iter().cloned())));
    let mut out = members(this);
    out.insert(Value::from("\0SplDoublyLinkedList\0flags"), Value::Int(flags));
    out.insert(Value::from("\0SplDoublyLinkedList\0dllist"), Value::from(items));
    Value::from(out)
}

fn list_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "add" => native!(|ctx, args| {
            let index = index_arg("add", &arg(&args, 0))?;
            let value = arg(&args, 1);
            with::<List, _>(&ctx.this, |l| {
                if index < 0 || index as usize > l.items.len() {
                    return Err(out_of_range("add"));
                }
                if index as usize == l.items.len() {
                    l.items.push_back(value);
                } else {
                    let at = l.storage_index(index);
                    l.items.insert(at, value);
                }
                Ok(Value::Null)
            })
        }),
        "pop" => native!(|ctx, _a| with::<List, _>(&ctx.this, |l| {
            l.items.pop_back().ok_or_else(|| runtime("Can't pop from an empty datastructure"))
        })),
        "shift" => native!(|ctx, _a| with::<List, _>(&ctx.this, |l| {
            l.items.pop_front().ok_or_else(|| runtime("Can't shift from an empty datastructure"))
        })),
        "push" => native!(|ctx, args| {
            with::<List, _>(&ctx.this, |l| l.items.push_back(arg(&args, 0)));
            Ok(Value::Null)
        }),
        "unshift" => native!(|ctx, args| {
            with::<List, _>(&ctx.this, |l| l.items.push_front(arg(&args, 0)));
            Ok(Value::Null)
        }),
        "top" => native!(|ctx, _a| with::<List, _>(&ctx.this, |l| {
            l.items.back().cloned().ok_or_else(|| runtime("Can't peek at an empty datastructure"))
        })),
        "bottom" => native!(|ctx, _a| with::<List, _>(&ctx.this, |l| {
            l.items.front().cloned().ok_or_else(|| runtime("Can't peek at an empty datastructure"))
        })),
        "count" => native!(|ctx, _a| Ok(Value::Int(with::<List, _>(&ctx.this, |l| l.items.len() as i64)))),
        "isempty" => native!(|ctx, _a| Ok(Value::Bool(with::<List, _>(&ctx.this, |l| l.items.is_empty())))),
        "setiteratormode" => native!(|ctx, args| {
            let mode = arg(&args, 0).to_int();
            with::<List, _>(&ctx.this, |l| {
                if l.flags & FIX != 0 && l.flags & LIFO != mode & LIFO {
                    return Err(runtime("Iterators' LIFO/FIFO modes for SplStack/SplQueue objects are frozen"));
                }
                l.flags = (mode & MASK) | (l.flags & FIX);
                Ok(Value::Int(l.flags))
            })
        }),
        "getiteratormode" => native!(|ctx, _a| Ok(Value::Int(with::<List, _>(&ctx.this, |l| l.flags)))),
        "offsetexists" => native!(|ctx, args| {
            let index = index_arg("offsetExists", &arg(&args, 0))?;
            Ok(Value::Bool(with::<List, _>(&ctx.this, |l| l.in_range(index))))
        }),
        "offsetget" => native!(|ctx, args| {
            let index = index_arg("offsetGet", &arg(&args, 0))?;
            with::<List, _>(&ctx.this, |l| {
                if !l.in_range(index) {
                    return Err(out_of_range("offsetGet"));
                }
                Ok(l.items[l.storage_index(index)].clone())
            })
        }),
        "offsetset" => native!(|ctx, args| {
            let value = arg(&args, 1);
            if arg(&args, 0).is_null() {
                with::<List, _>(&ctx.this, |l| l.items.push_back(value));
                return Ok(Value::Null);
            }
            let index = index_arg("offsetSet", &arg(&args, 0))?;
            with::<List, _>(&ctx.this, |l| {
                if !l.in_range(index) {
                    return Err(out_of_range("offsetSet"));
                }
                let at = l.storage_index(index);
                l.items[at] = value;
                Ok(Value::Null)
            })
        }),
        "offsetunset" => native!(|ctx, args| {
            let index = index_arg("offsetUnset", &arg(&args, 0))?;
            with::<List, _>(&ctx.this, |l| {
                if !l.in_range(index) {
                    return Err(out_of_range("offsetUnset"));
                }
                let at = l.storage_index(index);
                l.items.remove(at);
                Ok(Value::Null)
            })
        }),
        "rewind" => native!(|ctx, _a| {
            with::<List, _>(&ctx.this, |l| l.pos = if l.flags & LIFO != 0 { l.items.len() as i64 - 1 } else { 0 });
            Ok(Value::Null)
        }),
        "current" => native!(|ctx, _a| Ok(with::<List, _>(&ctx.this, |l| {
            if l.valid() { l.items[l.pos as usize].clone() } else { Value::Null }
        }))),
        "key" => native!(|ctx, _a| Ok(Value::Int(with::<List, _>(&ctx.this, |l| l.pos)))),
        "valid" => native!(|ctx, _a| Ok(Value::Bool(with::<List, _>(&ctx.this, |l| l.valid())))),
        "next" => native!(|ctx, _a| {
            with::<List, _>(&ctx.this, |l| l.advance(l.flags));
            Ok(Value::Null)
        }),
        "prev" => native!(|ctx, _a| {
            with::<List, _>(&ctx.this, |l| l.advance(l.flags ^ LIFO));
            Ok(Value::Null)
        }),
        "__serialize" => native!(|ctx, _a| {
            let (flags, items) = with::<List, _>(&ctx.this, |l| (l.flags, Array::from_values(l.items.iter().cloned())));
            Ok(Value::from(vec![Value::Int(flags), Value::from(items), Value::from(members(&ctx.this))]))
        }),
        "__unserialize" => native!(|ctx, args| {
            let data = arg(&args, 0);
            let (flags, items, props) = (data.index(0), data.index(1), data.index(2));
            let (Value::Int(flags), Value::Array(items), Value::Array(_)) = (flags, items, &props) else {
                return Err(invalid_data());
            };
            with::<List, _>(&ctx.this, |l| {
                l.flags = flags;
                l.items = items.values().cloned().collect();
                l.pos = 0;
            });
            restore_members(&ctx.this, &props);
            Ok(Value::Null)
        }),
        "serialize" => native!(|ctx, _a| {
            let (flags, items) = with::<List, _>(&ctx.this, |l| (l.flags, l.items.iter().cloned().collect::<Vec<_>>()));
            let mut out = format!("i:{flags};");
            for item in items {
                let text = crate::builtins::serial::serialize(&[item]).await?;
                out.push(':');
                out.push_str(&text.to_php_string());
            }
            Ok(Value::Str(out))
        }),
        "__debuginfo" => native!(|ctx, _a| Ok(debug_info(&ctx.this))),
        _ => return None,
    };
    public("SplDoublyLinkedList", func)
}

fn queue_method(name: &str) -> Option<MethodInfo> {
    match name {
        "enqueue" => public("SplQueue", native!(|ctx, args| {
            with::<List, _>(&ctx.this, |l| l.items.push_back(arg(&args, 0)));
            Ok(Value::Null)
        })),
        "dequeue" => public("SplQueue", native!(|ctx, _a| with::<List, _>(&ctx.this, |l| {
            l.items.pop_front().ok_or_else(|| runtime("Can't shift from an empty datastructure"))
        }))),
        _ => None,
    }
}

fn init_stack(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        with::<List, _>(&this, |l| l.flags = LIFO | FIX);
        Ok(())
    })
}

fn init_queue(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        with::<List, _>(&this, |l| l.flags = FIX);
        Ok(())
    })
}

fn constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move {
        Ok(match name.as_str() {
            "IT_MODE_LIFO" => Some(Value::Int(LIFO)),
            "IT_MODE_FIFO" | "IT_MODE_KEEP" => Some(Value::Int(0)),
            "IT_MODE_DELETE" => Some(Value::Int(DELETE)),
            _ => None,
        })
    })
}

static LIST: ClassDef = ClassDef {
    interfaces: &["Iterator", "Countable", "ArrayAccess", "Serializable"],
    methods: list_method,
    constants,
    ..ClassDef::new("SplDoublyLinkedList")
};

static QUEUE: ClassDef = ClassDef {
    parent: Some("SplDoublyLinkedList"),
    methods: queue_method,
    init_props: Some(init_queue),
    ..ClassDef::new("SplQueue")
};

static STACK: ClassDef = ClassDef {
    parent: Some("SplDoublyLinkedList"),
    init_props: Some(init_stack),
    ..ClassDef::new("SplStack")
};

pub fn register() {
    insert_class(&LIST);
    insert_class(&QUEUE);
    insert_class(&STACK);
}
