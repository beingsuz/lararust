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
            Ty::Map(key, value) if key.is_str() => T::Map(Box::new(T::from_ty(value)?)),
            Ty::Json => T::Mixed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub enum Source {
    Root,
    Fixed,
    Field(String, Ty),
    Decimal(String, i64, bool),
    Relation(Rel),
    Query(Rel, String, String),
    RouteKey(super::super::ast::Expr),
    Accessor(Signature, bool),
    Settings,
    Setting(String, bool),
    Ambient,
    AmbientUser,
    AmbientValue,
    AmbientTheme,
    AmbientThemeKey(String),
    AmbientSeam(String),
    AmbientSession,
    AmbientSessionHas(String),
    AmbientSessionGet(String),
    Lowered(String, bool),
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
    pub templates: std::collections::BTreeSet<usize>,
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
    pub name: String,
    pub params: Vec<String>,
    pub needs_user: bool,
    pub needs_session: bool,
}

pub fn emit(view: &str, tree: &Tree, schema: &Schema) -> Result<Emitted, Gap> {
    let name = struct_name(view);
    let mut out = Emitter { tree, schema, code: String::new(), structs: 0 };
    let mut fields = Vec::new();
    let mut params = Vec::new();
    let mut keys = Vec::new();
    let mut inits = Vec::new();
    let mut needs_user = false;
    let mut needs_session = false;
    for (key, &id) in &tree.roots {
        let node = &tree.nodes[id];
        if matches!(node.source, Source::Fixed | Source::Ambient) || (!tree.used.contains(key) && !matches!(node.source, Source::Settings)) {
            continue;
        }
        let field = ident(&crate::naming::snake(key));
        let (ty, param, init) = match (&node.source, node.ty.base()) {
            (Source::Settings, _) => {
                let ty = format!("{name}Settings");
                out.settings(&ty, id)?;
                (ty.clone(), None, format!("{ty}::load().await?"))
            }
            (_, T::Model(model, _)) => {
                let ty = format!("{name}{}", struct_name(key));
                out.model(&ty, model, id)?;
                needs_user |= out.needs_user(id);
                needs_session |= out.needs_session(id);
                let path = schema.path(model);
                match &node.ty {
                    T::Opt(_) => (
                        format!("Option<{ty}>"),
                        Some(format!("{field}: Option<&{path}>")),
                        format!("match {field} {{ Some(m) => Some({ty}::load(m, {user}{session}).await?), None => None }}", user = user_arg(out.needs_user(id)), session = session_arg(out.needs_session(id))),
                    ),
                    _ => (ty.clone(), Some(format!("{field}: &{path}")), format!("{ty}::load({field}, {}{}).await?", user_arg(out.needs_user(id)), session_arg(out.needs_session(id)))),
                }
            }
            (_, T::List(inner)) => {
                let T::Model(model, _) = inner.base() else {
                    let rust = rust_ty(&node.ty).ok_or_else(|| Gap::Untyped(format!("${key}")))?;
                    fields.push(format!("    pub {field}: {rust},"));
                    params.push(format!("{field}: {rust}"));
                    keys.push(key.clone());
                    inits.push(field.clone());
                    continue;
                };
                let item = singular(key);
                let ty = if tree.roots.contains_key(&item) { format!("{name}{}Item", struct_name(&item)) } else { format!("{name}{}", struct_name(&item)) };
                out.model(&ty, model, id)?;
                needs_user |= out.needs_user(id);
                needs_session |= out.needs_session(id);
                let path = schema.path(model);
                (
                    format!("Vec<{ty}>"),
                    Some(format!("{field}: &[{path}]")),
                    format!("{{ let mut all = Vec::new(); for m in {field} {{ all.push({ty}::load(m, {}{}).await?); }} all }}", user_arg(out.needs_user(id)), session_arg(out.needs_session(id))),
                )
            }
            _ => {
                let rust = rust_ty(&node.ty).ok_or_else(|| Gap::Untyped(format!("${key}")))?;
                fields.push(format!("    pub {field}: {rust},"));
                params.push(format!("{field}: {rust}"));
                keys.push(key.clone());
                inits.push(field.clone());
                continue;
            }
        };
        fields.push(format!("    pub {field}: {ty},"));
        if let Some(param) = param {
            params.push(param);
            keys.push(key.clone());
        }
        inits.push(format!("{field}: {init}"));
    }
    if needs_user && !keys.iter().any(|k| k == "auth_user") {
        params.push("auth_user: Option<&crate::models::User>".into());
    }
    if needs_session {
        params.push("session: Option<&laravel::session::Session>".into());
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
    Ok(Emitted { code, structs: out.structs + 1, name, params: keys, needs_user, needs_session })
}

pub fn shape(tree: &Tree) -> String {
    let mut fields = Vec::new();
    for (key, &id) in &tree.roots {
        let node = &tree.nodes[id];
        if matches!(node.source, Source::Fixed | Source::Ambient) || (!tree.used.contains(key) && !matches!(node.source, Source::Settings)) {
            continue;
        }
        fields.push(format!("{}{}", crate::naming::snake(key), node_shape(tree, id)));
    }
    fields.join(";")
}

fn children_shape(tree: &Tree, id: usize) -> String {
    tree.nodes[id].children.iter().map(|(k, &c)| format!("{}{}", crate::naming::snake(k), node_shape(tree, c))).collect::<Vec<_>>().join(";")
}

fn node_shape(tree: &Tree, id: usize) -> String {
    let node = &tree.nodes[id];
    let optional = |s: String, ty: &T| if matches!(ty, T::Opt(_)) { format!("{s}?") } else { s };
    if matches!(node.source, Source::Settings) {
        return format!("{{{}}}", children_shape(tree, id));
    }
    if tree.templates.contains(&id) {
        return optional(":tpl".into(), &node.ty);
    }
    let base = match node.ty.base() {
        T::Model(..) => format!("{{{}}}", children_shape(tree, id)),
        T::List(inner) => match inner.base() {
            T::Model(..) => format!("[{}]", children_shape(tree, id)),
            other => format!("[{}]", leaf_shape(other)),
        },
        other => leaf_shape(other),
    };
    optional(base, &node.ty)
}

fn leaf_shape(ty: &T) -> String {
    match ty {
        T::Int => ":int",
        T::Float => ":float",
        T::Bool => ":bool",
        T::Time | T::Date => ":time",
        T::Html => ":html",
        _ => "",
    }
    .into()
}

struct Emitter<'a> {
    tree: &'a Tree,
    schema: &'a Schema,
    code: String,
    structs: usize,
}

