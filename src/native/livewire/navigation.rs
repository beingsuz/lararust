use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::super::ast::{self, Arg, Body, Expr, Stmt};
use super::super::lower::{Ctx, Gap, Lowered, V};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use super::hook::Livewire;
use crate::naming::ident;

const SEAMS: &[(&str, &str)] = &[("getLinks", "navigation_links"), ("getAccountDropdownLinks", "navigation_account_dropdown_links"), ("getDashboardLinks", "navigation_dashboard_links")];

pub fn bind(php_app: &Path, rust_app: &Path, schema: &Schema, numbers: &BTreeMap<String, i64>) -> Result<(), Gap> {
    let path = rust_app.join("src/views/ambient.rs");
    let Ok(code) = std::fs::read_to_string(&path) else { return Ok(()) };
    let source = std::fs::read_to_string(php_app.join("app/Classes/Navigation.php")).map_err(|_| Gap::Unbound("App\\Classes\\Navigation".into()))?;
    let class = ast::parse_class(&source).ok_or_else(|| Gap::Unsupported("unparsable Navigation.php".into()))?;
    let mut functions = String::new();
    let mut uses = std::collections::BTreeSet::new();
    for (php, rust) in SEAMS {
        let method = class.methods.iter().find(|m| m.name == *php).ok_or_else(|| Gap::Unbound(format!("Navigation::{php}()")))?;
        let body = lower_links(schema, numbers, &method.body, &mut uses).map_err(|gap| prefix(gap, php))?;
        let user = if body.contains("auth_user") { "auth_user" } else { "_auth_user" };
        let _ = write!(functions, "pub async fn {rust}({user}: Option<&User>, current: &str) -> laravel::Result<Vec<NavLink>> {{\n{}\n}}\n\n", super::super::lower::indent(&body, 1));
    }
    functions.push_str(SUPPORT);
    let imports: String = uses.iter().filter(|u| !code.contains(&format!("use {u};"))).map(|u| format!("use {u};\n")).collect();
    let functions = format!("{imports}\n{functions}");
    let start = code.find("pub async fn navigation_links(").ok_or_else(|| Gap::Unbound("views::ambient::navigation_links".into()))?;
    let end = code.find("pub fn route_name(").ok_or_else(|| Gap::Unbound("views::ambient::route_name".into()))?;
    let code = format!("{}{functions}{}", &code[..start], &code[end..]);
    std::fs::write(path, code).map_err(|e| Gap::Unsupported(e.to_string()))
}

fn prefix(gap: Gap, at: &str) -> Gap {
    match gap {
        Gap::Unbound(s) => Gap::Unbound(format!("{s} in Navigation::{at}()")),
        Gap::Untyped(s) => Gap::Untyped(format!("{s} in Navigation::{at}()")),
        other => Gap::Unsupported(format!("{} in Navigation::{at}()", other.detail())),
    }
}

fn lower_links(schema: &Schema, numbers: &BTreeMap<String, i64>, body: &[Stmt], uses: &mut std::collections::BTreeSet<String>) -> Lowered<String> {
    let stmts = match body {
        [Stmt::Return(Some(Expr::Call(f, args)))] if f == "once" => match args.as_slice() {
            [Arg { value: Expr::Closure(c), .. }] => match &c.body {
                Body::Block(stmts) => stmts.clone(),
                Body::Expr(_) => return Err(Gap::Unsupported("once() of an expression".into())),
            },
            _ => return Err(Gap::Unsupported("once() arity".into())),
        },
        other => other.to_vec(),
    };
    let info = ModelInfo { name: "Navigation".into(), ..Default::default() };
    let methods = BTreeMap::new();
    let defaults = BTreeMap::new();
    let policies = BTreeMap::new();
    let senders = BTreeMap::new();
    let hook = Livewire { senders: &senders, route_keys: &policies, policies: &policies, methods: &methods, defaults: &defaults, numbers, limits: BTreeMap::new(), method: "navigation".into(), validatable: false, rules: None, actions: &BTreeMap::new(), uploads: &BTreeMap::new(), pagination: false, state: RefCell::new(Default::default()) };
    let signatures = BTreeMap::new();
    let mut ctx = Ctx::new(schema, &info, &signatures, true, Vec::new(), None, &stmts);
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let mut lines = Vec::new();
    let mut items = None;
    let mut filtered = false;
    let mut marked = false;
    for stmt in &stmts {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) if matches!(&**target, Expr::Var(v) if v == "routes") => match &**value {
                Expr::Array(list) if items.is_none() => items = Some(list.clone()),
                Expr::Static(class, name, _) if class.ends_with("EventHelper") && name == "itemEvent" => {}
                Expr::Call(f, _) if f == "array_filter" => filtered = true,
                _ => return Err(Gap::Unsupported("a $routes assignment".into())),
            },
            Stmt::Return(Some(Expr::Static(_, name, args))) if name == "markActiveRoute" && matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if v == "routes") => marked = true,
            other => lines.extend(ctx.body(std::slice::from_ref(other))?),
        }
    }
    let items = items.ok_or_else(|| Gap::Unsupported("links that are not an array literal".into()))?;
    if !filtered || !marked {
        return Err(Gap::Unsupported("links without the condition filter and markActiveRoute()".into()));
    }
    lines.push("let mut routes = Vec::new();".into());
    for (_, item) in &items {
        lines.push(push(&mut ctx, item, "routes")?);
    }
    lines.push("Ok(mark_active(routes, current))".into());
    uses.extend(std::mem::take(&mut ctx.uses));
    Ok(lines.join("\n"))
}

