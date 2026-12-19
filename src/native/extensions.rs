use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use super::ast::{self, Arg, Body, Class, Closure, Expr, Method, Part, Stmt};
use super::lower::{Gap, Receiver, Signature, method_name};
use super::schema::{ModelInfo, Schema};
use super::ty::Ty;
use crate::naming::{ident, rust_string, snake};

mod http;
pub(crate) mod payments;
pub(super) mod relations;
mod shapes;

pub const HELPER: &str = "ExtensionHelper";
pub const JSON_DIR: &str = "extensions/json";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Gateway,
    Server,
}

impl Kind {
    pub fn dir(self) -> &'static str {
        match self {
            Kind::Gateway => "extensions/Gateways",
            Kind::Server => "extensions/Servers",
        }
    }

    pub fn any(self) -> &'static str {
        match self {
            Kind::Gateway => "AnyGateway",
            Kind::Server => "AnyServer",
        }
    }

    fn trait_name(self) -> &'static str {
        match self {
            Kind::Gateway => "GatewayExtension",
            Kind::Server => "ServerExtension",
        }
    }

    fn functions(self) -> &'static str {
        match self {
            Kind::Gateway => "GatewayFunction",
            Kind::Server => "ServerFunction",
        }
    }

    fn model(self) -> &'static str {
        match self {
            Kind::Gateway => "Gateway",
            Kind::Server => "Server",
        }
    }

    fn module(self) -> &'static str {
        match self {
            Kind::Gateway => "gateways",
            Kind::Server => "servers",
        }
    }
}

pub struct Field {
    pub php: String,
    pub rust: String,
    pub ty: Ty,
    pub default: Option<String>,
}

pub struct Ext {
    pub kind: Kind,
    pub php: String,
    pub name: String,
    pub module: String,
    pub class: Class,
    pub fields: Vec<Field>,
    pub config_lines: usize,
    pub skipped: Vec<(String, Gap)>,
    pub shapes: Vec<shapes::ShapeDef>,
}

impl Ext {
    pub fn config_name(&self) -> String {
        format!("{}Config", self.name)
    }
}

pub struct Spec {
    pub php: &'static str,
    pub params: Vec<(&'static str, Ty)>,
    pub ret: Ty,
    pub is_async: bool,
    pub base: bool,
}

fn model(name: &str) -> Ty {
    Ty::Model(name.to_owned())
}

fn map() -> Ty {
    Ty::Map(Box::new(Ty::Str), Box::new(Ty::Str))
}

pub fn specs(kind: Kind) -> Vec<Spec> {
    let spec = |php, params, ret, is_async, base| Spec { php, params, ret, is_async, base };
    match kind {
        Kind::Gateway => vec![
            spec("pay", vec![("invoice", model("Invoice")), ("total", Ty::Float)], Ty::Str, true, true),
            spec("supportsBillingAgreements", vec![], Ty::Bool, false, true),
            spec("createBillingAgreement", vec![("user", model("User"))], Ty::Str, true, true),
            spec("cancelBillingAgreement", vec![("billingAgreement", model("BillingAgreement"))], Ty::Bool, true, true),
            spec(
                "charge",
                vec![("invoice", model("Invoice")), ("total", Ty::Float), ("billingAgreement", model("BillingAgreement"))],
                Ty::Bool,
                true,
                true,
            ),
            spec("supportsRefunds", vec![], Ty::Bool, false, true),
            spec("refund", vec![("transaction", model("InvoiceTransaction")), ("amount", Ty::Float)], Ty::Bool, true, true),
            spec("cancelSubscription", vec![("service", model("Service"))], Ty::Bool, true, false),
        ],
        Kind::Server => {
            let lifecycle = |php| spec(php, vec![("service", model("Service")), ("settings", map()), ("properties", map())], Ty::Bool, true, false);
            vec![
                spec("testConfig", vec![], Ty::Opt(Box::new(Ty::Str)), true, false),
                lifecycle("createServer"),
                lifecycle("suspendServer"),
                lifecycle("unsuspendServer"),
                lifecycle("terminateServer"),
                lifecycle("upgradeServer"),
                spec(
                    "getActions",
                    vec![("service", model("Service")), ("settings", map()), ("properties", map())],
                    Ty::List(Box::new(model("ServerAction"))),
                    true,
                    false,
                ),
            ]
        }
    }
}

pub fn struct_name(php: &str) -> String {
    php.split('_')
        .map(|part| {
            if part.chars().all(|c| !c.is_lowercase()) {
                let lower = part.to_lowercase();
                let mut chars = lower.chars();
                chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
            } else {
                part.to_owned()
            }
        })
        .collect()
}

pub fn load(php_app: &Path) -> Vec<Ext> {
    http::reset();
    let mut out = Vec::new();
    for kind in [Kind::Gateway, Kind::Server] {
        let Ok(entries) = std::fs::read_dir(php_app.join(kind.dir())) else { continue };
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let Some(php) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let Ok(source) = std::fs::read_to_string(dir.join(format!("{php}.php"))) else { continue };
            let Some(class) = ast::parse_class(&source) else { continue };
            let name = struct_name(&php);
            let (fields, config_lines) = config_fields(&class);
            out.push(Ext { kind, module: snake(&name), php, name, class, fields, config_lines, skipped: Vec::new(), shapes: Vec::new() });
        }
    }
    out
}

fn config_fields(class: &Class) -> (Vec<Field>, usize) {
    let Some(method) = class.methods.iter().find(|m| m.name == "getConfig") else { return (Vec::new(), 0) };
    let Some(Stmt::Return(Some(Expr::Array(items)))) = method.body.last() else { return (Vec::new(), 0) };
    let mut fields = Vec::new();
    for (_, item) in items {
        let Expr::Array(entries) = item else { continue };
        let get = |key: &str| {
            entries.iter().find_map(|(k, v)| match k {
                Some(Expr::Str(k)) if k == key => Some(v.clone()),
                _ => None,
            })
        };
        let Some(Expr::Str(php)) = get("name") else { continue };
        let kind = match get("type") {
            Some(Expr::Str(t)) => t,
            _ => "text".into(),
        };
        let required = matches!(get("required"), Some(Expr::Bool(true)));
        let default = match get("default") {
            Some(Expr::Str(d)) => Some(d),
            _ => None,
        };
        let ty = match kind.as_str() {
            "checkbox" | "toggle" => Ty::Bool,
            _ if required || default.is_some() => Ty::Str,
            _ => Ty::Opt(Box::new(Ty::Str)),
        };
        fields.push(Field { rust: ident(&php), php, ty, default });
    }
    (fields, method.lines)
}

fn extension_routes(php_app: &Path, out: &mut BTreeMap<String, String>) {
    let route = regex::Regex::new(r"Route::\w+\(\s*'([^']+)'").expect("regex");
    let name = regex::Regex::new(r"->name\(\s*'([^']+)'\s*\)").expect("regex");
    for kind in [Kind::Gateway, Kind::Server] {
        let Ok(entries) = std::fs::read_dir(php_app.join(kind.dir())) else { continue };
        for entry in entries.flatten() {
            let Ok(source) = std::fs::read_to_string(entry.path().join("routes.php")) else { continue };
            for statement in source.split(';') {
                if let (Some(r), Some(n)) = (route.captures(statement), name.captures(statement)) {
                    out.insert(n[1].to_owned(), r[1].trim_start_matches('/').to_owned());
                }
            }
        }
    }
}

pub fn register(schema: &mut Schema, exts: &[Ext], routes: &[crate::probe::Route], php_app: &Path) {
    PHP_APP.with(|p| *p.borrow_mut() = php_app.to_path_buf());
    load_route_keys(php_app);
    for r in routes {
        if let Some(name) = &r.name {
            schema.routes.insert(name.clone(), r.uri.clone());
        }
    }
    extension_routes(php_app, &mut schema.routes);
    for kind in [Kind::Gateway, Kind::Server] {
        schema.by_fqcn.insert(kind.any().into(), kind.any().into());
        let info = ModelInfo { name: kind.any().into(), dir: "extensions".into(), ..Default::default() };
        schema.models.insert(info.name.clone(), info);
    }
    let mut action = ModelInfo { name: "ServerAction".into(), dir: "extensions".into(), plain: true, ..Default::default() };
    for (php, ty) in [("type", Ty::Str), ("label", Ty::Str), ("function", Ty::Opt(Box::new(Ty::Str))), ("url", Ty::Opt(Box::new(Ty::Str)))] {
        action.fields.insert(php.into(), (ident(php), ty));
    }
    schema.models.insert(action.name.clone(), action);
    for ext in exts {
        let mut config = ModelInfo { name: ext.config_name(), dir: "extensions".into(), plain: true, ..Default::default() };
        for f in &ext.fields {
            config.fields.insert(f.php.clone(), (f.rust.clone(), f.ty.clone()));
        }
        schema.models.insert(config.name.clone(), config);
        let mut info = ModelInfo { name: ext.name.clone(), dir: ext.kind.dir().into(), ..Default::default() };
        info.fields.insert("config".into(), ("config".into(), Ty::Model(ext.config_name())));
        for method in &ext.class.methods {
            info.declared.insert(method.name.clone());
        }
        schema.by_fqcn.insert(format!("{}\\{}", ext.class.namespace, ext.class.name), ext.name.clone());
        schema.models.insert(ext.name.clone(), info);
    }
}