impl Emitter<'_> {
    fn needs_session(&self, id: usize) -> bool {
        self.tree.nodes[id].children.values().any(|&c| match &self.tree.nodes[c].source {
            Source::Lowered(_, session) => *session,
            Source::Accessor(sig, _) => sig.ambient_session,
            _ => self.needs_session(c),
        })
    }

    fn needs_user(&self, id: usize) -> bool {
        self.tree.nodes[id].children.values().any(|&c| match &self.tree.nodes[c].source {
            Source::Accessor(sig, _) => sig.ambient,
            Source::Lowered(code, _) => code.contains("auth_user"),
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
                    let args = [sig.ambient.then_some("auth_user"), sig.ambient_session.then_some("session")].into_iter().flatten().collect::<Vec<_>>().join(", ");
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
                Source::Lowered(code, _) => {
                    let rust = rust_ty(&node.ty).ok_or_else(|| Gap::Untyped(format!("{key} computed on {model}")))?;
                    fields.push(format!("    pub {field}: {rust},"));
                    inits.push(format!("{field}: {code}"));
                }
                Source::RouteKey(key) => {
                    let info = self.schema.model(model).ok_or_else(|| Gap::Untyped(format!("model {model}")))?;
                    fields.push(format!("    pub {field}: String,"));
                    inits.push(format!("{field}: {}", route_key(info, key)?));
                }
                Source::Query(rel, chain, terminal) => {
                    let call = format!("m.{}(){chain}.{terminal}().await?", rel.field);
                    match terminal.as_str() {
                        "count" | "exists" => {
                            fields.push(format!("    pub {field}: {},", if terminal == "count" { "u64" } else { "bool" }));
                            inits.push(format!("{field}: {call}"));
                        }
                        _ => {
                            let child_name = format!("{name}{}", struct_name(key));
                            self.model(&child_name, &rel.related, child)?;
                            lets.push(format!("let {field} = {call};"));
                            if terminal == "get" {
                                fields.push(format!("    pub {field}: Vec<{child_name}>,"));
                                inits.push(format!("{field}: {{ let mut all = Vec::new(); for item in &{field} {{ all.push({child_name}::load(item, auth_user{}).await?); }} all }}", session_arg(self.needs_session(child))));
                            } else {
                                fields.push(format!("    pub {field}: Option<{child_name}>,"));
                                inits.push(format!("{field}: match &{field} {{ Some(item) => Some({child_name}::load(item, auth_user{}).await?), None => None }}", session_arg(self.needs_session(child))));
                            }
                        }
                    }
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
                                "{field}: {{ let mut all = Vec::new(); for item in &{related} {{ all.push({child_name}::load(item, auth_user{}).await?); }} all }}",
                                session_arg(self.needs_session(child))
                            ));
                        }
                        (_, T::Opt(_)) => {
                            fields.push(format!("    pub {field}: Option<{child_name}>,"));
                            inits.push(format!(
                                "{field}: match &{related} {{ Some(item) => Some({child_name}::load(item, auth_user{}).await?), None => None }}",
                                session_arg(self.needs_session(child))
                            ));
                        }
                        _ => {
                            fields.push(format!("    pub {field}: {child_name},"));
                            inits.push(format!("{field}: {child_name}::load(&{related}, auth_user{}).await?", session_arg(self.needs_session(child))));
                        }
                    }
                }
                _ => return Err(Gap::Unsupported(format!("{key} read on {model}"))),
            }
        }
        self.structs += 1;
        let body = if lets.is_empty() { String::new() } else { format!("{}\n            ", lets.join("\n            ")) };
        let _ = write!(
            self.code,
            "\n#[derive(Debug, Clone, serde::Serialize)]\npub struct {name} {{\n{}\n}}\n\nimpl {name} {{\n    #[allow(unused_variables)]\n    pub fn load<'a>(m: &'a {path}, auth_user: Option<&'a crate::models::User>{}) -> std::pin::Pin<Box<dyn std::future::Future<Output = laravel::Result<Self>> + Send + 'a>> {{\n        Box::pin(async move {{\n            {body}Ok(Self {{ {} }})\n        }})\n    }}\n}}\n",
            fields.join("\n"),
            if self.needs_session(id) { ", session: Option<&'a laravel::session::Session>" } else { "" },
            inits.join(", ")
        );
        Ok(())
    }
}

