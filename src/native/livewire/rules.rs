use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::super::ty::Ty;

pub fn parse(expr: &Expr) -> Result<Vec<String>, Gap> {
    match expr {
        Expr::Str(s) => Ok(s.split('|').map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()).collect()),
        Expr::Array(items) if items.iter().all(|(k, _)| k.is_none()) => {
            let mut out = Vec::new();
            for (_, v) in items {
                match v {
                    Expr::Str(s) => out.push(s.clone()),
                    _ => return Err(Gap::Unsupported("a rule object".into())),
                }
            }
            Ok(out)
        }
        _ => Err(Gap::Untyped("computed validation rules".into())),
    }
}

pub fn attribute(field: &str, ty: &Ty, rules: &[String], fields: &[String]) -> Result<Vec<String>, Gap> {
    let mut out = Vec::new();
    let base = ty.base();
    let text = matches!(base, Ty::Str | Ty::StrRef);
    let number = matches!(base, Ty::Int(_) | Ty::Float);
    for rule in rules {
        let (name, arg) = rule.split_once(':').map_or((rule.as_str(), None), |(n, a)| (n, Some(a)));
        if let Some(attr) = rule.strip_prefix('=') {
            out.push(attr.to_owned());
            continue;
        }
        let attr = match (name, arg) {
            ("required", None) => "required".to_owned(),
            ("nullable", None) if ty.is_opt() => continue,
            ("string", None) if text => continue,
            ("boolean" | "bool", None) if matches!(base, Ty::Bool) => continue,
            ("integer" | "int", None) if matches!(base, Ty::Int(_)) => continue,
            ("numeric", None) if number => continue,
            ("numeric", None) if text => r#"regex(r"\A[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?\z").message("The :attribute field must be a number.")"#.to_owned(),
            ("email", None) if text => "email".to_owned(),
            ("url", None) if text => "url".to_owned(),
            ("accepted", None) => "accepted".to_owned(),
            ("confirmed", None) if fields.iter().any(|f| *f == format!("{field}_confirmation")) => "confirmed".to_owned(),
            ("max", Some(n)) if text => format!("max_length({})", count(n, rule)?),
            ("min", Some(n)) if text => format!("min_length({})", count(n, rule)?),
            ("max", Some(n)) if number => format!("max_value({})", count(n, rule)?),
            ("min", Some(n)) if number => format!("min_value({})", count(n, rule)?),
            ("exists", Some(target)) => match target.split(',').map(str::trim).collect::<Vec<_>>().as_slice() {
                [table, column] => format!("exists({}, {})", crate::naming::rust_string(table), crate::naming::rust_string(column)),
                [table] => format!("exists({}, {})", crate::naming::rust_string(table), crate::naming::rust_string(field)),
                _ => return Err(Gap::Unsupported(format!("validation rule `{rule}` on {field}"))),
            },
            ("in", Some(list)) if text => {
                let choices: Vec<String> = list.split(',').map(|c| crate::naming::rust_string(c.trim())).collect();
                format!("one_of([{}])", choices.join(", "))
            }
            _ => return Err(Gap::Unsupported(format!("validation rule `{rule}` on {field}"))),
        };
        out.push(attr);
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub enum Part {
    Fixed(String),
    Arg(String, Expr),
    In(Expr),
}

#[derive(Debug, Clone)]
pub enum Tree {
    Parts(Vec<Part>),
    Pick(Expr, Box<Tree>, Box<Tree>),
}

impl Tree {
    pub fn fixed(&self) -> Option<Vec<String>> {
        match self {
            Tree::Parts(parts) => parts.iter().map(|p| if let Part::Fixed(r) = p { Some(r.clone()) } else { None }).collect(),
            Tree::Pick(..) => None,
        }
    }

    pub fn names(&self) -> Vec<String> {
        match self {
            Tree::Parts(parts) => parts
                .iter()
                .map(|p| match p {
                    Part::Fixed(r) => r.split(':').next().unwrap_or_default().to_owned(),
                    Part::Arg(prefix, _) => prefix.split(':').next().unwrap_or_default().to_owned(),
                    Part::In(_) => "in".to_owned(),
                })
                .collect(),
            Tree::Pick(_, a, b) => a.names().into_iter().chain(b.names()).collect(),
        }
    }
}

pub fn tree(expr: &Expr) -> Result<Tree, Gap> {
    match expr {
        Expr::Ternary(cond, Some(yes), no) => Ok(Tree::Pick((**cond).clone(), Box::new(tree(yes)?), Box::new(tree(no)?))),
        Expr::Array(items) if items.iter().all(|(k, _)| k.is_none()) => {
            let mut parts = Vec::new();
            for (_, item) in items {
                match item {
                    Expr::Static(class, name, args) if class.rsplit('\\').next() == Some("Rule") && name == "in" => {
                        let [Arg { value, .. }] = args.as_slice() else { return Err(Gap::Unsupported("Rule::in() arity".into())) };
                        parts.push(Part::In(value.clone()));
                    }
                    other => match tree(other)? {
                        Tree::Parts(inner) => parts.extend(inner),
                        Tree::Pick(..) => return Err(Gap::Unsupported("a conditional rule inside a rule list".into())),
                    },
                }
            }
            Ok(Tree::Parts(parts))
        }
        Expr::Str(_) | Expr::Binary(..) => {
            let mut segments = Vec::new();
            concat(expr, &mut segments)?;
            let mut parts = Vec::new();
            let mut current = String::new();
            let mut taken = false;
            for segment in segments {
                match segment {
                    Ok(text) => {
                        let mut chunks = text.split('|');
                        let first = chunks.next().unwrap_or_default();
                        if taken && !first.is_empty() {
                            return Err(Gap::Untyped("a validation rule with text after a computed argument".into()));
                        }
                        current.push_str(first);
                        for chunk in chunks {
                            if !taken && !current.trim().is_empty() {
                                parts.push(Part::Fixed(current.trim().to_owned()));
                            }
                            current = chunk.to_owned();
                            taken = false;
                        }
                    }
                    Err(value) => {
                        if taken || !(current.ends_with(':') || current.ends_with(',')) {
                            return Err(Gap::Untyped("computed validation rules".into()));
                        }
                        let implode = match &value {
                            Expr::Call(f, args) if f == "implode" => match args.as_slice() {
                                [Arg { value: Expr::Str(sep), .. }, list] if sep == "," => Some(list.value.clone()),
                                _ => None,
                            },
                            _ => None,
                        };
                        parts.push(match implode {
                            Some(list) if current.trim() == "in:" => Part::In(list),
                            Some(_) => return Err(Gap::Untyped(format!("a computed list in the `{current}` rule"))),
                            None => Part::Arg(current.trim().to_owned(), value),
                        });
                        taken = true;
                    }
                }
            }
            if !taken && !current.trim().is_empty() {
                parts.push(Part::Fixed(current.trim().to_owned()));
            }
            Ok(Tree::Parts(parts))
        }
        Expr::Static(..) | Expr::New(..) => Err(Gap::Unsupported("a rule object".into())),
        _ => Err(Gap::Untyped("computed validation rules".into())),
    }
}

fn concat(expr: &Expr, out: &mut Vec<Result<String, Expr>>) -> Result<(), Gap> {
    match expr {
        Expr::Str(s) => out.push(Ok(s.clone())),
        Expr::Binary(op, left, right) if op == "." => {
            concat(left, out)?;
            concat(right, out)?;
        }
        other => out.push(Err(other.clone())),
    }
    Ok(())
}

fn count(n: &str, rule: &str) -> Result<u64, Gap> {
    n.trim().parse().map_err(|_| Gap::Unsupported(format!("validation rule `{rule}`")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_laravel_rules_to_attributes() {
        let rules = parse(&Expr::Str("required|string|min:8|confirmed".into())).unwrap();
        let fields = vec!["password".to_owned(), "password_confirmation".to_owned()];
        assert_eq!(attribute("password", &Ty::Str, &rules, &fields).unwrap(), ["required", "min_length(8)", "confirmed"]);
        assert_eq!(attribute("x", &Ty::Str, &["exists:users,id".to_owned()], &fields).unwrap(), [r#"exists("users", "id")"#]);
        assert!(attribute("x", &Ty::Str, &["exists:users,id,deleted_at,NULL".to_owned()], &fields).is_err());
    }
}
