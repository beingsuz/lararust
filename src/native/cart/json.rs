use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use crate::naming::{ident, rust_string};

pub struct Shape {
    pub model: String,
    pub column: String,
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

fn sources(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "php")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            out.push(text);
        }
    }
}

fn studly(text: &str) -> String {
    text.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

static SHAPES: std::sync::Mutex<BTreeMap<(String, String), String>> = std::sync::Mutex::new(BTreeMap::new());

pub fn remember(shapes: &[Shape]) {
    let mut known = SHAPES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for s in shapes {
        known.insert((s.model.clone(), s.column.clone()), s.name.clone());
    }
}

thread_local! {
    static BYPASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn bypass(on: bool) -> bool {
    BYPASS.with(|b| b.replace(on))
}

pub fn shaped(model: &str, column: &str) -> Option<String> {
    if BYPASS.with(std::cell::Cell::get) {
        return None;
    }
    SHAPES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&(model.to_owned(), column.to_owned())).cloned()
}

pub fn infer(php_app: &Path, schema: &Schema) -> Vec<Shape> {
    let mut files = Vec::new();
    sources(&php_app.join("app"), &mut files);
    let re = |p: &str| regex::Regex::new(p).expect("regex");
    let writes = re(r"'(\w+)'\s*=>\s*([^,\n\]]+)");
    let mut shapes = Vec::new();
    for info in schema.models.values().filter(|m| m.is_model) {
        for (column, (_, ty)) in &info.fields {
            if ty.base() != &Ty::Json || schema.models.values().any(|m| m.relations.contains_key(column)) {
                continue;
            }
            let col = regex::escape(column);
            let mut keys: Vec<String> = Vec::new();
            for text in &files {
                for c in re(&format!(r"foreach \(\$\w+->{col} as \$(\w+)\)")).captures_iter(text) {
                    for k in re(&format!(r"\${}\??->(\w+)", &c[1])).captures_iter(text) {
                        keys.push(k[1].to_owned());
                    }
                }
                for c in re(&format!(r"\$(\w+) = \(object\) collect\(\$\w+->{col}\)->firstWhere\('(\w+)'")).captures_iter(text) {
                    keys.push(c[2].to_owned());
                    for k in re(&format!(r"\${}\??->(\w+)", &c[1])).captures_iter(text) {
                        keys.push(k[1].to_owned());
                    }
                }
                for c in re(&format!(r"array_column\(\$\w+->{col},\s*'(\w+)'(?:,\s*'(\w+)')?")).captures_iter(text) {
                    keys.extend(c.iter().skip(1).flatten().map(|m| m.as_str().to_owned()));
                }
            }
            let named = re(r"'(\w+)'\s*=>");
            let read: Vec<String> = keys.clone();
            for text in &files {
                for block in object_literals(text) {
                    let inner: Vec<String> = named.captures_iter(block).map(|k| k[1].to_owned()).collect();
                    if !read.is_empty() && read.iter().all(|k| inner.contains(k)) {
                        keys.extend(inner);
                    }
                }
            }
            keys.retain(|k| k != "exists");
            keys.sort();
            keys.dedup();
            if keys.is_empty() {
                continue;
            }
            let mut fields = Vec::new();
            for key in &keys {
                let mut sources: Vec<String> = Vec::new();
                for text in &files {
                    if !text.contains(&format!("'{}'", keys[0])) {
                        continue;
                    }
                    for c in writes.captures_iter(text) {
                        if &c[1] == key {
                            sources.push(c[2].trim().to_owned());
                        }
                    }
                }
                let props: Vec<Option<String>> = sources
                    .iter()
                    .map(|s| re(r"^\$\w+->(\w+)$").captures(s).map(|c| c[1].to_owned()))
                    .collect();
                let ty = match props.first() {
                    Some(Some(prop)) if props.iter().all(|p| p.as_deref() == Some(prop.as_str())) => super::hints::mode(schema, prop),
                    _ => None,
                };
                fields.push((key.clone(), ty.map(|t| t.base().clone()).filter(|t| matches!(t, Ty::Int(_) | Ty::Str | Ty::Bool)).unwrap_or(Ty::Str)));
            }
            let singular = column.strip_suffix('s').unwrap_or(column);
            shapes.push(Shape { model: info.name.clone(), column: column.clone(), name: format!("{}{}", info.name, studly(singular)), fields });
        }
    }
    shapes
}

pub fn register(schema: &mut Schema, shapes: &[Shape]) {
    for shape in shapes {
        let mut info = ModelInfo { name: shape.name.clone(), dir: "app/Models".into(), plain: true, ..Default::default() };
        for (key, ty) in &shape.fields {
            info.fields.insert(key.clone(), (ident(key), Ty::Opt(Box::new(ty.clone()))));
        }
        schema.models.insert(shape.name.clone(), info);
    }
}

pub fn emit(shapes: &[Shape]) -> String {
    let mut code = String::new();
    for shape in shapes {
        let _ = writeln!(code, "#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]\npub struct {} {{", shape.name);
        for (key, ty) in &shape.fields {
            let rust = match ty {
                Ty::Int(k) => (*k).to_owned(),
                Ty::Bool => "bool".into(),
                _ => "String".into(),
            };
            let _ = writeln!(code, "    #[serde(default, deserialize_with = \"crate::support::lenient\", rename = {})]", rust_string(key));
            let _ = writeln!(code, "    pub {}: Option<{rust}>,", ident(key));
        }
        let _ = writeln!(code, "}}\n");
    }
    code
}

pub fn shaped_column_anywhere(column: &str) -> Option<String> {
    let known = SHAPES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut found = known.iter().filter(|((_, c), _)| c == column).map(|(_, s)| s.clone());
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn object_literals(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("(object) [") {
        let body = &rest[at + "(object) [".len()..];
        let mut depth = 1;
        let mut end = None;
        for (i, c) in body.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        out.push(&body[..end]);
        rest = &body[end..];
    }
    out
}
