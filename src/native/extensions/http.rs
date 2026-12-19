use std::cell::RefCell;
use std::collections::BTreeMap;

use super::super::ast::{Arg, Expr};
use super::super::classes::studly;
use super::super::lower::{Ctx, Gap, V};
use super::super::ty::Ty;
use super::{owned, value, wrap};
use crate::naming::{ident, rust_string};

pub const METHOD: &str = "laravel::http::Method";
pub const DATA: &str = "Option<&impl serde::Serialize>";
pub const RESPONSE: &str = "laravel::http::client::Response";
const ERROR: &str = "laravel::Error";
const VERBS: &[&str] = &["get", "post", "put", "patch", "delete"];
const RESPONSE_METHODS: &[&str] = &["successful", "failed", "clientError", "serverError", "status", "body", "json", "throw"];

pub type BodyFields = Vec<(String, String, String)>;

pub const LENIENT: &str = "__lenient";

thread_local! {
    static ROUTE_KEYS: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static LENIENT_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static BODIES: RefCell<BTreeMap<String, (String, BodyFields)>> = const { RefCell::new(BTreeMap::new()) };
}

pub fn reset() {
    BODIES.with(|b| b.borrow_mut().clear());
    ROUTE_KEYS.with(|k| k.borrow_mut().clear());
}

pub fn route_key_helpers() -> Vec<(String, String)> {
    ROUTE_KEYS.with(|k| k.borrow().iter().map(|(m, c)| (m.clone(), c.clone())).collect())
}

pub fn bodies(unit: &str) -> Vec<(String, BodyFields)> {
    BODIES.with(|b| b.borrow().iter().filter(|(_, (u, _))| u == unit).map(|(n, (_, f))| (n.clone(), f.clone())).collect())
}

fn other(name: &str) -> Ty {
    Ty::Other(name.to_owned())
}

fn arg<'e>(args: &'e [Arg], i: usize) -> Option<&'e Expr> {
    args.get(i).map(|a| &a.value)
}

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    match e {
        Expr::Str(s) if want == Some(&other(METHOD)) => Some(verb(s).map(|code| value(code, other(METHOD)))),
        Expr::Array(items) if want == Some(&other(DATA)) => Some(data_literal(ctx, items)),
        Expr::Call(name, args) if name == LENIENT && args.len() == 1 => {
            LENIENT_DEPTH.with(|d| d.set(d.get() + 1));
            let v = ctx.expr(&args[0].value, want);
            LENIENT_DEPTH.with(|d| d.set(d.get() - 1));
            Some(v)
        }
        Expr::Call(name, args) => call(ctx, name, args),
        Expr::Static(class, name, args) if class.trim_start_matches('\\').rsplit('\\').next() == Some("Str") && matches!(name.as_str(), "random" | "password") => {
            let length = match args.first().map(|a| &a.value) {
                None => if name == "random" { 16 } else { 32 },
                Some(Expr::Int(n)) => *n,
                Some(_) => return Some(Err(Gap::Untyped(format!("Str::{name} with a computed length")))),
            };
            Some(Ok(value(format!("laravel::str::{name}({length})"), Ty::Str)))
        }
        Expr::Cast(kind, inner) if matches!(kind.as_str(), "int" | "integer") => {
            let v = ctx.expr(inner, None).ok()?;
            let code = match &v.ty {
                Ty::Str | Ty::StrRef => format!("crate::extensions::php_int(&{})", wrap(&v)),
                Ty::Opt(i) if i.is_str() => format!("{}.as_deref().map_or(0, crate::extensions::php_int)", wrap(&v)),
                _ => return None,
            };
            Some(Ok(value(code, Ty::Int("i64"))))
        }
        Expr::Method(recv, name, args) => {
            if let Some(calls) = flatten(e) {
                return Some(chain(ctx, &calls));
            }
            if name == "getMessage" && args.is_empty() {
                return receiver(ctx, recv, ERROR).map(|r| r.map(|r| value(format!("{}.to_string()", wrap(&r)), Ty::Str)));
            }
            if RESPONSE_METHODS.contains(&name.as_str()) {
                return receiver(ctx, recv, RESPONSE).map(|r| r.and_then(|r| response(ctx, r, name, args)));
            }
            None
        }
        Expr::Index(base, Some(key)) if matches!(&**key, Expr::Int(_)) && LENIENT_DEPTH.with(|d| d.get()) == 0 => {
            let Expr::Int(n) = &**key else { return None };
            let base = ctx.expr(base, None).ok()?;
            if base.ty.is_str() {
                ctx.fallible = true;
                return Some(Ok(value(format!("crate::extensions::char_at(&{}, {n})?", wrap(&base)), Ty::Str)));
            }
            let Ty::List(inner) = &base.ty else { return None };
            let Ty::Model(m) = &**inner else { return None };
            ctx.schema.model(m).filter(|i| i.dir == super::JSON_DIR)?;
            ctx.fallible = true;
            Some(Ok(value(format!("crate::extensions::item(&{}, {n})?", wrap(&base)), (**inner).clone())))
        }
        Expr::Index(base, Some(key)) if matches!(&**key, Expr::Str(_)) => {
            let Expr::Str(key) = &**key else { return None };
            let base = match ctx.expr(base, None) {
                Ok(v) => v,
                Err(_) => return None,
            };
            shape_field(ctx, base, key)
        }
        _ => None,
    }
}

