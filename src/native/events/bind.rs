use super::super::lower::{Ctx, Gap, V};
use super::super::ty::Ty;
use super::FIELDS;
use super::ast::{Arg, Expr};

pub(super) fn value(code: impl Into<String>, ty: Ty) -> V {
    V { code: code.into(), ty, atom: true, place: false }
}

pub(super) fn owned(v: &V) -> String {
    match &v.ty {
        Ty::StrRef => format!("{}.to_owned()", v.code),
        Ty::Opt(inner) if **inner == Ty::StrRef => format!("{}.map(str::to_owned)", v.code),
        ty if v.place && !ty.is_copy() => format!("{}.clone()", v.code),
        _ => v.code.clone(),
    }
}

pub(super) fn unit_key(ctx: &Ctx<'_>, class: &str) -> Option<String> {
    let trimmed = class.trim_start_matches('\\');
    ctx.model.aliases.get(trimmed).or_else(|| ctx.schema.by_fqcn.get(trimmed)).cloned()
}

pub(super) fn literal(ctx: &mut Ctx<'_>, key: &str, args: &[Arg]) -> Result<V, Gap> {
    let sig = ctx.signatures.get(&format!("{key}::{FIELDS}")).cloned().ok_or_else(|| Gap::Unbound(format!("new {key}")))?;
    let mut fields = Vec::new();
    for (i, ((rust, ty), php)) in sig.params.iter().zip(&sig.php_params).enumerate() {
        let arg = args
            .iter()
            .find(|a| a.name.as_deref() == Some(php.as_str()))
            .or_else(|| args.get(i).filter(|a| a.name.is_none()))
            .map(|a| a.value.clone())
            .or_else(|| sig.defaults[i].clone())
            .ok_or_else(|| Gap::Unsupported(format!("new {key} without ${php}")))?;
        let v = ctx.expr(&arg, Some(ty))?;
        let v = ctx.coerce(v, ty)?;
        let code = owned(&v);
        fields.push(if code == *rust { code } else { format!("{rust}: {code}") });
    }
    let path = ctx.schema.path(key);
    ctx.uses.insert(path);
    Ok(V { code: format!("{key} {{ {} }}", fields.join(", ")), ty: Ty::Model(key.to_owned()), atom: false, place: false })
}

pub(super) fn is_unit(ctx: &Ctx<'_>, key: &str, dir: &str) -> bool {
    ctx.schema.model(key).is_some_and(|m| m.dir == dir)
}

pub(super) fn dispatch(ctx: &mut Ctx<'_>, key: &str, args: &[Arg], background: bool) -> Result<V, Gap> {
    let target = literal(ctx, key, args)?;
    ctx.fallible = true;
    if background {
        return Ok(value(format!("{}.dispatch_background()?", wrap(&target)), Ty::Unit));
    }
    ctx.is_async = true;
    Ok(value(format!("{}.dispatch().await?", wrap(&target)), Ty::Unit))
}

