use super::super::ast::{Arg, Body, Class, Closure, Expr, Stmt};
use super::super::events::{map_expr, map_stmts};

pub fn rewrite(mut class: Class) -> Class {
    for method in &mut class.methods {
        method.body = object_casts(&optional_reads(&hoist_conditions(&split_arrays(&map_stmts(&method.body, &mut fold)))));
    }
    class
}

fn fold(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Method(recv, name, args) if name == "when" => {
            let [Arg { value: test, .. }, Arg { value: Expr::Closure(c), .. }] = args.as_slice() else { return None };
            let [param] = c.params.as_slice() else { return None };
            let body = returned(&c.body)?;
            let recv = map_expr(recv, &mut fold);
            let applied = map_expr(&body, &mut |x| matches!(x, Expr::Var(v) if *v == param.name).then(|| recv.clone()));
            Some(Expr::Ternary(Box::new(map_expr(test, &mut fold)), Some(Box::new(map_expr(&applied, &mut fold))), Box::new(recv)))
        }
        Expr::Closure(c) => {
            let Body::Block(stmts) = &c.body else { return None };
            let folded = guards(stmts)?;
            Some(Expr::Closure(Closure { params: c.params.clone(), body: Body::Expr(Box::new(map_expr(&folded, &mut fold))) }))
        }
        _ => None,
    }
}

fn returned(body: &Body) -> Option<Expr> {
    match body {
        Body::Expr(e) => Some((**e).clone()),
        Body::Block(stmts) => match stmts.as_slice() {
            [Stmt::Return(Some(e))] => Some(e.clone()),
            _ => None,
        },
    }
}

fn guards(stmts: &[Stmt]) -> Option<Expr> {
    match stmts {
        [Stmt::Return(Some(e))] => Some(e.clone()),
        [Stmt::If(arms, None), rest @ ..] if arms.len() == 1 && !rest.is_empty() => {
            let (test, [Stmt::Return(Some(early))]) = (&arms[0].0, arms[0].1.as_slice()) else { return None };
            let rest = guards(rest)?;
            Some(match early {
                Expr::Bool(true) => Expr::Binary("||".into(), Box::new(test.clone()), Box::new(rest)),
                Expr::Bool(false) => Expr::Binary("&&".into(), Box::new(Expr::Unary("!".into(), Box::new(test.clone()))), Box::new(rest)),
                other => Expr::Ternary(Box::new(test.clone()), Some(Box::new(other.clone())), Box::new(rest)),
            })
        }
        _ => None,
    }
}

fn split_arrays(body: &[Stmt]) -> Vec<Stmt> {
    for (i, stmt) in body.iter().enumerate() {
        let Stmt::Expr(Expr::Assign(l, r)) = stmt else { continue };
        let (Expr::Var(var), Expr::Array(items)) = (&**l, &**r) else { continue };
        let keys: Option<Vec<String>> = items
            .iter()
            .map(|(k, _)| match k {
                Some(Expr::Str(k)) => Some(k.clone()),
                _ => None,
            })
            .collect();
        let Some(keys) = keys.filter(|k| !k.is_empty()) else { continue };
        let rest = &body[i + 1..];
        let mut valid = true;
        map_stmts(rest, &mut |e| match e {
            Expr::Index(base, Some(key)) if matches!(&**base, Expr::Var(v) if v == var) => {
                valid &= matches!(&**key, Expr::Str(k) if keys.contains(k));
                Some(Expr::Null)
            }
            Expr::Index(base, None) if matches!(&**base, Expr::Var(v) if v == var) => {
                valid = false;
                None
            }
            Expr::Assign(target, _) if matches!(&**target, Expr::Var(v) if v == var) => {
                valid = false;
                None
            }
            _ => None,
        });
        if !valid {
            continue;
        }
        let local = |k: &str| Expr::Var(format!("{var}_{k}"));
        let whole = Expr::Array(keys.iter().map(|k| (Some(Expr::Str(k.clone())), local(k))).collect());
        let mut out = body[..i].to_vec();
        for (k, (_, v)) in keys.iter().zip(items) {
            out.push(Stmt::Expr(Expr::Assign(Box::new(local(k)), Box::new(v.clone()))));
        }
        out.extend(map_stmts(rest, &mut |e| match e {
            Expr::Index(base, Some(key)) if matches!(&**base, Expr::Var(v) if v == var) => match &**key {
                Expr::Str(k) => Some(local(k)),
                _ => None,
            },
            Expr::Var(v) if v == var => Some(whole.clone()),
            _ => None,
        }));
        return out;
    }
    body.to_vec()
}

