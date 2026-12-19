pub(crate) mod blade;
mod class;
mod emit;
mod hook;
mod navigation;
mod policy;
mod properties;
mod rules;
mod runtime;
pub(crate) mod senders;
mod synths;
mod types;
mod uploads;
mod view;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use self::class::LwClass;
use self::emit::Unit;
use super::ast::{Expr, Stmt};
use super::lower::Gap;
use crate::naming::{ident, rust_string};
use crate::probe::Probe;

const SUPPORT: &str = include_str!("support.rs.in");
const PROPERTIES: &str = include_str!("properties.rs.in");

#[derive(Debug)]
pub struct Outcome {
    pub class: String,
    pub name: String,
    pub php_lines: usize,
    pub result: Result<Generated, Gap>,
}

#[derive(Debug)]
pub struct Generated {
    pub rust_lines: usize,
    pub route: Option<Result<String, Gap>>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub outcomes: Vec<Outcome>,
    pub notes: BTreeSet<String>,
}

struct PageRoute {
    registration: String,
    handler: String,
    uri: String,
    authenticated: bool,
    verified: bool,
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    let models = super::run(php_app, rust_app)?;
    let mut ambient = super::views::run(php_app, rust_app)?.ambient;
    let probe: Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)?;
    let found = super::views::discover(php_app);
    let facts = super::views::facts(&probe, php_app);
    let views = view::Views::new(&found.lib, &models.schema, &models.signatures, &facts);
    let listened = listened(php_app);
    let numbers = number_settings(php_app);
    let mut report = Report::default();
    if let Err(gap) = navigation::bind(php_app, rust_app, &models.schema, &numbers) {
        report.notes.insert(format!("views::ambient navigation seams stay empty: {}: {}", gap.category(), gap.detail()));
    }
    let auth = auth_flows(rust_app);
    let actions = auth_actions(php_app, rust_app);
    let mut signatures = std::collections::BTreeMap::new();
    for ((model, key), (sig, attr)) in &models.signatures {
        signatures.insert(format!("{model}::{key}"), sig.clone());
        if let Some(attr) = attr {
            signatures.insert(format!("{model}::attr:{attr}"), sig.clone());
        }
    }
    let (policies, _) = policy::load(php_app, &models.schema, &signatures);
    let mut route_keys = std::collections::BTreeMap::new();
    for (model, key) in super::extensions::read_route_keys(php_app) {
        if let Some(info) = models.schema.model(&model)
            && let Ok(code) = super::views::context::route_key(info, &key)
        {
            route_keys.insert(model, code);
        }
    }
    for route in &probe.routes {
        if let Some(name) = &route.name {
            for (param, column) in &route.binding_fields {
                route_keys.insert(format!("route:{name}:{param}"), column.clone());
            }
        }
    }
    let senders = super::views::notify::seams(rust_app).into_iter().map(|s| (s.name, s.params.into_iter().map(|(_, t)| t).collect())).collect();
    let synths = synths::load(php_app, &models.schema);
    let page_middleware: std::collections::BTreeMap<String, Result<String, Gap>> = super::classes::route_aliases(php_app)
        .into_iter()
        .map(|(alias, fqcn)| {
            let guard = page_guard(php_app, &models.schema, &signatures, &fqcn);
            (alias, guard)
        })
        .collect();
    let env = emit::Env { senders: &senders, route_keys: &route_keys, policies: &policies, signatures: &signatures, auth: &auth, numbers: &numbers, schema: &models.schema, views: &views, listened: &listened, validation: None, rule_keys: &[], actions: &actions, class: None, uploads: &std::collections::BTreeMap::new(), synths: &synths };
    let mut units = Vec::new();
    let mut classes: Vec<LwClass> = class::load_all(php_app);
    classes.extend(class::load_extensions(php_app));
    let mut counted = BTreeSet::new();
    let generated_auth = rust_app.join("src/auth/mod.rs").exists();
    for class in &classes {
        let name = emit::livewire_name(&class.fqcn);
        let php_lines = class.php_lines + view_lines(php_app, class);
        let result = if class.fqcn.starts_with("App\\Livewire\\") {
            emit::component(&env, class)
        } else {
            Err(Gap::Unsupported("an extension component, registered by its extension's service provider, which the native extension pipeline does not load".into()))
        };
        let outcome = match result {
            Ok(unit) => {
                report.notes.extend(unit.notes.iter().cloned());
                let page = probe
                    .routes
                    .iter()
                    .find(|r| r.controller.as_deref() == Some(class.fqcn.as_str()) && r.methods.iter().any(|m| m == "GET"))
                    .map(|route| page_route(route, &unit, generated_auth, &page_middleware, &models.schema, &policies, php_app));
                let route = page.as_ref().map(|p| p.as_ref().map(|p| p.registration.clone()).map_err(Clone::clone));
                let fresh: usize = unit.templates.iter().filter(|(v, _)| counted.insert((*v).clone())).map(|(_, t)| t.lines().count()).sum();
                let lines = unit.lines + fresh + page.as_ref().and_then(|p| p.as_ref().ok()).map_or(0, |p| p.handler.lines().count() + 1);
                units.push((unit, page.and_then(Result::ok)));
                Ok(Generated { rust_lines: lines, route })
            }
            Err(gap) => Err(gap),
        };
        report.outcomes.push(Outcome { class: class.fqcn.clone(), name, php_lines, result: outcome });
    }
    let page = views.page().map_err(|gap| anyhow::anyhow!("layouts.app for Livewire pages: {}: {}", gap.category(), gap.detail()))?;
    for tree in units.iter().map(|(u, _)| &u.ambient).chain(std::iter::once(&page.ambient)) {
        if let Some(&id) = tree.roots.get("ambient") {
            super::views::context::merge(tree, id, &mut ambient, None, "ambient");
        }
    }
    let used: BTreeSet<String> = units.iter().flat_map(|(u, _)| u.synths.iter().cloned()).collect();
    let synth_code = synths::emit(&models.schema, &synths, &used).map_err(|gap| anyhow::anyhow!("livewire synths: {}", gap.detail()))?;
    write(rust_app, &probe, &models.schema, &units, &page)?;
    let synth_path = rust_app.join("src/livewire/synths.rs");
    if used.is_empty() {
        let _ = std::fs::remove_file(&synth_path);
    } else {
        std::fs::write(&synth_path, synth_code)?;
        let mod_path = rust_app.join("src/livewire/mod.rs");
        let code = std::fs::read_to_string(&mod_path)?;
        std::fs::write(&mod_path, code.replacen("mod support;\n", "mod support;\nmod synths;\n", 1))?;
    }
    if let Ok(code) = super::views::context::emit_ambient(&ambient, &models.schema) {
        let path = rust_app.join("src/views/context.rs");
        let current = std::fs::read_to_string(&path)?;
        if let Some(at) = current.find("#[derive(Debug, Clone, serde::Serialize)]\npub struct Ambient {") {
            std::fs::write(&path, format!("{}{code}", &current[..at]))?;
        }
    }
    Ok(report)
}