pub fn seed() -> BTreeMap<String, Signature> {
    let mut out = BTreeMap::new();
    for kind in [Kind::Gateway, Kind::Server] {
        out.insert(
            format!("{}::load", kind.any()),
            Signature {
                name: "load".into(),
                is_async: true,
                receiver: Receiver::None,
                params: vec![(snake(kind.model()), model(kind.model()))],
                php_params: vec![snake(kind.model())],
                defaults: vec![None],
                owned: vec![false],
                nonnull: Vec::new(),
                ambient: false,
                ambient_request: false,
                ambient_session: false,
                fallible: true,
                ret: model(kind.any()),
            },
        );
        for spec in specs(kind) {
            out.insert(
                format!("{}::{}", kind.any(), spec.php),
                Signature {
                    name: method_name(spec.php),
                    is_async: spec.is_async,
                    receiver: Receiver::Ref,
                    params: spec.params.iter().map(|(n, t)| (ident(n), t.clone())).collect(),
                    php_params: spec.params.iter().map(|(n, _)| (*n).to_owned()).collect(),
                    defaults: spec.params.iter().map(|_| None).collect(),
                    owned: spec.params.iter().map(|(_, t)| matches!(t, Ty::Map(..))).collect(),
                    nonnull: Vec::new(),
                    ambient: false,
                    ambient_request: false,
                    ambient_session: false,
                    fallible: spec.is_async,
                    ret: spec.ret.clone(),
                },
            );
        }
    }
    out
}

fn map_expr(e: &Expr, f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Expr {
    if let Some(done) = f(e) {
        return done;
    }
    let args = |args: &[Arg], f: &mut dyn FnMut(&Expr) -> Option<Expr>| -> Vec<Arg> {
        args.iter().map(|a| Arg { name: a.name.clone(), value: map_expr(&a.value, f) }).collect()
    };
    let b = |e: &Expr, f: &mut dyn FnMut(&Expr) -> Option<Expr>| Box::new(map_expr(e, f));
    match e {
        Expr::Prop(r, n, s) => Expr::Prop(b(r, f), n.clone(), *s),
        Expr::Call(n, a) => Expr::Call(n.clone(), args(a, f)),
        Expr::Method(r, n, a) => {
            let r = b(r, f);
            Expr::Method(r, n.clone(), args(a, f))
        }
        Expr::Static(c, n, a) => Expr::Static(c.clone(), n.clone(), args(a, f)),
        Expr::New(c, a) => Expr::New(c.clone(), args(a, f)),
        Expr::Interp(parts) => Expr::Interp(
            parts
                .iter()
                .map(|p| match p {
                    Part::Expr(e) => Part::Expr(map_expr(e, f)),
                    other => other.clone(),
                })
                .collect(),
        ),
        Expr::Array(items) => Expr::Array(items.iter().map(|(k, v)| (k.as_ref().map(|k| map_expr(k, f)), map_expr(v, f))).collect()),
        Expr::Binary(o, l, r) => {
            let l = b(l, f);
            Expr::Binary(o.clone(), l, b(r, f))
        }
        Expr::Unary(o, i) => Expr::Unary(o.clone(), b(i, f)),
        Expr::Ternary(c, t, o) => {
            let c = b(c, f);
            let t = t.as_ref().map(|t| b(t, f));
            Expr::Ternary(c, t, b(o, f))
        }
        Expr::Cast(t, i) => Expr::Cast(t.clone(), b(i, f)),
        Expr::Closure(c) => Expr::Closure(Closure {
            params: c.params.clone(),
            body: match &c.body {
                Body::Expr(e) => Body::Expr(b(e, f)),
                Body::Block(s) => Body::Block(map_stmts(s, f)),
            },
        }),
        Expr::Assign(l, r) => {
            let l = b(l, f);
            Expr::Assign(l, b(r, f))
        }
        Expr::AssignOp(o, l, r) => {
            let l = b(l, f);
            Expr::AssignOp(o.clone(), l, b(r, f))
        }
        Expr::Index(base, k) => {
            let base = b(base, f);
            Expr::Index(base, k.as_ref().map(|k| b(k, f)))
        }
        Expr::Throw(i) => Expr::Throw(b(i, f)),
        Expr::Match(s, arms, d) => {
            let s = b(s, f);
            let arms = arms.iter().map(|(c, v)| (c.iter().map(|c| map_expr(c, f)).collect(), map_expr(v, f))).collect();
            Expr::Match(s, arms, d.as_ref().map(|d| b(d, f)))
        }
        other => other.clone(),
    }
}

pub fn map_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Vec<Stmt> {
    stmts
        .iter()
        .map(|s| match s {
            Stmt::Return(e) => Stmt::Return(e.as_ref().map(|e| map_expr(e, f))),
            Stmt::Expr(e) => Stmt::Expr(map_expr(e, f)),
            Stmt::If(arms, o) => Stmt::If(
                arms.iter().map(|(c, b)| (map_expr(c, f), map_stmts(b, f))).collect(),
                o.as_ref().map(|o| map_stmts(o, f)),
            ),
            Stmt::Try(b, c) => Stmt::Try(map_stmts(b, f), c.iter().map(|(t, v, b)| (t.clone(), v.clone(), map_stmts(b, f))).collect()),
            Stmt::Foreach(e, k, v, b) => Stmt::Foreach(map_expr(e, f), k.clone(), v.clone(), map_stmts(b, f)),
            other => other.clone(),
        })
        .collect()
}

fn is_this(e: &Expr) -> bool {
    matches!(e, Expr::Var(v) if v == "this")
}

fn owner_of<'e>(e: &'e Expr, prop: &str) -> Option<&'e Expr> {
    match e {
        Expr::Prop(owner, name, _) if name == prop => Some(owner),
        _ => None,
    }
}

fn load_call(args: &[Arg]) -> Option<Expr> {
    let [Arg { value: Expr::Str(kind), .. }, name, settings] = args else { return None };
    let owner = owner_of(&name.value, "extension")?;
    let same = owner_of(&settings.value, "settings").is_some_and(|o| format!("{o:?}") == format!("{owner:?}"));
    let any = match kind.as_str() {
        "gateway" => Kind::Gateway.any(),
        "server" => Kind::Server.any(),
        _ => return None,
    };
    same.then(|| Expr::Static(any.into(), "load".into(), vec![Arg { name: None, value: owner.clone() }]))
}

fn eager_settings(class: &str, method: &str, args: &[Arg]) -> Option<Expr> {
    let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
    match (short, method, args) {
        ("Gateway" | "Server", "with", [Arg { value: Expr::Str(_), .. }]) => Some(Expr::Static(short.into(), "query".into(), Vec::new())),
        _ => None,
    }
}

fn helper_rewrite(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Static(class, method, args) if class == "self" && method == "getExtension" => load_call(args),
        Expr::Method(recv, method, args) if method == "get" && args.is_empty() => match &**recv {
            Expr::Static(class, with, wargs) if with == "with" => eager_settings(class, with, wargs).map(|f| Expr::Method(Box::new(f), "get".into(), Vec::new())),
            _ => None,
        },
        _ => None,
    }
}

fn specialize(class: &mut Class, method: &str, param: usize) -> BTreeSet<String> {
    let Some(template) = class.methods.iter().find(|m| m.name == method).cloned() else { return BTreeSet::new() };
    let Some(var) = template.params.get(param).map(|p| p.name.clone()) else { return BTreeSet::new() };
    let mut literals = BTreeSet::new();
    let mut rename = |e: &Expr| match e {
        Expr::Static(c, m, args) if c == "self" && m == method => match args.get(param).map(|a| &a.value) {
            Some(Expr::Str(lit)) => {
                literals.insert(lit.clone());
                let mut rest = args.clone();
                rest.remove(param);
                Some(Expr::Static(c.clone(), format!("{method}{}", super::classes::studly(lit)), rest))
            }
            _ => None,
        },
        _ => None,
    };
    for m in class.methods.iter_mut() {
        m.body = map_stmts(&m.body, &mut rename);
    }
    for lit in &literals {
        let mut copy = template.clone();
        copy.name = format!("{method}{}", super::classes::studly(lit));
        copy.params.remove(param);
        let mut subst = |e: &Expr| matches!(e, Expr::Var(v) if *v == var).then(|| Expr::Str(lit.clone()));
        copy.body = map_stmts(&copy.body, &mut subst);
        class.methods.push(copy);
    }
    class.methods.retain(|m| m.name != method);
    literals
}

fn undeclared_functions(stmts: &[Stmt], declared: &BTreeSet<String>) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in stmts {
        match stmt {
            Stmt::If(arms, otherwise) if arms.len() == 1 && matches!(&arms[0].0, Expr::Static(c, n, a) if c == "self" && n == "hasFunction" && matches!(a.get(1).map(|a| &a.value), Some(Expr::Str(f)) if matches!(helper_intercept(n, a), Some(("absent", _, _))) && !declared.contains(f))) => {
                out.push(Stmt::Expr(arms[0].0.clone()));
                out.extend(undeclared_functions(otherwise.as_deref().unwrap_or_default(), declared));
            }
            Stmt::Foreach(e, k, v, b) => out.push(Stmt::Foreach(e.clone(), k.clone(), v.clone(), undeclared_functions(b, declared))),
            other => out.push(other.clone()),
        }
    }
    out
}

pub struct HelperPlan {
    pub replaced: Vec<(String, String)>,
    pub notes: Vec<String>,
}