fn receiver(ctx: &mut Ctx<'_>, recv: &Expr, ty: &str) -> Option<Result<V, Gap>> {
    match ctx.expr(recv, None) {
        Ok(v) if v.ty == other(ty) => Some(Ok(v)),
        _ => None,
    }
}

fn verb(name: &str) -> Result<String, Gap> {
    let name = name.to_ascii_lowercase();
    let name = name.as_str();
    if VERBS.contains(&name) {
        Ok(format!("{METHOD}::{}", name.to_ascii_uppercase()))
    } else {
        Err(Gap::Unbound(format!("HTTP method '{name}'")))
    }
}

fn flatten(e: &Expr) -> Option<Vec<(String, Vec<Arg>)>> {
    let mut calls = Vec::new();
    let mut cursor = e;
    loop {
        match cursor {
            Expr::Method(recv, name, args) => {
                calls.push((name.clone(), args.clone()));
                cursor = recv;
            }
            Expr::Static(class, name, args) if class.trim_start_matches('\\').rsplit('\\').next() == Some("Http") => {
                calls.push((name.clone(), args.clone()));
                break;
            }
            _ => return None,
        }
    }
    calls.reverse();
    let last = &calls.last()?.0;
    let sends = |n: &str| VERBS.contains(&n) || n.starts_with('$');
    if sends(last) || (last == "throw" && calls.len() > 1 && sends(&calls[calls.len() - 2].0)) {
        Some(calls)
    } else {
        None
    }
}

fn text(ctx: &mut Ctx<'_>, e: &Expr) -> Result<String, Gap> {
    let v = ctx.expr(e, Some(&Ty::Str))?;
    match &v.ty {
        Ty::Str if v.place => Ok(format!("&{}", v.code)),
        Ty::Str | Ty::StrRef => Ok(v.code),
        Ty::Opt(inner) if inner.is_str() => Ok(format!("{}.as_deref().unwrap_or_default()", wrap(&v))),
        other => Err(Gap::Untyped(format!("{other} used as a string"))),
    }
}