fn auth_flows(rust_app: &Path) -> std::collections::BTreeMap<String, emit::Flow> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(code) = std::fs::read_to_string(rust_app.join("src/auth/components.rs")) else { return out };
    for line in code.lines().filter(|l| l.contains("-> laravel::Result<super::Outcome>")) {
        let (is_async, rest) = match line.strip_prefix("pub async fn ") {
            Some(rest) => (true, rest),
            None => (false, line.strip_prefix("pub fn ").unwrap_or_default()),
        };
        let Some((name, rest)) = rest.split_once('(') else { continue };
        let Some((params, _)) = rest.split_once(") ->") else { continue };
        let params = params.split(", ").filter_map(|p| p.split_once(": ")).map(|(n, t)| (n.to_owned(), t.to_owned())).collect();
        out.insert(name.to_owned(), emit::Flow { is_async, params });
    }
    out
}

fn auth_actions(php_app: &Path, rust_app: &Path) -> std::collections::BTreeMap<String, hook::Action> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(code) = std::fs::read_to_string(rust_app.join("src/auth/actions.rs")) else { return out };
    for entry in walkdir::WalkDir::new(php_app.join("app/Actions")).into_iter().flatten() {
        let Some(class) = std::fs::read_to_string(entry.path()).ok().and_then(|s| super::ast::parse_class(&s)) else { continue };
        let Some(execute) = class.methods.iter().find(|m| m.name == "execute") else { continue };
        let rust = crate::naming::snake(&class.name);
        let Some(at) = code.find(&format!("pub async fn {rust}(request: &laravel::http::Request")) else { continue };
        let signature = &code[at..code[at..].find(')').map_or(code.len(), |i| at + i)];
        let params: Vec<String> = signature.split(", ").skip(1).filter_map(|p| p.split_once(": ").map(|(_, t)| t.to_owned())).collect();
        if params.len() != execute.params.len() {
            continue;
        }
        let defaults = execute.params.iter().map(|p| p.default.clone()).collect();
        out.insert(format!("{}\\{}", class.namespace, class.name), hook::Action { rust, params, defaults });
    }
    out
}

