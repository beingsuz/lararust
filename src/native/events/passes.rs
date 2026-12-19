use std::collections::{BTreeMap, BTreeSet};

use super::super::lower::Gap;
use super::ast::{self, Arg, Body, Class, Expr, Stmt};
use super::bind::{BACKGROUND, SEND};
use crate::naming::snake;
use super::{Binding, Inventory, SENDERS, all_stmts, resolve};

pub(super) struct Prepared {
    pub(super) body: Vec<Stmt>,
    pub(super) sends: Vec<String>,
}

pub(super) fn prepare(body: &[Stmt], class: &Class, inv: &Inventory, event: Option<(&str, &str)>) -> Result<Prepared, Gap> {
    let body = once_guards(&each_loops(&fold_text(&inline_private(body, class)?)));
    let body = qualify(&body, class);
    let body = match event {
        Some((var, fqcn)) => specialize(&body, var, fqcn, class),
        None => body,
    };
    let mut sends = Vec::new();
    let body = strip(&body, inv, &mut sends);
    let body = dead_stores(&body);
    let body = alias(&body);
    let body = hoist(&body);
    Ok(Prepared { body, sends })
}

pub(super) const CHANGES_HAS: &str = "__changes_has";
pub(super) const CHANGES_OLD: &str = "__changes_old";

pub(super) fn subject(body: &[Stmt], var: &str, model: &str, changes: Option<&str>, inv: &Inventory) -> Vec<Stmt> {
    let transient = inv.transient.get(model);
    map_stmts(body, &mut |e| match e {
        Expr::Method(r, m, args) if matches!(&**r, Expr::Var(v) if v == var) => {
            let path = changes?;
            let marker = match m.as_str() {
                "isDirty" | "wasChanged" => CHANGES_HAS,
                "getOriginal" => CHANGES_OLD,
                _ => return None,
            };
            let [Arg { value: Expr::Str(column), .. }] = args.as_slice() else { return None };
            let arg = |v: &str| Arg { name: None, value: Expr::Str(v.to_owned()) };
            Some(Expr::Call(marker.into(), vec![arg(path), arg(model), arg(column)]))
        }
        Expr::Prop(r, p, _) if matches!(&**r, Expr::Var(v) if v == var) => transient.and_then(|t| t.get(p)).cloned(),
        _ => None,
    })
}