fn push(ctx: &mut Ctx<'_>, item: &Expr, list: &str) -> Lowered<String> {
    let (link, condition) = link(ctx, item)?;
    Ok(match condition {
        Some(c) => format!("if {c} {{\n    {list}.push({link});\n}}"),
        None => format!("{list}.push({link});"),
    })
}

fn link(ctx: &mut Ctx<'_>, item: &Expr) -> Lowered<(String, Option<String>)> {
    let Expr::Array(entries) = item else { return Err(Gap::Untyped("a link that is not an array literal".into())) };
    let mut fields = Vec::new();
    let mut condition = None;
    for (key, value) in entries {
        let Some(Expr::Str(key)) = key else { return Err(Gap::Untyped("a link key that is not a string".into())) };
        match key.as_str() {
            "name" => fields.push(format!("name: {}", ctx.text(value)?.owned())),
            "url" | "icon" => fields.push(format!("{key}: Some({})", ctx.text(value)?.owned())),
            "separator" | "spa" => fields.push(format!("{key}: Some({})", boolean(ctx, value)?)),
            "priority" => match value {
                Expr::Int(n) => fields.push(format!("priority: Some({n})")),
                _ => return Err(Gap::Untyped("a computed priority".into())),
            },
            "condition" => condition = Some(boolean(ctx, value)?),
            "params" if matches!(value, Expr::Array(a) if a.is_empty()) => {}
            "children" => fields.push(format!("children: {}", children(ctx, value)?)),
            other => return Err(Gap::Unsupported(format!("link key '{other}'"))),
        }
    }
    fields.push("..Default::default()".into());
    Ok((format!("NavLink {{ {} }}", fields.join(", ")), condition))
}

fn boolean(ctx: &mut Ctx<'_>, value: &Expr) -> Lowered<String> {
    let v = ctx.expr(value, Some(&Ty::Bool))?;
    ctx.truthy(&v)
}

fn children(ctx: &mut Ctx<'_>, value: &Expr) -> Lowered<String> {
    match value {
        Expr::Static(class, name, args) if class.ends_with("EventHelper") && name == "itemEvent" => match args.get(1).map(|a| &a.value) {
            Some(list @ Expr::Array(_)) => children(ctx, list),
            _ => Err(Gap::Untyped("itemEvent() of a computed list".into())),
        },
        Expr::Array(items) => {
            let mut lines = vec!["let mut children = Vec::new();".to_owned()];
            for (_, item) in items {
                lines.push(push(ctx, item, "children")?);
            }
            lines.push("children".into());
            Ok(format!("{{\n{}\n}}", super::super::lower::indent(&lines.join("\n"), 1)))
        }
        Expr::Method(inner, to_array, args) if to_array == "toArray" && args.is_empty() => {
            let Expr::Method(list, map, margs) = &**inner else { return Err(Gap::Unsupported("children ->toArray()".into())) };
            let [Arg { value: Expr::Closure(closure), .. }] = margs.as_slice() else { return Err(Gap::Unsupported("children ->map() arity".into())) };
            let ([param], "map") = (closure.params.as_slice(), map.as_str()) else { return Err(Gap::Unsupported("children ->map() callback".into())) };
            let item = match &closure.body {
                Body::Expr(item) => &**item,
                Body::Block(body) => match body.as_slice() {
                    [Stmt::Return(Some(item))] => item,
                    _ => return Err(Gap::Unsupported("children ->map() callback body".into())),
                },
            };
            let list = ctx.expr(list, None)?;
            let Ty::Models(model) = list.ty.clone() else { return Err(Gap::Untyped(format!("children mapped over {}", list.ty))) };
            let local = ident(&param.name);
            let (link, condition) = ctx.scoped(vec![(param.name.clone(), V::place(local.clone(), Ty::Model(model)))], |ctx| link(ctx, item))?;
            if condition.is_some() {
                return Err(Gap::Unsupported("a condition on mapped children".into()));
            }
            Ok(format!("{}.iter().map(|{local}| {link}).collect()", list.wrapped()))
        }
        _ => Err(Gap::Untyped("computed children".into())),
    }
}

const SUPPORT: &str = "fn mark_active(mut routes: Vec<NavLink>, current: &str) -> Vec<NavLink> {
    for route in &mut routes {
        for child in &mut route.children {
            child.active = is_active(child, current);
            if let Some(icon) = child.icon.as_mut() {
                icon.push_str(if child.active { \"-fill\" } else { \"-line\" });
            }
        }
        route.active = is_active(route, current);
        if let Some(icon) = route.icon.as_mut() {
            icon.push_str(if route.active { \"-fill\" } else { \"-line\" });
        }
    }
    routes
}

fn is_active(route: &NavLink, current: &str) -> bool {
    route.url.as_deref().unwrap_or_default() == current || route.children.iter().any(|child| child.url.as_deref().unwrap_or_default() == current)
}

pub async fn navigation_breadcrumbs(auth_user: Option<&User>, current: &str) -> laravel::Result<Vec<NavLink>> {
    for group in [navigation_links(auth_user, current).await?, navigation_account_dropdown_links(auth_user, current).await?, navigation_dashboard_links(auth_user, current).await?] {
        let found = trail(&group, current);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

fn trail(items: &[NavLink], current: &str) -> Vec<NavLink> {
    for item in items {
        if item.url.as_deref() == Some(current) {
            return vec![item.clone()];
        }
        let inner = trail(&item.children, current);
        if !inner.is_empty() {
            return std::iter::once(item.clone()).chain(inner).collect();
        }
    }
    Vec::new()
}

";
