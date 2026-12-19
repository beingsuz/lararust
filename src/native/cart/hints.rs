use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use super::super::ast::{Arg, Expr};
use super::super::lower::Ctx;
use super::super::ty::Ty;

static CALLED: Mutex<BTreeMap<String, Option<Ty>>> = Mutex::new(BTreeMap::new());

pub fn record(ctx: &mut Ctx<'_>, class: &str, method: &str, args: &[Arg]) {
    if !matches!(class, "self" | "static") || ctx.signatures.contains_key(&format!("{}::{method}", ctx.model.name)) {
        return;
    }
    if !ctx.model.declared.contains(method) {
        return;
    }
    let model = ctx.model.name.clone();
    for (i, arg) in args.iter().enumerate() {
        if arg.name.is_some() || matches!(arg.value, Expr::Null) {
            continue;
        }
        let Some(ty) = super::probe(ctx, &arg.value) else { continue };
        let key = format!("{model}::{method}:{i}");
        let mut called = CALLED.lock().unwrap_or_else(PoisonError::into_inner);
        let merged = match called.get(&key) {
            None => Some(ty.owned()),
            Some(Some(seen)) if *seen == ty.owned() => Some(ty.owned()),
            _ => None,
        };
        called.insert(key, merged);
    }
}

pub fn hint(model: &str, method: &str, index: usize) -> Option<Ty> {
    CALLED.lock().unwrap_or_else(PoisonError::into_inner).get(&format!("{model}::{method}:{index}")).cloned().flatten()
}

pub fn column(schema: &super::super::schema::Schema, body: &[super::super::ast::Stmt], param: &str) -> Option<Ty> {
    let mut columns = Vec::new();
    super::super::events::map_stmts(body, &mut |e| {
        match e {
            Expr::Assign(target, value) if matches!(&**value, Expr::Var(v) if v == param) => {
                if let Expr::Prop(owner, column, _) = &**target
                    && !matches!(&**owner, Expr::Var(v) if v == "this")
                {
                    columns.push(column.clone());
                }
            }
            Expr::Method(_, name, args) if name == "updateOrCreate" || name == "firstOrCreate" => {
                if let Some(Arg { value: Expr::Array(items), .. }) = args.first() {
                    for (k, v) in items {
                        if let (Some(Expr::Str(column)), Expr::Var(v)) = (k, v)
                            && v == param
                        {
                            columns.push(column.clone());
                        }
                    }
                }
            }
            Expr::Method(_, name, args) if name == "where" => {
                if let [Arg { value: Expr::Str(column), .. }, Arg { value: Expr::Var(v), .. }] = args.as_slice()
                    && v == param
                {
                    columns.push(column.clone());
                }
            }
            _ => {}
        }
        None
    });
    let found: Vec<Ty> = columns.iter().flat_map(|c| typed(schema, c)).collect();
    let first = dominant(&found)?;
    if first.is_opt() {
        return None;
    }
    Some(if first == Ty::Str { Ty::StrRef } else { first })
}

fn typed(schema: &super::super::schema::Schema, column: &str) -> Vec<Ty> {
    schema.models.values().filter(|m| m.is_model).filter_map(|m| m.field(column)).map(|(_, t)| t).collect()
}

fn dominant(found: &[Ty]) -> Option<Ty> {
    let first = found.iter().max_by_key(|t| found.iter().filter(|o| o == t).count())?.clone();
    (found.iter().filter(|t| **t == first).count() * 4 >= found.len() * 3).then_some(first)
}

pub fn mode(schema: &super::super::schema::Schema, column: &str) -> Option<Ty> {
    let found: Vec<Ty> = typed(schema, column).iter().map(|t| t.base().clone()).collect();
    dominant(&found)
}

pub fn passed(
    signatures: &BTreeMap<String, super::super::lower::Signature>,
    model: &str,
    body: &[super::super::ast::Stmt],
    param: &str,
) -> Option<Ty> {
    let mut found = Vec::new();
    super::super::events::map_stmts(body, &mut |e| {
        if let Expr::Static(class, method, args) = e
            && matches!(class.as_str(), "self" | "static")
            && let Some(sig) = signatures.get(&format!("{model}::{method}"))
        {
            for (i, arg) in args.iter().enumerate() {
                if arg.name.is_none() && matches!(&arg.value, Expr::Var(v) if v == param)
                    && let Some((_, ty)) = sig.params.get(i)
                {
                    found.push(ty.clone());
                }
            }
        }
        None
    });
    let first = found.first()?.clone();
    if !found.iter().all(|t| *t == first) {
        return None;
    }
    Some(if first == Ty::Str { Ty::StrRef } else { first })
}

pub fn json_param(schema: &super::super::schema::Schema, body: &[super::super::ast::Stmt], param: &str) -> Option<Ty> {
    let mut columns = Vec::new();
    super::super::events::map_stmts(body, &mut |e| {
        if let Expr::Array(items) = e {
            for (k, v) in items {
                if let (Some(Expr::Str(column)), Expr::Var(v)) = (k, v)
                    && v == param
                {
                    columns.push(column.clone());
                }
            }
        }
        None
    });
    let [column] = columns.as_slice() else { return None };
    if let Some(shape) = super::json::shaped_column_anywhere(column) {
        return Some(Ty::Models(shape));
    }
    let json = typed(schema, column);
    (!json.is_empty() && json.iter().all(|t| t.base() == &Ty::Json)).then(|| Ty::Map(Box::new(Ty::Str), Box::new(Ty::Opt(Box::new(Ty::Str)))))
}
