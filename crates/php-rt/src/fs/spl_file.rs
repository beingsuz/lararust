use super::csv::{self, Dialect};
use super::stream::{self, Stream};
use super::sys;
use super::{arg, bool_value, constants_of, exception, funcs, method, native, path as paths, text};
use crate::class::{ClassDef, MethodFn, instantiate, put};
use crate::{Error, MethodInfo, Result, Value};

pub fn trimmed(name: &str) -> String {
    let mut length = name.len();
    if length > 1 && name.ends_with('/') {
        while length > 1 && name.as_bytes()[length - 1] == b'/' {
            length -= 1;
        }
    }
    name[..length].to_owned()
}

pub fn path_of_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut length = bytes.len();
    while length > 1 && bytes[length - 1] != b'/' {
        length -= 1;
    }
    if length > 0 {
        length -= 1;
    }
    name[..length].to_owned()
}

pub fn set_filename(this: &Value, name: &str) {
    let file_name = trimmed(name);
    put(this, "__path", Value::Str(path_of_name(&file_name)));
    put(this, "__fname", Value::Str(file_name));
}

pub fn pathname(this: &Value) -> String {
    this.prop("__fname").to_php_string()
}

pub fn filename(this: &Value) -> String {
    let entry = this.prop("__entry");
    if !entry.is_null() {
        return entry.to_php_string();
    }
    let path = this.prop("__path").to_php_string();
    let full = pathname(this);
    if !path.is_empty() && path.len() < full.len() {
        full[path.len() + 1..].to_owned()
    } else {
        full
    }
}

fn stat_failed(name: &str) -> Error {
    exception("RuntimeException", format!("SplFileInfo::{name}(): stat failed for "))
}

fn stat_field(ctx_this: &Value, name: &str, pick: fn(&std::fs::Metadata) -> i64) -> Result<Value> {
    let path = pathname(ctx_this);
    match sys::stat(&path) {
        Ok(meta) => Ok(Value::Int(pick(&meta))),
        Err(_) => {
            let mut error = stat_failed(name);
            if let Error::Exception { message, .. } = &mut error {
                message.push_str(&path);
            }
            Err(error)
        }
    }
}

fn quiet(name: &'static str, this: &Value) -> Result<Value> {
    funcs_call(name, vec![Value::Str(pathname(this))])
}

fn funcs_call(name: &str, args: Vec<Value>) -> Result<Value> {
    match name {
        "is_file" => funcs::is_file(&args),
        "is_dir" => funcs::is_dir(&args),
        "is_link" => funcs::is_link(&args),
        "is_readable" => funcs::is_readable(&args),
        "is_writable" => funcs::is_writable(&args),
        _ => funcs::is_executable(&args),
    }
}

async fn info_instance(ctx_this: &Value, class_arg: Value, default_prop: &str, path: String, method: &str) -> Result<Value> {
    let configured = {
        let configured = ctx_this.prop(default_prop);
        if configured.is_null() { Value::from("SplFileInfo") } else { configured }
    };
    let class = if class_arg.is_null() {
        configured
    } else {
        let wanted = class_arg.to_php_string();
        if !crate::class::is_a(&wanted, &configured.to_php_string()) {
            return Err(Error::type_error(format!(
                "SplFileInfo::{method}(): Argument #1 ($class) must be a class name derived from {} or null, {wanted} given",
                configured.to_php_string()
            )));
        }
        class_arg
    };
    instantiate(&class.to_php_string(), vec![Value::Str(path)]).await
}