pub fn adjust_helper(class: &mut Class, info: &mut ModelInfo) -> HelperPlan {
    let mut replaced = Vec::new();
    let mut notes = Vec::new();
    let removed = [
        ("getExtension", "the AnyGateway/AnyServer registry (from_config, load)"),
        ("hasFunction", "AnyGateway::has / AnyServer::has over GatewayFunction/ServerFunction"),
        ("settingsToArray", "crate::extensions::settings_map"),
        ("recordAudit", "crate::extensions::record_audit"),
    ];
    for (name, how) in removed {
        if class.methods.iter().any(|m| m.name == name) {
            replaced.push((name.to_owned(), how.to_owned()));
        }
    }
    class.methods.retain(|m| !removed.iter().any(|(n, _)| *n == m.name));
    for m in class.methods.iter_mut() {
        m.body = map_stmts(&m.body, &mut helper_rewrite);
        payments::prepare(m, info);
    }
    notes.push(format!("{HELPER}: recordAudit writes the audits row with the console request values (url, ip, user agent) and no user"));
    for m in class.methods.iter_mut() {
        m.body = guard_throws(&m.body);
    }
    let specialized = specialize(class, "checkServer", 1);
    if !specialized.is_empty() {
        notes.push(format!("{HELPER}::checkServer is specialized per action ({})", specialized.into_iter().collect::<Vec<_>>().join(", ")));
    }
    let hints = [
        ("pay", 0, "Gateway"),
        ("pay", 1, "Invoice"),
        ("createBillingAgreement", 0, "User"),
        ("createBillingAgreement", 1, "Gateway"),
    ];
    for (method, index, model_name) in hints {
        info.param_hints.insert(format!("{method}:{index}"), model(model_name));
    }
    for m in &class.methods {
        info.declared.insert(m.name.clone());
    }
    HelperPlan { replaced, notes }
}

pub fn helper_intercept(name: &str, args: &[Arg]) -> Option<(&'static str, Kind, Option<String>)> {
    match (name, args) {
        ("hasFunction", [_, Arg { value: Expr::Str(function), .. }]) => {
            let gateway = specs(Kind::Gateway).into_iter().find(|s| s.php == function);
            let server = specs(Kind::Server).into_iter().find(|s| s.php == function);
            match (gateway, server) {
                (Some(spec), _) if spec.base => Some(("base", Kind::Gateway, None)),
                (Some(spec), _) => Some(("has", Kind::Gateway, Some(super::classes::studly(spec.php)))),
                (_, Some(spec)) => Some(("has", Kind::Server, Some(super::classes::studly(spec.php)))),
                _ => Some(("absent", Kind::Gateway, Some(function.clone()))),
            }
        }
        ("settingsToArray", [_]) => Some(("settings", Kind::Server, None)),
        _ => None,
    }
}

pub fn ty_code(ty: &Ty) -> String {
    match ty {
        Ty::Model(m) => format!("&{m}"),
        Ty::Map(..) => "indexmap::IndexMap<String, String>".into(),
        other => other.to_string(),
    }
}

fn ret_code(spec: &Spec) -> String {
    if spec.is_async { format!("laravel::Result<{}>", spec.ret) } else { spec.ret.to_string() }
}

fn header(spec: &Spec, unused: bool) -> String {
    let mut params = vec!["&self".to_owned()];
    for (n, t) in &spec.params {
        params.push(format!("{}{}: {}", if unused { "_" } else { "" }, ident(n), ty_code(t)));
    }
    let asyncness = if spec.is_async { "async " } else { "" };
    format!("{asyncness}fn {}({}) -> {}", method_name(spec.php), params.join(", "), ret_code(spec))
}

fn default_body(spec: &Spec) -> String {
    match (&spec.ret, spec.is_async) {
        (_, false) => "false".into(),
        _ if spec.base => "Err(laravel::Error::msg(\"Not implemented\"))".into(),
        _ => "Err(laravel::Error::msg(\"Function not found\"))".into(),
    }
}

fn models_used(kind: Kind) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for spec in specs(kind) {
        for (_, t) in &spec.params {
            if let Ty::Model(m) = t {
                out.insert(m.clone());
            }
        }
    }
    out
}

pub fn runtime(exts: &[&Ext]) -> String {
    let mut code = String::new();
    let mut models: BTreeSet<String> = ["Setting".to_owned()].into();
    for kind in [Kind::Gateway, Kind::Server] {
        models.extend(models_used(kind));
        models.insert(kind.model().into());
    }
    code.push_str("use laravel::model::MorphRelation as _;\n");
    for m in &models {
        let _ = writeln!(code, "use crate::models::{m};");
    }
    code.push('\n');
    for kind in [Kind::Gateway, Kind::Server] {
        let _ = writeln!(code, "mod {};", kind.module());
    }
    code.push('\n');
    for kind in [Kind::Gateway, Kind::Server] {
        let _ = writeln!(code, "pub use {}::*;", kind.module());
    }
    code.push_str(
        "\n#[derive(Clone, Debug, Default, serde::Serialize)]\npub struct ServerAction {\n    pub r#type: String,\n    pub label: String,\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub function: Option<String>,\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub url: Option<String>,\n}\n\n",
    );
    code.push_str(
        "pub fn settings_map(settings: &[Setting]) -> indexmap::IndexMap<String, String> {\n    settings\n        .iter()\n        .filter_map(|setting| {\n            let value = setting.value.clone()?;\n            let value = if setting.encrypted { laravel::crypt::decrypt_string(&value).ok()? } else { value };\n            Some((setting.key.clone(), value))\n        })\n        .collect()\n}\n\n",
    );
    code.push_str("pub fn flag(map: &indexmap::IndexMap<String, String>, key: &str) -> bool {\n    map.get(key).is_some_and(|v| !v.is_empty() && v != \"0\")\n}\n");
    code.push_str(HTTP_RUNTIME);
    for (model, body) in http::route_key_helpers() {
        let _ = write!(code, "\npub fn {}_route_key(model: &crate::models::{model}) -> String {{\n    {body}\n}}\n", snake(&model));
    }
    for kind in [Kind::Gateway, Kind::Server] {
        let members: Vec<&&Ext> = exts.iter().filter(|e| e.kind == kind).collect();
        let specs = specs(kind);
        let functions: Vec<&Spec> = specs.iter().filter(|s| !s.base).collect();
        let _ = write!(code, "\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum {} {{\n", kind.functions());
        for s in &functions {
            let _ = writeln!(code, "    {},", super::classes::studly(s.php));
        }
        code.push_str("}\n\n#[allow(async_fn_in_trait)]\n");
        let _ = writeln!(code, "pub trait {} {{\n    const FUNCTIONS: &'static [{}];\n", kind.trait_name(), kind.functions());
        for s in &specs {
            let _ = writeln!(code, "    {} {{\n        {}\n    }}\n", header(s, true), default_body(s));
        }
        code.truncate(code.trim_end().len());
        code.push_str("\n}\n\n");
        let _ = writeln!(code, "#[derive(Clone, Debug)]\npub enum {} {{", kind.any());
        for e in &members {
            let _ = writeln!(code, "    {0}({0}),", e.name);
        }
        let _ = writeln!(code, "}}\n\nimpl {} {{", kind.any());
        let _ = writeln!(
            code,
            "    pub fn from_config(name: &str, config: &indexmap::IndexMap<String, String>) -> laravel::Result<Self> {{\n        Ok(match name {{"
        );
        for e in &members {
            let _ = writeln!(code, "            {:?} => Self::{1}({1} {{ config: {1}Config::from_map(config) }}),", e.php, e.name);
        }
        let _ = writeln!(
            code,
            "            _ => {{\n                return Err(laravel::Error::msg(format!(\n                    \"Extension \\\"\\\\Paymenter\\\\Extensions\\\\{}\\\\{{name}}\\\\{{name}}\\\" not found\"\n                )));\n            }}\n        }})\n    }}\n",
            kind.dir().trim_start_matches("extensions/")
        );
        let var = snake(kind.model());
        let _ = writeln!(
            code,
            "    pub async fn load({var}: &{}) -> laravel::Result<Self> {{\n        let settings = Setting::query().filter(Setting::settingable.is({var})).get().await?;\n        Self::from_config(&{var}.extension, &settings_map(&settings))\n    }}\n",
            kind.model()
        );
        let _ = writeln!(code, "    pub fn has(&self, function: {}) -> bool {{\n        match self {{", kind.functions());
        for e in &members {
            let _ = writeln!(code, "            Self::{0}(_) => {0}::FUNCTIONS.contains(&function),", e.name);
        }
        code.push_str("        }\n    }\n");
        for s in &specs {
            let args: Vec<String> = s.params.iter().map(|(n, _)| ident(n)).collect();
            let await_ = if s.is_async { ".await" } else { "" };
            let _ = writeln!(code, "\n    pub {} {{\n        match self {{", header(s, false));
            for e in &members {
                let mut all = vec!["extension".to_owned()];
                all.extend(args.iter().cloned());
                let _ = writeln!(code, "            Self::{}(extension) => {}::{}({}){await_},", e.name, kind.trait_name(), method_name(s.php), all.join(", "));
            }
            code.push_str("        }\n    }\n");
        }
        code.push_str("}\n");
    }
    code
}

