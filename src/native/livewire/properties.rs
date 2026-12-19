use super::super::ast::{Arg, Expr, Stmt};
use super::super::lower::Gap;
use super::super::schema::Schema;
use crate::naming::{default_table, rust_string};

pub const BASE: &str = "App\\Livewire\\ComponentWithProperties";

#[derive(Debug, Clone, Default)]
pub struct Validation {
    pub order: Vec<String>,
    pub properties: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    pub fixed: Vec<(String, Expr)>,
    pub unique: Vec<Unique>,
    pub when: Vec<(Expr, String, Expr)>,
    pub properties: bool,
    pub labelled: bool,
    pub order: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Unique {
    pub field: String,
    pub column: String,
    pub ignore: Option<Expr>,
}

impl RuleSet {
    pub fn dynamic(&self) -> bool {
        self.properties || !self.unique.is_empty() || !self.when.is_empty()
    }

    pub fn dynamic_fields(&self) -> Vec<String> {
        let mut out: Vec<String> = self.unique.iter().map(|u| u.field.clone()).chain(self.when.iter().map(|(_, f, _)| f.clone())).collect();
        out.dedup();
        out
    }
}

pub fn rule_set(body: &[Stmt]) -> Result<RuleSet, Gap> {
    let mut set = RuleSet::default();
    let mut local: Option<String> = None;
    for stmt in body {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) if matches!(&**target, Expr::Var(_)) => {
                let (Expr::Var(name), Expr::Array(items)) = (&**target, &**value) else { return Err(Gap::Untyped("rules() built from a computed value".into())) };
                local = Some(name.clone());
                items_into(&mut set, items)?;
            }
            Stmt::If(arms, None) if arms.len() == 1 => {
                let (cond, inner) = &arms[0];
                for stmt in inner {
                    let Stmt::Expr(Expr::Assign(target, rule)) = stmt else { return Err(Gap::Unsupported("rules() with a conditional statement".into())) };
                    let Expr::Index(base, Some(key)) = &**target else { return Err(Gap::Unsupported("rules() with a conditional statement".into())) };
                    let (Expr::Var(name), Expr::Str(key)) = (&**base, &**key) else { return Err(Gap::Untyped("a conditional rule with a computed key".into())) };
                    if local.as_deref() != Some(name.as_str()) {
                        return Err(Gap::Unsupported("rules() with a conditional statement".into()));
                    }
                    set.order.push(key.clone());
                    set.when.push((cond.clone(), key.clone(), (**rule).clone()));
                }
            }
            Stmt::Return(Some(e)) => {
                let parts: Vec<&Expr> = match e {
                    Expr::Call(f, args) if f == "array_merge" => args.iter().map(|a| &a.value).collect(),
                    other => vec![other],
                };
                for part in parts {
                    match part {
                        Expr::Array(items) => items_into(&mut set, items)?,
                        Expr::Var(name) if local.as_deref() == Some(name.as_str()) => {}
                        Expr::Method(recv, name, args) if name == "getRulesForProperties" && args.is_empty() && matches!(&**recv, Expr::Var(v) if v == "this") => set.properties = true,
                        _ => return Err(Gap::Untyped("rules() that is not a literal array".into())),
                    }
                }
                return Ok(set);
            }
            _ => return Err(Gap::Untyped("rules() that is not a literal array".into())),
        }
    }
    Err(Gap::Untyped("rules() without a return".into()))
}

