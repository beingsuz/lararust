use super::super::ast::{Arg, Class, Expr, Stmt};
use super::super::events::{map_expr, map_stmts};
use super::bind::{RATE_CHECK, RATE_HIT};

pub fn rewrite(mut class: Class) -> Class {
    for method in &mut class.methods {
        let body = rate_limits(&split(&hoist_tested(&method.body)));
        let body = drop_loads(&body);
        let body = unsaved_returns(&body);
        let body = insert_unsaved(&body);
        method.body = try_returns(&body);
    }
    let mut unsaved: Vec<String> = class.methods.iter().filter(|m| returns_unsaved(&m.body)).map(|m| m.name.clone()).collect();
    loop {
        let more: Vec<String> = class
            .methods
            .iter()
            .filter(|m| !unsaved.contains(&m.name) && forwards(&m.body).is_some_and(|f| unsaved.contains(&f)))
            .map(|m| m.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        unsaved.extend(more);
    }
    for method in &mut class.methods {
        method.body = unsaved_reads(&method.body, &unsaved);
    }
    class
}

pub fn hoist(mut class: Class) -> Class {
    for method in &mut class.methods {
        let body = hoist_tested(&method.body);
        method.body = map_stmts(&body, &mut |e| match e {
            Expr::Closure(c) if matches!(c.body, super::super::ast::Body::Block(_)) => {
                let super::super::ast::Body::Block(inner) = &c.body else { return None };
                Some(Expr::Closure(super::super::ast::Closure { params: c.params.clone(), body: super::super::ast::Body::Block(hoist_tested(inner)) }))
            }
            _ => None,
        });
    }
    class
}

pub const UNSAVED: &str = "__unsaved_read";

fn returns_unsaved(body: &[Stmt]) -> bool {
    let mut found = false;
    fn walk(body: &[Stmt], found: &mut bool) {
        for stmt in body {
            match stmt {
                Stmt::Return(Some(Expr::Null)) => *found = true,
                Stmt::If(arms, otherwise) => {
                    arms.iter().for_each(|(_, b)| walk(b, found));
                    if let Some(b) = otherwise {
                        walk(b, found);
                    }
                }
                _ => {}
            }
        }
    }
    walk(body, &mut found);
    found && body.iter().any(|s| matches!(s, Stmt::Return(Some(e)) if !matches!(e, Expr::Null)))
}

fn forwards(body: &[Stmt]) -> Option<String> {
    let [Stmt::Return(Some(e))] = body else { return None };
    let e = match e {
        Expr::Call(f, args) if f == "once" => match args.as_slice() {
            [Arg { value: Expr::Closure(c), .. }] => match &c.body {
                super::super::ast::Body::Expr(inner) => (**inner).clone(),
                _ => return None,
            },
            _ => return None,
        },
        other => other.clone(),
    };
    match e {
        Expr::Static(class, name, args) if matches!(class.as_str(), "self" | "static") && args.is_empty() => Some(name),
        _ => None,
    }
}

fn unsaved_reads(body: &[Stmt], unsaved: &[String]) -> Vec<Stmt> {
    let from_unsaved = |e: &Expr| matches!(e, Expr::Static(c, m, a) if matches!(c.as_str(), "self" | "static") && a.is_empty() && unsaved.contains(m));
    let mut locals = Vec::new();
    map_stmts(body, &mut |e| {
        if let Expr::Assign(target, value) = e
            && let Expr::Var(v) = &**target
            && from_unsaved(value)
        {
            locals.push(v.clone());
        }
        None
    });
    map_stmts(body, &mut |e| match e {
        Expr::Prop(owner, _, _) | Expr::Method(owner, _, _) if from_unsaved(owner) || matches!(&**owner, Expr::Var(v) if locals.contains(v)) => {
            let inner = match e {
                Expr::Method(o, n, a) => Expr::Method(o.clone(), n.clone(), a.iter().map(|a| Arg { name: a.name.clone(), value: map_expr(&a.value, &mut |_| None) }).collect()),
                other => other.clone(),
            };
            Some(Expr::Call(UNSAVED.into(), vec![Arg { name: None, value: inner }]))
        }
        _ => None,
    })
}

fn rate_limits(body: &[Stmt]) -> Vec<Stmt> {
    let mut checks: Vec<(String, Expr, Expr)> = Vec::new();
    let mut hits: Vec<(String, Expr)> = Vec::new();
    map_stmts(body, &mut |e| {
        if let Expr::Static(class, name, args) = e
            && class.trim_start_matches('\\').rsplit('\\').next() == Some("RateLimiter")
        {
            match (name.as_str(), args.as_slice()) {
                ("tooManyAttempts", [key, max]) => checks.push((format!("{:?}", key.value), key.value.clone(), max.value.clone())),
                ("hit", [key]) => hits.push((format!("{:?}", key.value), Expr::Int(60))),
                ("hit", [key, decay]) => hits.push((format!("{:?}", key.value), decay.value.clone())),
                _ => {}
            }
        }
        None
    });
    let paired = |key: &str| -> Option<(Expr, Expr)> {
        let max = checks.iter().find(|(k, _, _)| k == key)?.2.clone();
        let decay = hits.iter().find(|(k, _)| k == key)?.1.clone();
        Some((max, decay))
    };
    map_stmts(body, &mut |e| {
        let Expr::Static(class, name, args) = e else { return None };
        if class.trim_start_matches('\\').rsplit('\\').next() != Some("RateLimiter") {
            return None;
        }
        let key = args.first()?.value.clone();
        let (max, decay) = paired(&format!("{key:?}"))?;
        let call = match name.as_str() {
            "tooManyAttempts" => RATE_CHECK,
            "hit" => RATE_HIT,
            _ => return None,
        };
        Some(Expr::Call(call.into(), [key, max, decay].into_iter().map(|value| Arg { name: None, value }).collect()))
    })
}

fn drop_loads(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Expr(Expr::Method(recv, name, args))
                if name == "load" && args.iter().all(|a| matches!(a.value, Expr::Str(_))) && matches!(&**recv, Expr::Var(_) | Expr::Static(_, _, _)) => {}
            Stmt::If(arms, otherwise) => out.push(Stmt::If(arms.iter().map(|(c, b)| (c.clone(), drop_loads(b))).collect(), otherwise.as_ref().map(|b| drop_loads(b)))),
            Stmt::Foreach(e, k, v, b) => out.push(Stmt::Foreach(e.clone(), k.clone(), v.clone(), drop_loads(b))),
            Stmt::Try(b, catches) => out.push(Stmt::Try(drop_loads(b), catches.iter().map(|(t, v, b)| (t.clone(), v.clone(), drop_loads(b))).collect())),
            other => out.push(other.clone()),
        }
    }
    out
}

