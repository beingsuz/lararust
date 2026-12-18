use std::sync::Once;

use crate::class::{ClassDef, Ctx, MethodInfo, Visibility, insert_class, put};
use crate::object::BoxFuture;
use crate::{Result, Value, arg};

fn this_prop(ctx: &Ctx, name: &str) -> Value {
    ctx.this.prop(name)
}

fn construct(ctx: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        crate::exception::validate_exception_args(ctx.class, &args)?;
        crate::exception::trace(&ctx.static_class, &arg(&args, 0).to_php_string());
        put(&ctx.this, "message", Value::Str(arg(&args, 0).to_php_string()));
        put(&ctx.this, "code", Value::Int(arg(&args, 1).to_int()));
        put(&ctx.this, "previous", arg(&args, 2));
        Ok(Value::Null)
    })
}

fn construct_error_exception(ctx: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        crate::exception::trace(&ctx.static_class, &arg(&args, 0).to_php_string());
        put(&ctx.this, "message", Value::Str(arg(&args, 0).to_php_string()));
        put(&ctx.this, "code", Value::Int(arg(&args, 1).to_int()));
        put(&ctx.this, "severity", if args.len() > 2 { arg(&args, 2) } else { Value::Int(1) });
        if args.len() > 3 && !arg(&args, 3).is_null() {
            put(&ctx.this, "file", arg(&args, 3));
        }
        if args.len() > 4 && !arg(&args, 4).is_null() {
            put(&ctx.this, "line", arg(&args, 4));
        }
        put(&ctx.this, "previous", arg(&args, 5));
        Ok(Value::Null)
    })
}

fn getter(name: &'static str) -> fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    match name {
        "message" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "message")) }),
        "code" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "code")) }),
        "previous" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "previous")) }),
        "file" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "file")) }),
        "line" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "line")) }),
        "severity" => |ctx, _| Box::pin(async move { Ok(this_prop(&ctx, "severity")) }),
        "trace" => |_, _| Box::pin(async { Ok(Value::from(Vec::<Value>::new())) }),
        _ => |_, _| Box::pin(async { Ok(Value::Str(String::new())) }),
    }
}

fn to_string(ctx: Ctx, _: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        let class = ctx.this.object().map(|o| o.class().to_owned()).unwrap_or_default();
        Ok(Value::Str(format!("{class}: {}", this_prop(&ctx, "message").to_php_string())))
    })
}

fn method(func: fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<Value>>, class: &'static str) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

fn throwable_methods(name: &str, class: &'static str) -> Option<MethodInfo> {
    match name {
        "__construct" => method(construct, class),
        "getmessage" => method(getter("message"), class),
        "getcode" => method(getter("code"), class),
        "getprevious" => method(getter("previous"), class),
        "getfile" => method(getter("file"), class),
        "getline" => method(getter("line"), class),
        "gettrace" => method(getter("trace"), class),
        "gettraceasstring" => method(getter("traceAsString"), class),
        "__tostring" => method(to_string, class),
        _ => None,
    }
}

fn exception_methods(name: &str) -> Option<MethodInfo> {
    throwable_methods(name, "Exception")
}

fn error_methods(name: &str) -> Option<MethodInfo> {
    throwable_methods(name, "Error")
}

fn error_exception_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => method(construct_error_exception, "ErrorException"),
        "getseverity" => method(getter("severity"), "ErrorException"),
        _ => None,
    }
}

fn init_throwable(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        put(&this, "message", Value::Str(String::new()));
        put(&this, "code", Value::Int(0));
        put(&this, "file", Value::Str(String::new()));
        put(&this, "line", Value::Int(0));
        put(&this, "previous", Value::Null);
        Ok(())
    })
}

macro_rules! interface {
    ($ident:ident, $name:literal $(, $parent:literal)*) => {
        static $ident: ClassDef = ClassDef {
            is_interface: true,
            interfaces: &[$($parent),*],
            ..ClassDef::new($name)
        };
    };
}

macro_rules! subclass {
    ($ident:ident, $name:literal, $parent:literal) => {
        static $ident: ClassDef = ClassDef { parent: Some($parent), ..ClassDef::new($name) };
    };
}

interface!(THROWABLE, "Throwable", "Stringable");
interface!(STRINGABLE, "Stringable");
interface!(TRAVERSABLE, "Traversable");
interface!(ITERATOR, "Iterator", "Traversable");
interface!(ITERATOR_AGGREGATE, "IteratorAggregate", "Traversable");
interface!(ARRAY_ACCESS, "ArrayAccess");
interface!(COUNTABLE, "Countable");
interface!(JSON_SERIALIZABLE, "JsonSerializable");
interface!(UNIT_ENUM, "UnitEnum");
interface!(BACKED_ENUM, "BackedEnum", "UnitEnum");

