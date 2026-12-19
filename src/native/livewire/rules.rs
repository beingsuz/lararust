use super::super::ast::Expr;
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
