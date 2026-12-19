mod chain;
mod hook;
mod meta;
mod nav;
mod policy;
mod emit;
mod form;
mod resource;
mod runtime;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use super::ast;
use super::lower::{Ctx, Gap, ParamInfo, indent};
use super::ty::Ty;
use crate::naming::rust_string;

#[derive(Debug)]
pub struct Outcome {
    pub class: String,
    pub php_lines: usize,
    pub result: Result<usize, Gap>,
    pub notes: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub outcomes: Vec<Outcome>,
    pub navigation: usize,
    pub notes: Vec<String>,
}

struct Panel {
    id: String,
    path: String,
    groups: Vec<String>,
}

fn panel(php_app: &Path) -> Result<Panel, Gap> {
    let source = std::fs::read_to_string(php_app.join("app/Providers/Filament/AdminPanelProvider.php")).map_err(|_| Gap::Unbound("AdminPanelProvider".into()))?;
    let text = |marker: &str| -> Option<String> { source.split(marker).nth(1)?.split('\'').nth(1).map(str::to_owned) };
    let id = text("->id(").ok_or_else(|| Gap::Untyped("panel id".into()))?;
    let path = text("->path(").ok_or_else(|| Gap::Untyped("panel path".into()))?;
    let groups = source
        .split("->navigationGroups([")
        .nth(1)
        .and_then(|rest| rest.split("])").next())
        .map(|list| list.split(',').filter_map(|g| g.trim().strip_prefix('\'').and_then(|g| g.strip_suffix('\'')).map(str::to_owned)).collect())
        .unwrap_or_default();
    Ok(Panel { id, path, groups })
}

fn theme_css(php_app: &Path) -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(php_app.join("public/default/manifest.json")).ok()?).ok()?;
    let file = manifest.get("resources/css/filament/admin/theme.css")?.get("file")?.as_str()?;
    Some(format!("default/{file}"))
}

fn livewire_version(php_app: &Path) -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(php_app.join("vendor/livewire/livewire/dist/manifest.json")).ok()?).ok()?;
    Some(manifest.get("/livewire.js")?.as_str()?.to_owned())
}