fn once_guards(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Unsupported(kind) if kind.contains("static") => {}
            Stmt::If(arms, None)
                if arms.len() == 1
                    && matches!(&arms[0].0, Expr::Unary(op, x) if op == "!" && matches!(&**x, Expr::Var(_)))
                    && matches!(arms[0].1.last(), Some(Stmt::Expr(Expr::Assign(l, r))) if matches!(&**r, Expr::Bool(true)) && matches!((&**l, &arms[0].0), (Expr::Var(a), Expr::Unary(_, x)) if matches!(&**x, Expr::Var(b) if a == b))) =>
            {
                let body = &arms[0].1;
                out.extend(once_guards(&body[..body.len() - 1]));
            }
            Stmt::Expr(Expr::Method(recv, name, args)) if name == "terminating" && matches!(&**recv, Expr::Call(f, a) if f == "app" && a.is_empty()) => {
                match args.as_slice() {
                    [Arg { value: Expr::Closure(c), .. }] => match &c.body {
                        Body::Expr(e) => out.push(Stmt::Expr((**e).clone())),
                        Body::Block(b) => out.extend(b.clone()),
                    },
                    _ => out.push(stmt.clone()),
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

pub(super) fn chain(e: &Expr) -> Option<(String, String)> {
    let (Expr::Prop(r, _, _) | Expr::Method(r, _, _)) = e else { return None };
    let Expr::Prop(inner, prop, _) = &**r else { return None };
    let Expr::Var(var) = &**inner else { return None };
    (var != "this").then(|| (var.clone(), prop.clone()))
}

pub(super) fn mentions(stmt: &Stmt, var: &str, prop: &str) -> bool {
    let mut found = false;
    let _ = map_stmt(stmt, &mut |e| {
        if chain(e).is_some_and(|(v, p)| v == var && p == prop) {
            found = true;
        }
        None
    });
    found
}

pub(super) fn writes_to(body: &[Stmt], var: &str, prop: &str) -> bool {
    all_stmts(body).iter().any(|s| match s {
        Stmt::Expr(Expr::Assign(l, _) | Expr::AssignOp(_, l, _)) => match &**l {
            Expr::Var(v) => v == var,
            Expr::Prop(r, p, _) => p == prop && matches!(&**r, Expr::Var(v) if v == var),
            _ => false,
        },
        _ => false,
    })
}

fn assignments(body: &[Stmt], var: &str) -> usize {
    all_stmts(body)
        .iter()
        .filter(|s| matches!(s, Stmt::Expr(Expr::Assign(l, _) | Expr::AssignOp(_, l, _)) if matches!(&**l, Expr::Var(v) if v == var)))
        .count()
}

pub(super) fn alias(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = body.to_vec();
    loop {
        let found = out.iter().enumerate().find_map(|(i, s)| match s {
            Stmt::Expr(Expr::Assign(l, r)) => match (&**l, &**r) {
                (Expr::Var(x), Expr::Var(y)) if x != y && assignments(&out, x) == 1 && assignments(&out, y) == 0 => Some((i, x.clone(), (**r).clone())),
                (Expr::Var(x), Expr::Bool(_) | Expr::Int(_) | Expr::Str(_)) if assignments(&out, x) == 1 => Some((i, x.clone(), (**r).clone())),
                _ => None,
            },
            _ => None,
        });
        let Some((i, x, y)) = found else { return out };
        out.remove(i);
        out = substitute(&out, &x, &y);
    }
}

pub(super) fn hoist(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = body.to_vec();
    for _ in 0..8 {
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        let _ = map_stmts(&out, &mut |e| {
            if let Some(key) = chain(e) {
                *counts.entry(key).or_default() += 1;
            }
            None
        });
        let Some(((var, prop), _)) = counts.into_iter().find(|(_, n)| *n >= 1) else { return out };
        let Some(first) = out.iter().position(|s| mentions(s, &var, &prop)) else { return out };
        let unconditional = match &out[first] {
            Stmt::If(arms, _) => mentions(&Stmt::Expr(arms[0].0.clone()), &var, &prop),
            Stmt::Expr(_) | Stmt::Return(_) => true,
            _ => false,
        };
        if !unconditional || writes_to(&out[first..], &var, &prop) {
            return out;
        }
        let local = if reads(&out, &prop) == 0 && !writes_to(&out, &prop, "") { prop.clone() } else { format!("{prop}Relation") };
        let target = Expr::Prop(Box::new(Expr::Var(var.clone())), prop.clone(), false);
        let replaced = map_stmts(&out, &mut |e| match e {
            Expr::Prop(r, p, _) if *p == prop && matches!(&**r, Expr::Var(v) if *v == var) => Some(Expr::Var(local.clone())),
            _ => None,
        });
        out = replaced;
        out.insert(first, Stmt::Expr(Expr::Assign(Box::new(Expr::Var(local)), Box::new(target))));
    }
    out
}

fn returned_expr(method: &ast::Method, args: &[Arg], class: &Class) -> Option<Expr> {
    let mut env: BTreeMap<String, Expr> = BTreeMap::new();
    for (p, a) in method.params.iter().zip(args) {
        env.insert(p.name.clone(), a.value.clone());
    }
    let subst = |e: &Expr, env: &BTreeMap<String, Expr>| {
        map_expr(e, &mut |x| match x {
            Expr::Var(v) => env.get(v).cloned(),
            _ => None,
        })
    };
    let (last, init) = method.body.split_last()?;
    for stmt in init {
        let Stmt::Expr(Expr::Assign(l, r)) = stmt else { return None };
        let Expr::Var(v) = &**l else { return None };
        let value = subst(r, &env);
        env.insert(v.clone(), value);
    }
    let Stmt::Return(Some(e)) = last else { return None };
    let _ = class;
    Some(subst(e, &env))
}

fn inline_values(body: &[Stmt], class: &Class) -> Vec<Stmt> {
    map_stmts(body, &mut |e| match e {
        Expr::Method(recv, name, args) if matches!(&**recv, Expr::Var(v) if v == "this") => {
            let method = class.methods.iter().find(|m| m.name == *name)?;
            let inlined = returned_expr(method, args, class)?;
            Some(fold_text(&inline_values(&[Stmt::Expr(inlined)], class))).and_then(|mut v| match v.pop() {
                Some(Stmt::Expr(e)) => Some(e),
                _ => None,
            })
        }
        _ => None,
    })
}

pub(super) fn fold_text(body: &[Stmt]) -> Vec<Stmt> {
    fn text(e: &Expr) -> Option<String> {
        match e {
            Expr::Str(s) => Some(s.clone()),
            Expr::Int(n) => Some(n.to_string()),
            _ => None,
        }
    }
    let mut out = body.to_vec();
    for _ in 0..4 {
        out = map_stmts(&out, &mut |e| match e {
            Expr::Interp(parts) => {
                let mut joined = String::new();
                for part in parts {
                    match part {
                        ast::Part::Text(t) => joined.push_str(t),
                        ast::Part::Expr(e) => joined.push_str(&text(e)?),
                    }
                }
                Some(Expr::Str(joined))
            }
            Expr::Binary(op, l, r) if op == "." => Some(Expr::Str(format!("{}{}", text(l)?, text(r)?))),
            _ => None,
        });
    }
    out
}

pub(super) fn inline_private(body: &[Stmt], class: &Class) -> Result<Vec<Stmt>, Gap> {
    let body = &inline_values(body, class);
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Expr(Expr::Method(recv, name, args)) if matches!(&**recv, Expr::Var(v) if v == "this") => {
                let Some(method) = class.methods.iter().find(|m| m.name == *name) else {
                    return Err(Gap::Unbound(format!("{}::{name}()", class.name)));
                };
                if all_stmts(&method.body).iter().any(|s| matches!(s, Stmt::Return(Some(_)))) {
                    return Err(Gap::Unsupported(format!("{}::{name}() returns a value", class.name)));
                }
                let mut inlined = inline_private(&method.body, class)?;
                for (p, a) in method.params.iter().zip(args) {
                    inlined = substitute(&inlined, &p.name, &a.value);
                }
                if inlined.iter().any(|s| matches!(s, Stmt::Return(_))) {
                    return Err(Gap::Unsupported(format!("{}::{name}() returns early", class.name)));
                }
                out.extend(inlined);
            }
            Stmt::If(arms, otherwise) => {
                let mut new_arms = Vec::new();
                for (c, b) in arms {
                    new_arms.push((c.clone(), inline_private(b, class)?));
                }
                let otherwise = match otherwise {
                    Some(b) => Some(inline_private(b, class)?),
                    None => None,
                };
                out.push(Stmt::If(new_arms, otherwise));
            }
            other => out.push(other.clone()),
        }
    }
    Ok(out)
}

pub fn map_stmts(body: &[Stmt], f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Vec<Stmt> {
    body.iter().map(|s| map_stmt(s, f)).collect()
}

pub(super) fn map_stmt(stmt: &Stmt, f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Stmt {
    match stmt {
        Stmt::Expr(e) => Stmt::Expr(map_expr(e, f)),
        Stmt::Return(e) => Stmt::Return(e.as_ref().map(|e| map_expr(e, f))),
        Stmt::If(arms, otherwise) => {
            Stmt::If(arms.iter().map(|(c, b)| (map_expr(c, f), map_stmts(b, f))).collect(), otherwise.as_ref().map(|b| map_stmts(b, f)))
        }
        Stmt::Foreach(e, k, v, b) => Stmt::Foreach(map_expr(e, f), k.clone(), v.clone(), map_stmts(b, f)),
        Stmt::While(c, b) => Stmt::While(map_expr(c, f), map_stmts(b, f)),
        Stmt::Try(b, catches) => {
            Stmt::Try(map_stmts(b, f), catches.iter().map(|(t, v, b)| (t.clone(), v.clone(), map_stmts(b, f))).collect())
        }
        other => other.clone(),
    }
}

pub fn map_expr(e: &Expr, f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Expr {
    if let Some(done) = f(e) {
        return done;
    }
    let args = |args: &[Arg], f: &mut dyn FnMut(&Expr) -> Option<Expr>| -> Vec<Arg> {
        args.iter().map(|a| Arg { name: a.name.clone(), value: map_expr(&a.value, f) }).collect()
    };
    match e {
        Expr::Prop(r, n, s) => Expr::Prop(Box::new(map_expr(r, f)), n.clone(), *s),
        Expr::Call(n, a) => Expr::Call(n.clone(), args(a, f)),
        Expr::Method(r, n, a) => {
            let r = map_expr(r, f);
            Expr::Method(Box::new(r), n.clone(), args(a, f))
        }
        Expr::Static(c, n, a) => Expr::Static(c.clone(), n.clone(), args(a, f)),
        Expr::New(c, a) => Expr::New(c.clone(), args(a, f)),
        Expr::Interp(parts) => Expr::Interp(
            parts
                .iter()
                .map(|p| match p {
                    ast::Part::Expr(e) => ast::Part::Expr(map_expr(e, f)),
                    other => other.clone(),
                })
                .collect(),
        ),
        Expr::Array(items) => Expr::Array(items.iter().map(|(k, v)| (k.as_ref().map(|k| map_expr(k, f)), map_expr(v, f))).collect()),
        Expr::Binary(op, l, r) => {
            let l = map_expr(l, f);
            Expr::Binary(op.clone(), Box::new(l), Box::new(map_expr(r, f)))
        }
        Expr::Unary(op, i) => Expr::Unary(op.clone(), Box::new(map_expr(i, f))),
        Expr::Ternary(c, a, b) => {
            let c = map_expr(c, f);
            let a = a.as_ref().map(|a| Box::new(map_expr(a, f)));
            Expr::Ternary(Box::new(c), a, Box::new(map_expr(b, f)))
        }
        Expr::Cast(t, i) => Expr::Cast(t.clone(), Box::new(map_expr(i, f))),
        Expr::Assign(l, r) => {
            let l = map_expr(l, f);
            Expr::Assign(Box::new(l), Box::new(map_expr(r, f)))
        }
        Expr::AssignOp(op, l, r) => {
            let l = map_expr(l, f);
            Expr::AssignOp(op.clone(), Box::new(l), Box::new(map_expr(r, f)))
        }
        Expr::Index(b, k) => {
            let b = map_expr(b, f);
            Expr::Index(Box::new(b), k.as_ref().map(|k| Box::new(map_expr(k, f))))
        }
        Expr::Throw(i) => Expr::Throw(Box::new(map_expr(i, f))),
        Expr::Match(s, arms, d) => {
            let s = map_expr(s, f);
            let arms = arms.iter().map(|(c, v)| (c.iter().map(|c| map_expr(c, f)).collect(), map_expr(v, f))).collect();
            Expr::Match(Box::new(s), arms, d.as_ref().map(|d| Box::new(map_expr(d, f))))
        }
        Expr::Closure(c) => {
            let body = match &c.body {
                Body::Expr(e) => Body::Expr(Box::new(map_expr(e, f))),
                Body::Block(b) => Body::Block(map_stmts(b, f)),
            };
            Expr::Closure(ast::Closure { params: c.params.clone(), body })
        }
        other => other.clone(),
    }
}

pub fn rename_reads(body: &[Stmt], from: &str, to: &str) -> Vec<Stmt> {
    map_stmts(body, &mut |e| match e {
        Expr::Assign(l, r) if matches!(&**l, Expr::Var(v) if v == from) => {
            Some(Expr::Assign(l.clone(), Box::new(rename_reads(&[Stmt::Expr((**r).clone())], from, to).into_iter().next().and_then(|s| match s {
                Stmt::Expr(e) => Some(e),
                _ => None,
            })?)))
        }
        Expr::Var(v) if v == from => Some(Expr::Var(to.to_owned())),
        _ => None,
    })
}

pub(super) fn substitute(body: &[Stmt], var: &str, with: &Expr) -> Vec<Stmt> {
    map_stmts(body, &mut |e| match e {
        Expr::Var(v) if v == var => Some(with.clone()),
        _ => None,
    })
}

pub(super) fn qualify(body: &[Stmt], class: &Class) -> Vec<Stmt> {
    let mut out = map_stmts(body, &mut |e| match e {
        Expr::New(c, a) => Some(Expr::New(format!("\\{}", resolve(c, class)), a.clone())),
        _ => None,
    });
    for stmt in out.iter_mut() {
        *stmt = background(stmt);
    }
    out
}

pub(super) fn background(stmt: &Stmt) -> Stmt {
    if let Stmt::Expr(Expr::Method(recv, name, args)) = stmt
        && name == "afterResponse"
        && args.is_empty()
        && let Expr::Call(f, inner) = &**recv
        && f == "dispatch"
        && let [Arg { value: Expr::Closure(c), .. }] = inner.as_slice()
        && let Body::Block(b) = &c.body
        && let [Stmt::Expr(Expr::Call(e, event))] = b.as_slice()
        && e == "event"
    {
        return Stmt::Expr(Expr::Call(BACKGROUND.into(), event.clone()));
    }
    match stmt {
        Stmt::If(arms, otherwise) => Stmt::If(
            arms.iter().map(|(c, b)| (c.clone(), b.iter().map(background).collect())).collect(),
            otherwise.as_ref().map(|b| b.iter().map(background).collect()),
        ),
        other => other.clone(),
    }
}

pub(super) fn specialize(body: &[Stmt], var: &str, fqcn: &str, class: &Class) -> Vec<Stmt> {
    let mapped = map_stmts(body, &mut |e| match e {
        Expr::Binary(op, l, r) if op == "instanceof" && matches!(&**l, Expr::Var(v) if v == var) => {
            let target = match &**r {
                Expr::Name(n) => resolve(n, class),
                Expr::ClassConst(n, _) => resolve(n, class),
                _ => return None,
            };
            Some(Expr::Bool(target == fqcn.split('#').next().unwrap_or(fqcn)))
        }
        Expr::Prop(r, field, _) if matches!(&**r, Expr::Var(v) if v == var) => Some(Expr::Var(format!("{EVENT_FIELD}{field}"))),
        _ => None,
    });
    fold_stmts(&mapped)
}

pub const EVENT_FIELD: &str = "event__";

pub(super) fn constant(e: &Expr) -> Option<bool> {
    match e {
        Expr::Bool(b) => Some(*b),
        Expr::Unary(op, i) if op == "!" => constant(i).map(|b| !b),
        Expr::Binary(op, l, r) if op == "||" || op == "or" => match (constant(l), constant(r)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        },
        Expr::Binary(op, l, r) if op == "&&" || op == "and" => match (constant(l), constant(r)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn fold_expr(e: &Expr) -> Expr {
    let e = map_expr(e, &mut |inner| match inner {
        Expr::Binary(op, l, r) if op == "&&" || op == "||" => {
            let (l, r) = (fold_expr(l), fold_expr(r));
            Some(match (op.as_str(), constant(&l), constant(&r)) {
                ("&&", Some(true), _) => r,
                ("&&", _, Some(true)) => l,
                ("||", Some(false), _) => r,
                ("||", _, Some(false)) => l,
                (_, Some(_), _) | (_, _, Some(_)) => {
                    Expr::Bool(constant(&Expr::Binary(op.clone(), Box::new(l), Box::new(r))).unwrap_or(false))
                }
                _ => Expr::Binary(op.clone(), Box::new(l), Box::new(r)),
            })
        }
        Expr::Match(subject, arms, default) if matches!(&**subject, Expr::Bool(true)) => {
            for (conds, v) in arms {
                let conds: Vec<Option<bool>> = conds.iter().map(|c| constant(&fold_expr(c))).collect();
                if conds.contains(&Some(true)) {
                    return Some(fold_expr(v));
                }
                if !conds.iter().all(|c| *c == Some(false)) {
                    return None;
                }
            }
            default.as_ref().map(|d| fold_expr(d))
        }
        _ => None,
    });
    e
}

pub(super) fn fold_stmts(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::If(arms, otherwise) => {
                let mut kept = Vec::new();
                let mut rest = otherwise.as_ref().map(|b| fold_stmts(b));
                for (c, b) in arms {
                    let c = fold_expr(c);
                    match constant(&c) {
                        Some(false) => continue,
                        Some(true) => {
                            rest = Some(fold_stmts(b));
                            break;
                        }
                        None => kept.push((c, fold_stmts(b))),
                    }
                }
                match (kept.is_empty(), rest) {
                    (true, Some(b)) => out.extend(b),
                    (true, None) => {}
                    (false, rest) => out.push(Stmt::If(kept, rest)),
                }
            }
            other => out.push(map_stmt(other, &mut |e| Some(fold_expr(e)).filter(|_| matches!(e, Expr::Match(..) | Expr::Binary(..))))),
        }
    }
    out
}

pub(super) fn is_send(e: &Expr) -> Option<String> {
    match e {
        Expr::Static(class, method, _) if SENDERS.contains(&class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class)) => {
            Some(format!("{}::{method}()", class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class)))
        }
        Expr::Method(_, name, _) if name == "notify" => Some("->notify()".into()),
        _ => None,
    }
}

fn simple(e: &Expr) -> bool {
    match e {
        Expr::Var(_) | Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) => true,
        Expr::Prop(r, _, _) => simple(r),
        _ => false,
    }
}

pub(super) fn strip(body: &[Stmt], inv: &Inventory, sends: &mut Vec<String>) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Expr(e) if is_send(e).is_some() => {
                let name = is_send(e).unwrap_or_default();
                match e {
                    Expr::Static(_, method, args) => {
                        let kept: Vec<Arg> = args.iter().filter(|a| simple(&a.value)).cloned().collect();
                        let dropped = args.len() - kept.len();
                        sends.push(if dropped == 0 { name } else { format!("{name} without {dropped} untyped argument(s)") });
                        out.push(Stmt::Expr(Expr::Call(format!("{SEND}{}", snake(method)), kept)));
                    }
                    _ => sends.push(name),
                }
            }
            Stmt::Expr(Expr::Call(f, args)) if f == "event" || f == BACKGROUND => {
                let fqcn = match args.as_slice() {
                    [Arg { value: Expr::New(c, _), .. }] => c.trim_start_matches('\\').to_owned(),
                    _ => String::new(),
                };
                match inv.bindings.get(&fqcn) {
                    Some(Binding::Model(..) | Binding::Hook(..)) => {}
                    _ => out.push(stmt.clone()),
                }
            }
            Stmt::If(arms, otherwise) => {
                let arms: Vec<(Expr, Vec<Stmt>)> = arms.iter().map(|(c, b)| (c.clone(), strip(b, inv, sends))).collect();
                let otherwise = otherwise.as_ref().map(|b| strip(b, inv, sends)).filter(|b| !b.is_empty());
                if arms.iter().all(|(_, b)| b.is_empty()) && otherwise.is_none() {
                    continue;
                }
                out.push(Stmt::If(arms, otherwise));
            }
            Stmt::Try(b, catches) => out.push(Stmt::Try(strip(b, inv, sends), catches.clone())),
            other => out.push(other.clone()),
        }
    }
    out
}