pub fn config_struct(ext: &Ext) -> String {
    let name = ext.config_name();
    let mut code = format!("#[derive(Clone, Debug, Default)]\npub struct {name} {{\n");
    for f in &ext.fields {
        let _ = writeln!(code, "    pub {}: {},", f.rust, f.ty);
    }
    let _ = writeln!(code, "}}\n\nimpl {name} {{\n    pub fn from_map(map: &indexmap::IndexMap<String, String>) -> Self {{\n        Self {{");
    for f in &ext.fields {
        let key = rust_string(&f.php);
        let value = match (&f.ty, &f.default) {
            (Ty::Bool, _) => format!("crate::extensions::flag(map, {key})"),
            (Ty::Str, Some(d)) => format!("map.get({key}).cloned().unwrap_or_else(|| {}.to_owned())", rust_string(d)),
            (Ty::Str, None) => format!("map.get({key}).cloned().unwrap_or_default()"),
            _ => format!("map.get({key}).cloned()"),
        };
        let _ = writeln!(code, "            {}: {value},", f.rust);
    }
    code.push_str("        }\n    }\n}\n");
    code
}

pub fn split_bases(apps: Vec<super::classes::AppClass>) -> (Vec<super::classes::AppClass>, Vec<super::classes::AppClass>) {
    apps.into_iter().partition(|a| !a.fqcn.starts_with("App\\Classes\\Extension\\"))
}

type Plans<'a> = Vec<(&'a super::classes::AppClass, super::classes::ClassPlan, Class)>;

pub fn adjust(schema: &mut Schema, plans: &mut Plans<'_>) -> Option<HelperPlan> {
    let (_, plan, class) = plans.iter_mut().find(|(app, _, _)| app.key == HELPER)?;
    let declared: BTreeSet<String> = schema.models.values().filter(|m| m.dir.starts_with("extensions")).flat_map(|m| m.declared.iter().cloned()).collect();
    for m in class.methods.iter_mut() {
        m.body = undeclared_functions(&m.body, &declared);
    }
    let out = adjust_helper(class, &mut plan.info);
    schema.models.insert(HELPER.into(), plan.info.clone());
    Some(out)
}

const UI: &[&str] = &["getProductConfig", "getCheckoutConfig"];

pub fn prepare_all(schema: &mut Schema, exts: &mut [Ext]) -> Vec<Class> {
    let mut out = Vec::new();
    for ext in exts.iter_mut() {
        let aliases = super::classes::aliases(&ext.class, schema);
        let mut hints = BTreeMap::new();
        for spec in specs(ext.kind) {
            let Some(method) = ext.class.methods.iter().find(|m| m.name == spec.php) else { continue };
            for (i, p) in method.params.iter().enumerate() {
                if p.ty.is_none()
                    && let Some((_, ty)) = spec.params.get(i)
                {
                    hints.insert(format!("{}:{i}", spec.php), ty.clone());
                }
            }
            if matches!(spec.ret, Ty::List(_)) {
                hints.insert(format!("{}:return", spec.php), spec.ret.clone());
            }
        }
        if let Some(info) = schema.models.get_mut(&ext.name) {
            info.aliases = aliases;
            info.param_hints = hints;
        }
        let fields: BTreeSet<String> = ext.fields.iter().map(|f| f.php.clone()).collect();
        let mut class = ext.class.clone();
        class.methods.clear();
        let handlers = route_handlers(php_app_of(&ext.class), &ext.php, ext.kind);
        for method in &ext.class.methods {
            match method.name.as_str() {
                "getConfig" => continue,
                name if handlers.contains(name) => ext.skipped.push((
                    method.name.clone(),
                    Gap::Unsupported("route handler registered by the extension's routes.php; extension routes are not translated".into()),
                )),
                "boot" => ext.skipped.push((method.name.clone(), Gap::Hook("boot(): requires the extension's routes.php; extension routes are not translated".into()))),
                name if UI.contains(&name) => ext.skipped.push((method.name.clone(), Gap::Unsupported("Filament form field definitions (UI, out of scope)".into()))),
                _ => {
                    let mut m = method.clone();
                    let mut config = |e: &Expr| match e {
                        Expr::Method(recv, name, args) if is_this(recv) && name == "config" => match args.as_slice() {
                            [Arg { value: Expr::Str(key), .. }] if fields.contains(key) => {
                                Some(Expr::Prop(Box::new(Expr::Prop(recv.clone(), "config".into(), false)), key.clone(), false))
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    m.body = map_stmts(&m.body, &mut config);
                    if m.returns.as_deref() == Some("Response") {
                        m.returns = None;
                    }
                    if m.returns.as_deref() == Some("bool|string") {
                        m.returns = Some("?string".into());
                        let mut ok = |e: &Expr| matches!(e, Expr::Bool(true)).then_some(Expr::Null);
                        m.body = returns_only(&m.body, &mut ok);
                    }
                    m.body = guard_throws(&m.body);
                    m.body = hoist_try_return(inline_arrays(&m.body));
                    class.methods.push(m);
                }
            }
        }
        let mut http_hints_map = BTreeMap::new();
        let mut helpers = BTreeSet::new();
        for m in class.methods.iter_mut() {
            http_hints(m, &mut http_hints_map);
            if json_return(m) {
                helpers.insert(m.name.clone());
            }
        }
        let mut defs = Vec::new();
        for m in class.methods.iter_mut() {
            m.body = decode_calls(&m.body, &helpers);
            shapes::infer(&ext.name, m, &mut defs);
            m.body = map_stmts(&m.body, &mut guard_reads);
            m.body = try_assigns(&m.body);
        }
        for def in &defs {
            let mut info = ModelInfo { name: def.name.clone(), dir: JSON_DIR.into(), plain: true, ..Default::default() };
            for (key, rust, ty) in &def.fields {
                info.fields.insert(key.clone(), (rust.clone(), ty.clone()));
            }
            schema.models.insert(def.name.clone(), info);
        }
        ext.shapes = defs;
        if let Some(info) = schema.models.get_mut(&ext.name) {
            info.param_hints.extend(http_hints_map);
        }
        out.push(class);
    }
    out
}

pub type Units<'a> = Vec<(&'a ModelInfo, &'a Class, super::Pending<'a>)>;

pub fn pending<'a>(schema: &'a Schema, exts: &[Ext], prepared: &'a [Class], report: &mut super::Report) -> Units<'a> {
    let mut out = Vec::new();
    for (ext, class) in exts.iter().zip(prepared) {
        let Some(info) = schema.model(&ext.name) else { continue };
        let dir = ext.kind.dir().to_owned();
        report.dirs.insert(ext.name.clone(), dir.clone());
        let methods = class.methods.len() + ext.skipped.len() + usize::from(ext.config_lines > 0);
        report.total += methods;
        *report.dir_totals.entry(dir).or_default() += methods;
        for (method, gap) in &ext.skipped {
            report.skipped.push((ext.name.clone(), method.clone(), gap.clone()));
        }
        out.push((info, class, class.methods.iter().map(|m| (m, None)).collect()));
    }
    out
}

pub fn intercept(ctx: &mut super::lower::Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<super::lower::V, Gap>> {
    if let Expr::Binary(op, l, r) = e
        && op == "??"
        && matches!(&**r, Expr::Throw(_))
    {
        return Some(or_throw(ctx, l, r, false));
    }
    if let Expr::Ternary(l, None, r) = e
        && matches!(&**r, Expr::Throw(_))
    {
        return Some(or_throw(ctx, l, r, true));
    }
    if let (Expr::Array(items), Some(Ty::Model(name))) = (e, want)
        && !items.is_empty()
        && items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_))))
        && ctx.schema.model(name).is_some_and(|i| i.plain)
    {
        return Some(struct_literal(ctx, items, name));
    }
    if let (Expr::Array(items), Some(ty @ (Ty::List(_) | Ty::Map(..)))) = (e, want)
        && items.is_empty()
    {
        let code = if matches!(ty, Ty::List(_)) { "Vec::new()" } else { "indexmap::IndexMap::new()" };
        return Some(Ok(value(code.into(), ty.clone())));
    }
    if let Expr::Call(name, args) = e
        && name == TRY
    {
        return Some(attempt(ctx, args, want));
    }
    if let Some(v) = payments::narrowed(e) {
        return Some(Ok(v));
    }
    if let Some(done) = payments::isset_ternary(ctx, e, want) {
        return Some(done);
    }
    if (ctx.model.name == HELPER || ctx.model.dir.starts_with("extensions/"))
        && let Some(done) = payments::float_text(ctx, e)
    {
        return Some(done);
    }
    if ctx.model.name == HELPER
        && let Some(done) = payments::transaction(ctx, e)
    {
        return Some(done);
    }
    if (ctx.model.dir.starts_with("extensions/") || ctx.model.name == HELPER)
        && let Some(done) = relations::intercept(ctx, e)
    {
        return Some(done);
    }
    if ctx.model.dir.starts_with("extensions/")
        && let Some(done) = http::intercept(ctx, e, want)
    {
        return Some(done);
    }
    if ctx.model.name == HELPER
        && let Expr::Static(class, name, args) = e
        && class == "self"
        && name == "recordAudit"
    {
        return Some(record_audit(ctx, args));
    }
    if ctx.model.name == HELPER
        && let Expr::Static(class, name, args) = e
        && class == "self"
        && let Some((what, kind, function)) = helper_intercept(name, args)
    {
        return Some(helper_call(ctx, what, kind, function, &args[0].value));
    }
    None
}

fn value(code: String, ty: Ty) -> super::lower::V {
    super::lower::V { code, ty, atom: true, place: false }
}