fn can_access(php_app: &Path, schema: &super::schema::Schema, signatures: &BTreeMap<String, super::lower::Signature>, panel_id: &str) -> Result<String, Gap> {
    let source = std::fs::read_to_string(php_app.join("app/Models/User.php")).map_err(|_| Gap::Unbound("User model".into()))?;
    let class = ast::parse_class(&source).ok_or_else(|| Gap::Untyped("User model".into()))?;
    let method = class.methods.iter().find(|m| m.name == "canAccessPanel").ok_or_else(|| Gap::Unbound("User::canAccessPanel()".into()))?;
    let info = schema.model("User").ok_or_else(|| Gap::Unbound("model User".into()))?;
    let fields = BTreeMap::new();
    let hook = hook::Filament { fields: &fields, panel: Some(panel_id), gate: None };
    let params: Vec<ParamInfo> = Vec::new();
    let mut ctx = Ctx::new(schema, info, signatures, false, params, Some(Ty::Bool), &method.body);
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let mut lines = ctx.body(&method.body)?;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    for (i, u) in ctx.uses.iter().enumerate() {
        lines.insert(i, format!("use {u};"));
    }
    Ok(format!("impl crate::models::User {{\n    pub async fn can_access_panel(&self) -> laravel::Result<bool> {{\n{}\n    }}\n}}\n", indent(&lines.join("\n"), 2)))
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    let models = super::run(php_app, rust_app)?;
    let mut signatures = BTreeMap::new();
    for ((model, key), (sig, attr)) in &models.signatures {
        signatures.insert(format!("{model}::{key}"), sig.clone());
        if let Some(attr) = attr {
            signatures.insert(format!("{model}::attr:{attr}"), sig.clone());
        }
    }
    let mut report = Report::default();
    let panel = panel(php_app).map_err(|g| anyhow::anyhow!("admin panel: {}", g.detail()))?;
    let dir = php_app.join("app/Admin/Resources");
    let mut parsed = Vec::new();
    for entry in walkdir::WalkDir::new(&dir).max_depth(2).sort_by_file_name().into_iter().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with("Resource.php") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        let Some(class) = ast::parse_class_with_invocations(&source) else { continue };
        let resource_dir = entry.path().parent().unwrap_or(&dir).to_path_buf();
        parsed.push((resource_dir, class, source.lines().count()));
    }
    let nav = nav::collect(php_app, &parsed);
    report.navigation = nav.items.len();
    report.notes.extend(nav.notes.iter().cloned());
    let mut generated = Vec::new();
    for (resource_dir, class, lines) in &parsed {
        let result = resource::parse(php_app, resource_dir, class);
        let (result, notes) = match result {
            Ok(r) => {
                let notes = r.notes.clone();
                (Ok(r), notes)
            }
            Err(gap) => (Err(gap), Vec::new()),
        };
        report.outcomes.push(Outcome { class: class.name.clone(), php_lines: *lines, result: result.as_ref().map(|_| 0).map_err(Clone::clone), notes });
        if let Ok(r) = result {
            generated.push(r);
        }
    }
    let models_used = nav::models(&parsed);
    let policies = policy::load(php_app, &models.schema, &signatures, &models_used);
    report.notes.extend(policies.notes.iter().cloned());
    let mut sigs = signatures.clone();
    let has_permission = match &policies.has_permission {
        Ok(code) => {
            sigs.insert("User::hasPermission".into(), policy::signature());
            Some(code.clone())
        }
        Err(gap) => {
            report.notes.push(format!("User::hasPermission(): {}: {}", gap.category(), gap.detail()));
            None
        }
    };
    let access = can_access(php_app, &models.schema, &sigs, &panel.id);
    let lowering = meta::Lowering { schema: &models.schema, signatures: &sigs, policies: &policies.policies };
    let navigation = navigation(&nav, &lowering, &policies.unguarded, &mut report.notes);
    let audits = audits(php_app, rust_app, &models.schema, &generated);
    let columns = columns(rust_app, &models.schema, &generated);
    let fillable = fillable(rust_app);
    let env = emit::Env { schema: &models.schema, signatures: &sigs, policies: &policies.policies, audits: &audits, columns: &columns, fillable: &fillable };
    let mut units = Vec::new();
    let mut icons = Vec::new();
    for r in &generated {
        let outcome = report.outcomes.iter_mut().find(|o| o.class == r.class).expect("outcome per resource");
        let emitted = match (&access, &has_permission) {
            (Err(gap), _) => Err(gap.clone()),
            (Ok(_), None) => Err(Gap::Unbound("User::hasPermission()".into())),
            _ => emit::emit(&env, r),
        };
        match emitted {
            Ok(unit) => {
                outcome.result = Ok(unit.code.lines().count());
                icons.extend(unit.icons.iter().cloned());
                units.push((r, unit));
            }
            Err(gap) => outcome.result = Err(gap),
        }
    }
    write(php_app, rust_app, &panel, &nav, &units, &icons, access.ok(), has_permission, &navigation)?;
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn write(
    php_app: &Path,
    rust_app: &Path,
    panel: &Panel,
    nav: &nav::Navigation,
    units: &[(&resource::Resource, emit::Emitted)],
    icons: &[String],
    access: Option<String>,
    has_permission: Option<String>,
    navigation: &str,
) -> Result<()> {
    let dir = rust_app.join("src/admin");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    if units.is_empty() {
        runtime::unship(rust_app)?;
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("resources"))?;
    runtime::ship(rust_app)?;
    let mut mods = String::new();
    for (_, unit) in units {
        std::fs::write(dir.join(format!("resources/{}.rs", unit.module)), &unit.code)?;
        let _ = writeln!(mods, "pub mod {};", unit.module);
    }
    std::fs::write(dir.join("resources/mod.rs"), mods)?;
    let base = format!("/{}", panel.path.trim_matches('/'));
    let mut code = String::from("pub mod resources;\n\nuse laravel::prelude::*;\n\n");
    let groups: Vec<String> = panel.groups.iter().map(|g| rust_string(g)).collect();
    let items: Vec<String> = nav
        .items
        .iter()
        .map(|item| {
            format!(
                "        filament::NavItem {{ label: {}, group: {}, icon: {}, active_icon: {}, sort: {}, path: {}, badge_color: {} }},",
                rust_string(&item.label),
                rust_string(&item.group),
                rust_string(&item.icon),
                rust_string(&item.active_icon),
                item.sort,
                rust_string(&format!("{base}{}", item.path)),
                rust_string(&item.badge_color)
            )
        })
        .collect();
    let _ = write!(
        code,
        "pub static PANEL: filament::Panel = filament::Panel {{\n    id: {},\n    path: {},\n    brand: \"Paymenter\",\n    theme_css: {},\n    livewire_version: {},\n    update_uri: \"/paymenter/update\",\n    groups: &[{}],\n    navigation: &[\n{}\n    ],\n}};\n\n",
        rust_string(&panel.id),
        rust_string(&base),
        rust_string(&theme_css(php_app).unwrap_or_default()),
        rust_string(&livewire_version(php_app).unwrap_or_default()),
        groups.join(", "),
        items.join("\n")
    );
    code.push_str("pub struct Admin;\n\nimpl filament::Admin for Admin {\n    type User = crate::models::User;\n\n    fn panel() -> &'static filament::Panel {\n        &PANEL\n    }\n\n    async fn user(request: &Request) -> laravel::Result<Option<crate::models::User>> {\n        request.user::<crate::models::User>().await\n    }\n\n    async fn can_access(user: &crate::models::User) -> laravel::Result<bool> {\n        user.can_access_panel().await\n    }\n\n    fn name(user: &crate::models::User) -> String {\n        user.name()\n    }\n\n    fn key(user: &crate::models::User) -> u64 {\n        user.id\n    }\n\n    async fn avatar(user: &crate::models::User) -> laravel::Result<String> {\n        Ok(user.get_filament_avatar_url().await?.unwrap_or_default())\n    }\n\n    async fn navigation(policy_user: &crate::models::User) -> laravel::Result<Vec<filament::NavState>> {\n        navigation(policy_user).await\n    }\n}\n\n");
    code.push_str(navigation);
    if let Some(access) = &access {
        code.push_str(access);
        code.push('\n');
    }
    if let Some(has_permission) = &has_permission {
        code.push_str(has_permission);
        code.push('\n');
    }
    let mut registered = vec!["        filament::Notifications,".to_owned()];
    let mut routes = String::new();
    let mut handlers = String::new();
    for (r, unit) in units {
        let ty = format!("resources::{}::{}", unit.module, unit.rust);
        for page in ["ListPage", "CreatePage", "EditPage"] {
            registered.push(format!("        filament::{page}<{ty}>,"));
        }
        let title = filament_title(&r.plural);
        let label = filament_title(&r.label);
        let slug = &r.slug;
        let module = &unit.module;
        let _ = writeln!(routes, "    route.get({}, {module}_list);", rust_string(&format!("{base}/{slug}")));
        let _ = writeln!(routes, "    route.get({}, {module}_create);", rust_string(&format!("{base}/{slug}/create")));
        let _ = writeln!(routes, "    route.get({}, {module}_edit);", rust_string(&format!("{base}/{slug}/{{record}}/edit")));
        let _ = write!(
            handlers,
            "\nasync fn {module}_list(request: Request) -> laravel::Result<Response> {{\n    filament::page::<Admin, filament::ListPage<{ty}>, Registry>(request, Default::default(), serde_json::Map::new(), {}.to_owned()).await\n}}\n\nasync fn {module}_create(request: Request) -> laravel::Result<Response> {{\n    filament::page::<Admin, filament::CreatePage<{ty}>, Registry>(request, Default::default(), serde_json::Map::new(), {}.to_owned()).await\n}}\n\nasync fn {module}_edit(Params(record): Params<String>, request: Request) -> laravel::Result<Response> {{\n    let params = serde_json::Map::from_iter([(\"record\".to_owned(), serde_json::Value::String(record))]);\n    filament::page::<Admin, filament::EditPage<{ty}>, Registry>(request, Default::default(), params, {}.to_owned()).await\n}}\n",
            rust_string(&title),
            rust_string(&format!("Create {label}")),
            rust_string(&format!("Edit {label}")),
        );
    }
    let _ = write!(code, "livewire::components! {{\n    pub struct Pages {{\n{}\n    }}\n}}\n\npub type Registry = (crate::livewire::Components, Pages);\n\n", registered.join("\n"));
    let mut icon_list: Vec<String> = Vec::new();
    for icon in icons {
        if let Some(svg) = nav::svg(php_app, icon) {
            icon_list.push(format!("({}, {})", rust_string(icon), rust_string(&svg)));
        }
    }
    let _ = write!(code, "pub fn icons() {{\n    filament::register_icons(&[{}]);\n}}\n\npub fn routes(route: &mut Router) {{\n    icons();\n{routes}}}\n{handlers}", icon_list.join(", "));
    std::fs::write(dir.join("mod.rs"), code)?;
    std::fs::write(rust_app.join("resources/views/filament/sidebar_footer.html"), "")?;
    hook_app(rust_app)?;
    Ok(())
}

