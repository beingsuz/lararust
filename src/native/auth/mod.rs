mod bind;
mod expr;
mod lower;
mod shape;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;

use self::lower::{Env, Kind, Lower, Unit};
use super::Report;
use super::ast::{self, Class, Expr, Method};
use super::lower::Gap;
use super::schema::Schema;
use super::ty::Ty;
use crate::naming::snake;

const SUPPORT: &str = include_str!("support.rs.in");

struct Source {
    class: Class,
    kind: Kind,
    file: String,
}

struct Emitted {
    kind: Kind,
    code: String,
    needs: BTreeSet<&'static str>,
}

pub fn emit(schema: &Schema, php_app: &Path, rust_app: &Path, report: &mut Report) -> Result<()> {
    let Some(resolve) = load(php_app, "app/Http/Middleware/ResolveUserSession.php", Kind::Middleware) else {
        return Ok(());
    };
    if schema.model("UserSession").is_none() || schema.model("User").is_none() {
        return Ok(());
    }
    let mut sources = vec![resolve];
    for class in web_group(php_app).into_iter().chain(route_middleware(php_app)) {
        let file = format!("app/Http/Middleware/{class}.php");
        if !sources.iter().any(|s| s.file == file)
            && let Some(source) = load(php_app, &file, Kind::Middleware)
        {
            sources.push(source);
        }
    }
    let actions = php_files(php_app, "app/Actions/Auth");
    let components = php_files(php_app, "app/Livewire/Auth");
    let mut action_sources: Vec<Source> = actions.iter().filter_map(|f| load(php_app, f, Kind::Action)).collect();
    action_sources.sort_by(|a, b| a.class.name.cmp(&b.class.name));
    let component_sources: Vec<Source> = components.iter().filter_map(|f| load(php_app, f, Kind::Component)).collect();

    let lang = translations(php_app);
    let model_methods = model_methods(rust_app);
    let events = events(php_app, rust_app);
    let stored = stored_shapes(&component_sources);
    let request_listeners = request_listeners(rust_app);
    let mut env = Env {
        schema,
        lang: &lang,
        model_methods: &model_methods,
        stored: &stored,
        events: &events,
        actions: &BTreeMap::new(),
        lottery: true,
        request_listeners: &request_listeners,
    };

    let mut emitted: Vec<Emitted> = Vec::new();
    let mut action_names = BTreeMap::new();
    for source in &action_sources {
        let name = snake(&source.class.name);
        if let Some(code) = lower_entry(&env, source, "execute", &name, report) {
            action_names.insert(format!("{}\\{}", source.class.namespace, source.class.name), name);
            emitted.push(code);
        }
    }
    env.actions = &action_names;
    let mut middleware = Vec::new();
    for source in &sources {
        let name = snake(&source.class.name);
        if let Some(code) = lower_entry(&env, source, "handle", &name, report) {
            middleware.push(name);
            emitted.push(code);
        }
    }
    for source in &component_sources {
        for method in source.class.methods.iter().filter(|m| m.name != "render" && !m.name.starts_with("__")) {
            let name = format!("{}_{}", snake(&source.class.name), snake(&method.name));
            if let Some(code) = lower_entry(&env, source, &method.name, &name, report) {
                emitted.push(code);
            }
        }
    }
    if !middleware.contains(&"resolve_user_session".to_owned()) {
        return Ok(());
    }

    let needs: BTreeSet<&'static str> = emitted.iter().flat_map(|e| e.needs.iter().copied()).collect();
    let dir = rust_app.join("src/auth");
    std::fs::create_dir_all(&dir)?;
    let mut mods = Vec::new();
    for (kind, file) in [(Kind::Action, "actions"), (Kind::Component, "components"), (Kind::Middleware, "middleware")] {
        let parts: Vec<&Emitted> = emitted.iter().filter(|e| e.kind == kind).collect();
        let path = dir.join(format!("{file}.rs"));
        if parts.is_empty() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let mut code = String::from("use laravel::http::IntoResponse as _;\n\n");
        if kind != Kind::Middleware || !parts.iter().any(|p| p.code.contains("into_response")) {
            code.clear();
        }
        if kind == Kind::Component && needs.contains("stored") {
            code.push_str(&stored_structs(&stored));
        }
        code.push_str(&parts.iter().map(|p| p.code.as_str()).collect::<Vec<_>>().join("\n"));
        std::fs::write(&path, code)?;
        mods.push(file);
    }
    std::fs::write(dir.join("mod.rs"), support(&mods, &needs))?;
    super::add_module(rust_app, "auth")?;
    dependency(rust_app, "hmac", "hmac = \"0.12\"")?;
    dependency(rust_app, "sha2", "sha2 = \"0.10\"")?;
    dependency(rust_app, "hex", "hex = \"0.4\"")?;
    if needs.contains("totp") {
        dependency(rust_app, "totp-rs", "totp-rs = { version = \"6\", default-features = false, features = [\"std\"] }")?;
    }
    let web: Vec<String> = web_group(php_app).iter().map(|c| snake(c)).filter(|m| middleware.contains(m)).collect();
    wire(rust_app, &web, report)?;
    signed_in_listeners(rust_app, report)?;
    report.notes.insert(
        "src/auth: Paymenter's user_sessions guard backs laravel::auth::Auth<User> through the UserSessions request guard; \
         it keeps Laravel's login_web and password_hash_web session keys, so a shared session signs in on both sides"
            .into(),
    );
    Ok(())
}

