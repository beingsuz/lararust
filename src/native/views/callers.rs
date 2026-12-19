use std::collections::BTreeMap;
use std::path::Path;

use super::super::ast::{self, Arg, Expr, Method, Stmt};
use super::super::lower::Gap;
use super::super::schema::Schema;
use super::context::T;

pub type Typed = Result<BTreeMap<String, T>, Gap>;

pub fn view_data(php_app: &Path, schema: &Schema) -> BTreeMap<String, Typed> {
    let mut files = Vec::new();
    super::mail::collect_php(&php_app.join("app"), &mut files);
    super::mail::collect_php(&php_app.join("extensions"), &mut files);
    let mut out: BTreeMap<String, Typed> = BTreeMap::new();
    for file in files {
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        if !source.contains("view(") && !source.contains("loadView(") {
            continue;
        }
        let Some(class) = ast::parse_class(&source) else { continue };
        for method in &class.methods {
            let mut calls = Vec::new();
            stmts(&method.body, &mut calls);
            for (view, args) in calls {
                let typed = data(method, &args, schema, &class);
                let entry = out.entry(view).or_insert_with(|| typed.clone());
                if entry.is_err() && typed.is_ok() {
                    *entry = typed;
                }
            }
        }
    }
    out
}

fn view_name(name: &str) -> String {
    match name.split_once("::") {
        Some((namespace, view)) => format!("{}::{view}", namespace.rsplit('.').next().unwrap_or(namespace)),
        None => name.to_owned(),
    }
}

fn stmts(body: &[Stmt], out: &mut Vec<(String, Vec<Arg>)>) {
    for stmt in body {
        match stmt {
            Stmt::Return(Some(e)) | Stmt::Expr(e) => expr(e, out),
            Stmt::If(arms, otherwise) => {
                for (c, b) in arms {
                    expr(c, out);
                    stmts(b, out);
                }
                if let Some(b) = otherwise {
                    stmts(b, out);
                }
            }
            Stmt::Try(b, catches) => {
                stmts(b, out);
                for (_, _, c) in catches {
                    stmts(c, out);
                }
            }
            Stmt::Foreach(_, _, _, b) => stmts(b, out),
            _ => {}
        }
    }
}

fn expr(e: &Expr, out: &mut Vec<(String, Vec<Arg>)>) {
    match e {
        Expr::Call(name, args) | Expr::Static(_, name, args) if name == "view" || name == "loadView" => {
            if let Some(Arg { value: Expr::Str(view), .. }) = args.first() {
                out.push((view_name(view), args.clone()));
            }
        }
        Expr::Method(recv, _, args) => {
            expr(recv, out);
            args.iter().for_each(|a| expr(&a.value, out));
        }
        Expr::Assign(_, v) => expr(v, out),
        _ => {}
    }
}

fn data(method: &Method, args: &[Arg], schema: &Schema, class: &ast::Class) -> Typed {
    let mut out = BTreeMap::new();
    let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) else { return Ok(out) };
    for (k, v) in items {
        let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("view data key".into())) };
        let ty = match v {
            Expr::Var(var) => {
                let hint = method.params.iter().find(|p| p.name == *var).and_then(|p| p.ty.clone());
                let short = hint.as_deref().map(|h| h.trim_start_matches('?').rsplit('\\').next().unwrap_or(h).to_owned());
                let fqcn = short.as_ref().and_then(|s| class.uses.iter().find(|(alias, _)| alias == s).map(|(_, f)| f.clone()));
                match (short, fqcn) {
                    (Some(s), _) if schema.model(&s).is_some_and(|m| m.is_model) => T::Model(s, 0),
                    (_, Some(f)) if schema.by_fqcn.get(&f).is_some() => T::Model(schema.by_fqcn[&f].clone(), 0),
                    _ => return Err(Gap::Untyped(format!("${var} passed to the view"))),
                }
            }
            Expr::Str(_) => T::Str,
            _ => return Err(Gap::Untyped(format!("view data `{k}`"))),
        };
        out.insert(super::Env::var_name(k), ty);
    }
    Ok(out)
}