fn info_methods(name: &str) -> Option<MethodInfo> {
    use std::os::unix::fs::MetadataExt;
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            set_filename(&ctx.this, &arg(&args, 0).to_php_string());
            put(&ctx.this, "__entry", Value::Null);
            Ok(Value::Null)
        }),
        "getpath" => native!(|ctx, _a| Ok(Value::Str(ctx.this.prop("__path").to_php_string()))),
        "getfilename" => native!(|ctx, _a| Ok(Value::Str(filename(&ctx.this)))),
        "getextension" => native!(|ctx, _a| {
            let name = filename(&ctx.this);
            Ok(Value::Str(name.rfind('.').map_or(String::new(), |i| name[i + 1..].to_owned())))
        }),
        "getbasename" => native!(|ctx, args| {
            let suffix = arg(&args, 0).to_php_string();
            Ok(Value::Str(paths::basename(&filename(&ctx.this), &suffix)))
        }),
        "getpathname" => native!(|ctx, _a| {
            let entry = ctx.this.prop("__entry");
            if matches!(&entry, Value::Str(s) if s.is_empty()) {
                return Ok(Value::Str(String::new()));
            }
            Ok(Value::Str(pathname(&ctx.this)))
        }),
        "getperms" => native!(|ctx, _a| stat_field(&ctx.this, "getPerms", |m| i64::from(m.mode()))),
        "getinode" => native!(|ctx, _a| stat_field(&ctx.this, "getInode", |m| m.ino() as i64)),
        "getsize" => native!(|ctx, _a| stat_field(&ctx.this, "getSize", |m| m.size() as i64)),
        "getowner" => native!(|ctx, _a| stat_field(&ctx.this, "getOwner", |m| i64::from(m.uid()))),
        "getgroup" => native!(|ctx, _a| stat_field(&ctx.this, "getGroup", |m| i64::from(m.gid()))),
        "getatime" => native!(|ctx, _a| stat_field(&ctx.this, "getATime", |m| m.atime())),
        "getmtime" => native!(|ctx, _a| stat_field(&ctx.this, "getMTime", |m| m.mtime())),
        "getctime" => native!(|ctx, _a| stat_field(&ctx.this, "getCTime", |m| m.ctime())),
        "gettype" => native!(|ctx, _a| {
            let path = pathname(&ctx.this);
            match sys::lstat(&path) {
                Ok(meta) => Ok(Value::from(sys::file_type(&meta))),
                Err(_) => Err(exception("RuntimeException", format!("SplFileInfo::getType(): Lstat failed for {path}"))),
            }
        }),
        "iswritable" => native!(|ctx, _a| quiet("is_writable", &ctx.this)),
        "isreadable" => native!(|ctx, _a| quiet("is_readable", &ctx.this)),
        "isexecutable" => native!(|ctx, _a| quiet("is_executable", &ctx.this)),
        "isfile" => native!(|ctx, _a| quiet("is_file", &ctx.this)),
        "isdir" => native!(|ctx, _a| quiet("is_dir", &ctx.this)),
        "islink" => native!(|ctx, _a| quiet("is_link", &ctx.this)),
        "getlinktarget" => native!(|ctx, _a| {
            let path = pathname(&ctx.this);
            match std::fs::read_link(&path) {
                Ok(target) => Ok(Value::Str(target.to_string_lossy().into_owned())),
                Err(e) => Err(exception(
                    "RuntimeException",
                    format!("Unable to read link {path}, error: {}", sys::io_text(&e)),
                )),
            }
        }),
        "getrealpath" => native!(|ctx, _a| {
            let path = pathname(&ctx.this);
            Ok(paths::realpath(&path).map_or(Value::Bool(false), Value::Str))
        }),
        "getfileinfo" => native!(|ctx, args| info_instance(&ctx.this, arg(&args, 0), "__info_class", pathname(&ctx.this), "getFileInfo").await),
        "getpathinfo" => native!(|ctx, args| {
            let full = pathname(&ctx.this);
            if full.is_empty() {
                return Ok(Value::Null);
            }
            info_instance(&ctx.this, arg(&args, 0), "__info_class", paths::dirname(&full), "getPathInfo").await
        }),
        "openfile" => native!(|ctx, args| {
            let class = {
                let configured = ctx.this.prop("__file_class");
                if configured.is_null() { "SplFileObject".to_owned() } else { configured.to_php_string() }
            };
            let mode = if args.is_empty() { Value::from("r") } else { arg(&args, 0) };
            instantiate(&class, vec![Value::Str(pathname(&ctx.this)), mode, arg(&args, 1), arg(&args, 2)])
                .await
                .map_err(|e| match e {
                    Error::Exception { class, message, code, response, thrown } => Error::Exception {
                        class,
                        message: message.replacen("SplFileObject::__construct(", "SplFileInfo::openFile(", 1),
                        code,
                        response,
                        thrown,
                    },
                    other => other,
                })
        }),
        "setfileclass" => native!(|ctx, args| {
            put(&ctx.this, "__file_class", Value::from(if args.is_empty() { "SplFileObject".to_owned() } else { arg(&args, 0).to_php_string() }));
            Ok(Value::Null)
        }),
        "setinfoclass" => native!(|ctx, args| {
            put(&ctx.this, "__info_class", Value::from(if args.is_empty() { "SplFileInfo".to_owned() } else { arg(&args, 0).to_php_string() }));
            Ok(Value::Null)
        }),
        "__tostring" => native!(|ctx, _a| Ok(Value::Str(pathname(&ctx.this)))),
        _ => return None,
    };
    method("SplFileInfo", f)
}

