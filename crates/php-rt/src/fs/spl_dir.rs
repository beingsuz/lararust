use super::spl_file;
use super::{arg, bool_value, constants_of, exception, funcs, method, native, path as paths};
use crate::class::{ClassDef, MethodFn, instantiate, put};
use crate::{Ctx, MethodInfo, Result, Value};

const SKIP_DOTS: i64 = 4096;
const FOLLOW_SYMLINKS: i64 = 16384;

fn entry_count(this: &Value) -> usize {
    match this.prop("__entries") {
        Value::Array(items) => items.len(),
        _ => 0,
    }
}

fn entry_at(this: &Value, at: usize) -> Option<String> {
    match this.prop("__entries") {
        Value::Array(items) => items.get(&Value::Int(at as i64)).map(Value::to_php_string),
        _ => None,
    }
}

fn index(this: &Value) -> usize {
    this.prop("__idx").to_int().max(0) as usize
}

fn flags(this: &Value) -> i64 {
    this.prop("__dflags").to_int()
}

fn is_dot(name: &str) -> bool {
    name == "." || name == ".."
}

fn refresh(this: &Value) {
    let mut at = index(this);
    if flags(this) & SKIP_DOTS != 0 {
        while entry_at(this, at).is_some_and(|n| is_dot(&n)) {
            at += 1;
        }
    }
    put(this, "__idx", Value::Int(at as i64));
    match entry_at(this, at).as_ref() {
        Some(name) => {
            let glob = this.prop("__glob").truthy();
            let dir = this.prop("__path").to_php_string();
            let full = if glob {
                name.clone()
            } else if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            put(this, "__entry", Value::Str(if glob { paths::basename(name, "") } else { name.clone() }));
            put(this, "__fname", Value::Str(full));
        }
        None => {
            let dir = this.prop("__path").to_php_string();
            put(this, "__entry", Value::Str(String::new()));
            put(this, "__fname", Value::Str(if this.prop("__glob").truthy() { String::new() } else { format!("{dir}/") }));
        }
    }
}

fn open(ctx: &Ctx, directory: &str, dir_flags: i64) -> Result<()> {
    if directory.is_empty() {
        return Err(exception(
            "ValueError",
            format!("{}::__construct(): Argument #1 ($directory) must not be empty", ctx.class),
        ));
    }
    let list = funcs::directory_entries(directory).map_err(|e| {
        exception(
            "UnexpectedValueException",
            format!("{}::__construct({directory}): Failed to open directory: {}", ctx.class, super::sys::io_text(&e)),
        )
    })?;
    let dir = if directory.len() > 1 && directory.ends_with('/') { &directory[..directory.len() - 1] } else { directory };
    put(&ctx.this, "__path", Value::from(dir));
    put(&ctx.this, "__entries", Value::from(list));
    put(&ctx.this, "__idx", Value::Int(0));
    put(&ctx.this, "__index", Value::Int(0));
    put(&ctx.this, "__dflags", Value::Int(dir_flags));
    put(&ctx.this, "__subpath", Value::from(""));
    put(&ctx.this, "__glob", Value::Bool(false));
    refresh(&ctx.this);
    Ok(())
}

fn valid(this: &Value) -> bool {
    index(this) < entry_count(this)
}

fn dir_rewind(this: &Value) {
    put(this, "__idx", Value::Int(0));
    put(this, "__index", Value::Int(0));
    refresh(this);
}

fn dir_next(this: &Value) {
    put(this, "__idx", Value::Int(index(this) as i64 + 1));
    put(this, "__index", Value::Int(this.prop("__index").to_int() + 1));
    refresh(this);
}

fn directory_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            open(&ctx, &arg(&args, 0).to_php_string(), 0)?;
            put(&ctx.this, "__info_class", Value::Null);
            Ok(Value::Null)
        }),
        "current" => native!(|ctx, _a| Ok(ctx.this)),
        "key" => native!(|ctx, _a| Ok(Value::Int(ctx.this.prop("__index").to_int()))),
        "next" => native!(|ctx, _a| {
            dir_next(&ctx.this);
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            dir_rewind(&ctx.this);
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(bool_value(valid(&ctx.this)))),
        "seek" => native!(|ctx, args| {
            let target = arg(&args, 0).to_int();
            if ctx.this.prop("__index").to_int() > target {
                dir_rewind(&ctx.this);
            }
            while ctx.this.prop("__index").to_int() < target {
                if !valid(&ctx.this) {
                    return Err(exception("OutOfBoundsException", format!("Seek position {target} is out of range")));
                }
                dir_next(&ctx.this);
            }
            Ok(Value::Null)
        }),
        "isdot" => native!(|ctx, _a| Ok(bool_value(is_dot(&spl_file::filename(&ctx.this))))),
        "__tostring" => native!(|ctx, _a| Ok(Value::Str(spl_file::filename(&ctx.this)))),
        _ => return None,
    };
    method("DirectoryIterator", f)
}

