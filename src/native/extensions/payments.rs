use super::super::ast::{Arg, Body, Closure, Expr, Method, Stmt};
use super::super::lower::{Ctx, Gap, V};
use super::super::schema::ModelInfo;
use super::super::ty::Ty;
use super::{count_var, map_expr, map_stmts, value};

fn rename(stmts: &[Stmt], from: &str, to: &str) -> Vec<Stmt> {
    let mut f = |e: &Expr| matches!(e, Expr::Var(v) if v == from).then(|| Expr::Var(to.to_owned()));
    map_stmts(stmts, &mut f)
}

fn retype_isset(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < stmts.len() {
        if let Stmt::If(arms, None) = &stmts[i]
            && let [(cond @ Expr::Call(isset, args), body)] = arms.as_slice()
            && isset == "isset"
            && let [Arg { value: Expr::Var(var), .. }] = args.as_slice()
            && let [Stmt::Expr(Expr::Assign(target, value))] = body.as_slice()
            && matches!(&**target, Expr::Var(v) if v == var)
        {
            let renamed = format!("{var}Model");
            let joined = Expr::Ternary(Box::new(cond.clone()), Some(value.clone()), Box::new(Expr::Null));
            out.push(Stmt::Expr(Expr::Assign(Box::new(Expr::Var(renamed.clone())), Box::new(joined))));
            out.extend(rename(&stmts[i + 1..], var, &renamed));
            return out;
        }
        out.push(stmts[i].clone());
        i += 1;
    }
    out
}

fn drop_instanceof(e: &Expr) -> Option<Expr> {
    if let Expr::Ternary(c, Some(_), otherwise) = e
        && let Expr::Binary(op, subject, _) = &**c
        && op == "instanceof"
        && let (Expr::Var(a), Expr::Var(b)) = (&**subject, &**otherwise)
        && a == b
    {
        return Some(Expr::Var(a.clone()));
    }
    None
}

fn unshadow(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    for (i, stmt) in stmts.iter().enumerate() {
        if let Stmt::Expr(Expr::Assign(target, value)) = stmt
            && let Expr::Var(var) = &**target
            && count_var(&[Stmt::Expr((**value).clone())], var) > 0
        {
            let renamed = format!("{var}Locked");
            out.push(Stmt::Expr(Expr::Assign(Box::new(Expr::Var(renamed.clone())), value.clone())));
            out.extend(rename(&stmts[i + 1..], var, &renamed));
            return out;
        }
        out.push(stmt.clone());
    }
    out
}

fn with_key(call: &Expr, var: &str, key: &Expr, extra: &Expr, literal: &[(Option<Expr>, Expr)]) -> Expr {
    let mut items = literal.to_vec();
    items.push((Some(key.clone()), extra.clone()));
    let mut f = |e: &Expr| matches!(e, Expr::Var(v) if v == var).then(|| Expr::Array(items.clone()));
    map_expr(call, &mut f)
}

fn split_keys(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < stmts.len() {
        if let (Some(Stmt::Expr(Expr::Assign(target, literal))), Some(Stmt::If(arms, None)), Some(Stmt::Return(Some(call)))) =
            (stmts.get(i), stmts.get(i + 1), stmts.get(i + 2))
            && let (Expr::Var(var), Expr::Array(items)) = (&**target, &**literal)
            && let [(cond, body)] = arms.as_slice()
            && let [Stmt::Expr(Expr::Assign(slot, extra))] = body.as_slice()
            && let Expr::Index(base, Some(key)) = &**slot
            && matches!(&**base, Expr::Var(v) if v == var)
            && count_var(&stmts[i + 2..], var) == 1
        {
            let mut f = |e: &Expr| matches!(e, Expr::Var(v) if v == var).then(|| Expr::Array(items.clone()));
            out.push(Stmt::If(vec![(cond.clone(), vec![Stmt::Return(Some(with_key(call, var, key, extra, items)))])], None));
            out.push(Stmt::Return(Some(map_expr(call, &mut f))));
            i += 3;
            continue;
        }
        out.push(stmts[i].clone());
        i += 1;
    }
    out
}