fn items_into(set: &mut RuleSet, items: &[(Option<Expr>, Expr)]) -> Result<(), Gap> {
    for (k, v) in items {
        let Some(Expr::Str(key)) = k else { return Err(Gap::Untyped("rules() with computed keys".into())) };
        set.order.push(key.clone());
        let (text, ignore) = match v {
            Expr::Str(s) => (s.clone(), None),
            Expr::Binary(op, l, r) if op == "." && matches!(&**l, Expr::Str(s) if s.ends_with(',')) => {
                let Expr::Str(s) = &**l else { unreachable!() };
                (s.trim_end_matches(',').to_owned(), Some((**r).clone()))
            }
            Expr::Array(list) if list.iter().all(|(k, _)| k.is_none()) => {
                let mut pieces = Vec::new();
                for (_, item) in list {
                    pieces.push(match item {
                        Expr::Str(s) => s.clone(),
                        other => format!("={}", password_rule(other)?),
                    });
                }
                (pieces.join("|"), None)
            }
            _ => return Err(Gap::Untyped(format!("computed validation rules for {key}"))),
        };
        let mut fixed = Vec::new();
        for piece in text.split('|').map(str::trim).filter(|p| !p.is_empty()) {
            match piece.strip_prefix("unique:") {
                Some(spec) => {
                    let mut parts = spec.split(',');
                    let table = parts.next().unwrap_or_default().to_owned();
                    let column = parts.next().filter(|c| !c.is_empty()).unwrap_or(key).to_owned();
                    if parts.next().is_some() || (ignore.is_some() && !text.ends_with(piece)) {
                        return Err(Gap::Unsupported(format!("validation rule `{piece}`")));
                    }
                    set.unique.push(Unique { field: key.clone(), column: format!("{table}.{column}"), ignore: ignore.clone() });
                }
                None => fixed.push(piece.to_owned()),
            }
        }
        if ignore.is_some() && !set.unique.iter().any(|u| u.field == *key && u.ignore.is_some()) {
            return Err(Gap::Untyped(format!("a validation rule for {key} built at run time")));
        }
        set.fixed.push((key.clone(), Expr::Str(fixed.join("|"))));
    }
    Ok(())
}

fn password_rule(e: &Expr) -> Result<String, Gap> {
    let mut options = Vec::new();
    let mut current = e;
    loop {
        match current {
            Expr::Method(recv, name, args) if args.is_empty() && matches!(name.as_str(), "letters" | "numbers" | "symbols" | "mixedCase") => {
                options.push(if name == "mixedCase" { "mixed_case".to_owned() } else { name.clone() });
                current = recv;
            }
            Expr::Static(class, name, args) if class.rsplit('\\').next() == Some("Password") && name == "min" => {
                let [Arg { value: Expr::Int(min), .. }] = args.as_slice() else { return Err(Gap::Untyped("Password::min() of a computed length".into())) };
                options.reverse();
                options.insert(0, format!("min = {min}"));
                return Ok(format!("password({})", options.join(", ")));
            }
            _ => return Err(Gap::Unsupported("a rule object".into())),
        }
    }
}

pub fn unique_code(schema: &Schema, unique: &Unique) -> Result<String, Gap> {
    let (table, column) = unique.column.split_once('.').unwrap_or_default();
    let model = schema
        .models
        .values()
        .filter(|m| m.is_model)
        .find(|m| default_table(&m.name) == table)
        .ok_or_else(|| Gap::Unbound(format!("unique:{table}, a table without a model")))?;
    let (field, _) = model.field(column).ok_or_else(|| Gap::Unbound(format!("unique:{table},{column}")))?;
    Ok(format!("laravel::validation::Rule::unique({}::{field})", schema.path(&model.name)))
}

pub fn rule_call(attr: &str) -> String {
    let call = if attr.contains('(') { attr.to_owned() } else { format!("{attr}()") };
    let call = format!("laravel::validation::Rule::{call}");
    match call.split_once(".message(") {
        Some((head, tail)) if head.contains("::regex(") => format!("{head}.map_err(|e| laravel::Error::msg(e.to_string()))?.message({tail}"),
        _ => call,
    }
}

