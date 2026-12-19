use super::super::ast::{Arg, Class, Expr};
use super::super::lower::Gap;

pub struct Chain<'a> {
    pub class: String,
    pub args: &'a [Arg],
    pub calls: Vec<(&'a str, &'a [Arg])>,
}

pub fn chain(expr: &Expr) -> Option<Chain<'_>> {
    let mut calls = Vec::new();
    let mut at = expr;
    loop {
        match at {
            Expr::Method(recv, name, args) => {
                calls.push((name.as_str(), args.as_slice()));
                at = recv;
            }
            Expr::Static(class, method, args) if method == "make" => {
                calls.reverse();
                return Some(Chain { class: short(class).to_owned(), args, calls });
            }
            _ => return None,
        }
    }
}

pub fn short(class: &str) -> &str {
    class.rsplit('\\').next().unwrap_or(class)
}

pub fn string(arg: Option<&Arg>) -> Result<String, Gap> {
    match arg.map(|a| &a.value) {
        Some(Expr::Str(s)) => Ok(s.clone()),
        None => Err(Gap::Untyped("a missing string argument".into())),
        Some(other) => Err(Gap::Untyped(format!("a {} where a literal string is expected", kind(other)))),
    }
}

pub fn kind(expr: &Expr) -> &'static str {
    match expr {
        Expr::Closure(_) => "closure",
        Expr::Method(..) | Expr::Static(..) | Expr::Call(..) => "computed call",
        Expr::Var(_) => "variable",
        Expr::Interp(_) | Expr::Binary(..) => "computed string",
        Expr::Array(_) => "array",
        Expr::ClassConst(..) => "class constant",
        _ => "non-literal expression",
    }
}

pub fn int(arg: Option<&Arg>) -> Result<i64, Gap> {
    match arg.map(|a| &a.value) {
        Some(Expr::Int(n)) => Ok(*n),
        other => Err(Gap::Untyped(format!("a non-literal integer argument {other:?}"))),
    }
}

pub fn flag(args: &[Arg], name: &str) -> Result<bool, Gap> {
    match args.iter().find(|a| a.name.as_deref() == Some(name)).or_else(|| args.first().filter(|a| a.name.is_none())).map(|a| &a.value) {
        None => Ok(false),
        Some(Expr::Bool(b)) => Ok(*b),
        Some(other) => Err(Gap::Untyped(format!("a computed {name} flag {other:?}"))),
    }
}

pub fn no_args(name: &str, args: &[Arg]) -> Result<(), Gap> {
    if args.is_empty() || matches!(args, [Arg { value: Expr::Bool(true), .. }]) {
        Ok(())
    } else {
        Err(Gap::Unsupported(format!("{name}() with a condition")))
    }
}

pub fn items(expr: Option<&Arg>) -> Result<Vec<&Expr>, Gap> {
    match expr.map(|a| &a.value) {
        Some(Expr::Array(items)) => Ok(items.iter().map(|(_, v)| v).collect()),
        other => Err(Gap::Untyped(format!("a computed list {other:?}"))),
    }
}

pub fn returned<'a>(class: &'a Class, method: &str) -> Option<&'a Expr> {
    let method = class.methods.iter().find(|m| m.name == method)?;
    method.body.iter().find_map(|s| match s {
        super::super::ast::Stmt::Return(Some(e)) => Some(e),
        _ => None,
    })
}

pub fn prop<'a>(class: &'a Class, name: &str) -> Option<&'a Expr> {
    class.props.iter().find(|(n, _, _)| n == name).and_then(|(_, _, e)| e.as_ref())
}

pub fn prop_str(class: &Class, name: &str) -> Option<String> {
    match prop(class, name)? {
        Expr::Str(s) => Some(s.clone()),
        _ => None,
    }
}

pub fn prop_class(class: &Class, name: &str) -> Option<String> {
    match prop(class, name)? {
        Expr::ClassConst(c, k) if k == "class" => Some(short(c).to_owned()),
        _ => None,
    }
}

pub fn prop_int(class: &Class, name: &str) -> Option<i64> {
    match prop(class, name)? {
        Expr::Int(n) => Some(*n),
        _ => None,
    }
}

pub fn fqcn(class: &Class, short_name: &str) -> String {
    class
        .uses
        .iter()
        .find(|(alias, _)| alias == short_name)
        .map(|(_, full)| full.trim_start_matches('\\').to_owned())
        .unwrap_or_else(|| format!("{}\\{short_name}", class.namespace))
}

pub fn ucfirst(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