fn handle(this: &Value) -> Value {
    this.prop("__h")
}

fn free_line(this: &Value) {
    put(this, "__line", Value::Null);
    put(this, "__zv", Value::Null);
}

fn has_line(this: &Value) -> bool {
    !this.prop("__line").is_null() || !this.prop("__zv").is_null()
}

fn flags(this: &Value) -> i64 {
    this.prop("__flags").to_int()
}

fn dialect_of(this: &Value) -> Dialect {
    let control = this.prop("__csv");
    funcs::csv_dialect(
        &control.index(0).to_php_string(),
        &control.index(1).to_php_string(),
        &control.index(2).to_php_string(),
    )
}

fn read_ex(this: &Value, silent: bool, line_add: bool, csv: bool) -> Result<bool> {
    free_line(this);
    let h = handle(this);
    let at_eof = stream::with(&h, |s| s.eof).unwrap_or(true);
    if at_eof {
        if !silent {
            return Err(exception("RuntimeException", format!("Cannot read from file {}", pathname(this))));
        }
        return Ok(false);
    }
    let max = this.prop("__maxlen").to_int();
    let raw = stream::with(&h, |s| s.read_line(if max > 0 { Some(max as usize) } else { None }))
        .and_then(std::result::Result::ok)
        .unwrap_or_default();
    let mut line = text(raw);
    if !csv && flags(this) & 1 != 0 && line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    put(this, "__line", Value::Str(line));
    if line_add {
        put(this, "__lnum", Value::Int(this.prop("__lnum").to_int() + 1));
    }
    Ok(true)
}

fn read(this: &Value, silent: bool, csv: bool) -> Result<bool> {
    let line_add = has_line(this);
    read_ex(this, silent, line_add, csv)
}

fn read_csv(this: &Value, dialect: &Dialect, silent: bool) -> Result<bool> {
    let mut ok;
    loop {
        ok = read(this, silent, true)?;
        if !(ok && is_line_empty(this) && flags(this) & 4 != 0) {
            break;
        }
    }
    if ok {
        let raw = this.prop("__line").to_php_string();
        let h = handle(this);
        let fields = csv::parse(&raw, dialect, || {
            stream::with(&h, |s| s.read_line(None)).and_then(std::result::Result::ok).filter(|l| !l.is_empty()).map(text)
        });
        put(this, "__zv", csv::to_array(fields));
    }
    Ok(ok)
}

fn is_line_empty(this: &Value) -> bool {
    let line = this.prop("__line").to_php_string();
    line.is_empty() || (flags(this) & 8 != 0 && flags(this) & 1 != 0 && (line == "\n" || line == "\r\n"))
}

fn read_line_ex(this: &Value, silent: bool) -> Result<bool> {
    if flags(this) & 8 != 0 {
        let dialect = dialect_of(this);
        return read_csv(this, &dialect, silent);
    }
    read(this, silent, false)
}