fn filesystem_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let flags = if args.len() > 1 { arg(&args, 1).to_int() } else { SKIP_DOTS };
            open(&ctx, &arg(&args, 0).to_php_string(), flags)?;
            put(&ctx.this, "__info_class", Value::Null);
            Ok(Value::Null)
        }),
        "current" => native!(|ctx, _a| {
            let f = flags(&ctx.this);
            if f & 32 != 0 {
                return Ok(Value::Str(spl_file::pathname(&ctx.this)));
            }
            if f & 240 == 0 {
                if ctx.this.prop("__entry").to_php_string().is_empty() {
                    return Err(exception("RuntimeException", "Could not open file"));
                }
                let configured = ctx.this.prop("__info_class");
                let class = if configured.is_null() { "SplFileInfo".to_owned() } else { configured.to_php_string() };
                return instantiate(&class, vec![Value::Str(spl_file::pathname(&ctx.this))]).await;
            }
            Ok(ctx.this)
        }),
        "key" => native!(|ctx, _a| {
            if flags(&ctx.this) & 256 != 0 {
                Ok(Value::Str(spl_file::filename(&ctx.this)))
            } else {
                Ok(Value::Str(spl_file::pathname(&ctx.this)))
            }
        }),
        "getflags" => native!(|ctx, _a| Ok(Value::Int(flags(&ctx.this) & (3840 | 240 | 28672)))),
        "setflags" => native!(|ctx, args| {
            let keep = flags(&ctx.this) & !(3840 | 240 | 28672);
            put(&ctx.this, "__dflags", Value::Int(keep | (arg(&args, 0).to_int() & (3840 | 240 | 28672))));
            Ok(Value::Null)
        }),
        _ => return None,
    };
    method("FilesystemIterator", f)
}

fn recursive_directory_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let flags = if args.len() > 1 { arg(&args, 1).to_int() } else { 0 };
            open(&ctx, &arg(&args, 0).to_php_string(), flags)?;
            put(&ctx.this, "__info_class", Value::Null);
            Ok(Value::Null)
        }),
        "haschildren" => native!(|ctx, args| {
            let name = spl_file::filename(&ctx.this);
            if name.is_empty() || is_dot(&name) {
                return Ok(Value::Bool(false));
            }
            let path = Value::Str(spl_file::pathname(&ctx.this));
            let allow_links = arg(&args, 0).truthy();
            if !allow_links && flags(&ctx.this) & FOLLOW_SYMLINKS == 0 && funcs::is_link(&[path.clone()])?.truthy() {
                return Ok(Value::Bool(false));
            }
            funcs::is_dir(&[path])
        }),
        "getchildren" => native!(|ctx, _a| {
            let child = instantiate(
                &ctx.static_class,
                vec![Value::Str(spl_file::pathname(&ctx.this)), Value::Int(flags(&ctx.this))],
            )
            .await?;
            let own = ctx.this.prop("__subpath").to_php_string();
            let entry = spl_file::filename(&ctx.this);
            let sub = if own.is_empty() { entry } else { format!("{own}/{entry}") };
            put(&child, "__subpath", Value::Str(sub));
            put(&child, "__info_class", ctx.this.prop("__info_class"));
            put(&child, "__file_class", ctx.this.prop("__file_class"));
            Ok(child)
        }),
        "getsubpath" => native!(|ctx, _a| Ok(Value::Str(ctx.this.prop("__subpath").to_php_string()))),
        "getsubpathname" => native!(|ctx, _a| {
            let own = ctx.this.prop("__subpath").to_php_string();
            let entry = spl_file::filename(&ctx.this);
            Ok(Value::Str(if own.is_empty() { entry } else { format!("{own}/{entry}") }))
        }),
        _ => return None,
    };
    method("RecursiveDirectoryIterator", f)
}

fn glob_iterator(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let pattern = arg(&args, 0).to_php_string();
            let flags = if args.len() > 1 { arg(&args, 1).to_int() } else { 0 };
            let matched = paths::glob(&pattern, 0);
            put(&ctx.this, "__path", Value::Str(paths::dirname(&pattern)));
            put(&ctx.this, "__entries", Value::from(matched));
            put(&ctx.this, "__idx", Value::Int(0));
            put(&ctx.this, "__index", Value::Int(0));
            put(&ctx.this, "__dflags", Value::Int(flags));
            put(&ctx.this, "__subpath", Value::from(""));
            put(&ctx.this, "__glob", Value::Bool(true));
            put(&ctx.this, "__info_class", Value::Null);
            refresh(&ctx.this);
            Ok(Value::Null)
        }),
        "count" => native!(|ctx, _a| Ok(Value::Int(entry_count(&ctx.this) as i64))),
        _ => return None,
    };
    method("GlobIterator", f)
}

static DIRECTORY_ITERATOR: ClassDef = ClassDef {
    parent: Some("SplFileInfo"),
    interfaces: &["SeekableIterator"],
    methods: directory_iterator,
    ..ClassDef::new("DirectoryIterator")
};

static FILESYSTEM_ITERATOR: ClassDef = ClassDef {
    parent: Some("DirectoryIterator"),
    methods: filesystem_iterator,
    constants: constants_of!("FilesystemIterator"),
    ..ClassDef::new("FilesystemIterator")
};

static RECURSIVE_DIRECTORY_ITERATOR: ClassDef = ClassDef {
    parent: Some("FilesystemIterator"),
    interfaces: &["RecursiveIterator"],
    methods: recursive_directory_iterator,
    ..ClassDef::new("RecursiveDirectoryIterator")
};

static GLOB_ITERATOR: ClassDef = ClassDef {
    parent: Some("FilesystemIterator"),
    interfaces: &["Countable"],
    methods: glob_iterator,
    ..ClassDef::new("GlobIterator")
};

pub fn register() {
    for def in [&DIRECTORY_ITERATOR, &FILESYSTEM_ITERATOR, &RECURSIVE_DIRECTORY_ITERATOR, &GLOB_ITERATOR] {
        super::insert(def);
    }
}