fn navigation(nav: &nav::Navigation, lowering: &meta::Lowering, unguarded: &[String], notes: &mut Vec<String>) -> String {
    let mut helpers = String::new();
    let mut states = Vec::new();
    let mut counter = 0;
    let mut gate_fn = |body: String, helpers: &mut String| -> String {
        counter += 1;
        let user = if body.contains("policy_user") { "policy_user" } else { "_policy_user" };
        let _ = write!(helpers, "async fn gate_{counter}({user}: &crate::models::User) -> laravel::Result<bool> {{\n{body}\n}}\n\n");
        format!("gate_{counter}(policy_user).await?")
    };
    let access = |model: Option<&str>, meta: &meta::Meta| -> Result<String, Gap> {
        match (&meta.access, model) {
            (Some(body), _) => lowering.body(model.unwrap_or_default(), body, None),
            (None, Some(model)) if unguarded.iter().any(|m| m == model) => Ok("    Ok(true)".into()),
            (None, Some(model)) => {
                let code = lowering.policies.get(&format!("{model}::viewAny")).ok_or_else(|| Gap::Unbound(format!("{model}Policy::viewAny()")))?;
                Ok(format!("    Ok({code})"))
            }
            (None, None) => Ok("    Ok(true)".into()),
        }
    };
    for (index, item) in nav.items.iter().enumerate() {
        let gate = (|| -> Result<(Vec<String>, Option<String>), Gap> {
            let mut conditions = Vec::new();
            let (meta, own) = match &item.gate {
                nav::Gate::Page(meta) => (meta, Some(access(None, meta)?)),
                nav::Gate::Resource(model, meta) => (meta, Some(access(Some(model), meta)?)),
                nav::Gate::Cluster(meta, members) => {
                    let mut any = Vec::new();
                    for (model, member) in members {
                        any.push(access(model.as_deref(), member)?);
                    }
                    (meta, Some(if any.is_empty() { "    Ok(false)".to_owned() } else { any.join("\u{1}") }))
                }
            };
            if let Some(body) = &meta.register {
                conditions.push(lowering.body("", body, None)?);
            }
            conditions.extend(own);
            let badge = meta.badge.as_ref().map(|count| lowering.badge(count)).transpose()?;
            Ok((conditions, badge))
        })();
        let (visible, badge) = match gate {
            Ok((conditions, badge)) => {
                let mut parts = Vec::new();
                for condition in conditions {
                    let any: Vec<String> = condition.split('\u{1}').map(|body| gate_fn(body.to_owned(), &mut helpers)).collect();
                    parts.push(if any.len() > 1 { format!("({})", any.join(" || ")) } else { any.concat() });
                }
                let visible = if parts.is_empty() { "true".to_owned() } else { parts.join(" && ") };
                let badge = match badge {
                    Some(body) => {
                        let _ = write!(helpers, "async fn badge_{index}() -> laravel::Result<Option<String>> {{\n{body}\n}}\n\n");
                        format!("badge_{index}().await?")
                    }
                    None => "None".to_owned(),
                };
                (visible, badge)
            }
            Err(gap) => {
                notes.push(format!("navigation entry {}: {}; shown to every panel user without a badge", item.label, gap.detail()));
                ("true".to_owned(), "None".to_owned())
            }
        };
        states.push(format!("        filament::NavState {{ visible: {visible}, badge: {badge} }},"));
    }
    format!("async fn navigation(policy_user: &crate::models::User) -> laravel::Result<Vec<filament::NavState>> {{\n    Ok(vec![\n{}\n    ])\n}}\n\n{helpers}", states.join("\n"))
}

