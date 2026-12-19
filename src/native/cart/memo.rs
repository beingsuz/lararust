use super::super::ast::{Arg, Body, Expr, Stmt};
use super::super::events::map_stmts;
use super::super::lower::{Gap, ParamInfo};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use crate::naming::rust_string;

static MEMOIZED: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

pub fn register(model: &str, method: &str) {
    MEMOIZED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(format!("{model}::{method}"));
}

pub fn memoized(model: &str, method: &str) -> bool {
    MEMOIZED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&format!("{model}::{method}"))
}

pub struct Once {
    pub body: Vec<Stmt>,
    pub uses: Vec<String>,
}

pub fn split(body: &[Stmt], params: &[String]) -> Option<Once> {
    let [Stmt::Return(Some(Expr::Call(f, args)))] = body else { return None };
    let [Arg { value: Expr::Closure(c), .. }] = args.as_slice() else { return None };
    if f != "once" || !c.params.is_empty() {
        return None;
    }
    let body = match &c.body {
        Body::Expr(e) => vec![Stmt::Return(Some((**e).clone()))],
        Body::Block(b) => b.clone(),
    };
    let mut uses = Vec::new();
    map_stmts(&body, &mut |e| {
        if let Expr::Var(v) = e
            && params.contains(v)
            && !uses.contains(v)
        {
            uses.push(v.clone());
        }
        None
    });
    Some(Once { body, uses })
}

pub fn key(schema: &Schema, info: &ModelInfo, method: &str, params: &[ParamInfo], uses: &[String]) -> Result<String, Gap> {
    let site = rust_string(&format!("{}::{method}", info.name));
    let mut parts = vec![site];
    for name in uses {
        let p = params.iter().find(|p| p.php == *name).ok_or_else(|| Gap::Untyped(format!("once() use ${name}")))?;
        let id = |model: &str| schema.model(model).and_then(|m| m.field(&m.key)).map(|(field, _)| field);
        parts.push(match &p.ty {
            Ty::Model(m) => format!("{}.{}", p.rust, id(m).ok_or_else(|| Gap::Untyped(format!("once() key of {m}")))?),
            Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => {
                let Ty::Model(m) = &**inner else { unreachable!() };
                format!("{}.as_ref().map(|m| m.{})", p.rust, id(m).ok_or_else(|| Gap::Untyped(format!("once() key of {m}")))?)
            }
            Ty::Str | Ty::StrRef => format!("{}.to_owned()", p.rust),
            t if t.is_copy() => p.rust.clone(),
            other => return Err(Gap::Untyped(format!("once() keyed by {other}"))),
        });
    }
    Ok(format!("({},)", parts.join(", ")))
}

pub fn wrap(lines: Vec<String>, key: &str, ret: &str) -> Vec<String> {
    let mut out = vec![
        format!("let memo = crate::support::memo({key}).await;"),
        "if let Some(value) = crate::support::remembered(&memo) {".into(),
        "    return Ok(value);".into(),
        "}".into(),
        format!("let value: laravel::Result<{ret}> = async {{"),
    ];
    out.extend(lines.iter().map(|l| super::super::lower::indent(l, 1)));
    out.push("}".into());
    out.push(".await;".into());
    out.push("crate::support::remember(&memo, value?)".into());
    out
}

pub const SUPPORT: &str = "pub type Memo<T> = std::sync::Arc<std::sync::Mutex<Option<T>>>;

pub async fn memo<K: std::hash::Hash + Send + 'static, T: Send + 'static>(key: K) -> Memo<T> {
    laravel::once_for(key, async |_| Memo::<T>::default()).await
}

pub fn remembered<T: Clone>(memo: &Memo<T>) -> Option<T> {
    memo.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

pub fn remember<T: Clone>(memo: &Memo<T>, value: T) -> laravel::Result<T> {
    *memo.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value.clone());
    Ok(value)
}
";
