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
    pub audits: &'a BTreeMap<String, Result<Audited, Gap>>,
    pub columns: &'a BTreeMap<String, Vec<(String, String, Ty)>>,
    pub fillable: &'a BTreeMap<String, Assignable>,
}

pub struct Assignable {
    pub fillable: Vec<String>,
    pub guarded: Vec<String>,
    pub casts: BTreeMap<String, String>,
}

pub struct Audited {
    pub morph: String,
    pub columns: Vec<(String, String, Ty)>,
    pub hooked: Vec<String>,
    pub stored: BTreeMap<String, crate::probe::Stored>,
}

fn data_ty(info: &super::super::schema::ModelInfo, field: &Field) -> (String, Ty) {
    super::form::emit::data_ty(field, info.fields.get(&field.name).map(|(_, t)| t))
}

fn override_code(target: &str, pairs: &[String]) -> String {
    if pairs.is_empty() {
        return String::new();
    }
    format!("        for (name, value) in [{}] {{\n            if let Some(slot) = {target}.iter_mut().find(|(column, _)| *column == name) {{\n                slot.1 = value;\n            }}\n        }}\n", pairs.join(", "))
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
    let hook = Filament { fields, panel: None, gate: None };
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

fn record_binds(resource: &Resource, closure: &Closure) -> Vec<(String, V)> {
    let mut binds = vec![("record".to_owned(), V::place("record", Ty::Model(resource.model.clone())))];
    for param in &closure.params {
        if param.ty.as_deref().is_some_and(|t| t.trim_start_matches('?') == resource.model) && param.name != "record" {
            binds.push((param.name.clone(), V::place("record", Ty::Model(resource.model.clone()))));
        }
    }
    binds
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
        fields_ty.insert(field.name.clone(), data_ty(info, field).1);
        if !matches!(field.kind, Kind::Select { multiple: true, .. }) {
            column_ty(&field.name)?;
        }
    }
    let mut out = String::new();
    let mut helpers = String::new();
    let mut icons = Vec::new();
    let mut imports = vec!["Ability", "Field", "Form", "Kind", "Operation", "Pages", "Records", "Table", "TableQuery"];
    if resource.fields.iter().any(|f| !f.live.is_empty()) {
        imports.push("Live");
    }
    if resource.fields.iter().any(|f| matches!(f.kind, Kind::Select { .. })) {
        imports.push("SelectOption");
    }
    if super::form::emit::uses_sections(resource) {
        imports.push("Section");
    }
    imports.sort();
    let _ = writeln!(out, "use filament::{{{}}};\n", imports.join(", "));
    let audit_marker = out.len();
    let _ = writeln!(out, "#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]\npub struct {data} {{");
    for field in &resource.fields {
        let (ty, _) = data_ty(info, field);
        if matches!(field.kind, Kind::Select { multiple: true, .. } | Kind::TagsInput { .. }) {
            let _ = writeln!(out, "    #[serde(default)]");
        } else if matches!(field.kind, Kind::Select { .. }) {
            let _ = writeln!(out, "    #[serde(default, deserialize_with = \"filament::wire::key\")]");
        }
        let _ = writeln!(out, "    pub {}: {ty},", ident(&field.name));
    }
    out.push_str("    #[serde(flatten, default)]\n    pub extra: serde_json::Map<String, serde_json::Value>,\n}\n\n");
    let defaults: Vec<String> = resource
        .fields
        .iter()
        .map(|f| format!("            {}: {},", ident(&f.name), super::form::emit::default_value(f)))
        .chain(std::iter::once("            extra: Default::default(),".to_owned()))
        .collect();
    let _ = writeln!(out, "impl Default for {data} {{\n    fn default() -> Self {{\n        {data} {{\n{}\n        }}\n    }}\n}}\n", defaults.join("\n"));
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
        let (lines, _, _) = lower_closure(env, resource, &body, Vec::new(), record_binds(resource, closure), None, &fields_ty)?;
        for icon in format!("{lines:?}").split(".icon(\\\"").skip(1) {
            icons.push(icon.split('\\').next().unwrap_or_default().to_owned());
        }
        before = format!(
            "\n    async fn before_delete(record: &{model}, cx: &mut livewire::Cx<'_>, hook: &mut filament::DeleteHook) -> laravel::Result<()> {{\n{}\n        Ok(())\n    }}\n",
            super::super::lower::indent(&lines.join("\n"), 2)
        );
    }
    if let Some(closure) = &resource.after_delete {
        let body = this_record(&closure_body(closure));
        let (lines, _, _) = lower_closure(env, resource, &body, Vec::new(), record_binds(resource, closure), None, &fields_ty)?;
        let _ = write!(
            before,
            "\n    async fn after_delete(record: &{model}, cx: &mut livewire::Cx<'_>) -> laravel::Result<()> {{\n        let _ = cx;\n{}\n        Ok(())\n    }}\n",
            super::super::lower::indent(&lines.join("\n"), 2)
        );
    }
    if let Some(cond) = &resource.header_hidden {
        let body = this_record(&[Stmt::Return(Some(ast::Expr::Unary("!".into(), Box::new(cond.clone()))))]);
        let binds = vec![("record".to_owned(), V::place("record", Ty::Model(resource.model.clone())))];
        let (lines, _, _) = lower_closure(env, resource, &body, Vec::new(), binds, Some(Ty::Bool), &fields_ty)?;
        let _ = write!(
            before,
            "\n    async fn delete_visible(record: &{model}) -> laravel::Result<bool> {{\n{}\n    }}\n",
            super::super::lower::indent(&lines.join("\n"), 2)
        );
    }
    if let Some(closure) = &resource.before_bulk_delete {
        let records = closure.params.iter().find(|p| p.ty.is_none() || p.ty.as_deref().is_some_and(|t| t.contains("Collection"))).map(|p| p.name.clone());
        let body = closure_body(closure);
        let [Stmt::Foreach(Expr::Var(list), None, item, inner)] = body.as_slice() else {
            return Err(Gap::Unsupported("a DeleteBulkAction before() closure other than a loop over the records".into()));
        };
        if Some(list) != records.as_ref() {
            return Err(Gap::Unsupported("a DeleteBulkAction before() loop over something other than the records".into()));
        }
        let binds = vec![(item.clone(), V::place("record", Ty::Model(resource.model.clone())))];
        let (lines, _, _) = lower_closure(env, resource, inner, Vec::new(), binds, None, &fields_ty)?;
        for icon in format!("{lines:?}").split(".icon(\\\"").skip(1) {
            icons.push(icon.split('\\').next().unwrap_or_default().to_owned());
        }
        let _ = write!(
            before,
            "\n    async fn before_bulk_delete(records: &[{model}], cx: &mut livewire::Cx<'_>, hook: &mut filament::DeleteHook) -> laravel::Result<()> {{\n        for record in records {{\n{}\n        }}\n        Ok(())\n    }}\n",
            super::super::lower::indent(&lines.join("\n"), 3)
        );
    }
    let number_columns: Vec<String> = resource.fields.iter().filter(|f| matches!(data_ty(info, f).1, Ty::Other(ref t) if t == "filament::Number")).map(|f| f.name.clone()).collect();
    let form_code = super::form::emit::form(resource, &number_columns);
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
        if let Some(closure) = &c.format {
            let (param_ty, arg) = match &ty {
                Ty::Str => (Ty::StrRef, format!("&{field}")),
                Ty::Int(_) => (ty.clone(), field.clone()),
                other => return Err(Gap::Untyped(format!("formatStateUsing over a {other} column"))),
            };
            let mut params = Vec::new();
            for p in &closure.params {
                match (p.name.as_str(), p.ty.as_deref()) {
                    ("state", None | Some("string" | "int" | "?string")) => params.push(ParamInfo { php: p.name.clone(), rust: "state".into(), ty: param_ty.clone(), refined: false }),
                    (name, ty) => return Err(Gap::Unsupported(format!("formatStateUsing parameter ${name} of type {ty:?}"))),
                }
            }
            let (lines, is_async, _) = lower_closure(env, resource, &closure_body(closure), params, Vec::new(), Some(Ty::Str), &fields_ty)?;
            if is_async {
                return Err(Gap::Unsupported(format!("a formatStateUsing closure on {} that awaits I/O", c.name)));
            }
            let name = format!("{}_state", ident(&c.name));
            let rust_ty = if param_ty == Ty::StrRef { "&str".to_owned() } else { "u64".to_owned() };
            let state = if closure.params.is_empty() { "_state" } else { "state" };
            let _ = writeln!(helpers, "fn {name}({state}: {rust_ty}) -> String {{\n{}\n}}\n", super::super::lower::indent(&lines.join("\n"), 1));
            cells.push(format!("{name}({arg})"));
        } else {
        cells.push(match ty {
            Ty::Str => format!("{field}.clone()"),
            Ty::Opt(inner) if *inner == Ty::Str => format!("{field}.clone().unwrap_or_default()"),
            Ty::Int(_) => format!("{field}.to_string()"),
            Ty::Opt(inner) if matches!(*inner, Ty::Int(_)) => format!("{field}.map(|v| v.to_string()).unwrap_or_default()"),
            Ty::Decimal => format!("{field}.to_string()"),
            other => return Err(Gap::Untyped(format!("table column {} of type {other}", c.name))),
        });
        }
        if c.searchable {
            let text = matches!(column_ty(&c.name)?.base(), Ty::Str);
            search.push(format!("{model}::{}{}.like(&pattern)", ident(&c.name), if text { "" } else { ".expr()" }));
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
    let fillable = |name: &str| env.fillable.get(&resource.model).is_none_or(|m| m.fillable.iter().any(|f| f == name) || (m.fillable.is_empty() && !m.guarded.iter().any(|g| g == "*" || g == name)));
    let bool_cast = |name: &str| env.fillable.get(&resource.model).and_then(|m| m.casts.get(name)).is_some_and(|c| matches!(c.as_str(), "bool" | "boolean"));
    let mut fill = Vec::new();
    let mut create = Vec::new();
    let mut update = Vec::new();
    let mut prepare = Vec::new();
    let mut relations = Vec::new();
    let mut audit_overrides = Vec::new();
    let mut checks = Vec::new();
    for f in &resource.fields {
        let name = ident(&f.name);
        let column = info.fields.get(&f.name).map(|(_, t)| t);
        let record_field = info.field(&f.name).map(|(field, _)| field).unwrap_or_else(|| name.clone());
        let persist = super::form::emit::persist(f, column.filter(|_| !matches!(f.kind, Kind::Select { multiple: true, .. })), &record_field)?;
        fill.push(format!("{name}: {}", persist.fill));
        let field = rust_string(&f.name);
        let dynamic = f.dynamic.iter().any(|(which, _)| matches!(which, super::form::Dynamic::Visible | super::form::Dynamic::Hidden | super::form::Dynamic::Disabled));
        if !fillable(&f.name) && persist.relation.is_none() {
            checks.push(format!("        filament::check(&Self::field({field}, data, operation, record).await?, &data.{name}, operation, &mut errors);"));
            continue;
        }
        if let Some(sync) = &persist.relation {
            relations.push((field.clone(), dynamic, f.disabled_on, sync.clone()));
        } else {
            if dynamic && !matches!(column, Some(Ty::Opt(_))) {
                return Err(Gap::Unsupported(format!("a conditionally hidden or disabled field {} over a non-null column", f.name)));
            }
            if f.disabled_on != Some("Create") && f.hidden_on != Some("Create") {
                let value = if dynamic { format!("if Self::field({field}, data, Operation::Create, None).await?.dehydrated(Operation::Create) {{ {} }} else {{ None }}", persist.save) } else { persist.save.clone() };
                create.push(format!("{record_field}: {value}"));
            }
            if f.disabled_on != Some("Edit") && f.hidden_on != Some("Edit") {
                if dynamic {
                    prepare.push(format!("        let {record_field} = if Self::field({field}, data, Operation::Edit, Some(&record)).await?.dehydrated(Operation::Edit) {{ {} }} else {{ record.{record_field}.clone() }};", persist.save));
                    update.push(record_field.clone());
                } else {
                    update.push(format!("{record_field}: {}", persist.save));
                }
            }
            if let Some(audit) = &persist.audit {
                audit_overrides.push((f.name.clone(), dynamic, audit.clone(), persist.before.clone()));
            }
        }
        checks.push(format!("        filament::check(&Self::field({field}, data, operation, record).await?, &data.{name}, operation, &mut errors);"));
        if f.unique {
            let ty = column_ty(&f.name)?;
            if !matches!(ty.base(), Ty::Str) {
                return Err(Gap::Untyped(format!("unique {} over a {ty} column", f.name)));
            }
            let key = ident(&info.key);
            let key_value = if matches!(info.key_ty(), Ty::Str) { format!("record.{key}.clone()") } else { format!("record.{key}") };
            checks.push(format!(
                "        if filament::passes(&Self::field({field}, data, operation, record).await?, operation, &errors)\n            && let Some(value) = data.{name}.as_deref().filter(|value| !value.is_empty())\n        {{\n            let mut query = {model}::query().filter({model}::{name}.eq(value));\n            if let Some(record) = record {{\n                query = query.filter({model}::{key}.ne({key_value}));\n            }}\n            if query.exists().await? {{\n                form.reject_taken({field}, &mut errors);\n            }}\n        }}",
            ));
        }
    }
    let mut options = String::new();
    let form_lowering = super::form::emit::Lowering { schema: env.schema, signatures: env.signatures, fields: &fields_ty };
    for f in &resource.fields {
        if let Kind::Select { relationship: (relation, title), .. } = &f.kind {
            let rel = info.relations.get(relation).ok_or_else(|| Gap::Unbound(format!("{}::{relation}()", resource.model)))?;
            let related = rel.related.as_str();
            let related_path = env.schema.path(related);
            let related_info = env.schema.model(related).ok_or_else(|| Gap::Unbound(format!("model {related}")))?;
            let label = super::form::emit::label_using(&form_lowering, f, related, &related_path)?;
            let title_ty = related_info.fields.get(title).map(|(_, t)| t);
            let label_code = match (&label, title_ty) {
                (Some((name, helper)), _) => {
                    helpers.push_str(helper);
                    helpers.push('\n');
                    format!("{name}(&item).await?")
                }
                (None, Some(Ty::Str)) => format!("item.{}.clone()", ident(title)),
                (None, other) => return Err(Gap::Untyped(format!("relationship title {title} of type {other:?}"))),
            };
            let search = match title_ty {
                Some(Ty::Str) => format!("                if let Some(search) = search {{\n                    query = query.filter({related_path}::{t}.like(format!(\"%{{}}%\", search.to_lowercase())));\n                }}\n", t = ident(title)),
                Some(Ty::Int(_)) => format!("                if let Some(search) = search {{\n                    query = query.filter({related_path}::{t}.expr().like(format!(\"%{{}}%\", search.to_lowercase())));\n                }}\n", t = ident(title)),
                other => return Err(Gap::Untyped(format!("relationship title {title} of type {other:?}"))),
            };
            let base = super::form::emit::modified_query(&form_lowering, resource, f, related, &related_path)?;
            let disabled = if f.disable_when.is_some() { format!("{}_disabled(&value, record)", ident(&f.name)) } else { "false".to_owned() };
            let _ = write!(
                options,
                "            {} => {{\n                let mut query = {base}.order_by({related_path}::{t}.asc());\n{search}                let mut out = Vec::new();\n                for item in query.limit(50).get().await? {{\n                    let value = item.id.to_string();\n                    out.push(SelectOption {{ label: {label_code}, is_disabled: {disabled}, value }});\n                }}\n                Ok(out)\n            }}\n",
                rust_string(&f.name),
                t = ident(title),
            );
        }
    }
    let (key_field, key_ty) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{} key", resource.model)))?;
    let (key_code, find_code) = match key_ty {
        Ty::Int("u64") => (format!("filament::RecordKey::Int(record.{key_field})"), format!("        let Ok(key) = key.parse::<u64>() else {{ return Ok(None) }};\n        {model}::find(key).await")),
        Ty::Str => (format!("filament::RecordKey::Text(record.{key_field}.clone())"), format!("        {model}::find(key.to_owned()).await")),
        other => return Err(Gap::Untyped(format!("record key of type {other}"))),
    };
    let policy = |ability: &str| -> Result<String, Gap> {
        env.policies.get(&format!("{}::{ability}", resource.model)).cloned().ok_or_else(|| Gap::Unbound(format!("{}Policy::{ability}()", resource.model)))
    };
    let mut abilities = Vec::new();
    for (variant, ability) in [("ViewAny", "viewAny"), ("View", "view"), ("Create", "create"), ("Update", "update"), ("Delete", "delete"), ("DeleteAny", "deleteAny")] {
        abilities.push(format!("            Ability::{variant} => {},", policy(ability)?));
    }
    let lowering = super::meta::Lowering { schema: env.schema, signatures: env.signatures, policies: env.policies };
    let mut gates = String::new();
    if let Some(body) = &resource.meta.access {
        let _ = write!(gates, "\n    async fn can_access(policy_user: &crate::models::User) -> laravel::Result<bool> {{\n{}\n    }}\n", super::super::lower::indent(&lowering.body(&resource.model, body, None)?, 1));
    }
    if let Some((param, body)) = &resource.meta.edit {
        let _ = write!(
            gates,
            "\n    async fn can_edit(policy_user: &crate::models::User, record: &{model}) -> laravel::Result<bool> {{\n{}\n    }}\n",
            super::super::lower::indent(&lowering.body(&resource.model, body, Some((param, &resource.model)))?, 1)
        );
    }
    if let Some(body) = &resource.meta.create {
        let _ = write!(helpers, "async fn can_create(policy_user: &crate::models::User) -> laravel::Result<bool> {{\n{}\n}}\n\n", lowering.body(&resource.model, body, None)?);
        if let Some(line) = abilities.iter_mut().find(|l| l.contains("Ability::Create =>")) {
            *line = line.replacen("Ability::Create => ", "Ability::Create => can_create(policy_user).await? && ", 1);
        }
    }
    let mut base_query = format!("{model}::query()");
    if !resource.meta.query.is_empty() {
        let mut expr = ast::Expr::Static(resource.model.clone(), "query".into(), Vec::new());
        for (name, args) in &resource.meta.query {
            expr = ast::Expr::Method(Box::new(expr), name.clone(), args.clone());
        }
        let (lines, _, _) = lower_closure(env, resource, &[Stmt::Return(Some(expr))], Vec::new(), Vec::new(), None, &fields_ty)?;
        let [line] = lines.as_slice() else { return Err(Gap::Unsupported("getEloquentQuery() with statements".into())) };
        base_query = line.trim_start_matches("return ").trim_end_matches(';').to_owned();
    }
    let find_code = if resource.meta.query.is_empty() { find_code } else { find_code.replace(&format!("{model}::find("), &format!("{base_query}.find(")) };
    let mut create_values = String::new();
    let mut was = Vec::new();
    let mut number_before = Vec::new();
    let mut update_values = Vec::new();
    for f in &resource.fields {
        if matches!(f.kind, Kind::Select { multiple: true, .. }) || !fillable(&f.name) {
            continue;
        }
        let name = ident(&f.name);
        let field = rust_string(&f.name);
        let dynamic = f.dynamic.iter().any(|(which, _)| matches!(which, super::form::Dynamic::Visible | super::form::Dynamic::Hidden | super::form::Dynamic::Disabled));
        let (over, before) = audit_overrides.iter().find(|(n, _, _, _)| *n == f.name).map(|(_, _, a, b)| (Some(a.clone()), b.clone())).unwrap_or_default();
        if let Some(over) = &over {
            if let Some(before) = &before {
                number_before.push(format!("({field}, {before})"));
            }
            let record_field = info.field(&f.name).map(|(field, _)| field).unwrap_or_else(|| name.clone());
            let over = if matches!(f.kind, Kind::Toggle) && bool_cast(&f.name) {
                was.push(format!("        let {record_field}_was = record.{record_field};\n"));
                format!("if data.{name} == {record_field}_was {{ serde_json::Value::from(u8::from({record_field}_was)) }} else {{ {over} }}")
            } else {
                over.clone()
            };
            let over = &over;
            let kept = before.clone().unwrap_or_else(|| format!("serde_json::json!(record.{name})"));
            let value = if dynamic { format!("if Self::field({field}, data, Operation::Edit, Some(&record)).await?.dehydrated(Operation::Edit) {{ {over} }} else {{ {kept} }}") } else { over.clone() };
            if f.disabled_on != Some("Edit") && f.hidden_on != Some("Edit") {
                update_values.push(format!("({field}, {value})"));
            }
        }
        if f.disabled_on == Some("Create") || f.hidden_on == Some("Create") {
            continue;
        }
        let value = match (&over, &f.kind) {
            (Some(over), _) => over.clone(),
            (None, Kind::DatePicker | Kind::TagsInput { .. }) => format!("raw.iter().find(|(column, _)| *column == {field}).map(|(_, value)| value.clone()).unwrap_or_default()"),
            (None, _) => {
                let record_field = info.field(&f.name).map(|(field, _)| field).unwrap_or_else(|| name.clone());
                let save = create.iter().find_map(|c| c.strip_prefix(&format!("{record_field}: "))).unwrap_or_default();
                format!("serde_json::json!({save})")
            }
        };
        let insert = format!("values.insert({field}.to_owned(), {value});");
        if dynamic {
            let _ = writeln!(create_values, "        if Self::field({field}, data, Operation::Create, None).await?.dehydrated(Operation::Create) {{\n            {insert}\n        }}");
        } else {
            let _ = writeln!(create_values, "        {insert}");
        }
    }
    let sync_code: String = relations
        .iter()
        .map(|(field, dynamic, disabled_on, sync)| {
            let _ = disabled_on;
            if *dynamic { format!("        if Self::field({field}, data, operation, Some(&record)).await?.dehydrated(operation) {{\n            {sync}\n        }}\n") } else { format!("        {sync}\n") }
        })
        .collect();
    let create_sync = sync_code.replace("operation", "Operation::Create");
    let update_sync = sync_code.replace("operation", "Operation::Edit");
    let update_list = update.join(", ");
    let (create_code, save_code, delete_code) = match env.audits.get(&resource.model) {
        None => (
            format!("        let _ = actor;\n        let record = laravel::model::create!({model} {{ {} }}).await?;\n{create_sync}        Ok(record)", create.join(", ")),
            format!("        let _ = actor;\n        let mut record = record;\n{}        laravel::model::update!(record {{ {update_list} }}).await?;\n{update_sync}        Ok(record)", prepare.iter().map(|p| format!("{p}\n")).collect::<String>()),
            "        let _ = actor;\n        record.delete().await".to_owned(),
        ),
        Some(Err(gap)) => return Err(gap.clone()),
        Some(Ok(audited)) => {
            let mut raw = Vec::new();
            for (column, field, ty) in &audited.columns {
                raw.push(format!("        ({}, {}),", rust_string(column), super::super::http::write::raw_value("record", field, ty, audited.stored.get(column).copied().unwrap_or_default())?));
            }
            let _ = write!(
                helpers,
                "fn audit_values(record: &{model}) -> Vec<(&'static str, serde_json::Value)> {{\n    use crate::http::json_api::Attribute as _;\n    vec![\n{}\n    ]\n}}\n\n",
                raw.join("\n")
            );
            let mut hooked = String::new();
            for column in audited.hooked.iter().filter(|c| !resource.fields.iter().any(|f| f.name == **c)) {
                let _ = write!(hooked, "        if let Some((_, value)) = audit_values(&record).into_iter().find(|(name, _)| *name == {}) {{\n            values.insert({}.to_owned(), value);\n        }}\n", rust_string(column), rust_string(column));
            }
            let morph = rust_string(&audited.morph);
            let key = format!("record.{key_field}");
            (
                format!(
                    "        let record = laravel::model::create!({model} {{ {} }}).await?;\n{create_sync}{}        let mut values = serde_json::Map::new();\n{create_values}{hooked}        values.insert({}.to_owned(), serde_json::json!({key}));\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"created\", {morph}, {key}, Default::default(), values).await?;\n        Ok(record)",
                    create.join(", "),
                    if create_values.contains("raw.") { "        let raw = audit_values(&record);\n" } else { "" },
                    rust_string(&info.key)
                ),
                format!(
                    "        let mut record = record;\n        let {}before = audit_values(&record);\n{}{}        laravel::model::update!(record {{ {update_list} }}).await?;\n{update_sync}        let {}after = audit_values(&record);\n{}        let (old, new) = json_api::changes(before, after);\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"updated\", {morph}, {key}, old, new).await?;\n        Ok(record)",
                    if number_before.is_empty() { "" } else { "mut " },
                    override_code("before", &number_before),
                    was.concat() + &prepare.iter().map(|p| format!("{p}\n")).collect::<String>(),
                    if update_values.is_empty() { "" } else { "mut " },
                    override_code("after", &update_values)
                ),
                format!(
                    "        let {}old = audit_values(&record);\n{}        let old = json_api::values(old);\n        let id = {key};\n        record.delete().await?;\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"deleted\", {morph}, id, old, Default::default()).await",
                    if number_before.is_empty() { "" } else { "mut " },
                    override_code("old", &number_before)
                ),
            )
        }
    };
    let audit_use = if env.audits.get(&resource.model).is_some() { "use crate::http::json_api;\n" } else { "" };
    let mut extras = Vec::new();
    for (column, field, ty) in env.columns.get(&resource.model).into_iter().flatten() {
        if resource.fields.iter().any(|f| f.name == *column) || !matches!(ty.base(), Ty::Int(_) | Ty::Str | Ty::Timestamp) {
            continue;
        }
        extras.push(format!("({}.to_owned(), (&record.{field}).attribute())", rust_string(column)));
    }
    let (extra_use, extra) = if extras.is_empty() {
        (String::new(), "Default::default()".to_owned())
    } else {
        ("use crate::http::json_api::Attribute as _;\n        ".to_owned(), format!("serde_json::Map::from_iter([{}])", extras.join(", ")))
    };
    let (reactive_code, reactive_helpers) = super::form::emit::reactive(&form_lowering, resource, &data, &model)?;
    helpers.push_str(&reactive_helpers);
    let bulk_actions = if resource.bulk_delete { "filament::BulkAction::Delete" } else { "" };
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
    const PAGES: Pages = Pages {{ list: {list}, create: {create_page}, edit: {edit} }};{relations}

    fn form() -> Form {{
        {form_code}
    }}

    fn table() -> Table {{
        Table {{
            columns: vec![
{table_columns}
            ],
            per_page: 10,
            per_page_options: &[5, 10, 25, 50],
            record_actions: vec![{edit_action}],
            bulk_actions: vec![{bulk_actions}],
        }}
    }}

    fn key(record: &{model}) -> filament::RecordKey {{
        {key_code}
    }}

    async fn find(key: &str) -> laravel::Result<Option<{model}>> {{
{find_code}
    }}

    async fn records(query_spec: &TableQuery) -> laravel::Result<Records<{model}>> {{
        let mut query = {base_query};
{search_code}        let query = match &query_spec.sort {{
{sorts}
            _ => {default_order},
        }};
        let page = query.order_by({model}::{key_field}.asc()).paginate(query_spec.per_page).page(query_spec.page).await?;
        Ok(Records {{ total: page.total(), items: page.items().to_vec() }})
    }}

    fn cells(record: &{model}) -> Vec<String> {{
        vec![{cells}]
    }}

    async fn fill(record: &{model}) -> laravel::Result<{data}> {{
        {extra_use}Ok({data} {{ {fill}, extra: {extra} }})
    }}

    async fn validate(data: &{data}, operation: Operation, record: Option<&{model}>) -> laravel::Result<Vec<(String, String)>> {{
        let _ = record;
{form_line}        let mut errors = Vec::new();
{checks}
        Ok(errors)
    }}

    async fn create(data: &{data}, actor: &filament::Actor<'_>) -> laravel::Result<{model}> {{
{create_code}
    }}

    async fn save(record: {model}, data: &{data}, actor: &filament::Actor<'_>) -> laravel::Result<{model}> {{
{save_code}
    }}

    async fn delete(record: {model}, actor: &filament::Actor<'_>) -> laravel::Result<()> {{
{delete_code}
    }}

    async fn can(policy_user: &crate::models::User, ability: Ability) -> laravel::Result<bool> {{
        Ok(match ability {{
{abilities}
        }})
    }}

