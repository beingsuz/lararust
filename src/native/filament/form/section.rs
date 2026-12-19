use std::path::Path;

use super::super::super::ast::{Arg, Expr};
use super::super::super::lower::Gap;
use super::super::chain::{Chain, items, no_args, string};
use super::Field;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Columns {
    pub sm: Option<u8>,
    pub md: Option<u8>,
    pub lg: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub heading: Option<String>,
    pub description: Option<String>,
    pub columns: Columns,
    pub span_full: bool,
    pub collapsible: bool,
    pub children: Vec<Layout>,
}

#[derive(Debug, Clone)]
pub enum Layout {
    Field(String),
    Section(Section),
}

fn breakpoint(value: i64) -> Result<u8, Gap> {
    u8::try_from(value).map_err(|_| Gap::Untyped("section columns".into()))
}

pub fn columns(args: &[Arg]) -> Result<Columns, Gap> {
    match args.first().map(|a| &a.value) {
        Some(Expr::Int(n)) => Ok(Columns { lg: Some(breakpoint(*n)?), ..Columns::default() }),
        Some(Expr::Array(entries)) => {
            let mut out = Columns::default();
            for (key, value) in entries {
                let (Some(Expr::Str(key)), Expr::Int(n)) = (key, value) else { return Err(Gap::Untyped("computed section columns".into())) };
                let slot = match key.as_str() {
                    "sm" => &mut out.sm,
                    "md" => &mut out.md,
                    "lg" => &mut out.lg,
                    other => return Err(Gap::Unsupported(format!("section columns at the {other} breakpoint"))),
                };
                *slot = Some(breakpoint(*n)?);
            }
            Ok(out)
        }
        _ => Err(Gap::Untyped("computed section columns".into())),
    }
}

pub fn parse(php_app: &Path, chain: &Chain<'_>, fields: &mut Vec<Field>) -> Result<Section, Gap> {
    let heading = match chain.args.first().map(|a| &a.value) {
        Some(Expr::Str(s)) => Some(s.clone()),
        None => None,
        Some(_) => return Err(Gap::Unsupported("a Section with a computed heading".into())),
    };
    let mut section = Section { heading, description: None, columns: Columns::default(), span_full: false, collapsible: false, children: Vec::new() };
    for (method, args) in &chain.calls {
        match *method {
            "description" => section.description = Some(string(args.first())?),
            "columns" => section.columns = columns(args)?,
            "columnSpanFull" => section.span_full = true,
            "collapsible" => {
                no_args(method, args)?;
                section.collapsible = true;
            }
            "schema" | "components" => section.children = super::components(php_app, items(args.first())?, fields)?,
            other => return Err(Gap::Unsupported(format!("Section::{other}()"))),
        }
    }
    match (&section.heading, section.collapsible) {
        (Some(heading), false) => return Err(Gap::Unsupported(format!("a Section {heading} that is not collapsible"))),
        (None, true) | (None, false) if section.description.is_some() => return Err(Gap::Unsupported("a described Section without a heading".into())),
        (None, true) => return Err(Gap::Unsupported("a collapsible Section without a heading".into())),
        _ => {}
    }
    Ok(section)
}
