use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::super::super::ast::{Body, Closure, Expr, Stmt};
use super::super::super::lower::{Ctx, Gap, ParamInfo, V, indent};
use super::super::super::schema::Schema;
use super::super::super::lower::Signature;
use super::super::super::ty::Ty;
use super::super::hook::Filament;
use super::super::resource::Resource;
use super::{Dynamic, Field, Kind, Layout, Literal, Section};
use crate::naming::{ident, rust_string};

pub struct Lowering<'a> {
    pub schema: &'a Schema,
    pub signatures: &'a BTreeMap<String, Signature>,
    pub fields: &'a BTreeMap<String, Ty>,
}

pub fn data_ty(field: &Field, column: Option<&Ty>) -> (String, Ty) {
    let text = || ("Option<String>".to_owned(), Ty::Opt(Box::new(Ty::Str)));
    match &field.kind {
        Kind::TextInput if field.numeric.is_some() || column.is_some_and(|t| matches!(t.base(), Ty::Decimal | Ty::Float | Ty::Int(_))) => ("filament::Number".into(), Ty::Other("filament::Number".into())),
        Kind::TextInput | Kind::NativeSelect { .. } | Kind::Textarea { .. } | Kind::MarkdownEditor | Kind::DatePicker => text(),
        Kind::Toggle => ("bool".into(), Ty::Bool),
        Kind::TagsInput { .. } => ("Vec<String>".into(), Ty::List(Box::new(Ty::Str))),
        Kind::RichEditor => ("filament::RichText".into(), Ty::Other("filament::RichText".into())),
        Kind::Select { multiple: true, .. } => ("Vec<String>".into(), Ty::List(Box::new(Ty::Str))),
        Kind::Select { .. } => ("Option<filament::wire::Key>".into(), Ty::Other("filament::wire::Key".into())),
        Kind::FileUpload { .. } => ("filament::wire::Files".into(), Ty::Other("filament::wire::Files".into())),
    }
}

pub fn default_value(field: &Field) -> String {
    match (&field.default, &field.kind) {
        (Some(Literal::Str(value)), _) => format!("Some({}.to_owned())", rust_string(value)),
        (Some(Literal::Bool(value)), _) => value.to_string(),
        _ => "Default::default()".into(),
    }
}

fn number_literal(value: f64) -> String {
    if value.fract() == 0.0 { format!("{value:.1}") } else { value.to_string() }
}

fn field_code(field: &Field) -> String {
    let options = |options: &[(String, String)]| options.iter().map(|(k, v)| format!("({}, {})", rust_string(k), rust_string(v))).collect::<Vec<_>>().join(", ");
    let kind = match &field.kind {
        Kind::TextInput => "Kind::TextInput".to_owned(),
        Kind::Textarea { rows } => format!("Kind::Textarea {{ rows: {} }}", rows.map_or("None".into(), |r| format!("Some({r})"))),
        Kind::RichEditor => "Kind::RichEditor".to_owned(),
        Kind::MarkdownEditor => "Kind::MarkdownEditor { toolbar: false }".to_owned(),
        Kind::Toggle => "Kind::Toggle".to_owned(),
        Kind::DatePicker => "Kind::DatePicker { time: false }".to_owned(),
        Kind::TagsInput { separator, item_email } => format!("Kind::TagsInput {{ separator: {}, item_email: {item_email} }}", separator.as_ref().map_or("None".into(), |s| format!("Some({})", rust_string(s)))),
        Kind::Select { searchable, multiple, .. } => format!("Kind::Select {{ searchable: {searchable}, multiple: {multiple} }}"),
        Kind::NativeSelect { options: list } => format!("Kind::NativeSelect {{ options: &[{}] }}", options(list)),
        Kind::FileUpload { accepted } => format!("Kind::FileUpload {{ accepted: &[{}] }}", accepted.iter().map(|a| rust_string(a)).collect::<Vec<_>>().join(", ")),
    };
    let mut code = format!("Field::new({}, {}, {kind})", rust_string(&field.name), rust_string(&field.label));
    if field.required {
        code.push_str(".required()");
    }
    if let Some(max) = field.max_length {
        let _ = write!(code, ".max_length({max})");
    }
    match field.live {
        ".live" => code.push_str(".live(Live::Live)"),
        ".live.blur" => code.push_str(".live(Live::OnBlur)"),
        _ => {}
    }
    match field.numeric {
        Some(true) => code.push_str(".integer()"),
        Some(false) => code.push_str(".numeric()"),
        None => {}
    }
    if let Some(min) = field.min {
        let _ = write!(code, ".min({})", number_literal(min));
    }
    if let Some(max) = field.max {
        let _ = write!(code, ".max({})", number_literal(max));
    }
    if field.span_full {
        code.push_str(".span_full()");
    }
    for (method, value) in [("placeholder", &field.placeholder), ("helper", &field.helper), ("hint", &field.hint), ("mask", &field.mask), ("suffix", &field.suffix)] {
        if let Some(value) = value {
            let _ = write!(code, ".{method}({})", rust_string(value));
        }
    }
    if let Some(operation) = field.disabled_on {
        let _ = write!(code, ".disabled_on(Operation::{operation})");
    }
    if let Some(operation) = field.hidden_on {
        let _ = write!(code, ".hidden_on(Operation::{operation})");
    }
    code
}