static EXCEPTION: ClassDef = ClassDef {
    interfaces: &["Throwable"],
    methods: exception_methods,
    init_props: Some(init_throwable),
    ..ClassDef::new("Exception")
};

static ERROR: ClassDef = ClassDef {
    interfaces: &["Throwable"],
    methods: error_methods,
    init_props: Some(init_throwable),
    ..ClassDef::new("Error")
};

static ERROR_EXCEPTION: ClassDef = ClassDef {
    parent: Some("Exception"),
    methods: error_exception_methods,
    ..ClassDef::new("ErrorException")
};

subclass!(LOGIC, "LogicException", "Exception");
subclass!(BAD_FUNCTION_CALL, "BadFunctionCallException", "LogicException");
subclass!(BAD_METHOD_CALL, "BadMethodCallException", "BadFunctionCallException");
subclass!(DOMAIN, "DomainException", "LogicException");
subclass!(INVALID_ARGUMENT, "InvalidArgumentException", "LogicException");
subclass!(LENGTH, "LengthException", "LogicException");
subclass!(OUT_OF_RANGE, "OutOfRangeException", "LogicException");
subclass!(RUNTIME, "RuntimeException", "Exception");
subclass!(OUT_OF_BOUNDS, "OutOfBoundsException", "RuntimeException");
subclass!(OVERFLOW, "OverflowException", "RuntimeException");
subclass!(RANGE, "RangeException", "RuntimeException");
subclass!(UNDERFLOW, "UnderflowException", "RuntimeException");
subclass!(UNEXPECTED_VALUE, "UnexpectedValueException", "RuntimeException");
subclass!(JSON, "JsonException", "Exception");
subclass!(REQUEST_PARSE_BODY, "RequestParseBodyException", "Exception");
subclass!(TYPE_ERROR, "TypeError", "Error");
subclass!(ARGUMENT_COUNT, "ArgumentCountError", "TypeError");
subclass!(VALUE_ERROR, "ValueError", "Error");
subclass!(ARITHMETIC, "ArithmeticError", "Error");
subclass!(DIVISION_BY_ZERO, "DivisionByZeroError", "ArithmeticError");
subclass!(UNHANDLED_MATCH, "UnhandledMatchError", "Error");
subclass!(FIBER_ERROR, "FiberError", "Error");

static STD_CLASS: ClassDef = ClassDef::new("stdClass");

static ONCE: Once = Once::new();

pub fn ensure() {
    ONCE.call_once(|| {
        for def in [
            &THROWABLE, &STRINGABLE, &TRAVERSABLE, &ITERATOR, &ITERATOR_AGGREGATE, &ARRAY_ACCESS, &COUNTABLE,
            &JSON_SERIALIZABLE, &UNIT_ENUM, &BACKED_ENUM, &EXCEPTION, &ERROR, &ERROR_EXCEPTION, &LOGIC,
            &BAD_FUNCTION_CALL, &BAD_METHOD_CALL, &DOMAIN, &INVALID_ARGUMENT, &LENGTH, &OUT_OF_RANGE, &RUNTIME,
            &OUT_OF_BOUNDS, &OVERFLOW, &RANGE, &UNDERFLOW, &UNEXPECTED_VALUE, &JSON, &REQUEST_PARSE_BODY, &TYPE_ERROR,
            &ARGUMENT_COUNT, &VALUE_ERROR, &ARITHMETIC, &DIVISION_BY_ZERO, &UNHANDLED_MATCH, &FIBER_ERROR, &STD_CLASS,
        ] {
            insert_class(def);
        }
        crate::bound::register();
        crate::reflection::register();
        register_iterators();
        crate::weak::register();
        crate::fiber::register();
        crate::named::register();
        crate::builtins::serial::register();
        crate::datetime::register();
        crate::fs::register();
        crate::builtins::sodium::register();
        crate::dom::register();
        crate::intl::register();
    });
}

fn storage(ctx: &Ctx) -> Value {
    ctx.this.prop("__storage")
}

fn position(ctx: &Ctx) -> i64 {
    ctx.this.prop("__position").to_int()
}

