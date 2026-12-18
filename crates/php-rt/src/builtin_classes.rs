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
        put(&ctx.this, "message", Value::Str(arg(&args, 0).to_php_string()));
        put(&ctx.this, "code", Value::Int(arg(&args, 1).to_int()));
        put(&ctx.this, "previous", arg(&args, 2));
        Ok(Value::Null)
    })
}

fn construct_error_exception(ctx: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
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
subclass!(TYPE_ERROR, "TypeError", "Error");
subclass!(ARGUMENT_COUNT, "ArgumentCountError", "TypeError");
subclass!(VALUE_ERROR, "ValueError", "Error");
subclass!(ARITHMETIC, "ArithmeticError", "Error");
subclass!(DIVISION_BY_ZERO, "DivisionByZeroError", "ArithmeticError");
subclass!(UNHANDLED_MATCH, "UnhandledMatchError", "Error");

static ONCE: Once = Once::new();

pub fn ensure() {
    ONCE.call_once(|| {
        for def in [
            &THROWABLE, &STRINGABLE, &TRAVERSABLE, &ITERATOR, &ITERATOR_AGGREGATE, &ARRAY_ACCESS, &COUNTABLE,
            &JSON_SERIALIZABLE, &UNIT_ENUM, &BACKED_ENUM, &EXCEPTION, &ERROR, &ERROR_EXCEPTION, &LOGIC,
            &BAD_FUNCTION_CALL, &BAD_METHOD_CALL, &DOMAIN, &INVALID_ARGUMENT, &LENGTH, &OUT_OF_RANGE, &RUNTIME,
            &OUT_OF_BOUNDS, &OVERFLOW, &RANGE, &UNDERFLOW, &UNEXPECTED_VALUE, &JSON, &TYPE_ERROR,
            &ARGUMENT_COUNT, &VALUE_ERROR, &ARITHMETIC, &DIVISION_BY_ZERO, &UNHANDLED_MATCH,
        ] {
            insert_class(def);
        }
    });
}
