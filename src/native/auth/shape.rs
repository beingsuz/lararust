use std::collections::BTreeSet;

use super::lower::{Lowered, TRUTHY, Val};
use crate::native::ast::{Arg, Expr, Part, Stmt};
use crate::native::lower::Gap;
use crate::native::ty::Ty;

pub fn stored_name(key: &str) -> String {
    let studly: String = key
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut c = s.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect();
    format!("Stored{studly}")
}

pub(super) fn coerce_field(v: &Val, ty: &Ty) -> Option<String> {
    match (ty, &v.ty) {
        (a, b) if a == b => Some(v.code.clone()),
        (Ty::Int("u64"), Ty::Int(_)) => Some(v.code.clone()),
        (Ty::Timestamp, Ty::Zoned) => Some(format!("{}.timestamp()", v.code)),
        (Ty::Opt(inner), Ty::Opt(got)) if **inner == Ty::Timestamp && **got == Ty::Zoned => {
            Some(v.code.replace("Some(", "Some((").replace(") } else", ").timestamp()) } else"))
        }
        (Ty::Opt(inner), got) if **inner == *got => Some(format!("Some({})", v.code)),
        _ => None,
    }
}

pub(super) fn truthy(v: Val) -> Lowered<String> {
    Ok(match &v.ty {
        Ty::Bool => v.code,
        Ty::Opt(inner) => match &**inner {
            Ty::Str | Ty::StrRef => format!("{}.as_deref().is_some_and({TRUTHY})", v.code),
            Ty::Bool => format!("{}.unwrap_or_default()", v.code),
            _ => format!("{}.is_some()", v.code),
        },
        other => return Err(Gap::Untyped(format!("truthiness of {other:?}"))),
    })
}

pub fn negate(c: &str) -> String {
    if let Some(inner) = c.strip_prefix("!(").and_then(|r| r.strip_suffix(')'))
        && balanced(inner)
    {
        return inner.to_owned();
    }
    if let Some(rest) = c.strip_suffix(".is_none()")
        && !rest.contains(' ')
    {
        return format!("{rest}.is_some()");
    }
    if let Some(rest) = c.strip_suffix(".is_some()")
        && !rest.contains(' ')
    {
        return format!("{rest}.is_none()");
    }
    if let Some(rest) = c.strip_prefix('!')
        && !rest.contains(' ')
    {
        return rest.to_owned();
    }
    if top_level_space(c) { format!("!({c})") } else { format!("!{c}") }
}