fn helper_call(ctx: &mut super::lower::Ctx<'_>, what: &str, _kind: Kind, function: Option<String>, arg: &Expr) -> Result<super::lower::V, Gap> {
    let v = ctx.expr(arg, None)?;
    if what == "settings" {
        let code = match &v.ty {
            Ty::Models(m) if m == "Setting" => format!("crate::extensions::settings_map(&{})", wrap(&v)),
            Ty::Opt(inner) if matches!(&**inner, Ty::Models(m) if m == "Setting") => {
                format!("crate::extensions::settings_map(&{}.unwrap_or_default())", wrap(&v))
            }
            other => return Err(Gap::Untyped(format!("settingsToArray of {other}"))),
        };
        return Ok(value(code, map()));
    }
    let kind = match &v.ty {
        Ty::Model(m) if m == "Gateway" => Kind::Gateway,
        Ty::Model(m) if m == "Server" => Kind::Server,
        other => return Err(Gap::Untyped(format!("hasFunction on {other}"))),
    };
    let _ = kind;
    if what == "absent" && ctx.schema.models.values().any(|m| m.dir.starts_with("extensions") && function.as_ref().is_some_and(|f| m.declared.contains(f))) {
        return Err(Gap::Unbound(format!("hasFunction() of {}, which a bundled extension declares outside the extension traits", function.unwrap_or_default())));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    ctx.uses.insert(format!("crate::extensions::{}", kind.any()));
    let load = format!("{}::load(&{}).await?", kind.any(), wrap(&v));
    Ok(match function {
        Some(f) if specs(kind).iter().any(|s| super::classes::studly(s.php) == f && !s.base) => {
            ctx.uses.insert(format!("crate::extensions::{}", kind.functions()));
            value(format!("{load}.has({}::{f})", kind.functions()), Ty::Bool)
        }
        Some(_) => value(format!("{{
    {load};
    false
}}"), Ty::Bool),
        None => value(format!("{{
    {load};
    true
}}"), Ty::Bool),
    })
}

fn wrap(v: &super::lower::V) -> String {
    if v.atom { v.code.clone() } else { format!("({})", v.code) }
}

fn adapter(spec: &Spec, sig: &Signature) -> Result<String, String> {
    if sig.receiver == Receiver::Mut {
        return Err("mutates the extension".into());
    }
    if sig.ambient || sig.ambient_request || sig.ambient_session {
        return Err("needs the signed-in user or the current request".into());
    }
    if sig.params.len() > spec.params.len() {
        return Err(format!("takes {} parameters, the trait passes {}", sig.params.len(), spec.params.len()));
    }
    let mut args = Vec::new();
    for ((_, inh), (name, want)) in sig.params.iter().zip(&spec.params) {
        let fits = inh == want || matches!((inh, want), (Ty::StrRef, Ty::Str));
        if !fits {
            return Err(format!("parameter ${name} is {inh}, the trait passes {want}"));
        }
        args.push(ident(name));
    }
    let recv = if sig.receiver == Receiver::None { "Self::" } else { "self." };
    let mut call = format!("{recv}{}({})", sig.name, args.join(", "));
    if sig.is_async {
        call.push_str(".await");
    }
    let convert = match (&sig.ret, &spec.ret) {
        (a, b) if a == b => None,
        (Ty::StrRef, Ty::Str) => Some("|v| v.to_owned()"),
        (Ty::Unit, Ty::Bool) => Some("|()| false"),
        (Ty::Opt(inner), Ty::Str) if **inner == Ty::Str => {
            Some("|v| v.ok_or_else(|| laravel::Error::msg(\"the decoded response has no value at the returned key\"))")
        }
        (a, b) => return Err(format!("returns {a}, the trait expects {b}")),
    };
    if !spec.is_async {
        if sig.fallible || sig.is_async || convert.is_some() {
            return Err("is fallible or returns another type, the trait method is not".into());
        }
        return Ok(call);
    }
    Ok(match (sig.fallible || sig.is_async, convert) {
        (true, None) => call,
        (true, Some(f)) if f.contains("ok_or_else") => format!("{call}.and_then({f})"),
        (true, Some(f)) => format!("{call}.map({f})"),
        (false, None) => format!("Ok({call})"),
        (false, Some(f)) => format!("Ok(({f})({call}))"),
    })
}

fn adapter_header(spec: &Spec, used: usize) -> String {
    let mut params = vec!["&self".to_owned()];
    for (i, (n, t)) in spec.params.iter().enumerate() {
        params.push(format!("{}{}: {}", if i < used { "" } else { "_" }, ident(n), ty_code(t)));
    }
    let asyncness = if spec.is_async { "async " } else { "" };
    format!("{asyncness}fn {}({}) -> {}", method_name(spec.php), params.join(", "), ret_code(spec))
}

fn module_file(dir: &Path, mods: &[String]) -> Result<()> {
    let mut code = String::new();
    for m in mods {
        let _ = writeln!(code, "mod {m};");
    }
    code.push('\n');
    for m in mods {
        let _ = writeln!(code, "pub use {m}::*;");
    }
    std::fs::write(dir.join("mod.rs"), code)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn emit(
    schema: &Schema,
    exts: &[Ext],
    units: &Units<'_>,
    bases: &[super::classes::AppClass],
    helper: Option<HelperPlan>,
    state: &mut super::Lowered,
    rust_app: &Path,
    report: &mut super::Report,
) -> Result<()> {
    for base in bases {
        for m in &base.class.methods {
            report.total += 1;
            *report.dir_totals.entry(base.dir.clone()).or_default() += 1;
            report.notes.insert(format!("{}::{} is replaced by the GatewayExtension/ServerExtension traits", base.key, m.name));
        }
    }
    if let Some(plan) = helper {
        for (method, how) in plan.replaced {
            report.total += 1;
            *report.dir_totals.entry("app/Helpers".into()).or_default() += 1;
            report.notes.insert(format!("{HELPER}::{method} is replaced by {how}"));
        }
        report.notes.extend(plan.notes);
    }
    let root = rust_app.join("src/extensions");
    let mut modules: BTreeMap<Kind, Vec<String>> = BTreeMap::new();
    let mut registered = Vec::new();
    for (ext, (info, class, pending)) in exts.iter().zip(units) {
        let generated = super::emit_unit(info, class, pending, super::Hooks::default(), state, rust_app, report);
        let mut uses: BTreeSet<String> = generated.uses.clone();
        uses.insert(format!("crate::extensions::{}", ext.kind.trait_name()));
        uses.insert(format!("crate::extensions::{}", ext.kind.functions()));
        let mut functions = Vec::new();
        let mut impls = Vec::new();
        for spec in specs(ext.kind) {
            if !ext.class.methods.iter().any(|m| m.name == spec.php) {
                continue;
            }
            let Some(sig) = state.signatures.get(&format!("{}::{}", ext.name, spec.php)) else { continue };
            match adapter(&spec, sig) {
                Ok(body) => {
                    for (_, t) in &spec.params {
                        if let Ty::Model(m) = t {
                            uses.insert(schema.path(m));
                        }
                    }
                    if let Ty::List(inner) = &spec.ret
                        && let Ty::Model(m) = &**inner
                    {
                        uses.insert(schema.path(m));
                    }
                    impls.push(format!("    {} {{\n        {body}\n    }}", adapter_header(&spec, sig.params.len())));
                    if !spec.base {
                        functions.push(format!("{}::{}", ext.kind.functions(), super::classes::studly(spec.php)));
                    }
                }
                Err(reason) => {
                    report.notes.insert(format!("{}::{} is emitted but stays off the {} trait: it {reason}", ext.name, spec.php, ext.kind.trait_name()));
                }
            }
        }
        let mut code = String::new();
        let mut local: BTreeSet<String> = [ext.name.clone(), ext.config_name()].into();
        local.extend(ext.shapes.iter().map(|d| d.name.clone()));
        local.extend(http::bodies(&ext.name).into_iter().map(|(n, _)| n));
        for u in uses.iter().filter(|u| !local.contains(u.rsplit("::").next().unwrap_or(u))) {
            let _ = writeln!(code, "use {u};");
        }
        code.push('\n');
        code.push_str(&config_struct(ext));
        let config_rust = code.lines().count();
        for def in &ext.shapes {
            code.push('\n');
            code.push_str(&shape_struct(def));
        }
        for (name, fields) in http::bodies(&ext.name) {
            code.push('\n');
            code.push_str(&body_struct(&name, &fields));
        }
        let _ = write!(code, "\n#[derive(Clone, Debug)]\npub struct {} {{\n    pub config: {},\n}}\n", ext.name, ext.config_name());
        let items: Vec<String> = generated.items.iter().map(|i| super::lower::indent(i, 1)).collect();
        if !items.is_empty() {
            let _ = write!(code, "\nimpl {} {{\n{}\n}}\n", ext.name, items.join("\n\n"));
        }
        let _ = write!(
            code,
            "\nimpl {} for {} {{\n    const FUNCTIONS: &'static [{}] = &[{}];\n",
            ext.kind.trait_name(),
            ext.name,
            ext.kind.functions(),
            functions.join(", ")
        );
        for i in &impls {
            let _ = write!(code, "\n{i}\n");
        }
        code.push_str("}\n");
        if ext.config_lines > 0 {
            report.emitted.push((ext.name.clone(), "getConfig".into(), ext.config_lines, config_rust));
        }
        let dir = root.join(ext.kind.module());
        std::fs::create_dir_all(&dir)?;
        let code = super::rustfmt_source(&code, rust_app).unwrap_or(code);
        std::fs::write(dir.join(format!("{}.rs", ext.module)), code)?;
        modules.entry(ext.kind).or_default().push(ext.module.clone());
        registered.push(ext);
    }
    for (kind, mods) in &modules {
        module_file(&root.join(kind.module()), mods)?;
    }
    let runtime = runtime(&registered);
    let runtime = super::rustfmt_source(&runtime, rust_app).unwrap_or(runtime);
    std::fs::write(root.join("mod.rs"), runtime)?;
    super::add_module(rust_app, "extensions")?;
    let uses_urlencoding = exts.iter().any(|e| {
        std::fs::read_to_string(root.join(e.kind.module()).join(format!("{}.rs", e.module))).is_ok_and(|c| c.contains("form_urlencoded::"))
    });
    let manifest = rust_app.join("Cargo.toml");
    let cargo = std::fs::read_to_string(&manifest)?;
    if uses_urlencoding && !cargo.lines().any(|l| l.starts_with("form_urlencoded")) {
        std::fs::write(&manifest, cargo.replacen("[dependencies]\n", "[dependencies]\nform_urlencoded = \"1\"\n", 1))?;
    }
    Ok(())
}

fn returns_only(stmts: &[Stmt], f: &mut dyn FnMut(&Expr) -> Option<Expr>) -> Vec<Stmt> {
    stmts
        .iter()
        .map(|s| match s {
            Stmt::Return(Some(e)) => Stmt::Return(Some(f(e).unwrap_or_else(|| e.clone()))),
            Stmt::If(arms, o) => Stmt::If(
                arms.iter().map(|(c, b)| (c.clone(), returns_only(b, f))).collect(),
                o.as_ref().map(|o| returns_only(o, f)),
            ),
            Stmt::Try(b, c) => Stmt::Try(returns_only(b, f), c.iter().map(|(t, v, b)| (t.clone(), v.clone(), returns_only(b, f))).collect()),
            other => other.clone(),
        })
        .collect()
}

fn guard_throws(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    for stmt in stmts {
        if let Stmt::If(arms, None) = stmt
            && let [(Expr::Unary(op, inner), body)] = arms.as_slice()
            && op == "!"
            && let Expr::Var(var) = &**inner
            && let [Stmt::Expr(throw @ Expr::Throw(_))] = body.as_slice()
            && let Some(Stmt::Expr(Expr::Assign(target, value))) = out.last()
            && matches!(&**target, Expr::Var(v) if v == var)
        {
            let joined = Expr::Ternary(value.clone(), None, Box::new(throw.clone()));
            let target = target.clone();
            out.pop();
            out.push(Stmt::Expr(Expr::Assign(target, Box::new(joined))));
            continue;
        }
        out.push(match stmt {
            Stmt::If(arms, o) => Stmt::If(arms.iter().map(|(c, b)| (c.clone(), guard_throws(b))).collect(), o.as_ref().map(|o| guard_throws(o))),
            other => other.clone(),
        });
    }
    out
}

fn or_throw(ctx: &mut super::lower::Ctx<'_>, l: &Expr, r: &Expr, truthy: bool) -> Result<super::lower::V, Gap> {
    let v = ctx.expr(l, None)?;
    let Ty::Opt(inner) = v.ty.clone() else { return Err(Gap::Untyped(format!("?? throw on {}", v.ty))) };
    let filter = match (&*inner, truthy) {
        (_, false) | (Ty::Model(_), true) => "",
        (Ty::Str, true) => ".filter(|v| !v.is_empty() && v != \"0\")",
        (Ty::Int(_), true) => ".filter(|v| *v != 0)",
        (other, true) => return Err(Gap::Untyped(format!("truthiness of Option<{other}>"))),
    };
    let source = if v.place && !v.ty.is_copy() { format!("{}.clone()", v.code) } else { v.code.clone() };
    let fail = ctx.expr(r, Some(&inner))?;
    Ok(value(format!("match {source}{filter} {{\n    Some(value) => value,\n    None => {},\n}}", fail.code), *inner))
}

pub fn field_ident(key: &str) -> String {
    ident(&key.replace(|c: char| !c.is_alphanumeric() && c != '_', "_"))
}

fn struct_literal(ctx: &mut super::lower::Ctx<'_>, items: &[(Option<Expr>, Expr)], name: &str) -> Result<super::lower::V, Gap> {
    let info = ctx.schema.model(name).ok_or_else(|| Gap::Unbound(name.to_owned()))?;
    let mut given = BTreeMap::new();
    for (k, v) in items {
        let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("array key".into())) };
        if info.field(k).is_none() {
            return Err(Gap::Unbound(format!("{name} has no field `{k}`")));
        }
        given.insert(k.clone(), v);
    }
    let mut fields = Vec::new();
    let mut defaulted = false;
    for (php, (rust, fty)) in &info.fields {
        match given.get(php) {
            Some(v) => {
                let v = ctx.expr(v, Some(fty))?;
                let v = ctx.coerce(v, fty)?;
                fields.push(format!("{rust}: {}", owned(&v)));
            }
            None if fty.is_opt() => defaulted = true,
            None => return Err(Gap::Untyped(format!("{name} needs `{php}`"))),
        }
    }
    if defaulted {
        fields.push("..Default::default()".into());
    }
    ctx.uses.insert(ctx.schema.path(name));
    Ok(value(format!("{name} {{ {} }}", fields.join(", ")), Ty::Model(name.to_owned())))
}

