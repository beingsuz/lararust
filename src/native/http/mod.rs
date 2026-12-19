mod guard;
mod php;
mod resource;
pub(crate) mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use self::guard::{Authorizer, Guard, Helper};
use self::php::{Classes, is_this, studly};
use self::resource::Resources;
use super::ast::{self, Arg, Expr, Stmt};
use super::lower::Gap;
use super::schema::Schema;
use crate::naming::{ident, rust_string, snake};
use crate::probe::{Probe, Route};
use crate::state::State;

const JSON_API: &str = include_str!("json_api.rs.in");

#[derive(Debug, Default)]
pub struct Report {
    pub routes: Vec<Outcome>,
    pub notes: BTreeSet<String>,
    pub files: Vec<(String, usize)>,
    pub support_lines: usize,
    pub php_inputs: Vec<(String, usize)>,
}

#[derive(Debug)]
pub struct Outcome {
    pub key: String,
    pub handler: String,
    pub result: Result<(usize, usize), Gap>,
    pub forwarded: Vec<String>,
}

struct Handler {
    function: String,
    code: String,
    uses: BTreeSet<String>,
    consts: BTreeSet<String>,
    forwarded: Vec<String>,
}

enum Step {
    Filters(Vec<String>),
    Includes,
    Sorts(Vec<String>),
}

enum Terminal {
    Paginate(i64),
    Find(String),
}

struct Plan {
    model: String,
    steps: Vec<Step>,
    terminal: Terminal,
    includes_const: Option<(String, Vec<String>)>,
}

struct Ctx<'a> {
    schema: &'a Schema,
    probe: &'a Probe,
    classes: &'a Classes,
    aliases: BTreeMap<String, String>,
    guards: BTreeMap<String, Result<Guard, Gap>>,
    authorizers: BTreeMap<String, Authorizer>,
    helpers: BTreeMap<String, Helper>,
    requests: BTreeMap<String, usize>,
    inputs: BTreeMap<String, String>,
    tables: &'a BTreeMap<String, crate::migrations::TableDef>,
    resources: Resources<'a>,
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    let models = super::run(php_app, rust_app)?;
    let probe: Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)
        .context("reading probe.json")?;
    let state = State::load(rust_app)?;
    let classes = Classes::new(php_app);
    let tables = crate::migrations::replay(&crate::migrations::load_all(php_app)?);
    let mut ctx = Ctx {
        schema: &models.schema,
        probe: &probe,
        classes: &classes,
        aliases: middleware_aliases(php_app),
        guards: BTreeMap::new(),
        authorizers: BTreeMap::new(),
        helpers: BTreeMap::new(),
        requests: BTreeMap::new(),
        inputs: BTreeMap::new(),
        tables: &tables,
        resources: Resources::new(&models.schema, &classes, &probe, &models.signatures),
    };
    let mut report = Report::default();
    let mut generated: BTreeMap<String, Handler> = BTreeMap::new();
    for route in probe.app_routes().filter(|r| r.uri.starts_with("api/")) {
        let Some(unit) = state.units.iter().find(|u| u.key == route.key()) else { continue };
        let function = unit.handler.rsplit("::").next().unwrap_or_default().to_owned();
        let result = ctx.handler(route, &function);
        let mut forwarded = Vec::new();
        let lines = match result {
            Ok((handler, php_lines)) => {
                let rust_lines = handler.code.lines().count();
                forwarded = handler.forwarded.clone();
                generated.insert(unit.key.clone(), handler);
                Ok((php_lines, rust_lines))
            }
            Err(gap) => Err(gap),
        };
        report.routes.push(Outcome { key: unit.key.clone(), handler: unit.handler.clone(), result: lines, forwarded });
    }
    report.notes.extend(ctx.resources.notes.iter().cloned());
    write(rust_app, &state, &ctx, &generated, &mut report)?;
    Ok(report)
}

pub(crate) fn middleware_aliases(php_app: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(source) = std::fs::read_to_string(php_app.join("bootstrap/app.php")) else { return out };
    let uses: BTreeMap<String, String> = source
        .lines()
        .filter_map(|l| l.trim().strip_prefix("use ")?.strip_suffix(';').map(str::to_owned))
        .map(|fqcn| (php::short(&fqcn).to_owned(), fqcn))
        .collect();
    fn walk(e: &Expr, uses: &BTreeMap<String, String>, out: &mut BTreeMap<String, String>) {
        match e {
            Expr::Method(recv, name, args) => {
                if name == "alias"
                    && let Some(Arg { value: Expr::Array(items), .. }) = args.first()
                {
                    for (key, value) in items {
                        if let (Some(Expr::Str(alias)), Expr::ClassConst(class, c)) = (key, value)
                            && c == "class"
                        {
                            out.insert(alias.clone(), uses.get(class).cloned().unwrap_or_else(|| class.clone()));
                        }
                    }
                }
                walk(recv, uses, out);
                for arg in args {
                    walk(&arg.value, uses, out);
                }
            }
            Expr::Static(_, _, args) | Expr::Call(_, args) => args.iter().for_each(|a| walk(&a.value, uses, out)),
            Expr::Closure(closure) => match &closure.body {
                ast::Body::Expr(e) => walk(e, uses, out),
                ast::Body::Block(stmts) => {
                    for stmt in stmts {
                        if let Stmt::Expr(e) | Stmt::Return(Some(e)) = stmt {
                            walk(e, uses, out);
                        }
                    }
                }
            },
            _ => {}
        }
    }
    if let Some(e) = ast::parse_return(&source) {
        walk(&e, &uses, &mut out);
    }
    out
}