pub fn rewrite(body: &[Stmt], keys: &[String]) -> Vec<Stmt> {
    let validated: Vec<String> = body
        .iter()
        .filter_map(|s| match s {
            Stmt::Expr(Expr::Assign(target, value)) => match (&**target, &**value) {
                (Expr::Var(v), Expr::Method(recv, m, a)) if m == "validate" && a.is_empty() && matches!(&**recv, Expr::Var(t) if t == "this") => Some(v.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let text = format!("{body:?}");
    let mut out = Vec::new();
    for stmt in body {
        match stmt {
            Stmt::Expr(Expr::Method(recv, name, args)) if name == "fill" && matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if validated.contains(v)) => {
                for key in keys {
                    let this = Expr::Prop(Box::new(Expr::Var("this".into())), key.clone(), false);
                    let target = Expr::Prop(recv.clone(), key.clone(), false);
                    if let Expr::Var(model) = &**recv
                        && text.contains(&format!("Method(Var(\"{model}\"), \"isDirty\", [Arg {{ name: None, value: Str(\"{key}\") }}])"))
                    {
                        out.push(Stmt::Expr(Expr::Assign(Box::new(Expr::Var(dirty(model, key))), Box::new(Expr::Binary("!==".into(), Box::new(target.clone()), Box::new(this.clone()))))));
                    }
                    out.push(Stmt::Expr(Expr::Assign(Box::new(target), Box::new(this))));
                }
            }
            Stmt::If(arms, None) if arms.len() == 1 && is_key_check(&arms[0].0, &validated) => {
                for inner in &arms[0].1 {
                    out.push(swap_index(inner, &validated));
                }
            }
            other => out.push(super::super::extensions::map_stmts(std::slice::from_ref(other), &mut |e| match e {
                Expr::Method(recv, name, args) if name == "isDirty" => match (&**recv, args.as_slice()) {
                    (Expr::Var(model), [Arg { value: Expr::Str(key), .. }]) => Some(Expr::Var(dirty(model, key))),
                    _ => None,
                },
                _ => None,
            }).remove(0)),
        }
    }
    out
}

fn dirty(model: &str, key: &str) -> String {
    format!("{model}_{key}_dirty")
}

fn is_key_check(cond: &Expr, validated: &[String]) -> bool {
    matches!(cond, Expr::Call(f, args) if f == "array_key_exists" && matches!(args.as_slice(), [Arg { value: Expr::Str(k), .. }, Arg { value: Expr::Var(v), .. }] if k == "properties" && validated.contains(v)))
}

fn swap_index(stmt: &Stmt, validated: &[String]) -> Stmt {
    super::super::extensions::map_stmts(std::slice::from_ref(stmt), &mut |e| match e {
        Expr::Index(base, Some(key)) if matches!((&**base, &**key), (Expr::Var(v), Expr::Str(k)) if validated.contains(v) && k == "properties") => Some((**base).clone()),
        _ => None,
    })
    .remove(0)
}

pub fn morph(schema: &Schema, model: &str) -> Option<String> {
    schema.by_fqcn.iter().find(|(_, m)| *m == model).map(|(fqcn, _)| rust_string(fqcn))
}

pub fn typed(schema: &Schema, class: &super::class::LwClass, prop: &super::class::Prop) -> Option<super::types::Typed> {
    if !class.extends("ComponentWithProperties") || !schema.models.contains_key("CustomProperty") {
        return None;
    }
    use super::super::ty::Ty;
    use super::super::views::context::T;
    match prop.name.as_str() {
        "custom_properties" => Some(super::types::Typed {
            ty: Ty::Models("CustomProperty".into()),
            rust: format!("livewire::Records<{}>", schema.path("CustomProperty")),
            view: Some(T::List(Box::new(T::Model("CustomProperty".into(), 0)))),
            default: None,
        }),
        "properties" => Some(super::types::Typed {
            ty: Ty::Map(Box::new(Ty::Str), Box::new(Ty::Str)),
            rust: "indexmap::IndexMap<String, String>".into(),
            view: Some(T::Map(Box::new(T::Str))),
            default: None,
        }),
        _ => None,
    }
}
