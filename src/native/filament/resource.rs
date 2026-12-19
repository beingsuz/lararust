use std::path::Path;

use super::super::ast::{self, Body, Class, Closure, Expr, Stmt};
use super::super::lower::Gap;
use super::chain::{self, Chain, chain, flag, int, items, no_args, string};
use crate::naming::snake;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    TextInput,
    RichEditor,
    Select { relationship: (String, String), searchable: bool },
    FileUpload { accepted: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub required: bool,
    pub max_length: Option<i64>,
    pub live: &'static str,
    pub span_full: bool,
    pub after: Option<Closure>,
    pub disable_when: Option<Closure>,
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub sortable: bool,
    pub searchable: bool,
}

#[derive(Debug)]
pub struct Resource {
    pub class: String,
    pub model: String,
    pub model_fqcn: String,
    pub slug: String,
    pub label: String,
    pub plural: String,
    pub pages: [String; 3],
    pub columns: u8,
    pub fields: Vec<Field>,
    pub table: Vec<Column>,
    pub default_sort: Option<String>,
    pub edit_action: bool,
    pub before_delete: Option<Closure>,
    pub notes: Vec<String>,
}

pub fn label_of(name: &str) -> String {
    chain::ucfirst(&name.replace(['_', '-'], " "))
}

pub fn plural(word: &str) -> String {
    if let Some(stem) = word.strip_suffix('y').filter(|s| !s.ends_with(['a', 'e', 'i', 'o', 'u'])) {
        format!("{stem}ies")
    } else if word.ends_with('s') || word.ends_with("sh") || word.ends_with("ch") || word.ends_with('x') {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

pub fn model_label(model: &str) -> String {
    snake(model).replace('_', " ")
}

fn field(expr: &Expr) -> Result<Field, Gap> {
    let Chain { class, args, calls } = chain(expr).ok_or_else(|| Gap::Untyped("a form component that is not a make() chain".into()))?;
    let name = string(args.first())?;
    let mut field = Field {
        label: label_of(&name),
        name,
        kind: match class.as_str() {
            "TextInput" => Kind::TextInput,
            "RichEditor" => Kind::RichEditor,
            "Select" => Kind::Select { relationship: (String::new(), String::new()), searchable: false },
            "FileUpload" => Kind::FileUpload { accepted: Vec::new() },
            other => return Err(Gap::Unsupported(format!("form component {other}"))),
        },
        required: false,
        max_length: None,
        live: "",
        span_full: false,
        after: None,
        disable_when: None,
    };
    for (method, args) in calls {
        match (method, &mut field.kind) {
            ("required", _) => {
                no_args(method, args)?;
                field.required = true;
            }
            ("label", _) => field.label = string(args.first())?,
            ("maxLength", _) => field.max_length = Some(int(args.first())?),
            ("live", _) => field.live = if flag(args, "onBlur")? { ".live.blur" } else { ".live" },
            ("columnSpanFull", _) => field.span_full = true,
            ("nullable", _) => no_args(method, args)?,
            ("afterStateUpdated", _) => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => field.after = Some(c.clone()),
                _ => return Err(Gap::Untyped("afterStateUpdated with a non-closure".into())),
            },
            ("relationship", Kind::Select { relationship, .. }) => *relationship = (string(args.first())?, string(args.get(1))?),
            ("searchable", Kind::Select { searchable, .. }) => {
                no_args(method, args)?;
                *searchable = true;
            }
            ("preload", Kind::Select { .. }) => no_args(method, args)?,
            ("disableOptionWhen", Kind::Select { .. }) => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => field.disable_when = Some(c.clone()),
                _ => return Err(Gap::Untyped("disableOptionWhen with a non-closure".into())),
            },
            ("acceptedFileTypes", Kind::FileUpload { accepted }) => {
                for item in items(args.first())? {
                    let Expr::Str(s) = item else { return Err(Gap::Untyped("a computed accepted file type".into())) };
                    accepted.push(s.clone());
                }
            }
            ("visibility" | "disk", Kind::FileUpload { .. }) => {
                string(args.first())?;
            }
            (other, _) => return Err(Gap::Unsupported(format!("{class}::{other}()"))),
        }
    }
    if matches!(&field.kind, Kind::Select { relationship, .. } if relationship.0.is_empty()) {
        return Err(Gap::Unsupported(format!("Select {} without a relationship", field.name)));
    }
    Ok(field)
}

