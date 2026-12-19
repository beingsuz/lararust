use super::super::ast::{Arg, Expr};
use super::super::lower::{Ctx, Gap, V};
use super::super::ty::Ty;
use crate::naming::rust_string;

pub const RATE_CHECK: &str = "__rate_limit_check";
pub const RATE_HIT: &str = "__rate_limit_hit";

pub fn sprintf(ctx: &mut Ctx<'_>, args: &[Arg]) -> Option<Result<V, Gap>> {
    let [Arg { value: Expr::Str(format), .. }, rest @ ..] = args else { return None };
    let pieces: Vec<&str> = format.split('%').collect();
    if pieces[1..].iter().any(|p| !p.starts_with('s') && !p.starts_with('d')) || pieces.len() - 1 != rest.len() {
        return Some(Err(Gap::Unsupported("sprintf() format beyond %s and %d".into())));
    }
    Some((|| {
        let mut out = pieces[0].replace('{', "{{").replace('}', "}}");
        let mut values = Vec::new();
        for (piece, arg) in pieces[1..].iter().zip(rest) {
            let v = ctx.expr(&arg.value, None)?;
            values.push(shown(&v)?);
            out.push_str("{}");
            out.push_str(&piece[1..].replace('{', "{{").replace('}', "}}"));
        }
        Ok(V::new(format!("format!({}, {})", rust_string(&out), values.join(", ")), Ty::Str))
    })())
}

fn shown(v: &V) -> Result<String, Gap> {
    Ok(match &v.ty {
        Ty::Str | Ty::StrRef | Ty::Int(_) | Ty::Decimal | Ty::Ulid | Ty::Uuid | Ty::Ip | Ty::Float => v.code.clone(),
        Ty::Opt(inner) if matches!(**inner, Ty::Int(_)) => format!("{}.map(|v| v.to_string()).unwrap_or_default()", v.wrapped()),
        Ty::Other(o) if o.ends_with("IpAddr") => v.code.clone(),
        other => return Err(Gap::Untyped(format!("{other} in sprintf()"))),
    })
}

pub fn replacement(v: &V) -> String {
    match &v.ty {
        Ty::Opt(inner) if inner.is_str() => format!("{}.unwrap_or_default().to_string()", v.wrapped()),
        Ty::Opt(_) => format!("{}.map(|v| v.to_string()).unwrap_or_default()", v.wrapped()),
        _ => format!("{}.to_string()", v.wrapped()),
    }
}

pub fn translate(ctx: &mut Ctx<'_>, args: &[Arg]) -> Option<Result<V, Gap>> {
    let Some(Arg { value: Expr::Str(key), .. }) = args.first() else { return None };
    Some((|| {
        let mut pairs = Vec::new();
        match args.get(1).map(|a| &a.value) {
            None => {}
            Some(Expr::Array(items)) => {
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("translation replacement key".into())) };
                    let v = ctx.expr(v, None)?;
                    pairs.push(format!("({}, {})", rust_string(k), replacement(&v)));
                }
            }
            Some(_) => return Err(Gap::Unsupported("translation replacements that are not an array literal".into())),
        }
        ctx.notes.insert(format!("{}: __('{key}') reads the lang/*.json files the views stage writes", ctx.model.name));
        Ok(V::new(format!("crate::support::trans({}, &[{}])", rust_string(key), pairs.join(", ")), Ty::Str))
    })())
}

pub fn cookie_queue(ctx: &mut Ctx<'_>, args: &[Arg]) -> Option<Result<V, Gap>> {
    let cookie = match args {
        [Arg { value: Expr::Static(c, forget, fargs), .. }] if c.ends_with("Cookie") && forget == "forget" => {
            let [Arg { value: Expr::Str(name), .. }] = fargs.as_slice() else { return None };
            format!("laravel::cookie::Removal::from({})", rust_string(name))
        }
        [Arg { value: Expr::Str(name), .. }, value, minutes] => {
            let value = match ctx.expr(&value.value, None) {
                Ok(v) => v,
                Err(gap) => return Some(Err(gap)),
            };
            let value = match &value.ty {
                Ty::Ulid | Ty::Uuid | Ty::Int(_) => format!("{}.to_string()", value.wrapped()),
                Ty::Str | Ty::StrRef => value.owned(),
                Ty::Opt(inner) if matches!(**inner, Ty::Ulid | Ty::Uuid | Ty::Int(_)) => {
                    format!("{}.ok_or_else(|| laravel::Error::msg(\"Attempt to read property on null\"))?.to_string()", value.wrapped())
                }
                other => return Some(Err(Gap::Untyped(format!("cookie value {other}")))),
            };
            let minutes = match ctx.expr(&minutes.value, Some(&Ty::Int("i64"))) {
                Ok(m) if matches!(m.ty, Ty::Int(_)) => m,
                Ok(_) => return Some(Err(Gap::Untyped("cookie lifetime".into()))),
                Err(gap) => return Some(Err(gap)),
            };
            format!(
                "laravel::cookie::Cookie::new({}, {value}).max_age(laravel::time::ToSpan::minutes({}))",
                rust_string(name),
                minutes.code
            )
        }
        _ => return None,
    };
    ctx.ambient_request = true;
    ctx.fallible = true;
    Some(Ok(V::new(format!("crate::auth::queue_cookie(request, {cookie})?"), Ty::Unit)))
}