fn unsaved_returns(body: &[Stmt]) -> Vec<Stmt> {
    let mut returns = 0;
    count_returns(body, &mut returns);
    if returns < 2 {
        return body.to_vec();
    }
    fn walk(body: &[Stmt]) -> Vec<Stmt> {
        body.iter()
            .map(|stmt| match stmt {
                Stmt::Return(Some(Expr::New(class, args))) if args.is_empty() && class.contains("Models\\") => Stmt::Return(Some(Expr::Null)),
                Stmt::If(arms, otherwise) => Stmt::If(arms.iter().map(|(c, b)| (c.clone(), walk(b))).collect(), otherwise.as_ref().map(|b| walk(b))),
                other => other.clone(),
            })
            .collect()
    }
    walk(body)
}

fn count_returns(body: &[Stmt], out: &mut usize) {
    for stmt in body {
        match stmt {
            Stmt::Return(Some(_)) => *out += 1,
            Stmt::If(arms, otherwise) => {
                for (_, b) in arms {
                    count_returns(b, out);
                }
                if let Some(b) = otherwise {
                    count_returns(b, out);
                }
            }
            _ => {}
        }
    }
}

fn try_returns(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Try(inner, catches)
                if catches.iter().all(|(_, _, h)| terminates(h))
                    && matches!(inner.last(), Some(Stmt::Return(Some(Expr::Bool(_) | Expr::Int(_) | Expr::Str(_) | Expr::Null)))) =>
            {
                let (last, rest) = inner.split_last().expect("checked");
                out.push(Stmt::Try(inline_single_use(rest), catches.clone()));
                out.push(last.clone());
            }
            Stmt::Try(inner, catches) => out.push(Stmt::Try(inline_single_use(inner), catches.clone())),
            other => out.push(other.clone()),
        }
    }
    out
}

