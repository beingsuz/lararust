use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use super::super::ast::{self, Expr, Stmt};
use super::super::lower::Gap;
use super::super::schema::Schema;
use super::super::ty::Ty;
use crate::naming::rust_string;

#[derive(Debug, Clone)]
pub struct Synth {
    pub key: String,
    pub entries: Vec<(String, String)>,
    pub branch: Option<Branch>,
}

#[derive(Debug, Clone, Default)]
pub struct Branch {
    pub marker: String,
    pub unset: BTreeSet<String>,
    pub orders: BTreeMap<String, (Vec<String>, Vec<String>)>,
}

fn object_order(stmts: &[Stmt], prop: &str) -> Option<Vec<String>> {
    stmts.iter().find_map(|s| match s {
        Stmt::Expr(Expr::Assign(target, value)) if matches!(&**target, Expr::Prop(this, p, _) if matches!(&**this, Expr::Var(v) if v == "this") && p == prop) => match &**value {
            Expr::Cast(kind, inner) if kind == "object" => match &**inner {
                Expr::Array(items) => items.iter().map(|(k, _)| if let Some(Expr::Str(k)) = k { Some(k.clone()) } else { None }).collect(),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    })
}

fn branch(class: &ast::Class) -> Option<Branch> {
    let ctor = class.methods.iter().find(|m| m.name == "__construct")?;
    let (index, body) = ctor.body.iter().enumerate().find_map(|(i, s)| match s {
        Stmt::If(arms, None) if arms.len() == 1 && matches!(arms[0].0, Expr::Var(_)) && matches!(arms[0].1.last(), Some(Stmt::Return(None))) => Some((i, &arms[0].1)),
        _ => None,
    })?;
    let assigned: Vec<(String, &Expr)> = body
        .iter()
        .filter_map(|s| match s {
            Stmt::Expr(Expr::Assign(target, value)) => match &**target {
                Expr::Prop(this, p, _) if matches!(&**this, Expr::Var(v) if v == "this") => Some((p.clone(), &**value)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let marker = assigned.iter().find(|(_, v)| matches!(v, Expr::Bool(true)))?.0.clone();
    let mut unset = BTreeSet::new();
    for (prop, _, default) in &class.props {
        if default.is_none() && !assigned.iter().any(|(p, _)| p == prop) {
            unset.insert(prop.clone());
        }
    }
    let mut orders = BTreeMap::new();
    for (prop, value) in &assigned {
        if matches!(value, Expr::Cast(kind, _) if kind == "object")
            && let (Some(inside), Some(after)) = (object_order(body, prop), object_order(&ctor.body[index + 1..], prop))
        {
            orders.insert(prop.clone(), (inside, after));
        }
    }
    Some(Branch { marker, unset, orders })
}

pub fn load(php_app: &Path, schema: &Schema) -> BTreeMap<String, Synth> {
    let mut out = BTreeMap::new();
    for entry in walkdir::WalkDir::new(php_app.join("app")).sort_by_file_name().into_iter().flatten() {
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        if entry.path().extension().is_none_or(|e| e != "php") || !source.contains("extends Synth") {
            continue;
        }
        let Some(class) = ast::parse_class(&source) else { continue };
        let Some(key) = class.props.iter().find(|(name, _, _)| name == "key").and_then(|(_, _, default)| match default {
            Some(Expr::Str(key)) => Some(key.clone()),
            _ => None,
        }) else {
            continue;
        };
        let Some(target) = class.methods.iter().find(|m| m.name == "match").and_then(|m| match m.body.as_slice() {
            [Stmt::Return(Some(Expr::Binary(op, _, class_name)))] if op == "instanceof" => match &**class_name {
                Expr::Name(name) | Expr::Var(name) | Expr::ClassConst(name, _) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        }) else {
            continue;
        };
        let fqcn = class.uses.iter().find(|(alias, _)| *alias == target).map_or_else(|| format!("{}\\{target}", class.namespace), |(_, fqcn)| fqcn.clone());
        let Some(owner) = schema.by_fqcn.get(&fqcn) else { continue };
        let Some(entries) = class.methods.iter().find(|m| m.name == "dehydrate").and_then(|m| match m.body.as_slice() {
            [Stmt::Return(Some(Expr::Array(outer)))] => match outer.first() {
                Some((None, Expr::Array(items))) => items
                    .iter()
                    .map(|(k, v)| match (k, v) {
                        (Some(Expr::Str(k)), Expr::Prop(recv, prop, _)) if matches!(&**recv, Expr::Var(_)) => Some((k.clone(), prop.clone())),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>(),
                _ => None,
            },
            _ => None,
        }) else {
            continue;
        };
        let target_file = php_app.join("app").join(fqcn.trim_start_matches("App\\").replace('\\', "/")).with_extension("php");
        let branch = std::fs::read_to_string(target_file).ok().and_then(|s| ast::parse_class(&s)).and_then(|c| branch(&c));
        out.insert(owner.clone(), Synth { key, entries, branch });
    }
    out
}

pub fn emit(schema: &Schema, synths: &BTreeMap<String, Synth>, used: &BTreeSet<String>) -> Result<String, Gap> {
    let mut code = String::new();
    for class in used {
        let synth = synths.get(class).ok_or_else(|| Gap::Unbound(format!("synth for {class}")))?;
        let info = schema.model(class).ok_or_else(|| Gap::Unbound(class.clone()))?;
        let mut dehydrated = Vec::new();
        let mut hydrated = BTreeMap::new();
        let marker = synth.branch.as_ref().and_then(|b| info.field(&b.marker)).map(|(f, _)| f);
        for (key, prop) in &synth.entries {
            let (field, ty) = info.field(prop).ok_or_else(|| Gap::Unbound(format!("{class}::${prop}")))?;
            let value = match &ty {
                Ty::Decimal => format!("livewire::synth::number(&self.{field})"),
                Ty::Model(plain) if schema.model(plain).is_some_and(|i| i.plain) => {
                    let plain_info = schema.model(plain).ok_or_else(|| Gap::Unbound(plain.clone()))?;
                    let object = |order: &[String]| -> String {
                        let pairs: Vec<String> = order.iter().filter_map(|k| plain_info.field(k).map(|(f, _)| format!("{}: self.{field}.{f}", rust_string(k)))).collect();
                        format!("serde_json::json!({{ {} }})", pairs.join(", "))
                    };
                    match (synth.branch.as_ref().and_then(|b| b.orders.get(prop)), &marker) {
                        (Some((inside, after)), Some(m)) => format!("if self.{m} {{ {} }} else {{ {} }}", object(inside), object(after)),
                        _ => format!("self.{field}"),
                    }
                }
                _ => format!("self.{field}"),
            };
            let value = match (&synth.branch, &marker) {
                (Some(b), Some(m)) if b.marker == *prop => format!("if self.{m} {{ serde_json::Value::Bool(true) }} else {{ serde_json::Value::Null }}"),
                (Some(b), Some(m)) if b.unset.contains(prop) => format!("if self.{m} {{ serde_json::Value::Null }} else {{ serde_json::json!({value}) }}"),
                _ => value,
            };
            dehydrated.push(format!("{}: {value}", rust_string(key)));
            hydrated.insert(field, read(schema, key, &ty)?);
        }
        for (field, _) in info.fields.values() {
            hydrated.entry(field.clone()).or_insert_with(|| "Default::default()".to_owned());
        }
        let inits: Vec<String> = hydrated.iter().map(|(field, value)| format!("            {field}: {value},")).collect();
        let _ = write!(
            code,
            "impl livewire::Synth for {path} {{\n    const KEY: &'static str = {key};\n\n    fn dehydrate_synth(&self) -> (serde_json::Value, serde_json::Map<String, serde_json::Value>) {{\n        (serde_json::json!({{ {} }}), serde_json::Map::new())\n    }}\n\n    async fn hydrate_synth(data: serde_json::Value, _meta: serde_json::Map<String, serde_json::Value>) -> laravel::Result<Self> {{\n        Ok(Self {{\n{}\n        }})\n    }}\n}}\n\n",
            dehydrated.join(", "),
            inits.join("\n"),
            path = schema.path(class),
            key = rust_string(&synth.key),
        );
    }
    Ok(code.trim_end().to_owned() + "\n")
}

fn read(schema: &Schema, key: &str, ty: &Ty) -> Result<String, Gap> {
    let value = format!("livewire::synth::field(&data, {})?", rust_string(key));
    Ok(match ty {
        Ty::Opt(inner) if matches!(&**inner, Ty::Model(m) if schema.model(m).is_some_and(|i| i.is_model)) => {
            let Ty::Model(model) = &**inner else { unreachable!() };
            let info = schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
            let (key_field, key_ty) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
            let key_read = match key_ty {
                Ty::Str => "serde_json::Value::as_str).map(str::to_owned",
                Ty::Int(_) => "serde_json::Value::as_u64",
                other => return Err(Gap::Untyped(format!("{model} key of type {other} in a synth"))),
            };
            format!(
                "match data.get({}).and_then(|v| v.get({})).and_then({key_read}) {{ Some(key) => {}::find(key).await?, None => None }}",
                rust_string(key),
                rust_string(&key_field),
                schema.path(model)
            )
        }
        Ty::Model(model) if schema.model(model).is_some_and(|i| i.plain) => {
            let info = schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
            let mut fields = Vec::new();
            for (php, (field, _)) in &info.fields {
                fields.push(format!("{field}: livewire::synth::field(&data[{}], {})?", rust_string(key), rust_string(php)));
            }
            format!("{} {{ {} }}", schema.path(model), fields.join(", "))
        }
        Ty::Decimal => format!("livewire::synth::decimal(&data, {})", rust_string(key)),
        Ty::Bool => format!("livewire::synth::flag(&data, {})", rust_string(key)),
        _ => value,
    })
}