pub fn rate_limit(ctx: &mut Ctx<'_>, check: bool, args: &[Arg]) -> Option<Result<V, Gap>> {
    let [key, max, decay] = args else { return None };
    Some((|| {
        let key = ctx.text(&key.value)?;
        let max = ctx.expr(&max.value, Some(&Ty::Int("u32")))?;
        let max = ctx.coerce(max, &Ty::Int("u32"))?;
        let decay = ctx.expr(&decay.value, Some(&Ty::Int("i64")))?;
        let decay = ctx.coerce(decay, &Ty::Int("i64"))?;
        ctx.is_async = true;
        ctx.fallible = true;
        let limit = format!("laravel::rate_limit::Limit::per({}, laravel::time::ToSpan::seconds({}))", max.code, decay.code);
        let key = if key.ty == Ty::Str { format!("&{}", key.wrapped()) } else { key.code };
        Ok(if check {
            V::new(format!("laravel::rate_limit::check({key}, {limit}).await?.is_err()"), Ty::Bool)
        } else {
            V::new(format!("laravel::rate_limit::hit({key}, {limit}).await?"), Ty::Unit)
        })
    })())
}

pub fn throw_display(ctx: &mut Ctx<'_>, class: &str, args: &[Arg], want: Option<&Ty>) -> Option<Result<V, Gap>> {
    if class.trim_start_matches('\\').rsplit('\\').next() != Some("DisplayException") {
        return None;
    }
    Some((|| {
        let message = match args.first() {
            Some(arg) => ctx.text(&arg.value)?.owned(),
            None => "String::new()".into(),
        };
        ctx.fallible = true;
        Ok(V { code: format!("return Err(crate::support::DisplayException({message}).into())"), ty: want.cloned().unwrap_or(Ty::Unit), atom: false, place: false })
    })())
}

pub const SUPPORT: &str = "#[derive(Debug, thiserror::Error)]
#[error(\"{0}\")]
pub struct DisplayException(pub String);

#[inline(never)]
pub fn boxed<'a, F: std::future::Future + Send + 'a>(start: impl FnOnce() -> F) -> std::pin::Pin<Box<dyn std::future::Future<Output = F::Output> + Send + 'a>> {
    Box::pin(start())
}

pub fn json_column_text(value: &serde_json::Value) -> laravel::Result<Option<String>> {
    match value {
        serde_json::Value::String(text) => Ok(Some(text.clone())),
        serde_json::Value::Number(number) => Ok(Some(number.to_string())),
        serde_json::Value::Bool(true) => Ok(Some(\"1\".to_owned())),
        serde_json::Value::Bool(false) => Ok(Some(String::new())),
        serde_json::Value::Null => Ok(None),
        _ => Err(laravel::Error::msg(\"Array to string conversion\")),
    }
}

pub fn compare_decimal_text(left: &laravel::numeric::Decimal, right: Option<&str>) -> std::cmp::Ordering {
    match right.map(str::trim) {
        None => (!left.is_zero()).cmp(&false),
        Some(text) => match text.parse::<laravel::numeric::Decimal>() {
            Ok(number) => left.cmp(&number),
            Err(_) => left.to_string().as_str().cmp(text),
        },
    }
}

pub fn storage_url(path: &str) -> String {
    format!(\"/storage/{}\", path.trim_start_matches('/').trim_start_matches(\"public/\"))
}

pub fn request_has(request: &laravel::http::Request, key: &str) -> bool {
    form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes()).any(|(k, _)| k == key)
}

pub fn request_input(request: &laravel::http::Request, key: &str) -> Option<String> {
    form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

pub fn locale() -> String {
    laravel::context::get_hidden(\"locale\").unwrap_or_else(|| std::env::var(\"APP_LOCALE\").unwrap_or_else(|_| \"en\".to_owned()))
}

pub fn set_locale(locale: &str) {
    laravel::context::add_hidden(\"locale\", locale);
}

pub fn lines(locale: &str) -> std::sync::Arc<std::collections::BTreeMap<String, String>> {
    type Lines = std::sync::Arc<std::collections::BTreeMap<String, String>>;
    static LOADED: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<String, Lines>>> = std::sync::OnceLock::new();
    let locale = if locale.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { locale } else { \"en\" };
    let mut loaded = LOADED.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let lines = loaded.entry(locale.to_owned()).or_insert_with(|| {
        let dir = laravel::config::config().app.base_path.join(\"lang\");
        let read = |name: &str| -> std::collections::BTreeMap<String, String> {
            std::fs::read_to_string(dir.join(format!(\"{name}.json\")))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        };
        let mut lines = read(\"en\");
        lines.extend(read(locale));
        std::sync::Arc::new(lines)
    });
    std::sync::Arc::clone(lines)
}

pub fn trans(key: &str, replace: &[(&str, String)]) -> String {
    let lines = lines(&locale());
    let mut line = lines.get(key).cloned().unwrap_or_else(|| key.to_owned());
    let mut pairs: Vec<&(&str, String)> = replace.iter().collect();
    pairs.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    for (name, value) in pairs {
        line = line
            .replace(&format!(\":{}\", ucfirst(name)), &ucfirst(value))
            .replace(&format!(\":{}\", name.to_uppercase()), &value.to_uppercase())
            .replace(&format!(\":{name}\"), value);
    }
    line
}
";