impl Ctx<'_> {
    fn guard(&mut self, route: &Route) -> Result<Option<String>, Gap> {
        let mut found = None;
        for name in &route.middleware {
            if name == "api" {
                continue;
            }
            let fqcn = self.aliases.get(name).cloned().ok_or_else(|| Gap::Unbound(format!("middleware {name}")))?;
            if found.is_some() {
                return Err(Gap::Unsupported("more than one route middleware".into()));
            }
            let schema = self.schema;
            let classes = self.classes;
            let guard = self.guards.entry(fqcn.clone()).or_insert_with(|| guard::middleware(schema, classes, &fqcn));
            if let Err(gap) = guard {
                return Err(gap.clone());
            }
            found = Some(fqcn);
        }
        Ok(found)
    }

    fn handler(&mut self, route: &Route, function: &str) -> Result<(Handler, usize), Gap> {
        if route.action != "controller" {
            return Err(Gap::Unsupported(format!("{} route action", route.action)));
        }
        let (Some(controller), Some(method_name)) = (&route.controller, &route.method) else {
            return Err(Gap::Unsupported("route without a controller method".into()));
        };
        let guard_fqcn = self.guard(route)?;
        let (_, method) = self
            .classes
            .method(controller, method_name)
            .ok_or_else(|| Gap::Unbound(format!("{controller}::{method_name}")))?;
        let controller_class = self.classes.load(controller).ok_or_else(|| Gap::Unbound(controller.clone()))?;
        let mut uses: BTreeSet<String> = BTreeSet::new();
        let mut consts: BTreeSet<String> = BTreeSet::new();
        let mut lines: Vec<String> = Vec::new();
        let mut args = Vec::new();
        let mut bound: BTreeMap<String, (String, String)> = BTreeMap::new();
        let php_lines = method.lines;
        for param in &route.params {
            match param.kind.as_str() {
                "form_request" => {}
                "model" => {
                    let model = php::short(param.types.first().map(String::as_str).unwrap_or_default()).to_owned();
                    if self.schema.model(&model).is_none_or(|m| !m.is_model) {
                        return Err(Gap::Unbound(format!("bound model {model}")));
                    }
                    if self.schema.model(&model).is_some_and(|m| m.scope.is_some()) {
                        return Err(Gap::Unsupported(format!("route binding of {model}, whose global scope laravel-rust's binding skips")));
                    }
                    bound.insert(param.name.clone(), (snake(&param.name), model));
                }
                other => return Err(Gap::Unsupported(format!("{other} handler parameter ${}", param.name))),
            }
        }
        let guard = match &guard_fqcn {
            Some(fqcn) => Some(self.guards[fqcn].clone()?),
            None => None,
        };
        let guard = guard.as_ref();
        if let Some(guard) = guard {
            uses.insert(format!("crate::http::middleware::{}::{}", guard.module, guard.function));
            lines.push(guard.call());
        }
        if let Some(request) = route.params.iter().find(|p| p.kind == "form_request") {
            let fqcn = request.types.first().cloned().unwrap_or_default();
            let guard = guard.ok_or_else(|| Gap::Unsupported("form request authorization without a middleware".into()))?;
            let uri_params: Vec<String> = route.uri.split('/').filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}'))).map(str::to_owned).collect();
            let routes: Vec<(String, String)> = uri_params
                .iter()
                .filter_map(|p| bound.values().find(|(rust, model)| rust == p || snake(model) == *p).map(|(_, m)| (p.clone(), m.clone())))
                .collect();
            let authorizer = guard::authorizer(self.schema, self.classes, guard, &fqcn, &routes)?;
            let mut values = Vec::new();
            for prop in &authorizer.props {
                let Some(Expr::Str(value)) = self.classes.property(&fqcn, prop) else {
                    return Err(Gap::Untyped(format!("{}::${prop} is not a string", php::short(&fqcn))));
                };
                values.push(rust_string(&value));
            }
            for (param, _) in &authorizer.routes {
                let (rust, _) = bound.values().zip(bound.keys()).map(|(v, _)| v).find(|(rust, model)| rust == param || snake(model) == *param).cloned().unwrap_or_default();
                values.push(format!("&{rust}"));
            }
            uses.insert(format!("crate::http::requests::{}", authorizer.module));
            uses.insert("crate::http::json_api".into());
            lines.push(format!(
                "json_api::authorized({}::authorize(&api{}){}?)?;",
                authorizer.module,
                values.iter().map(|v| format!(", {v}")).collect::<String>(),
                if authorizer.asynchronous { ".await" } else { "" }
            ));
            self.authorizers.entry(authorizer.module.clone()).or_insert(authorizer);
            self.requests.insert(fqcn.clone(), self.classes.lines(&fqcn));
        }
        let body = method.body.as_slice();
        let request_fqcn = route.params.iter().find(|p| p.kind == "form_request").and_then(|p| p.types.first().cloned());
        if let Some(code) = self.write(controller, &controller_class, route, function, body, &bound, request_fqcn.as_deref(), &mut lines, &mut uses, &mut consts, &mut args)? {
            return Ok((Handler { function: function.to_owned(), code, uses, consts, forwarded: Vec::new() }, php_lines));
        }
        if let Some(fqcn) = &request_fqcn
            && let Some((_, rules)) = self.classes.method(fqcn, "rules")
            && !matches!(rules.body.as_slice(), [Stmt::Return(Some(Expr::Array(items)))] if items.is_empty())
        {
            return Err(Gap::Unsupported(format!("{} declares validation rules on a route that does not validate", php::short(fqcn))));
        }
        let (query, ret) = match body {
            [Stmt::Expr(Expr::Assign(var, query)), Stmt::Return(Some(ret))] => match &**var {
                Expr::Var(var) => (Some((var.clone(), query.as_ref())), ret),
                _ => return Err(Gap::Unsupported("controller body shape".into())),
            },
            _ => return Err(Gap::Unsupported("controller body shape".into())),
        };
        let Some((var, query)) = query else { unreachable!() };
        let plan = self.plan(&controller_class, controller, query, &bound)?;
        let (resource_class, collection) = match ret {
            Expr::Static(class, method, args) if method == "collection" && matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if *v == var) => {
                (php::resolve(&controller_class, class), true)
            }
            Expr::New(class, args) if matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if *v == var) => {
                (php::resolve(&controller_class, class), false)
            }
            _ => return Err(Gap::Unsupported("controller return that is not a JSON:API resource".into())),
        };
        match (&plan.terminal, collection) {
            (Terminal::Paginate(_), true) | (Terminal::Find(_), false) => {}
            _ => return Err(Gap::Unsupported("resource shape does not match the query result".into())),
        }
        let module = function_module(route);
        let prefix = studly(&module);
        let includes = plan.includes_const.as_ref().map(|(_, list)| list.clone());
        let tree = self.resources.tree(&prefix, &resource_class, &plan.model, includes.as_deref())?;
        uses.insert("crate::http::json_api".into());
        uses.insert("crate::http::json_api::Params".into());
        lines.push("let params = Params::parse(&request);".into());
        let model = &plan.model;
        let table = self.probe.models.iter().find(|m| m.short == *model).map(|m| m.table.clone()).unwrap_or_default();
        let paginated = matches!(plan.terminal, Terminal::Paginate(_));
        if paginated {
            lines.push(format!("let query = crate::models::{model}::query();"));
        }
        for step in &plan.steps {
            match step {
                Step::Filters(names) if paginated => lines.push(format!(
                    "let query = params.filter(query, {}, &[{}])?;",
                    rust_string(&table),
                    names.iter().map(|n| rust_string(n)).collect::<Vec<_>>().join(", ")
                )),
                Step::Sorts(names) if paginated => lines.push(format!(
                    "let query = params.sort(query, &[{}])?;",
                    names.iter().map(|n| rust_string(n)).collect::<Vec<_>>().join(", ")
                )),
                Step::Includes => {
                    let (const_name, _) = plan.includes_const.as_ref().expect("includes");
                    let helper = self.helpers.values().next().map(|h| h.name.clone()).unwrap_or_default();
                    uses.insert(format!("crate::http::api_controller::{helper}"));
                    lines.push(format!("params.check_includes(&{helper}(&api, {const_name})?)?;"));
                }
                _ => return Err(Gap::Unsupported("filters or sorts on a single-model query".into())),
            }
        }
        let asynchronous = match &tree.includes {
            Some(name) => self.resources.asynchronous(name),
            None => self.resources.asynchronous(&tree.leaf),
        };
        let render = |item: &str| match (&tree.includes, asynchronous) {
            (Some(_), true) => format!("includes.render({item}, params.fields()).await"),
            (Some(_), false) => format!("includes.render({item}, params.fields())"),
            (None, true) => format!("{}({item}, params.fields()).await?.render()", tree.leaf),
            (None, false) => format!("{}({item}, params.fields()).render()", tree.leaf),
        };
        if let Some(name) = &tree.includes {
            uses.insert(format!("crate::http::resources::{name}"));
        } else {
            uses.insert(format!("crate::http::resources::{}", tree.leaf));
        }
        let fallible = tree.includes.as_ref().is_some_and(|name| self.resources.fallible(name)) && !(asynchronous && tree.includes.is_none());
        match &plan.terminal {
            Terminal::Paginate(default) => {
                let rows = ident(&snake(&var));
                lines.push(format!("let page = params.page({default})?;"));
                let binding = if tree.includes.is_some() { format!("mut {rows}") } else { rows.clone() };
                lines.push(format!("let ({binding}, more) = page.slice(page.apply(query).get().await?);"));
                if let Some(name) = &tree.includes {
                    lines.push(format!("let includes = {name}::parse(&params.includes());"));
                    if !tree.forwarded.is_empty() {
                        lines.push("if includes.forwards() {\n        return crate::http::front_door::forward(request.into_http()).await;\n    }".into());
                    }
                    lines.push(format!("includes.load(&mut {rows}).await?;"));
                }
                let collect = if fallible { ".collect::<laravel::Result<Vec<_>>>()?" } else { ".collect()" };
                if asynchronous {
                    let item = if fallible { format!("{}?", render("m")) } else { render("m") };
                    lines.push(format!("let mut rendered = Vec::new();\n    for m in {rows}.iter() {{\n        rendered.push({item});\n    }}"));
                    lines.push("json_api::page(&request, &params, &page, rendered, more)".into());
                } else {
                    lines.push(format!(
                        "json_api::page(&request, &params, &page, {rows}.iter().map(|m| {}){collect}, more)",
                        render("m")
                    ));
                }
                args.push("request: Request".into());
            }
            Terminal::Find(param) => {
                let (rust, bound_model) = bound.get(param).cloned().ok_or_else(|| Gap::Untyped(format!("${param}")))?;
                if bound_model != *model {
                    return Err(Gap::Unsupported(format!("findOrFail of {model} with a {bound_model} key")));
                }
                let binding = if tree.includes.is_some() { format!("mut {rust}") } else { rust.clone() };
                if let Some(name) = &tree.includes {
                    lines.push(format!("let includes = {name}::parse(&params.includes());"));
                    if !tree.forwarded.is_empty() {
                        lines.push("if includes.forwards() {\n        return crate::http::front_door::forward(request.into_http()).await;\n    }".into());
                    }
                    lines.push(format!("includes.load(std::slice::from_mut(&mut {rust})).await?;"));
                }
                let rendered = render(&format!("&{rust}"));
                lines.push(format!("json_api::single(&params, {rendered}{})", if fallible { "?" } else { "" }));
                args.push(format!("{binding}: crate::models::{model}"));
                args.push("request: Request".into());
            }
        }
        if let Some((const_name, list)) = &plan.includes_const {
            consts.insert(format!(
                "const {const_name}: &[&str] = &[{}];",
                list.iter().map(|i| rust_string(i)).collect::<Vec<_>>().join(", ")
            ));
        }
        let code = format!(
            "pub async fn {function}({}) -> laravel::Result<Response> {{\n    {}\n}}\n",
            args.join(", "),
            lines.join("\n    ")
        );
        let forwarded = tree.forwarded.iter().map(|f| format!("include {f}")).collect();
        Ok((Handler { function: function.to_owned(), code, uses, consts, forwarded }, php_lines))
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        controller: &str,
        class: &ast::Class,
        route: &Route,
        function: &str,
        body: &[Stmt],
        bound: &BTreeMap<String, (String, String)>,
        request_fqcn: Option<&str>,
        lines: &mut Vec<String>,
        uses: &mut BTreeSet<String>,
        consts: &mut BTreeSet<String>,
        args: &mut Vec<String>,
    ) -> Result<Option<String>, Gap> {
        let validated = |e: &Expr| matches!(e, Expr::Method(r, name, a) if matches!(&**r, Expr::Var(v) if v == "request") && name == "validated" && a.is_empty());
        enum Op<'e> {
            Create(String, String, &'e Expr),
            Update(String, &'e Expr),
            Delete(String, &'e Expr),
        }
        let op = match body {
            [Stmt::Expr(Expr::Assign(var, call)), Stmt::Return(Some(ret))] => match (&**var, &**call) {
                (Expr::Var(var), Expr::Static(model, create, a)) if create == "create" && matches!(a.as_slice(), [Arg { value, .. }] if validated(value)) => {
                    Op::Create(var.clone(), php::short(&php::resolve(class, model)).to_owned(), ret)
                }
                _ => return Ok(None),
            },
            [Stmt::Expr(Expr::Method(recv, update, a)), Stmt::Return(Some(ret))] if update == "update" && matches!(a.as_slice(), [Arg { value, .. }] if validated(value)) => {
                let Expr::Var(var) = &**recv else { return Ok(None) };
                Op::Update(var.clone(), ret)
            }
            [Stmt::Expr(Expr::Method(recv, delete, none)), Stmt::Return(Some(ret))] if delete == "delete" && none.is_empty() => {
                let Expr::Var(var) = &**recv else { return Ok(None) };
                Op::Delete(var.clone(), ret)
            }
            _ => return Ok(None),
        };
        let wctx = write::Ctx { schema: self.schema, probe: self.probe, classes: self.classes, tables: self.tables };
        let (var, model, ret) = match &op {
            Op::Create(var, model, ret) => (var.clone(), model.clone(), *ret),
            Op::Update(var, ret) | Op::Delete(var, ret) => {
                let (_, model) = bound.get(var).cloned().ok_or_else(|| Gap::Untyped(format!("${var}")))?;
                (var.clone(), model, *ret)
            }
        };
        let events: &[&str] = match op {
            Op::Create(..) => &["creating", "created", "saving", "saved"],
            Op::Update(..) => &["updating", "updated", "saving", "saved"],
            Op::Delete(..) => &["deleting", "deleted"],
        };
        wctx.observer_gap(&model, events)?;
        let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
        let (key_field, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
        let morph = self.probe.models.iter().find(|m| m.short == model).map(|m| m.class.clone()).unwrap_or_default();
        let auditable = wctx.auditable(&model);
        let rust = ident(&snake(&var));
        uses.insert("crate::http::json_api".into());
        if auditable {
            uses.insert("crate::http::json_api::Attribute as _".into());
        }
        if let Op::Delete(..) = op {
            let Expr::Method(this, no_content, none) = ret else {
                return Err(Gap::Unsupported("destroy that returns something other than no content".into()));
            };
            if !is_this(this) || !none.is_empty() || !self.no_content(controller, no_content)? {
                return Err(Gap::Unsupported("destroy that returns something other than no content".into()));
            }
            if auditable {
                let mut values = Vec::new();
                for (column, field, ty) in wctx.audit_columns(&model, false)? {
                    values.push(format!("({}, {})", rust_string(&column), write::raw_value(&rust, &field, &ty, self.probe.decimal_scale(&model, &column))?));
                }
                lines.push(format!("let old = json_api::values(vec![{}]);", values.join(", ")));
                lines.push(format!("let id = {rust}.{key_field};"));
            }
            lines.push(format!("{rust}.delete().await?;"));
            if auditable {
                lines.push(format!("json_api::audit(&request, \"deleted\", {}, id, old, Default::default()).await?;", rust_string(&morph)));
            }
            lines.push("Ok(json_api::no_content())".into());
            args.push(format!("{rust}: crate::models::{model}"));
            args.push("request: Request".into());
            return Ok(Some(format!("pub async fn {function}({}) -> laravel::Result<Response> {{\n    {}\n}}\n", args.join(", "), lines.join("\n    "))));
        }
        let Expr::New(resource, resource_args) = ret else {
            return Err(Gap::Unsupported("write that does not return a JSON:API resource".into()));
        };
        let [Arg { value: Expr::Method(this, load, load_args), .. }] = resource_args.as_slice() else {
            return Err(Gap::Unsupported("write that does not reload its includes".into()));
        };
        let [Arg { value: Expr::Var(loaded), .. }, Arg { value: Expr::ClassConst(owner, const_name), .. }] = load_args.as_slice() else {
            return Err(Gap::Unsupported("loadAllowedIncludes arguments".into()));
        };
        if !is_this(this) || load != "loadAllowedIncludes" || *loaded != var || owner != "self" {
            return Err(Gap::Unsupported("write that does not reload its includes".into()));
        }
        self.reload_helper(controller, load)?;
        let fqcn = request_fqcn.ok_or_else(|| Gap::Unsupported("write without a form request".into()))?;
        let route_param = route.uri.rsplit('/').next().and_then(|s| s.strip_prefix('{')).and_then(|s| s.strip_suffix('}')).map(str::to_owned);
        let bound_rule = route_param.as_deref().map(|p| (p, model.as_str()));
        let input = wctx.input(fqcn, &model, bound_rule)?;
        uses.insert(format!("crate::http::requests::{}", input.name));
        let keys: Vec<String> = input.keys.iter().map(|k| rust_string(k)).collect();
        self.inputs.insert(input.name.clone(), input.code.clone());
        let list = self
            .classes
            .constant(controller, const_name)
            .and_then(|e| php::strings(&e))
            .ok_or_else(|| Gap::Unsupported(format!("{const_name} is not a list of include names")))?;
        let resource_class = php::resolve(class, resource);
        let prefix = studly(&function_module(route));
        let tree = self.resources.tree(&prefix, &resource_class, &model, Some(&list))?;
        let name = tree.includes.clone().unwrap_or_default();
        uses.insert(format!("crate::http::resources::{name}"));
        uses.insert("crate::http::json_api::Params".into());
        lines.push("let params = Params::parse(&request);".into());
        lines.push(format!("let includes = {name}::parse(&params.includes());"));
        if !tree.forwarded.is_empty() {
            lines.push("if includes.forwards() {\n        return crate::http::front_door::forward(request.into_http()).await;\n    }".into());
        }
        if auditable {
            lines.push("let raw = json_api::raw_input(&request);".into());
        }
        lines.push(format!("let input: {} = request.validate().await?;", input.name));
        match op {
            Op::Create(..) => {
                lines.push(format!("let {rust} = laravel::model::create!(crate::models::{model} {{ ..input }}).await?;"));
                if auditable {
                    lines.push(format!(
                        "json_api::audit(&request, \"created\", {}, {rust}.{key_field}, Default::default(), json_api::created(&raw, &[{}], {}, {rust}.{key_field})).await?;",
                        rust_string(&morph),
                        keys.join(", "),
                        rust_string(&info.key)
                    ));
                }
                args.push("request: Request".into());
            }
            Op::Update(..) => {
                if auditable {
                    let mut original = Vec::new();
                    for (column, field, ty) in wctx.audit_columns(&model, false)? {
                        if input.keys.contains(&column) {
                            original.push(format!("({}, {})", rust_string(&column), write::raw_value(&rust, &field, &ty, self.probe.decimal_scale(&model, &column))?));
                        }
                    }
                    lines.push(format!("let original = vec![{}];", original.join(", ")));
                }
                lines.push(format!("laravel::model::update!({rust} {{ ..input }}).await?;"));
                if auditable {
                    lines.push("let (old, new) = json_api::dirty(&raw, original);".into());
                    lines.push(format!("json_api::audit(&request, \"updated\", {}, {rust}.{key_field}, old, new).await?;", rust_string(&morph)));
                }
                args.push(format!("mut {rust}: crate::models::{model}"));
                args.push("request: Request".into());
            }
            Op::Delete(..) => unreachable!(),
        }
        let helper = self.helpers.values().next().map(|h| h.name.clone()).unwrap_or_default();
        uses.insert(format!("crate::http::api_controller::{helper}"));
        consts.insert(format!("const {const_name}: &[&str] = &[{}];", list.iter().map(|i| rust_string(i)).collect::<Vec<_>>().join(", ")));
        lines.push(format!("params.check_includes(&{helper}(&api, {const_name})?)?;"));
        lines.push(format!("let mut {rust} = crate::models::{model}::query().find_or_fail({rust}.{key_field}).await?;"));
        lines.push(format!("includes.load(std::slice::from_mut(&mut {rust})).await?;"));
        let fallible = self.resources.fallible(&name);
        let awaited = if self.resources.asynchronous(&name) { ".await" } else { "" };
        lines.push(format!("json_api::single(&params, includes.render(&{rust}, params.fields()){awaited}{})", if fallible { "?" } else { "" }));
        Ok(Some(format!("pub async fn {function}({}) -> laravel::Result<Response> {{\n    {}\n}}\n", args.join(", "), lines.join("\n    "))))
    }

    fn reload_helper(&mut self, controller: &str, load: &str) -> Result<(), Gap> {
        let (_, method) = self.classes.method(controller, load).ok_or_else(|| Gap::Unbound(format!("{controller}::{load}")))?;
        let [Stmt::Return(Some(chain))] = method.body.as_slice() else {
            return Err(Gap::Unsupported(format!("{load} is not a single query")));
        };
        let (_, calls) = php::chain(chain);
        let names: Vec<&str> = calls.iter().map(|(n, _)| *n).collect();
        if names != ["allowedIncludes", "findOrFail"] {
            return Err(Gap::Unsupported(format!("{load} is not QueryBuilder::for()->allowedIncludes()->findOrFail()")));
        }
        let Some((_, [Arg { value: Expr::Method(this, helper, _), .. }])) = calls.first().map(|(n, a)| (*n, *a)) else {
            return Err(Gap::Unsupported(format!("{load} does not filter includes by permission")));
        };
        if !is_this(this) {
            return Err(Gap::Unsupported(format!("{load} does not filter includes by permission")));
        }
        if !self.helpers.contains_key(helper) {
            let (owner, method) = self.classes.method(controller, helper).ok_or_else(|| Gap::Unbound(format!("{controller}::{helper}")))?;
            let guard = self.guards.values().find_map(|g| g.as_ref().ok()).ok_or_else(|| Gap::Unsupported("include permissions without a middleware".into()))?;
            let lowered = guard::includes_helper(self.schema, self.classes, guard, &owner, &method)?;
            self.helpers.insert(helper.clone(), lowered);
        }
        Ok(())
    }

    fn plan(&mut self, class: &ast::Class, controller: &str, query: &Expr, bound: &BTreeMap<String, (String, String)>) -> Result<Plan, Gap> {
        let (base, calls) = php::chain(query);
        let Expr::Static(builder, start, start_args) = base else {
            return Err(Gap::Unsupported("query that does not start at QueryBuilder::for".into()));
        };
        if php::resolve(class, builder) != "Spatie\\QueryBuilder\\QueryBuilder" || start != "for" {
            return Err(Gap::Unbound(format!("{builder}::{start}")));
        }
        let [Arg { value: Expr::ClassConst(model, c), .. }] = start_args.as_slice() else {
            return Err(Gap::Unsupported("QueryBuilder::for without a model class".into()));
        };
        if c != "class" {
            return Err(Gap::Unsupported("QueryBuilder::for without a model class".into()));
        }
        let model = php::short(&php::resolve(class, model)).to_owned();
        let mut steps = Vec::new();
        let mut terminal = None;
        let mut includes_const = None;
        let names = |args: &[Arg]| -> Result<Vec<String>, Gap> {
            match args {
                [Arg { value, .. }] => php::strings(value).ok_or_else(|| Gap::Unsupported("allowed names that are not a literal list".into())),
                _ => Err(Gap::Unsupported("allowed names that are not a literal list".into())),
            }
        };
        for (i, (name, args)) in calls.iter().enumerate() {
            let last = i + 1 == calls.len();
            match *name {
                "allowedFilters" => steps.push(Step::Filters(names(args)?)),
                "allowedSorts" => steps.push(Step::Sorts(names(args)?.iter().map(|s| s.trim_start_matches('-').to_owned()).collect())),
                "allowedIncludes" => {
                    let [Arg { value: Expr::Method(this, helper, helper_args), .. }] = *args else {
                        return Err(Gap::Unsupported("allowedIncludes without the controller's permission filter".into()));
                    };
                    let [Arg { value: Expr::ClassConst(owner, const_name), .. }] = helper_args.as_slice() else {
                        return Err(Gap::Unsupported("allowedIncludes helper without a class constant".into()));
                    };
                    if !is_this(this) || (owner != "self" && owner != "static") {
                        return Err(Gap::Unsupported("allowedIncludes helper on another object".into()));
                    }
                    let list = self
                        .classes
                        .constant(controller, const_name)
                        .and_then(|e| php::strings(&e))
                        .ok_or_else(|| Gap::Unsupported(format!("{const_name} is not a list of include names")))?;
                    let (owner, method) = self
                        .classes
                        .method(controller, helper)
                        .ok_or_else(|| Gap::Unbound(format!("{controller}::{helper}")))?;
                    if !self.helpers.contains_key(helper) {
                        let guard = self
                            .guards
                            .values()
                            .find_map(|g| g.as_ref().ok())
                            .ok_or_else(|| Gap::Unsupported("include permissions without a middleware".into()))?;
                        let lowered = guard::includes_helper(self.schema, self.classes, guard, &owner, &method)?;
                        self.helpers.insert(helper.to_owned(), lowered);
                    }
                    steps.push(Step::Includes);
                    includes_const = Some((const_name.clone(), list));
                }
                "simplePaginate" if last => {
                    let default = match args {
                        [] => 15,
                        [Arg { value: Expr::Call(request, request_args), .. }] if request == "request" => match request_args.as_slice() {
                            [Arg { value: Expr::Str(key), .. }, Arg { value: Expr::Int(default), .. }] if key == "per_page" => *default,
                            _ => return Err(Gap::Unsupported("simplePaginate size from another input".into())),
                        },
                        _ => return Err(Gap::Unsupported("simplePaginate with a computed size".into())),
                    };
                    terminal = Some(Terminal::Paginate(default));
                }
                "findOrFail" if last => {
                    let [Arg { value: Expr::Prop(recv, key, _), .. }] = *args else {
                        return Err(Gap::Unsupported("findOrFail with a computed key".into()));
                    };
                    let Expr::Var(var) = &**recv else {
                        return Err(Gap::Unsupported("findOrFail with a computed key".into()));
                    };
                    let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                    if *key != info.key || !bound.contains_key(var) {
                        return Err(Gap::Unsupported("findOrFail with a key other than the bound model's".into()));
                    }
                    terminal = Some(Terminal::Find(var.clone()));
                }
                other => return Err(Gap::Unbound(format!("QueryBuilder::{other}"))),
            }
        }
        let terminal = terminal.ok_or_else(|| Gap::Unsupported("QueryBuilder chain without simplePaginate or findOrFail".into()))?;
        Ok(Plan { model, steps, terminal, includes_const })
    }

    fn no_content(&self, controller: &str, method: &str) -> Result<bool, Gap> {
        let (_, method) = self.classes.method(controller, method).ok_or_else(|| Gap::Unbound(format!("{controller}::{method}")))?;
        Ok(matches!(method.body.as_slice(), [Stmt::Return(Some(Expr::New(class, args)))]
            if class == "Response" && matches!(args.as_slice(), [Arg { value: Expr::Str(empty), .. }, _] if empty.is_empty())))
    }
}

fn function_module(route: &Route) -> String {
    let path: Vec<&str> = route.uri.split('/').filter(|s| !s.starts_with('{') && !s.is_empty()).collect();
    path.last().map(|s| snake(s)).unwrap_or_default()
}

fn write(rust_app: &Path, state: &State, ctx: &Ctx<'_>, generated: &BTreeMap<String, Handler>, report: &mut Report) -> Result<()> {
    let http = rust_app.join("src/http");
    let mut files: Vec<(String, String)> = Vec::new();
    files.push(("src/http/json_api.rs".into(), JSON_API.to_owned()));
    report.support_lines = JSON_API.lines().count();
    let mut modules = vec!["json_api"];
    let mut middleware_mods = Vec::new();
    for (fqcn, guard) in &ctx.guards {
        if let Ok(guard) = guard
            && generated.values().any(|h| h.uses.iter().any(|u| u.contains(&format!("middleware::{}::", guard.module))))
        {
            files.push((format!("src/http/middleware/{}.rs", guard.module), guard.code.clone()));
            middleware_mods.push(guard.module.clone());
            report.php_inputs.push((fqcn.clone(), guard.php_lines));
        }
    }
    if !ctx.authorizers.is_empty() {
        let mut code = String::from("use crate::http::json_api::in_array;\n");
        for authorizer in ctx.authorizers.values() {
            code.push('\n');
            code.push_str(&authorizer.code.replace("crate::http::json_api::in_array", "super::in_array"));
            report.php_inputs.push((format!("request {}", authorizer.module), authorizer.php_lines));
        }
        for input in ctx.inputs.values() {
            code.push('\n');
            code.push_str(input);
        }
        if !ctx.inputs.is_empty() {
            code = code.replacen("use crate::http::json_api::in_array;\n", "use laravel::prelude::*;\n\nuse crate::http::json_api::in_array;\n", 1);
        }
        files.push(("src/http/requests.rs".into(), code));
        modules.push("requests");
    }
    for (fqcn, lines) in &ctx.requests {
        report.php_inputs.push((fqcn.clone(), *lines));
    }
    if !ctx.helpers.is_empty() {
        let code: Vec<String> = ctx.helpers.values().map(|h| h.code.clone()).collect();
        for h in ctx.helpers.values() {
            report.php_inputs.push((format!("ApiController::{}", h.name), h.php_lines));
        }
        files.push(("src/http/api_controller.rs".into(), code.join("\n")));
        modules.push("api_controller");
    }
    files.push(("src/http/resources.rs".into(), ctx.resources.code()));
    for (class, lines) in &ctx.resources.php_lines {
        report.php_inputs.push((class.clone(), *lines));
    }
    modules.push("resources");
    let mut by_file: BTreeMap<&str, Vec<&crate::state::Unit>> = BTreeMap::new();
    for unit in &state.units {
        by_file.entry(unit.file.as_str()).or_default().push(unit);
    }
    for (file, units) in by_file {
        if !units.iter().any(|u| generated.contains_key(&u.key)) {
            continue;
        }
        let mut uses: BTreeSet<String> = BTreeSet::new();
        let mut consts: BTreeSet<String> = BTreeSet::new();
        let mut items = Vec::new();
        let mut seen = BTreeSet::new();
        for unit in units {
            let function = unit.handler.rsplit("::").next().unwrap_or_default();
            if !seen.insert(function.to_owned()) {
                continue;
            }
            match generated.get(&unit.key) {
                Some(handler) => {
                    uses.extend(handler.uses.iter().cloned());
                    consts.extend(handler.consts.iter().cloned());
                    items.push(handler.code.clone());
                    let _ = &handler.function;
                }
                None => items.push(crate::codegen::pending_handler(function, unit.php_source.as_deref())),
            }
        }
        let mut code = imports(&uses);
        if !consts.is_empty() {
            code.push('\n');
            for c in &consts {
                let _ = writeln!(code, "{c}");
            }
        }
        for item in items {
            code.push('\n');
            code.push_str(&item);
        }
        files.push((file.to_owned(), code));
    }
    for (path, code) in &files {
        let full = rust_app.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full, code)?;
        report.files.push((path.clone(), code.lines().count()));
    }
    let mod_rs = http.join("mod.rs");
    let mut text = std::fs::read_to_string(&mod_rs).unwrap_or_default();
    for m in modules {
        if !text.lines().any(|l| l.trim() == format!("pub mod {m};")) {
            let _ = writeln!(text, "pub mod {m};");
        }
    }
    std::fs::write(&mod_rs, text)?;
    let mw = http.join("middleware/mod.rs");
    let mut text = std::fs::read_to_string(&mw).unwrap_or_default();
    for m in middleware_mods {
        if !text.lines().any(|l| l.trim() == format!("pub mod {m};")) {
            text = format!("pub mod {m};\n{text}");
        }
    }
    std::fs::write(&mw, text)?;
    dependencies(rust_app)?;
    Ok(())
}

fn imports(uses: &BTreeSet<String>) -> String {
    let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in uses {
        let is_module = uses.iter().any(|other| other.starts_with(&format!("{path}::")));
        if is_module {
            groups.entry(path.clone()).or_default().insert("self".into());
        } else if let Some((parent, name)) = path.rsplit_once("::") {
            groups.entry(parent.to_owned()).or_default().insert(name.to_owned());
        }
    }
    let mut out = String::from("use laravel::prelude::*;\n\n");
    for (path, names) in groups {
        let mut names: Vec<String> = names.into_iter().collect();
        names.sort_by_key(|n| (n != "self", n.clone()));
        if names.len() == 1 {
            if names[0] == "self" {
                let _ = writeln!(out, "use {path};");
            } else {
                let _ = writeln!(out, "use {path}::{};", names[0]);
            }
        } else {
            let _ = writeln!(out, "use {path}::{{{}}};", names.join(", "));
        }
    }
    out
}

fn dependencies(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("Cargo.toml");
    let mut manifest = std::fs::read_to_string(&path)?;
    for (name, line) in [
        ("form_urlencoded", "form_urlencoded = \"1\""),
        ("hex", "hex = \"0.4\""),
        ("sha2", "sha2 = \"0.10\""),
    ] {
        if !manifest.lines().any(|l| l.starts_with(&format!("{name} ="))) {
            manifest = manifest.replacen("[dependencies]\n", &format!("[dependencies]\n{line}\n"), 1);
        }
    }
    manifest = manifest.replace("serde_json = \"1\"", "serde_json = { version = \"1\", features = [\"preserve_order\"] }");
    let env = std::fs::read_to_string(rust_app.join(".env")).unwrap_or_default();
    let setting = |key: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(|v| v.trim().trim_matches('"').to_owned())
            .unwrap_or_default()
    };
    let mut features = vec![match setting("DB_CONNECTION").as_str() {
        "mysql" | "mariadb" => "database-mysql",
        "pgsql" => "database-postgres",
        _ => "database-sqlite",
    }];
    let drivers = [setting("CACHE_STORE"), setting("QUEUE_CONNECTION"), setting("SESSION_DRIVER")];
    if drivers.iter().any(|d| d == "redis") {
        features.push("redis");
    }
    if drivers.iter().any(|d| d == "sqs") {
        features.push("sqs");
    }
    let list = features.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(", ");
    manifest = manifest
        .lines()
        .map(|l| if l.starts_with("laravel-rust = ") { format!("laravel-rust = {{ version = \"0.4\", features = [{list}] }}") } else { l.to_owned() })
        .collect::<Vec<_>>()
        .join("\n");
    manifest.push('\n');
    if !manifest.contains("[profile.release]") {
        manifest.push_str(RELEASE_PROFILE);
    }
    std::fs::write(path, manifest)?;
    Ok(())
}

