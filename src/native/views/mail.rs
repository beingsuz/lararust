use std::collections::BTreeMap;
use std::path::Path;

use super::super::ast::{self, Arg, Expr, Method, Stmt};
use super::super::lower::Gap;
use super::super::schema::Schema;
use super::blade;
use super::expr::Sigs;

pub const PARTS: &[&str] = &["subject", "body", "in_app_title", "in_app_body", "in_app_url"];

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Model(String),
    Models(String),
    Str,
    Bool,
}

#[derive(Debug)]
pub struct Notification {
    pub key: String,
    pub parts: BTreeMap<String, String>,
    pub data: Result<BTreeMap<String, Data>, Gap>,
}

pub fn stored_settings(php_app: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for name in ["mail_header", "mail_footer"] {
        if let Ok(source) = std::fs::read_to_string(php_app.join("database/seeders/data").join(name)) {
            out.insert(format!("settings.{name}"), source);
        }
    }
    out
}

pub fn notifications(php_app: &Path, schema: &Schema, sigs: &Sigs) -> Vec<Notification> {
    let Ok(source) = std::fs::read_to_string(php_app.join("database/seeders/EmailTemplateSeeder.php")) else { return Vec::new() };
    let Some(class) = ast::parse_class(&source) else { return Vec::new() };
    let Some(Expr::Array(items)) = class.consts.iter().find(|c| c.name == "mapping").map(|c| c.value.clone()) else { return Vec::new() };
    let senders = senders(php_app, schema, sigs);
    let mut out = Vec::new();
    for (key, value) in items {
        let (Some(Expr::Str(key)), Expr::Array(fields)) = (key, value) else { continue };
        let mut parts = BTreeMap::new();
        for (field, value) in fields {
            if let (Some(Expr::Str(field)), Expr::Str(text)) = (field, value)
                && PARTS.contains(&field.as_str())
            {
                parts.insert(field, text);
            }
        }
        let data = senders.get(&key).cloned().unwrap_or_else(|| Err(Gap::Unbound(format!("no NotificationHelper sender for {key}"))));
        out.push(Notification { key, parts, data });
    }
    out
}

type Typed = Result<BTreeMap<String, Data>, Gap>;

fn senders(php_app: &Path, schema: &Schema, sigs: &Sigs) -> BTreeMap<String, Typed> {
    let mut out = BTreeMap::new();
    let Ok(source) = std::fs::read_to_string(php_app.join("app/Helpers/NotificationHelper.php")) else { return out };
    let Some(class) = ast::parse_class(&source) else { return out };
    let data_index: BTreeMap<String, usize> = class
        .methods
        .iter()
        .filter_map(|m| Some((m.name.clone(), m.params.iter().position(|p| p.name == "data")?)))
        .collect();
    let external = external_data(php_app, schema, sigs, &data_index);
    for method in &class.methods {
        for stmt in &method.body {
            let Stmt::Expr(Expr::Static(scope, name, args)) = stmt else { continue };
            if scope != "self" {
                continue;
            }
            let keys: Vec<String> = match args.iter().position(|_| true).and_then(|_| key_arg(name, args, method, &class.methods)) {
                Some(keys) => keys,
                None => continue,
            };
            let data = method_data(method, schema, sigs, external.get(&method.name));
            for key in keys {
                out.insert(key, data.clone());
            }
        }
    }
    out
}

fn key_arg(name: &str, args: &[Arg], method: &Method, all: &[Method]) -> Option<Vec<String>> {
    let target = all.iter().find(|m| m.name == name)?;
    let index = target.params.iter().position(|p| p.name.contains("Key") || p.name == "key")?;
    match args.get(index).map(|a| &a.value) {
        Some(Expr::Str(key)) if name == "sendNotification" => Some(vec![key.clone()]),
        Some(Expr::Var(var)) if name == "sendNotification" => {
            let param = method.params.iter().find(|p| p.name == *var)?;
            let mut keys = Vec::new();
            if let Some(Expr::Str(default)) = &param.default {
                keys.push(default.clone());
            }
            for caller in all {
                for stmt in &caller.body {
                    if let Stmt::Expr(Expr::Static(_, n, a)) = stmt
                        && n == &method.name
                        && let Some(Expr::Str(k)) = a.get(method.params.iter().position(|p| p.name == *var)?).map(|a| &a.value)
                        && !keys.contains(k)
                    {
                        keys.push(k.clone());
                    }
                }
            }
            Some(keys)
        }
        _ => None,
    }
}

fn method_data(method: &Method, schema: &Schema, sigs: &Sigs, external: Option<&Typed>) -> Typed {
    let params: BTreeMap<&str, &str> = method.params.iter().filter_map(|p| Some((p.name.as_str(), p.ty.as_deref()?))).collect();
    let mut data = BTreeMap::new();
    if method.params.iter().any(|p| p.name == "data") {
        match external {
            Some(Ok(keys)) => data.extend(keys.clone()),
            Some(Err(gap)) => return Err(gap.clone()),
            None => {}
        }
    }
    for stmt in &method.body {
        let Stmt::Expr(Expr::Assign(target, value)) = stmt else { continue };
        match (&**target, &**value) {
            (Expr::Var(v), Expr::Array(items)) if v == "data" => {
                for (k, e) in items {
                    let Some(Expr::Str(k)) = k else { continue };
                    data.insert(k.clone(), type_of(e, &params, schema, sigs)?);
                }
            }
            (Expr::Index(base, Some(key)), e) if matches!(&**base, Expr::Var(v) if v == "data") => {
                if let Expr::Str(k) = &**key {
                    data.insert(k.clone(), type_of(e, &params, schema, sigs)?);
                }
            }
            _ => {}
        }
    }
    Ok(data)
}