fn owned(v: &super::lower::V) -> String {
    match &v.ty {
        Ty::StrRef => format!("{}.to_owned()", wrap(v)),
        Ty::Opt(inner) if **inner == Ty::StrRef => format!("{}.map(str::to_owned)", wrap(v)),
        ty if v.place && !ty.is_copy() => format!("{}.clone()", v.code),
        _ => v.code.clone(),
    }
}

pub fn walk_exprs(stmts: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    fn expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
        f(e);
        let args = |a: &[Arg], f: &mut dyn FnMut(&Expr)| a.iter().for_each(|a| expr(&a.value, f));
        match e {
            Expr::Prop(r, _, _) | Expr::Unary(_, r) | Expr::Cast(_, r) | Expr::Throw(r) => expr(r, f),
            Expr::Call(_, a) | Expr::Static(_, _, a) | Expr::New(_, a) => args(a, f),
            Expr::Method(r, _, a) => {
                expr(r, f);
                args(a, f);
            }
            Expr::Interp(parts) => parts.iter().for_each(|p| {
                if let Part::Expr(e) = p {
                    expr(e, f);
                }
            }),
            Expr::Array(items) => items.iter().for_each(|(k, v)| {
                if let Some(k) = k {
                    expr(k, f);
                }
                expr(v, f);
            }),
            Expr::Binary(_, l, r) | Expr::Assign(l, r) | Expr::AssignOp(_, l, r) => {
                expr(l, f);
                expr(r, f);
            }
            Expr::Ternary(c, t, o) => {
                expr(c, f);
                if let Some(t) = t {
                    expr(t, f);
                }
                expr(o, f);
            }
            Expr::Closure(c) => match &c.body {
                Body::Expr(e) => expr(e, f),
                Body::Block(s) => walk_exprs(s, f),
            },
            Expr::Index(b, k) => {
                expr(b, f);
                if let Some(k) = k {
                    expr(k, f);
                }
            }
            Expr::Match(s, arms, d) => {
                expr(s, f);
                for (c, v) in arms {
                    c.iter().for_each(|c| expr(c, f));
                    expr(v, f);
                }
                if let Some(d) = d {
                    expr(d, f);
                }
            }
            _ => {}
        }
    }
    for stmt in stmts {
        match stmt {
            Stmt::Return(Some(e)) | Stmt::Expr(e) => expr(e, f),
            Stmt::If(arms, o) => {
                for (c, b) in arms {
                    expr(c, f);
                    walk_exprs(b, f);
                }
                if let Some(o) = o {
                    walk_exprs(o, f);
                }
            }
            Stmt::Try(b, c) => {
                walk_exprs(b, f);
                c.iter().for_each(|(_, _, b)| walk_exprs(b, f));
            }
            Stmt::Foreach(e, _, _, b) => {
                expr(e, f);
                walk_exprs(b, f);
            }
            _ => {}
        }
    }
}

fn http_hints(method: &Method, hints: &mut BTreeMap<String, Ty>) {
    let mut vars = Vec::new();
    walk_exprs(&method.body, &mut |e| {
        if let Expr::Method(_, name, args) = e
            && (name.starts_with('$') || ["get", "post", "put", "patch", "delete"].contains(&name.as_str()))
        {
            if let Some(var) = name.strip_prefix('$') {
                vars.push((var.to_owned(), http::METHOD));
            }
            if let Some(Arg { value: Expr::Var(data), .. }) = args.get(1) {
                vars.push((data.clone(), http::DATA));
            }
        }
    });
    let mut concatenated = BTreeSet::new();
    walk_exprs(&method.body, &mut |e| {
        if let Expr::Binary(op, l, r) = e
            && op == "."
        {
            for side in [l, r] {
                if let Expr::Var(v) = &**side {
                    concatenated.insert(v.clone());
                }
            }
        }
    });
    for (i, p) in method.params.iter().enumerate() {
        if p.ty.is_none() && concatenated.contains(&p.name) && !vars.iter().any(|(v, _)| *v == p.name) {
            hints.insert(format!("{}:{i}", method.name), Ty::StrRef);
        }
    }
    for (var, ty) in vars {
        if let Some(i) = method.params.iter().position(|p| p.name == var && p.ty.is_none()) {
            hints.insert(format!("{}:{i}", method.name), Ty::Other(ty.to_owned()));
            hints.insert(format!("{}:{i}:default", method.name), Ty::Unit);
        }
    }
}

