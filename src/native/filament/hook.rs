use std::collections::BTreeMap;

use super::super::ast::{Arg, Expr};
use super::super::lower::{Ctx, Gap, Hook, Lowered, V};
use super::super::ty::Ty;
use super::chain::{chain, string};
use crate::naming::rust_string;

pub struct Filament<'h> {
    pub fields: &'h BTreeMap<String, Ty>,
    pub panel: Option<&'h str>,
}

fn field<'a>(fields: &'a BTreeMap<String, Ty>, args: &[Arg]) -> Lowered<(String, &'a Ty)> {
    let name = string(args.first())?;
    let ty = fields.get(&name).ok_or_else(|| Gap::Unbound(format!("form field {name}")))?;
    Ok((name, ty))
}

impl Hook for Filament<'_> {
    fn call(&self, cx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        match name {
            "$get" => Some(field(self.fields, args).map(|(name, ty)| V::place(format!("data.{name}"), ty.clone()))),
            "$set" => Some((|| {
                let (name, ty) = field(self.fields, args)?;
                let value = args.get(1).ok_or_else(|| Gap::Unsupported("$set arity".into()))?;
                let value = cx.expr(&value.value, Some(ty))?;
                let value = cx.coerce(value, ty)?;
                Ok(V::new(format!("data.{name} = {}", value.owned()), Ty::Unit))
            })()),
            "in_array" => {
                let [needle, list] = args else { return None };
                Some((|| {
                    let list = cx.expr(&list.value, None)?;
                    if list.ty.base() != &Ty::Json {
                        return Err(Gap::Untyped(format!("in_array over {}", list.ty)));
                    }
                    let needle = cx.text(&needle.value)?;
                    let list = if list.ty.is_opt() { format!("{}.as_ref()", list.wrapped()) } else { format!("Some(&{})", list.wrapped()) };
                    Ok(V::op(format!("filament::wire::json_contains({list}, {})", needle.borrowed()), Ty::Bool))
                })())
            }
            _ => None,
        }
    }

    fn method(&self, cx: &mut Ctx<'_>, recv: &Expr, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        match (recv, name) {
            (Expr::Var(var), "getId") if var == "panel" && args.is_empty() => self.panel.map(|id| Ok(V::new(rust_string(id), Ty::StrRef))),
            (Expr::Var(var), "cancel") if var == "action" && args.is_empty() => {
                cx.fallible = true;
                Some(Ok(V::new("{\n    hook.cancelled = true;\n    return Ok(());\n}", Ty::Unit)))
            }
            (_, "send") if args.is_empty() => {
                let chain = chain(recv)?;
                (chain.class == "Notification").then(|| notification(cx, &chain))
            }
            _ => None,
        }
    }
}

fn notification(cx: &mut Ctx<'_>, chain: &super::chain::Chain<'_>) -> Lowered<V> {
    let mut title = None;
    let mut steps = Vec::new();
    for (name, args) in &chain.calls {
        match *name {
            "title" => title = Some(string(args.first())?),
            "body" => steps.push(format!(".body({})", rust_string(&string(args.first())?))),
            "icon" => steps.push(format!(".icon({})", rust_string(&string(args.first())?))),
            "duration" => steps.push(format!(".duration({})", super::chain::int(args.first())?)),
            "danger" | "success" if args.is_empty() => steps.push(format!(".{name}()")),
            other => return Err(Gap::Unsupported(format!("Notification::{other}()"))),
        }
    }
    cx.fallible = true;
    Ok(V::new(format!("filament::Notification::make({}){}.send(cx)?", rust_string(&title.unwrap_or_default()), steps.join("")), Ty::Unit))
}
