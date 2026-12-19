use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::super::lower::{Gap, Signature};
use super::super::schema::{Rel, Schema};
use super::super::ty::Ty;
use crate::naming::{ident, rust_string};

#[derive(Debug, Clone, PartialEq)]
pub enum T {
    Str,
    Int,
    Float,
    Bool,
    Html,
    Attrs,
    Loop,
    Time,
    Date,
    Decimal,
    ViewName,
    Model(String, usize),
    List(Box<T>),
    Map(Box<T>),
    Opt(Box<T>),
    Mixed,
}

impl T {
    pub fn base(&self) -> &T {
        match self {
            T::Opt(inner) => inner.base(),
            other => other,
        }
    }

    pub fn from_ty(ty: &Ty) -> Option<T> {
        Some(match ty {
            Ty::Bool => T::Bool,
            Ty::Int(_) => T::Int,
            Ty::Float => T::Float,
            Ty::Str | Ty::StrRef | Ty::Ulid | Ty::Uuid | Ty::Ip | Ty::Enum(_) => T::Str,
            Ty::Decimal => T::Decimal,
            Ty::Timestamp | Ty::Zoned => T::Time,
            Ty::Date => T::Date,
            Ty::Opt(inner) => T::Opt(Box::new(T::from_ty(inner)?)),
            Ty::List(inner) => T::List(Box::new(T::from_ty(inner)?)),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub enum Source {
    Root,
    Fixed(String),
    Field(String, Ty),
    Decimal(String, i64, bool),
    Relation(Rel),
    Accessor(Signature, bool),
    Settings,
    Setting(String, bool),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub source: Source,
    pub ty: T,
    pub children: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub roots: BTreeMap<String, usize>,
    pub used: std::collections::BTreeSet<String>,
}

impl Tree {
    pub fn add(&mut self, parent: Option<usize>, key: &str, source: Source, ty: T) -> usize {
        if let Some(existing) = match parent {
            Some(p) => self.nodes[p].children.get(key).copied(),
            None => self.roots.get(key).copied(),
        } {
            return existing;
        }
        let id = self.nodes.len();
        self.nodes.push(Node { source, ty, children: BTreeMap::new() });
        match parent {
            Some(p) => {
                self.nodes[p].children.insert(key.to_owned(), id);
            }
            None => {
                self.roots.insert(key.to_owned(), id);
            }
        }
        id
    }

    pub fn root(&mut self, name: &str, ty: T) -> T {
        let id = self.add(None, name, Source::Root, ty.clone());
        retarget(&self.nodes[id].ty.clone(), id)
    }
}

pub fn retarget(ty: &T, id: usize) -> T {
    match ty {
        T::Model(name, _) => T::Model(name.clone(), id),
        T::List(inner) => T::List(Box::new(retarget(inner, id))),
        T::Opt(inner) => T::Opt(Box::new(retarget(inner, id))),
        other => other.clone(),
    }
}

pub struct Emitted {
    pub code: String,
    pub structs: usize,
}

pub fn emit(view: &str, tree: &Tree, schema: &Schema) -> Result<Emitted, Gap> {
    let name = struct_name(view);
    let mut out = Emitter { tree, schema, code: String::new(), structs: 0 };
    let mut fields = Vec::new();
    let mut params = Vec::new();
    let mut inits = Vec::new();
    let mut needs_user = false;
    for (key, &id) in &tree.roots {
        let node = &tree.nodes[id];
        if !tree.used.contains(key) && !matches!(node.source, Source::Settings) {
            continue;
        }
        let field = ident(&crate::naming::snake(key));
        let (ty, param, init) = match (&node.source, node.ty.base()) {
            (Source::Fixed(value), _) => ("String".to_owned(), None, format!("{}.to_owned()", rust_string(value))),
            (Source::Settings, _) => {
                let ty = format!("{name}Settings");
                out.settings(&ty, id)?;
                (ty.clone(), None, format!("{ty}::load().await?"))
            }
            (_, T::Model(model, _)) => {
                let ty = format!("{name}{}", struct_name(key));
                out.model(&ty, model, id)?;
                needs_user |= out.needs_user(id);
                let path = schema.path(model);
                match &node.ty {
                    T::Opt(_) => (
                        format!("Option<{ty}>"),
                        Some(format!("{field}: Option<&{path}>")),
                        format!("match {field} {{ Some(m) => Some({ty}::load(m, {user}).await?), None => None }}", user = user_arg(out.needs_user(id))),
                    ),
                    _ => (ty.clone(), Some(format!("{field}: &{path}")), format!("{ty}::load({field}, {}).await?", user_arg(out.needs_user(id)))),
                }
            }
            (_, T::List(inner)) => {
                let T::Model(model, _) = inner.base() else {
                    let rust = rust_ty(&node.ty).ok_or_else(|| Gap::Untyped(format!("${key}")))?;
                    fields.push(format!("    pub {field}: {rust},"));
                    params.push(format!("{field}: {rust}"));
                    inits.push(field.clone());
                    continue;
                };
                let ty = format!("{name}{}", struct_name(&singular(key)));
                out.model(&ty, model, id)?;
                needs_user |= out.needs_user(id);
                let path = schema.path(model);
                (
                    format!("Vec<{ty}>"),
                    Some(format!("{field}: &[{path}]")),
                    format!("{{ let mut all = Vec::new(); for m in {field} {{ all.push({ty}::load(m, {}).await?); }} all }}", user_arg(out.needs_user(id))),
                )
            }
            _ => {
                let rust = rust_ty(&node.ty).ok_or_else(|| Gap::Untyped(format!("${key}")))?;
                fields.push(format!("    pub {field}: {rust},"));
                params.push(format!("{field}: {rust}"));
                inits.push(field.clone());
                continue;
            }
        };
        fields.push(format!("    pub {field}: {ty},"));
        if let Some(param) = param {
            params.push(param);
        }
        inits.push(format!("{field}: {init}"));
    }
    if needs_user {
        params.push("auth_user: Option<&crate::models::User>".into());
    }
    let mut code = format!("#[derive(Debug, Clone, serde::Serialize)]\npub struct {name} {{\n{}\n}}\n\n", fields.join("\n"));
    let _ = write!(
        code,
        "impl {name} {{\n    pub const VIEW: &str = {};\n\n    pub async fn load({}) -> laravel::Result<Self> {{\n        Ok(Self {{ {} }})\n    }}\n}}\n",
        rust_string(view),
        params.join(", "),
        inits.join(", ")
    );
    code.push_str(&out.code);
    Ok(Emitted { code, structs: out.structs + 1 })
}

struct Emitter<'a> {
    tree: &'a Tree,
    schema: &'a Schema,
    code: String,
    structs: usize,
}

impl Emitter<'_> {
    fn needs_user(&self, id: usize) -> bool {
        self.tree.nodes[id].children.values().any(|&c| match &self.tree.nodes[c].source {
            Source::Accessor(sig, _) => sig.ambient,
            _ => self.needs_user(c),
        })
    }

    fn settings(&mut self, name: &str, id: usize) -> Result<(), Gap> {
        let mut fields = Vec::new();
        let mut inits = Vec::new();
        for (key, &child) in &self.tree.nodes[id].children {
            let Source::Setting(setting, flag) = &self.tree.nodes[child].source else { continue };
            let field = ident(&crate::naming::snake(key));
            let (ty, read) = if *flag { ("Option<bool>", "flag") } else { ("Option<String>", "text") };
            fields.push(format!("    pub {field}: {ty},"));
            inits.push(format!("{field}: crate::settings::{read}({}).await?", rust_string(setting)));
        }
        self.structs += 1;
        let _ = write!(
            self.code,
            "\n#[derive(Debug, Clone, serde::Serialize)]\npub struct {name} {{\n{}\n}}\n\nimpl {name} {{\n    pub async fn load() -> laravel::Result<Self> {{\n        Ok(Self {{ {} }})\n    }}\n}}\n",
            fields.join("\n"),
            inits.join(", ")
        );
        Ok(())
    }

    fn model(&mut self, name: &str, model: &str, id: usize) -> Result<(), Gap> {
        let path = self.schema.path(model);
        let mut fields = Vec::new();
        let mut lets = Vec::new();
        let mut inits = Vec::new();
        for (key, &child) in &self.tree.nodes[id].children {
            let node = &self.tree.nodes[child];
            let field = ident(&crate::naming::snake(key));
            match &node.source {
                Source::Field(rust, ty) => {
                    fields.push(format!("    pub {field}: {ty},"));
                    inits.push(if ty.is_copy() { format!("{field}: m.{rust}") } else { format!("{field}: m.{rust}.clone()") });
                }
                Source::Decimal(rust, places, optional) => {
                    let format = |value: &str| format!("crate::support::number_format({value}, {places}, \".\", \"\")");
                    if *optional {
                        fields.push(format!("    pub {field}: Option<String>,"));
                        inits.push(format!("{field}: m.{rust}.as_ref().map(|v| {})", format("v")));
                    } else {
                        fields.push(format!("    pub {field}: String,"));
                        inits.push(format!("{field}: {}", format(&format!("&m.{rust}"))));
                    }
                }
                Source::Accessor(sig, display) => {
                    let args = if sig.ambient { "auth_user" } else { "" };
                    if !sig.params.is_empty() {
                        return Err(Gap::Unsupported(format!("accessor {model}::{} takes arguments", sig.name)));
                    }
                    if sig.ambient_request {
                        return Err(Gap::Unsupported(format!("accessor {model}::{} reads the request", sig.name)));
                    }
                    let call = format!("m.{}({args}){}", sig.name, if sig.is_async { ".await?" } else if sig.fallible { "?" } else { "" });
                    let (ty, value) = if *display { ("String".to_owned(), format!("{call}.to_string()")) } else { (sig.ret.to_string(), call) };
                    fields.push(format!("    pub {field}: {ty},"));
                    inits.push(format!("{field}: {value}"));
                }
                Source::Relation(rel) => {
                    let child_name = format!("{name}{}", struct_name(key));
                    self.model(&child_name, &rel.related, child)?;
                    let related = &rel.field;
                    let (helper, query) = match rel.kind.as_str() {
                        "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough" => ("relation_list", "get"),
                        "BelongsTo" if !rel.nullable => ("relation", "first_or_fail"),
                        _ => ("relation", "first"),
                    };
                    lets.push(format!(
                        "let {related} = crate::support::{helper}(m.{related}.try_loaded(), m.{related}().{query}()).await?;"
                    ));
                    match (helper, &node.ty) {
                        ("relation_list", _) => {
                            fields.push(format!("    pub {field}: Vec<{child_name}>,"));
                            inits.push(format!(
                                "{field}: {{ let mut all = Vec::new(); for item in &{related} {{ all.push({child_name}::load(item, auth_user).await?); }} all }}"
                            ));
                        }
                        (_, T::Opt(_)) => {
                            fields.push(format!("    pub {field}: Option<{child_name}>,"));
                            inits.push(format!(
                                "{field}: match &{related} {{ Some(item) => Some({child_name}::load(item, auth_user).await?), None => None }}"
                            ));
                        }
                        _ => {
                            fields.push(format!("    pub {field}: {child_name},"));
                            inits.push(format!("{field}: {child_name}::load(&{related}, auth_user).await?"));
                        }
                    }
                }
                _ => return Err(Gap::Unsupported(format!("{key} read on {model}"))),
            }
        }
        self.structs += 1;
        let body = if lets.is_empty() { String::new() } else { format!("{}\n        ", lets.join("\n        ")) };
        let _ = write!(
            self.code,
            "\n#[derive(Debug, Clone, serde::Serialize)]\npub struct {name} {{\n{}\n}}\n\nimpl {name} {{\n    #[allow(unused_variables)]\n    pub async fn load(m: &{path}, auth_user: Option<&crate::models::User>) -> laravel::Result<Self> {{\n        {body}Ok(Self {{ {} }})\n    }}\n}}\n",
            fields.join("\n"),
            inits.join(", ")
        );
        Ok(())
    }
}

fn user_arg(needed: bool) -> &'static str {
    if needed { "auth_user" } else { "None" }
}

fn rust_ty(ty: &T) -> Option<String> {
    Some(match ty {
        T::Str | T::ViewName => "String".into(),
        T::Int => "i64".into(),
        T::Float => "f64".into(),
        T::Bool => "bool".into(),
        T::Html => "String".into(),
        T::Time => "laravel::time::Timestamp".into(),
        T::Date => "laravel::time::civil::Date".into(),
        T::Decimal => "laravel::numeric::Decimal".into(),
        T::Opt(inner) => format!("Option<{}>", rust_ty(inner)?),
        T::List(inner) => format!("Vec<{}>", rust_ty(inner)?),
        _ => return None,
    })
}

pub fn struct_name(view: &str) -> String {
    view.split(['.', ':', '-', '_', '/'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

fn singular(word: &str) -> String {
    word.strip_suffix("ies")
        .map(|w| format!("{w}y"))
        .or_else(|| word.strip_suffix('s').map(str::to_owned))
        .unwrap_or_else(|| word.to_owned())
}