fn chain(ctx: &mut Ctx<'_>, calls: &[(String, Vec<Arg>)]) -> Result<V, Gap> {
    let at = calls
        .iter()
        .position(|(n, _)| VERBS.contains(&n.as_str()) || n.starts_with('$'))
        .ok_or_else(|| Gap::Unsupported("Http chain without a request".into()))?;
    let mut options = String::new();
    let mut form = false;
    for (name, args) in &calls[..at] {
        match (name.as_str(), args.as_slice()) {
            ("withHeaders", [Arg { value: Expr::Array(items), .. }]) => {
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("computed header name".into())) };
                    let v = text(ctx, v)?;
                    options.push_str(&format!(".header({}, {v})", rust_string(k)));
                }
            }
            ("withBasicAuth", [user, password]) => {
                let (user, password) = (text(ctx, &user.value)?, text(ctx, &password.value)?);
                options.push_str(&format!(".basic_auth({user}, {password})"));
            }
            ("withToken", [token]) => {
                let token = text(ctx, &token.value)?;
                options.push_str(&format!(".token({token})"));
            }
            ("acceptJson", []) => options.push_str(".accept_json()"),
            ("asJson", []) => {}
            ("asForm", []) => form = true,
            ("withoutVerifying", []) => options.push_str(".configure_transport(|transport| transport.danger_accept_invalid_certs(true))"),
            (other, _) => return Err(Gap::Unbound(format!("Http::{other}()"))),
        }
    }
    let (name, args) = &calls[at];
    let method = match name.strip_prefix('$') {
        Some(var) => {
            let v = ctx.expr(&Expr::Var(var.to_owned()), None)?;
            if v.ty != other(METHOD) {
                return Err(Gap::Untyped(format!("HTTP method from {}", v.ty)));
            }
            v.code
        }
        None => verb(name)?,
    };
    let url = text(ctx, arg(args, 0).ok_or_else(|| Gap::Unsupported("request without a URL".into()))?)?;
    let data = match arg(args, 1) {
        Some(d) => {
            let v = ctx.expr(d, Some(&other(DATA)))?;
            if v.ty != other(DATA) {
                return Err(Gap::Untyped(format!("request data of {}", v.ty)));
            }
            v.code
        }
        None => "crate::extensions::NO_DATA".into(),
    };
    let mut code = format!(
        "crate::extensions::with_data(laravel::http::client::request({method}.clone(), {url}){options}, &{method}, {data}, {form}).await?"
    );
    if calls.len() > at + 1 {
        code = format!("crate::extensions::throw({code})?");
    }
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(code, other(RESPONSE)))
}

fn response(ctx: &mut Ctx<'_>, r: V, name: &str, args: &[Arg]) -> Result<V, Gap> {
    let r_code = wrap(&r);
    Ok(match (name, args) {
        ("successful" | "failed" | "clientError" | "serverError", []) => value(format!("{r_code}.{}()", ident(name)), Ty::Bool),
        ("status", []) => value(format!("i64::from({r_code}.status().as_u16())"), Ty::Int("i64")),
        ("body", []) => value(format!("{r_code}.text().into_owned()"), Ty::Str),
        ("json", [Arg { value: Expr::Str(mark), .. }]) if mark.starts_with(super::shapes::MARK) => {
            let shape = mark.trim_start_matches(super::shapes::MARK);
            let (shape, default) = match shape.strip_suffix("|default") {
                Some(s) => (s.to_owned(), true),
                None => (shape.to_owned(), false),
            };
            ctx.uses.insert(ctx.schema.path(&shape));
            if default {
                value(format!("{r_code}.json::<{shape}>().unwrap_or_default()"), Ty::Model(shape))
            } else {
                value(format!("{r_code}.json::<{shape}>().ok()"), Ty::Opt(Box::new(Ty::Model(shape))))
            }
        }
        ("json", []) => value(format!("{r_code}.json::<serde::de::IgnoredAny>().ok()"), other("Option<serde::de::IgnoredAny>")),
        ("throw", []) => {
            ctx.fallible = true;
            value(format!("crate::extensions::throw({r_code})?"), other(RESPONSE))
        }
        (other_name, _) => return Err(Gap::Unbound(format!("Response::{other_name}()"))),
    })
}

