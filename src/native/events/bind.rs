use super::super::lower::{Ctx, Gap, V};
use super::super::ty::Ty;
use super::FIELDS;
use super::passes::{CHANGES_HAS, CHANGES_OLD, MORPH_AS, MORPH_IS};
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
        Expr::Call(f, args) if f == CHANGES_HAS || f == CHANGES_OLD => Some(changes(ctx, f == CHANGES_HAS, args)),
        Expr::Static(class, method, args) if class.trim_start_matches('\\') == "DB" && method == "afterCommit" => Some(after_commit(ctx, args)),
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
        Expr::Method(recv, name, args) if name == "create" && matches!(args.as_slice(), [Arg { value: Expr::Array(_), name: None }]) => {
            let [Arg { value: Expr::Array(items), .. }] = args.as_slice() else { return None };
            let owner = ctx.expr(recv, None).ok()?;
            let Ty::Query(model) = owner.ty.clone() else { return None };
            Some(create(ctx, &owner, &model, items))
        }
        Expr::Method(recv, name, args) if args.is_empty() && !matches!(&**recv, Expr::Var(v) if v == "this") => {
            if name == "getMessage" {
                let Expr::Var(_) = &**recv else { return None };
                let v = ctx.expr(recv, None).ok()?;
                return (v.ty == Ty::Other("laravel::Error".into())).then(|| Ok(value(format!("{}.to_string()", v.code), Ty::Str)));
            }
            let owner = ctx.expr(recv, None).ok()?;
            let Ty::Model(model) = &owner.ty else { return None };
            let rel = ctx.schema.model(model)?.relation(name)?.clone();
            if rel.kind == "MorphTo" {
                return None;
            }
            ctx.uses.insert(ctx.schema.path(&rel.related));
            Some(Ok(value(format!("{}.{}()", wrap(&owner), rel.field), Ty::Query(rel.related))))
        }
        Expr::Call(f, args) if f == MORPH_AS => {
            let [Arg { value: Expr::Prop(owner, rel, _), .. }, Arg { value: Expr::Str(class), .. }] = args.as_slice() else { return None };
            let key = unit_key(ctx, class).or_else(|| ctx.schema.model(class.rsplit('\\').next()?).map(|m| m.name.clone()))?;
            let o = match ctx.expr(owner, None) {
                Ok(o) => o,
                Err(gap) => return Some(Err(gap)),
            };
            let Ty::Model(m) = &o.ty else { return None };
            let info = ctx.schema.model(m)?;
            if info.relation(rel).is_none_or(|r| r.kind != "MorphTo") {
                return None;
            }
            let (kind, kind_ty) = info.field(&format!("{rel}_type"))?;
            let (id, id_ty) = info.field(&format!("{rel}_id"))?;
            ctx.uses.insert(ctx.schema.path(&key));
            ctx.is_async = true;
            ctx.fallible = true;
            let pattern = match (kind_ty.is_opt(), id_ty.is_opt()) {
                (true, true) => "(Some(t), Some(id))",
                (true, false) => "(Some(t), id)",
                (false, true) => "(t, Some(id))",
                (false, false) => "(t, id)",
            };
            Some(Ok(value(
                format!("match ({0}.{kind}, {0}.{id}) {{\n    {pattern} if t.is::<{key}>() => {key}::find(id).await?,\n    _ => None,\n}}", wrap(&o)),
                Ty::Opt(Box::new(Ty::Model(key))),
            )))
        }
        Expr::Call(f, args) if f == MORPH_IS => {
            let [l, Arg { value: Expr::Str(class), .. }] = args.as_slice() else { return None };
            let key = unit_key(ctx, class).or_else(|| ctx.schema.model(class.rsplit('\\').next()?).map(|m| m.name.clone()))?;
            if !ctx.schema.model(&key)?.is_model {
                return None;
            }
            let v = match ctx.expr(&l.value, None) {
                Ok(v) => v,
                Err(gap) => return Some(Err(gap)),
            };
            let morph_column = match &l.value {
                Expr::Prop(owner, column, _) => column.strip_suffix("_type").is_some_and(|name| {
                    ctx.expr(owner, None).ok().is_some_and(|o| match &o.ty {
                        Ty::Model(m) => ctx.schema.model(m).and_then(|i| i.relation(name)).is_some_and(|r| r.kind == "MorphTo"),
                        _ => false,
                    })
                }),
                _ => false,
            };
            if !morph_column && !v.ty.to_string().contains("MorphType<") {
                return Some(Err(Gap::Untyped(format!("{} compared with {class}::class", v.ty))));
            }
            ctx.uses.insert(ctx.schema.path(&key));
            let test = if v.ty.is_opt() { format!("{}.is_some_and(|t| t.is::<{key}>())", wrap(&v)) } else { format!("{}.is::<{key}>()", wrap(&v)) };
            Some(Ok(value(test, Ty::Bool)))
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

pub(super) fn create(ctx: &mut Ctx<'_>, owner: &V, model: &str, items: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
    let info = ctx.schema.model(model).filter(|i| i.is_model).ok_or_else(|| Gap::Unbound(format!("{model}::create()")))?;
    let mut fields = Vec::new();
    for (key, val) in items {
        let Some(Expr::Str(column)) = key else { return Err(Gap::Unsupported("create() with a computed column".into())) };
        let (rust, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
        let v = ctx.expr(val, Some(&ty))?;
        let v = ctx.coerce(v, &ty)?;
        fields.push(format!("{rust}: {}", owned(&v)));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(format!("laravel::model::create!({} {{ {} }}).await?", wrap(owner), fields.join(", ")), Ty::Model(model.to_owned())))
}

fn stateless(ctx: &mut Ctx<'_>, key: &str) -> Result<V, Gap> {
    let path = ctx.schema.path(key);
    ctx.uses.insert(path);
    Ok(value(format!("{key} {{}}"), Ty::Model(key.to_owned())))
}

pub(super) const BACKGROUND: &str = "__dispatch_background";

pub const SHARED: &str = "__shared_listener:";

fn changes(ctx: &mut Ctx<'_>, has: bool, args: &[Arg]) -> Result<V, Gap> {
    let texts: Vec<&str> = args.iter().filter_map(|a| if let Expr::Str(s) = &a.value { Some(s.as_str()) } else { None }).collect();
    let [path, model, column] = texts.as_slice() else { return Err(Gap::Unsupported("change-set call".into())) };
    let info = ctx.schema.model(model).ok_or_else(|| Gap::Unbound((*model).to_owned()))?;
    let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
    ctx.uses.insert(ctx.schema.path(model));
    if has {
        return Ok(value(format!("{path}.has({model}::{field})"), Ty::Bool));
    }
    let read = format!("{path}.old({model}::{field})");
    Ok(match ty {
        Ty::Str => value(format!("{read}.as_str()"), Ty::StrRef),
        Ty::Opt(inner) if *inner == Ty::Str => value(format!("{read}.as_deref()"), Ty::Opt(Box::new(Ty::StrRef))),
        ty if ty.is_copy() => value(format!("*{read}"), ty),
        ty => V { code: format!("(*{read})"), ty, atom: true, place: true },
    })
}

fn free_vars(body: &[super::ast::Stmt]) -> Vec<String> {
    let text = format!("{body:?}");
    let re = regex::Regex::new(r#"Var\("(\w+)"\)"#).expect("regex");
    let mut out: Vec<String> = Vec::new();
    for c in re.captures_iter(&text) {
        if &c[1] != "this" && !out.contains(&c[1].to_owned()) {
            out.push(c[1].to_owned());
        }
    }
    out
}

fn after_commit(ctx: &mut Ctx<'_>, args: &[Arg]) -> Result<V, Gap> {
    let [Arg { value: Expr::Closure(closure), .. }] = args else { return Err(Gap::Unsupported("DB::afterCommit arity".into())) };
    let super::ast::Body::Block(body) = &closure.body else { return Err(Gap::Unsupported("DB::afterCommit with an arrow closure".into())) };
    let mut captures = Vec::new();
    for var in free_vars(body) {
        if let Ok(v) = ctx.expr(&Expr::Var(var), None)
            && v.place
            && !v.code.contains('.')
        {
            captures.push(format!("let {0} = {0}.clone();", v.code));
        }
    }
    let lines = ctx.body(body)?;
    ctx.is_async = true;
    ctx.fallible = true;
    let inner: Vec<String> = lines.iter().map(|l| super::super::lower::indent(l, 2)).collect();
    Ok(value(
        format!(
            "laravel::db::after_commit({{\n{}\n    move || async move {{\n{}\n        Ok(())\n    }}\n}})\n.await?",
            captures.iter().map(|c| format!("    {c}")).collect::<Vec<_>>().join("\n"),
            inner.join("\n")
        ),
        Ty::Unit,
    ))
}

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
