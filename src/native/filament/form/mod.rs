pub mod emit;
mod options;
mod section;

use std::path::Path;

use super::super::ast::{Closure, Expr};
use super::super::lower::Gap;
use super::chain::{self, Chain, chain, flag, int, items, no_args, string};
pub use options::{WITHOUT, static_options};
pub use section::{Columns, Layout, Section};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    TextInput,
    Textarea { rows: Option<i64> },
    RichEditor,
    MarkdownEditor,
    Toggle,
    DatePicker,
    TagsInput { separator: Option<String>, item_email: bool },
    Select { relationship: (String, String), searchable: bool, options: Option<Vec<(String, String)>>, multiple: bool },
    NativeSelect { options: Vec<(String, String)> },
    FileUpload { accepted: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dynamic {
    Visible,
    Hidden,
    Disabled,
    Required,
    MaxValue,
    MinValue,
    Suffix,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Str(String),
    Bool(bool),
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
    pub placeholder: Option<String>,
    pub helper: Option<String>,
    pub hint: Option<String>,
    pub disabled_on: Option<&'static str>,
    pub hidden_on: Option<&'static str>,
    pub unique: bool,
    pub default: Option<Literal>,
    pub mask: Option<String>,
    pub suffix: Option<String>,
    pub numeric: Option<bool>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub dynamic: Vec<(Dynamic, Closure)>,
    pub label_using: Option<Closure>,
    pub modify_query: Option<Closure>,
}

fn operation(value: &str) -> Result<&'static str, Gap> {
    match value {
        "edit" => Ok("Edit"),
        "create" => Ok("Create"),
        other => Err(Gap::Unsupported(format!("an operation named '{other}'"))),
    }
}

fn operations(arg: Option<&super::super::ast::Arg>) -> Result<&'static str, Gap> {
    match arg.map(|a| &a.value) {
        Some(Expr::Str(s)) => operation(s),
        Some(Expr::Array(list)) if list.len() == 1 => match &list[0].1 {
            Expr::Str(s) => operation(s),
            _ => Err(Gap::Untyped("a computed operation".into())),
        },
        _ => Err(Gap::Untyped("a computed operation list".into())),
    }
}

fn number(arg: Option<&super::super::ast::Arg>) -> Result<Option<f64>, Gap> {
    match arg.map(|a| &a.value) {
        Some(Expr::Int(n)) => Ok(Some(*n as f64)),
        Some(Expr::Float(n)) => Ok(Some(*n)),
        _ => Ok(None),
    }
}

fn closure(arg: Option<&super::super::ast::Arg>) -> Option<Closure> {
    match arg.map(|a| &a.value) {
        Some(Expr::Closure(c)) => Some(c.clone()),
        _ => None,
    }
}

fn named<'a>(args: &'a [super::super::ast::Arg], name: &str, index: usize) -> Option<&'a super::super::ast::Arg> {
    args.iter().find(|a| a.name.as_deref() == Some(name)).or_else(|| args.get(index).filter(|a| a.name.is_none()))
}