fn read_line(this: &Value, silent: bool) -> Result<bool> {
    let mut ok = read_line_ex(this, silent)?;
    while flags(this) & 4 != 0 && ok && is_line_empty(this) {
        free_line(this);
        ok = read_line_ex(this, silent)?;
    }
    Ok(ok)
}

fn rewind_file(this: &Value) -> Result<()> {
    let h = handle(this);
    let ok = stream::with(&h, |s| s.seek(0, 0)).unwrap_or(false);
    if !ok {
        return Err(exception("RuntimeException", format!("Cannot rewind file {}", pathname(this))));
    }
    free_line(this);
    put(this, "__lnum", Value::Int(0));
    if flags(this) & 2 != 0 {
        read_line(this, true)?;
    }
    Ok(())
}

fn delegate(name: &'static str, ctx_this: &Value, rest: &[Value]) -> Result<Value> {
    let mut args = vec![handle(ctx_this)];
    args.extend_from_slice(rest);
    prefixed(name, delegate_raw(name, args))
}

fn prefixed(name: &str, result: Result<Value>) -> Result<Value> {
    match result {
        Err(Error::Exception { class, message, code, response, thrown }) => {
            let message = match message.strip_prefix(&format!("{name}():")) {
                Some(rest) => format!("SplFileObject::{name}():{rest}"),
                None => message,
            };
            Err(Error::Exception { class, message, code, response, thrown })
        }
        other => other,
    }
}

fn delegate_raw(name: &str, args: Vec<Value>) -> Result<Value> {
    match name {
        "fread" => funcs::fread(&args),
        "fgetc" => funcs::fgetc(&args),
        "ftell" => funcs::ftell(&args),
        "fflush" => funcs::fflush(&args),
        "flock" => funcs::flock(&args),
        "fpassthru" => funcs::fpassthru(&args),
        "fstat" => funcs::fstat(&args),
        "ftruncate" => funcs::ftruncate(&args),
        _ => funcs::fseek(&args),
    }
}

