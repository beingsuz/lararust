use std::path::Path;

use super::super::ast::{self, Body, Class, Closure, Expr, Stmt};
use super::super::lower::Gap;
use super::chain::{self, Chain, chain, int, items, no_args, string};
use crate::naming::snake;

pub use super::form::{Field, Kind};

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub sortable: bool,
    pub searchable: bool,
    pub format: Option<Closure>,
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
    pub layout: Vec<super::form::Layout>,
    pub table: Vec<Column>,
    pub default_sort: Option<String>,
    pub edit_action: bool,
    pub bulk_delete: bool,
    pub before_delete: Option<Closure>,
    pub before_bulk_delete: Option<Closure>,
    pub after_delete: Option<Closure>,
    pub header_hidden: Option<Expr>,
    pub relations: bool,
    pub meta: super::meta::Meta,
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

fn column(expr: &Expr) -> Result<Column, Gap> {
    let Chain { class, args, calls } = chain(expr).ok_or_else(|| Gap::Untyped("a table column that is not a make() chain".into()))?;
    if class != "TextColumn" {
        return Err(Gap::Unsupported(format!("table column {class}")));
    }
    let name = string(args.first())?;
    let mut column = Column { label: label_of(&name), name, sortable: false, searchable: false, format: None };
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
            "formatStateUsing" => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => column.format = Some(c.clone()),
                _ => return Err(Gap::Untyped("formatStateUsing with a non-closure".into())),
            },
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
            "toolbarActions" | "bulkActions" => {
                for action in items(args.first())? {
                    let Some(c) = chain(action) else { return Err(Gap::Untyped("a toolbar action".into())) };
                    let actions = match c.class.as_str() {
                        "BulkActionGroup" if c.calls.is_empty() => items(c.args.first())?,
                        _ => vec![action],
                    };
                    for action in actions {
                        match chain(action) {
                            Some(c) if c.class == "DeleteBulkAction" => {
                                resource.bulk_delete = true;
                                for (name, args) in &c.calls {
                                    match (*name, args.first().map(|a| &a.value)) {
                                        ("before", Some(Expr::Closure(closure))) => resource.before_bulk_delete = Some(closure.clone()),
                                        (other, _) => return Err(Gap::Unsupported(format!("DeleteBulkAction::{other}()"))),
                                    }
                                }
                            }
                            Some(c) => return Err(Gap::Unsupported(format!("toolbar action {}", c.class))),
                            None => return Err(Gap::Untyped("a toolbar action".into())),
                        }
                    }
                }
            }
            "defaultSort" => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => resource.default_sort = Some(sort_closure(c)?),
                Some(Expr::Str(s)) => resource.default_sort = Some(match args.get(1) {
                    None => s.clone(),
                    Some(direction) => format!("{s}:{}", string(Some(direction))?.to_lowercase()),
                }),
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

fn header_actions(page: &Class) -> Result<(Vec<Chain<'_>>, Option<Expr>), Gap> {
    let Some(method) = page.methods.iter().find(|m| m.name == "getHeaderActions") else { return Ok((Vec::new(), None)) };
    let (hidden, returned) = match method.body.as_slice() {
        [Stmt::Return(Some(e))] => (None, e),
        [Stmt::If(branches, None), Stmt::Return(Some(e))] => match branches.as_slice() {
            [(cond, then)] if matches!(then.as_slice(), [Stmt::Return(Some(Expr::Array(none)))] if none.is_empty()) => (Some(cond.clone()), e),
            _ => return Err(Gap::Unsupported(format!("{}::getHeaderActions() with a conditional other than an early empty return", page.name))),
        },
        _ => return Err(Gap::Unsupported(format!("{}::getHeaderActions() is not a single return", page.name))),
    };
    let Expr::Array(items) = returned else { return Err(Gap::Untyped("getHeaderActions()".into())) };
    let actions = items.iter().map(|(_, e)| chain(e).ok_or_else(|| Gap::Untyped("a header action".into()))).collect::<Result<_, _>>()?;
    Ok((actions, hidden))
}

fn substitute(expr: &Expr, locals: &[(String, Expr)]) -> Expr {
    let args = |args: &[ast::Arg]| args.iter().map(|a| ast::Arg { name: a.name.clone(), value: substitute(&a.value, locals) }).collect();
    match expr {
        Expr::Var(name) => locals.iter().rev().find(|(n, _)| n == name).map(|(_, e)| e.clone()).unwrap_or_else(|| expr.clone()),
        Expr::Method(recv, name, a) => Expr::Method(Box::new(substitute(recv, locals)), name.clone(), args(a)),
        Expr::Static(class, name, a) => Expr::Static(class.clone(), name.clone(), args(a)),
        Expr::Call(name, a) => Expr::Call(name.clone(), args(a)),
        Expr::Array(items) => Expr::Array(items.iter().map(|(k, v)| (k.as_ref().map(|k| substitute(k, locals)), substitute(v, locals))).collect()),
        Expr::Binary(op, a, b) => Expr::Binary(op.clone(), Box::new(substitute(a, locals)), Box::new(substitute(b, locals))),
        other => other.clone(),
    }
}