fn transaction_closures(e: &Expr) -> Option<Expr> {
    let Expr::Static(class, name, args) = e else { return None };
    if class.trim_start_matches('\\').rsplit('\\').next() != Some("DB") || name != "transaction" {
        return None;
    }
    let [Arg { value: Expr::Closure(closure), .. }] = args.as_slice() else { return None };
    let Body::Block(body) = &closure.body else { return None };
    let mut inner = |e: &Expr| drop_instanceof(e).or_else(|| where_key(e));
    let body = split_keys(&unshadow(&map_stmts(body, &mut inner)));
    Some(Expr::Static(class.clone(), name.clone(), vec![Arg { name: None, value: Expr::Closure(Closure { params: closure.params.clone(), body: Body::Block(body) }) }]))
}

pub fn prepare(method: &mut Method, info: &mut ModelInfo) {
    prepare_refund(method);
    method.body = retype_isset(&method.body);
    let mut f = |e: &Expr| drop_instanceof(e).or_else(|| transaction_closures(e));
    method.body = map_stmts(&method.body, &mut f);
    let payment = |name: &str| matches!(name, "addPayment" | "addProcessingPayment" | "addFailedPayment");
    if payment(&method.name) {
        let hints = [
            (0, Ty::Int("u64")),
            (1, Ty::Opt(Box::new(Ty::StrRef))),
            (2, Ty::Decimal),
            (3, Ty::Opt(Box::new(Ty::Decimal))),
            (4, Ty::Opt(Box::new(Ty::StrRef))),
        ];
        for (i, ty) in hints {
            if i < method.params.len() {
                info.param_hints.insert(format!("{}:{i}", method.name), ty);
                info.param_hints.insert(format!("{}:{i}:default", method.name), Ty::Unit);
            }
        }
        if let Some(i) = method.params.iter().position(|p| p.name == "status") {
            info.param_hints.insert(format!("{}:{i}:default", method.name), Ty::Unit);
        }
    }
}

fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return(_) => true,
        Stmt::If(arms, o) => arms.iter().any(|(_, b)| returns(b)) || o.as_deref().is_some_and(returns),
        _ => false,
    })
}