fn column(expr: &Expr) -> Result<Column, Gap> {
    let Chain { class, args, calls } = chain(expr).ok_or_else(|| Gap::Untyped("a table column that is not a make() chain".into()))?;
    if class != "TextColumn" {
        return Err(Gap::Unsupported(format!("table column {class}")));
    }
    let name = string(args.first())?;
    let mut column = Column { label: label_of(&name), name, sortable: false, searchable: false };
    for (method, args) in calls {
        match method {
            "sortable" => {
                no_args(method, args)?;
                column.sortable = true;
            }
            "searchable" => {
                no_args(method, args)?;
                column.searchable = true;
            }
            "label" => column.label = string(args.first())?,
            other => return Err(Gap::Unsupported(format!("TextColumn::{other}()"))),
        }
    }
    Ok(column)
}

fn table(resource: &mut Resource, expr: &Expr) -> Result<(), Gap> {
    let mut calls = Vec::new();
    let mut at = expr;
    while let Expr::Method(recv, name, args) = at {
        calls.push((name.as_str(), args.as_slice()));
        at = recv;
    }
    calls.reverse();
    for (method, args) in calls {
        match method {
            "columns" => resource.table = items(args.first())?.into_iter().map(column).collect::<Result<_, _>>()?,
            "filters" if items(args.first())?.is_empty() => {}
            "recordActions" => {
                for action in items(args.first())? {
                    match chain(action) {
                        Some(c) if c.class == "EditAction" && c.calls.is_empty() => resource.edit_action = true,
                        _ => return Err(Gap::Unsupported("a record action other than a plain EditAction".into())),
                    }
                }
            }
            "toolbarActions" => {
                if !items(args.first())?.is_empty() {
                    resource.notes.push("bulk toolbar actions (BulkActionGroup / DeleteBulkAction) are not rendered natively: no row selection or bulk delete".into());
                }
            }
            "defaultSort" => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => resource.default_sort = Some(sort_closure(c)?),
                Some(Expr::Str(s)) => resource.default_sort = Some(s.clone()),
                _ => return Err(Gap::Untyped("a computed default sort".into())),
            },
            "reorderable" => resource.notes.push("drag-and-drop reordering (reorderable) is not available natively".into()),
            other => return Err(Gap::Unsupported(format!("Table::{other}()"))),
        }
    }
    Ok(())
}

fn sort_closure(closure: &Closure) -> Result<String, Gap> {
    let body = match &closure.body {
        Body::Block(stmts) => match stmts.as_slice() {
            [Stmt::Return(Some(e))] => e,
            _ => return Err(Gap::Unsupported("a default sort closure with statements".into())),
        },
        Body::Expr(e) => e,
    };
    match body {
        Expr::Method(recv, name, args) if name == "orderBy" && matches!(&**recv, Expr::Var(_)) => {
            let column = string(args.first())?;
            let direction = match args.get(1) {
                None => "asc".to_owned(),
                Some(arg) => string(Some(arg))?,
            };
            Ok(format!("{column}:{direction}"))
        }
        _ => Err(Gap::Unsupported("a default sort closure other than orderBy(column, direction)".into())),
    }
}

fn page_class(dir: &Path, resource: &Class, key: &str) -> Result<(String, Class), Gap> {
    let pages = chain::returned(resource, "getPages").ok_or_else(|| Gap::Unsupported("getPages() is not a literal array".into()))?;
    let Expr::Array(entries) = pages else { return Err(Gap::Untyped("getPages()".into())) };
    let (_, route) = entries.iter().find(|(k, _)| matches!(k, Some(Expr::Str(s)) if s == key)).ok_or_else(|| Gap::Unsupported(format!("no {key} page")))?;
    let Expr::Static(class, method, _) = route else { return Err(Gap::Untyped(format!("{key} page route"))) };
    if method != "route" {
        return Err(Gap::Untyped(format!("{key} page route")));
    }
    let fqcn = chain::fqcn(resource, chain::short(class));
    let short = chain::short(class);
    let path = dir.join(format!("{}/Pages/{short}.php", resource.name));
    let source = std::fs::read_to_string(&path).map_err(|_| Gap::Unbound(format!("page class {fqcn}")))?;
    let parsed = ast::parse_class(&source).ok_or_else(|| Gap::Untyped(format!("page class {fqcn}")))?;
    Ok((fqcn, parsed))
}