fn number_settings(php_app: &Path) -> std::collections::BTreeMap<String, i64> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(source) = std::fs::read_to_string(php_app.join("app/Classes/Settings.php")) else { return out };
    let mut rest = source.as_str();
    while let Some(i) = rest.find("'name' => '") {
        rest = &rest[i + 11..];
        let name = rest.split('\'').next().unwrap_or_default().to_owned();
        let block = &rest[..rest.find("'name' => '").unwrap_or(rest.len())];
        if block.contains("'type' => 'number'")
            && let Some(j) = block.find("'default' => ")
            && let Ok(value) = block[j + 13..].split(|c: char| !c.is_ascii_digit() && c != '-').next().unwrap_or_default().parse()
        {
            out.insert(name, value);
        }
    }
    out
}

fn listened(php_app: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in ["app/Listeners", "app/Providers", "app/Observers", "extensions"] {
        for entry in walkdir::WalkDir::new(php_app.join(dir)).into_iter().flatten() {
            if entry.path().extension().is_none_or(|e| e != "php") {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
            for line in source.lines() {
                if let Some(name) = line.trim().strip_prefix("use ").and_then(|l| l.strip_suffix(';')) {
                    out.insert(name.split(" as ").next().unwrap_or(name).trim_start_matches('\\').to_owned());
                }
            }
        }
    }
    out
}

fn view_lines(php_app: &Path, class: &LwClass) -> usize {
    let Some(render) = class.func("render") else { return 0 };
    let text = format!("{:?}", render.method.body);
    let marker = "Call(\"view\", [Arg { name: None, value: Str(\"";
    let Some(start) = text.find(marker) else { return 0 };
    let Some(view) = text[start + marker.len()..].split('"').next() else { return 0 };
    let path = php_app.join("themes/default/views").join(format!("{}.blade.php", view.replace('.', "/")));
    std::fs::read_to_string(path).map(|s| s.lines().filter(|l| !l.trim().is_empty()).count()).unwrap_or(0)
}

fn page_guard(php_app: &Path, schema: &super::schema::Schema, signatures: &std::collections::BTreeMap<String, super::lower::Signature>, fqcn: &str) -> Result<String, Gap> {
    let file = php_app.join("app").join(fqcn.trim_start_matches("App\\").replace('\\', "/")).with_extension("php");
    let class = std::fs::read_to_string(&file).ok().and_then(|s| super::ast::parse_class(&s)).ok_or_else(|| Gap::Unbound(format!("middleware {fqcn}")))?;
    let key = schema.by_fqcn.get(fqcn).ok_or_else(|| Gap::Pending(format!("middleware {fqcn} was not lowered")))?;
    let info = schema.model(key).ok_or_else(|| Gap::Pending(format!("middleware {fqcn} was not lowered")))?;
    if !info.fields.is_empty() {
        return Err(Gap::Unsupported(format!("middleware {fqcn} with properties")));
    }
    let handle = class.methods.iter().find(|m| m.name == "handle").ok_or_else(|| Gap::Unbound(format!("{fqcn}::handle")))?;
    let request = handle.params.first().map(|p| p.name.clone()).unwrap_or_default();
    let Some((Stmt::Return(Some(_)), steps)) = handle.body.split_last() else { return Err(Gap::Unsupported(format!("{fqcn}::handle that does not end by passing the request on"))) };
    let mut lines = Vec::new();
    let (mut user, mut session) = (false, false);
    for step in steps {
        let Stmt::Expr(Expr::Method(recv, method, args)) = step else { return Err(Gap::Unsupported(format!("{fqcn}::handle beyond calls to its own methods"))) };
        if !matches!(&**recv, Expr::Var(v) if v == "this") || !matches!(args.as_slice(), [a] if matches!(&a.value, Expr::Var(v) if *v == request)) {
            return Err(Gap::Unsupported(format!("{fqcn}::handle beyond calls to its own methods")));
        }
        let sig = signatures.get(&format!("{key}::{method}")).ok_or_else(|| Gap::Pending(format!("{key}::{method}")))?;
        let mut call = vec!["&request".to_owned()];
        if sig.ambient {
            user = true;
            call.push("auth_user.as_ref()".into());
        }
        if sig.ambient_session {
            session = true;
            call.push("session".into());
        }
        if sig.ambient_request {
            return Err(Gap::Unsupported(format!("{key}::{method} reads the request twice")));
        }
        lines.push(format!("    middleware.{}({}){};", sig.name, call.join(", "), if sig.is_async { ".await?" } else if sig.fallible { "?" } else { "" }));
    }
    let mut prelude = vec![format!("    let middleware = {} {{}};", schema.path(key))];
    if user {
        prelude.push("    let auth_user = request.user::<crate::models::User>().await?;".into());
    }
    if session {
        prelude.push("    let session = request.session().ok();".into());
    }
    Ok(prelude.into_iter().chain(lines).collect::<Vec<_>>().join("\n"))
}

#[allow(clippy::too_many_arguments)]
fn page_route(
    route: &crate::probe::Route,
    unit: &Unit,
    generated_auth: bool,
    page_middleware: &std::collections::BTreeMap<String, Result<String, Gap>>,
    schema: &super::schema::Schema,
    policies: &std::collections::BTreeMap<String, String>,
    php_app: &Path,
) -> Result<PageRoute, Gap> {
    let mut guards = Vec::new();
    let mut abilities = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    let (mut auth, mut verified) = (false, false);
    for middleware in &route.middleware {
        match middleware.rsplit('\\').next().unwrap_or(middleware) {
            "web" => {}
            "guest" => guards.push("crate::livewire::guest(&request)"),
            "auth" => auth = true,
            "MustVerfiyEmail" => verified = true,
            other if other.starts_with("can:") => abilities.push(other.trim_start_matches("can:").to_owned()),
            other => match page_middleware.get(other) {
                Some(Ok(code)) => steps.push(code.clone()),
                Some(Err(gap)) => return Err(prefix_gap(gap.clone(), &format!("route middleware {other} on /{}", route.uri))),
                None => return Err(Gap::Unbound(format!("route middleware {other} on /{}", route.uri))),
            },
        }
    }
    if (auth || verified) && !generated_auth {
        return Err(Gap::Pending(format!("signed-in pages need the generated src/auth module on /{}", route.uri)));
    }
    let function = ident(&unit.module);
    let mut args = Vec::new();
    match route.parameters.as_slice() {
        [] => {}
        [one] => args.push(format!("Params({}): Params<String>", ident(one))),
        many => {
            let names: Vec<String> = many.iter().map(|p| ident(p)).collect();
            args.push(format!("Params(({})): Params<({})>", names.join(", "), vec!["String"; many.len()].join(", ")));
        }
    }
    args.push("request: Request".into());
    let mut body = String::new();
    for guard in &guards {
        let _ = writeln!(body, "    if let Some(response) = {guard}.await? {{\n        return Ok(response);\n    }}");
    }
    let mut bound = Vec::new();
    for (param, column) in &route.binding_fields {
        let Some((_, field, model)) = unit.record_fields.iter().find(|(php, _, _)| php == param) else { continue };
        let info = schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
        let (column_field, _) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
        let path = schema.path(model);
        let _ = writeln!(body, "    let {} = {path}::first_where({path}::{column_field}.eq({})).await?.ok_or_else(|| laravel::abort(404))?;", ident(param), ident(param));
        bound.push((param.clone(), field.clone()));
    }
    for (param, field, model) in &unit.record_fields {
        if !route.parameters.contains(param) || bound.iter().any(|(b, _)| b == param) {
            continue;
        }
        let source = std::fs::read_to_string(php_app.join(format!("app/Models/{model}.php"))).unwrap_or_default();
        if source.contains("function resolveRouteBinding") || source.contains("function getRouteKeyName") {
            return Err(Gap::Unsupported(format!("route binding of {model} by a custom key on /{}", route.uri)));
        }
        let info = schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
        let (key, key_ty) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
        let path = schema.path(model);
        let name = ident(param);
        let _ = writeln!(body, "    let {name} = {path}::first_where({path}::{key}.eq({name}.parse::<{key_ty}>().map_err(|_| laravel::abort(404))?)).await?.ok_or_else(|| laravel::abort(404))?;");
        bound.push((param.clone(), field.clone()));
    }
    if !abilities.is_empty() {
        let _ = writeln!(body, "    let auth_user = request.user::<crate::models::User>().await?;");
    }
    for ability in &abilities {
        let (ability, param) = ability.split_once(',').ok_or_else(|| Gap::Unsupported(format!("route middleware can:{ability} without a record on /{}", route.uri)))?;
        let (_, _, model) = unit.record_fields.iter().find(|(php, _, _)| php == param).filter(|_| bound.iter().any(|(b, _)| b == param)).ok_or_else(|| Gap::Unsupported(format!("route middleware can:{ability},{param} on /{}", route.uri)))?;
        let check = policies.get(&format!("{model}::{ability}")).ok_or_else(|| Gap::Unbound(format!("{model}Policy::{ability}() (route middleware on /{})", route.uri)))?;
        let _ = writeln!(
            body,
            "    {{
        let policy_user = auth_user.as_ref().ok_or_else(|| laravel::abort(403))?;
        let policy_target = &{};
        if !({check}) {{
            return Err(laravel::abort(403));
        }}
    }}",
            ident(param)
        );
    }
    for code in &steps {
        let _ = writeln!(body, "{code}");
    }
    let plain: Vec<&String> = route.parameters.iter().filter(|p| !bound.iter().any(|(b, _)| b == *p)).collect();
    let map = if plain.is_empty() {
        "serde_json::Map::new()".to_owned()
    } else {
        let entries: Vec<String> = plain.iter().map(|p| format!("({}.to_owned(), serde_json::Value::String({}))", rust_string(p), ident(p))).collect();
        format!("serde_json::Map::from_iter([{}])", entries.join(", "))
    };
    let component = if bound.is_empty() {
        format!("components::{}::{}::default()", unit.module, unit.rust)
    } else {
        let fields: Vec<String> = bound.iter().map(|(param, field)| format!("{field}: livewire::Record::new({})", ident(param))).collect();
        format!("components::{}::{} {{ {}, ..Default::default() }}", unit.module, unit.rust, fields.join(", "))
    };
    let title = unit.layout.title.clone().map_or_else(|| "None".to_owned(), |t| format!("Some({t})"));
    let _ = write!(
        body,
        "    let layout = crate::livewire::Layout {{ title: {title}, sidebar: {}, image: None }};\n    crate::livewire::page(request, {component}, {map}, layout).await",
        unit.layout.sidebar
    );
    let marker = if route.name.as_deref() == Some("login") { "#[laravel::auth::page(login)]\n" } else { "" };
    let handler = format!("{marker}pub async fn {function}({}) -> laravel::Result<Response> {{\n{body}\n}}\n", args.join(", "));
    let path = rust_string(&format!("/{}", route.uri.trim_start_matches('/')));
    let mut registration = format!("route.get({path}, handlers::{function})");
    if verified {
        registration.push_str(".middleware(crate::auth::must_verfiy_email)");
    }
    if auth {
        registration.push_str(".middleware(Authenticate::via::<crate::auth::UserSessions>())");
    }
    registration.push(';');
    Ok(PageRoute { registration, handler, uri: route.uri.trim_matches('/').to_owned(), authenticated: auth, verified })
}