fn lower_entry(env: &Env<'_>, source: &Source, method: &str, name: &str, report: &mut Report) -> Option<Emitted> {
    let entry = source.class.methods.iter().find(|m| m.name == method)?;
    let label = format!("{}::{}", source.class.name, method);
    let mut helpers = BTreeMap::new();
    let mut code = Vec::new();
    let mut needs = BTreeSet::new();
    let mut php_lines = entry.lines;
    let mut pending: Vec<&Method> = this_calls(entry, &source.class);
    let mut done = BTreeSet::new();
    while let Some(helper) = pending.pop() {
        if !done.insert(helper.name.clone()) {
            continue;
        }
        for inner in this_calls(helper, &source.class) {
            if !done.contains(&inner.name) {
                pending.insert(0, inner);
            }
        }
    }
    let mut order: Vec<&Method> = source.class.methods.iter().filter(|m| done.contains(&m.name)).collect();
    let mut rounds = 0;
    while !order.is_empty() && rounds < 4 {
        rounds += 1;
        let mut left = Vec::new();
        for helper in order {
            let fn_name = format!("{}_{}", snake(&source.class.name), snake(&helper.name));
            if Lower::lottery(helper) {
                helpers.insert(helper.name.clone(), fn_name.clone());
                helpers.insert(format!("@{}", helper.name), "sync:bool".into());
                code.push(format!("fn {fn_name}() -> bool {{\n    laravel::config().session.lottery.draw()\n}}\n"));
                php_lines += helper.lines;
                continue;
            }
            let unit = Unit {
                class: &source.class.name,
                uses: &source.class.uses,
                kind: source.kind,
                method: helper,
                props: &source.class.props,
                helpers: &helpers,
                owned_request: false,
            };
            match Lower::new(env, &unit).run(&fn_name, false) {
                Ok(lowered) => {
                    helpers.insert(format!("#{}", helper.name), lowered.param_kinds.join(","));
                    let kind = if lowered.signature.contains("Option<laravel::http::Response>") {
                        "async:optresponse"
                    } else if lowered.signature.contains("Response>") {
                        "async:response"
                    } else if lowered.signature.contains("async") && lowered.signature.contains("<bool>") {
                        "async:bool"
                    } else if lowered.signature.contains("-> bool") {
                        "sync:bool"
                    } else {
                        "async:unit"
                    };
                    needs.extend(lowered.needs.iter().copied());
                    code.push(render(&lowered.signature, &lowered.body));
                    helpers.insert(helper.name.clone(), fn_name);
                    helpers.insert(format!("@{}", helper.name), kind.into());
                    php_lines += helper.lines;
                }
                Err(_) if rounds < 4 => left.push(helper),
                Err(gap) => {
                    report.skipped.push((source.class.name.clone(), helper.name.clone(), gap.clone()));
                    report.skipped.push((source.class.name.clone(), method.to_owned(), Gap::Pending(format!("{}::{}", source.class.name, helper.name))));
                    return None;
                }
            }
        }
        order = left;
    }
    if !order.is_empty() {
        report.skipped.push((source.class.name.clone(), method.to_owned(), Gap::Pending(label)));
        return None;
    }
    let unit = Unit {
        class: &source.class.name,
        uses: &source.class.uses,
        kind: source.kind,
        method: entry,
        props: &source.class.props,
        helpers: &helpers,
        owned_request: mutates_request(entry),
    };
    match Lower::new(env, &unit).run(name, true) {
        Ok(lowered) => {
            needs.extend(lowered.needs.iter().copied());
            for note in &lowered.notes {
                report.notes.insert(note.clone());
            }
            code.insert(0, render(&lowered.signature, &lowered.body));
            let text = code.join("\n");
            report.emitted.push((format!("auth::{}", source.class.name), method.to_owned(), php_lines, text.lines().count()));
            Some(Emitted { kind: source.kind, code: text, needs })
        }
        Err(gap) => {
            report.skipped.push((source.class.name.clone(), method.to_owned(), gap));
            None
        }
    }
}

