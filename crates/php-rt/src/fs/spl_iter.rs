use super::{arg, bool_value, constants_of, exception, method, native, prop_array};
use crate::class::{ClassDef, MethodFn, instantiate, put};
use crate::{Array, Ctx, Error, MethodInfo, Result, Value, invoke};

macro_rules! interface {
    ($ident:ident, $name:literal $(, $parent:literal)*) => {
        static $ident: ClassDef = ClassDef { is_interface: true, interfaces: &[$($parent),*], ..ClassDef::new($name) };
    };
}

interface!(RECURSIVE_ITERATOR, "RecursiveIterator", "Iterator");
interface!(OUTER_ITERATOR, "OuterIterator", "Iterator");
interface!(SEEKABLE_ITERATOR, "SeekableIterator", "Iterator");

pub fn inner(this: &Value) -> Value {
    this.prop("__inner")
}

pub async fn call(target: &Value, name: &str, args: Vec<Value>) -> Result<Value> {
    target.call(name, args).await
}

async fn resolve(class: &str, position: usize, value: Value) -> Result<Value> {
    let mut current = value;
    for _ in 0..16 {
        match &current {
            Value::Object(o) if o.instance_of("IteratorAggregate") => {
                let next = o.call("getIterator", vec![]).await?;
                current = next;
            }
            Value::Object(o) if o.instance_of("Iterator") => return Ok(current),
            other => {
                return Err(Error::type_error(format!(
                    "{class}::__construct(): Argument #{position} ($iterator) must be of type Traversable, {} given",
                    super::args::given(other)
                )));
            }
        }
    }
    Err(Error::of("Error", "getIterator() nested too deeply"))
}

fn clear(this: &Value) {
    put(this, "__ok", Value::Bool(false));
    put(this, "__cur", Value::Null);
    put(this, "__key", Value::Null);
}

pub async fn fetch(this: &Value) -> Result<()> {
    let it = inner(this);
    if it.call("valid", vec![]).await?.truthy() {
        let current = it.call("current", vec![]).await?;
        let key = it.call("key", vec![]).await?;
        put(this, "__cur", current);
        put(this, "__key", key);
        put(this, "__ok", Value::Bool(true));
    } else {
        clear(this);
    }
    Ok(())
}

fn is_ok(this: &Value) -> bool {
    this.prop("__ok").truthy()
}

async fn construct_dual(ctx: &Ctx, args: &[Value]) -> Result<()> {
    let resolved = resolve(ctx.class, 1, arg(args, 0)).await?;
    put(&ctx.this, "__inner", resolved);
    clear(&ctx.this);
    Ok(())
}

fn iterator_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            construct_dual(&ctx, &args).await?;
            Ok(Value::Null)
        }),
        "getinneriterator" => native!(|ctx, _a| Ok(inner(&ctx.this))),
        "rewind" => native!(|ctx, _a| {
            inner(&ctx.this).call("rewind", vec![]).await?;
            fetch(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(bool_value(is_ok(&ctx.this)))),
        "key" => native!(|ctx, _a| Ok(ctx.this.prop("__key"))),
        "current" => native!(|ctx, _a| Ok(ctx.this.prop("__cur"))),
        "next" => native!(|ctx, _a| {
            inner(&ctx.this).call("next", vec![]).await?;
            fetch(&ctx.this).await?;
            Ok(Value::Null)
        }),
        _ => return None,
    };
    method("IteratorIterator", f)
}

async fn fetch_accept(this: &Value) -> Result<()> {
    loop {
        fetch(this).await?;
        if !is_ok(this) {
            return Ok(());
        }
        if this.call("accept", vec![]).await?.truthy() {
            return Ok(());
        }
        inner(this).call("next", vec![]).await?;
    }
}

fn filter_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "rewind" => native!(|ctx, _a| {
            inner(&ctx.this).call("rewind", vec![]).await?;
            fetch_accept(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "next" => native!(|ctx, _a| {
            inner(&ctx.this).call("next", vec![]).await?;
            fetch_accept(&ctx.this).await?;
            Ok(Value::Null)
        }),
        _ => return None,
    };
    method("FilterIterator", f)
}

fn callback_filter(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            construct_dual(&ctx, &args).await?;
            put(&ctx.this, "__callback", arg(&args, 1));
            Ok(Value::Null)
        }),
        "accept" => native!(|ctx, _a| {
            let callback = ctx.this.prop("__callback");
            let result = invoke(
                &callback,
                vec![ctx.this.prop("__cur"), ctx.this.prop("__key"), inner(&ctx.this)],
            )
            .await?;
            Ok(bool_value(result.truthy()))
        }),
        _ => return None,
    };
    method("CallbackFilterIterator", f)
}