fn shape_field(ctx: &mut Ctx<'_>, base: V, key: &str) -> Option<Result<V, Gap>> {
    let (shape, optional) = match &base.ty {
        Ty::Model(m) => (m.clone(), false),
        Ty::Opt(inner) => match &**inner {
            Ty::Model(m) => (m.clone(), true),
            _ => return None,
        },
        _ => return None,
    };
    let info = ctx.schema.model(&shape).filter(|i| i.dir == super::JSON_DIR)?;
    let Some((field, ty)) = info.field(key) else {
        return Some(Err(Gap::Unbound(format!("{shape} has no field `{key}`"))));
    };
    let list = matches!(ty, Ty::List(_));
    let tail = if list { ".unwrap_or_default()" } else { "" };
    let code = if LENIENT_DEPTH.with(|d| d.get()) > 0 {
        if optional {
            format!("{}.as_ref().and_then(|v| v.{field}.clone().flatten()){tail}", wrap(&base))
        } else {
            format!("{}.{field}.clone().flatten(){tail}", wrap(&base))
        }
    } else {
        ctx.fallible = true;
        let owner = if optional { format!("crate::extensions::offset({}.as_ref())?", wrap(&base)) } else { wrap(&base) };
        format!("crate::extensions::key(&{owner}.{field}, {})?.cloned(){tail}", rust_string(key))
    };
    Some(Ok(value(code, ty)))
}