fn render(signature: &str, body: &[String]) -> String {
    let mut out = format!("{signature} {{\n");
    for line in body {
        for l in line.lines() {
            if l.is_empty() {
                out.push('\n');
            } else {
                out.push_str(&format!("    {l}\n"));
            }
        }
    }
    out.push_str("}\n");
    out
}

fn this_calls<'c>(method: &Method, class: &'c Class) -> Vec<&'c Method> {
    let mut names = BTreeSet::new();
    for stmt in &method.body {
        shape::walk_stmt(stmt, &mut |e| {
            if let Expr::Method(recv, name, _) = e
                && matches!(&**recv, Expr::Var(v) if v == "this")
            {
                names.insert(name.clone());
            }
        });
    }
    class.methods.iter().filter(|m| names.contains(&m.name)).collect()
}

fn mutates_request(method: &Method) -> bool {
    let mut found = false;
    for stmt in &method.body {
        shape::walk_stmt(stmt, &mut |e| {
            if let Expr::Method(recv, name, _) = e
                && name == "set"
                && matches!(&**recv, Expr::Prop(_, p, _) if p == "attributes")
            {
                found = true;
            }
        });
    }
    found
}

fn load(php_app: &Path, file: &str, kind: Kind) -> Option<Source> {
    let source = std::fs::read_to_string(php_app.join(file)).ok()?;
    let class = ast::parse_class(&source)?;
    Some(Source { class, kind, file: file.to_owned() })
}

fn php_files(php_app: &Path, dir: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(php_app.join(dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "php"))
        .map(|e| format!("{dir}/{}", e.file_name().to_string_lossy()))
        .collect();
    out.sort();
    out
}

