use std::path::Path;

use super::super::super::ast::{self, Expr};
use super::super::super::lower::Gap;
use super::super::chain::string;

fn config_pairs(php_app: &Path, key: &str) -> Result<Vec<(String, String)>, Gap> {
    let (file, entry) = key.split_once('.').ok_or_else(|| Gap::Untyped(format!("config('{key}')")))?;
    let source = std::fs::read_to_string(php_app.join(format!("config/{file}.php"))).map_err(|_| Gap::Unbound(format!("config/{file}.php")))?;
    let Some(Expr::Array(items)) = ast::parse_return(&source) else { return Err(Gap::Untyped(format!("config/{file}.php"))) };
    let Some((_, Expr::Array(rows))) = items.iter().find(|(k, _)| matches!(k, Some(Expr::Str(k)) if k == entry)) else {
        return Err(Gap::Unbound(format!("config('{key}') is not a literal table")));
    };
    rows.iter()
        .map(|(k, v)| match (k, v) {
            (Some(Expr::Str(k)), Expr::Str(v)) => Ok((k.clone(), v.clone())),
            _ => Err(Gap::Untyped(format!("config('{key}') is not a literal table"))),
        })
        .collect()
}

fn enum_value(php_app: &Path, class: &str, case: &str) -> Result<String, Gap> {
    let short = super::super::chain::short(class);
    let source = std::fs::read_to_string(php_app.join(format!("app/Enums/{short}.php"))).map_err(|_| Gap::Unbound(format!("enum {short}")))?;
    let parsed = ast::parse_enum(&source).ok_or_else(|| Gap::Untyped(format!("enum {short}")))?;
    match parsed.cases.iter().find(|(name, _)| name == case) {
        Some((_, Expr::Str(value))) => Ok(value.clone()),
        _ => Err(Gap::Unbound(format!("{short}::{case}->value"))),
    }
}

fn option_key(php_app: &Path, key: &Expr) -> Result<String, Gap> {
    match key {
        Expr::Str(key) => Ok(key.clone()),
        Expr::Prop(inner, prop, _) if prop == "value" => match &**inner {
            Expr::ClassConst(class, case) => enum_value(php_app, class, case),
            _ => Err(Gap::Untyped("a non-literal option".into())),
        },
        _ => Err(Gap::Untyped("a non-literal option".into())),
    }
}

pub fn static_options(php_app: &Path, expr: &Expr) -> Result<Vec<(String, String)>, Gap> {
    match expr {
        Expr::Array(entries) => entries
            .iter()
            .map(|(key, value)| match (key, value) {
                (Some(key), Expr::Str(label)) => Ok((option_key(php_app, key)?, label.clone())),
                _ => Err(Gap::Untyped("a non-literal option".into())),
            })
            .collect(),
        Expr::Binary(op, left, right) if op == "+" => {
            let mut out = static_options(php_app, left)?;
            for (key, label) in static_options(php_app, right)? {
                if !out.iter().any(|(k, _)| *k == key) {
                    out.push((key, label));
                }
            }
            Ok(out)
        }
        Expr::Call(name, args) if name == "config" => config_pairs(php_app, &string(args.first())?),
        Expr::Call(name, args) if name == WITHOUT => {
            let [list, key] = args.as_slice() else { return Err(Gap::Untyped("unset()".into())) };
            let key = string(Some(key))?;
            Ok(static_options(php_app, &list.value)?.into_iter().filter(|(k, _)| *k != key).collect())
        }
        _ => Err(Gap::Untyped("computed options".into())),
    }
}

pub const WITHOUT: &str = "__filament_without";