fn call(ctx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Option<Result<V, Gap>> {
    match (name, args) {
        ("is_numeric", [subject]) => Some(ctx.expr(&subject.value, Some(&Ty::Str)).and_then(|v| match &v.ty {
            Ty::Str => Ok(value(format!("crate::extensions::is_numeric(&{})", wrap(&v)), Ty::Bool)),
            Ty::StrRef => Ok(value(format!("crate::extensions::is_numeric({})", v.code), Ty::Bool)),
            other => Err(Gap::Untyped(format!("is_numeric of {other}"))),
        })),
        ("substr", [subject, Arg { value: Expr::Int(start), .. }, rest @ ..]) if *start > 0 => {
            let take = match rest.first().map(|a| &a.value) {
                None => String::new(),
                Some(Expr::Int(n)) if *n >= 0 => format!(".take({n})"),
                Some(_) => return Some(Err(Gap::Untyped("substr with a computed length".into()))),
            };
            Some(text(ctx, &subject.value).map(|s| value(format!("{}.chars().skip({start}){take}.collect::<String>()", s.trim_start_matches('&')), Ty::Str)))
        }
        ("number_format", [subject, rest @ ..]) => Some(number_format(ctx, &subject.value, rest)),
        ("route", [Arg { value: Expr::Str(route), .. }, rest @ ..]) => Some(route_url(ctx, route, rest)),
        ("urlencode", [subject]) => Some(text(ctx, &subject.value).map(|s| {
            value(format!("form_urlencoded::byte_serialize({}.as_bytes()).collect::<String>()", s.trim_start_matches('&')), Ty::Str)
        })),
        ("rtrim" | "ltrim" | "trim", [subject, Arg { value: Expr::Str(chars), .. }]) => {
            let method = match name {
                "rtrim" => "trim_end_matches",
                "ltrim" => "trim_start_matches",
                _ => "trim_matches",
            };
            let set: Vec<String> = chars.chars().map(|c| format!("{c:?}")).collect();
            Some(ctx.expr(&subject.value, Some(&Ty::Str)).and_then(|v| {
                let call = format!("{}.{method}([{}])", wrap(&v), set.join(", "));
                match &v.ty {
                    Ty::Str | Ty::StrRef if v.place || v.ty == Ty::StrRef => Ok(value(call, Ty::StrRef)),
                    Ty::Str => Ok(value(format!("{call}.to_owned()"), Ty::Str)),
                    other => Err(Gap::Untyped(format!("{name} of {other}"))),
                }
            }))
        }
        _ => None,
    }
}

fn route_url(ctx: &mut Ctx<'_>, route: &str, args: &[Arg]) -> Result<V, Gap> {
    let uri = ctx.schema.routes.get(route).cloned().ok_or_else(|| Gap::Unbound(format!("route('{route}')")))?;
    let mut format = String::from("/");
    let mut values = Vec::new();
    let mut rest = uri.trim_start_matches('/');
    let mut given = args.iter();
    while let Some(start) = rest.find('{') {
        format.push_str(&rest[..start].replace('{', "{{").replace('}', "}}"));
        let end = rest[start..].find('}').map(|e| start + e).ok_or_else(|| Gap::Unsupported(format!("route('{route}') URI")))?;
        let Some(a) = given.next() else { return Err(Gap::Unsupported(format!("route('{route}') without its parameters"))) };
        format.push_str("{}");
        values.push(route_param(ctx, &a.value)?);
        rest = &rest[end + 1..];
    }
    let mut query = Vec::new();
    for a in given {
        let shown = route_param(ctx, &a.value)?;
        query.push(format!("crate::extensions::rawurlencode(&{shown}.to_string())"));
    }
    format.push_str(&rest.replace('{', "{{").replace('}', "}}"));
    if !query.is_empty() {
        format.push('?');
        format.push_str(&vec!["{}"; query.len()].join("&"));
        values.extend(query);
    }
    let path = if values.is_empty() { rust_string(&format) } else { format!("&format!({}, {})", rust_string(&format), values.join(", ")) };
    ctx.notes.insert(format!("{}: route('{route}') becomes laravel::url::to(\"/{uri}\") because its handler is not translated", ctx.model.name));
    Ok(value(format!("laravel::url::to({path})"), Ty::Str))
}

fn data_literal(ctx: &mut Ctx<'_>, items: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
    if items.is_empty() {
        return Ok(value("crate::extensions::NO_DATA".into(), other(DATA)));
    }
    let first = match &items[0].0 {
        Some(Expr::Str(k)) => studly(super::field_ident(k).trim_start_matches("r#")),
        _ => return Err(Gap::Untyped("request data that is a list".into())),
    };
    let name = format!("{}{first}Body", ctx.model.name);
    let code = body(ctx, items, &name)?;
    Ok(value(format!("Some(&{code})"), other(DATA)))
}

fn body(ctx: &mut Ctx<'_>, items: &[(Option<Expr>, Expr)], name: &str) -> Result<String, Gap> {
    let mut fields = Vec::new();
    let mut values = Vec::new();
    for (k, v) in items {
        let Some(Expr::Str(key)) = k else { return Err(Gap::Untyped("request data key".into())) };
        let rust = super::field_ident(key);
        let (ty, code) = match v {
            Expr::Array(inner) if !inner.is_empty() && inner.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                let nested = format!("{name}{}", studly(rust.trim_start_matches("r#")));
                let code = body(ctx, inner, &nested)?;
                (nested, code)
            }
            _ => {
                let v = ctx.expr(v, None)?;
                let ty = match &v.ty {
                    Ty::StrRef => Ty::Str,
                    Ty::Str | Ty::Int(_) | Ty::Float | Ty::Bool => v.ty.clone(),
                    Ty::Opt(inner) if matches!(**inner, Ty::Str | Ty::StrRef | Ty::Int(_) | Ty::Float | Ty::Bool) => Ty::Opt(Box::new(inner.owned())),
                    other => return Err(Gap::Untyped(format!("request data value of {other}"))),
                };
                (ty.to_string(), owned(&v))
            }
        };
        values.push(format!("{rust}: {code}"));
        fields.push((key.clone(), rust, ty));
    }
    let unit = ctx.model.name.clone();
    let keys: Vec<&String> = fields.iter().map(|(k, _, _)| k).collect();
    let name = BODIES.with(|b| {
        let mut b = b.borrow_mut();
        let mut n = 1;
        loop {
            let candidate = if n == 1 { name.to_owned() } else { format!("{name}{n}") };
            match b.get(&candidate) {
                Some((u, f)) if *u != unit || f.iter().map(|(k, _, _)| k).collect::<Vec<_>>() != keys => n += 1,
                _ => {
                    b.insert(candidate.clone(), (unit.clone(), fields.clone()));
                    break candidate;
                }
            }
        }
    });
    Ok(format!("{name} {{ {} }}", values.join(", ")))
}