{updated}{reactive}{options}{before}{gates}}}

{helpers}",
        slug = rust_string(&resource.slug),
        key_code = key_code,
        relations = if resource.relations { "\n    const HAS_RELATIONS: bool = true;" } else { "" },
        extra_use = extra_use,
        extra = extra,
        find_code = find_code,
        key_field = key_field,
        model_fqcn = rust_string(&resource.model_fqcn),
        label = rust_string(&resource.label),
        plural = rust_string(&resource.plural),
        list = rust_string(&resource.pages[0]),
        create_page = rust_string(&resource.pages[1]),
        edit = rust_string(&resource.pages[2]),
        form_code = form_code,
        form_line = if resource.fields.iter().any(|f| f.unique) { "        let form = Self::form();\n" } else { "" },
        table_columns = columns.join("\n"),
        sorts = sorts.join("\n"),
        cells = cells.join(", "),
        fill = fill.join(", "),
        checks = checks.join("\n"),

        abilities = abilities.join("\n"),
        reactive = reactive_code,
        updated = if updated.is_empty() {
            String::new()
        } else {
            format!("\n    fn updated(data: &mut {data}, field: &str, old: Option<String>) {{\n        match field {{\n{}\n            _ => {{}}\n        }}\n    }}\n", updated.join("\n"))
        },
        options = if options.is_empty() {
            String::new()
        } else {
            format!("\n    async fn options(field: &str, search: Option<&str>, record: Option<&{model}>) -> laravel::Result<Vec<SelectOption>> {{\n        let _ = record;\n        match field {{\n{options}            _ => Ok(Vec::new()),\n        }}\n    }}\n")
        },
    );
    out.insert_str(audit_marker - 1, audit_use);
    Ok(Emitted { code: out.trim_end().to_owned() + "\n", rust, module: snake(&resource.model), icons })
}
