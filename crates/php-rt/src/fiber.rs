use crate::class::{ClassDef, MethodInfo, Visibility, insert_class, put};
use crate::{Error, Result, Value, arg};

fn fiber(name: &str) -> Option<MethodInfo> {
    let func: crate::class::MethodFn = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            put(&ctx.this, "__callback", arg(&args, 0));
            Ok(Value::Null)
        }),
        "start" => |ctx, args| Box::pin(async move {
            if ctx.this.prop("__started").truthy() {
                return Err(Error::of("FiberError", "Cannot start a fiber that has already been started"));
            }
            put(&ctx.this, "__started", Value::Bool(true));
            let result = crate::invoke(&ctx.this.prop("__callback"), args).await;
            put(&ctx.this, "__terminated", Value::Bool(true));
            put(&ctx.this, "__return", result?);
            Ok(Value::Null)
        }),
        "getcurrent" => |_, _| Box::pin(async move { Ok(Value::Null) }),
        "suspend" => |_, _| Box::pin(async move { Err(Error::of("FiberError", "Cannot suspend outside of fiber")) }),
        "resume" | "throw" => |_, _| Box::pin(async move { Err(Error::of("FiberError", "Cannot resume a fiber that is not suspended")) }),
        "getreturn" => |ctx, _| Box::pin(async move {
            if !ctx.this.prop("__terminated").truthy() {
                return Err(Error::of("FiberError", "Cannot get fiber return value: The fiber has not returned"));
            }
            Ok(ctx.this.prop("__return"))
        }),
        "isstarted" => |ctx, _| Box::pin(async move { Ok(Value::Bool(ctx.this.prop("__started").truthy())) }),
        "isterminated" => |ctx, _| Box::pin(async move { Ok(Value::Bool(ctx.this.prop("__terminated").truthy())) }),
        "issuspended" | "isrunning" => |_, _| Box::pin(async move { Ok(Value::Bool(false)) }),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: matches!(name, "getcurrent" | "suspend"), visibility: Visibility::Public, class: "Fiber" })
}

static FIBER: ClassDef = ClassDef { is_final: true, methods: fiber, ..ClassDef::new("Fiber") };

pub fn register() {
    insert_class(&FIBER);
}