fn nodes(layout: &[Layout], fields: &[Field], depth: usize, number_columns: &[String]) -> Vec<String> {
    let pad = "    ".repeat(depth);
    layout
        .iter()
        .map(|node| match node {
            Layout::Field(name) => {
                let field = fields.iter().find(|f| f.name == *name).expect("parsed field");
                let mut code = field_code(field);
                if field.numeric.is_none() && number_columns.contains(name) {
                    code.push_str(".number_column()");
                }
                format!("{pad}{code}.into(),")
            }
            Layout::Section(section) => format!("{pad}{}.into(),", section_code(section, fields, depth, number_columns)),
        })
        .collect()
}

fn section_code(section: &Section, fields: &[Field], depth: usize, number_columns: &[String]) -> String {
    let mut code = match &section.heading {
        Some(heading) => format!("Section::new({})", rust_string(heading)),
        None => "Section::untitled()".to_owned(),
    };
    if let Some(description) = &section.description {
        let _ = write!(code, ".description({})", rust_string(description));
    }
    let c = section.columns;
    if c != super::Columns::default() {
        let slot = |v: Option<u8>| v.map_or("None".into(), |n| format!("Some({n})"));
        let _ = write!(code, ".columns(filament::Columns {{ sm: {}, md: {}, lg: {} }})", slot(c.sm), slot(c.md), slot(c.lg));
    }
    if section.span_full {
        code.push_str(".span_full()");
    }
    if section.collapsible {
        code.push_str(".collapsible()");
    }
    let pad = "    ".repeat(depth);
    let _ = write!(code, ".children(vec![\n{}\n{pad}])", nodes(&section.children, fields, depth + 1, number_columns).join("\n"));
    code
}

pub fn form(resource: &Resource, number_columns: &[String]) -> String {
    format!("Form {{\n            columns: {},\n            nodes: vec![\n{}\n            ],\n        }}", resource.columns, nodes(&resource.layout, &resource.fields, 4, number_columns).join("\n"))
}

pub fn uses_sections(resource: &Resource) -> bool {
    resource.layout.iter().any(|l| matches!(l, Layout::Section(_)))
}

pub struct Persist {
    pub fill: String,
    pub save: String,
    pub audit: Option<String>,
    pub before: Option<String>,
    pub relation: Option<String>,
}