fn returned_inline(class: &Class, name: &str) -> Result<Expr, Gap> {
    let method = class.methods.iter().find(|m| m.name == name).ok_or_else(|| Gap::Unsupported(format!("no {name}()")))?;
    let mut locals: Vec<(String, Expr)> = Vec::new();
    for stmt in &method.body {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) => {
                let Expr::Var(local) = &**target else { return Err(Gap::Unsupported(format!("{name}() assigns something other than a local"))) };
                if locals.iter().any(|(n, _)| n == local) {
                    return Err(Gap::Unsupported(format!("{name}() reassigns ${local}")));
                }
                let value = substitute(value, &locals);
                locals.push((local.clone(), value));
            }
            Stmt::Return(Some(e)) => return Ok(substitute(e, &locals)),
            Stmt::Expr(Expr::Call(function, args)) if function == "unset" => {
                let [ast::Arg { value: Expr::Index(target, Some(key)), .. }] = args.as_slice() else { return Err(Gap::Unsupported(format!("{name}() unsets something other than a local entry"))) };
                let Expr::Var(local) = &**target else { return Err(Gap::Unsupported(format!("{name}() unsets something other than a local entry"))) };
                let Some(slot) = locals.iter_mut().find(|(n, _)| n == local) else { return Err(Gap::Unsupported(format!("{name}() unsets an unknown local"))) };
                slot.1 = Expr::Call(super::form::WITHOUT.into(), vec![ast::Arg { name: None, value: slot.1.clone() }, ast::Arg { name: None, value: (**key).clone() }]);
            }
            Stmt::Expr(Expr::Call(function, _)) => return Err(Gap::Unsupported(format!("{name}() calls {function}() before returning"))),
            _ => return Err(Gap::Unsupported(format!("{name}() has a statement other than local assignments before its return"))),
        }
    }
    Err(Gap::Unsupported(format!("{name}() does not return")))
}

pub fn parse(php_app: &Path, dir: &Path, class: &Class) -> Result<Resource, Gap> {
    let model = chain::prop_class(class, "model").ok_or_else(|| Gap::Untyped("$model".into()))?;
    let label = super::nav::resource_label(class, &model);
    let mut resource = Resource {
        class: class.name.clone(),
        model_fqcn: chain::fqcn(class, &model),
        slug: super::nav::resource_slug(class),
        plural: plural(&label),
        label,
        model,
        pages: Default::default(),
        columns: 2,
        fields: Vec::new(),
        layout: Vec::new(),
        table: Vec::new(),
        default_sort: None,
        edit_action: false,
        bulk_delete: false,
        before_delete: None,
        before_bulk_delete: None,
        after_delete: None,
        header_hidden: None,
        relations: false,
        meta: Default::default(),
        notes: Vec::new(),
    };
    resource.meta = super::meta::collect(class, &resource.model, &mut resource.notes)?;
    let form = returned_inline(class, "form")?;
    let mut at = &form;
    loop {
        match at {
            Expr::Method(recv, name, args) if name == "columns" => {
                resource.columns = u8::try_from(int(args.first())?).map_err(|_| Gap::Untyped("form columns".into()))?;
                at = recv;
            }
            Expr::Method(recv, name, args) if name == "components" || name == "schema" => {
                resource.layout = super::form::components(php_app, items(args.first())?, &mut resource.fields)?;
                at = recv;
            }
            Expr::Var(_) => break,
            _ => return Err(Gap::Unsupported("a form() schema other than components()->columns()".into())),
        }
    }
    let table_expr = returned_inline(class, "table")?;
    table(&mut resource, &table_expr)?;
    if let Some(Expr::Array(relations)) = chain::returned(class, "getRelations")
        && !relations.is_empty()
    {
        resource.notes.push(format!("{} relation manager(s) on the edit page are not rendered natively", relations.len()));
        resource.relations = true;
    }
    for (index, key) in ["index", "create", "edit"].iter().enumerate() {
        let (fqcn, page) = page_class(dir, class, key)?;
        for method in &page.methods {
            if method.name != "getHeaderActions" {
                return Err(Gap::Unsupported(format!("{}::{}()", page.name, method.name)));
            }
        }
        let (actions, hidden) = header_actions(&page)?;
        match (index, hidden) {
            (_, None) => {}
            (2, Some(cond)) => resource.header_hidden = Some(cond),
            (_, Some(_)) => return Err(Gap::Unsupported(format!("{}::getHeaderActions() with a condition", page.name))),
        }
        for action in actions {
            match (index, action.class.as_str()) {
                (0, "CreateAction") if action.calls.is_empty() => {}
                (2, "DeleteAction") => {
                    for (name, args) in &action.calls {
                        match (*name, args.first().map(|a| &a.value)) {
                            ("before", Some(Expr::Closure(c))) => resource.before_delete = Some(c.clone()),
                            ("after", Some(Expr::Closure(c))) => resource.after_delete = Some(c.clone()),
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