pub(super) fn reads(body: &[Stmt], var: &str) -> usize {
    let mut n = 0;
    let _ = map_stmts(body, &mut |e| {
        match e {
            Expr::Var(v) if v == var => n += 1,
            Expr::Assign(l, r) if matches!(&**l, Expr::Var(v) if v == var) => {
                let _ = map_expr(r, &mut |e| {
                    if matches!(e, Expr::Var(v) if v == var) {
                        n += 1;
                    }
                    None
                });
                return Some(Expr::Null);
            }
            _ => {}
        }
        None
    });
    n
}

pub(super) fn pure(e: &Expr) -> bool {
    match e {
        Expr::Var(_) | Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) | Expr::Null | Expr::Float(_) => true,
        Expr::Array(items) => items.is_empty(),
        Expr::Prop(r, _, _) => pure(r),
        _ => false,
    }
}

pub(super) fn dead_stores(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = body.to_vec();
    loop {
        let mut changed = false;
        let assigned: BTreeSet<String> = all_stmts(&out)
            .iter()
            .filter_map(|s| match s {
                Stmt::Expr(Expr::Assign(l, _)) => match &**l {
                    Expr::Var(v) => Some(v.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for var in assigned {
            if reads(&out, &var) == 0 {
                out = drop_assignments(&out, &var);
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

pub(super) fn drop_assignments(body: &[Stmt], var: &str) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Expr(Expr::Assign(l, r)) if matches!(&**l, Expr::Var(v) if v == var) => {
                if !pure(r) {
                    out.push(Stmt::Expr((**r).clone()));
                }
            }
            Stmt::If(arms, otherwise) => out.push(Stmt::If(
                arms.iter().map(|(c, b)| (c.clone(), drop_assignments(b, var))).collect(),
                otherwise.as_ref().map(|b| drop_assignments(b, var)),
            )),
            Stmt::Try(b, catches) => out.push(Stmt::Try(drop_assignments(b, var), catches.clone())),
            other => out.push(other.clone()),
        }
    }
    out
}

pub(super) fn effectful(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Return(_) => false,
        Stmt::If(arms, otherwise) => arms.iter().any(|(_, b)| effectful(b)) || otherwise.as_ref().is_some_and(|b| effectful(b)),
        _ => true,
    })
}

pub(super) fn shared_tail(bodies: &[Vec<Stmt>]) -> Option<(String, Vec<Stmt>)> {
    if bodies.len() < 2 {
        return None;
    }
    let mut var = None;
    let mut tail = None;
    for body in bodies {
        let [Stmt::Expr(Expr::Assign(l, _)), rest @ ..] = body.as_slice() else { return None };
        let Expr::Var(v) = &**l else { return None };
        if rest.is_empty() || var.as_ref().is_some_and(|x: &String| x != v) {
            return None;
        }
        let shown = format!("{rest:?}");
        if tail.as_ref().is_some_and(|(t, _): &(String, Vec<Stmt>)| *t != shown) {
            return None;
        }
        var = Some(v.clone());
        tail = Some((shown, rest.to_vec()));
    }
    Some((var?, tail?.1))
}

pub(super) const MORPH_IS: &str = "__morph_is";

pub fn rewrite(mut class: Class, closed: &BTreeMap<String, Vec<String>>) -> Class {
    for method in &mut class.methods {
        let body = coalesce_relations(&dynamic_methods(&method.body, closed));
        let body = map_stmts(&body, &mut |e| match e {
            Expr::Closure(c) if matches!(c.body, Body::Block(_)) => {
                let Body::Block(inner) = &c.body else { return None };
                Some(Expr::Closure(ast::Closure { params: c.params.clone(), body: Body::Block(each_loops(inner)) }))
            }
            _ => None,
        });
        method.body = simplify(&morph_parents(&morph_tests(&fold_arrays(&each_loops(&body)))));
    }
    class
}

fn chain_root(e: &Expr) -> Option<String> {
    match e {
        Expr::Method(r, _, _) | Expr::Prop(r, _, _) => match &**r {
            Expr::Prop(owner, rel, _) if matches!(&**owner, Expr::Var(v) if v == "this") => Some(rel.clone()),
            other => chain_root(other),
        },
        _ => None,
    }
}

fn coalesce_relations(body: &[Stmt]) -> Vec<Stmt> {
    map_stmts(body, &mut |e| {
        let Expr::Closure(c) = e else { return None };
        let Body::Expr(inner) = &c.body else { return None };
        let Expr::Binary(op, value, fallback) = &**inner else { return None };
        if op != "??" || !matches!(value.as_ref(), Expr::Method(..)) {
            return None;
        }
        let rel = chain_root(value)?;
        let local = format!("{rel}Related");
        let target = Expr::Prop(Box::new(Expr::Var("this".into())), rel.clone(), false);
        let shown = format!("{target:?}");
        let replaced = map_expr(value, &mut |x| (format!("{x:?}") == shown).then(|| Expr::Var(local.clone())));
        Some(Expr::Closure(ast::Closure {
            params: c.params.clone(),
            body: Body::Block(vec![
                Stmt::Expr(Expr::Assign(Box::new(Expr::Var(local.clone())), Box::new(target))),
                Stmt::If(vec![(Expr::Var(local), vec![Stmt::Return(Some(replaced))])], None),
                Stmt::Return(Some((**fallback).clone())),
            ]),
        }))
    })
}

fn concat_parts(e: &Expr, out: &mut Vec<Expr>) {
    match e {
        Expr::Binary(op, l, r) if op == "." => {
            concat_parts(l, out);
            concat_parts(r, out);
        }
        other => out.push(other.clone()),
    }
}

fn dynamic_methods(body: &[Stmt], closed: &BTreeMap<String, Vec<String>>) -> Vec<Stmt> {
    map_stmts(body, &mut |e| {
        let Expr::Call(f, args) = e else { return None };
        if f != ast::DYNAMIC_METHOD || args.len() < 2 {
            return None;
        }
        let mut parts = Vec::new();
        concat_parts(&args[1].value, &mut parts);
        let [Expr::Str(prefix), middle, Expr::Str(suffix)] = parts.as_slice() else { return None };
        let (subject, upper) = match middle {
            Expr::Call(u, a) if u == "ucfirst" && a.len() == 1 => (a[0].value.clone(), true),
            other => (other.clone(), false),
        };
        let Expr::Prop(_, column, _) = &subject else { return None };
        let values = closed.get(column)?;
        let call_args: Vec<Arg> = args[2..].to_vec();
        let arms = values
            .iter()
            .map(|v| {
                let mut name = v.clone();
                if upper && let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                (vec![Expr::Str(v.clone())], Expr::Method(Box::new(args[0].value.clone()), format!("{prefix}{name}{suffix}"), call_args.clone()))
            })
            .collect();
        let missing = Expr::Throw(Box::new(Expr::New("BadMethodCallException".into(), vec![Arg { name: None, value: Expr::Str("Call to undefined method".into()) }])));
        Some(Expr::Match(Box::new(subject), arms, Some(Box::new(missing))))
    })
}

fn chain_arms(body: &[Stmt]) -> Option<usize> {
    match body {
        [Stmt::If(arms, _)] => Some(arms.len()),
        [Stmt::Foreach(_, _, _, inner)] => chain_arms(inner),
        _ => None,
    }
}

fn replace_arms(body: &[Stmt], drop: &[usize], label: &str) -> Vec<Stmt> {
    match body {
        [Stmt::If(arms, otherwise)] => vec![Stmt::If(
            arms.iter()
                .enumerate()
                .map(|(i, (c, b))| {
                    if drop.contains(&(i + 1)) {
                        let message = format!("{label} branch {} is not translated", i + 1);
                        (c.clone(), vec![Stmt::Expr(Expr::Throw(Box::new(Expr::New("RuntimeException".into(), vec![Arg { name: None, value: Expr::Str(message) }]))))])
                    } else {
                        (c.clone(), b.clone())
                    }
                })
                .collect(),
            otherwise.clone(),
        )],
        [Stmt::Foreach(e, k, v, inner)] => vec![Stmt::Foreach(e.clone(), k.clone(), v.clone(), replace_arms(inner, drop, label))],
        other => other.to_vec(),
    }
}

pub fn without_arms(method: &ast::Method, label: &str, drop: &[usize]) -> ast::Method {
    ast::Method { body: replace_arms(&method.body, drop, label), ..method.clone() }
}

pub fn degrade(method: &ast::Method, label: &str) -> Vec<(ast::Method, Vec<usize>)> {
    let Some(n) = chain_arms(&method.body).filter(|n| (2..=6).contains(n)) else { return Vec::new() };
    let mut subsets: Vec<Vec<usize>> = (1..(1u32 << n) - 1).map(|mask| (0..n).filter(|i| mask & (1 << i) != 0).map(|i| i + 1).collect()).collect();
    subsets.sort_by_key(Vec::len);
    subsets
        .into_iter()
        .map(|drop| (ast::Method { body: replace_arms(&method.body, &drop, label), ..method.clone() }, drop))
        .collect()
}

pub fn closed_sets(tables: &BTreeMap<String, crate::migrations::TableDef>) -> BTreeMap<String, Vec<String>> {
    let mut seen: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
    for table in tables.values() {
        for column in table.columns.iter().filter(|c| !c.values.is_empty()) {
            seen.entry(column.name.clone())
                .and_modify(|v| {
                    if v.as_ref() != Some(&column.values) {
                        *v = None;
                    }
                })
                .or_insert_with(|| Some(column.values.clone()));
        }
    }
    seen.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect()
}

pub(super) const MORPH_AS: &str = "__morph_as";

fn instanceof_targets(body: &[Stmt], var: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let _ = map_stmts(body, &mut |e| {
        if let Expr::Binary(op, l, r) = e
            && op == "instanceof"
            && matches!(&**l, Expr::Var(v) if v == var)
            && let Expr::Name(c) | Expr::ClassConst(c, _) = &**r
        {
            out.insert(c.clone());
        }
        None
    });
    out
}

fn morph_parents(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = body.to_vec();
    let assigned: Vec<(String, Expr)> = all_stmts(body)
        .iter()
        .filter_map(|s| match s {
            Stmt::Expr(Expr::Assign(l, r)) => match (&**l, &**r) {
                (Expr::Var(v), Expr::Prop(owner, _, _)) if matches!(&**owner, Expr::Var(_)) => Some((v.clone(), (**r).clone())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    for (var, read) in assigned {
        let targets = instanceof_targets(&out, &var);
        let [class] = targets.iter().collect::<Vec<_>>()[..] else { continue };
        let shown = format!("{read:?}");
        out = map_stmts(&out, &mut |e| match e {
            Expr::Assign(l, r) if matches!(&**l, Expr::Var(v) if *v == var) && format!("{r:?}") == shown => Some(Expr::Assign(
                l.clone(),
                Box::new(Expr::Call(MORPH_AS.into(), vec![Arg { name: None, value: read.clone() }, Arg { name: None, value: Expr::Str(class.clone()) }])),
            )),
            Expr::Binary(op, l, _) if op == "instanceof" && matches!(&**l, Expr::Var(v) if *v == var) => Some(Expr::Var(var.clone())),
            _ => None,
        });
    }
    out
}

fn same(a: &Expr, b: &Expr) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

fn simplify_expr(e: &Expr) -> Expr {
    match e {
        Expr::Unary(op, inner) if op == "!" => match simplify_expr(inner) {
            Expr::Unary(op2, x) if op2 == "!" => *x,
            Expr::Binary(o, l, r) if o == "||" => simplify_expr(&Expr::Binary(
                "&&".into(),
                Box::new(Expr::Unary("!".into(), l)),
                Box::new(Expr::Unary("!".into(), r)),
            )),
            other => Expr::Unary("!".into(), Box::new(other)),
        },
        Expr::Binary(op, l, r) if op == "&&" || op == "||" => {
            let (l, r) = (simplify_expr(l), simplify_expr(r));
            if same(&l, &r) { l } else { Expr::Binary(op.clone(), Box::new(l), Box::new(r)) }
        }
        other => other.clone(),
    }
}

fn simplify(body: &[Stmt]) -> Vec<Stmt> {
    body.iter()
        .map(|s| match s {
            Stmt::If(arms, otherwise) => Stmt::If(
                arms.iter().map(|(c, b)| (simplify_expr(c), simplify(b))).collect(),
                otherwise.as_ref().map(|b| simplify(b)),
            ),
            Stmt::Foreach(e, k, v, b) => Stmt::Foreach(e.clone(), k.clone(), v.clone(), simplify(b)),
            other => other.clone(),
        })
        .collect()
}

fn morph_tests(body: &[Stmt]) -> Vec<Stmt> {
    map_stmts(body, &mut |e| match e {
        Expr::Binary(op, l, r) if matches!(op.as_str(), "==" | "===" | "!=" | "!==") && matches!(&**r, Expr::ClassConst(_, c) if c == "class") => {
            let Expr::ClassConst(class, _) = &**r else { return None };
            let test = Expr::Call(MORPH_IS.into(), vec![Arg { name: None, value: map_expr(l, &mut |_| None) }, Arg { name: None, value: Expr::Str(class.clone()) }]);
            Some(if op.starts_with('!') { Expr::Unary("!".into(), Box::new(test)) } else { test })
        }
        _ => None,
    })
}

pub const EACH_SOURCE: &str = "__each_source";

fn each_loops(body: &[Stmt]) -> Vec<Stmt> {
    body.iter()
        .map(|stmt| match stmt {
            Stmt::Expr(Expr::Method(recv, name, args)) if name == "each" => {
                let [Arg { value: Expr::Closure(c), .. }] = args.as_slice() else { return stmt.clone() };
                let (Body::Block(inner), [param]) = (&c.body, c.params.as_slice()) else { return stmt.clone() };
                let looped = continues(&each_loops(inner));
                if all_stmts(&looped).iter().any(|s| matches!(s, Stmt::Return(_))) {
                    return stmt.clone();
                }
                let source = Expr::Call(EACH_SOURCE.into(), vec![Arg { name: None, value: (**recv).clone() }]);
                Stmt::Foreach(source, None, param.name.clone(), looped)
            }
            Stmt::If(arms, otherwise) => Stmt::If(
                arms.iter().map(|(c, b)| (c.clone(), each_loops(b))).collect(),
                otherwise.as_ref().map(|b| each_loops(b)),
            ),
            other => other.clone(),
        })
        .collect()
}

fn continues(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for (i, stmt) in body.iter().enumerate() {
        let last = i + 1 == body.len();
        match stmt {
            Stmt::If(arms, None) if arms.len() == 1 && matches!(arms[0].1.as_slice(), [Stmt::Return(None)]) => {
                let rest = continues(&body[i + 1..]);
                if !rest.is_empty() {
                    out.push(Stmt::If(vec![(Expr::Unary("!".into(), Box::new(arms[0].0.clone())), rest)], None));
                }
                return out;
            }
            Stmt::If(arms, None) if !last && arms.len() == 1 && matches!(arms[0].1.last(), Some(Stmt::Return(None))) => {
                let then = continues(&arms[0].1[..arms[0].1.len() - 1]);
                let rest = continues(&body[i + 1..]);
                out.push(Stmt::If(vec![(arms[0].0.clone(), then)], (!rest.is_empty()).then_some(rest)));
                return out;
            }
            Stmt::Return(None) if last => return out,
            Stmt::If(arms, otherwise) if last => out.push(Stmt::If(
                arms.iter().map(|(c, b)| (c.clone(), continues(b))).collect(),
                otherwise.as_ref().map(|b| continues(b)),
            )),
            other => out.push(other.clone()),
        }
    }
    out
}

fn keyed_write(stmt: &Stmt, var: &str) -> Option<(String, Expr)> {
    let Stmt::Expr(Expr::Assign(l, r)) = stmt else { return None };
    let Expr::Index(base, Some(key)) = &**l else { return None };
    let (Expr::Var(v), Expr::Str(k)) = (&**base, &**key) else { return None };
    (v == var).then(|| (k.clone(), (**r).clone()))
}

fn fold_arrays(body: &[Stmt]) -> Vec<Stmt> {
    for (i, stmt) in body.iter().enumerate() {
        let Stmt::Expr(Expr::Assign(l, r)) = stmt else { continue };
        let (Expr::Var(var), Expr::Array(items)) = (&**l, &**r) else { continue };
        if items.is_empty() || !items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) {
            continue;
        }
        let mut items = items.clone();
        let mut before = Vec::new();
        let mut j = i + 1;
        while j < body.len() {
            if let Some((k, v)) = keyed_write(&body[j], var) {
                items.push((Some(Expr::Str(k)), v));
                j += 1;
                continue;
            }
            let Stmt::If(arms, None) = &body[j] else { break };
            let [(cond, writes)] = arms.as_slice() else { break };
            let guard = match cond {
                Expr::Var(t) => t.clone(),
                Expr::Assign(t, e) if matches!(&**t, Expr::Var(_)) => {
                    let Expr::Var(t) = &**t else { unreachable!() };
                    before.push(Stmt::Expr(Expr::Assign(Box::new(Expr::Var(t.clone())), e.clone())));
                    t.clone()
                }
                _ => break,
            };
            let folded: Option<Vec<(String, Expr)>> = writes
                .iter()
                .map(|w| match keyed_write(w, var)? {
                    (k, Expr::Prop(r, f, _)) if matches!(&*r, Expr::Var(v) if *v == guard) => Some((k, Expr::Prop(r, f, true))),
                    _ => None,
                })
                .collect();
            let Some(folded) = folded else { break };
            items.extend(folded.into_iter().map(|(k, v)| (Some(Expr::Str(k)), v)));
            j += 1;
        }
        let rest = &body[j..];
        if reads(rest, var) != 1 || assignments(rest, var) != 0 {
            continue;
        }
        let mut out = body[..i].to_vec();
        out.extend(before);
        out.extend(substitute(rest, var, &Expr::Array(items)));
        return out;
    }
    body.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(php: &str) -> Class {
        ast::parse_class(&format!("<?php namespace App\\Listeners; use App\\Events\\A\\Created as ACreated; use App\\Events\\B\\Created as BCreated; class L {{ {php} }}")).expect("class")
    }

    #[test]
    fn specializes_a_union_handler_for_one_event() {
        let class = class(
            "public function handle(ACreated|BCreated $event): void { $x = match (true) { $event instanceof ACreated => $event->a, default => $event->b }; if ($event instanceof ACreated) { $x->touch(); } else { $x->save(); } }",
        );
        let body = specialize(&class.methods[0].body, "event", "App\\Events\\B\\Created", &class);
        assert!(
            matches!(&body[0], Stmt::Expr(Expr::Assign(l, r)) if matches!(&**l, Expr::Var(v) if v == "x") && matches!(&**r, Expr::Var(v) if v == "event__b"))
        );
        assert!(matches!(&body[1], Stmt::Expr(Expr::Method(_, name, _)) if name == "save"));
        assert_eq!(body.len(), 2);
    }

    #[test]
    fn routes_sends_to_the_seam_and_drops_locals_only_they_read() {
        let class = class(
            "public function handle(): void { $data = []; try { $data = Helper::run($this->x); } catch (Exception $e) { } if ($this->notify) { NotificationHelper::sent($this->user, is_array($data) ? $data : []); } }",
        );
        let inv = Inventory::default();
        let mut sends = Vec::new();
        let body = dead_stores(&strip(&class.methods[0].body, &inv, &mut sends));
        assert_eq!(sends, vec!["NotificationHelper::sent() without 1 untyped argument(s)".to_owned()]);
        assert_eq!(body.len(), 2);
        let Stmt::Try(inner, _) = &body[0] else { panic!("{body:?}") };
        assert!(matches!(inner.as_slice(), [Stmt::Expr(Expr::Static(c, m, _))] if c == "Helper" && m == "run"));
        let Stmt::If(arms, None) = &body[1] else { panic!("{body:?}") };
        assert!(matches!(arms[0].1.as_slice(), [Stmt::Expr(Expr::Call(f, args))] if f == "__send:sent" && args.len() == 1));
    }

    #[test]
    fn shares_a_tail_that_only_differs_in_its_source() {
        let class = class("public function a() { $i = $p->x; $i->save(); } public function b() { $i = $q->y; $i->save(); }");
        let bodies: Vec<Vec<Stmt>> = class.methods.iter().map(|m| m.body.clone()).collect();
        let (var, tail) = shared_tail(&bodies).expect("shared");
        assert_eq!(var, "i");
        assert_eq!(tail.len(), 1);
    }
}