const RELEASE_PROFILE: &str = "\n[profile.release]\nopt-level = \"s\"\nlto = \"fat\"\ncodegen-units = 1\nstrip = true\n";

pub fn print(report: &Report) {
    let generated: Vec<&Outcome> = report.routes.iter().filter(|o| o.result.is_ok()).collect();
    let php: usize = generated.iter().map(|o| o.result.as_ref().map_or(0, |r| r.0)).sum();
    let rust: usize = generated.iter().map(|o| o.result.as_ref().map_or(0, |r| r.1)).sum();
    println!("API routes: {}, generated {}, forwarded {}", report.routes.len(), generated.len(), report.routes.len() - generated.len());
    for outcome in &report.routes {
        match &outcome.result {
            Ok((php, rust)) => {
                println!("  generated  {:<52} {} ({php} PHP -> {rust} Rust lines)", outcome.key, outcome.handler);
                for f in &outcome.forwarded {
                    println!("             forwards to PHP when the request asks for {f}");
                }
            }
            Err(gap) => println!("  forwarded  {:<52} {}: {}", outcome.key, gap.category(), gap.detail()),
        }
    }
    println!(
        "Handlers: {php} PHP -> {rust} Rust lines ({:.2} Rust per PHP line)",
        if php == 0 { 0.0 } else { rust as f64 / php as f64 }
    );
    let inputs: usize = report.php_inputs.iter().map(|(_, l)| l).sum();
    let outputs: usize = report.files.iter().filter(|(f, _)| !f.ends_with("json_api.rs") && !f.contains("/handlers/")).map(|(_, l)| l).sum();
    println!("Middleware, requests, base controller and resources: {inputs} PHP -> {outputs} Rust lines");
    println!("Support binding (spatie/laravel-query-builder, timacdonald/json-api subset): {} lines, written once", report.support_lines);
    for note in &report.notes {
        println!("  note: {note}");
    }
}
