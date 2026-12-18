use std::sync::RwLock;

use php_rt::{BoxFuture, Ctx, Error, Result, Value, VarTable};

pub type Fut<T> = BoxFuture<'static, Result<T>>;
pub type Refs = (Value, Vec<Value>, Vec<bool>);

#[derive(Clone, Copy)]
pub struct Host {
    pub function: fn(String, Vec<Value>) -> Fut<Value>,
    pub function_named: fn(String, Value) -> Fut<Value>,
    pub function_refs: fn(String, Vec<Value>) -> Fut<Refs>,
    pub scoped_call: fn(Ctx, String, String, Vec<Value>) -> Fut<Value>,
    pub scoped_call_refs: fn(Ctx, String, String, Vec<Value>) -> Fut<Refs>,
    pub call_parent: fn(Ctx, String, String, Vec<Value>) -> Fut<Value>,
    pub class_const: fn(String, String) -> Fut<Value>,
    pub new_object: fn(String, Vec<Value>) -> Fut<Value>,
    pub constant: fn(&str) -> Value,
    pub echo: fn(&str),
    pub instance_of: fn(&Value, &str) -> bool,
    pub to_object: fn(Value) -> Value,
    pub require: fn(Ctx, VarTable, String, bool) -> Fut<Value>,
}

static HOST: RwLock<Option<Host>> = RwLock::new(None);

pub fn set_host(host: Host) {
    *HOST.write().expect("interp host") = Some(host);
}

pub(crate) fn host() -> Host {
    HOST.read().expect("interp host").unwrap_or(DEFAULT)
}

const DEFAULT: Host = Host {
    function: |name, args| Box::pin(async move { php_rt::invoke(&Value::from(name), args).await }),
    function_named: |name, args| {
        Box::pin(async move {
            let ordered = php_rt::reflection::order_named_function(&name, args).await?;
            php_rt::invoke(&Value::from(name), ordered).await
        })
    },
    function_refs: |name, args| {
        Box::pin(async move {
            let count = args.len();
            let result = php_rt::invoke(&Value::from(name), args.clone()).await?;
            Ok((result, args, vec![false; count]))
        })
    },
    scoped_call: |ctx, class, method, args| {
        Box::pin(async move {
            if let Some(info) = php_rt::class::find_method(&class, &method)
                && !info.is_static
                && matches!(&ctx.this, Value::Object(o) if php_rt::class::is_a(o.class(), &class))
            {
                return php_rt::class::call_in(&ctx, &class, &method, args).await;
            }
            php_rt::class::call_static(&class, &method, args).await
        })
    },
    scoped_call_refs: |ctx, class, method, args| {
        Box::pin(async move {
            let count = args.len();
            let result = (DEFAULT.scoped_call)(ctx, class, method, args.clone()).await?;
            Ok((result, args, vec![false; count]))
        })
    },
    call_parent: |ctx, parent, method, args| Box::pin(async move { php_rt::class::call_in(&ctx, &parent, &method, args).await }),
    class_const: |class, name| {
        Box::pin(async move {
            php_rt::class::class_constant(&class, &name)
                .await?
                .ok_or_else(|| Error::of("Error", format!("Undefined constant {class}::{name}")))
        })
    },
    new_object: |class, args| {
        Box::pin(async move {
            if php_rt::class::class(&class).is_some() {
                return php_rt::class::instantiate(&class, args).await;
            }
            Value::try_new_exception(&class, args)
        })
    },
    constant: |name| {
        let bare = name.rsplit('\\').next().unwrap_or(name);
        php_rt::builtins::runtime::user_constant(name)
            .or_else(|| php_rt::builtins::runtime::user_constant(bare))
            .unwrap_or_else(|| Value::from(bare))
    },
    echo: php_rt::sapi::write,
    instance_of: |value, class| match value {
        Value::Object(o) => o.instance_of(class) || php_rt::class::is_a(o.class(), class),
        _ => false,
    },
    to_object: php_rt::class::cast_object,
    require: |ctx, vars, path, once| {
        Box::pin(async move {
            if once && !php_rt::sapi::mark_required(&crate::absolute(&path)) {
                return Ok(Value::Bool(true));
            }
            vars.push_including();
            VarTable::push_including_ctx(&ctx);
            let result = crate::run_file(&path, ctx, vars).await;
            VarTable::pop_including_ctx();
            VarTable::pop_including();
            result
        })
    },
};