pub(super) fn wrap(v: &V) -> String {
    if v.atom { v.code.clone() } else { format!("({})", v.code) }
}

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr, _want: Option<&Ty>) -> Option<Result<V, Gap>> {
    match e {
        Expr::Call(f, args) if f == "event" || f == BACKGROUND => {
            let [Arg { value: Expr::New(class, args), .. }] = args.as_slice() else { return None };
            let key = unit_key(ctx, class)?;
            is_unit(ctx, &key, "app/Events").then(|| dispatch(ctx, &key, args, f == BACKGROUND))
        }
        Expr::Call(f, args) if f.starts_with(SEND) => Some(send(ctx, &f[SEND.len()..], args)),
        Expr::Call(f, args) if f.starts_with(SHARED) => {
            let [arg] = args.as_slice() else { return None };
            let v = match ctx.expr(&arg.value, None) {
                Ok(v) => v,
                Err(gap) => return Some(Err(gap)),
            };
            ctx.is_async = true;
            ctx.fallible = true;
            Some(Ok(value(format!("{}({}).await?", &f[SHARED.len()..], owned(&v)), Ty::Unit)))
        }
        Expr::Call(f, args) if f == "dispatch" => {
            let [Arg { value: Expr::New(class, args), .. }] = args.as_slice() else { return None };
            let key = unit_key(ctx, class)?;
            is_unit(ctx, &key, "app/Jobs").then(|| dispatch(ctx, &key, args, false))
        }
        Expr::Static(class, method, args) if method == "dispatch" => {
            let key = unit_key(ctx, class)?;
            (is_unit(ctx, &key, "app/Jobs") || is_unit(ctx, &key, "app/Events")).then(|| dispatch(ctx, &key, args, false))
        }
        Expr::New(class, args) => {
            let key = unit_key(ctx, class)?;
            if is_unit(ctx, &key, "app/Jobs") || is_unit(ctx, &key, "app/Events") {
                return Some(literal(ctx, &key, args));
            }
            let info = ctx.schema.model(&key)?;
            (args.is_empty() && !info.is_model && !info.plain && info.fields.is_empty() && info.dir == "app/Services")
                .then(|| stateless(ctx, &key))
        }
        Expr::Call(f, args) if f == "app" => {
            let [Arg { value: Expr::ClassConst(class, c), .. }] = args.as_slice() else { return None };
            if c != "class" {
                return None;
            }
            let key = unit_key(ctx, class)?;
            let info = ctx.schema.model(&key)?;
            (!info.is_model && info.fields.is_empty() && info.dir == "app/Services").then(|| stateless(ctx, &key))
        }
        Expr::Method(recv, name, args) if name == "update" && matches!(args.as_slice(), [Arg { value: Expr::Array(_), name: None }]) => {
            let [Arg { value: Expr::Array(items), .. }] = args.as_slice() else { return None };
            let owner = ctx.expr(recv, None).ok()?;
            let model = match &owner.ty {
                Ty::Model(m) | Ty::Query(m) => m.clone(),
                _ => return None,
            };
            if owner.place {
                let Expr::Var(var) = &**recv else { return None };
                if ctx.params.iter().any(|p| p.php == *var) {
                    if !ctx.owned_params.contains(var) {
                        return Some(Err(Gap::Unsupported("update() on a model passed by reference".into())));
                    }
                    ctx.saved.insert(owner.code.clone());
                } else {
                    ctx.mut_locals.insert(owner.code.clone());
                }
            }
            Some(update(ctx, &owner, &model, items))
        }
        Expr::Method(recv, name, args) if name == "getMessage" && args.is_empty() => {
            let Expr::Var(_) = &**recv else { return None };
            let v = ctx.expr(recv, None).ok()?;
            (v.ty == Ty::Other("laravel::Error".into())).then(|| Ok(value(format!("{}.to_string()", v.code), Ty::Str)))
        }
        Expr::Throw(inner) => {
            let Expr::Var(_) = &**inner else { return None };
            let v = ctx.expr(inner, None).ok()?;
            if v.ty != Ty::Other("laravel::Error".into()) {
                return None;
            }
            ctx.fallible = true;
            Some(Ok(V { code: format!("return Err({})", v.code), ty: Ty::Unit, atom: false, place: false }))
        }
        _ => None,
    }
}

pub(super) fn update(ctx: &mut Ctx<'_>, owner: &V, model: &str, items: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
    let info = ctx.schema.model(model).filter(|i| i.is_model).ok_or_else(|| Gap::Unbound(format!("{model}::update()")))?;
    let mut fields = Vec::new();
    for (key, val) in items {
        let Some(Expr::Str(column)) = key else { return Err(Gap::Unsupported("update() with a computed column".into())) };
        let (rust, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
        let v = ctx.expr(val, Some(&ty))?;
        let v = ctx.coerce(v, &ty)?;
        fields.push(format!("{rust}: {}", owned(&v)));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    let code = if matches!(owner.ty, Ty::Query(_)) || owner.place {
        format!("laravel::model::update!({} {{ {} }}).await?", wrap(owner), fields.join(", "))
    } else {
        format!("{{\n    let mut target = {};\n    laravel::model::update!(target {{ {} }}).await?;\n}}", owner.code, fields.join(", "))
    };
    Ok(value(code, Ty::Unit))
}

pub(super) fn stateless(ctx: &mut Ctx<'_>, key: &str) -> Result<V, Gap> {
    let path = ctx.schema.path(key);
    ctx.uses.insert(path);
    Ok(value(format!("{key} {{}}"), Ty::Model(key.to_owned())))
}

pub(super) const BACKGROUND: &str = "__dispatch_background";

pub const SHARED: &str = "__shared_listener:";

pub(super) const SEND: &str = "__send:";

thread_local! {
    pub(super) static SEAMS: std::cell::RefCell<std::collections::BTreeMap<String, Vec<String>>> = Default::default();
}

fn seam_param(ctx: &Ctx<'_>, v: &V) -> (String, String) {
    match &v.ty {
        Ty::Model(m) => (format!("&{}", ctx.schema.path(m)), if v.place { format!("&{}", v.code) } else { format!("&{}", wrap(v)) }),
        Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => {
            let Ty::Model(m) = &**inner else { unreachable!() };
            (format!("Option<&{}>", ctx.schema.path(m)), format!("{}.as_ref()", wrap(v)))
        }
        Ty::Str | Ty::StrRef => ("&str".into(), if v.ty == Ty::Str { format!("&{}", wrap(v)) } else { v.code.clone() }),
        other => (other.to_string(), owned(v)),
    }
}

fn send(ctx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Result<V, Gap> {
    let mut params = Vec::new();
    let mut codes = Vec::new();
    for arg in args {
        let v = ctx.expr(&arg.value, None)?;
        let (ty, code) = seam_param(ctx, &v);
        params.push(ty);
        codes.push(code);
    }
    SEAMS.with(|seams| {
        seams.borrow_mut().entry(name.to_owned()).or_insert(params);
    });
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(format!("crate::notifications::{name}({}).await?", codes.join(", ")), Ty::Unit))
}