fn session_arg(needed: bool) -> &'static str {
    if needed { ", session" } else { "" }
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
        T::Map(inner) => format!("indexmap::IndexMap<String, {}>", rust_ty(inner)?),
        T::Mixed => "serde_json::Value".into(),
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

pub fn merge(src: &Tree, src_id: usize, dst: &mut Tree, parent: Option<usize>, key: &str) {
    let node = &src.nodes[src_id];
    let id = dst.add(parent, key, node.source.clone(), node.ty.clone());
    if src.templates.contains(&src_id) {
        dst.templates.insert(id);
    }
    for (child_key, &child) in &node.children {
        merge(src, child, dst, Some(id), child_key);
    }
}

pub fn emit_ambient(tree: &Tree, schema: &Schema) -> Result<String, Gap> {
    let mut out = Emitter { tree, schema, code: String::new(), structs: 0 };
    let mut fields = vec![
        "    pub route_name: Option<String>,".to_owned(),
        "    pub path: String,".to_owned(),
        "    pub url: String,".to_owned(),
        "    pub full_url: String,".to_owned(),
        "    pub csrf_token: Option<String>,".to_owned(),
    ];
    let mut lets = Vec::new();
    let mut inits = vec![
        "route_name".to_owned(),
        "path".to_owned(),
        "url".to_owned(),
        "full_url".to_owned(),
        "csrf_token: session.map(|s| s.token())".to_owned(),
    ];
    if let Some(&root) = tree.roots.get("ambient") {
        for (key, &id) in &tree.nodes[root].children {
            let node = &tree.nodes[id];
            let field = ident(&crate::naming::snake(key));
            match &node.source {
                Source::AmbientUser => {
                    out.model("AmbientUser", "User", id)?;
                    fields.push(format!("    pub {field}: Option<AmbientUser>,"));
                    inits.push(format!("{field}: match user {{ Some(m) => Some(AmbientUser::load(m, Some(m)).await?), None => None }}"));
                }
                Source::AmbientTheme => {
                    let mut theme_fields = Vec::new();
                    let mut theme_inits = Vec::new();
                    for (k, &c) in &node.children {
                        let Source::AmbientThemeKey(setting) = &tree.nodes[c].source else { continue };
                        let f = ident(&crate::naming::snake(k));
                        theme_fields.push(format!("    pub {f}: Option<String>,"));
                        theme_inits.push(format!("{f}: crate::settings::text(&format!(\"theme_{{theme}}_{setting}\")).await?"));
                    }
                    out.structs += 1;
                    let _ = write!(
                        out.code,
                        "\n#[derive(Debug, Clone, serde::Serialize)]\npub struct AmbientTheme {{\n{}\n}}\n",
                        theme_fields.join("\n")
                    );
                    lets.push("let theme = crate::settings::text(\"theme\").await?.unwrap_or_else(|| \"default\".to_owned());".to_owned());
                    fields.push(format!("    pub {field}: AmbientTheme,"));
                    inits.push(format!("{field}: AmbientTheme {{ {} }}", theme_inits.join(", ")));
                }
                Source::AmbientSession => {
                    let mut session_fields = Vec::new();
                    let mut session_inits = Vec::new();
                    for (k, &c) in &node.children {
                        let f = ident(&crate::naming::snake(k));
                        match &tree.nodes[c].source {
                            Source::AmbientSessionHas(key) => {
                                session_fields.push(format!("    pub {f}: bool,"));
                                session_inits.push(format!("{f}: session.is_some_and(|s| s.has({}))", rust_string(key)));
                            }
                            Source::AmbientSessionGet(key) => {
                                session_fields.push(format!("    pub {f}: Option<serde_json::Value>,"));
                                session_inits.push(format!("{f}: session.and_then(|s| s.get::<serde_json::Value>({}))", rust_string(key)));
                            }
                            _ => {}
                        }
                    }
                    out.structs += 1;
                    let _ = write!(out.code, "\n#[derive(Debug, Clone, serde::Serialize)]\npub struct AmbientSession {{\n{}\n}}\n", session_fields.join("\n"));
                    fields.push(format!("    pub {field}: AmbientSession,"));
                    inits.push(format!("{field}: AmbientSession {{ {} }}", session_inits.join(", ")));
                }
                Source::AmbientSeam(seam) => {
                    fields.push(format!("    pub {field}: Vec<super::ambient::NavLink>,"));
                    inits.push(format!("{field}: super::ambient::{seam}(user, &current).await?"));
                }
                _ => {}
            }
        }
    }
    let body = if lets.is_empty() { String::new() } else { format!("{}\n        ", lets.join("\n        ")) };
    let mut code = format!(
        "#[derive(Debug, Clone, serde::Serialize)]\npub struct Ambient {{\n{}\n}}\n\nimpl Ambient {{\n    #[allow(unused_variables)]\n    pub async fn load(user: Option<&crate::models::User>, session: Option<&laravel::session::Session>, route_name: Option<String>, path: String, url: String, full_url: String, current: String) -> laravel::Result<Self> {{\n        {body}Ok(Self {{ {} }})\n    }}\n}}\n",
        fields.join("\n"),
        inits.join(", ")
    );
    code.push_str(&out.code);
    Ok(code)
}