pub fn field(php_app: &Path, expr: &Expr) -> Result<Field, Gap> {
    let Chain { class, args, calls } = chain(expr).ok_or_else(|| Gap::Untyped("a form component that is not a make() chain".into()))?;
    if !matches!(class.as_str(), "TextInput" | "Textarea" | "RichEditor" | "MarkdownEditor" | "Toggle" | "DatePicker" | "TagsInput" | "Select" | "FileUpload") {
        return Err(Gap::Unsupported(format!("form component {class}")));
    }
    let name = string(args.first())?;
    let mut field = Field {
        label: super::resource::label_of(&name),
        name,
        kind: match class.as_str() {
            "TextInput" => Kind::TextInput,
            "Textarea" => Kind::Textarea { rows: None },
            "RichEditor" => Kind::RichEditor,
            "MarkdownEditor" => Kind::MarkdownEditor,
            "Toggle" => Kind::Toggle,
            "DatePicker" => Kind::DatePicker,
            "TagsInput" => Kind::TagsInput { separator: None, item_email: false },
            "Select" => Kind::Select { relationship: (String::new(), String::new()), searchable: false, options: None, multiple: false },
            "FileUpload" => Kind::FileUpload { accepted: Vec::new() },
            other => return Err(Gap::Unsupported(format!("form component {other}"))),
        },
        required: false,
        max_length: None,
        live: "",
        span_full: false,
        after: None,
        disable_when: None,
        placeholder: None,
        helper: None,
        hint: None,
        disabled_on: None,
        hidden_on: None,
        unique: false,
        default: None,
        mask: None,
        suffix: None,
        numeric: None,
        min: None,
        max: None,
        dynamic: Vec::new(),
        label_using: None,
        modify_query: None,
    };
    let dynamic = |field: &mut Field, which: Dynamic, method: &str, args: &[super::super::ast::Arg]| -> Result<bool, Gap> {
        match closure(args.first()) {
            Some(c) => {
                field.dynamic.push((which, c));
                Ok(true)
            }
            None if args.first().is_some_and(|a| !matches!(a.value, Expr::Bool(_))) && !matches!(which, Dynamic::MaxValue | Dynamic::MinValue | Dynamic::Suffix) => {
                Err(Gap::Untyped(format!("{class}::{method}() with a computed condition on {}", field.name)))
            }
            None => Ok(false),
        }
    };
    for (method, args) in calls {
        match (method, &mut field.kind) {
            ("required", _) => {
                if !dynamic(&mut field, Dynamic::Required, method, args)? {
                    no_args(method, args)?;
                    field.required = true;
                }
            }
            ("label", _) => field.label = string(args.first())?,
            ("maxLength", _) => field.max_length = Some(int(args.first())?),
            ("live", _) => field.live = if flag(args, "onBlur")? { ".live.blur" } else { ".live" },
            ("columnSpanFull", _) => field.span_full = true,
            ("placeholder", _) => field.placeholder = Some(string(args.first())?),
            ("helperText", _) => field.helper = Some(string(args.first())?),
            ("hint", _) => field.hint = Some(string(args.first())?),
            ("disabledOn", _) => field.disabled_on = Some(operations(args.first())?),
            ("hiddenOn", _) => field.hidden_on = Some(operations(args.first())?),
            ("visibleOn", _) => {
                field.hidden_on = Some(match operations(args.first())? {
                    "Edit" => "Create",
                    _ => "Edit",
                })
            }
            ("visible", _) => {
                if !dynamic(&mut field, Dynamic::Visible, method, args)? {
                    return Err(Gap::Unsupported(format!("visible() with a literal on {}", field.name)));
                }
            }
            ("hidden", _) => {
                if !dynamic(&mut field, Dynamic::Hidden, method, args)? {
                    return Err(Gap::Unsupported(format!("hidden() with a literal on {}", field.name)));
                }
            }
            ("disabled", _) => {
                if !dynamic(&mut field, Dynamic::Disabled, method, args)? {
                    return Err(Gap::Unsupported(format!("a permanently disabled field {}", field.name)));
                }
            }
            ("unique", _) => {
                let mut ignore = false;
                for (index, arg) in args.iter().enumerate() {
                    match (arg.name.as_deref(), &arg.value) {
                        (Some("ignoreRecord"), Expr::Bool(b)) => ignore = *b,
                        (None, Expr::Null) if index == 0 => {}
                        (None, Expr::Static(class, method, none)) if index == 0 && matches!(class.as_str(), "static" | "self") && method == "getModel" && none.is_empty() => {}
                        (None, Expr::Str(column)) if index == 1 && *column == field.name => {}
                        _ => return Err(Gap::Unsupported(format!("unique() on {} with a custom table, column or rule", field.name))),
                    }
                }
                if !ignore {
                    return Err(Gap::Unsupported(format!("unique() on {} without ignoreRecord", field.name)));
                }
                field.unique = true;
            }
            ("default", _) => match args.first().map(|a| &a.value) {
                Some(Expr::Str(value)) => field.default = Some(Literal::Str(value.clone())),
                Some(Expr::Bool(value)) => field.default = Some(Literal::Bool(*value)),
                Some(Expr::Null) => {}
                _ => return Err(Gap::Untyped(format!("a computed default for {}", field.name))),
            },
            ("options", Kind::Select { options, .. }) => {
                let value = args.first().map(|a| &a.value).ok_or_else(|| Gap::Untyped(format!("options for {}", field.name)))?;
                *options = Some(static_options(php_app, value)?);
            }
            ("mask", Kind::TextInput) => match args.first().map(|a| &a.value) {
                Some(Expr::Static(class, method, js)) if chain::short(class) == "RawJs" && method == "make" => field.mask = Some(string(js.first())?.trim().to_owned()),
                Some(Expr::Str(mask)) => field.mask = Some(mask.clone()),
                _ => return Err(Gap::Untyped(format!("a computed mask on {}", field.name))),
            },
            ("suffix", Kind::TextInput) => {
                if !dynamic(&mut field, Dynamic::Suffix, method, args)? {
                    field.suffix = Some(string(args.first())?);
                }
            }
            ("numeric", Kind::TextInput) => {
                no_args(method, args)?;
                field.numeric.get_or_insert(false);
            }
            ("integer", Kind::TextInput) => {
                no_args(method, args)?;
                field.numeric = Some(true);
            }
            ("minValue", Kind::TextInput) => {
                if !dynamic(&mut field, Dynamic::MinValue, method, args)? {
                    field.min = Some(number(args.first())?.ok_or_else(|| Gap::Untyped(format!("a computed minValue on {}", field.name)))?);
                }
            }
            ("maxValue", Kind::TextInput) => {
                if !dynamic(&mut field, Dynamic::MaxValue, method, args)? {
                    field.max = Some(number(args.first())?.ok_or_else(|| Gap::Untyped(format!("a computed maxValue on {}", field.name)))?);
                }
            }
            ("rows", Kind::Textarea { rows }) => *rows = Some(int(args.first())?),
            ("disableAllToolbarButtons", Kind::MarkdownEditor) => no_args(method, args)?,
            ("separator", Kind::TagsInput { separator, .. }) => *separator = Some(string(args.first())?),
            ("nestedRecursiveRules", Kind::TagsInput { item_email, .. }) => {
                let rules: Vec<String> = items(args.first())?.into_iter().map(|e| if let Expr::Str(s) = e { Ok(s.clone()) } else { Err(Gap::Untyped("a computed nested rule".into())) }).collect::<Result<_, _>>()?;
                if rules != ["required", "email"] {
                    return Err(Gap::Unsupported(format!("nested rules {rules:?} on {}", field.name)));
                }
                *item_email = true;
            }
            ("nullable", _) => no_args(method, args)?,
            ("afterStateUpdated", _) => match args.first().map(|a| &a.value) {
                Some(Expr::Closure(c)) => field.after = Some(c.clone()),
                _ => return Err(Gap::Untyped("afterStateUpdated with a non-closure".into())),
            },
            ("relationship", Kind::Select { relationship, .. }) => {
                let title = string(named(args, "titleAttribute", 1)).map_err(|_| Gap::Unsupported(format!("Select {} relationship without a literal titleAttribute", field.name)))?;
                *relationship = (string(named(args, "name", 0))?, title);
                if let Some(arg) = named(args, "modifyQueryUsing", 2) {
                    field.modify_query = Some(closure(Some(arg)).ok_or_else(|| Gap::Untyped(format!("modifyQueryUsing on {} that is not a closure", field.name)))?);
                }
            }
            ("getOptionLabelFromRecordUsing", Kind::Select { .. }) => {
                field.label_using = Some(closure(args.first()).ok_or_else(|| Gap::Untyped(format!("getOptionLabelFromRecordUsing on {} that is not a closure", field.name)))?)
            }
            ("multiple", Kind::Select { multiple, .. }) => {
                no_args(method, args)?;
                *multiple = true;
            }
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
    if let Kind::Select { options: Some(options), searchable, relationship, multiple } = &field.kind {
        if *searchable || *multiple || !relationship.0.is_empty() {
            return Err(Gap::Unsupported(format!("searchable or multiple Select {} with static options", field.name)));
        }
        field.kind = Kind::NativeSelect { options: options.clone() };
    }
    if matches!(&field.kind, Kind::Select { relationship, .. } if relationship.0.is_empty()) {
        return Err(Gap::Unsupported(format!("Select {} without a relationship or options", field.name)));
    }
    match (&field.default, &field.kind) {
        (None, _) | (Some(Literal::Str(_)), Kind::TextInput | Kind::NativeSelect { .. }) | (Some(Literal::Bool(_)), Kind::Toggle) => {}
        _ => return Err(Gap::Unsupported(format!("a default on {}", field.name))),
    }
    Ok(field)
}

pub fn components(php_app: &Path, list: Vec<&Expr>, fields: &mut Vec<Field>) -> Result<Vec<Layout>, Gap> {
    let mut out = Vec::new();
    for expr in list {
        if let Some(c) = chain(expr)
            && c.class == "Section"
        {
            out.push(Layout::Section(section::parse(php_app, &c, fields)?));
        } else {
            let parsed = field(php_app, expr)?;
            out.push(Layout::Field(parsed.name.clone()));
            fields.push(parsed);
        }
    }
    Ok(out)
}