pub fn persist(field: &Field, ty: Option<&Ty>, record_field: &str) -> Result<Persist, Gap> {
    let name = ident(&field.name);
    let rec = record_field;
    let untyped = || Gap::Untyped(format!("{:?} field {} over a {} column", field.kind, field.name, ty.map(ToString::to_string).unwrap_or_else(|| "missing".into())));
    let simple = |fill: String, save: String| Ok(Persist { fill, save, audit: None, before: None, relation: None });
    let Some(ty) = ty else {
        return match &field.kind {
            Kind::Select { multiple: true, .. } => Ok(Persist {
                fill: format!("record.{rec}().get().await?.iter().map(|item| item.id.to_string()).collect()"),
                save: String::new(),
                audit: None,
                before: None,
                relation: Some(format!("record.{rec}().sync(data.{name}.iter().filter_map(|key| key.parse::<u64>().ok()).collect::<Vec<u64>>()).await?;")),
            }),
            _ => Err(untyped()),
        };
    };
    let number = |save: String| Ok(Persist { fill: String::new(), save, audit: Some(if field.numeric.is_some() { format!("data.{name}.cast()") } else { format!("data.{name}.value()") }), before: None, relation: None });
    match (&field.kind, ty) {
        (Kind::TextInput | Kind::NativeSelect { .. } | Kind::Textarea { .. } | Kind::MarkdownEditor, Ty::Str) => simple(format!("Some(record.{rec}.clone())"), format!("data.{name}.clone().unwrap_or_default()")),
        (Kind::TextInput | Kind::NativeSelect { .. } | Kind::Textarea { .. } | Kind::MarkdownEditor, Ty::Opt(inner)) if **inner == Ty::Str => simple(format!("record.{rec}.clone()"), format!("data.{name}.clone()")),
        (Kind::NativeSelect { .. }, Ty::Enum(e)) => simple(
            format!("Some(record.{rec}.value().to_owned())"),
            format!("crate::enums::{e}::try_from_value(data.{name}.as_deref().unwrap_or_default()).ok_or_else(|| laravel::abort(422))?"),
        ),
        (Kind::TextInput, Ty::Decimal) => number(format!("data.{name}.parse::<laravel::numeric::Decimal>().ok_or_else(|| laravel::abort(422))?")).map(|p| with_fill(p, format!("filament::Number::of_decimal(&record.{rec})"))),
        (Kind::TextInput, Ty::Opt(inner)) if **inner == Ty::Float => number(format!("data.{name}.parse::<f64>()")).map(|p| with_fill(p, format!("record.{rec}.map(filament::Number::of_f64).unwrap_or_default()"))),
        (Kind::TextInput, Ty::Float) => number(format!("data.{name}.parse::<f64>().ok_or_else(|| laravel::abort(422))?")).map(|p| with_fill(p, format!("filament::Number::of_f64(record.{rec})"))),
        (Kind::TextInput, Ty::Opt(inner)) if matches!(**inner, Ty::Int(_)) => {
            let Ty::Int(int) = **inner else { unreachable!() };
            number(format!("data.{name}.parse::<{int}>()")).map(|p| with_fill(p, format!("record.{rec}.map(filament::Number::of).unwrap_or_default()")))
        }
        (Kind::TextInput, Ty::Int(int)) => {
            number(format!("data.{name}.parse::<{int}>().ok_or_else(|| laravel::abort(422))?")).map(|p| with_fill(p, format!("filament::Number::of(record.{rec})")))
        }
        (Kind::Toggle, Ty::Bool) => Ok(Persist { fill: format!("record.{rec}"), save: format!("data.{name}"), audit: Some(format!("serde_json::Value::Bool(data.{name})")), before: None, relation: None }),
        (Kind::DatePicker, Ty::Opt(inner)) if **inner == Ty::Timestamp => simple(format!("record.{rec}.as_ref().map(|value| filament::date_state(value, false))"), format!("filament::date_value(&data.{name})")),
        (Kind::TagsInput { separator: None, .. }, Ty::Opt(inner)) if **inner == Ty::Json => simple(
            format!("record.{rec}.as_ref().and_then(|value| value.as_array()).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()).unwrap_or_default()"),
            format!("Some(serde_json::json!(data.{name}))"),
        ),
        (Kind::TagsInput { separator: Some(separator), .. }, Ty::Str) => simple(
            format!("record.{rec}.split({}).filter(|item| !item.is_empty()).map(str::to_owned).collect()", rust_string(separator)),
            format!("data.{name}.join({})", rust_string(separator)),
        ),
        (Kind::RichEditor, Ty::Opt(inner)) if **inner == Ty::Str => simple(format!("filament::RichText::from_html(record.{rec}.as_deref().unwrap_or_default())"), format!("Some(data.{name}.to_html())")),
        (Kind::RichEditor, Ty::Str) => simple(format!("filament::RichText::from_html(&record.{rec})"), format!("data.{name}.to_html()")),
        (Kind::Select { multiple: false, .. }, Ty::Opt(inner)) if matches!(**inner, Ty::Int("u64")) => simple(format!("record.{rec}.map(filament::wire::Key::of)"), format!("data.{name}.map(|key| key.0)")),
        (Kind::FileUpload { .. }, Ty::Opt(inner)) if **inner == Ty::Str => simple(format!("filament::wire::Files::single(record.{rec}.as_deref())"), format!("data.{name}.first()")),
        _ => Err(untyped()),
    }
}