pub(crate) fn route_key(info: &super::super::schema::ModelInfo, key: &super::super::ast::Expr) -> Result<String, Gap> {
    use super::super::ast::Expr;
    use super::super::ty::Ty;
    let column = |e: &Expr| match e {
        Expr::Prop(this, name, _) if matches!(&**this, Expr::Var(v) if v == "this") => info.field(name).ok_or_else(|| Gap::Unbound(format!("{}::${name}", info.name))),
        _ => Err(Gap::Unsupported(format!("{} route key", info.name))),
    };
    let text = |e: &Expr| -> Result<String, Gap> {
        let (rust, ty) = column(e)?;
        Ok(match ty {
            Ty::Str => format!("m.{rust}.clone()"),
            Ty::Opt(inner) if *inner == Ty::Str => format!("m.{rust}.clone().unwrap_or_default()"),
            _ => format!("m.{rust}.to_string()"),
        })
    };
    match key {
        Expr::Ternary(first, None, fallback) => {
            let (rust, ty) = column(first)?;
            let present = match ty {
                Ty::Opt(inner) if *inner == Ty::Str => format!("m.{rust}.clone()"),
                Ty::Str => format!("Some(m.{rust}.clone())"),
                _ => return Err(Gap::Unsupported(format!("{} route key on {ty}", info.name))),
            };
            Ok(format!("{present}.filter(|v| !v.is_empty() && v != \"0\").unwrap_or_else(|| {})", text(fallback)?))
        }
        other => text(other),
    }
}
