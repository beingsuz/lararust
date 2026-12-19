use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::php::{self, Classes, is_this};
use crate::migrations::TableDef;
use crate::native::ast::{Arg, Expr, Stmt};
use crate::native::lower::Gap;
use crate::native::schema::Schema;
use crate::native::ty::Ty;
use crate::naming::{ident, rust_string};
use crate::probe::Probe;

type Lowered<T> = Result<T, Gap>;

pub struct Input {
    pub name: String,
    pub code: String,
    pub keys: Vec<String>,
}

enum Part {
    Text(String),
    Input(String),
    Bound(String, String),
}

struct Rule {
    name: String,
    args: Vec<Vec<Part>>,
}

pub struct Ctx<'a> {
    pub schema: &'a Schema,
    pub probe: &'a Probe,
    pub classes: &'a Classes,
    pub tables: &'a BTreeMap<String, TableDef>,
}

impl Ctx<'_> {
    fn model_of_table(&self, table: &str) -> Lowered<String> {
        self.probe
            .models
            .iter()
            .find(|m| m.table == table && self.schema.model(&m.short).is_some_and(|i| i.is_model))
            .map(|m| m.short.clone())
            .ok_or_else(|| Gap::Unbound(format!("no model for table {table}")))
    }

    fn column(&self, model: &str, column: &str) -> Lowered<(String, Ty)> {
        self.schema
            .model(model)
            .and_then(|m| m.field(column))
            .ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))
    }

    pub fn input(&self, fqcn: &str, model: &str, bound: Option<(&str, &str)>) -> Lowered<Input> {
        let (_, rules) = self.classes.method(fqcn, "rules").ok_or_else(|| Gap::Unbound(format!("{fqcn}::rules")))?;
        if self.classes.method(fqcn, "prepareForValidation").is_some() {
            return Err(Gap::Unbound(format!("{}::prepareForValidation", php::short(fqcn))));
        }
        let [Stmt::Return(Some(Expr::Array(items)))] = rules.body.as_slice() else {
            return Err(Gap::Unsupported(format!("{}::rules is not an array literal", php::short(fqcn))));
        };
        let probe_model = self.probe.models.iter().find(|m| m.short == model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
        let name = php::short(fqcn).to_owned();
        let mut fields = Vec::new();
        let mut dynamic = Vec::new();
        let mut keys = Vec::new();
        let mut needs_bound = false;
        for (key, value) in items {
            let Some(Expr::Str(field)) = key else {
                return Err(Gap::Unsupported(format!("{name}::rules key")));
            };
            let fillable = if probe_model.fillable.is_empty() { !probe_model.guarded.iter().any(|g| g == "*" || g == field) } else { probe_model.fillable.contains(field) };
            if !fillable {
                return Err(Gap::Unsupported(format!("{name} validates {field}, which {model} does not fill")));
            }
            let parsed = rules_of(value, bound).ok_or_else(|| Gap::Unsupported(format!("{name}::rules['{field}'] is not a rule list")))?;
            keys.push(field.clone());
            let names: Vec<&str> = parsed.iter().map(|r| r.name.as_str()).collect();
            let numeric = names.contains(&"numeric");
            let integer = names.contains(&"integer");
            let string = names.contains(&"string") || names.contains(&"email") || names.contains(&"in");
            let (column_field, column_ty) = self.column(model, field)?;
            let _ = column_field;
            let (ty, invalid) = if numeric {
                ("laravel::numeric::Decimal".to_owned(), Some("The :attribute field must be a number."))
            } else if integer {
                ("i64".to_owned(), Some("The :attribute field must be an integer."))
            } else if string {
                ("String".to_owned(), None)
            } else {
                let base = column_ty.base().clone();
                let invalid = names.contains(&"exists").then_some("The selected :attribute is invalid.");
                match base {
                    Ty::Int(t) => (t.to_owned(), invalid),
                    Ty::Str => ("String".to_owned(), invalid),
                    other => return Err(Gap::Untyped(format!("{name}::rules['{field}'] has no type rule for a {other} column"))),
                }
            };
            let mut attrs = Vec::new();
            for rule in &parsed {
                let arg = |i: usize| -> Lowered<String> {
                    match rule.args.get(i).map(Vec::as_slice) {
                        Some([Part::Text(t)]) => Ok(t.clone()),
                        _ => Err(Gap::Unsupported(format!("{name}::rules['{field}'] {} argument", rule.name))),
                    }
                };
                match rule.name.as_str() {
                    "required" => attrs.push("required".to_owned()),
                    "nullable" | "sometimes" | "string" | "numeric" | "integer" => {}
                    "email" => attrs.push("email".to_owned()),
                    "max" | "min" => {
                        let n = arg(0)?;
                        let kind = if numeric || integer { "value" } else if ty == "String" { "length" } else { return Err(Gap::Unsupported(format!("{name}::rules['{field}'] {} on an untyped field", rule.name))) };
                        let n = if kind == "value" { n } else { n.parse::<u64>().map_err(|_| Gap::Unsupported(format!("{} length {n}", rule.name)))?.to_string() };
                        attrs.push(format!("{}_{kind}({n})", rule.name));
                    }
                    "in" => {
                        let values: Lowered<Vec<String>> = (0..rule.args.len()).map(|i| arg(i).map(|v| rust_string(&v))).collect();
                        attrs.push(format!("one_of([{}])", values?.join(", ")));
                    }
                    "exists" => {
                        let target = self.model_of_table(&arg(0)?)?;
                        let column = rule.args.get(1).map(|_| arg(1)).transpose()?.unwrap_or_else(|| field.clone());
                        let (target_field, _) = self.column(&target, &column)?;
                        attrs.push(format!("exists(crate::models::{target}::{target_field})"));
                    }
                    "unique" => {
                        let target = self.model_of_table(&arg(0)?)?;
                        let column = rule.args.get(1).map(|_| arg(1)).transpose()?.unwrap_or_else(|| field.clone());
                        let (target_field, _) = self.column(&target, &column)?;
                        let mut chain = format!("Rule::unique(crate::models::{target}::{target_field})");
                        if let Some(ignore) = rule.args.get(2) {
                            let id_column = rule.args.get(3).map(|_| arg(3)).transpose()?.unwrap_or_else(|| "id".into());
                            let target_key = self.schema.model(&target).map(|m| m.key.clone()).unwrap_or_default();
                            if id_column != target_key {
                                return Err(Gap::Unsupported(format!("{name} unique ignores by {id_column}")));
                            }
                            match ignore.as_slice() {
                                [Part::Text(t)] if t == "NULL" => {}
                                [part] => {
                                    let (code, bound_use) = self.part(part)?;
                                    needs_bound |= bound_use;
                                    let _ = write!(chain, ".ignore({code})");
                                }
                                _ => return Err(Gap::Unsupported(format!("{name} unique ignore value"))),
                            }
                        }
                        for i in (4..rule.args.len()).step_by(2) {
                            let where_column = arg(i)?;
                            let (where_field, _) = self.column(&target, &where_column)?;
                            let value = match rule.args.get(i + 1).map(Vec::as_slice) {
                                Some([part]) => {
                                    let (code, bound_use) = self.part(part)?;
                                    needs_bound |= bound_use;
                                    code
                                }
                                _ => return Err(Gap::Unsupported(format!("{name} unique where value"))),
                            };
                            let _ = write!(chain, ".filter(crate::models::{target}::{where_field}.eq({value}))");
                        }
                        if rule.args.len() <= 2 {
                            attrs.push(format!("unique(crate::models::{target}::{target_field})"));
                        } else {
                            dynamic.push((field.clone(), chain));
                        }
                    }
                    other => return Err(Gap::Unbound(format!("validation rule {other} on {name}::{field}"))),
                }
            }
            let mut ty = ty;
            if names.contains(&"nullable") {
                ty = format!("Option<{ty}>");
            }
            if names.contains(&"sometimes") {
                ty = format!("laravel::validation::Sometimes<{ty}>");
            }
            if let Some(invalid) = invalid {
                attrs.push(format!("invalid = {}", rust_string(invalid)));
            }
            let validate = if attrs.is_empty() { String::new() } else { format!("    #[validate({})]\n", attrs.join(", ")) };
            fields.push(format!("{validate}    pub {}: {ty},", ident(field)));
        }
        let rules_attr = if dynamic.is_empty() { String::new() } else { ", rules = Self::rules".to_owned() };
        let mut code = format!(
            "#[laravel::input(fills = crate::models::{model})]\n#[validate(anyone{rules_attr})]\npub struct {name} {{\n{}\n}}\n",
            fields.join("\n")
        );
        if !dynamic.is_empty() {
            let mut body = Vec::new();
            if needs_bound {
                let (param, bound_model) = bound.ok_or_else(|| Gap::Unsupported(format!("{name} reads a route model on a route without one")))?;
                body.push(format!("let {}: crate::models::{bound_model} = request.model({}).await?;", ident(param), rust_string(param)));
            }
            let mut fields = Vec::new();
            for (field, chain) in &dynamic {
                fields.push(format!(".field({}, [{chain}])", rust_string(field)));
            }
            body.push(format!("Ok(rules{})", fields.join("")));
            let request = if needs_bound { "request" } else { "_request" };
            let _ = write!(
                code,
                "\nimpl {name} {{\n    async fn rules(&self, {request}: &Request, rules: laravel::validation::Rules) -> laravel::Result<laravel::validation::Rules> {{\n        use laravel::validation::{{DatabaseRules as _, Rule}};\n        {}\n    }}\n}}\n",
                body.join("\n        ")
            );
        }
        Ok(Input { name, code, keys })
    }

    fn part(&self, part: &Part) -> Lowered<(String, bool)> {
        match part {
            Part::Text(t) => Ok((rust_string(t), false)),
            Part::Input(field) => Ok((format!("self.{}.clone()", ident(field)), false)),
            Part::Bound(param, field) => Ok((format!("{}.{}", ident(param), ident(field)), true)),
        }
    }

    pub fn observer_gap(&self, model: &str, events: &[&str]) -> Lowered<()> {
        let path = self.classes_path(model);
        let source = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(start) = source.find("#[ObservedBy([") else { return Ok(()) };
        let rest = &source[start + "#[ObservedBy([".len()..];
        let observer = rest.split(['\u{3a}', ']', ',']).next().unwrap_or_default().trim().to_owned();
        let model_class = self.classes.load(&format!("App\\Models\\{model}")).unwrap_or_default();
        let observer_fqcn = php::resolve(&model_class, &observer);
        let class = self.classes.load(&observer_fqcn).ok_or_else(|| Gap::Unbound(observer_fqcn.clone()))?;
        let listened = listened_events(self.classes, self.probe);
        for event in events {
            let Some(method) = class.methods.iter().find(|m| m.name == *event) else { continue };
            for stmt in &method.body {
                let Stmt::Expr(Expr::Call(name, args)) = stmt else {
                    return Err(Gap::Unbound(format!("{}::{event} does more than dispatch events", class.name)));
                };
                let [Arg { value: Expr::New(event_class, _), .. }] = args.as_slice() else {
                    return Err(Gap::Unbound(format!("{}::{event} does more than dispatch events", class.name)));
                };
                if name != "event" {
                    return Err(Gap::Unbound(format!("{}::{event} calls {name}", class.name)));
                }
                let fqcn = php::resolve(&class, event_class);
                if listened.contains(&fqcn) {
                    return Err(Gap::Unbound(format!("{fqcn} from {}::{event} has listeners", class.name)));
                }
            }
        }
        Ok(())
    }

    fn classes_path(&self, model: &str) -> std::path::PathBuf {
        let source = self.probe.models.iter().find(|m| m.short == model).and_then(|m| m.source.as_ref()).map(|s| s.file.clone());
        std::path::PathBuf::from(source.unwrap_or_default())
    }

    pub fn audit_columns(&self, model: &str, created: bool) -> Lowered<Vec<(String, String, Ty)>> {
        let probe = self.probe.models.iter().find(|m| m.short == model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
        let table = self.tables.get(&probe.table).ok_or_else(|| Gap::Unbound(probe.table.clone()))?;
        let live: Vec<String> = self
            .probe
            .schema
            .iter()
            .find(|t| t.name == probe.table)
            .map(|t| t.columns.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_else(|| table.columns.iter().map(|c| c.name.clone()).collect());
        let excluded = |prop: &str| -> Vec<String> {
            self.classes
                .property(&format!("App\\Models\\{model}"), prop)
                .and_then(|e| php::strings(&e))
                .unwrap_or_default()
        };
        if !excluded("auditInclude").is_empty() {
            return Err(Gap::Unsupported(format!("{model}::$auditInclude")));
        }
        let exclude = excluded("auditExclude");
        let mut out = Vec::new();
        for column in &live {
            if exclude.contains(column) || (probe.timestamps && (column == "created_at" || column == "updated_at")) {
                continue;
            }
            let (field, ty) = self.column(model, column)?;
            let _ = created;
            out.push((column.clone(), field, ty));
        }
        Ok(out)
    }

    pub fn auditable(&self, model: &str) -> bool {
        self.probe
            .models
            .iter()
            .find(|m| m.short == model)
            .is_some_and(|m| m.traits.iter().any(|t| t == "OwenIt\\Auditing\\Auditable"))
    }
}

pub fn raw_value(var: &str, field: &str, ty: &Ty, stored: crate::probe::Stored) -> Lowered<String> {
    let optional = matches!(ty, Ty::Opt(_));
    let place = format!("{var}.{field}");
    let wrap = |w: &str| if optional { format!("{place}.as_ref().map({w}).attribute()") } else { format!("{w}(&{place}).attribute()") };
    Ok(match ty.base() {
        Ty::Timestamp => wrap("json_api::RawTime"),
        Ty::Date => wrap("json_api::RawDate"),
        Ty::Decimal => match stored.scale {
            Some(places) if optional => format!("{place}.as_ref().map(|value| json_api::Scaled(value, {places})).attribute()"),
            Some(places) => format!("json_api::Scaled(&{place}, {places}).attribute()"),
            None => wrap("json_api::Number"),
        },
        Ty::Bool if stored.native_bool => format!("(&{place}).attribute()"),
        Ty::Bool => if optional { format!("{place}.map(json_api::Flag).attribute()") } else { format!("json_api::Flag({place}).attribute()") },
        Ty::Json => wrap("json_api::RawJson"),
        Ty::Int(_) | Ty::Float | Ty::Str | Ty::Uuid => format!("(&{place}).attribute()"),
        Ty::Enum(_) if optional => format!("{place}.map(|value| serde_json::Value::from(value.value())).unwrap_or_default()"),
        Ty::Enum(_) => format!("serde_json::Value::from({place}.value())"),
        Ty::Other(t) if t.starts_with("MorphType<") => format!("(&{place}).attribute()"),
        other => return Err(Gap::Untyped(format!("no raw audit value for {other}"))),
    })
}

fn listened_events(classes: &Classes, probe: &Probe) -> Vec<String> {
    let mut out = Vec::new();
    for listener in &probe.listeners {
        let Some(class) = classes.load(&listener.class) else { continue };
        for method in &class.methods {
            if !(method.name.starts_with("handle") || method.name == "__invoke") {
                continue;
            }
            if let Some(ty) = method.params.first().and_then(|p| p.ty.as_deref()) {
                for t in ty.split('|') {
                    out.push(php::resolve(&class, t.trim_start_matches('?')));
                }
            }
        }
    }
    out
}

fn rules_of(value: &Expr, bound: Option<(&str, &str)>) -> Option<Vec<Rule>> {
    let pieces: Vec<Vec<Part>> = match value {
        Expr::Array(items) => items.iter().map(|(k, v)| if k.is_some() { None } else { parts(v, bound) }).collect::<Option<_>>()?,
        other => {
            let all = parts(other, bound)?;
            let mut out = vec![Vec::new()];
            for part in all {
                match part {
                    Part::Text(t) => {
                        let mut first = true;
                        for piece in t.split('|') {
                            if !first {
                                out.push(Vec::new());
                            }
                            first = false;
                            if !piece.is_empty() {
                                out.last_mut()?.push(Part::Text(piece.to_owned()));
                            }
                        }
                    }
                    dynamic => out.last_mut()?.push(dynamic),
                }
            }
            out
        }
    };
    let mut rules = Vec::new();
    for piece in pieces {
        let mut name = String::new();
        let mut args: Vec<Vec<Part>> = Vec::new();
        let mut in_args = false;
        for part in piece {
            match part {
                Part::Text(t) => {
                    let mut text = t.as_str();
                    if !in_args {
                        match text.split_once(':') {
                            Some((n, rest)) => {
                                name = n.to_owned();
                                in_args = true;
                                args.push(Vec::new());
                                text = rest;
                            }
                            None => {
                                name.push_str(text);
                                continue;
                            }
                        }
                    }
                    let mut first = true;
                    for piece in text.split(',') {
                        if !first {
                            args.push(Vec::new());
                        }
                        first = false;
                        if !piece.is_empty() {
                            args.last_mut()?.push(Part::Text(piece.to_owned()));
                        }
                    }
                }
                dynamic => {
                    if !in_args {
                        return None;
                    }
                    args.last_mut()?.push(dynamic);
                }
            }
        }
        args.retain(|a| !a.is_empty());
        if !name.is_empty() {
            rules.push(Rule { name, args });
        }
    }
    Some(rules)
}

fn parts(e: &Expr, bound: Option<(&str, &str)>) -> Option<Vec<Part>> {
    match e {
        Expr::Str(s) => Some(vec![Part::Text(s.clone())]),
        Expr::Binary(op, a, b) if op == "." => {
            let mut out = parts(a, bound)?;
            out.extend(parts(b, bound)?);
            Some(out)
        }
        Expr::Method(recv, name, args) if is_this(recv) && name == "input" => match args.as_slice() {
            [Arg { value: Expr::Str(field), .. }] => Some(vec![Part::Input(field.clone())]),
            _ => None,
        },
        Expr::Prop(recv, field, _) => {
            let param = match &**recv {
                Expr::Method(this, route, args) if is_this(this) && route == "route" => match args.as_slice() {
                    [Arg { value: Expr::Str(p), .. }] => p.clone(),
                    _ => return None,
                },
                Expr::Method(inner, parameter, args) if parameter == "parameter" => match (&**inner, args.as_slice()) {
                    (Expr::Method(this, route, none), [Arg { value: Expr::Str(p), .. }]) if is_this(this) && route == "route" && none.is_empty() => p.clone(),
                    _ => return None,
                },
                _ => return None,
            };
            let (bound_param, _) = bound?;
            (bound_param == param).then(|| vec![Part::Bound(param, field.clone())])
        }
        _ => None,
    }
}