fn type_of(e: &Expr, params: &BTreeMap<&str, &str>, schema: &Schema, sigs: &Sigs) -> Result<Data, Gap> {
    match e {
        Expr::Var(v) => match params.get(v.as_str()) {
            Some(ty) if schema.model(ty).is_some_and(|m| m.is_model) => Ok(Data::Model((*ty).to_owned())),
            _ => Err(Gap::Untyped(format!("${v}"))),
        },
        Expr::Str(_) | Expr::Interp(_) => Ok(Data::Str),
        Expr::Prop(recv, name, _) => {
            let Data::Model(model) = type_of(recv, params, schema, sigs)? else { return Err(Gap::Untyped(format!("->{name}"))) };
            let info = schema.model(&model).ok_or_else(|| Gap::Untyped(model.clone()))?;
            if let Some(rel) = info.relation(name) {
                return Ok(match rel.kind.as_str() {
                    "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough" => Data::Models(rel.related.clone()),
                    _ => Data::Model(rel.related.clone()),
                });
            }
            if info.field(name).is_some() {
                return Ok(Data::Str);
            }
            let key = crate::naming::snake(name);
            if sigs.iter().any(|((m, _), (_, attr))| *m == model && attr.as_deref() == Some(key.as_str())) {
                return Ok(Data::Str);
            }
            Err(Gap::Untyped(format!("{model}->{name}")))
        }
        Expr::Method(_, name, _) if matches!(name.as_str(), "isNotEmpty" | "isEmpty" | "exists") => Ok(Data::Bool),
        Expr::Method(_, name, _) if matches!(name.as_str(), "format" | "ip" | "userAgent" | "toDateTimeString") || name.starts_with("get") && name.ends_with("Attribute") => {
            Ok(Data::Str)
        }
        Expr::Call(f, _) if matches!(f.as_str(), "url" | "route") => Ok(Data::Str),
        Expr::Static(c, m, _) if c.ends_with("URL") && m.ends_with("Route") => Ok(Data::Str),
        _ => Err(Gap::Untyped("notification data value".into())),
    }
}

fn external_data(php_app: &Path, schema: &Schema, sigs: &Sigs, data_index: &BTreeMap<String, usize>) -> BTreeMap<String, Typed> {
    let mut out: BTreeMap<String, Typed> = BTreeMap::new();
    let mut files = Vec::new();
    collect_php(&php_app.join("app"), &mut files);
    for file in files {
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        if file.ends_with("NotificationHelper.php") {
            continue;
        }
        for (i, _) in source.match_indices("NotificationHelper::") {
            let rest = &source[i + "NotificationHelper::".len()..];
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let Some(open) = rest.find('(') else { continue };
            let Some(close) = blade::balanced(&rest[open..]) else { continue };
            let call = format!("f{}", &rest[open..=open + close]);
            let Ok(Expr::Call(_, args)) = super::expr::parse(&call) else { continue };
            let Some(&index) = data_index.get(&name) else { continue };
            let typed = match args.get(index).map(|a| &a.value) {
                Some(Expr::Array(items)) => array_data(items, &source, i, schema, sigs),
                Some(Expr::Var(v)) => local_array(&source, i, v).map_or_else(|| Ok(BTreeMap::new()), |items| array_data(&items, &source, i, schema, sigs)),
                Some(_) => Ok(BTreeMap::new()),
                None => Ok(BTreeMap::new()),
            };
            let entry = out.entry(name).or_insert_with(|| Ok(BTreeMap::new()));
            match (entry.as_mut(), typed) {
                (Ok(existing), Ok(keys)) => {
                    for (k, v) in keys {
                        existing.entry(k).or_insert(v);
                    }
                }
                (Ok(_), Err(gap)) => *entry = Err(gap),
                (Err(_), _) => {}
            }
        }
    }
    out
}

fn array_data(items: &[(Option<Expr>, Expr)], source: &str, at: usize, schema: &Schema, sigs: &Sigs) -> Typed {
    let mut out = BTreeMap::new();
    let params = BTreeMap::new();
    for (k, v) in items {
        let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("notification data key".into())) };
        let ty = match v {
            Expr::Var(var) => {
                let assigned = local_value(source, at, var).ok_or_else(|| Gap::Untyped(format!("${var}")))?;
                type_of(&assigned, &params, schema, sigs)?
            }
            other => type_of(other, &params, schema, sigs)?,
        };
        out.insert(k.clone(), ty);
    }
    Ok(out)
}

fn local_value(source: &str, before: usize, var: &str) -> Option<Expr> {
    let head = &source[..before];
    let start = head.rfind(&format!("${var} = "))? + var.len() + 4;
    let end = start + source[start..].find(';')?;
    super::expr::parse(&source[start..end]).ok()
}

fn local_array(source: &str, before: usize, var: &str) -> Option<Vec<(Option<Expr>, Expr)>> {
    let head = &source[..before];
    let start = head.rfind(&format!("${var} = ["))?;
    let open = start + var.len() + 4;
    let text = &source[open..];
    let mut depth = 0i32;
    for (i, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    let Ok(Expr::Array(items)) = super::expr::parse(&text[..=i]) else { return None };
                    return Some(items);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn collect_php(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_php(&path, out);
        } else if path.extension().is_some_and(|e| e == "php") {
            out.push(path);
        }
    }
}