fn inline_single_use(body: &[Stmt]) -> Vec<Stmt> {
    let mut body = body.to_vec();
    let mut i = 0;
    while i + 1 < body.len() {
        if let Stmt::Expr(Expr::Assign(target, value)) = &body[i]
            && let Expr::Var(name) = &**target
        {
            let rest = body[i + 1..].to_vec();
            let mut uses = 0;
            map_stmts(&rest, &mut |e| {
                if matches!(e, Expr::Var(v) if v == name) {
                    uses += 1;
                }
                None
            });
            if uses == 1 {
                let value = (**value).clone();
                let replaced = map_stmts(&rest, &mut |e| matches!(e, Expr::Var(v) if v == name).then(|| value.clone()));
                body.truncate(i);
                body.extend(replaced);
                continue;
            }
        }
        i += 1;
    }
    body
}

fn split(body: &[Stmt]) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::If(arms, otherwise) => {
                let arms: Vec<(Expr, Vec<Stmt>)> = arms.iter().map(|(c, b)| (c.clone(), split(b))).collect();
                let otherwise = otherwise.as_ref().map(|b| split(b));
                match arms.as_slice() {
                    [(Expr::Binary(op, before, last), then)] if op == "||" && otherwise.is_none() && terminates(then) => {
                        if let Expr::Unary(not, assign) = &**last
                            && not == "!"
                            && let Expr::Assign(target, _) = &**assign
                            && matches!(&**target, Expr::Var(_))
                        {
                            out.extend(split(&[Stmt::If(vec![((**before).clone(), then.clone())], None)]));
                            out.push(Stmt::Expr((**assign).clone()));
                            out.push(Stmt::If(vec![(Expr::Unary("!".into(), target.clone()), then.clone())], None));
                            continue;
                        }
                        out.push(Stmt::If(arms, otherwise));
                    }
                    [(Expr::Assign(target, value), then)] if matches!(&**target, Expr::Var(_)) && otherwise.as_deref().is_some_and(terminates) => {
                        out.push(Stmt::Expr(Expr::Assign(target.clone(), value.clone())));
                        out.push(Stmt::If(vec![(Expr::Unary("!".into(), target.clone()), otherwise.unwrap_or_default())], None));
                        out.extend(then.iter().cloned());
                    }
                    _ => out.push(Stmt::If(arms, otherwise)),
                }
            }
            Stmt::Foreach(e, k, v, b) => out.push(Stmt::Foreach(e.clone(), k.clone(), v.clone(), split(b))),
            Stmt::While(c, b) => out.push(Stmt::While(c.clone(), split(b))),
            Stmt::Try(b, catches) => out.push(Stmt::Try(split(b), catches.iter().map(|(t, v, b)| (t.clone(), v.clone(), split(b))).collect())),
            other => out.push(other.clone()),
        }
    }
    out
}

fn terminates(body: &[Stmt]) -> bool {
    matches!(body.last(), Some(Stmt::Return(_) | Stmt::Expr(Expr::Throw(_))))
}

pub const INSERT: &str = "__insert_unsaved";