fn audits(php_app: &Path, rust_app: &Path, schema: &super::schema::Schema, resources: &[resource::Resource]) -> BTreeMap<String, Result<emit::Audited, Gap>> {
    let mut out = BTreeMap::new();
    let probe: Option<crate::probe::Probe> = std::fs::read_to_string(rust_app.join(".lararust/probe.json")).ok().and_then(|text| serde_json::from_str(&text).ok());
    for r in resources {
        let result = (|| -> Result<Option<emit::Audited>, Gap> {
            let probe = probe.as_ref().ok_or_else(|| Gap::Unbound("probe.json".into()))?;
            let model = probe.models.iter().find(|m| m.short == r.model).ok_or_else(|| Gap::Unbound(format!("model {}", r.model)))?;
            if !model.traits.iter().any(|t| t == "OwenIt\\Auditing\\Auditable") {
                return Ok(None);
            }
            let source = std::fs::read_to_string(php_app.join(format!("app/Models/{}.php", r.model))).map_err(|_| Gap::Unbound(format!("app/Models/{}.php", r.model)))?;
            let class = ast::parse_class(&source).ok_or_else(|| Gap::Untyped(format!("model {}", r.model)))?;
            if chain::prop(&class, "auditInclude").is_some() {
                return Err(Gap::Unsupported(format!("{}::$auditInclude", r.model)));
            }
            let exclude: Vec<String> = match chain::prop(&class, "auditExclude") {
                Some(ast::Expr::Array(items)) => items.iter().filter_map(|(_, e)| if let ast::Expr::Str(s) = e { Some(s.clone()) } else { None }).collect(),
                _ => Vec::new(),
            };
            let table = probe.schema.iter().find(|t| t.name == model.table).ok_or_else(|| Gap::Unbound(format!("table {}", model.table)))?;
            let info = schema.model(&r.model).ok_or_else(|| Gap::Unbound(format!("model {}", r.model)))?;
            let mut columns = Vec::new();
            for column in &table.columns {
                if exclude.contains(&column.name) || (model.timestamps && (column.name == "created_at" || column.name == "updated_at")) {
                    continue;
                }
                let (field, ty) = info.field(&column.name).ok_or_else(|| Gap::Unbound(format!("{}::${}", r.model, column.name)))?;
                columns.push((column.name.clone(), field, ty));
            }
            let generated = std::fs::read_to_string(rust_app.join(format!("src/models/{}.rs", crate::naming::snake(&r.model)))).unwrap_or_default();
            let creating = generated.split("async fn creating(").nth(1).and_then(|rest| rest.split("\n    async fn ").next()).unwrap_or_default();
            let mut hooked = Vec::new();
            for set in creating.split("draft.set(Self::").skip(1) {
                let field: String = set.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if let Some((column, _, _)) = columns.iter().find(|(_, f, _)| *f == field)
                    && !hooked.contains(column)
                {
                    hooked.push(column.clone());
                }
            }
            let stored = columns.iter().map(|(column, _, _)| (column.clone(), probe.stored(&r.model, column))).collect();
            Ok(Some(emit::Audited { morph: model.class.clone(), columns, hooked, stored }))
        })();
        match result {
            Ok(Some(audited)) => {
                out.insert(r.model.clone(), Ok(audited));
            }
            Ok(None) => {}
            Err(gap) => {
                out.insert(r.model.clone(), Err(gap));
            }
        }
    }
    out
}