fn hoist_conditions(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::If(arms, otherwise) => {
                let mut arms: Vec<(Expr, Vec<Stmt>)> = arms.iter().map(|(c, b)| (c.clone(), hoist_conditions(b))).collect();
                if let Some((Expr::Assign(target, value), _)) = arms.first()
                    && matches!(&**target, Expr::Var(_))
                {
                    out.push(Stmt::Expr(Expr::Assign(target.clone(), value.clone())));
                    arms[0].0 = (**target).clone();
                }
                out.push(Stmt::If(arms, otherwise.as_ref().map(|b| hoist_conditions(b))));
            }
            Stmt::Foreach(subject, key, value, inner) => out.push(Stmt::Foreach(subject.clone(), key.clone(), value.clone(), hoist_conditions(inner))),
            other => out.push(other.clone()),
        }
    }
    out
}

pub const OPTIONAL: &str = "__optional";

fn optional_reads(body: &[Stmt]) -> Vec<Stmt> {
    let mut tested = std::collections::BTreeSet::new();
    map_stmts(body, &mut |e| {
        if let Expr::Closure(c) = e
            && let Body::Block(stmts) = &c.body
        {
            null_tests(stmts, &mut tested);
        }
        None
    });
    null_tests(body, &mut tested);
    map_stmts(body, &mut |e| match e {
        Expr::Assign(l, r) if matches!((&**l, &**r), (Expr::Var(v), Expr::Prop(..)) if tested.contains(v)) => {
            Some(Expr::Assign(l.clone(), Box::new(Expr::Call(OPTIONAL.into(), vec![Arg { name: None, value: (**r).clone() }]))))
        }
        _ => None,
    })
}

fn null_tests(body: &[Stmt], out: &mut std::collections::BTreeSet<String>) {
    for stmt in body {
        if let Stmt::If(arms, _) = stmt {
            for (test, inner) in arms {
                let test = match test {
                    Expr::Unary(op, inner) if op == "!" => &**inner,
                    Expr::Binary(op, l, r) if matches!(op.as_str(), "===" | "!==" | "==" | "!=") && matches!(&**r, Expr::Null) => &**l,
                    other => other,
                };
                if let Expr::Var(v) = test {
                    out.insert(v.clone());
                }
                null_tests(inner, out);
            }
        }
    }
}

pub const OBJECT_PROP: &str = "__object_prop";

fn object_casts(body: &[Stmt]) -> Vec<Stmt> {
    let mut cast = Vec::new();
    map_stmts(body, &mut |e| {
        if let Expr::Assign(l, r) = e
            && let (Expr::Var(v), Expr::Cast(kind, inner)) = (&**l, &**r)
            && kind == "object"
            && !matches!(&**inner, Expr::Array(_))
        {
            cast.push(v.clone());
        }
        None
    });
    if cast.is_empty() {
        return body.to_vec();
    }
    fn rewrite(e: &Expr, cast: &[String]) -> Option<Expr> {
        match e {
            Expr::Call(f, _) if f == "isset" => Some(e.clone()),
            Expr::Unary(op, inner) if op == "!" && matches!(&**inner, Expr::Var(v) if cast.contains(v)) => Some(Expr::Bool(false)),
            Expr::Prop(owner, name, _) if matches!(&**owner, Expr::Var(v) if cast.contains(v)) => {
                Some(Expr::Call(OBJECT_PROP.into(), vec![Arg { name: None, value: (**owner).clone() }, Arg { name: None, value: Expr::Str(name.clone()) }]))
            }
            _ => None,
        }
    }
    map_stmts(body, &mut |e| rewrite(e, &cast))
}
