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
}

pub struct Audited {
    pub morph: String,
    pub columns: Vec<(String, String, Ty)>,
    pub hooked: Vec<String>,
    pub stored: BTreeMap<String, crate::probe::Stored>,
}

fn data_ty(resource: &Resource, field: &Field) -> (String, Ty) {
    match &field.kind {
        Kind::TextInput | Kind::NativeSelect { .. } => ("Option<String>".into(), Ty::Opt(Box::new(Ty::Str))),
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
        fields_ty.insert(field.name.clone(), data_ty(resource, field).1);
        column_ty(&field.name)?;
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
    imports.sort();
    let _ = writeln!(out, "use filament::{{{}}};\n", imports.join(", "));
    let audit_marker = out.len();
    let _ = writeln!(out, "#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]\npub struct {data} {{");
    for field in &resource.fields {
        let (ty, _) = data_ty(resource, field);
        if matches!(field.kind, Kind::Select { .. }) {
            let _ = writeln!(out, "    #[serde(default, deserialize_with = \"filament::wire::key\")]");
        }
        let _ = writeln!(out, "    pub {}: {ty},", ident(&field.name));
    }
    out.push_str("    #[serde(flatten, default)]\n    pub extra: serde_json::Map<String, serde_json::Value>,\n}\n\n");
    let defaults: Vec<String> = resource
        .fields
        .iter()
        .map(|f| match &f.default {
            Some(value) => format!("            {}: Some({}.to_owned()),", ident(&f.name), rust_string(value)),
            None => format!("            {}: Default::default(),", ident(&f.name)),
        })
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
    let fields: Vec<String> = resource
        .fields
        .iter()
        .map(|f| {
            let kind = match &f.kind {
                Kind::TextInput => "Kind::TextInput".to_owned(),
                Kind::RichEditor => "Kind::RichEditor".to_owned(),
                Kind::Select { searchable, .. } => format!("Kind::Select {{ searchable: {searchable} }}"),
                Kind::NativeSelect { options } => {
                    format!("Kind::NativeSelect {{ options: &[{}] }}", options.iter().map(|(k, v)| format!("({}, {})", rust_string(k), rust_string(v))).collect::<Vec<_>>().join(", "))
                }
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
            if let Some(placeholder) = &f.placeholder {
                let _ = write!(code, ".placeholder({})", rust_string(placeholder));
            }
            if let Some(helper) = &f.helper {
                let _ = write!(code, ".helper({})", rust_string(helper));
            }
            if let Some(mask) = &f.mask {
                let _ = write!(code, ".mask({})", rust_string(mask));
            }
            if let Some(suffix) = &f.suffix {
                let _ = write!(code, ".suffix({})", rust_string(suffix));
            }
            if let Some(operation) = f.disabled_on {
                let _ = write!(code, ".disabled_on(Operation::{operation})");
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
    let mut fill = Vec::new();
    let mut create = Vec::new();
    let mut update = Vec::new();
    let mut checks = Vec::new();
    for f in &resource.fields {
        let name = ident(&f.name);
        let ty = column_ty(&f.name)?;
        let (fill_code, save_code) = match (&f.kind, &ty) {
            (Kind::TextInput | Kind::NativeSelect { .. }, Ty::Str) => (format!("Some(record.{name}.clone())"), format!("data.{name}.clone().unwrap_or_default()")),
            (Kind::TextInput | Kind::NativeSelect { .. }, Ty::Opt(inner)) if **inner == Ty::Str => (format!("record.{name}.clone()"), format!("data.{name}.clone()")),
            (Kind::TextInput, Ty::Decimal) if f.required => (
                format!("Some(record.{name}.to_string())"),
                format!("data.{name}.as_deref().unwrap_or_default().trim().parse::<laravel::numeric::Decimal>().map_err(|_| laravel::abort(422))?"),
            ),
            (Kind::RichEditor, Ty::Opt(inner)) if **inner == Ty::Str => (format!("filament::RichText::from_html(record.{name}.as_deref().unwrap_or_default())"), format!("Some(data.{name}.to_html())")),
            (Kind::RichEditor, Ty::Str) => (format!("filament::RichText::from_html(&record.{name})"), format!("data.{name}.to_html()")),
            (Kind::Select { .. }, Ty::Opt(inner)) if matches!(**inner, Ty::Int("u64")) => (format!("record.{name}.map(filament::wire::Key::of)"), format!("data.{name}.map(|key| key.0)")),
            (Kind::FileUpload { .. }, Ty::Opt(inner)) if **inner == Ty::Str => (format!("filament::wire::Files::single(record.{name}.as_deref())"), format!("data.{name}.first()")),
            (kind, ty) => return Err(Gap::Untyped(format!("{kind:?} field {} over a {ty} column", f.name))),
        };
        fill.push(format!("{name}: {fill_code}"));
        if f.disabled_on != Some("Create") {
            create.push(format!("{name}: {save_code}"));
        }
        if f.disabled_on != Some("Edit") {
            update.push(format!("{name}: {save_code}"));
        }
        match &f.kind {
            Kind::TextInput | Kind::NativeSelect { .. } => checks.push(format!("        form.check({}, &data.{name}, operation, &mut errors);", rust_string(&f.name))),
            Kind::RichEditor => checks.push(format!("        form.check_rich({}, &data.{name}, &mut errors);", rust_string(&f.name))),
            _ if f.required => return Err(Gap::Unsupported(format!("required {:?} field {}", f.kind, f.name))),
            _ => {}
        }
        if f.unique {
            let ty = column_ty(&f.name)?;
            if !matches!(ty.base(), Ty::Str) {
                return Err(Gap::Untyped(format!("unique {} over a {ty} column", f.name)));
            }
            let key = ident(&info.key);
            let key_value = if matches!(info.key_ty(), Ty::Str) { format!("record.{key}.clone()") } else { format!("record.{key}") };
            checks.push(format!(
                "        if form.checks({field}, operation, &errors)\n            && let Some(value) = data.{name}.as_deref().filter(|value| !value.is_empty())\n        {{\n            let mut query = {model}::query().filter({model}::{name}.eq(value));\n            if let Some(record) = record {{\n                query = query.filter({model}::{key}.ne({key_value}));\n            }}\n            if query.exists().await? {{\n                form.reject_taken({field}, &mut errors);\n            }}\n        }}",
                field = rust_string(&f.name),
            ));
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
    let mut create_values = Vec::new();
    for f in &resource.fields {
        if f.disabled_on == Some("Create") {
            continue;
        }
        let name = ident(&f.name);
        let value = create.iter().find_map(|c| c.strip_prefix(&format!("{name}: "))).unwrap_or_default().to_owned();
        create_values.push(format!("({}, serde_json::json!({value}))", rust_string(&f.name)));
    }
    let mut update_values = Vec::new();
    for f in resource.fields.iter().filter(|f| f.disabled_on != Some("Edit")) {
        let name = ident(&f.name);
        let value = update.iter().find_map(|c| c.strip_prefix(&format!("{name}: "))).unwrap_or_default().to_owned();
        update_values.push(format!("({}, serde_json::json!({value}))", rust_string(&f.name)));
    }
    let (create_code, save_code, delete_code) = match env.audits.get(&resource.model) {
        None => (
            format!("        let _ = actor;\n        laravel::model::create!({model} {{ {} }}).await", create.join(", ")),
            format!("        let _ = actor;\n        let mut record = record;\n        laravel::model::update!(record {{ {} }}).await?;\n        Ok(record)", update.join(", ")),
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
                    "        let record = laravel::model::create!({model} {{ {} }}).await?;\n        let mut values = json_api::values(vec![{}]);\n{hooked}        values.insert({}.to_owned(), serde_json::json!({key}));\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"created\", {morph}, {key}, Default::default(), values).await?;\n        Ok(record)",
                    create.join(", "),
                    create_values.join(", "),
                    rust_string(&info.key)
                ),
                format!(
                    "        let mut record = record;\n        let before = audit_values(&record);\n        laravel::model::update!(record {{ {} }}).await?;\n        let mut after = audit_values(&record);\n        for (name, value) in [{}] {{\n            if let Some(slot) = after.iter_mut().find(|(column, _)| *column == name) {{\n                slot.1 = value;\n            }}\n        }}\n        let (old, new) = json_api::changes(before, after);\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"updated\", {morph}, {key}, old, new).await?;\n        Ok(record)",
                    update.join(", "),
                    update_values.join(", ")
                ),
                format!(
                    "        let old = json_api::values(audit_values(&record));\n        let id = {key};\n        record.delete().await?;\n        json_api::audit_as(actor.request, actor.url(), Some(actor.user), \"deleted\", {morph}, id, old, Default::default()).await"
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

    fn fill(record: &{model}) -> {data} {{
        {extra_use}{data} {{ {fill}, extra: {extra} }}
    }}

    async fn validate(data: &{data}, operation: Operation, record: Option<&{model}>) -> laravel::Result<Vec<(String, String)>> {{
        let _ = record;
        let form = Self::form();
        let mut errors = Vec::new();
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

{updated}{options}{before}{gates}}}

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
        columns = resource.columns,
        fields = fields.join("\n"),
        table_columns = columns.join("\n"),
        sorts = sorts.join("\n"),
        cells = cells.join(", "),
        fill = fill.join(", "),
        checks = checks.join("\n"),

        abilities = abilities.join("\n"),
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