fn header_actions(page: &Class) -> Result<Vec<Chain<'_>>, Gap> {
    match chain::returned(page, "getHeaderActions") {
        None => Ok(Vec::new()),
        Some(Expr::Array(items)) => items.iter().map(|(_, e)| chain(e).ok_or_else(|| Gap::Untyped("a header action".into()))).collect(),
        Some(_) => Err(Gap::Untyped("getHeaderActions()".into())),
    }
}

pub fn parse(dir: &Path, class: &Class) -> Result<Resource, Gap> {
    let model = chain::prop_class(class, "model").ok_or_else(|| Gap::Untyped("$model".into()))?;
    let label = model_label(&model);
    let mut resource = Resource {
        class: class.name.clone(),
        model_fqcn: chain::fqcn(class, &model),
        slug: chain::prop_str(class, "slug").unwrap_or_else(|| plural(&snake(&model).replace('_', "-"))),
        plural: plural(&label),
        label,
        model,
        pages: Default::default(),
        columns: 1,
        fields: Vec::new(),
        table: Vec::new(),
        default_sort: None,
        edit_action: false,
        before_delete: None,
        notes: Vec::new(),
    };
    for method in &class.methods {
        match method.name.as_str() {
            "form" | "table" | "getPages" | "getRelations" => {}
            other => return Err(Gap::Unsupported(format!("{}::{other}()", class.name))),
        }
    }
    let form = chain::returned(class, "form").ok_or_else(|| Gap::Unsupported("form() is not a single return".into()))?;
    let mut at = form;
    loop {
        match at {
            Expr::Method(recv, name, args) if name == "columns" => {
                resource.columns = u8::try_from(int(args.first())?).map_err(|_| Gap::Untyped("form columns".into()))?;
                at = recv;
            }
            Expr::Method(recv, name, args) if name == "components" || name == "schema" => {
                resource.fields = items(args.first())?.into_iter().map(field).collect::<Result<_, _>>()?;
                at = recv;
            }
            Expr::Var(_) => break,
            _ => return Err(Gap::Unsupported("a form() schema other than components()->columns()".into())),
        }
    }
    let table_expr = chain::returned(class, "table").ok_or_else(|| Gap::Unsupported("table() is not a single return".into()))?;
    table(&mut resource, table_expr)?;
    if let Some(Expr::Array(relations)) = chain::returned(class, "getRelations")
        && !relations.is_empty()
    {
        resource.notes.push(format!("{} relation manager(s) on the edit page are not rendered natively", relations.len()));
    }
    for (index, key) in ["index", "create", "edit"].iter().enumerate() {
        let (fqcn, page) = page_class(dir, class, key)?;
        for method in &page.methods {
            if method.name != "getHeaderActions" {
                return Err(Gap::Unsupported(format!("{}::{}()", page.name, method.name)));
            }
        }
        for action in header_actions(&page)? {
            match (index, action.class.as_str()) {
                (0, "CreateAction") if action.calls.is_empty() => {}
                (2, "DeleteAction") => {
                    for (name, args) in &action.calls {
                        match (*name, args.first().map(|a| &a.value)) {
                            ("before", Some(Expr::Closure(c))) => resource.before_delete = Some(c.clone()),
                            (other, _) => return Err(Gap::Unsupported(format!("DeleteAction::{other}()"))),
                        }
                    }
                }
                (_, other) => return Err(Gap::Unsupported(format!("header action {other} on {}", page.name))),
            }
        }
        resource.pages[index] = fqcn;
    }
    Ok(resource)
}