async fn child_of(ctx: &Ctx, children: Value, extra: Vec<Value>) -> Result<Value> {
    let mut args = vec![children];
    args.extend(extra);
    instantiate(&ctx.static_class, args).await
}

fn recursive_filter(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "haschildren" => native!(|ctx, _a| inner(&ctx.this).call("hasChildren", vec![]).await),
        "getchildren" => native!(|ctx, _a| {
            let children = inner(&ctx.this).call("getChildren", vec![]).await?;
            child_of(&ctx, children, vec![]).await
        }),
        _ => return None,
    };
    method("RecursiveFilterIterator", f)
}

fn parent_iterator(name: &str) -> Option<MethodInfo> {
    match name {
        "accept" => method("ParentIterator", native!(|ctx, _a| inner(&ctx.this).call("hasChildren", vec![]).await)),
        _ => None,
    }
}

fn recursive_callback_filter(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "haschildren" => native!(|ctx, _a| inner(&ctx.this).call("hasChildren", vec![]).await),
        "getchildren" => native!(|ctx, _a| {
            let children = inner(&ctx.this).call("getChildren", vec![]).await?;
            child_of(&ctx, children, vec![ctx.this.prop("__callback")]).await
        }),
        _ => return None,
    };
    method("RecursiveCallbackFilterIterator", f)
}

fn limit_bounds(this: &Value) -> (i64, i64) {
    (this.prop("__offset").to_int(), this.prop("__limit").to_int())
}

async fn limit_seek(this: &Value, position: i64) -> Result<()> {
    let (offset, limit) = limit_bounds(this);
    if position < offset {
        return Err(exception(
            "OutOfBoundsException",
            format!("Cannot seek to {position} which is below the offset {offset}"),
        ));
    }
    if limit != -1 && position >= offset + limit {
        return Err(exception(
            "OutOfBoundsException",
            format!("Cannot seek to {position} which is behind offset {offset} plus count {limit}"),
        ));
    }
    let it = inner(this);
    let array_like = matches!(&it, Value::Object(o) if o.instance_of("ArrayIterator"));
    if array_like && position != this.prop("__pos").to_int() {
        let count = it.call("count", vec![]).await?.to_int();
        if position >= count || position < 0 {
            return Err(exception("OutOfBoundsException", format!("Seek position {position} is out of range")));
        }
        put(&it, "__position", Value::Int(position));
        put(this, "__pos", Value::Int(position));
        fetch(this).await?;
        return Ok(());
    }
    let seekable = matches!(&it, Value::Object(o) if o.instance_of("SeekableIterator"));
    if position != this.prop("__pos").to_int() && seekable {
        it.call("seek", vec![Value::Int(position)]).await?;
        put(this, "__pos", Value::Int(position));
        fetch(this).await?;
        return Ok(());
    }
    let mut current = this.prop("__pos").to_int();
    if position < current {
        it.call("rewind", vec![]).await?;
        current = 0;
    }
    while current < position && it.call("valid", vec![]).await?.truthy() {
        it.call("next", vec![]).await?;
        current += 1;
    }
    put(this, "__pos", Value::Int(current));
    fetch(this).await
}