fn number_format(ctx: &mut Ctx<'_>, subject: &Expr, rest: &[Arg]) -> Result<V, Gap> {
    let decimals = match rest.first().map(|a| &a.value) {
        None => 0,
        Some(Expr::Int(n)) => *n,
        _ => return Err(Gap::Untyped("number_format precision".into())),
    };
    let literal = |i: usize, default: &str| match rest.get(i).map(|a| &a.value) {
        None => Ok(default.to_owned()),
        Some(Expr::Str(s)) => Ok(s.clone()),
        _ => Err(Gap::Untyped("number_format separators".into())),
    };
    let (point, separator) = (literal(1, ".")?, literal(2, ",")?);
    let v = ctx.expr(subject, Some(&Ty::Decimal))?;
    let decimal = match &v.ty {
        Ty::Decimal if v.place => format!("&{}", v.code),
        Ty::Decimal => format!("&{}", wrap(&v)),
        Ty::Float => format!("&laravel::numeric::Decimal::try_from({}).unwrap_or_default()", v.code),
        Ty::Int(_) => format!("&laravel::numeric::Decimal::from({})", v.code),
        other => return Err(Gap::Untyped(format!("number_format of {other}"))),
    };
    Ok(value(
        format!("crate::support::number_format({decimal}, {decimals}, {}, {})", rust_string(&point), rust_string(&separator)),
        Ty::Str,
    ))
}

fn route_param(ctx: &mut Ctx<'_>, arg: &Expr) -> Result<String, Gap> {
    let v = ctx.expr(arg, None)?;
    match &v.ty {
        Ty::Model(m) if let Some(key) = super::route_key(m) => {
            let mut this = |e: &Expr| matches!(e, Expr::Var(t) if t == "this").then(|| Expr::Var("model".into()));
            let key = super::map_stmts(&[super::super::ast::Stmt::Return(Some(key))], &mut this);
            let [super::super::ast::Stmt::Return(Some(key))] = key.as_slice() else { unreachable!() };
            let (async_before, fallible_before) = (ctx.is_async, ctx.fallible);
            ctx.is_async = false;
            ctx.fallible = false;
            let code = super::payments::with_narrowed("model", Ty::Model(m.clone()), || text(ctx, key));
            let pure = !ctx.is_async && !ctx.fallible;
            ctx.is_async = async_before;
            ctx.fallible = fallible_before;
            let code = code?;
            if !pure {
                return Err(Gap::Unsupported(format!("{m} route key that awaits")));
            }
            let code = if code.starts_with('&') { format!("{}.to_owned()", code.trim_start_matches('&')) } else { format!("{code}.to_string()") };
            ROUTE_KEYS.with(|k| k.borrow_mut().insert(m.clone(), code));
            Ok(format!("crate::extensions::{}_route_key({})", crate::naming::snake(m), if v.place { format!("&{}", v.code) } else { format!("&{}", wrap(&v)) }))
        }
        Ty::Model(m) => {
            let info = ctx.schema.model(m).ok_or_else(|| Gap::Unbound(m.clone()))?;
            let (field, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{m} key")))?;
            Ok(format!("{}.{field}", wrap(&v)))
        }
        Ty::Int(_) | Ty::Str | Ty::StrRef => Ok(v.code.clone()),
        other => Err(Gap::Untyped(format!("route parameter of {other}"))),
    }
}