fn json_return(method: &mut Method) -> bool {
    let Some(Stmt::Return(Some(e))) = method.body.last() else { return false };
    let decoded = match e {
        Expr::Binary(op, l, r) if op == "??" && matches!(&**r, Expr::Array(items) if items.is_empty()) => &**l,
        other => other,
    };
    let Expr::Method(recv, name, args) = decoded else { return false };
    if name != "json" || !args.is_empty() || !matches!(&**recv, Expr::Var(_)) {
        return false;
    }
    let recv = (**recv).clone();
    if let Some(last) = method.body.last_mut() {
        *last = Stmt::Return(Some(recv));
    }
    true
}

fn decode_calls(stmts: &[Stmt], helpers: &BTreeSet<String>) -> Vec<Stmt> {
    let mut wrap_call = |e: &Expr| match e {
        Expr::Method(recv, name, args) if is_this(recv) && helpers.contains(name) => {
            let inner = Expr::Method(recv.clone(), name.clone(), args.clone());
            Some(Expr::Method(Box::new(inner), "json".into(), vec![Arg { name: None, value: Expr::Str(shapes::DEFAULT.into()) }]))
        }
        _ => None,
    };
    let mapped = map_stmts(stmts, &mut wrap_call);
    unwrap_bare(mapped)
}

fn unwrap_bare(stmts: Vec<Stmt>) -> Vec<Stmt> {
    stmts
        .into_iter()
        .map(|s| match s {
            Stmt::Expr(Expr::Method(inner, name, args))
                if name == "json" && args.len() == 1 && matches!(&*inner, Expr::Method(r, _, _) if is_this(r)) =>
            {
                Stmt::Expr(*inner)
            }
            Stmt::If(arms, o) => Stmt::If(arms.into_iter().map(|(c, b)| (c, unwrap_bare(b))).collect(), o.map(unwrap_bare)),
            Stmt::Try(b, c) => Stmt::Try(unwrap_bare(b), c.into_iter().map(|(t, v, b)| (t, v, unwrap_bare(b))).collect()),
            Stmt::Foreach(e, k, v, b) => Stmt::Foreach(e, k, v, unwrap_bare(b)),
            other => other,
        })
        .collect()
}

fn renamed(key: &str, rust: &str) -> Option<String> {
    (rust.trim_start_matches("r#") != key).then(|| format!("rename = {}", rust_string(key)))
}

fn shape_struct(def: &shapes::ShapeDef) -> String {
    let mut code = format!("#[derive(Clone, Debug, Default, serde::Deserialize)]\n#[serde(default)]\npub struct {} {{\n", def.name);
    for (key, rust, ty) in &def.fields {
        let mut attrs: Vec<String> = renamed(key, rust).into_iter().collect();
        let (reader, inner) = match ty {
            Ty::List(_) => ("present", ty.clone()),
            Ty::Opt(inner) if **inner == Ty::Str => ("present_text", (**inner).clone()),
            Ty::Opt(inner) if matches!(**inner, Ty::Int(_)) => ("present_number", (**inner).clone()),
            Ty::Opt(inner) => ("present", (**inner).clone()),
            other => ("present", other.clone()),
        };
        attrs.push(format!("deserialize_with = \"crate::extensions::{reader}\""));
        let _ = writeln!(code, "    #[serde({})]", attrs.join(", "));
        let _ = writeln!(code, "    pub {rust}: Option<Option<{inner}>>,");
    }
    code.push_str("}\n");
    code
}

fn body_struct(name: &str, fields: &[(String, String, String)]) -> String {
    let mut code = format!("#[derive(Debug, serde::Serialize)]\npub struct {name} {{\n");
    for (key, rust, ty) in fields {
        if let Some(attr) = renamed(key, rust) {
            let _ = writeln!(code, "    #[serde({attr})]");
        }
        let _ = writeln!(code, "    pub {rust}: {ty},");
    }
    code.push_str("}\n");
    code
}

const HTTP_RUNTIME: &str = "
pub const NO_DATA: Option<&()> = None;