fn with_fill(persist: Persist, fill: String) -> Persist {
    Persist { before: Some(format!("{fill}.value()")), fill, ..persist }
}

fn body(closure: &Closure) -> Vec<Stmt> {
    match &closure.body {
        Body::Block(stmts) => stmts.clone(),
        Body::Expr(e) => vec![Stmt::Return(Some((**e).clone()))],
    }
}

pub fn lower(lowering: &Lowering, model: &str, closure: &Closure, binds: Vec<(String, V)>, ret: Ty) -> Result<String, Gap> {
    let info = lowering.schema.model(model).cloned().unwrap_or_default();
    let hook = Filament { fields: lowering.fields, panel: None, gate: None };
    let stmts = body(closure);
    let mut ctx = Ctx::new(lowering.schema, &info, lowering.signatures, true, Vec::<ParamInfo>::new(), Some(ret), &stmts);
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let mut lines = ctx.scoped(binds, |ctx| ctx.body(&stmts))?;
    if ctx.ambient || ctx.ambient_request || ctx.ambient_session {
        return Err(Gap::Unsupported("a form closure that reads the request, session or signed-in user".into()));
    }
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    let text = lines.join("\n");
    let used: Vec<String> = ctx.uses.iter().filter(|u| u.ends_with(" as _") || u.rsplit("::").next().is_some_and(|n| text.match_indices(n).any(|(at, _)| !text[..at].ends_with("::")))).map(|u| format!("use {u};")).collect();
    Ok(used.into_iter().chain(lines).collect::<Vec<_>>().join("\n"))
}

fn binds(closure: &Closure, field: &Field, model: &str, record: &str) -> Result<Vec<(String, V)>, Gap> {
    let mut out = Vec::new();
    for param in &closure.params {
        let ty = param.ty.as_deref().map(|t| t.trim_start_matches('?'));
        match (param.name.as_str(), ty) {
            (_, Some("Get" | "FormGet")) | ("get", None) => {}
            ("record", _) | (_, Some(_)) if ty.is_none_or(|t| t == model) => out.push((param.name.clone(), V::place(record, Ty::Opt(Box::new(Ty::Model(model.to_owned())))))),
            ("operation", None | Some("string")) => out.push((param.name.clone(), V::place("operation_name", Ty::StrRef))),
            ("state", None) => out.push((param.name.clone(), V::place(format!("data.{}", ident(&field.name)), Ty::Infer))),
            (name, ty) => return Err(Gap::Unsupported(format!("a form closure parameter ${name} of type {ty:?}"))),
        }
    }
    Ok(out)
}

pub fn reactive(lowering: &Lowering, resource: &Resource, data: &str, model_path: &str) -> Result<(String, String), Gap> {
    let mut arms = Vec::new();
    let mut helpers = String::new();
    for field in &resource.fields {
        if field.dynamic.is_empty() {
            continue;
        }
        let mut steps = Vec::new();
        for (which, closure) in &field.dynamic {
            let (suffix, ret, apply) = match which {
                Dynamic::Visible => ("visible", Ty::Bool, "field.hidden = !{call};"),
                Dynamic::Hidden => ("hidden", Ty::Bool, "field.hidden = {call};"),
                Dynamic::Disabled => ("disabled", Ty::Bool, "field.disabled = {call};"),
                Dynamic::Required => ("required", Ty::Bool, "field.required = {call};"),
                Dynamic::MaxValue => ("max", Ty::Opt(Box::new(Ty::Float)), "field.max = {call};"),
                Dynamic::MinValue => ("min", Ty::Opt(Box::new(Ty::Float)), "field.min = {call};"),
                Dynamic::Suffix => ("suffix", Ty::Opt(Box::new(Ty::Str)), "field.suffix = {call}.map(std::borrow::Cow::Owned);"),
            };
            let code = lower(lowering, &resource.model, closure, binds(closure, field, &resource.model, "record")?, ret.clone())?;
            let name = format!("{}_{suffix}", ident(&field.name));
            let rust_ret = match &ret {
                Ty::Bool => "bool",
                Ty::Opt(inner) if **inner == Ty::Float => "Option<f64>",
                _ => "Option<String>",
            };
            let operation = if code.contains("operation_name") { "    let operation_name = match operation {\n        Operation::Create => \"create\",\n        Operation::Edit => \"edit\",\n    };\n" } else { "" };
            let _ = writeln!(
                helpers,
                "async fn {name}({}: &{data}, {}: Operation, {}: Option<&{model_path}>) -> laravel::Result<{rust_ret}> {{\n{operation}{}\n}}\n",
                if code.contains("data.") { "data" } else { "_data" },
                if operation.is_empty() { "_operation" } else { "operation" },
                if code.contains("record") { "record" } else { "_record" },
                indent(&code, 1)
            );
            steps.push(apply.replace("{call}", &format!("{name}(data, operation, record).await?")));
        }
        arms.push(format!("            {} => {{\n                {}\n            }}", rust_string(&field.name), steps.join("\n                ")));
    }
    if arms.is_empty() {
        return Ok((String::new(), helpers));
    }
    Ok((
        format!(
            "\n    async fn reactive(field: &mut Field, data: &{data}, operation: Operation, record: Option<&{model_path}>) -> laravel::Result<()> {{\n        match field.name {{\n{}\n            _ => {{}}\n        }}\n        Ok(())\n    }}\n",
            arms.join("\n")
        ),
        helpers,
    ))
}

