use super::{arg, funcs, method, native};
use crate::class::{ClassDef, PropMeta, flags, instantiate, put};
use crate::{BoxFuture, Error, MethodInfo, Result, Value};

fn rename(error: Error, from: &str, to: &str) -> Error {
    match error {
        Error::Exception { class, message, .. } => match message.strip_prefix(from) {
            Some(rest) => Error::of(class, format!("{to}{rest}")),
            None => Error::of(class, message),
        },
        other => other,
    }
}

pub fn dir(args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        let word = if args.is_empty() { "at least 1 argument" } else { "at most 2 arguments" };
        return Err(Error::of("ArgumentCountError", format!("dir() expects {word}, {} given", args.len())));
    }
    let handle = funcs::opendir(&args[..1]).map_err(|e| rename(e, "opendir(", "dir("))?;
    if matches!(handle, Value::Bool(false)) {
        return Ok(handle);
    }
    let object: BoxFuture<'static, Result<Value>> = Box::pin(instantiate("Directory", Vec::new()));
    let object = crate::class::block_on(object)?;
    put(&object, "path", Value::Str(arg(args, 0).to_php_string()));
    put(&object, "handle", handle);
    Ok(object)
}

fn handle_of(this: &Value) -> Vec<Value> {
    vec![this.prop("handle")]
}

fn directory_methods(name: &str) -> Option<MethodInfo> {
    let f: crate::class::MethodFn = match name {
        "read" => native!(|ctx, _a| funcs::readdir(&handle_of(&ctx.this))),
        "rewind" => native!(|ctx, _a| funcs::rewinddir(&handle_of(&ctx.this))),
        "close" => native!(|ctx, _a| funcs::closedir(&handle_of(&ctx.this))),
        _ => return None,
    };
    method("Directory", f)
}

static DIRECTORY: ClassDef = ClassDef {
    methods: directory_methods,
    method_names: &["close", "rewind", "read"],
    property_names: &["path", "handle"],
    properties: &[
        PropMeta::new("path", flags::PUBLIC | flags::READONLY, Some("string")),
        PropMeta::new("handle", flags::PUBLIC | flags::READONLY, None),
    ],
    ..ClassDef::new("Directory")
};

pub fn register() {
    super::insert(&DIRECTORY);
}