pub fn transaction(ctx: &mut Ctx<'_>, e: &Expr) -> Option<Result<V, Gap>> {
    let Expr::Static(class, name, args) = e else { return None };
    if class.trim_start_matches('\\').rsplit('\\').next() != Some("DB") || name != "transaction" {
        return None;
    }
    let [Arg { value: Expr::Closure(closure), .. }] = args.as_slice() else { return None };
    let Body::Block(body) = &closure.body else { return None };
    if !returns(body) {
        return None;
    }
    let before = ctx.returns.len();
    let saved_ret = ctx.ret.clone();
    let lines = ctx.body(body);
    let produced: Vec<Ty> = ctx.returns.drain(before..).collect();
    ctx.ret = saved_ret;
    let lines = match lines {
        Ok(l) => l,
        Err(g) => return Some(Err(g)),
    };
    let Some(ty) = produced.first().cloned() else { return Some(Err(Gap::Untyped("transaction without a value".into()))) };
    if produced.iter().any(|t| t.owned() != ty.owned()) {
        return Some(Err(Gap::Untyped("transaction returning several types".into())));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    let inner: Vec<String> = lines.iter().map(|l| super::super::lower::indent(l, 1)).collect();
    Some(Ok(value(format!("laravel::db::transaction(async |_tx| {{\n{}\n}})\n.await?", inner.join("\n")), ty.owned())))
}

thread_local! {
    static NARROWED: std::cell::RefCell<Vec<(String, Ty)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn narrowed(e: &Expr) -> Option<V> {
    let Expr::Var(name) = e else { return None };
    NARROWED.with(|n| {
        n.borrow().iter().rev().find(|(v, _)| v == name).map(|(v, ty)| V { code: crate::naming::ident(v), ty: ty.clone(), atom: true, place: true })
    })
}

pub fn isset_ternary(ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let Expr::Ternary(cond, Some(then), otherwise) = e else { return None };
    if !matches!(&**otherwise, Expr::Null) {
        return None;
    }
    let Expr::Call(isset, args) = &**cond else { return None };
    let [Arg { value: subject @ Expr::Var(var), .. }] = args.as_slice() else { return None };
    if isset != "isset" {
        return None;
    }
    let v = ctx.expr(subject, None).ok()?;
    let Ty::Opt(inner) = v.ty.clone() else { return None };
    NARROWED.with(|n| n.borrow_mut().push((var.clone(), *inner)));
    let lowered = ctx.expr(then, want.map(|w| w.base()));
    NARROWED.with(|n| n.borrow_mut().pop());
    let lowered = match lowered {
        Ok(l) => l,
        Err(g) => return Some(Err(g)),
    };
    let name = crate::naming::ident(var);
    let source = if v.place && !v.ty.is_copy() { format!("{}.clone()", v.code) } else { v.code.clone() };
    let (arm, ty) = match &lowered.ty {
        Ty::Opt(_) => (lowered.code.clone(), lowered.ty.clone()),
        other => (format!("Some({})", lowered.code), Ty::Opt(Box::new(other.owned()))),
    };
    Some(Ok(value(format!("match {source} {{\n    Some({name}) => {arm},\n    None => None,\n}}"), ty)))
}

pub const FLOAT_TEXT: &str = "__float_text";

pub fn float_text(ctx: &mut Ctx<'_>, e: &Expr) -> Option<Result<V, Gap>> {
    match e {
        Expr::Call(name, args) if name == FLOAT_TEXT => {
            let v = match ctx.expr(&args.first()?.value, None) {
                Ok(v) => v,
                Err(g) => return Some(Err(g)),
            };
            Some(Ok(value(format!("{}.to_string()", if v.atom { v.code } else { format!("({})", v.code) }), Ty::Str)))
        }
        Expr::Interp(parts) => {
            let mut changed = false;
            let mut out = Vec::new();
            for part in parts {
                match part {
                    super::super::ast::Part::Expr(inner) if ctx.expr(inner, None).is_ok_and(|v| v.ty == Ty::Float) => {
                        changed = true;
                        out.push(super::super::ast::Part::Expr(Expr::Call(FLOAT_TEXT.into(), vec![Arg { name: None, value: inner.clone() }])));
                    }
                    other => out.push(other.clone()),
                }
            }
            changed.then(|| ctx.expr(&Expr::Interp(out), Some(&Ty::Str)))
        }
        Expr::Method(recv, name, args) if name == "increment" => {
            let [Arg { value: Expr::Str(column), .. }, amount] = args.as_slice() else { return None };
            let owner = ctx.expr(recv, None).ok()?;
            let Ty::Model(m) = owner.ty.clone() else { return None };
            let info = ctx.schema.model(&m)?;
            let (key, _) = info.field(&info.key)?;
            let Some((field, ty)) = info.field(column) else { return Some(Err(Gap::Unbound(format!("{m}::${column}")))) };
            let amount = match ctx.expr(&amount.value, Some(&ty)).and_then(|v| ctx.coerce(v, &ty)) {
                Ok(v) => v,
                Err(g) => return Some(Err(g)),
            };
            ctx.uses.insert(ctx.schema.path(&m));
            ctx.is_async = true;
            ctx.fallible = true;
            let recv_code = if owner.atom { owner.code.clone() } else { format!("({})", owner.code) };
            Some(Ok(value(
                format!("{m}::query().filter({m}::{key}.eq({recv_code}.{key})).increment({m}::{field}, {}).await?", amount.code),
                Ty::Int("u64"),
            )))
        }
        _ => None,
    }
}

fn split_or(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in stmts {
        if let Stmt::If(arms, None) = stmt
            && let [(Expr::Binary(op, l, r), body)] = arms.as_slice()
            && op == "||"
            && matches!(body.as_slice(), [Stmt::Expr(Expr::Throw(_))])
        {
            out.extend(split_or(&[Stmt::If(vec![((**l).clone(), body.clone())], None)]));
            out.extend(split_or(&[Stmt::If(vec![((**r).clone(), body.clone())], None)]));
            continue;
        }
        out.push(stmt.clone());
    }
    out
}

fn where_key(e: &Expr) -> Option<Expr> {
    let Expr::Static(class, name, args) = e else { return None };
    (name == "whereKey" && args.len() == 1).then(|| {
        Expr::Static(class.clone(), "where".into(), vec![Arg { name: None, value: Expr::Str("id".into()) }, args[0].clone()])
    })
}

pub fn prepare_refund(method: &mut Method) {
    method.body = split_or(&method.body);
    let mut f = |e: &Expr| where_key(e);
    method.body = map_stmts(&method.body, &mut f);
}

pub fn with_narrowed<T>(name: &str, ty: Ty, f: impl FnOnce() -> T) -> T {
    NARROWED.with(|n| n.borrow_mut().push((name.to_owned(), ty)));
    let out = f();
    NARROWED.with(|n| n.borrow_mut().pop());
    out
}
