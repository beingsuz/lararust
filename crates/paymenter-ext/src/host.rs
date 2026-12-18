use php_rt::{Error, Result, Value};

use crate::{base, http, orm, runtime::runtime};

pub use crate::classes::ClassEntry;
pub use crate::statics::{prop as static_prop, prop_cell as static_prop_cell, set_prop as static_prop_set, var as static_var};

thread_local! {
    static OUTPUT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn echo(text: &str) {
    let buffered = OUTPUT.with(|buffers| {
        let mut buffers = buffers.borrow_mut();
        match buffers.last_mut() {
            Some(top) => {
                php_rt::bytes::push(top, text);
                true
            }
            None => false,
        }
    });
    if buffered {
        return;
    }
    php_rt::sapi::write(text);
    if let Ok(rt) = runtime() {
        rt.echo(text);
    }
}

fn buffer_hook(data: &[u8]) -> bool {
    OUTPUT.with(|buffers| match buffers.try_borrow_mut() {
        Ok(mut buffers) => match buffers.last_mut() {
            Some(top) => {
                php_rt::bytes::push(top, &php_rt::bytes::from_bytes(data));
                true
            }
            None => false,
        },
        Err(_) => false,
    })
}

fn output_buffering(name: &str, full: bool) -> Option<Value> {
    OUTPUT.with(|buffers| output_buffering_in(&mut buffers.borrow_mut(), name, full))
}

fn buffer_status(buffers: &[String], full: bool) -> php_rt::Array {
    let entry = |level: usize| {
        let mut status = php_rt::Array::new();
        status.insert(Value::from("name"), Value::from("default output handler"));
        status.insert(Value::from("type"), Value::Int(0));
        status.insert(Value::from("flags"), Value::Int(112));
        status.insert(Value::from("level"), Value::Int(level as i64));
        status.insert(Value::from("chunk_size"), Value::Int(0));
        status.insert(Value::from("buffer_size"), Value::Int(16384));
        status.insert(Value::from("buffer_used"), Value::Int(php_rt::bytes::byte_len(&buffers[level]) as i64));
        Value::from(status)
    };
    let mut out = php_rt::Array::new();
    if full {
        for level in 0..buffers.len() {
            out.push(entry(level));
        }
    } else if let Some(top) = buffers.len().checked_sub(1) {
        if let Value::Array(fields) = entry(top) {
            out = (*fields).clone();
        }
    }
    out
}

fn output_buffering_in(buffers: &mut Vec<String>, name: &str, full: bool) -> Option<Value> {
    Some(match name {
        "ob_start" => {
            buffers.push(String::new());
            Value::Bool(true)
        }
        "ob_get_clean" => buffers.pop().map_or(Value::Bool(false), Value::Str),
        "ob_get_contents" => buffers.last().cloned().map_or(Value::Bool(false), Value::Str),
        "ob_end_clean" => Value::Bool(buffers.pop().is_some()),
        "ob_clean" => match buffers.last_mut() {
            Some(top) => {
                top.clear();
                Value::Bool(true)
            }
            None => Value::Bool(false),
        },
        "ob_get_length" => buffers.last().map_or(Value::Bool(false), |top| Value::Int(php_rt::bytes::byte_len(top) as i64)),
        "ob_get_level" => Value::Int(buffers.len() as i64),
        "ob_flush" => {
            let Some(top) = buffers.pop() else { return Some(Value::Bool(false)) };
            match buffers.last_mut() {
                Some(outer) => php_rt::bytes::push(outer, &top),
                None => php_rt::sapi::write(&top),
            }
            buffers.push(String::new());
            Value::Bool(true)
        }
        "ob_get_status" => Value::from(buffer_status(buffers, full)),
        "ob_end_flush" | "ob_get_flush" => {
            let Some(top) = buffers.pop() else { return Some(Value::Bool(false)) };
            match buffers.last_mut() {
                Some(outer) => php_rt::bytes::push(outer, &top),
                None => php_rt::sapi::write(&top),
            }
            if name == "ob_get_flush" { Value::Str(top) } else { Value::Bool(true) }
        }
        _ => return None,
    })
}

pub fn instance_of(value: &Value, class: &str) -> bool {
    match value {
        Value::Object(o) => o.instance_of(class) || crate::classes::is_subclass(o.class(), class) || php_rt::class::is_a(o.class(), class),
        _ => false,
    }
}

pub fn to_object(value: Value) -> Value {
    php_rt::class::cast_object(value)
}

pub async fn function(name: &str, args: Vec<Value>) -> Result<Value> {
    let args = if php_rt::named::has_named(&args) {
        php_rt::reflection::order_named_function(name, Value::from(php_rt::named::merge(&args))).await?
    } else {
        args
    };
    if let Some(defined) = crate::classes::function(name) {
        return defined(args).await;
    }
    let name = name.trim_start_matches('\\');
    let name = if name.contains('\\') { name.rsplit('\\').next().unwrap_or(name) } else { name };
    if php_rt::builtins::is_known_function(name) {
        return php_rt::builtins::dispatch(name, args).await;
    }
    if let Some(result) = output_buffering(name, args.first().is_some_and(Value::truthy)) {
        return Ok(result);
    }
    match name {
        "abort" => {
            let status = args.first().map(Value::to_int).unwrap_or(500);
            let message = args.get(1).map(Value::to_php_string).unwrap_or_default();
            return Err(Error::Abort { status: u16::try_from(status).unwrap_or(500), message });
        }
        "abort_if" | "abort_unless" => {
            let condition = args.first().is_some_and(Value::truthy);
            if condition == (name == "abort_if") {
                let rest = args.into_iter().skip(1).collect();
                return Box::pin(function("abort", rest)).await;
            }
            return Ok(Value::Null);
        }
        "report" | "logger" | "info" | "dump" => return Ok(Value::Null),
        _ => {}
    }
    if let Some(result) = Box::pin(crate::paymenter::function(name, args.clone())).await {
        return result;
    }
    if let Some(result) = crate::helpers::function(name, args.clone()).await {
        return result;
    }
    if let Some(result) = runtime()?.function(name, args).await {
        return result;
    }
    Err(Error::of("Error", format!("Call to undefined function {name}()")))
}

pub async fn function_named(name: &str, args: Value) -> Result<Value> {
    let ordered = php_rt::reflection::order_named_function(name, args).await?;
    function(name, ordered).await
}

fn facade_alias(class: &str) -> &str {
    match class {
        "Str" => "Illuminate\\Support\\Str",
        "Arr" => "Illuminate\\Support\\Arr",
        "Carbon" => "Carbon\\Carbon",
        "Http" => "Illuminate\\Support\\Facades\\Http",
        "Route" => "Illuminate\\Support\\Facades\\Route",
        "Crypt" => "Illuminate\\Support\\Facades\\Crypt",
        other => other,
    }
}

pub async fn scoped_call(ctx: &php_rt::Ctx, class: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    let class = class.trim_start_matches('\\');
    if php_rt::class::class(class).is_some()
        && let Some(info) = php_rt::class::find_method(class, method)
        && !info.is_static
        && let Value::Object(o) = &ctx.this
        && php_rt::class::is_a(o.class(), class)
    {
        return php_rt::class::call_in(ctx, class, method, args).await;
    }
    static_call(class, method, args).await
}

pub async fn scoped_call_refs(ctx: &php_rt::Ctx, class: &str, method: &str, args: Vec<Value>) -> Result<(Value, Vec<Value>, Vec<bool>)> {
    let class = class.trim_start_matches('\\');
    let resolved = php_rt::class::class(class).and_then(|def| {
        let entry = php_rt::class::ref_entry(def.name, method)?;
        let info = php_rt::class::find_method(def.name, method)?;
        Some((def, entry, info))
    });
    let Some((def, entry, info)) = resolved else {
        let count = args.len();
        let result = scoped_call(ctx, class, method, args.clone()).await?;
        return Ok((result, args, vec![false; count]));
    };
    let mask = php_rt::class::ref_mask(def.name, method, args.len());
    let inside = !info.is_static && matches!(&ctx.this, Value::Object(o) if php_rt::class::is_a(o.class(), def.name));
    let call_ctx = if inside {
        php_rt::Ctx { this: ctx.this.clone(), class: info.class, static_class: ctx.static_class.clone() }
    } else {
        php_rt::Ctx::for_static(info.class, def.name)
    };
    let (result, args) = entry(call_ctx, args).await?;
    Ok((result, args, mask))
}

pub async fn call_parent(ctx: &php_rt::Ctx, parent: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    if php_rt::class::class(parent).is_some() {
        if php_rt::class::find_method(parent, method).is_none() && method.eq_ignore_ascii_case("__construct") {
            return Ok(Value::Null);
        }
        return php_rt::class::call_in(ctx, parent, method, args).await;
    }
    parent_call(&ctx.this, parent, method, args).await
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    let class = facade_alias(class.trim_start_matches('\\'));
    if php_rt::class::class(class).is_some() {
        return php_rt::class::call_static(class, method, args).await;
    }
    if let Some(result) = http::static_call(class, method, args.clone()).await {
        return result;
    }
    if let Some(result) = orm::static_call(class, method, args.clone()).await {
        return result;
    }
    if let Some(result) = Box::pin(crate::paymenter::static_call(class, method, args.clone())).await {
        return result;
    }
    if let Some(result) = crate::helpers::static_call(class, method, args.clone()).await {
        return result;
    }
    if let Some(entry) = crate::classes::lookup(class) {
        return (entry.static_call)(method.to_owned(), args).await;
    }
    if let Some(result) = runtime()?.static_call(class, method, args).await {
        return result;
    }
    Err(Error::of("Error", format!("Class \"{class}\" not found or has no static method {method}()")))
}

pub async fn parent_call(this: &Value, parent: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    let parent = parent.trim_start_matches('\\');
    if let Some(result) = base::call(this, parent, method, args.clone()).await {
        return result;
    }
    if let Some(result) = orm::parent_call(this, parent, method, args.clone()).await {
        return result;
    }
    let class = this.object().map(|o| o.class().to_owned()).unwrap_or_default();
    Err(Error::of(
        "BadMethodCallException",
        format!("Call to undefined method {class}::{method}()"),
    ))
}

pub async fn class_const(class: &str, name: &str) -> Result<Value> {
    let class = class.trim_start_matches('\\');
    if let Some(value) = php_rt::class::class_constant(class, name).await? {
        return Ok(value);
    }
    for candidate in crate::classes::ancestry(class) {
        if let Some(entry) = crate::classes::lookup(&candidate)
            && let Some(value) = (entry.constant)(name.to_owned()).await?
        {
            return Ok(value);
        }
    }
    if let Some(result) = runtime()?.class_const(class, name).await {
        return result;
    }
    Err(Error::of("Error", format!("Undefined constant {class}::{name}")))
}

pub async fn new_object(class: &str, args: Vec<Value>) -> Result<Value> {
    let class = class.trim_start_matches('\\');
    if php_rt::class::class(class).is_some() {
        return php_rt::class::instantiate(class, args).await;
    }
    if let Some(result) = orm::new_object(class, args.clone()).await {
        return result;
    }
    if let Some(result) = crate::paymenter::new_object(class, args.clone()).await {
        return result;
    }
    if let Some(result) = crate::helpers::new_object(class, args.clone()).await {
        return result;
    }
    if let Some(result) = crate::classes::create(class, args.clone()).await {
        return result;
    }
    let short = class.rsplit('\\').next().unwrap_or(class);
    if short.ends_with("Exception") || short.ends_with("Error") || short == "Throwable" {
        return Value::try_new_exception(class, args);
    }
    if let Some(result) = runtime()?.new_object(class, args).await {
        return result;
    }
    Err(Error::of("Error", format!("Class \"{class}\" not found")))
}

pub fn constant(name: &str) -> Value {
    let bare = name.rsplit('\\').next().unwrap_or(name);
    if let Some(value) = php_rt::builtins::runtime::user_constant(name).or_else(|| php_rt::builtins::runtime::user_constant(bare)) {
        return value;
    }
    if let Some(value) = php_rt::builtins::crypto_string_constant(bare) {
        return Value::from(value);
    }
    let builtin = match bare {
        "PHP_VERSION" => Some(Value::from("8.4.28")),
        "PHP_MAJOR_VERSION" => Some(Value::Int(8)),
        "PHP_MINOR_VERSION" => Some(Value::Int(4)),
        "PHP_RELEASE_VERSION" => Some(Value::Int(28)),
        "PHP_VERSION_ID" => Some(Value::Int(80428)),
        "PHP_OS" => Some(Value::from("Linux")),
        "PHP_OS_FAMILY" => Some(Value::from("Linux")),
        "DIRECTORY_SEPARATOR" => Some(Value::from("/")),
        "PATH_SEPARATOR" => Some(Value::from(":")),
        "PHP_SAPI" => Some(Value::from(php_rt::sapi::name())),
        "PHP_BINARY" => Some(Value::from("/usr/local/bin/php")),
        "PHP_FLOAT_MAX" => Some(Value::Float(f64::MAX)),
        "PHP_FLOAT_MIN" => Some(Value::Float(f64::MIN_POSITIVE)),
        "PHP_FLOAT_DIG" => Some(Value::Int(15)),
        "PHP_MAXPATHLEN" => Some(Value::Int(4096)),
        "LC_ALL" => Some(Value::Int(6)),
        "LC_NUMERIC" => Some(Value::Int(4)),
        "LC_CTYPE" => Some(Value::Int(0)),
        "E_DEPRECATED" => Some(Value::Int(8192)),
        "E_USER_DEPRECATED" => Some(Value::Int(16384)),
        "E_USER_ERROR" => Some(Value::Int(256)),
        "E_USER_WARNING" => Some(Value::Int(512)),
        "E_USER_NOTICE" => Some(Value::Int(1024)),
        "E_STRICT" => Some(Value::Int(2048)),
        "E_PARSE" => Some(Value::Int(4)),
        "E_CORE_ERROR" => Some(Value::Int(16)),
        "E_COMPILE_ERROR" => Some(Value::Int(64)),
        "E_RECOVERABLE_ERROR" => Some(Value::Int(4096)),
        "EXTR_OVERWRITE" => Some(Value::Int(0)),
        "EXTR_SKIP" => Some(Value::Int(1)),
        "SEEK_SET" => Some(Value::Int(0)),
        "SEEK_CUR" => Some(Value::Int(1)),
        "SEEK_END" => Some(Value::Int(2)),
        "LOCK_SH" => Some(Value::Int(1)),
        "LOCK_EX" => Some(Value::Int(2)),
        "LOCK_UN" => Some(Value::Int(3)),
        "FILE_APPEND" => Some(Value::Int(8)),
        "FILE_IGNORE_NEW_LINES" => Some(Value::Int(2)),
        "FILE_SKIP_EMPTY_LINES" => Some(Value::Int(4)),
        "FILE_USE_INCLUDE_PATH" => Some(Value::Int(1)),
        "GLOB_BRACE" => Some(Value::Int(1024)),
        "GLOB_ONLYDIR" => Some(Value::Int(8192)),
        "GLOB_MARK" => Some(Value::Int(2)),
        "GLOB_NOSORT" => Some(Value::Int(4)),
        "PATHINFO_DIRNAME" => Some(Value::Int(1)),
        "PATHINFO_BASENAME" => Some(Value::Int(2)),
        "PATHINFO_EXTENSION" => Some(Value::Int(4)),
        "PATHINFO_FILENAME" => Some(Value::Int(8)),
        "MB_CASE_UPPER" => Some(Value::Int(0)),
        "MB_CASE_LOWER" => Some(Value::Int(1)),
        "MB_CASE_TITLE" => Some(Value::Int(2)),
        "LIBXML_NOERROR" => Some(Value::Int(32)),
        "STDIN" | "STDOUT" | "STDERR" => Some(Value::from(bare.to_ascii_lowercase())),
        "PASSWORD_DEFAULT" | "PASSWORD_BCRYPT" | "PASSWORD_ARGON2I" | "PASSWORD_ARGON2ID" | "PASSWORD_ARGON2_PROVIDER" => {
            php_rt::builtins::password_string_constant(bare).map(Value::from)
        }
        _ => None,
    };
    if let Some(value) = builtin {
        return value;
    }
    runtime().ok().and_then(|rt| rt.constant(name)).unwrap_or_else(|| Value::Str(bare.to_owned()))
}

type OnceEntry = (std::sync::Weak<dyn php_rt::Object>, usize, String, Value);

thread_local! {
    static ONCE: std::cell::RefCell<Vec<OnceEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn reset_request() {
    ONCE.with(|once| once.borrow_mut().clear());
}

pub async fn once(this: &Value, site: &str, callback: Value) -> Result<Value> {
    let (weak, address) = match this {
        Value::Object(o) => (std::sync::Arc::downgrade(&o.0), std::sync::Arc::as_ptr(&o.0) as *const () as usize),
        _ => (std::sync::Weak::<crate::paymenter::Opaque>::new() as std::sync::Weak<dyn php_rt::Object>, 0),
    };
    let known = ONCE.with(|once| {
        once.borrow()
            .iter()
            .find(|(w, a, s, _)| *a == address && s == site && (address == 0 || w.upgrade().is_some()))
            .map(|(_, _, _, v)| v.clone())
    });
    if let Some(value) = known {
        return Ok(value);
    }
    let value = php_rt::invoke(&callback, vec![]).await?;
    ONCE.with(|once| once.borrow_mut().push((weak, address, site.to_owned(), value.clone())));
    Ok(value)
}

pub fn define_function(name: &str, function: crate::classes::Constructor) {
    crate::classes::register_function(name, function);
}

pub fn define_function_refs(name: &str, function: crate::classes::RefFunction, positions: &'static [usize]) {
    crate::classes::register_function_refs(name, function, positions);
}

pub async fn function_refs(name: &str, args: Vec<Value>) -> Result<(Value, Vec<Value>, Vec<bool>)> {
    if let Some((entry, positions)) = crate::classes::ref_function(name) {
        let mask = (0..args.len()).map(|i| positions.contains(&i)).collect();
        let (result, args) = entry(args).await?;
        return Ok((result, args, mask));
    }
    let count = args.len();
    let result = function(name, args.clone()).await?;
    Ok((result, args, vec![false; count]))
}

pub async fn require_once(path: &str) -> Result<Value> {
    let key = php_rt::sapi::root();
    let relative = path.strip_prefix(&format!("{key}/")).unwrap_or(path).trim_start_matches('/').to_owned();
    if !php_rt::sapi::mark_required(&relative) {
        return Ok(Value::Bool(true));
    }
    require_file(path).await
}

pub async fn require_file(path: &str) -> Result<Value> {
    match crate::classes::file(path) {
        Some(run) => run(vec![]).await,
        None => match interpretable(path) {
            Some(found) => php_interp::run_file(&found, php_rt::VarTable::including_ctx(), php_rt::VarTable::current_or_new()).await,
            None => Err(Error::of("Error", format!("Failed opening required '{path}': no translated file matches"))),
        },
    }
}

fn interpretable(path: &str) -> Option<String> {
    if php_interp::is_file(path) {
        return Some(path.to_owned());
    }
    let rooted = format!("{}/{}", php_rt::sapi::root(), path.trim_start_matches('/'));
    php_interp::is_file(&rooted).then_some(rooted)
}

pub async fn eval(ctx: &php_rt::Ctx, vars: &php_rt::VarTable, code: &str) -> Result<Value> {
    php_interp::eval(code, ctx.clone(), vars.clone()).await
}

const INTERP_HOST: php_interp::Host = php_interp::Host {
    function: |name, args| Box::pin(async move { function(&name, args).await }),
    function_named: |name, args| Box::pin(async move { function_named(&name, args).await }),
    function_refs: |name, args| Box::pin(async move { function_refs(&name, args).await }),
    scoped_call: |ctx, class, method, args| Box::pin(async move { scoped_call(&ctx, &class, &method, args).await }),
    scoped_call_refs: |ctx, class, method, args| Box::pin(async move { scoped_call_refs(&ctx, &class, &method, args).await }),
    call_parent: |ctx, parent, method, args| Box::pin(async move { call_parent(&ctx, &parent, &method, args).await }),
    class_const: |class, name| Box::pin(async move { class_const(&class, &name).await }),
    new_object: |class, args| Box::pin(async move { new_object(&class, args).await }),
    constant,
    echo,
    instance_of,
    to_object,
    require: |ctx, vars, path, once| {
        Box::pin(async move {
            if once {
                require_once_in(&ctx, &vars, &path).await
            } else {
                require_file_in(&ctx, &vars, &path).await
            }
        })
    },
};

fn foreign(this: Value, parent: String, method: String, args: Vec<Value>) -> php_rt::BoxFuture<'static, Option<Result<Value>>> {
    Box::pin(async move {
        if let Some(result) = base::call(&this, &parent, &method, args.clone()).await {
            return Some(result);
        }
        orm::parent_call(&this, &parent, &method, args).await
    })
}

pub fn install_hooks() {
    php_rt::class::set_foreign_hook(foreign);
    php_rt::sapi::set_output_hook(buffer_hook);
    php_interp::set_host(INTERP_HOST);
}

pub async fn require_file_in(ctx: &php_rt::Ctx, vars: &php_rt::VarTable, path: &str) -> Result<Value> {
    vars.push_including();
    php_rt::VarTable::push_including_ctx(ctx);
    let result = require_file(path).await;
    php_rt::VarTable::pop_including_ctx();
    php_rt::VarTable::pop_including();
    result
}

pub async fn require_once_in(ctx: &php_rt::Ctx, vars: &php_rt::VarTable, path: &str) -> Result<Value> {
    vars.push_including();
    php_rt::VarTable::push_including_ctx(ctx);
    let result = require_once(path).await;
    php_rt::VarTable::pop_including_ctx();
    php_rt::VarTable::pop_including();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use php_rt::class::block_on;

    fn call(name: &str, args: Vec<Value>) -> Value {
        block_on(function(name, args)).expect("call")
    }

    #[test]
    fn builtin_output_lands_in_active_buffers() {
        install_hooks();
        call("ob_start", vec![]);
        call("var_dump", vec![Value::Int(1)]);
        call("printf", vec![Value::from("%s!"), Value::from("hi")]);
        assert_eq!(call("ob_get_length", vec![]).to_int(), 10);
        assert_eq!(call("ob_get_contents", vec![]).to_php_string(), "int(1)\nhi!");
        assert!(call("ob_clean", vec![]).truthy());
        assert_eq!(call("ob_get_length", vec![]).to_int(), 0);
        assert_eq!(call("ob_get_clean", vec![]).to_php_string(), "");
        assert!(!call("ob_clean", vec![]).truthy());
        assert!(!call("ob_get_length", vec![]).truthy());
    }
}