pub(super) fn top_level_space(s: &str) -> bool {
    let mut depth = 0i32;
    let mut quoted = false;
    for ch in s.chars() {
        match ch {
            '"' => quoted = !quoted,
            '(' | '[' | '{' | '|' if !quoted && ch != '|' => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            ' ' if !quoted && depth == 0 => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn balanced(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

pub(super) fn paren_or(c: &str, op: &str) -> String {
    if op == "&&" && c.contains(" || ") { format!("({c})") } else { c.to_owned() }
}

pub(super) fn indent(line: String) -> String {
    line.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

pub(super) fn is_this(e: &Expr) -> bool {
    matches!(e, Expr::Var(v) if v == "this")
}

pub(super) fn is_config(e: &Expr, key: &str) -> bool {
    matches!(e, Expr::Call(f, args) if f == "config" && matches!(args.as_slice(), [Arg { value: Expr::Str(k), .. }] if k == key))
}

pub(super) fn is_config_arg(args: &[Arg], key: &str) -> bool {
    matches!(args, [a] if is_config(&a.value, key))
}

pub(super) fn flatten_concat<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::Binary(op, a, b) if op == "." => {
            flatten_concat(a, out);
            flatten_concat(b, out);
        }
        Expr::Interp(parts) => {
            for part in parts {
                match part {
                    Part::Expr(e) => out.push(e),
                    Part::Text(_) => out.push(e),
                }
            }
        }
        other => out.push(other),
    }
}

pub(super) fn ends_in_return(stmts: &[Stmt]) -> bool {
    matches!(stmts.last(), Some(Stmt::Return(_)))
}

pub(super) fn assigns(stmt: &Stmt, name: &str) -> bool {
    assigned_value(stmt, name).is_some()
}

pub(super) fn assigned_value<'s>(stmt: &'s Stmt, name: &str) -> Option<&'s Expr> {
    match stmt {
        Stmt::Expr(Expr::Assign(t, v)) if matches!(&**t, Expr::Var(n) if n == name) => Some(v),
        Stmt::If(arms, otherwise) => arms
            .iter()
            .flat_map(|(_, b)| b.iter())
            .chain(otherwise.iter().flatten())
            .find_map(|s| assigned_value(s, name)),
        _ => None,
    }
}

pub(super) fn mentions(stmt: &Stmt, name: &str) -> bool {
    let mut found = false;
    walk_stmt(stmt, &mut |e| {
        if matches!(e, Expr::Var(v) if v == name) {
            found = true;
        }
    });
    found
}

pub(super) fn validated_fields(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for stmt in body {
        if let Stmt::Expr(Expr::Method(this, name, args)) = stmt
            && is_this(this)
            && name == "validate"
            && let Some(Arg { value: Expr::Array(items), .. }) = args.first()
        {
            for (k, _) in items {
                if let Some(Expr::Str(k)) = k {
                    out.insert(k.clone());
                }
            }
        }
    }
    out
}

pub fn walk_stmt(stmt: &Stmt, f: &mut impl FnMut(&Expr)) {
    match stmt {
        Stmt::Expr(e) | Stmt::Return(Some(e)) => walk_expr(e, f),
        Stmt::If(arms, otherwise) => {
            for (c, b) in arms {
                walk_expr(c, f);
                b.iter().for_each(|s| walk_stmt(s, f));
            }
            otherwise.iter().flatten().for_each(|s| walk_stmt(s, f));
        }
        _ => {}
    }
}

pub fn walk_expr(e: &Expr, f: &mut impl FnMut(&Expr)) {
    f(e);
    match e {
        Expr::Prop(r, _, _) => walk_expr(r, f),
        Expr::Call(_, args) | Expr::Static(_, _, args) | Expr::New(_, args) => args.iter().for_each(|a| walk_expr(&a.value, f)),
        Expr::Method(r, _, args) => {
            walk_expr(r, f);
            args.iter().for_each(|a| walk_expr(&a.value, f));
        }
        Expr::Binary(_, a, b) | Expr::Assign(a, b) | Expr::AssignOp(_, a, b) => {
            walk_expr(a, f);
            walk_expr(b, f);
        }
        Expr::Unary(_, a) | Expr::Cast(_, a) | Expr::Throw(a) => walk_expr(a, f),
        Expr::Ternary(c, t, e2) => {
            walk_expr(c, f);
            if let Some(t) = t {
                walk_expr(t, f);
            }
            walk_expr(e2, f);
        }
        Expr::Index(r, k) => {
            walk_expr(r, f);
            if let Some(k) = k {
                walk_expr(k, f);
            }
        }
        Expr::Array(items) => {
            for (k, v) in items {
                if let Some(k) = k {
                    walk_expr(k, f);
                }
                walk_expr(v, f);
            }
        }
        Expr::Interp(parts) => {
            for p in parts {
                if let Part::Expr(e) = p {
                    walk_expr(e, f);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn infer_return(body: &[Stmt]) -> Ty {
    let mut values = Vec::new();
    for stmt in body {
        collect_returns(stmt, &mut values);
    }
    match (values.iter().any(|v| matches!(v, Expr::Null)), values.is_empty()) {
        (_, true) => Ty::Unit,
        (true, false) => Ty::Other("OptResponse".into()),
        (false, false) => Ty::Other("Response".into()),
    }
}

fn collect_returns<'s>(stmt: &'s Stmt, out: &mut Vec<&'s Expr>) {
    match stmt {
        Stmt::Return(Some(e)) => out.push(e),
        Stmt::If(arms, otherwise) => {
            for (_, b) in arms {
                b.iter().for_each(|s| collect_returns(s, out));
            }
            otherwise.iter().flatten().for_each(|s| collect_returns(s, out));
        }
        _ => {}
    }
}

pub(super) fn short_expr(e: &Expr) -> String {
    let text = format!("{e:?}");
    text.chars().take(60).collect()
}