fn file_object(name: &str) -> Option<MethodInfo> {
    let f: MethodFn = match name {
        "__construct" => native!(|ctx, args| {
            let path = arg(&args, 0).to_php_string();
            let mode = if args.len() > 1 { arg(&args, 1).to_php_string() } else { "r".to_owned() };
            let opened = funcs::open_stream("SplFileObject::__construct", &path, &mode)
                .map_err(|e| if e.class() == "ErrorException" { Error::of("RuntimeException", e.message().to_owned()) } else { e })?;
            if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                return Err(exception("LogicException", "Cannot use SplFileObject with directories"));
            }
            set_filename(&ctx.this, &path);
            put(&ctx.this, "__entry", Value::Null);
            init_file_state(&ctx.this, opened);
            Ok(Value::Null)
        }),
        "rewind" => native!(|ctx, _a| {
            rewind_file(&ctx.this)?;
            Ok(Value::Null)
        }),
        "eof" => native!(|ctx, _a| Ok(bool_value(stream::with(&handle(&ctx.this), |s| s.eof).unwrap_or(true)))),
        "valid" => native!(|ctx, _a| {
            if flags(&ctx.this) & 2 != 0 {
                return Ok(bool_value(has_line(&ctx.this)));
            }
            Ok(bool_value(!stream::with(&handle(&ctx.this), |s| s.eof).unwrap_or(true)))
        }),
        "fgets" | "getcurrentline" => native!(|ctx, _a| {
            read_ex(&ctx.this, false, true, false)?;
            Ok(ctx.this.prop("__line"))
        }),
        "current" | "__tostring" => native!(|ctx, _a| {
            if !has_line(&ctx.this) {
                read_line(&ctx.this, true)?;
            }
            let line = ctx.this.prop("__line");
            let zv = ctx.this.prop("__zv");
            if !line.is_null() && (flags(&ctx.this) & 8 == 0 || zv.is_null()) {
                return Ok(line);
            }
            if !zv.is_null() {
                return Ok(zv);
            }
            Ok(Value::Bool(false))
        }),
        "key" => native!(|ctx, _a| Ok(Value::Int(ctx.this.prop("__lnum").to_int()))),
        "next" => native!(|ctx, _a| {
            free_line(&ctx.this);
            if flags(&ctx.this) & 2 != 0 {
                read_line(&ctx.this, true)?;
            }
            put(&ctx.this, "__lnum", Value::Int(ctx.this.prop("__lnum").to_int() + 1));
            Ok(Value::Null)
        }),
        "seek" => native!(|ctx, args| {
            let target = arg(&args, 0).to_int();
            if target < 0 {
                return Err(exception(
                    "ValueError",
                    "SplFileObject::seek(): Argument #1 ($line) must be greater than or equal to 0",
                ));
            }
            rewind_file(&ctx.this)?;
            for _ in 0..target {
                if !read_line(&ctx.this, true)? {
                    return Ok(Value::Null);
                }
            }
            if target > 0 && flags(&ctx.this) & 2 == 0 {
                put(&ctx.this, "__lnum", Value::Int(ctx.this.prop("__lnum").to_int() + 1));
                free_line(&ctx.this);
            }
            Ok(Value::Null)
        }),
        "setflags" => native!(|ctx, args| {
            put(&ctx.this, "__flags", Value::Int(arg(&args, 0).to_int()));
            Ok(Value::Null)
        }),
        "getflags" => native!(|ctx, _a| Ok(Value::Int(flags(&ctx.this) & 15))),
        "setmaxlinelen" => native!(|ctx, args| {
            let max = arg(&args, 0).to_int();
            if max < 0 {
                return Err(exception(
                    "ValueError",
                    "SplFileObject::setMaxLineLen(): Argument #1 ($maxLength) must be greater than or equal to 0",
                ));
            }
            put(&ctx.this, "__maxlen", Value::Int(max));
            Ok(Value::Null)
        }),
        "getmaxlinelen" => native!(|ctx, _a| Ok(ctx.this.prop("__maxlen"))),
        "haschildren" => native!(|_c, _a| Ok(Value::Bool(false))),
        "getchildren" => native!(|_c, _a| Ok(Value::Null)),
        "setcsvcontrol" => native!(|ctx, args| {
            let pick = |i: usize, default: &str| if args.len() > i { arg(&args, i).to_php_string() } else { default.to_owned() };
            let control = Value::from(vec![Value::Str(pick(0, ",")), Value::Str(pick(1, "\"")), Value::Str(pick(2, "\\"))]);
            put(&ctx.this, "__csv", control);
            Ok(Value::Null)
        }),
        "getcsvcontrol" => native!(|ctx, _a| Ok(ctx.this.prop("__csv"))),
        "fgetcsv" => native!(|ctx, args| {
            let control = ctx.this.prop("__csv");
            let pick = |i: usize| if args.len() > i && !arg(&args, i).is_null() { arg(&args, i) } else { control.index(i as i64) };
            let dialect = funcs::csv_dialect(&pick(0).to_php_string(), &pick(1).to_php_string(), &pick(2).to_php_string());
            if read_csv(&ctx.this, &dialect, true)? {
                Ok(ctx.this.prop("__zv"))
            } else {
                Ok(Value::Bool(false))
            }
        }),
        "fputcsv" => native!(|ctx, args| {
            let control = ctx.this.prop("__csv");
            let pick = |i: usize| if args.len() > i && !arg(&args, i).is_null() { arg(&args, i) } else { control.index(i as i64 - 1) };
            let dialect = funcs::csv_dialect(&pick(1).to_php_string(), &pick(2).to_php_string(), &pick(3).to_php_string());
            let eol = if args.len() > 4 { arg(&args, 4).to_php_string() } else { "\n".to_owned() };
            let line = funcs::format_csv_record(&arg(&args, 0), &dialect, &eol);
            funcs::fwrite(&[handle(&ctx.this), Value::Str(line)])
        }),
        "fwrite" => native!(|ctx, args| {
            let mut data = arg(&args, 0).to_php_string();
            if args.len() > 1 {
                let length = arg(&args, 1).to_int();
                data.truncate(length.max(0) as usize);
            }
            if data.is_empty() {
                return Ok(Value::Int(0));
            }
            prefixed("fwrite", funcs::fwrite(&[handle(&ctx.this), Value::Str(data)]))
        }),
        "fread" => native!(|ctx, args| {
            if arg(&args, 0).to_int() <= 0 {
                return Err(exception("ValueError", "SplFileObject::fread(): Argument #1 ($length) must be greater than 0"));
            }
            delegate("fread", &ctx.this, &args)
        }),
        "fseek" => native!(|ctx, args| {
            free_line(&ctx.this);
            delegate("fseek", &ctx.this, &args)
        }),
        "fgetc" => native!(|ctx, args| {
            free_line(&ctx.this);
            let result = delegate("fgetc", &ctx.this, &args)?;
            if let Value::Str(s) = &result {
                if s == "\n" {
                    put(&ctx.this, "__lnum", Value::Int(ctx.this.prop("__lnum").to_int() + 1));
                }
            }
            Ok(result)
        }),
        "ftell" => native!(|ctx, args| delegate("ftell", &ctx.this, &args)),
        "fflush" => native!(|ctx, args| delegate("fflush", &ctx.this, &args)),
        "flock" => native!(|ctx, args| delegate("flock", &ctx.this, &args)),
        "fpassthru" => native!(|ctx, args| delegate("fpassthru", &ctx.this, &args)),
        "fstat" => native!(|ctx, args| delegate("fstat", &ctx.this, &args)),
        "ftruncate" => native!(|ctx, args| delegate("ftruncate", &ctx.this, &args)),
        _ => return None,
    };
    method("SplFileObject", f)
}