fn prefix_gap(gap: Gap, at: &str) -> Gap {
    match gap {
        Gap::Unbound(s) => Gap::Unbound(format!("{s} ({at})")),
        Gap::Untyped(s) => Gap::Untyped(format!("{s} ({at})")),
        Gap::Unsupported(s) => Gap::Unsupported(format!("{s} ({at})")),
        Gap::Pending(s) => Gap::Pending(format!("{s} ({at})")),
        Gap::Hook(s) => Gap::Hook(format!("{s} ({at})")),
    }
}

fn write(rust_app: &Path, probe: &Probe, schema: &super::schema::Schema, units: &[(Unit, Option<PageRoute>)], page: &view::Converted) -> Result<()> {
    let dir = rust_app.join("src/livewire");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(dir.join("components"))?;
    let views_dir = rust_app.join("resources/views/livewire");
    if views_dir.exists() {
        std::fs::remove_dir_all(&views_dir)?;
    }
    std::fs::write(dir.join("support.rs"), SUPPORT)?;
    runtime::ship(rust_app)?;
    let mut mods = String::new();
    for (unit, _) in units {
        std::fs::write(dir.join(format!("components/{}.rs", unit.module)), &unit.code)?;
        let _ = writeln!(mods, "pub mod {};", unit.module);
        for (view, text) in &unit.templates {
            let path = rust_app.join("resources/views").join(format!("{}.html", view.replace('.', "/")));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    std::fs::write(dir.join("components/mod.rs"), mods)?;
    for (view, text) in &page.outputs {
        let path = rust_app.join("resources/views").join(format!("{}.html", view.replace('.', "/")));
        if !path.exists() || view == &page.view {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    let user = if page.call.contains("auth_user") { "    let auth_user: Option<crate::models::User> = request.user().await?;\n    let auth_user = auth_user.as_ref();\n" } else { "" };
    std::fs::write(
        dir.join("page.rs"),
        format!(
            "use laravel::prelude::*;\n{}\nuse super::Layout;\n\npub async fn layout({}: &Request, layout: &Layout) -> laravel::Result<laravel::view::View> {{\n{user}    let context = {};\n    Ok(view(LivewirePage::VIEW, context))\n}}\n{}",
            if page.code.contains("Timestamp") { "use laravel::time::Timestamp;\n" } else { "" },
            if user.is_empty() { "_request" } else { "request" },
            page.call,
            page.code
        ),
    )?;
    let pages: Vec<&PageRoute> = units.iter().filter_map(|(_, p)| p.as_ref()).collect();
    let mut code = String::from("pub mod components;\nmod handlers;\nmod page;\nmod support;\n\n");
    if units.iter().any(|(u, _)| u.code.contains("crate::livewire::properties::")) {
        std::fs::write(dir.join("properties.rs"), PROPERTIES)?;
        code = code.replacen("mod page;\n", "mod page;\npub mod properties;\n", 1);
    }
    if pages.iter().any(|p| p.registration.contains("Authenticate")) {
        code.push_str("use laravel::auth::Authenticate;\n");
    }
    code.push_str("use laravel::prelude::*;\n\npub use support::*;\n\n");
    let registered: Vec<String> = units.iter().map(|(u, _)| format!("        components::{}::{},", u.module, u.rust)).collect();
    let _ = write!(code, "livewire::components! {{\n    pub struct Components {{\n{}\n    }}\n}}\n\n", registered.join("\n"));
    let mut models = BTreeSet::new();
    for (unit, _) in units {
        models.extend(unit.records.iter().cloned());
    }
    let records: Vec<String> = models
        .iter()
        .filter_map(|m| schema.by_fqcn.iter().find(|(_, k)| *k == m).map(|(fqcn, _)| format!("    {} => {},", schema.path(m), rust_string(fqcn))))
        .collect();
    if !records.is_empty() {
        let _ = write!(code, "livewire::records! {{\n{}\n}}\n\n", records.join("\n"));
    }
    code.push_str("pub const ROUTES: &[(&str, &str)] = &[\n");
    let mut seen = BTreeSet::new();
    for route in &probe.routes {
        if let Some(name) = &route.name
            && !name.starts_with("filament.")
            && !name.starts_with("livewire.")
            && seen.insert(name.clone())
        {
            let _ = writeln!(code, "    ({}, {}),", rust_string(name), rust_string(&format!("/{}", route.uri.trim_start_matches('/'))));
        }
    }
    code.push_str("];\n\n");
    let names = |pick: fn(&PageRoute) -> bool| -> String { pages.iter().filter(|p| pick(p)).map(|p| rust_string(&p.uri)).collect::<Vec<_>>().join(", ") };
    let mut provider = String::from("pub fn provider<R: livewire::Registry>() -> livewire::LivewireServiceProvider<R> {\n    livewire::LivewireServiceProvider::new()\n        .update_uri(\"/paymenter/update\")\n        .release(\"a-a-a\")\n        .progress_color(\"hsl(var(--color-primary))\")\n        .fallback(crate::http::front_door::forward)");
    let (signed_in, verified) = (names(|p| p.authenticated), names(|p| p.verified));
    if !signed_in.is_empty() {
        let _ = write!(provider, "\n        .persistent_middleware(&[{signed_in}], signed_in)");
    }
    if !verified.is_empty() {
        let _ = write!(provider, "\n        .persistent_middleware(&[{verified}], verified)");
    }
    provider.push_str("\n}\n\npub fn routes(route: &mut Router) {\n");
    code.push_str(&provider);
    let mut handlers = String::from("use laravel::prelude::*;\n\nuse super::components;\n");
    for page in &pages {
        let _ = writeln!(code, "    {}", page.registration);
        let _ = write!(handlers, "\n{}", page.handler);
    }
    code.push_str("}\n");
    if rust_app.join("src/auth/components.rs").exists() {
        code.push_str("\npub fn outcome(cx: &mut livewire::Cx<'_>, outcome: crate::auth::Outcome) {\n    match outcome {\n        crate::auth::Outcome::Done => {}\n        crate::auth::Outcome::Error(field, message) => cx.add_error(field, message),\n        crate::auth::Outcome::Redirect(url, true) => cx.navigate(url),\n        crate::auth::Outcome::Redirect(url, false) => cx.redirect(url),\n    }\n}\n");
    }
    std::fs::write(dir.join("mod.rs"), code)?;
    std::fs::write(dir.join("handlers.rs"), handlers)?;
    add_module(rust_app)?;
    hook_routes(rust_app)?;
    bind_view_seams(rust_app)?;
    Ok(())
}

fn add_module(rust_app: &Path) -> Result<()> {
    let lib = rust_app.join("src/lib.rs");
    let code = std::fs::read_to_string(&lib)?;
    if !code.lines().any(|l| l.trim() == "pub mod livewire;") {
        std::fs::write(&lib, format!("pub mod livewire;\n{code}"))?;
    }
    let app = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&app)?;
    let code = regex::Regex::new(r"providers\.add\(\s*livewire::LivewireServiceProvider::<crate::livewire::Components>::new\(\)[^;]*\);").map_or(code.clone(), |r| r.replace(&code, "providers.add(crate::livewire::provider::<crate::livewire::Components>());").into_owned()).replace("providers.add(crate::livewire::provider());", "providers.add(crate::livewire::provider::<crate::livewire::Components>());");
    std::fs::write(&app, &code)?;
    if !code.contains("crate::livewire::provider::<") {
        let provider = "        .with_providers(|providers| {\n            providers.add(crate::livewire::provider::<crate::livewire::Components>());\n        })\n";
        std::fs::write(&app, code.replacen("Application::configure()\n", &format!("Application::configure()\n{provider}"), 1))?;
    }
    Ok(())
}

pub(crate) fn bind_view_seams(rust_app: &Path) -> Result<()> {
    if !rust_app.join("src/livewire/mod.rs").exists() {
        return Ok(());
    }
    let path = rust_app.join("src/views/mod.rs");
    let Ok(code) = std::fs::read_to_string(&path) else { return Ok(()) };
    let kept: Vec<&str> = code
        .lines()
        .filter(|l| !["\"livewire_styles\"", "\"livewire_scripts\"", "\"livewire_script_config\""].iter().any(|seam| l.contains(&format!("add_function({seam}"))))
        .collect();
    std::fs::write(path, format!("{}\n", kept.join("\n")))?;
    Ok(())
}

fn hook_routes(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("src/routes/web.rs");
    let Ok(code) = std::fs::read_to_string(&path) else { return Ok(()) };
    if code.contains("crate::livewire::routes(route);") {
        return Ok(());
    }
    let code = code.replacen("(_route: &mut Router) {}", "(route: &mut Router) {\n}", 1);
    let Some(i) = code.rfind('}') else { return Ok(()) };
    std::fs::write(path, format!("{}    crate::livewire::routes(route);\n{}", &code[..i], &code[i..]))?;
    Ok(())
}

pub fn print(report: &Report) {
    let generated = report.outcomes.iter().filter(|o| o.result.is_ok()).count();
    println!("Livewire components: {}, generated {generated}, skipped {}", report.outcomes.len(), report.outcomes.len() - generated);
    let (mut php, mut rust) = (0, 0);
    for outcome in &report.outcomes {
        match &outcome.result {
            Ok(done) => {
                php += outcome.php_lines;
                rust += done.rust_lines;
                let route = match &done.route {
                    None => "no page route".to_owned(),
                    Some(Ok(_)) => "native page route".to_owned(),
                    Some(Err(gap)) => format!("page route forwarded to PHP: {}", gap.detail()),
                };
                println!("  ok    {} ({}): {} PHP lines -> {} lines; {route}", outcome.name, outcome.class, outcome.php_lines, done.rust_lines);
            }
            Err(gap) => println!("  skip  {} ({}): {}: {}", outcome.name, outcome.class, gap.category(), gap.detail()),
        }
    }
    if php > 0 {
        println!("\nGenerated Rust and template lines per PHP line (class + view): {rust} / {php} = {:.2}", rust as f64 / php as f64);
    }
    if !report.notes.is_empty() {
        println!("\nNotes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}