fn columns(rust_app: &Path, schema: &super::schema::Schema, resources: &[resource::Resource]) -> BTreeMap<String, Vec<(String, String, Ty)>> {
    let probe: Option<crate::probe::Probe> = std::fs::read_to_string(rust_app.join(".lararust/probe.json")).ok().and_then(|text| serde_json::from_str(&text).ok());
    let mut out = BTreeMap::new();
    let Some(probe) = probe else { return out };
    for r in resources {
        let (Some(model), Some(info)) = (probe.models.iter().find(|m| m.short == r.model), schema.model(&r.model)) else { continue };
        let Some(table) = probe.schema.iter().find(|t| t.name == model.table) else { continue };
        let columns = table.columns.iter().filter(|c| !model.hidden.contains(&c.name)).filter_map(|c| info.field(&c.name).map(|(field, ty)| (c.name.clone(), field, ty))).collect();
        out.insert(r.model.clone(), columns);
    }
    out
}

fn fillable(rust_app: &Path) -> BTreeMap<String, emit::Assignable> {
    let probe: Option<crate::probe::Probe> = std::fs::read_to_string(rust_app.join(".lararust/probe.json")).ok().and_then(|text| serde_json::from_str(&text).ok());
    probe.map(|p| p.models.into_iter().map(|m| (m.short, emit::Assignable { fillable: m.fillable, guarded: m.guarded, casts: m.casts })).collect()).unwrap_or_default()
}