fn init_file_state(this: &Value, opened: Stream) {
    put(this, "__h", stream::create(opened));
    put(this, "__flags", Value::Int(0));
    put(this, "__lnum", Value::Int(0));
    put(this, "__line", Value::Null);
    put(this, "__zv", Value::Null);
    put(this, "__maxlen", Value::Int(0));
    put(this, "__csv", Value::from(vec![",", "\"", "\\"]));
}

fn temp_file_object(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => method("SplTempFileObject", native!(|ctx, args| {
            let memory = if args.is_empty() { 2 * 1024 * 1024 } else { arg(&args, 0).to_int() };
            let target = if memory < 0 {
                "php://memory".to_owned()
            } else if args.is_empty() {
                "php://temp".to_owned()
            } else {
                format!("php://temp/maxmemory:{memory}")
            };
            let opened = funcs::open_stream("SplTempFileObject::__construct", &target, "wb")?;
            put(&ctx.this, "__fname", Value::Str(target));
            put(&ctx.this, "__path", Value::from(""));
            put(&ctx.this, "__entry", Value::Null);
            init_file_state(&ctx.this, opened);
            Ok(Value::Null)
        })),
        _ => None,
    }
}

static SPL_FILE_INFO: ClassDef = ClassDef {
    interfaces: &["Stringable"],
    methods: info_methods,
    ..ClassDef::new("SplFileInfo")
};

static SPL_FILE_OBJECT: ClassDef = ClassDef {
    parent: Some("SplFileInfo"),
    interfaces: &["RecursiveIterator", "SeekableIterator"],
    methods: file_object,
    constants: constants_of!("SplFileObject"),
    ..ClassDef::new("SplFileObject")
};

static SPL_TEMP_FILE_OBJECT: ClassDef = ClassDef {
    parent: Some("SplFileObject"),
    methods: temp_file_object,
    ..ClassDef::new("SplTempFileObject")
};

pub fn register() {
    for def in [&SPL_FILE_INFO, &SPL_FILE_OBJECT, &SPL_TEMP_FILE_OBJECT] {
        super::insert(def);
    }
}
