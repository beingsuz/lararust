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
    if matches!(ctx.model.dir.as_str(), "app/Services" | "app/Listeners" | "app/Observers" | "app/Jobs")
        && matches!(e, Expr::Method(_, name, _) if name == "updateOrCreate")
        && let Some(done) = super::super::extensions::relations::intercept(ctx, e)
    {
        return Some(done);
    }
    match e {
        Expr::Call(f, args) if f == "event" || f == BACKGROUND => {
            let [Arg { value: Expr::New(class, args), .. }] = args.as_slice() else { return None };
            let key = unit_key(ctx, class)?;
            is_unit(ctx, &key, "app/Events").then(|| dispatch(ctx, &key, args, f == BACKGROUND))
        }
        Expr::Call(f, args) if f == CHANGES_HAS || f == CHANGES_OLD => Some(changes(ctx, f == CHANGES_HAS, args)),
        Expr::Static(class, method, args) if class.trim_start_matches('\\') == "DB" && method == "afterCommit" => Some(after_commit(ctx, args)),
        Expr::Call(f, args) if f == DRAFT_GET || f == DRAFT_SET => Some(draft(ctx, f == DRAFT_SET, args)),
        Expr::Static(class, method, args) if class.trim_start_matches('\\') == "DB" && method == "transaction" => transaction(ctx, args),
        Expr::Static(class, method, args) if class.rsplit('\\').next() == Some("SettingsProvider") && method == "flushCache" && args.is_empty() => {
            ctx.is_async = true;
            ctx.fallible = true;
            Some(Ok(value("crate::settings::flush().await?", Ty::Unit)))
        }
        Expr::Static(class, method, args) if method == "updateOrCreate" && args.len() == 2 => {
            let key = unit_key(ctx, class).or_else(|| ctx.schema.model(class.trim_start_matches('\\')).map(|m| m.name.clone()))?;
            ctx.schema.model(&key).filter(|i| i.is_model)?;
            let (Expr::Array(keys), Expr::Array(values)) = (&args[0].value, &args[1].value) else { return None };
            Some(update_or_create(ctx, &key, keys, values))
        }
        Expr::Call(f, args) if f == "str_pad" => Some(str_pad(ctx, args)),
        Expr::Call(f, args) if f == "str_replace" && matches!(args.as_slice(), [Arg { value: Expr::Str(s), .. }, _, _] if s.chars().count() > 1) => {
            let [Arg { value: Expr::Str(search), .. }, replace, subject] = args.as_slice() else { return None };
            Some((|| {
                let subject = ctx.expr(&subject.value, None)?;
                let replace = ctx.expr(&replace.value, None)?;
                let by = |v: &V| match v.ty {
                    Ty::Str => Ok(format!("&{}", wrap(v))),
                    Ty::StrRef => Ok(v.code.clone()),
                    ref other => Err(Gap::Untyped(format!("str_replace() with {other}"))),
                };
                let (subject_code, replace_code) = (by(&subject)?, by(&replace)?);
                let subject_code = subject_code.trim_start_matches('&').to_owned();
                Ok(value(format!("{subject_code}.replace({:?}, {replace_code})", search), Ty::Str))
            })())
        }
        Expr::Cast(kind, inner) if matches!(kind.as_str(), "int" | "integer") => {
            let Expr::Binary(op, l, r) = &**inner else { return None };
            let (true, Expr::Int(n)) = (op == "??", &**r) else { return None };
            let v = ctx.expr(l, None).ok()?;
            let read = match &v.ty {
                Ty::Opt(t) if **t == Ty::Str => format!("{}.as_deref()", wrap(&v)),
                Ty::Opt(t) if **t == Ty::StrRef => wrap(&v),
                _ => return None,
            };
            Some(Ok(value(format!("{read}.map(|v| v.trim().parse::<i64>().unwrap_or(0)).unwrap_or({n})"), Ty::Int("i64"))))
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
            let owner = if owner.place && matches!(owner.ty, Ty::Model(_)) { V { code: owner_clone(&owner), place: false, ..owner } } else { owner };
            Some(update(ctx, &owner, &model, items))
        }
        Expr::Method(recv, name, args) if name == "create" && matches!(args.as_slice(), [Arg { value: Expr::Array(_), name: None }]) => {
            let [Arg { value: Expr::Array(items), .. }] = args.as_slice() else { return None };
            let owner = ctx.expr(recv, None).ok()?;
            let Ty::Query(model) = owner.ty.clone() else { return None };
            Some(create(ctx, &owner, &model, items))
        }
        Expr::Method(recv, name, args) if (name == "increment" || name == "decrement") && matches!(args.as_slice(), [Arg { value: Expr::Str(_), .. }, _]) => {
            let [Arg { value: Expr::Str(column), .. }, amount] = args.as_slice() else { return None };
            let owner = ctx.expr(recv, None).ok()?;
            let (model, target) = match &owner.ty {
                Ty::Model(m) => (m.clone(), owned(&owner)),
                Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => {
                    let Ty::Model(m) = &**inner else { unreachable!() };
                    (m.clone(), format!("{}.ok_or_else(|| laravel::Error::msg(\"Call to a member function {name}() on null\"))?", wrap(&owner)))
                }
                _ => return None,
            };
            let info = ctx.schema.model(&model).filter(|i| i.is_model)?;
            let Some((field, ty)) = info.field(column) else { return Some(Err(Gap::Unbound(format!("{model}::${column}")))) };
            let nullable = ty.is_opt();
            let inner_ty = match ty {
                Ty::Opt(inner) => *inner,
                other => other,
            };
            Some((|| {
                let v = ctx.expr(&amount.value, Some(&inner_ty))?;
                let v = ctx.coerce(v, &inner_ty)?;
                ctx.is_async = true;
                ctx.fallible = true;
                let op = if name == "increment" { "+" } else { "-" };
                if nullable {
                    let (key, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
                    ctx.uses.insert(ctx.schema.path(&model));
                    let column = crate::naming::rust_string(column);
                    let update = format!("laravel::db::values! {{ {column}: laravel::db::col({column}) {op} {} }}", owned(&v));
                    return Ok(value(
                        format!("{{\n    let target = {target};\n    {model}::query().filter({model}::{key}.eq(target.{key})).update_values({update}).await?;\n}}"),
                        Ty::Unit,
                    ));
                }
                let write = format!("{field} {op}= {}", owned(&v));
                Ok(value(format!("{{\n    let mut target = {target};\n    laravel::model::update!(target {{ {write} }}).await?;\n}}"), Ty::Unit))
            })())
        }
        Expr::Method(recv, name, args) if matches!(name.as_str(), "whereIn" | "whereNotIn") && matches!(args.as_slice(), [Arg { value: Expr::Str(_), .. }, _]) => {
            let [Arg { value: Expr::Str(column), .. }, list] = args.as_slice() else { return None };
            let q = ctx.expr(recv, None).ok()?;
            let Ty::Query(model) = q.ty.clone() else { return None };
            let (field, _) = ctx.schema.model(&model)?.field(column)?;
            let l = match ctx.expr(&list.value, None) {
                Ok(l) => l,
                Err(gap) => return Some(Err(gap)),
            };
            if !(matches!(l.ty, Ty::List(_)) || l.ty.to_string().starts_with("Vec<")) {
                return None;
            }
            let op = if name == "whereIn" { "is_in" } else { "is_not_in" };
            ctx.uses.insert(ctx.schema.path(&model));
            Some(Ok(V { code: format!("{}.filter({model}::{field}.{op}(&{}))", wrap(&q), l.code), ty: q.ty.clone(), atom: true, place: false }))
        }
        Expr::Method(recv, name, args) if name == "with" && !args.is_empty() => {
            let q = ctx.expr(recv, None).ok()?;
            matches!(q.ty, Ty::Query(_)).then_some(Ok(q))
        }
        Expr::Method(recv, name, args) if name == "whereHas" && args.len() == 2 => {
            let (Expr::Str(rel), Expr::Closure(c)) = (&args[0].value, &args[1].value) else { return None };
            let q = ctx.expr(recv, None).ok()?;
            let Ty::Query(model) = &q.ty else { return None };
            Some(where_has(ctx, &q, &model.clone(), rel, c))
        }
        Expr::Method(recv, name, args) if name == "pluck" && args.len() == 2 => {
            let (Expr::Str(v), Expr::Str(k)) = (&args[0].value, &args[1].value) else { return None };
            let q = ctx.expr(recv, None).ok()?;
            let Ty::Query(model) = &q.ty else { return None };
            let info = ctx.schema.model(model)?;
            let ((vf, vt), (kf, kt)) = (info.field(v)?, info.field(k)?);
            ctx.is_async = true;
            ctx.fallible = true;
            Some(Ok(value(
                format!("{}.get().await?.into_iter().map(|m| (m.{kf}, m.{vf})).collect::<indexmap::IndexMap<_, _>>()", wrap(&q)),
                Ty::Map(Box::new(kt), Box::new(vt)),
            )))
        }
        Expr::Method(recv, name, args) if name == "lockForUpdate" && args.is_empty() => {
            let q = ctx.expr(recv, None).ok()?;
            let Ty::Query(_) = &q.ty else { return None };
            Some(Ok(V { code: format!("{}.lock_for_update()", wrap(&q)), ty: q.ty.clone(), atom: true, place: false }))
        }
        Expr::Method(recv, name, args) if name == "delete" && args.is_empty() && matches!(&**recv, Expr::Method(..)) => {
            let q = ctx.expr(recv, None).ok()?;
            let Ty::Query(_) = q.ty else { return None };
            ctx.is_async = true;
            ctx.fallible = true;
            Some(Ok(value(format!("{}.delete().await?", wrap(&q)), Ty::Int("u64"))))
        }
        Expr::Method(recv, name, args) if matches!(name.as_str(), "toArray" | "all" | "values") && args.is_empty() => {
            let v = ctx.expr(recv, None).ok()?;
            (matches!(v.ty, Ty::List(_)) || v.ty.to_string().starts_with("Vec<")).then_some(Ok(v))
        }
        Expr::Method(recv, name, args) if args.is_empty() && !matches!(&**recv, Expr::Var(v) if v == "this") => {
            if name == "getMessage" {
                let Expr::Var(_) = &**recv else { return None };
                let v = ctx.expr(recv, None).ok()?;
                return (v.ty == Ty::Other("laravel::Error".into())).then(|| Ok(value(format!("{}.to_string()", v.code), Ty::Str)));
            }
            let owner = ctx.expr(recv, None).ok()?;
            let (model, base) = match &owner.ty {
                Ty::Model(model) => (model.clone(), wrap(&owner)),
                Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => {
                    let Ty::Model(model) = &**inner else { unreachable!() };
                    ctx.fallible = true;
                    (model.clone(), format!("{}.as_ref().ok_or_else(|| laravel::Error::msg(\"Call to a member function {name}() on null\"))?", wrap(&owner)))
                }
                _ => return None,
            };
            let rel = ctx.schema.model(&model)?.relation(name)?.clone();
            if rel.kind == "MorphTo" {
                return None;
            }
            let call = format!("{base}.{}()", rel.field);
            let call = if matches!(rel.kind.as_str(), "HasMany" | "HasOne" | "MorphMany" | "MorphOne" | "BelongsTo") { call } else { format!("laravel::db::Builder::clone(&{call})") };
            Some(Ok(value(call, Ty::Query(rel.related))))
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

pub(super) fn owner_clone(v: &V) -> String {
    format!("{}.clone()", v.code)
}

fn update(ctx: &mut Ctx<'_>, owner: &V, model: &str, items: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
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
        let v = ctx.insert_value(v, &ty, model, column)?;
        fields.push(format!("{rust}: {}", owned(&v)));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(format!("laravel::model::create!({} {{ {} }}).await?", wrap(owner), fields.join(", ")), Ty::Model(model.to_owned())))
}

fn where_has(ctx: &mut Ctx<'_>, q: &V, model: &str, rel: &str, c: &super::ast::Closure) -> Result<V, Gap> {
    let info = ctx.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
    let relation = info.relation(rel).ok_or_else(|| Gap::Unbound(format!("{model}::{rel}")))?.clone();
    let related = ctx.schema.model(&relation.related).ok_or_else(|| Gap::Unbound(relation.related.clone()))?.clone();
    let [param] = c.params.as_slice() else {
        return Err(Gap::Unsupported("whereHas() closure shape".into()));
    };
    let mut chain = match &c.body {
        super::ast::Body::Expr(e) => (**e).clone(),
        super::ast::Body::Block(body) => match body.as_slice() {
            [super::ast::Stmt::Expr(e) | super::ast::Stmt::Return(Some(e))] => e.clone(),
            _ => return Err(Gap::Unsupported("whereHas() closure with several statements".into())),
        },
    };
    let mut wheres = Vec::new();
    loop {
        match chain {
            Expr::Method(r, m, args) if m == "where" => {
                let [Arg { value: Expr::Str(column), .. }, val] = args.as_slice() else {
                    return Err(Gap::Unsupported("whereHas() closure that is not where() calls".into()));
                };
                wheres.push((column.clone(), val.value.clone()));
                chain = *r;
            }
            Expr::Var(v) if v == param.name && !wheres.is_empty() => break,
            _ => return Err(Gap::Unsupported("whereHas() closure that is not where() calls".into())),
        }
    }
    let mut tests = Vec::new();
    for (column, val) in wheres.iter().rev() {
        let (field, ty) = related.field(column).ok_or_else(|| Gap::Unbound(format!("{}::${column}", related.name)))?;
        let v = ctx.expr(val, Some(&ty))?;
        let v = ctx.insert_value(v, &ty, &related.name, column)?;
        tests.push(format!("{}::{field}.eq({})", related.name, owned(&v)));
    }
    ctx.uses.insert(ctx.schema.path(&related.name));
    ctx.uses.insert(ctx.schema.path(model));
    Ok(value(format!("{}.has_where({model}::{}, {})", wrap(q), relation.field, tests.join(" & ")), q.ty.clone()))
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
    let mut lines = ctx.body(body)?;
    if lines.iter().any(|l| l.contains("auth_user")) {
        captures.push("let auth_user = auth_user.cloned();".into());
        lines.insert(0, "let auth_user = auth_user.as_ref();".into());
    }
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

fn transaction(ctx: &mut Ctx<'_>, args: &[Arg]) -> Option<Result<V, Gap>> {
    let [Arg { value: Expr::Closure(closure), .. }] = args else { return None };
    let super::ast::Body::Block(body) = &closure.body else { return None };
    let (Some(super::ast::Stmt::Return(Some(result))), init) = (body.last(), &body[..body.len().saturating_sub(1)]) else { return None };
    if super::all_stmts(init).iter().any(|s| matches!(s, super::ast::Stmt::Return(_))) {
        return None;
    }
    Some((|| {
        let mut lines = ctx.body(init)?;
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for stmt in super::all_stmts(init) {
            if let super::ast::Stmt::Expr(Expr::Assign(t, _) | Expr::AssignOp(_, t, _)) = stmt
                && let Expr::Var(v) = &**t
            {
                *counts.entry(crate::naming::ident(v)).or_default() += 1;
            }
        }
        for (name, _) in counts.iter().filter(|(_, n)| **n > 1) {
            let from = format!("let {name} = ");
            if let Some(line) = lines.iter_mut().find(|l| l.contains(&from)) {
                *line = line.replacen(&from, &format!("let mut {name} = "), 1);
            }
        }
        let v = ctx.expr(result, None)?;
        ctx.is_async = true;
        ctx.fallible = true;
        let inner: Vec<String> = lines.iter().map(|l| super::super::lower::indent(l, 1)).collect();
        Ok(value(
            format!("laravel::db::transaction(async |_tx| {{\n{}\n    Ok({})\n}})\n.await?", inner.join("\n"), owned(&v)),
            v.ty.owned(),
        ))
    })())
}

fn str_pad(ctx: &mut Ctx<'_>, args: &[Arg]) -> Result<V, Gap> {
    let [text, width, Arg { value: Expr::Str(pad), .. }, Arg { value: Expr::Name(side), .. }] = args else {
        return Err(Gap::Unsupported("str_pad() without an explicit pad side".into()));
    };
    let align = match side.as_str() {
        "STR_PAD_LEFT" => '>',
        "STR_PAD_RIGHT" => '<',
        _ => return Err(Gap::Unsupported(format!("str_pad() with {side}"))),
    };
    let [fill] = pad.chars().collect::<Vec<_>>()[..] else { return Err(Gap::Unsupported("str_pad() with a multi-character pad".into())) };
    let t = ctx.expr(&text.value, None)?;
    let width = match &width.value {
        Expr::Call(f, a) if f == "config" && matches!(a.as_slice(), [_, Arg { value: Expr::Int(_), .. }]) => {
            let Expr::Int(default) = a[1].value else { unreachable!() };
            let read = ctx.expr(&Expr::Call("config".into(), vec![a[0].clone()]), None)?;
            let read = match &read.ty {
                Ty::Opt(inner) if **inner == Ty::Str => format!("{}.as_deref()", wrap(&read)),
                Ty::Opt(inner) if **inner == Ty::StrRef => wrap(&read),
                other => return Err(Gap::Untyped(format!("str_pad() width from {other}"))),
            };
            format!("{read}.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or({default})")
        }
        other => {
            let w = ctx.expr(other, Some(&Ty::Int("i64")))?;
            let w = ctx.coerce(w, &Ty::Int("i64"))?;
            format!("usize::try_from({}).unwrap_or(0)", w.code)
        }
    };
    Ok(value(format!("format!(\"{{:{fill}{align}width$}}\", {}, width = {width})", t.code), Ty::Str))
}

fn column_value(ctx: &mut Ctx<'_>, val: &Expr, ty: &Ty) -> Result<String, Gap> {
    let v = ctx.expr(val, Some(ty))?;
    let text = matches!(ty.base(), Ty::Str);
    if text && matches!(v.ty, Ty::Int(_)) {
        let s = format!("{}.to_string()", wrap(&v));
        return Ok(if ty.is_opt() { format!("Some({s})") } else { s });
    }
    let v = ctx.coerce(v, ty)?;
    Ok(owned(&v))
}

fn update_or_create(ctx: &mut Ctx<'_>, model: &str, keys: &[(Option<Expr>, Expr)], values: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
    let info = ctx.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?.clone();
    let mut filters = Vec::new();
    let mut fields = Vec::new();
    for (key, val) in keys.iter().chain(values) {
        let Some(Expr::Str(column)) = key else { return Err(Gap::Unsupported("updateOrCreate() with a computed column".into())) };
        let (rust, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
        let code = column_value(ctx, val, &ty)?;
        if keys.iter().any(|(k, _)| k.as_ref().is_some_and(|k| matches!(k, Expr::Str(c) if c == column))) {
            filters.push(format!("{model}::{rust}.eq({code})"));
        } else {
            fields.push(format!("{rust}: {code}"));
        }
    }
    ctx.uses.insert(ctx.schema.path(model));
    ctx.is_async = true;
    ctx.fallible = true;
    Ok(value(
        format!("{model}::update_or_create({}, laravel::model::create!({model} {{ {}, .. }})).await?", filters.join(" & "), fields.join(", ")),
        Ty::Model(model.to_owned()),
    ))
}

pub(super) const DRAFT_GET: &str = "__draft_get";
pub(super) const DRAFT_SET: &str = "__draft_set";

fn draft(ctx: &mut Ctx<'_>, set: bool, args: &[Arg]) -> Result<V, Gap> {
    let Some(Arg { value: Expr::Str(column), .. }) = args.first() else { return Err(Gap::Unsupported("draft access".into())) };
    if !set
        && ctx.model.field(column).is_none()
        && let Some(rel) = ctx.model.relation(column).filter(|r| r.kind == "BelongsTo").cloned()
        && let Some((key, key_ty)) = ctx.model.field(&format!("{column}_id"))
    {
        ctx.is_async = true;
        ctx.fallible = true;
        ctx.uses.insert(ctx.schema.path(&rel.related));
        let id = if key_ty.is_opt() { format!("draft.get(Self::{key}).cloned().flatten()") } else { format!("draft.get(Self::{key}).cloned()") };
        return Ok(value(
            format!("match {id} {{\n    Some(id) => {}::find(id).await?,\n    None => None,\n}}", rel.related),
            Ty::Opt(Box::new(Ty::Model(rel.related))),
        ));
    }
    let (field, ty) = ctx.model.field(column).ok_or_else(|| Gap::Unbound(format!("{}::${column}", ctx.model.name)))?;
    if !set {
        return Ok(match ty {
            Ty::Opt(_) => value(format!("draft.get(Self::{field}).cloned().flatten()"), ty),
            ty => value(format!("draft.get(Self::{field}).cloned().unwrap_or_default()"), ty),
        });
    }
    let v = ctx.expr(&args[1].value, Some(&ty))?;
    let v = ctx.coerce(v, &ty)?;
    Ok(value(format!("draft.set(Self::{field}, {})", owned(&v)), Ty::Unit))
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