fn web_group(php_app: &Path) -> Vec<String> {
    let Ok(source) = std::fs::read_to_string(php_app.join("bootstrap/app.php")) else { return Vec::new() };
    let Some(start) = source.find("->web([") else { return Vec::new() };
    let Some(end) = source[start..].find("])") else { return Vec::new() };
    source[start..start + end]
        .split("::class")
        .filter_map(|chunk| chunk.rsplit(|c: char| !c.is_ascii_alphanumeric()).next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn route_middleware(php_app: &Path) -> Vec<String> {
    let Ok(source) = std::fs::read_to_string(php_app.join("routes/web.php")) else { return Vec::new() };
    let mut out = Vec::new();
    for line in source.lines().filter(|l| l.contains("'middleware'")) {
        for chunk in line.split("::class").collect::<Vec<_>>().iter().rev().skip(1) {
            if let Some(name) = chunk.rsplit(|c: char| !c.is_ascii_alphanumeric()).next()
                && !name.is_empty()
                && php_app.join(format!("app/Http/Middleware/{name}.php")).exists()
                && !out.contains(&name.to_owned())
            {
                out.push(name.to_owned());
            }
        }
    }
    out
}

fn translations(php_app: &Path) -> BTreeMap<String, String> {
    fn flatten(prefix: &str, e: &Expr, out: &mut BTreeMap<String, String>) {
        if let Expr::Array(items) = e {
            for (k, v) in items {
                let Some(Expr::Str(k)) = k else { continue };
                let key = format!("{prefix}.{k}");
                match v {
                    Expr::Str(text) => {
                        out.insert(key, text.clone());
                    }
                    nested => flatten(&key, nested, out),
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for file in php_files(php_app, "lang/en") {
        let Ok(source) = std::fs::read_to_string(php_app.join(&file)) else { continue };
        let name = file.trim_start_matches("lang/en/").trim_end_matches(".php");
        if let Some(e) = ast::parse_return(&source) {
            flatten(name, &e, &mut out);
        }
    }
    out
}

fn model_methods(rust_app: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::new();
    for (model, file) in [("UserSession", "user_session"), ("User", "user")] {
        let Ok(code) = std::fs::read_to_string(rust_app.join(format!("src/models/{file}.rs"))) else { continue };
        let names = code
            .lines()
            .filter_map(|l| {
                let l = l.trim_start();
                let rest = l.strip_prefix("pub async fn ").or_else(|| l.strip_prefix("pub fn "))?;
                Some(rest.split('(').next()?.to_owned())
            })
            .collect();
        out.insert(model.to_owned(), names);
    }
    out
}

fn events(php_app: &Path, rust_app: &Path) -> BTreeMap<String, (String, Vec<String>)> {
    let mut generated = String::new();
    for entry in std::fs::read_dir(rust_app.join("src/events")).into_iter().flatten().flatten() {
        generated.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
    }
    let mut out = BTreeMap::new();
    for file in php_files(php_app, "app/Events/Auth") {
        let Some(source) = load(php_app, &file, Kind::Action) else { continue };
        let rust = format!("Auth{}", source.class.name);
        if !generated.contains(&format!("pub struct {rust} ")) {
            continue;
        }
        let text = std::fs::read_to_string(php_app.join(&file)).unwrap_or_default();
        let Some(ctor) = text.split("function __construct(").nth(1).and_then(|r| r.split(')').next()) else { continue };
        let fields = ctor
            .split(',')
            .filter_map(|p| p.split('$').nth(1))
            .map(|name| snake(name.trim()))
            .filter(|name| !name.is_empty())
            .collect();
        out.insert(format!("{}\\{}", source.class.namespace, source.class.name), (rust, fields));
    }
    out
}

pub fn session_dates(php_app: &Path) -> Vec<String> {
    let components: Vec<Source> = php_files(php_app, "app/Livewire/Auth").iter().filter_map(|f| load(php_app, f, Kind::Component)).collect();
    let mut dates: Vec<String> = stored_puts(&components)
        .into_iter()
        .flat_map(|(key, fields)| fields.into_iter().filter(|(_, ty)| *ty == Ty::Zoned).map(move |(field, _)| format!("{key}.{field}")))
        .collect();
    dates.sort();
    dates.dedup();
    dates
}

fn stored_shapes(components: &[Source]) -> BTreeMap<String, Vec<(String, Ty)>> {
    stored_puts(components).into_iter().map(|(key, fields)| (shape::stored_name(&key), fields)).collect()
}

fn stored_puts(components: &[Source]) -> Vec<(String, Vec<(String, Ty)>)> {
    let mut out = Vec::new();
    for source in components {
        for method in &source.class.methods {
            for stmt in &method.body {
                shape::walk_stmt(stmt, &mut |e| {
                    if let Expr::Static(class, name, args) = e
                        && class == "Session"
                        && name == "put"
                        && let [key, value] = args.as_slice()
                        && let (Expr::Str(key), Expr::Array(items)) = (&key.value, &value.value)
                    {
                        let mut fields = Vec::new();
                        for (k, v) in items {
                            let Some(Expr::Str(k)) = k else { return };
                            let ty = match v {
                                _ if k.ends_with("_id") => Ty::Int("u64"),
                                Expr::Bool(_) => Ty::Bool,
                                Expr::Prop(recv, prop, _)
                                    if matches!(&**recv, Expr::Var(t) if t == "this")
                                        && source.class.props.iter().any(|(p, t, _)| p == prop && t.as_deref() == Some("bool")) =>
                                {
                                    Ty::Bool
                                }
                                Expr::Method(recv, _, _) if matches!(&**recv, Expr::Call(f, _) if f == "now") => Ty::Zoned,
                                _ => return,
                            };
                            fields.push((k.clone(), ty));
                        }
                        out.push((key.clone(), fields));
                    }
                });
            }
        }
    }
    out
}

fn stored_structs(stored: &BTreeMap<String, Vec<(String, Ty)>>) -> String {
    let mut out = String::new();
    for (name, fields) in stored {
        out.push_str(&format!("#[derive(serde::Serialize, serde::Deserialize)]\nstruct {name} {{\n"));
        for (field, ty) in fields {
            let rust = match ty {
                Ty::Int(t) => (*t).to_owned(),
                Ty::Bool => "bool".into(),
                Ty::Zoned => "laravel::time::Timestamp".into(),
                other => format!("{other:?}"),
            };
            out.push_str(&format!("    {}: {rust},\n", crate::naming::ident(field)));
        }
        out.push_str("}\n\n");
    }
    out
}

fn support(mods: &[&str], needs: &BTreeSet<&'static str>) -> String {
    let mut out = String::new();
    for m in mods {
        out.push_str(&format!("mod {m};\n"));
    }
    out.push('\n');
    let mut sections = SUPPORT.split("\n@@ ");
    let head = sections.next().unwrap_or_default();
    out.push_str(head.trim_start_matches("@@ ").split_once('\n').map_or("", |(_, b)| b));
    for m in mods {
        out.push_str(&format!("pub use {m}::*;\n"));
    }
    for section in sections {
        let (name, body) = section.split_once('\n').unwrap_or((section, ""));
        let wanted = match name.trim() {
            "always" => true,
            other => needs.contains(other),
        };
        if wanted {
            out.push('\n');
            out.push_str(body.trim_end());
            out.push('\n');
        }
    }
    out
}

fn dependency(rust_app: &Path, name: &str, line: &str) -> Result<()> {
    let path = rust_app.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path)?;
    if manifest.lines().any(|l| l.starts_with(&format!("{name} ="))) {
        return Ok(());
    }
    let Some(at) = manifest.find("[dependencies]\n") else { return Ok(()) };
    let insert = at + "[dependencies]\n".len();
    std::fs::write(&path, format!("{}{line}\n{}", &manifest[..insert], &manifest[insert..]))?;
    Ok(())
}

fn wire(rust_app: &Path, middleware: &[String], report: &mut Report) -> Result<()> {
    let path = rust_app.join("src/app.rs");
    let mut code = std::fs::read_to_string(&path)?;
    let head = "            middleware.web(|auth| {\n";
    if let Some(start) = code.find(head)
        && let Some(len) = code[start..].find("            });\n")
    {
        code.replace_range(start..start + len + "            });\n".len(), "");
    }
    let anchor = "            middleware.web(|web| {\n";
    let Some(at) = code.find(anchor) else {
        report.notes.insert("src/app.rs: no web middleware group to wire crate::auth into; add it by hand".into());
        return Ok(());
    };
    let mut block = format!("{head}                auth.append(crate::auth::queue_cookies)\n");
    for name in middleware {
        block.push_str(&format!("                    .append(crate::auth::{name})\n"));
    }
    block.push_str("                    .append(laravel::auth::Authenticate::via::<crate::auth::UserSessions>().optional());\n            });\n");
    code.insert_str(at, &block);
    std::fs::write(&path, code)?;
    Ok(())
}

fn request_listeners(rust_app: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let function = regex::Regex::new(r"pub async fn (\w+_with_request)\(\s*request: &laravel::http::Request,?\s*(?:_?event: &crate::events::(\w+))?").expect("regex");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(rust_app.join("src/listeners")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        let code = std::fs::read_to_string(&path).unwrap_or_default();
        for found in function.captures_iter(&code) {
            let event = found.get(2).map_or("logout", |m| m.as_str());
            out.entry(event.to_owned()).or_default().push(found[1].to_owned());
        }
    }
    out
}

fn signed_in_listeners(rust_app: &Path, report: &mut Report) -> Result<()> {
    let none = "let auth_user: Option<&'static crate::models::User> = None;";
    let queue_note = "listeners and jobs that reach Auth::user() run with no signed-in user (auth_user = None), as PHP does on a queue worker";
    if report.notes.remove(queue_note) {
        report.notes.insert("jobs that reach Auth::user() run with no signed-in user (auth_user = None), as PHP does on a queue worker".into());
    }
    for entry in std::fs::read_dir(rust_app.join("src/listeners")).into_iter().flatten().flatten() {
        let path = entry.path();
        let code = std::fs::read_to_string(&path)?;
        if !code.contains(none) {
            continue;
        }
        let mut out = String::new();
        for line in code.lines() {
            match line.strip_suffix(none) {
                Some(indent) => {
                    out.push_str(&format!("{indent}let auth_user = crate::auth::signed_in().await?;\n"));
                    out.push_str(&format!("{indent}let auth_user = auth_user.as_ref();\n"));
                }
                None => {
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        std::fs::write(&path, out)?;
        report.notes.insert(format!(
            "{}: reads the request's signed-in user from crate::auth::signed_in()",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::schema::ModelInfo;

    fn schema() -> Schema {
        let mut schema = Schema::default();
        let mut session = ModelInfo { name: "UserSession".into(), ..Default::default() };
        for (column, ty) in [("id", Ty::Int("u64")), ("ulid", Ty::Ulid), ("user_id", Ty::Int("u64"))] {
            session.fields.insert(column.into(), (column.into(), ty));
        }
        schema.models.insert("UserSession".into(), session);
        schema.models.insert("User".into(), ModelInfo { name: "User".into(), ..Default::default() });
        schema
    }

    fn lowered(php: &str, method: &str, kind: Kind) -> Result<String, Gap> {
        let class = ast::parse_class(php).expect("class");
        let schema = schema();
        let empty = BTreeMap::new();
        let env = Env {
            schema: &schema,
            lang: &BTreeMap::new(),
            model_methods: &BTreeMap::new(),
            stored: &BTreeMap::new(),
            events: &BTreeMap::new(),
            actions: &empty,
            lottery: true,
            request_listeners: &BTreeMap::new(),
        };
        let entry = class.methods.iter().find(|m| m.name == method).expect("method");
        let helpers = BTreeMap::new();
        let unit = Unit { class: &class.name, uses: &class.uses, kind, method: entry, props: &class.props, helpers: &helpers, owned_request: false };
        Lower::new(&env, &unit).run("logout", true).map(|l| render(&l.signature, &l.body))
    }

    #[test]
    fn lowers_a_logout_action_onto_the_session_and_cookie_seams() {
        let php = "<?php\nclass Logout {\n    public function execute(): void\n    {\n        if (Session::has('user_session')) {\n            $token = UserSession::firstWhere('ulid', Session::get('user_session'));\n            if ($token) {\n                $token->delete();\n            }\n        }\n        Session::invalidate();\n        Cookie::queue(Cookie::forget('paymenter_remember'));\n        Auth::logout();\n    }\n}\n";
        let code = lowered(php, "execute", Kind::Action).expect("lowered");
        assert!(code.starts_with("pub async fn logout(request: &laravel::http::Request) -> laravel::Result<()> {"), "{code}");
        assert!(code.contains("crate::models::UserSession::first_where(crate::models::UserSession::ulid.eq(ulid)).await?"), "{code}");
        assert!(code.contains("if let Some(token) = token {\n            token.delete().await?;"), "{code}");
        assert!(code.contains("super::queue_cookie(request, laravel::cookie::Removal::from(\"paymenter_remember\"))?;"), "{code}");
        assert!(code.contains("super::auth_logout(request.session()?);\n    Ok(())\n}"), "{code}");
    }

    #[test]
    fn skips_a_body_with_an_unbound_facade() {
        let php = "<?php\nclass Boot {\n    public function execute(): void\n    {\n        App::environment('local');\n    }\n}\n";
        let gap = lowered(php, "execute", Kind::Action).expect_err("skipped");
        assert_eq!(gap.detail(), "App::environment()");
    }

    #[test]
    fn negates_without_redundant_parentheses() {
        assert_eq!(shape::negate("token.is_none()"), "token.is_some()");
        assert_eq!(shape::negate("!(a && b)"), "a && b");
        assert_eq!(shape::negate("check(a, b)"), "!check(a, b)");
        assert_eq!(shape::negate("a < b"), "!(a < b)");
        assert_eq!(shape::stored_name("2fa"), "Stored2fa");
    }

    #[test]
    fn keeps_support_sections_to_what_the_code_needs() {
        let plain = support(&["actions"], &BTreeSet::new());
        assert!(plain.starts_with("mod actions;\n\nuse std::sync"));
        assert!(plain.contains("pub use actions::*;"));
        assert!(!plain.contains("verify_totp") && !plain.contains("enum Outcome"));
        let full = support(&["components"], &BTreeSet::from(["totp", "outcome"]));
        assert!(full.contains("fn verify_totp(") && full.contains("pub enum Outcome"));
    }

    #[test]
    fn wires_the_guard_ahead_of_the_web_group_once() {
        let dir = std::env::temp_dir().join(format!("lararust-auth-wire-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).expect("dir");
        let app = "        .with_middleware(|middleware, _| {\n            middleware.web(|web| {\n                web.append(inertia::middleware(HandleInertiaRequests));\n            });\n        })\n";
        std::fs::write(dir.join("src/app.rs"), app).expect("write");
        let mut report = Report::default();
        wire(&dir, &["resolve_user_session".into()], &mut report).expect("wired");
        wire(&dir, &["resolve_user_session".into(), "lock_session".into()], &mut report).expect("again");
        let code = std::fs::read_to_string(dir.join("src/app.rs")).expect("read");
        assert_eq!(code.matches("crate::auth::queue_cookies").count(), 1);
        assert_eq!(
            code,
            "        .with_middleware(|middleware, _| {\n            middleware.web(|auth| {\n                auth.append(crate::auth::queue_cookies)\n                    .append(crate::auth::resolve_user_session)\n                    .append(crate::auth::lock_session)\n                    .append(laravel::auth::Authenticate::via::<crate::auth::UserSessions>().optional());\n            });\n            middleware.web(|web| {\n                web.append(inertia::middleware(HandleInertiaRequests));\n            });\n        })\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