fn limit_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let offset = arg(&args, 1).to_int();
            let limit = if args.len() > 2 { arg(&args, 2).to_int() } else { -1 };
            if offset < 0 {
                return Err(exception(
                    "ValueError",
                    "LimitIterator::__construct(): Argument #2 ($offset) must be greater than or equal to 0",
                ));
            }
            if limit < -1 {
                return Err(exception(
                    "ValueError",
                    "LimitIterator::__construct(): Argument #3 ($limit) must be greater than or equal to -1",
                ));
            }
            construct_dual(&ctx, &args).await?;
            put(&ctx.this, "__offset", Value::Int(offset));
            put(&ctx.this, "__limit", Value::Int(limit));
            put(&ctx.this, "__pos", Value::Int(0));
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            inner(&ctx.this).call("rewind", vec![]).await?;
            put(&ctx.this, "__pos", Value::Int(0));
            let (offset, _) = limit_bounds(&ctx.this);
            limit_seek(&ctx.this, offset).await?;
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| {
            let (offset, limit) = limit_bounds(&ctx.this);
            let pos = ctx.this.prop("__pos").to_int();
            Ok(bool_value((limit == -1 || pos < offset + limit) && is_ok(&ctx.this)))
        }),
        "next" => native!(|ctx, _a| {
            let (offset, limit) = limit_bounds(&ctx.this);
            let pos = ctx.this.prop("__pos").to_int() + 1;
            put(&ctx.this, "__pos", Value::Int(pos));
            if limit == -1 || pos < offset + limit {
                inner(&ctx.this).call("next", vec![]).await?;
                fetch(&ctx.this).await?;
            }
            Ok(Value::Null)
        }),
        "seek" => native!(|ctx, args| {
            let position = arg(&args, 0).to_int();
            limit_seek(&ctx.this, position).await?;
            Ok(Value::Int(ctx.this.prop("__pos").to_int()))
        }),
        "getposition" => native!(|ctx, _a| Ok(ctx.this.prop("__pos"))),
        _ => return None,
    };
    method("LimitIterator", f)
}

fn infinite_iterator(name: &str) -> Option<MethodInfo> {
    match name {
        "next" => method("InfiniteIterator", native!(|ctx, _a| {
            let it = inner(&ctx.this);
            it.call("next", vec![]).await?;
            if it.call("valid", vec![]).await?.truthy() {
                fetch(&ctx.this).await?;
            } else {
                it.call("rewind", vec![]).await?;
                fetch(&ctx.this).await?;
            }
            Ok(Value::Null)
        })),
        _ => None,
    }
}

fn no_rewind_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "rewind" => native!(|_c, _a| Ok(Value::Null)),
        "valid" => native!(|ctx, _a| inner(&ctx.this).call("valid", vec![]).await),
        "key" => native!(|ctx, _a| inner(&ctx.this).call("key", vec![]).await),
        "current" => native!(|ctx, _a| inner(&ctx.this).call("current", vec![]).await),
        "next" => native!(|ctx, _a| inner(&ctx.this).call("next", vec![]).await),
        _ => return None,
    };
    method("NoRewindIterator", f)
}

fn empty_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "rewind" | "next" => native!(|_c, _a| Ok(Value::Null)),
        "valid" => native!(|_c, _a| Ok(Value::Bool(false))),
        "current" => native!(|_c, _a| Err(exception("BadMethodCallException", "Accessing the value of an EmptyIterator"))),
        "key" => native!(|_c, _a| Err(exception("BadMethodCallException", "Accessing the key of an EmptyIterator"))),
        _ => return None,
    };
    method("EmptyIterator", f)
}

async fn append_fetch(this: &Value) -> Result<()> {
    loop {
        let its = prop_array(this, "__its");
        let index = this.prop("__idx").to_int();
        let Some(it) = its.get(&Value::Int(index)).cloned() else {
            clear(this);
            return Ok(());
        };
        put(this, "__inner", it.clone());
        if it.call("valid", vec![]).await?.truthy() {
            let current = it.call("current", vec![]).await?;
            let key = it.call("key", vec![]).await?;
            put(this, "__cur", current);
            put(this, "__key", key);
            put(this, "__ok", Value::Bool(true));
            return Ok(());
        }
        let next = index + 1;
        put(this, "__idx", Value::Int(next));
        if let Some(following) = its.get(&Value::Int(next)) {
            following.call("rewind", vec![]).await?;
        } else {
            clear(this);
            return Ok(());
        }
    }
}