fn array_iterator(name: &str) -> Option<MethodInfo> {
    let func: crate::class::MethodFn = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            put(&ctx.this, "__storage", if args.is_empty() { Value::from(Vec::<Value>::new()) } else { arg(&args, 0) });
            put(&ctx.this, "__position", Value::Int(0));
            Ok(Value::Null)
        }),
        "rewind" => |ctx, _| Box::pin(async move {
            put(&ctx.this, "__position", Value::Int(0));
            Ok(Value::Null)
        }),
        "valid" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool((position(&ctx) as usize) < storage(&ctx).as_array().map_or(0, |a| a.len())))
        }),
        "current" => |ctx, _| Box::pin(async move {
            Ok(storage(&ctx).as_array().and_then(|a| a.iter().nth(position(&ctx) as usize).map(|(_, v)| v.clone())).unwrap_or_default())
        }),
        "key" => |ctx, _| Box::pin(async move {
            Ok(storage(&ctx).as_array().and_then(|a| a.iter().nth(position(&ctx) as usize).map(|(k, _)| k.to_value())).unwrap_or_default())
        }),
        "next" => |ctx, _| Box::pin(async move {
            put(&ctx.this, "__position", Value::Int(position(&ctx) + 1));
            Ok(Value::Null)
        }),
        "seek" => |ctx, args| Box::pin(async move {
            let target = arg(&args, 0).to_int();
            if target < 0 || target as usize >= storage(&ctx).as_array().map_or(0, |a| a.len()) {
                return Err(crate::Error::of("OutOfBoundsException", format!("Seek position {target} is out of range")));
            }
            put(&ctx.this, "__position", Value::Int(target));
            Ok(Value::Null)
        }),
        "__serialize" => |ctx, _| Box::pin(async move {
            let members = crate::class::declared_props(&ctx.this).unwrap_or_else(|| Value::from(Vec::<Value>::new()));
            Ok(Value::from(vec![Value::Int(0), storage(&ctx), members, Value::Null]))
        }),
        "__unserialize" => |ctx, args| Box::pin(async move {
            let data = arg(&args, 0);
            let (flags, items, members) = (data.index(0), data.index(1), data.index(2));
            if !matches!(flags, Value::Int(_)) || !matches!(items, Value::Array(_) | Value::Object(_)) || !matches!(members, Value::Array(_)) {
                return Err(crate::Error::of("UnexpectedValueException", "Incomplete or ill-typed serialization data"));
            }
            put(&ctx.this, "__storage", items);
            put(&ctx.this, "__position", Value::Int(0));
            for (key, value) in members.to_array().iter() {
                put(&ctx.this, &key.to_string(), value.clone());
            }
            Ok(Value::Null)
        }),
        "count" => |ctx, _| Box::pin(async move { Ok(Value::Int(storage(&ctx).as_array().map_or(0, |a| a.len()) as i64)) }),
        "getarraycopy" => |ctx, _| Box::pin(async move { Ok(storage(&ctx)) }),
        "offsetget" => |ctx, args| Box::pin(async move { Ok(storage(&ctx).index(arg(&args, 0))) }),
        "offsetexists" => |ctx, args| Box::pin(async move { Ok(Value::Bool(storage(&ctx).as_array().is_some_and(|a| a.contains_key(&arg(&args, 0))))) }),
        "offsetset" => |ctx, args| Box::pin(async move {
            let mut items = storage(&ctx);
            crate::set_index(&mut items, Some(arg(&args, 0)).filter(|k| !k.is_null()), arg(&args, 1))?;
            put(&ctx.this, "__storage", items);
            Ok(Value::Null)
        }),
        "offsetunset" => |ctx, args| Box::pin(async move {
            let mut items = storage(&ctx);
            crate::unset_index(&mut items, arg(&args, 0))?;
            put(&ctx.this, "__storage", items);
            Ok(Value::Null)
        }),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class: "ArrayIterator" })
}

static ARRAY_ITERATOR: ClassDef = ClassDef {
    interfaces: &["SeekableIterator", "ArrayAccess", "Countable"],
    methods: array_iterator,
    ..ClassDef::new("ArrayIterator")
};

static ARRAY_OBJECT: ClassDef = ClassDef {
    parent: Some("ArrayIterator"),
    interfaces: &["IteratorAggregate"],
    methods: |name| match name {
        "getiterator" => Some(MethodInfo {
            func: |ctx, _| Box::pin(async move { crate::class::instantiate("ArrayIterator", vec![storage(&ctx)]).await }),
            is_static: false,
            visibility: Visibility::Public,
            class: "ArrayObject",
        }),
        _ => None,
    },
    ..ClassDef::new("ArrayObject")
};

pub fn register_iterators() {
    insert_class(&ARRAY_ITERATOR);
    insert_class(&ARRAY_OBJECT);
}
