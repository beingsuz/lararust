use std::collections::BTreeMap;

use super::super::ast::{Class, Expr, Method, Stmt};
use super::super::events::map_stmts;
use super::super::schema::Schema;

#[derive(Clone, PartialEq)]
enum Shape {
    One(String),
    Many(String),
}

type Env = BTreeMap<String, String>;

pub fn specialize(schema: &Schema, classes: &mut BTreeMap<String, Class>) {
    for (model, class) in classes.iter_mut() {
        for _ in 0..4 {
            if !round(schema, model, class) {
                break;
            }
        }
    }
}

fn round(schema: &Schema, model: &str, class: &mut Class) -> bool {
    let mut clones: Vec<Method> = Vec::new();
    let mut changed = false;
    let originals = class.methods.clone();
    for method in &mut class.methods {
        let mut env = Env::new();
        for p in &method.params {
            if let Some(t) = p.ty.as_deref().map(|t| t.trim_start_matches('?')).filter(|t| schema.model(t).is_some_and(|m| m.is_model)) {
                env.insert(p.name.clone(), t.to_owned());
            }
        }
        let body = rewrite(schema, model, &originals, &method.body, &mut env, &mut clones, &mut changed);
        method.body = body;
    }
    for clone in clones {
        if !class.methods.iter().any(|m| m.name == clone.name) {
            class.methods.push(clone);
            changed = true;
        }
    }
    changed
}

fn rewrite(schema: &Schema, model: &str, methods: &[Method], body: &[Stmt], env: &mut Env, clones: &mut Vec<Method>, changed: &mut bool) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        let stmt = map_stmts(std::slice::from_ref(stmt), &mut |e| call(schema, model, methods, e, env, clones, changed)).remove(0);
        match &stmt {
            Stmt::Expr(Expr::Assign(target, value)) => bind(schema, model, target, value, env),
            Stmt::Foreach(subject, None, var, inner) => {
                if let Some(Shape::Many(m)) = shape(schema, model, subject, env) {
                    env.insert(var.clone(), m);
                }
                let inner = rewrite(schema, model, methods, inner, env, clones, changed);
                out.push(Stmt::Foreach(subject.clone(), None, var.clone(), inner));
                continue;
            }
            Stmt::If(arms, otherwise) => {
                let arms = arms
                    .iter()
                    .map(|(c, b)| {
                        if let Expr::Assign(target, value) = c {
                            bind(schema, model, target, value, env);
                        }
                        (c.clone(), rewrite(schema, model, methods, b, env, clones, changed))
                    })
                    .collect();
                let otherwise = otherwise.as_ref().map(|b| rewrite(schema, model, methods, b, env, clones, changed));
                out.push(Stmt::If(arms, otherwise));
                continue;
            }
            _ => {}
        }
        out.push(stmt);
    }
    out
}

fn bind(schema: &Schema, model: &str, target: &Expr, value: &Expr, env: &mut Env) {
    if let Expr::Var(v) = target
        && let Some(Shape::One(m)) = shape(schema, model, value, env)
    {
        env.insert(v.clone(), m);
    }
}

fn shape(schema: &Schema, model: &str, e: &Expr, env: &Env) -> Option<Shape> {
    match e {
        Expr::Var(v) if v == "this" => Some(Shape::One(model.to_owned())),
        Expr::Var(v) => env.get(v).map(|m| Shape::One(m.clone())),
        Expr::Prop(owner, name, _) => {
            let Shape::One(owner) = shape(schema, model, owner, env)? else { return None };
            let rel = schema.model(&owner)?.relation(name)?;
            Some(if matches!(rel.kind.as_str(), "BelongsTo" | "HasOne" | "MorphOne") {
                Shape::One(rel.related.clone())
            } else {
                Shape::Many(rel.related.clone())
            })
        }
        Expr::Method(recv, name, _) => match (shape(schema, model, recv, env)?, name.as_str()) {
            (Shape::Many(m), "first" | "last") => Some(Shape::One(m)),
            (Shape::Many(m), "where" | "whereIn" | "filter" | "sortBy" | "values") => Some(Shape::Many(m)),
            _ => None,
        },
        _ => None,
    }
}

fn call(schema: &Schema, model: &str, methods: &[Method], e: &Expr, env: &Env, clones: &mut Vec<Method>, changed: &mut bool) -> Option<Expr> {
    let Expr::Method(recv, name, args) = e else { return None };
    if !matches!(&**recv, Expr::Var(v) if v == "this") {
        return None;
    }
    let target = methods.iter().find(|m| m.name == *name)?;
    let untyped: Vec<usize> = target.params.iter().enumerate().filter(|(_, p)| p.ty.is_none() && matches!(p.default, None | Some(Expr::Null))).map(|(i, _)| i).collect();
    if untyped.is_empty() {
        return None;
    }
    let mut models = Vec::new();
    for &i in &untyped {
        let arg = args.get(i).filter(|a| a.name.is_none())?;
        let Shape::One(m) = shape(schema, model, &arg.value, env)? else { return None };
        models.push(m);
    }
    let mut suffix = models.clone();
    suffix.dedup();
    let specialized = format!("{name}For{}", suffix.join("And"));
    if !clones.iter().any(|c| c.name == specialized) && !methods.iter().any(|m| m.name == specialized) {
        let mut clone = target.clone();
        clone.name = specialized.clone();
        for (&i, m) in untyped.iter().zip(&models) {
            clone.params[i].ty = Some(format!("?{m}"));
        }
        clones.push(clone);
    }
    *changed = true;
    Some(Expr::Method(recv.clone(), specialized, args.to_vec()))
}
