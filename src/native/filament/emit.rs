use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::super::ast::{self, Body, Closure, Expr, Stmt};
use super::super::lower::{Ctx, Gap, ParamInfo, Signature, V};
use super::super::schema::Schema;
use super::super::ty::Ty;
use super::hook::Filament;
use super::resource::{Field, Kind, Resource};
use crate::naming::{ident, rust_string, snake};

pub struct Env<'a> {
    pub schema: &'a Schema,
    pub signatures: &'a BTreeMap<String, Signature>,
    pub policies: &'a BTreeMap<String, String>,
}

fn data_ty(resource: &Resource, field: &Field) -> (String, Ty) {
    match &field.kind {
        Kind::TextInput => ("Option<String>".into(), Ty::Opt(Box::new(Ty::Str))),
        Kind::RichEditor => ("filament::RichText".into(), Ty::Other("filament::RichText".into())),
        Kind::Select { .. } => ("Option<filament::wire::Key>".into(), Ty::Other(format!("{}::Key", resource.class))),
        Kind::FileUpload { .. } => ("filament::wire::Files".into(), Ty::Other("filament::wire::Files".into())),
    }
}

fn closure_body(closure: &Closure) -> Vec<Stmt> {
    match &closure.body {
        Body::Block(stmts) => stmts.clone(),
        Body::Expr(e) => vec![Stmt::Return(Some((**e).clone()))],
    }
}

fn this_record(stmts: &[Stmt]) -> Vec<Stmt> {
    fn expr(e: &Expr) -> Expr {
        match e {
            Expr::Prop(recv, name, _) if name == "record" && matches!(&**recv, Expr::Var(v) if v == "this") => Expr::Var("record".into()),
            Expr::Prop(recv, name, n) => Expr::Prop(Box::new(expr(recv)), name.clone(), *n),
            Expr::Method(recv, name, args) => Expr::Method(Box::new(expr(recv)), name.clone(), args.iter().map(|a| ast::Arg { name: a.name.clone(), value: expr(&a.value) }).collect()),
            Expr::Binary(op, a, b) => Expr::Binary(op.clone(), Box::new(expr(a)), Box::new(expr(b))),
            Expr::Unary(op, a) => Expr::Unary(op.clone(), Box::new(expr(a))),
            other => other.clone(),
        }
    }
    stmts
        .iter()
        .map(|s| match s {
            Stmt::Expr(e) => Stmt::Expr(expr(e)),
            Stmt::Return(e) => Stmt::Return(e.as_ref().map(expr)),
            Stmt::If(branches, otherwise) => Stmt::If(branches.iter().map(|(c, b)| (expr(c), this_record(b))).collect(), otherwise.as_ref().map(|o| this_record(o))),
            other => other.clone(),
        })
        .collect()
}

fn lower_closure(env: &Env, resource: &Resource, body: &[Stmt], params: Vec<ParamInfo>, binds: Vec<(String, V)>, ret: Option<Ty>, fields: &BTreeMap<String, Ty>) -> Result<(Vec<String>, bool, bool), Gap> {
    let info = env.schema.model(&resource.model).cloned().unwrap_or_default();
    let hook = Filament { fields, panel: None };
    let mut ctx = Ctx::new(env.schema, &info, env.signatures, true, params, ret, body);
    ctx.hook = Some(&hook);
    let mut lines = ctx.scoped(binds, |ctx| ctx.body(body))?;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    let body = lines.join("\n");
    let used: Vec<&String> = ctx.uses.iter().filter(|u| u.ends_with(" as _") || u.rsplit("::").next().is_some_and(|name| body.match_indices(name).any(|(at, _)| !body[..at].ends_with("::")))).collect();
    for (i, u) in used.into_iter().enumerate() {
        lines.insert(i, format!("use {u};"));
    }
    if ctx.ambient || ctx.ambient_request || ctx.ambient_session {
        return Err(Gap::Unsupported("a closure that reads the request, session or signed-in user".into()));
    }
    Ok((lines, ctx.is_async, ctx.fallible))
}

pub struct Emitted {
    pub code: String,
    pub rust: String,
    pub module: String,
    pub icons: Vec<String>,
}