fn filament_title(label: &str) -> String {
    label.split(' ').map(chain::ucfirst).collect::<Vec<_>>().join(" ")
}

fn hook_app(rust_app: &Path) -> Result<()> {
    let lib = rust_app.join("src/lib.rs");
    let code = std::fs::read_to_string(&lib)?;
    if !code.lines().any(|l| l.trim() == "pub mod admin;") {
        std::fs::write(&lib, format!("pub mod admin;\n{code}"))?;
    }
    let app = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&app)?;
    let code = code.replace("crate::livewire::provider::<crate::livewire::Components>()", "crate::livewire::provider::<crate::admin::Registry>()");
    let code = if code.contains("filament::FilamentServiceProvider") {
        code
    } else {
        code.replacen("            providers.add(crate::livewire::provider", "            providers.add(filament::FilamentServiceProvider);\n            providers.add(crate::livewire::provider", 1)
    };
    let code = if code.contains("filament::publish") { code } else { code.replacen("web.append(crate::views::ambient::share_user)", "web.append(crate::views::ambient::share_user)\n                    .append(filament::publish)", 1) };
    std::fs::write(&app, code)?;
    let web = rust_app.join("src/routes/web.rs");
    let code = std::fs::read_to_string(&web)?;
    if !code.contains("crate::admin::routes(route);") {
        std::fs::write(&web, code.replacen("    crate::livewire::routes(route);", "    crate::admin::routes(route);\n    crate::livewire::routes(route);", 1))?;
    }
    Ok(())
}

pub fn print(report: &Report) {
    let generated = report.outcomes.iter().filter(|o| o.result.is_ok()).count();
    println!("Filament resources: {}, generated {generated}, forwarded to PHP {}", report.outcomes.len(), report.outcomes.len() - generated);
    for outcome in &report.outcomes {
        match &outcome.result {
            Ok(lines) => println!("  ok    {}: {} PHP lines -> {lines} lines", outcome.class, outcome.php_lines),
            Err(gap) => println!("  skip  {}: {}: {}", outcome.class, gap.category(), gap.detail()),
        }
        for note in &outcome.notes {
            println!("          - {note}");
        }
    }
    println!("Navigation items: {}", report.navigation);
    if !report.notes.is_empty() {
        println!("\nNotes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}