fn php_json(pairs: &[(&str, &str)]) -> String {
    if pairs.is_empty() {
        return \"[]\".to_owned();
    }
    let map: indexmap::IndexMap<&str, &str> = pairs.iter().copied().collect();
    serde_json::to_string(&map).unwrap_or_default().replace('/', \"\\\\/\")
}

pub async fn record_audit(
    auditable_type: &str,
    auditable_id: u64,
    event: &str,
    old: &[(&str, &str)],
    new: &[(&str, &str)],
) -> laravel::Result<()> {
    if old.is_empty() && new.is_empty() {
        return Ok(());
    }
    let now = laravel::now().timestamp();
    laravel::db::table(\"audits\")
        .insert(laravel::db::values! {
            \"event\": event,
            \"auditable_type\": auditable_type,
            \"auditable_id\": auditable_id,
            \"old_values\": php_json(old),
            \"new_values\": php_json(new),
            \"url\": \"console\",
            \"ip_address\": \"127.0.0.1\",
            \"user_agent\": \"Symfony\",
            \"created_at\": now,
            \"updated_at\": now,
        })
        .await?;
    Ok(())
}

pub fn php_int(text: &str) -> i64 {
    let text = text.trim_start();
    let end = text.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')))).map_or(text.len(), |(i, _)| i);
    text[..end].parse().unwrap_or(0)
}

pub fn is_numeric(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.parse::<f64>().is_ok_and(f64::is_finite)
}

pub fn char_at(text: &str, index: usize) -> laravel::Result<String> {
    text.get(index..index + 1).map(str::to_owned).ok_or_else(|| laravel::Error::msg(format!(\"Uninitialized string offset {index}\")))
}

pub fn rawurlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!(\"%{byte:02X}\"));
        }
    }
    out
}

pub fn throw(response: laravel::http::client::Response) -> laravel::Result<laravel::http::client::Response> {
    if response.successful() {
        return Ok(response);
    }
    let body = response.text();
    let summary = match body.char_indices().nth(120) {
        Some((end, _)) => format!(\":\\n{} (truncated...)\\n\", &body[..end]),
        None if body.is_empty() => String::new(),
        None => format!(\":\\n{body}\\n\"),
    };
    Err(laravel::Error::msg(format!(\"HTTP request returned status code {}{summary}\", response.status().as_u16())))
}

pub fn with_data(
    request: laravel::http::client::PendingRequest,
    method: &laravel::http::Method,
    data: Option<&impl serde::Serialize>,
    form: bool,
) -> laravel::http::client::PendingRequest {
    use laravel::http::Method;
    match data {
        Some(data) if *method == Method::GET => request.query(data),
        Some(data) if form => request.form(data),
        Some(data) => request.json(data),
        None if !form && (*method == Method::POST || *method == Method::PUT || *method == Method::PATCH) => request.json([(); 0]),
        None => request,
    }
}

#[allow(dead_code)]
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Scalar {
    Text(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Other(serde::de::IgnoredAny),
}

pub fn text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match <Scalar as serde::Deserialize>::deserialize(deserializer)? {
        Scalar::Text(text) => Some(text),
        Scalar::Int(number) => Some(number.to_string()),
        Scalar::Float(number) => Some(number.to_string()),
        Scalar::Bool(flag) => Some(if flag { \"1\" } else { \"\" }.to_owned()),
        Scalar::Other(_) => None,
    })
}

pub fn number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    Ok(match <Scalar as serde::Deserialize>::deserialize(deserializer)? {
        Scalar::Text(text) => text.trim().parse().ok(),
        Scalar::Int(number) => Some(number),
        Scalar::Float(number) => Some(number as i64),
        Scalar::Bool(flag) => Some(i64::from(flag)),
        Scalar::Other(_) => None,
    })
}

pub fn present_text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(text(deserializer)?))
}

pub fn present_number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<i64>>, D::Error> {
    Ok(Some(number(deserializer)?))
}

pub fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(<Option<T> as serde::Deserialize>::deserialize(deserializer)?))
}

pub fn key<'a, T>(field: &'a Option<Option<T>>, name: &str) -> laravel::Result<Option<&'a T>> {
    match field {
        Some(value) => Ok(value.as_ref()),
        None => Err(laravel::Error::msg(format!(\"Undefined array key \\\"{name}\\\"\"))),
    }
}

pub fn offset<T>(value: Option<T>) -> laravel::Result<T> {
    value.ok_or_else(|| laravel::Error::msg(\"Trying to access array offset on null\"))
}

pub fn item<T: Clone>(list: &[T], index: usize) -> laravel::Result<T> {
    list.get(index).cloned().ok_or_else(|| laravel::Error::msg(format!(\"Undefined array key {index}\")))
}

pub fn list<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    Ok(<Option<Vec<T>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}
";

thread_local! {
    static PHP_APP: std::cell::RefCell<std::path::PathBuf> = std::cell::RefCell::new(std::path::PathBuf::new());
    static ROUTE_KEYS: std::cell::RefCell<BTreeMap<String, Expr>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub fn route_key(model: &str) -> Option<Expr> {
    ROUTE_KEYS.with(|k| k.borrow().get(model).cloned())
}

fn load_route_keys(php_app: &Path) {
    let keys = read_route_keys(php_app);
    ROUTE_KEYS.with(|k| *k.borrow_mut() = keys);
}

pub(crate) fn read_route_keys(php_app: &Path) -> BTreeMap<String, Expr> {
    let mut keys = BTreeMap::new();
    for entry in std::fs::read_dir(php_app.join("app/Models")).into_iter().flatten().flatten() {
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        let Some(class) = ast::parse_class(&source) else { continue };
        for m in &class.methods {
            match (m.name.as_str(), m.body.as_slice()) {
                ("getRouteKey", [Stmt::Return(Some(e))]) => {
                    keys.insert(class.name.clone(), e.clone());
                }
                ("getRouteKeyName", [Stmt::Return(Some(Expr::Str(column)))]) => {
                    keys.insert(class.name.clone(), Expr::Prop(Box::new(Expr::Var("this".into())), column.clone(), false));
                }
                _ => {}
            }
        }
    }
    keys
}

fn php_app_of(_: &Class) -> std::path::PathBuf {
    PHP_APP.with(|p| p.borrow().clone())
}

fn route_handlers(php_app: std::path::PathBuf, php: &str, kind: Kind) -> BTreeSet<String> {
    let Ok(source) = std::fs::read_to_string(php_app.join(kind.dir()).join(php).join("routes.php")) else { return BTreeSet::new() };
    let handler = regex::Regex::new(r"::class,\s*'(\w+)'\]").expect("regex");
    handler.captures_iter(&source).map(|c| c[1].to_owned()).collect()
}

fn count_var(stmts: &[Stmt], var: &str) -> usize {
    let mut n = 0;
    walk_exprs(stmts, &mut |e| {
        if matches!(e, Expr::Var(v) if v == var) {
            n += 1;
        }
    });
    n
}

fn inline_arrays(stmts: &[Stmt]) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut i = 0;
    while i < stmts.len() {
        if let Stmt::Expr(Expr::Assign(target, value)) = &stmts[i]
            && let Expr::Var(var) = &**target
            && matches!(&**value, Expr::Array(items) if !items.is_empty() && items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))))
            && let Some(next) = stmts.get(i + 1)
            && count_var(&stmts[i + 1..], var) == 1
            && count_var(std::slice::from_ref(next), var) == 1
        {
            let mut used = false;
            let mut subst = |e: &Expr| match e {
                Expr::Method(r, n, args) if args.iter().any(|a| matches!(&a.value, Expr::Var(v) if v == var)) => {
                    used = true;
                    let args = args
                        .iter()
                        .map(|a| if matches!(&a.value, Expr::Var(v) if v == var) { Arg { name: a.name.clone(), value: (**value).clone() } } else { a.clone() })
                        .collect();
                    Some(Expr::Method(r.clone(), n.clone(), args))
                }
                _ => None,
            };
            let replaced = map_stmts(std::slice::from_ref(next), &mut subst);
            if used {
                out.extend(replaced);
                i += 2;
                continue;
            }
        }
        out.push(stmts[i].clone());
        i += 1;
    }
    out
}

fn ends_in_exit(stmts: &[Stmt]) -> bool {
    matches!(stmts.last(), Some(Stmt::Return(_) | Stmt::Expr(Expr::Throw(_))))
}

fn hoist_try_return(stmts: Vec<Stmt>) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in stmts {
        match stmt {
            Stmt::Try(mut body, catches) if matches!(body.last(), Some(Stmt::Return(_))) && catches.iter().all(|(_, _, b)| ends_in_exit(b)) => {
                let ret = body.pop();
                out.push(Stmt::Try(body, catches));
                out.extend(ret);
                break;
            }
            other => out.push(other),
        }
    }
    out
}

fn guard_reads(e: &Expr) -> Option<Expr> {
    let lenient = |e: &Expr| match e {
        Expr::Index(..) => Expr::Call(http::LENIENT.into(), vec![Arg { name: None, value: map_expr(e, &mut guard_reads) }]),
        other => map_expr(other, &mut guard_reads),
    };
    match e {
        Expr::Binary(op, l, r) if op == "??" && matches!(&**l, Expr::Index(..)) => {
            Some(Expr::Binary(op.clone(), Box::new(lenient(l)), Box::new(map_expr(r, &mut guard_reads))))
        }
        Expr::Call(name, args) if name == "isset" || name == "empty" => {
            Some(Expr::Call(name.clone(), args.iter().map(|a| Arg { name: a.name.clone(), value: lenient(&a.value) }).collect()))
        }
        _ => None,
    }
}

fn audit_pairs(e: Option<&Arg>) -> Result<String, Gap> {
    let items = match e.map(|a| &a.value) {
        None => return Ok("&[]".into()),
        Some(Expr::Array(items)) => items,
        Some(_) => return Err(Gap::Untyped("audit values that are not a literal array".into())),
    };
    let mut pairs = Vec::new();
    for (k, v) in items {
        let (Some(Expr::Str(k)), Expr::Str(v)) = (k, v) else { return Err(Gap::Untyped("audit value that is not a literal string".into())) };
        pairs.push(format!("({}, {})", rust_string(k), rust_string(v)));
    }
    Ok(format!("&[{}]", pairs.join(", ")))
}

fn record_audit(ctx: &mut super::lower::Ctx<'_>, args: &[Arg]) -> Result<super::lower::V, Gap> {
    let [model_arg, Arg { value: Expr::Str(event), .. }, rest @ ..] = args else {
        return Err(Gap::Untyped("recordAudit with a computed event".into()));
    };
    let v = ctx.expr(&model_arg.value, None)?;
    let Ty::Model(m) = &v.ty else { return Err(Gap::Untyped(format!("audit of {}", v.ty))) };
    let info = ctx.schema.model(m).ok_or_else(|| Gap::Unbound(m.clone()))?;
    let (key, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{m} key")))?;
    let fqcn = ctx.schema.by_fqcn.iter().find(|(_, short)| *short == m).map(|(f, _)| f.clone()).ok_or_else(|| Gap::Unbound(format!("{m} class")))?;
    let (old, new) = (audit_pairs(rest.first())?, audit_pairs(rest.get(1))?);
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(
        format!("crate::extensions::record_audit({}, {}.{key}, {}, {old}, {new}).await?", rust_string(&fqcn), wrap(&v), rust_string(event)),
        Ty::Unit,
    ))
}

pub const TRY: &str = "__try";

fn caught_value(var: &str, catches: &[(Vec<String>, Option<String>, Vec<Stmt>)]) -> Option<Expr> {
    let [(types, binding, handler)] = catches else { return None };
    if !types.iter().all(|t| matches!(t.rsplit('\\').next().unwrap_or(t), "Exception" | "Throwable")) {
        return None;
    }
    if let Some(b) = binding
        && count_var(handler, b) > 0
    {
        return None;
    }
    match handler.as_slice() {
        [Stmt::Expr(throw @ Expr::Throw(_))] => Some(throw.clone()),
        [Stmt::Expr(Expr::Assign(target, value))] if matches!(&**target, Expr::Var(v) if v == var) => Some((**value).clone()),
        [Stmt::Try(body, inner)] => try_value(var, body, inner),
        _ => None,
    }
}

fn try_value(var: &str, body: &[Stmt], catches: &[(Vec<String>, Option<String>, Vec<Stmt>)]) -> Option<Expr> {
    let [Stmt::Expr(Expr::Assign(target, value))] = body else { return None };
    if !matches!(&**target, Expr::Var(v) if v == var) {
        return None;
    }
    let fallback = caught_value(var, catches)?;
    Some(Expr::Call(TRY.into(), vec![Arg { name: None, value: (**value).clone() }, Arg { name: None, value: fallback }]))
}

fn try_assigns(stmts: &[Stmt]) -> Vec<Stmt> {
    stmts
        .iter()
        .map(|s| match s {
            Stmt::Try(body, catches) => {
                if let [Stmt::Expr(Expr::Assign(target, _))] = body.as_slice()
                    && let Expr::Var(var) = &**target
                    && let Some(value) = try_value(var, body, catches)
                {
                    return Stmt::Expr(Expr::Assign(target.clone(), Box::new(value)));
                }
                s.clone()
            }
            Stmt::If(arms, o) => Stmt::If(arms.iter().map(|(c, b)| (c.clone(), try_assigns(b))).collect(), o.as_ref().map(|o| try_assigns(o))),
            other => other.clone(),
        })
        .collect()
}

fn attempt(ctx: &mut super::lower::Ctx<'_>, args: &[Arg], want: Option<&Ty>) -> Result<super::lower::V, Gap> {
    let [first, fallback] = args else { return Err(Gap::Unsupported("try value".into())) };
    let (async_before, fallible_before) = (ctx.is_async, ctx.fallible);
    let v = ctx.expr(&first.value, want)?;
    ctx.is_async = async_before || ctx.is_async;
    ctx.fallible = fallible_before;
    let ty = v.ty.clone();
    let other = ctx.expr(&fallback.value, Some(&ty))?;
    let other = if other.code.starts_with("return ") { other } else { ctx.coerce(other, &ty)? };
    let other_code = if other.code.starts_with("return ") { format!("{{ {} }}", other.code) } else { owned(&other) };
    Ok(value(
        format!("match async {{ Ok::<_, laravel::Error>({}) }}.await {{\n    Ok(value) => value,\n    Err(_) => {other_code},\n}}", owned(&v)),
        ty.owned(),
    ))
}