pub fn emit(env: &Env, resource: &Resource) -> Result<Emitted, Gap> {
    let info = env.schema.model(&resource.model).ok_or_else(|| Gap::Unbound(format!("model {}", resource.model)))?;
    let model = env.schema.path(&resource.model);
    let rust = format!("{}Resource", resource.model);
    let data = format!("{}Data", resource.model);
    let column_ty = |name: &str| -> Result<Ty, Gap> { info.fields.get(name).map(|(_, t)| t.clone()).ok_or_else(|| Gap::Unbound(format!("{}.{name}", resource.model))) };
    let mut fields_ty = BTreeMap::new();
    for field in &resource.fields {
        fields_ty.insert(field.name.clone(), data_ty(resource, field).1);
        column_ty(&field.name)?;
    }
    let mut out = String::new();
    let mut helpers = String::new();
    let mut icons = Vec::new();
    let _ = writeln!(out, "use filament::{{Ability, Field, Form, Kind, Live, Pages, Records, SelectOption, Table, TableQuery}};\n");
    let _ = writeln!(out, "#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]\npub struct {data} {{");
    for field in &resource.fields {
        let (ty, _) = data_ty(resource, field);
        if matches!(field.kind, Kind::Select { .. }) {
            let _ = writeln!(out, "    #[serde(default, deserialize_with = \"filament::wire::key\")]");
        }
        let _ = writeln!(out, "    pub {}: {ty},", ident(&field.name));
    }
    out.push_str("}\n\n");
    let _ = writeln!(out, "pub struct {rust};\n");
    let mut updated = Vec::new();
    for field in resource.fields.iter() {
        if let Some(closure) = &field.after {
            let body = closure_body(closure);
            let mut params = Vec::new();
            let declared = |name: &str| closure.params.iter().any(|p| p.name == name || p.ty.as_deref() == Some(name));
            for p in &closure.params {
                match p.ty.as_deref() {
                    Some("Get" | "Set") => {}
                    Some("?string") if p.name == "old" || p.name == "state" => params.push(ParamInfo { php: p.name.clone(), rust: ident(&p.name), ty: Ty::Opt(Box::new(Ty::Str)), refined: false }),
                    other => return Err(Gap::Unsupported(format!("afterStateUpdated parameter ${} of type {other:?}", p.name))),
                }
            }
            let (lines, is_async, fallible) = lower_closure(env, resource, &body, params, Vec::new(), None, &fields_ty)?;
            if is_async || fallible {
                return Err(Gap::Unsupported(format!("an afterStateUpdated closure on {} that awaits I/O", field.name)));
            }
            let name = format!("{}_updated", ident(&field.name));
            let arg = |php: &str, rust: &str| if declared(php) { rust.to_owned() } else { format!("_{rust}") };
            let _ = writeln!(
                helpers,
                "fn {name}({}: &mut {data}, {}: Option<String>, {}: Option<String>) {{\n{}\n}}\n",
                if declared("Get") || declared("Set") { "data" } else { "_data" },
                arg("old", "old"),
                arg("state", "state"),
                super::super::lower::indent(&lines.join("\n"), 1)
            );
            updated.push(format!("            {} => {name}(data, old, data.{}.clone()),", rust_string(&field.name), ident(&field.name)));
        }
        if let Some(closure) = &field.disable_when {
            let mut body = closure_body(closure);
            let mut value = None;
            let mut record = None;
            for p in &closure.params {
                match p.ty.as_deref() {
                    Some("string") => value = Some(p.name.clone()),
                    Some(t) if t.trim_start_matches('?') == resource.model => record = Some(p.name.clone()),
                    other => return Err(Gap::Unsupported(format!("disableOptionWhen parameter ${} of type {other:?}", p.name))),
                }
            }
            let mut params = Vec::new();
            if let Some(value) = &value {
                params.push(ParamInfo { php: value.clone(), rust: "value".into(), ty: Ty::StrRef, refined: false });
            }
            let mut guarded = false;
            if let (Some(name), [Stmt::Return(Some(Expr::Binary(op, left, right)))]) = (&record, body.as_slice())
                && op == "&&"
                && matches!(&**left, Expr::Var(v) if v == name)
            {
                body = vec![Stmt::Return(Some((**right).clone()))];
                params.push(ParamInfo { php: name.clone(), rust: "record".into(), ty: Ty::Model(resource.model.clone()), refined: false });
                guarded = true;
            } else if let Some(name) = &record {
                params.push(ParamInfo { php: name.clone(), rust: "record".into(), ty: Ty::Opt(Box::new(Ty::Model(resource.model.clone()))), refined: false });
            }
            let (lines, is_async, _) = lower_closure(env, resource, &body, params, Vec::new(), Some(Ty::Bool), &fields_ty)?;
            if is_async {
                return Err(Gap::Unsupported("a disableOptionWhen closure that awaits I/O".into()));
            }
            let inner = super::super::lower::indent(&lines.join("\n"), if guarded { 2 } else { 1 });
            let body = if guarded { format!("    record.is_some_and(|record| {{\n{inner}\n    }})") } else { inner };
            let _ = writeln!(
                helpers,
                "fn {}_disabled({}: &str, {}: Option<&{model}>) -> bool {{\n{body}\n}}\n",
                ident(&field.name),
                if value.is_some() { "value" } else { "_value" },
                if record.is_some() { "record" } else { "_record" },
            );
        }
    }
    let mut before = String::new();
    if let Some(closure) = &resource.before_delete {
        let body = this_record(&closure_body(closure));
        let binds = vec![("record".to_owned(), V::place("record", Ty::Model(resource.model.clone())))];
        let (lines, _, _) = lower_closure(env, resource, &body, Vec::new(), binds, None, &fields_ty)?;
        for icon in format!("{lines:?}").split(".icon(\\\"").skip(1) {
            icons.push(icon.split('\\').next().unwrap_or_default().to_owned());
        }
        before = format!(
            "\n    async fn before_delete(record: &{model}, cx: &mut livewire::Cx<'_>, hook: &mut filament::DeleteHook) -> laravel::Result<()> {{\n{}\n        Ok(())\n    }}\n",
            super::super::lower::indent(&lines.join("\n"), 2)
        );
    }
    let fields: Vec<String> = resource
        .fields
        .iter()
        .map(|f| {
            let kind = match &f.kind {
                Kind::TextInput => "Kind::TextInput".to_owned(),
                Kind::RichEditor => "Kind::RichEditor".to_owned(),
                Kind::Select { searchable, .. } => format!("Kind::Select {{ searchable: {searchable} }}"),
                Kind::FileUpload { accepted } => format!("Kind::FileUpload {{ accepted: &[{}] }}", accepted.iter().map(|a| rust_string(a)).collect::<Vec<_>>().join(", ")),
            };
            let mut code = format!("Field::new({}, {}, {kind})", rust_string(&f.name), rust_string(&f.label));
            if f.required {
                code.push_str(".required()");
            }
            if let Some(max) = f.max_length {
                let _ = write!(code, ".max_length({max})");
            }
            match f.live {
                ".live" => code.push_str(".live(Live::Live)"),
                ".live.blur" => code.push_str(".live(Live::OnBlur)"),
                _ => {}
            }
            if f.span_full {
                code.push_str(".span_full()");
            }
            format!("                {code},")
        })
        .collect();
    let columns: Vec<String> = resource
        .table
        .iter()
        .map(|c| format!("                filament::Column {{ name: {}, label: {}, sortable: {}, searchable: {} }},", rust_string(&c.name), rust_string(&c.label), c.sortable, c.searchable))
        .collect();
    let mut cells = Vec::new();
    let mut search = Vec::new();
    let mut sorts = Vec::new();
    for c in &resource.table {
        let ty = column_ty(&c.name)?;
        let field = format!("record.{}", ident(&c.name));
        cells.push(match ty {
            Ty::Str => format!("{field}.clone()"),
            Ty::Opt(inner) if *inner == Ty::Str => format!("{field}.clone().unwrap_or_default()"),
            Ty::Int(_) => format!("{field}.to_string()"),
            Ty::Opt(inner) if matches!(*inner, Ty::Int(_)) => format!("{field}.map(|v| v.to_string()).unwrap_or_default()"),
            other => return Err(Gap::Untyped(format!("table column {} of type {other}", c.name))),
        });
        if c.searchable {
            search.push(format!("{model}::{}.like(&pattern)", ident(&c.name)));
        }
        if c.sortable {
            sorts.push(format!(
                "            Some((column, direction)) if column == {} => query.order_by(match direction {{ filament::Direction::Asc => {model}::{col}.asc(), filament::Direction::Desc => {model}::{col}.desc() }}),",
                rust_string(&c.name),
                col = ident(&c.name)
            ));
        }
    }
    let default_order = match &resource.default_sort {
        Some(sort) => {
            let (column, direction) = sort.split_once(':').unwrap_or((sort, "asc"));
            column_ty(column)?;
            format!("query.order_by({model}::{}.{direction}())", ident(column))
        }
        None => "query".to_owned(),
    };
    let search_code = if search.is_empty() {
        String::new()
    } else {
        format!("        if let Some(pattern) = query_spec.pattern() {{\n            query = query.filter({});\n        }}\n", search.join(" | "))
    };
    let mut fill = Vec::new();
    let mut create = Vec::new();
    let mut checks = Vec::new();
    for f in &resource.fields {
        let name = ident(&f.name);
        let ty = column_ty(&f.name)?;
        let (fill_code, save_code) = match (&f.kind, &ty) {
            (Kind::TextInput, Ty::Str) => (format!("Some(record.{name}.clone())"), format!("data.{name}.clone().unwrap_or_default()")),
            (Kind::TextInput, Ty::Opt(inner)) if **inner == Ty::Str => (format!("record.{name}.clone()"), format!("data.{name}.clone()")),
            (Kind::RichEditor, Ty::Opt(inner)) if **inner == Ty::Str => (format!("filament::RichText::from_html(record.{name}.as_deref().unwrap_or_default())"), format!("Some(data.{name}.to_html())")),
            (Kind::RichEditor, Ty::Str) => (format!("filament::RichText::from_html(&record.{name})"), format!("data.{name}.to_html()")),
            (Kind::Select { .. }, Ty::Opt(inner)) if matches!(**inner, Ty::Int("u64")) => (format!("record.{name}.map(filament::wire::Key::of)"), format!("data.{name}.map(|key| key.0)")),
            (Kind::FileUpload { .. }, Ty::Opt(inner)) if **inner == Ty::Str => (format!("filament::wire::Files::single(record.{name}.as_deref())"), format!("data.{name}.first()")),
            (kind, ty) => return Err(Gap::Untyped(format!("{kind:?} field {} over a {ty} column", f.name))),
        };
        fill.push(format!("{name}: {fill_code}"));
        create.push(format!("{name}: {save_code}"));
        match &f.kind {
            Kind::TextInput => checks.push(format!("        form.check({}, &data.{name}, &mut errors);", rust_string(&f.name))),
            Kind::RichEditor => checks.push(format!("        form.check_rich({}, &data.{name}, &mut errors);", rust_string(&f.name))),
            _ if f.required => return Err(Gap::Unsupported(format!("required {:?} field {}", f.kind, f.name))),
            _ => {}
        }
    }
    let mut options = String::new();
    for f in &resource.fields {
        if let Kind::Select { relationship: (relation, title), .. } = &f.kind {
            let rel = info.relations.get(relation).ok_or_else(|| Gap::Unbound(format!("{}::{relation}()", resource.model)))?;
            let related = rel.related.as_str();
            let related_path = env.schema.path(related);
            let related_info = env.schema.model(related).ok_or_else(|| Gap::Unbound(format!("model {related}")))?;
            match related_info.fields.get(title).map(|(_, t)| t) {
                Some(Ty::Str) => {}
                other => return Err(Gap::Untyped(format!("relationship title {title} of type {other:?}"))),
            }
            let disabled = if f.disable_when.is_some() { format!("{}_disabled(&value, record)", ident(&f.name)) } else { "false".to_owned() };
            let _ = write!(
                options,
                "            {} => {{\n                let mut query = {related_path}::query().order_by({related_path}::{t}.asc());\n                if let Some(search) = search {{\n                    query = query.filter({related_path}::{t}.like(format!(\"%{{}}%\", search.to_lowercase())));\n                }}\n                let mut out = Vec::new();\n                for item in query.limit(50).get().await? {{\n                    let value = item.id.to_string();\n                    out.push(SelectOption {{ label: item.{t}.clone(), is_disabled: {disabled}, value }});\n                }}\n                Ok(out)\n            }}\n",
                rust_string(&f.name),
                t = ident(title),
            );
        }
    }
    let policy = |ability: &str| -> Result<String, Gap> {
        env.policies.get(&format!("{}::{ability}", resource.model)).cloned().ok_or_else(|| Gap::Unbound(format!("{}Policy::{ability}()", resource.model)))
    };
    let mut abilities = Vec::new();
    for (variant, ability) in [("ViewAny", "viewAny"), ("View", "view"), ("Create", "create"), ("Update", "update"), ("Delete", "delete"), ("DeleteAny", "deleteAny")] {
        abilities.push(format!("            Ability::{variant} => {},", policy(ability)?));
    }
    let edit_action = if resource.edit_action { "filament::RecordAction::Edit" } else { "" };
    let _ = write!(
        out,
        "impl filament::Resource for {rust} {{
    type Admin = crate::admin::Admin;
    type Data = {data};
    type Record = {model};

    const SLUG: &'static str = {slug};
    const MODEL: &'static str = {model_fqcn};
    const LABEL: &'static str = {label};
    const PLURAL: &'static str = {plural};
    const PAGES: Pages = Pages {{ list: {list}, create: {create_page}, edit: {edit} }};

    fn form() -> Form {{
        Form {{
            columns: {columns},
            fields: vec![
{fields}
            ],
        }}
    }}

    fn table() -> Table {{
        Table {{
            columns: vec![
{table_columns}
            ],
            per_page: 10,
            per_page_options: &[5, 10, 25, 50],
            record_actions: vec![{edit_action}],
        }}
    }}

    fn key(record: &{model}) -> u64 {{
        record.id
    }}

    async fn find(key: u64) -> laravel::Result<Option<{model}>> {{
        {model}::find(key).await
    }}

    async fn records(query_spec: &TableQuery) -> laravel::Result<Records<{model}>> {{
        let mut query = {model}::query();
{search_code}        let query = match &query_spec.sort {{
{sorts}
            _ => {default_order},
        }};
        let page = query.order_by({model}::id.asc()).paginate(query_spec.per_page).page(query_spec.page).await?;
        Ok(Records {{ total: page.total(), items: page.items().to_vec() }})
    }}

    fn cells(record: &{model}) -> Vec<String> {{
        vec![{cells}]
    }}

    fn fill(record: &{model}) -> {data} {{
        {data} {{ {fill} }}
    }}

    fn validate(data: &{data}) -> Vec<(String, String)> {{
        let form = Self::form();
        let mut errors = Vec::new();
{checks}
        errors
    }}

    async fn create(data: &{data}) -> laravel::Result<{model}> {{
        laravel::model::create!({model} {{ {create} }}).await
    }}

    async fn save(record: {model}, data: &{data}) -> laravel::Result<{model}> {{
        let mut record = record;
        laravel::model::update!(record {{ {create} }}).await?;
        Ok(record)
    }}

    async fn delete(record: {model}) -> laravel::Result<()> {{
        record.delete().await
    }}

    async fn can(policy_user: &crate::models::User, ability: Ability) -> laravel::Result<bool> {{
        Ok(match ability {{
{abilities}
        }})
    }}

    fn updated(data: &mut {data}, field: &str, old: Option<String>) {{
        match field {{
{updated}
            _ => {{}}
        }}
    }}

    async fn options(field: &str, search: Option<&str>, record: Option<&{model}>) -> laravel::Result<Vec<SelectOption>> {{
        let _ = record;
        match field {{
{options}            _ => Ok(Vec::new()),
        }}
    }}
{before}}}

{helpers}",
        slug = rust_string(&resource.slug),
        model_fqcn = rust_string(&resource.model_fqcn),
        label = rust_string(&resource.label),
        plural = rust_string(&resource.plural),
        list = rust_string(&resource.pages[0]),
        create_page = rust_string(&resource.pages[1]),
        edit = rust_string(&resource.pages[2]),
        columns = resource.columns,
        fields = fields.join("\n"),
        table_columns = columns.join("\n"),
        sorts = sorts.join("\n"),
        cells = cells.join(", "),
        fill = fill.join(", "),
        checks = checks.join("\n"),
        create = create.join(", "),
        abilities = abilities.join("\n"),
        updated = updated.join("\n"),
    );
    Ok(Emitted { code: out.trim_end().to_owned() + "\n", rust, module: snake(&resource.model), icons })
}
