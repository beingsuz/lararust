use super::lower::{Lower, Lowered, Val};
use super::shape::{flatten_concat, is_this, short_expr};
use crate::native::ast::Expr;
use crate::native::lower::Gap;
use crate::native::ty::Ty;
use crate::naming::{ident, rust_string, snake};

impl Lower<'_> {
    pub(super) fn expr_as(&mut self, e: &Expr, ty: &Ty) -> Lowered<Val> {
        let v = self.expr(e)?;
        if &v.ty == ty {
            return Ok(v);
        }
        match (ty, &v.ty) {
            (Ty::Opt(inner), got) if **inner == *got => Ok(Val::new(format!("Some({})", v.code), ty.clone())),
            _ => Err(Gap::Untyped(format!("{:?} where {ty:?} is expected", v.ty))),
        }
    }

    pub(super) fn owned_string(&mut self, e: &Expr) -> Lowered<String> {
        let v = self.string(e)?;
        Ok(match v.ty {
            Ty::Str => v.code,
            _ => format!("{}.to_owned()", v.code),
        })
    }

    pub(super) fn string(&mut self, e: &Expr) -> Lowered<Val> {
        let mut parts = Vec::new();
        flatten_concat(e, &mut parts);
        if parts.len() == 1 {
            let v = self.expr(parts[0])?;
            return match v.ty {
                Ty::Str | Ty::StrRef => Ok(v),
                other => Err(Gap::Untyped(format!("{other:?} where a string is expected"))),
            };
        }
        let mut fmt = String::new();
        let mut args = Vec::new();
        for part in parts {
            match part {
                Expr::Str(s) => fmt.push_str(&s.replace('{', "{{").replace('}', "}}")),
                other => {
                    let v = self.expr(other)?;
                    match v.ty {
                        Ty::Str | Ty::StrRef | Ty::Int(_) | Ty::Ip => {}
                        other => return Err(Gap::Untyped(format!("{other:?} in a string"))),
                    }
                    if v.code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        fmt.push_str(&format!("{{{}}}", v.code));
                    } else {
                        fmt.push_str("{}");
                        args.push(v.code);
                    }
                }
            }
        }
        let args = args.iter().map(|a| format!(", {a}")).collect::<String>();
        Ok(Val::new(format!("format!({}{args})", rust_string(&fmt)), Ty::Str))
    }

    pub(super) fn url(&mut self, e: &Expr) -> Lowered<String> {
        match e {
            Expr::Str(path) => Ok(format!("laravel::url::to({})", rust_string(path))),
            other => {
                let v = self.expr(other)?;
                match v.ty {
                    Ty::Str => Ok(v.code),
                    _ => Err(Gap::Untyped("redirect target".into())),
                }
            }
        }
    }

    pub(super) fn expr(&mut self, e: &Expr) -> Lowered<Val> {
        match e {
            Expr::Str(s) => Ok(Val::new(rust_string(s), Ty::StrRef)),
            Expr::Int(i) => Ok(Val::new(i.to_string(), Ty::Int("i64"))),
            Expr::Bool(b) => Ok(Val::new(b.to_string(), Ty::Bool)),
            Expr::Var(v) => self.vars.get(v).cloned().ok_or_else(|| Gap::Untyped(format!("${v}"))),
            Expr::Binary(op, a, b) if op == "." => self.string(e).map(|v| Val::new(v.code, v.ty)).and_then(|v| {
                let _ = (a, b);
                Ok(v)
            }),
            Expr::Binary(op, a, b) if op == "*" => {
                let (Expr::Int(_) | Expr::Binary(..), Expr::Int(_)) = (&**a, &**b) else {
                    return Err(Gap::Untyped("product of non-literals".into()));
                };
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                Ok(Val::new(format!("{} * {}", a.code, b.code), Ty::Int("i64")))
            }
            Expr::Binary(op, a, b) if op == "===" || op == "!==" || op == "<" || op == ">" => self.compare(op, a, b),
            Expr::Binary(op, a, b) if op == "??" => {
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                match (&a.ty, &b.ty) {
                    (Ty::Opt(inner), Ty::StrRef) if **inner == Ty::StrRef => Ok(Val::new(format!("{}.unwrap_or({})", a.code, b.code), Ty::StrRef)),
                    _ => Err(Gap::Untyped("?? operands".into())),
                }
            }
            Expr::Ternary(c, Some(t), f) => {
                let c = self.cond(c)?;
                let t = self.expr(t)?;
                let f = self.expr(f)?;
                match (&t.ty, &f.ty) {
                    (Ty::Zoned, Ty::Other(n)) if n == "Null" => {
                        Ok(Val::new(format!("if {c} {{ Some({}) }} else {{ None }}", t.code), Ty::Opt(Box::new(Ty::Zoned))))
                    }
                    (a, b) if a == b => Ok(Val::new(format!("if {c} {{ {} }} else {{ {} }}", t.code, f.code), t.ty)),
                    _ => Err(Gap::Untyped("ternary branches".into())),
                }
            }
            Expr::Null => Ok(Val::new("None", Ty::Other("Null".into()))),
            Expr::Prop(recv, name, _) if is_this(recv) => {
                self.vars.get(&format!("this.{name}")).cloned().ok_or_else(|| Gap::Unbound(format!("$this->{name}")))
            }
            Expr::Prop(recv, name, _) => {
                let r = self.expr(recv)?;
                match &r.ty {
                    Ty::Model(m) => {
                        let info = self.env.schema.model(m).ok_or_else(|| Gap::Unbound(m.clone()))?;
                        if let Some((field, ty)) = info.field(name) {
                            let ty = match ty {
                                Ty::Str => Ty::Str,
                                other => other,
                            };
                            return Ok(Val::new(format!("{}.{field}", r.code), ty));
                        }
                        if let Some(rel) = info.relation(name)
                            && rel.kind == "BelongsTo"
                            && !rel.nullable
                        {
                            let related = rel.related.rsplit('\\').next().unwrap_or(&rel.related).to_owned();
                            let fk = info.field(&format!("{}_id", snake(name))).ok_or_else(|| Gap::Unbound(format!("{m}.{name}_id")))?;
                            self.is_async = true;
                            self.fallible = true;
                            return Ok(Val::new(
                                format!("crate::models::{related}::find_or_fail({}.{}).await?", r.code, fk.0),
                                Ty::Model(related),
                            ));
                        }
                        Err(Gap::Unbound(format!("{m}->{name}")))
                    }
                    Ty::Other(o) if o == "Stored" || o.starts_with("Stored") => Err(Gap::Unsupported("stored property".into())),
                    other => Err(Gap::Untyped(format!("->{name} on {other:?}"))),
                }
            }
            Expr::Index(recv, Some(key)) => {
                let r = self.expr(recv)?;
                let Expr::Str(key) = &**key else { return Err(Gap::Untyped("computed index".into())) };
                let Ty::Other(stored) = &r.ty else { return Err(Gap::Untyped(format!("index into {:?}", r.ty))) };
                let fields = self.env.stored.get(stored).ok_or_else(|| Gap::Untyped(format!("index into {stored}")))?;
                let (_, ty) = fields.iter().find(|(f, _)| f == key).ok_or_else(|| Gap::Unbound(format!("{stored}[{key}]")))?;
                let ty = if *ty == Ty::Zoned { Ty::Timestamp } else { ty.clone() };
                Ok(Val::new(format!("{}.{}", r.code, ident(key)), ty))
            }
            Expr::Call(name, args) => self.call(name, args),
            Expr::Static(class, name, args) => self.static_call(class, name, args),
            Expr::Method(recv, name, args) => self.method(recv, name, args),
            Expr::New(class, args) => self.new_object(class, args),
            other => Err(Gap::Unsupported(short_expr(other))),
        }
    }

    pub(super) fn compare(&mut self, op: &str, a: &Expr, b: &Expr) -> Lowered<Val> {
        let x = self.expr(a)?;
        let y = self.expr(b)?;
        let rop = match op {
            "===" => "==",
            "!==" => "!=",
            other => other,
        };
        let (l, r) = match (&x.ty, &y.ty) {
            (Ty::Opt(i), Ty::Ulid) if **i == Ty::Str => (x.code, format!("Some({}.to_string())", y.code)),
            (Ty::Opt(i), Ty::Int(_)) if matches!(**i, Ty::Int(_)) => (x.code, format!("Some({})", y.code)),
            (Ty::Timestamp, Ty::Zoned) => (x.code, format!("{}.timestamp()", y.code)),
            (Ty::Opt(_), Ty::Other(n)) if n == "Null" => {
                return Ok(Val::new(format!("{}.is_{}()", x.code, if rop == "==" { "none" } else { "some" }), Ty::Bool));
            }
            (a, b) if a == b => (x.code, y.code),
            _ => return Err(Gap::Untyped(format!("{:?} {op} {:?}", x.ty, y.ty))),
        };
        Ok(Val::new(format!("{l} {rop} {r}"), Ty::Bool))
    }
}