fn insert_unsaved(body: &[Stmt]) -> Vec<Stmt> {
    let out = body.to_vec();
    let n = out.len();
    if n < 2 {
        return out;
    }
    let (Stmt::If(arms, None), Stmt::Return(Some(Expr::Var(returned)))) = (&out[n - 2], &out[n - 1]) else { return out };
    let [(Expr::Unary(not, test), block)] = arms.as_slice() else { return out };
    let Expr::Prop(owner, exists, _) = &**test else { return out };
    let Expr::Var(var) = &**owner else { return out };
    if not != "!" || exists != "exists" || var != returned {
        return out;
    }
    let mut fields = Vec::new();
    let mut rest = Vec::new();
    let mut saved = false;
    for stmt in block {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) if !saved && matches!(&**target, Expr::Prop(o, _, _) if matches!(&**o, Expr::Var(v) if v == var)) => {
                let Expr::Prop(_, field, _) = &**target else { unreachable!() };
                fields.push((Some(Expr::Str(field.clone())), (**value).clone()));
            }
            Stmt::Expr(Expr::Method(o, save, args)) if !saved && save == "save" && args.is_empty() && matches!(&**o, Expr::Var(v) if v == var) => saved = true,
            Stmt::Expr(Expr::Assign(target, value))
                if saved && matches!(&**target, Expr::Var(v) if v == var) && matches!(&**value, Expr::Static(_, find, _) if find == "find") => {}
            other if saved => rest.push(other.clone()),
            _ => return out,
        }
    }
    if !saved {
        return out;
    }
    let created = Expr::Var(format!("{var}_created"));
    let rest = map_stmts(&rest, &mut |e| matches!(e, Expr::Var(v) if v == var).then(|| created.clone()));
    let mut inserted = vec![Stmt::Expr(Expr::Assign(Box::new(created.clone()), Box::new(Expr::Call(INSERT.into(), vec![
        Arg { name: None, value: (**owner).clone() },
        Arg { name: None, value: Expr::Array(fields) },
    ]))))];
    inserted.extend(rest);
    inserted.push(Stmt::Return(Some(created)));
    let owner = (**owner).clone();
    let mut done = out[..n - 2].to_vec();
    done.push(Stmt::If(vec![(Expr::Unary("!".into(), Box::new(owner.clone())), inserted)], None));
    done.push(Stmt::Return(Some(owner)));
    done
}

fn hoist_tested(body: &[Stmt]) -> Vec<Stmt> {
    for (i, stmt) in body.iter().enumerate() {
        let Stmt::If(arms, None) = stmt else { continue };
        let [(Expr::Binary(op, before, last), then)] = arms.as_slice() else { continue };
        let Expr::Unary(not, tested) = &**last else { continue };
        if op != "||" || not != "!" || !terminates(then) || !matches!(&**tested, Expr::Prop(..)) {
            continue;
        }
        let shown = format!("{tested:?}");
        let rest = &body[i + 1..];
        let mut seen = false;
        map_stmts(rest, &mut |e| {
            seen |= format!("{e:?}") == shown;
            None
        });
        if !seen {
            continue;
        }
        let Expr::Prop(_, name, _) = &**tested else { continue };
        let local = Expr::Var(format!("{name}_tested"));
        let mut out = body[..i].to_vec();
        out.push(Stmt::If(vec![((**before).clone(), then.clone())], None));
        out.push(Stmt::Expr(Expr::Assign(Box::new(local.clone()), tested.clone())));
        out.push(Stmt::If(vec![(Expr::Unary("!".into(), Box::new(local.clone())), then.clone())], None));
        out.extend(map_stmts(rest, &mut |e| (format!("{e:?}") == shown).then(|| local.clone())));
        return hoist_tested(&out);
    }
    body.to_vec()
}

pub fn dead_block_writes(lines: &mut [String], written: &[String]) {
    for name in written {
        let head = format!("let {name}");
        let Some(at) = lines.iter().position(|l| l.starts_with(&head) && l[head.len()..].starts_with([':', ' '])) else { continue };
        let used = regex::Regex::new(&format!(r"\b{name}\b")).expect("regex");
        if !lines[at + 1..].iter().any(|l| used.is_match(l)) {
            lines[at] = lines[at].replacen(&head, &format!("let _{name}"), 1);
        }
    }
}