fn append_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, _a| {
            put(&ctx.this, "__its", Value::from(Array::new()));
            put(&ctx.this, "__idx", Value::Int(0));
            put(&ctx.this, "__inner", Value::Null);
            clear(&ctx.this);
            Ok(Value::Null)
        }),
        "append" => native!(|ctx, args| {
            let it = arg(&args, 0);
            let mut its = prop_array(&ctx.this, "__its");
            its.push(it.clone());
            let index = its.len() as i64 - 1;
            put(&ctx.this, "__its", Value::from(its));
            if !is_ok(&ctx.this) {
                put(&ctx.this, "__idx", Value::Int(index));
                it.call("rewind", vec![]).await?;
                append_fetch(&ctx.this).await?;
            }
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            put(&ctx.this, "__idx", Value::Int(0));
            if let Some(first) = prop_array(&ctx.this, "__its").get(&Value::Int(0)).cloned() {
                first.call("rewind", vec![]).await?;
            }
            append_fetch(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "next" => native!(|ctx, _a| {
            let it = inner(&ctx.this);
            if matches!(it, Value::Object(_)) {
                it.call("next", vec![]).await?;
            }
            append_fetch(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "getiteratorindex" => native!(|ctx, _a| {
            Ok(if is_ok(&ctx.this) { ctx.this.prop("__idx") } else { Value::Null })
        }),
        "getarrayiterator" => native!(|ctx, _a| {
            instantiate("ArrayIterator", vec![ctx.this.prop("__its")]).await
        }),
        _ => return None,
    };
    method("AppendIterator", f)
}

async fn caching_advance(this: &Value) -> Result<()> {
    let it = inner(this);
    if it.call("valid", vec![]).await?.truthy() {
        let current = it.call("current", vec![]).await?;
        let key = it.call("key", vec![]).await?;
        let flags = this.prop("__flags").to_int();
        if flags & 1 != 0 {
            put(this, "__str", Value::Str(current.try_to_string()?));
        }
        if flags & 256 != 0 {
            let mut cache = prop_array(this, "__cache");
            cache.insert(key.clone(), current.clone());
            put(this, "__cache", Value::from(cache));
        }
        put(this, "__cur", current);
        put(this, "__key", key);
        put(this, "__ok", Value::Bool(true));
        it.call("next", vec![]).await?;
    } else {
        clear(this);
        put(this, "__str", Value::Null);
    }
    Ok(())
}

fn caching_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            construct_dual(&ctx, &args).await?;
            put(&ctx.this, "__flags", Value::Int(if args.len() > 1 { arg(&args, 1).to_int() } else { 1 }));
            put(&ctx.this, "__cache", Value::from(Array::new()));
            put(&ctx.this, "__str", Value::Null);
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            inner(&ctx.this).call("rewind", vec![]).await?;
            put(&ctx.this, "__cache", Value::from(Array::new()));
            caching_advance(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "next" => native!(|ctx, _a| {
            caching_advance(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "hasnext" => native!(|ctx, _a| inner(&ctx.this).call("valid", vec![]).await),
        "getflags" => native!(|ctx, _a| Ok(ctx.this.prop("__flags"))),
        "setflags" => native!(|ctx, args| {
            put(&ctx.this, "__flags", Value::Int(arg(&args, 0).to_int()));
            Ok(Value::Null)
        }),
        "getcache" => native!(|ctx, _a| Ok(ctx.this.prop("__cache"))),
        "count" => native!(|ctx, _a| Ok(Value::Int(prop_array(&ctx.this, "__cache").len() as i64))),
        "__tostring" => native!(|ctx, _a| {
            let flags = ctx.this.prop("__flags").to_int();
            if flags & 2 != 0 {
                return Ok(Value::Str(ctx.this.prop("__key").to_php_string()));
            }
            if flags & 4 != 0 {
                return Ok(Value::Str(ctx.this.prop("__cur").to_php_string()));
            }
            if flags & 8 != 0 {
                return Ok(Value::Str(inner(&ctx.this).try_to_string()?));
            }
            Ok(Value::Str(ctx.this.prop("__str").to_php_string()))
        }),
        "offsetget" => native!(|ctx, args| Ok(ctx.this.prop("__cache").index(arg(&args, 0)))),
        "offsetexists" => native!(|ctx, args| {
            Ok(bool_value(prop_array(&ctx.this, "__cache").contains_key(&arg(&args, 0))))
        }),
        _ => return None,
    };
    method("CachingIterator", f)
}

const RS_NEXT: i64 = 0;
const RS_TEST: i64 = 1;
const RS_SELF: i64 = 2;
const RS_CHILD: i64 = 3;
const RS_START: i64 = 4;

fn level(this: &Value) -> i64 {
    this.prop("__level").to_int()
}

fn stack_at(this: &Value, at: i64) -> Value {
    this.prop("__stack").index(at)
}

fn state_at(this: &Value, at: i64) -> i64 {
    this.prop("__states").index(at).to_int()
}

fn set_state(this: &Value, at: i64, state: i64) {
    let mut states = prop_array(this, "__states");
    states.insert(Value::Int(at), Value::Int(state));
    put(this, "__states", Value::from(states));
}

fn push_level(this: &Value, iterator: Value, state: i64) {
    let mut stack = prop_array(this, "__stack");
    let mut states = prop_array(this, "__states");
    let next = level(this) + 1;
    stack.insert(Value::Int(next), iterator);
    states.insert(Value::Int(next), Value::Int(state));
    put(this, "__stack", Value::from(stack));
    put(this, "__states", Value::from(states));
    put(this, "__level", Value::Int(next));
}

fn pop_level(this: &Value) {
    let mut stack = prop_array(this, "__stack");
    let mut states = prop_array(this, "__states");
    let current = level(this);
    stack.remove(&Value::Int(current));
    states.remove(&Value::Int(current));
    put(this, "__stack", Value::from(stack));
    put(this, "__states", Value::from(states));
    put(this, "__level", Value::Int(current - 1));
}

async fn move_forward(this: &Value) -> Result<()> {
    let catch = this.prop("__flags").to_int() & 16 != 0;
    loop {
        let at = level(this);
        let iterator = stack_at(this, at);
        let mut state = state_at(this, at);
        let mut exhausted = false;
        if state == RS_NEXT {
            if let Err(e) = iterator.call("next", vec![]).await
                && !catch
            {
                return Err(e);
            }
            state = RS_START;
        }
        if state == RS_START {
            if !iterator.call("valid", vec![]).await?.truthy() {
                exhausted = true;
            } else {
                set_state(this, at, RS_TEST);
                state = RS_TEST;
            }
        }
        if !exhausted && state == RS_TEST {
            let has_children = this.call("callHasChildren", vec![]).await?.truthy();
            let max_depth = this.prop("__maxdepth").to_int();
            let mode = this.prop("__mode").to_int();
            if has_children {
                if max_depth == -1 || max_depth > at {
                    set_state(this, at, if mode == 1 { RS_SELF } else { RS_CHILD });
                    continue;
                }
                if mode == 0 {
                    set_state(this, at, RS_NEXT);
                    continue;
                }
            }
            this.call("nextElement", vec![]).await?;
            set_state(this, at, RS_NEXT);
            return Ok(());
        }
        if !exhausted && state == RS_SELF {
            let mode = this.prop("__mode").to_int();
            if mode == 1 || mode == 2 {
                this.call("nextElement", vec![]).await?;
            }
            set_state(this, at, if mode == 1 { RS_CHILD } else { RS_NEXT });
            return Ok(());
        }
        if !exhausted && state == RS_CHILD {
            let child = match this.call("callGetChildren", vec![]).await {
                Ok(child) => child,
                Err(e) if catch => {
                    let _ = e;
                    set_state(this, at, RS_NEXT);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let valid = matches!(&child, Value::Object(o) if o.instance_of("RecursiveIterator"));
            if !valid {
                return Err(exception(
                    "UnexpectedValueException",
                    "Objects returned by RecursiveIterator::getChildren() must implement RecursiveIterator",
                ));
            }
            let mode = this.prop("__mode").to_int();
            set_state(this, at, if mode == 2 { RS_SELF } else { RS_NEXT });
            push_level(this, child.clone(), RS_START);
            child.call("rewind", vec![]).await?;
            this.call("beginChildren", vec![]).await?;
            continue;
        }
        if level(this) > 0 {
            this.call("endChildren", vec![]).await?;
            if level(this) > 0 {
                pop_level(this);
            }
        } else {
            return Ok(());
        }
    }
}

async fn rii_rewind(this: &Value) -> Result<()> {
    while level(this) > 0 {
        pop_level(this);
        this.call("endChildren", vec![]).await?;
    }
    set_state(this, 0, RS_START);
    stack_at(this, 0).call("rewind", vec![]).await?;
    if !this.prop("__initer").truthy() {
        this.call("beginIteration", vec![]).await?;
    }
    put(this, "__initer", Value::Bool(true));
    move_forward(this).await
}

async fn rii_valid(this: &Value) -> Result<bool> {
    let mut at = level(this);
    while at >= 0 {
        if stack_at(this, at).call("valid", vec![]).await?.truthy() {
            return Ok(true);
        }
        at -= 1;
    }
    if this.prop("__initer").truthy() {
        this.call("endIteration", vec![]).await?;
    }
    put(this, "__initer", Value::Bool(false));
    Ok(false)
}

fn recursive_iterator_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let mut source = arg(&args, 0);
            if !matches!(source, Value::Object(_)) {
                return Err(Error::type_error(format!(
                    "RecursiveIteratorIterator::__construct(): Argument #1 ($iterator) must be of type object, {} given",
                    super::args::given(&source)
                )));
            }
            if let Value::Object(o) = &source
                && o.instance_of("IteratorAggregate")
            {
                source = o.call("getIterator", vec![]).await?;
            }
            let ok = matches!(&source, Value::Object(o) if o.instance_of("RecursiveIterator"));
            if !ok {
                return Err(exception(
                    "InvalidArgumentException",
                    "An instance of RecursiveIterator or IteratorAggregate creating it is required",
                ));
            }
            let mut stack = Array::new();
            stack.insert(Value::Int(0), source);
            let mut states = Array::new();
            states.insert(Value::Int(0), Value::Int(RS_START));
            put(&ctx.this, "__stack", Value::from(stack));
            put(&ctx.this, "__states", Value::from(states));
            put(&ctx.this, "__level", Value::Int(0));
            put(&ctx.this, "__mode", Value::Int(if args.len() > 1 { arg(&args, 1).to_int() } else { 0 }));
            put(&ctx.this, "__flags", Value::Int(arg(&args, 2).to_int()));
            put(&ctx.this, "__maxdepth", Value::Int(-1));
            put(&ctx.this, "__initer", Value::Bool(false));
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            rii_rewind(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(bool_value(rii_valid(&ctx.this).await?))),
        "key" => native!(|ctx, _a| stack_at(&ctx.this, level(&ctx.this)).call("key", vec![]).await),
        "current" => native!(|ctx, _a| stack_at(&ctx.this, level(&ctx.this)).call("current", vec![]).await),
        "next" => native!(|ctx, _a| {
            move_forward(&ctx.this).await?;
            Ok(Value::Null)
        }),
        "getdepth" => native!(|ctx, _a| Ok(Value::Int(level(&ctx.this)))),
        "getsubiterator" => native!(|ctx, args| {
            let at = if arg(&args, 0).is_null() { level(&ctx.this) } else { arg(&args, 0).to_int() };
            if at < 0 || at > level(&ctx.this) {
                return Ok(Value::Null);
            }
            Ok(stack_at(&ctx.this, at))
        }),
        "getinneriterator" => native!(|ctx, _a| Ok(stack_at(&ctx.this, level(&ctx.this)))),
        "beginiteration" | "enditeration" | "beginchildren" | "endchildren" | "nextelement" => {
            native!(|_c, _a| Ok(Value::Null))
        }
        "callhaschildren" => native!(|ctx, _a| stack_at(&ctx.this, level(&ctx.this)).call("hasChildren", vec![]).await),
        "callgetchildren" => native!(|ctx, _a| stack_at(&ctx.this, level(&ctx.this)).call("getChildren", vec![]).await),
        "setmaxdepth" => native!(|ctx, args| {
            let depth = if args.is_empty() { -1 } else { arg(&args, 0).to_int() };
            if depth < -1 {
                return Err(exception(
                    "ValueError",
                    "RecursiveIteratorIterator::setMaxDepth(): Argument #1 ($maxDepth) must be greater than or equal to -1",
                ));
            }
            put(&ctx.this, "__maxdepth", Value::Int(depth));
            Ok(Value::Null)
        }),
        "getmaxdepth" => native!(|ctx, _a| {
            let depth = ctx.this.prop("__maxdepth").to_int();
            Ok(if depth == -1 { Value::Bool(false) } else { Value::Int(depth) })
        }),
        "__call" => native!(|ctx, args| {
            let name = arg(&args, 0).to_php_string();
            let rest = arg(&args, 1).to_array().values().cloned().collect::<Vec<_>>();
            stack_at(&ctx.this, level(&ctx.this)).call(&name, rest).await
        }),
        _ => return None,
    };
    method("RecursiveIteratorIterator", f)
}

fn recursive_array_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "haschildren" => native!(|ctx, _a| {
            let current = ctx.this.call("current", vec![]).await?;
            Ok(bool_value(matches!(current, Value::Array(_) | Value::Object(_))))
        }),
        "getchildren" => native!(|ctx, _a| {
            let current = ctx.this.call("current", vec![]).await?;
            instantiate(&ctx.static_class, vec![current]).await
        }),
        _ => return None,
    };
    method("RecursiveArrayIterator", f)
}

macro_rules! class {
    ($ident:ident, $name:literal, $parent:expr, [$($iface:literal),*], $abstract:expr, $lookup:expr) => {
        static $ident: ClassDef = ClassDef {
            parent: $parent,
            interfaces: &[$($iface),*],
            is_abstract: $abstract,
            methods: $lookup,
            ..ClassDef::new($name)
        };
    };
}

class!(ITERATOR_ITERATOR, "IteratorIterator", None, ["OuterIterator"], false, iterator_iterator);
class!(FILTER_ITERATOR, "FilterIterator", Some("IteratorIterator"), [], true, filter_iterator);
class!(CALLBACK_FILTER, "CallbackFilterIterator", Some("FilterIterator"), [], false, callback_filter);
class!(RECURSIVE_FILTER, "RecursiveFilterIterator", Some("FilterIterator"), ["RecursiveIterator"], true, recursive_filter);
class!(PARENT_ITERATOR, "ParentIterator", Some("RecursiveFilterIterator"), [], false, parent_iterator);
class!(RECURSIVE_CALLBACK_FILTER, "RecursiveCallbackFilterIterator", Some("CallbackFilterIterator"), ["RecursiveIterator"], false, recursive_callback_filter);
class!(LIMIT_ITERATOR, "LimitIterator", Some("IteratorIterator"), [], false, limit_iterator);
class!(INFINITE_ITERATOR, "InfiniteIterator", Some("IteratorIterator"), [], false, infinite_iterator);
class!(NO_REWIND_ITERATOR, "NoRewindIterator", Some("IteratorIterator"), [], false, no_rewind_iterator);
class!(EMPTY_ITERATOR, "EmptyIterator", None, ["Iterator"], false, empty_iterator);
class!(APPEND_ITERATOR, "AppendIterator", Some("IteratorIterator"), [], false, append_iterator);
class!(RECURSIVE_ARRAY_ITERATOR, "RecursiveArrayIterator", Some("ArrayIterator"), ["RecursiveIterator"], false, recursive_array_iterator);

static CACHING_ITERATOR: ClassDef = ClassDef {
    parent: Some("IteratorIterator"),
    interfaces: &["ArrayAccess", "Countable", "Stringable"],
    methods: caching_iterator,
    constants: constants_of!("CachingIterator"),
    ..ClassDef::new("CachingIterator")
};

static RECURSIVE_ITERATOR_ITERATOR: ClassDef = ClassDef {
    interfaces: &["OuterIterator"],
    methods: recursive_iterator_iterator,
    constants: constants_of!("RecursiveIteratorIterator"),
    ..ClassDef::new("RecursiveIteratorIterator")
};

pub fn register() {
    for def in [
        &RECURSIVE_ITERATOR, &OUTER_ITERATOR, &SEEKABLE_ITERATOR, &ITERATOR_ITERATOR, &FILTER_ITERATOR, &CALLBACK_FILTER,
        &RECURSIVE_FILTER, &PARENT_ITERATOR, &RECURSIVE_CALLBACK_FILTER, &LIMIT_ITERATOR, &INFINITE_ITERATOR,
        &NO_REWIND_ITERATOR, &EMPTY_ITERATOR, &APPEND_ITERATOR, &RECURSIVE_ARRAY_ITERATOR, &CACHING_ITERATOR,
        &RECURSIVE_ITERATOR_ITERATOR,
    ] {
        super::insert(def);
    }
}