pub fn modified_query(lowering: &Lowering, resource: &Resource, field: &Field, related: &str, related_path: &str) -> Result<String, Gap> {
    let base = format!("{related_path}::query()");
    let Some(closure) = &field.modify_query else { return Ok(base) };
    let [param] = closure.params.as_slice() else { return Err(Gap::Unsupported(format!("modifyQueryUsing on {} with other parameters", field.name))) };
    let stmts = body(closure);
    let [Stmt::Return(Some(expr))] = stmts.as_slice() else { return Err(Gap::Unsupported(format!("modifyQueryUsing on {} with statements", field.name))) };
    let mut calls = Vec::new();
    let mut at = expr;
    while let Expr::Method(recv, name, args) = at {
        calls.push((name.clone(), args.clone()));
        at = recv;
    }
    if !matches!(at, Expr::Var(v) if *v == param.name) {
        return Err(Gap::Unsupported(format!("modifyQueryUsing on {} that does not chain on the query", field.name)));
    }
    calls.reverse();
    let calls: Vec<_> = calls.into_iter().filter(|(name, _)| name != "with").collect();
    if calls.is_empty() {
        return Ok(base);
    }
    let mut query = Expr::Static(related.to_owned(), "query".into(), Vec::new());
    for (name, args) in calls {
        query = Expr::Method(Box::new(query), name, args);
    }
    let synthetic = Closure { params: Vec::new(), body: Body::Expr(Box::new(query)) };
    let code = lower(lowering, &resource.model, &synthetic, Vec::new(), Ty::Infer)?;
    let line = code.lines().last().unwrap_or_default().trim();
    let line = line.strip_prefix("Ok(").and_then(|l| l.strip_suffix(')')).unwrap_or(line);
    if code.lines().count() != 1 {
        return Err(Gap::Unsupported(format!("modifyQueryUsing on {} that needs statements", field.name)));
    }
    Ok(line.to_owned())
}

pub fn label_using(lowering: &Lowering, field: &Field, related: &str, related_path: &str) -> Result<Option<(String, String)>, Gap> {
    let Some(closure) = &field.label_using else { return Ok(None) };
    let mut binds = Vec::new();
    for param in &closure.params {
        match param.ty.as_deref().map(|t| t.trim_start_matches('?')) {
            None => binds.push((param.name.clone(), V::place("record", Ty::Model(related.to_owned())))),
            Some(t) if super::super::chain::short(t) == related => binds.push((param.name.clone(), V::place("record", Ty::Model(related.to_owned())))),
            other => return Err(Gap::Unsupported(format!("getOptionLabelFromRecordUsing parameter of type {other:?}"))),
        }
    }
    let code = lower(lowering, related, closure, binds, Ty::Str)?;
    let name = format!("{}_label", ident(&field.name));
    Ok(Some((name.clone(), format!("async fn {name}(record: &{related_path}) -> laravel::Result<String> {{\n{}\n}}\n", indent(&code, 1)))))
}
