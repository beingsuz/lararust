use super::super::ast::{Arg, Expr};
use super::super::lower::{Ctx, Gap, V};
use super::super::schema::Rel;
use super::super::ty::Ty;
use super::{owned, value, wrap};

fn relation_of(ctx: &mut Ctx<'_>, recv: &Expr, name: &str) -> Option<(V, Rel)> {
    if matches!(recv, Expr::Var(v) if v == "this") {
        return None;
    }
    let owner = ctx.expr(recv, None).ok()?;
    let Ty::Model(model) = &owner.ty else { return None };
    let rel = ctx.schema.model(model)?.relation(name)?.clone();
    matches!(rel.kind.as_str(), "MorphMany" | "HasMany").then_some((owner, rel))
}

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr) -> Option<Result<V, Gap>> {
    let Expr::Method(recv, name, args) = e else { return None };
    match (name.as_str(), args.as_slice()) {
        ("lockForUpdate", []) => {
            let builder = ctx.expr(recv, None).ok()?;
            let Ty::Query(_) = builder.ty else { return None };
            Some(Ok(V { code: format!("{}\n    .lock_for_update()", builder.code), ..builder }))
        }
        ("delete", []) => {
            let builder = ctx.expr(recv, None).ok()?;
            let Ty::Query(_) = builder.ty else { return None };
            ctx.is_async = true;
            ctx.fallible = true;
            Some(Ok(value(format!("{}.delete().await?", wrap(&builder)), Ty::Int("u64"))))
        }
        ("updateOrCreate" | "create", _) => {
            let Expr::Method(owner, relation, rel_args) = &**recv else { return None };
            if !rel_args.is_empty() {
                return None;
            }
            let (owner, rel) = relation_of(ctx, owner, relation)?;
            Some(write(ctx, name, &owner, &rel, args))
        }
        (_, []) => {
            let (owner, rel) = relation_of(ctx, recv, name)?;
            ctx.uses.insert(ctx.schema.path(&rel.related));
            Some(Ok(value(format!("{}.{}()", wrap(&owner), rel.field), Ty::Query(rel.related))))
        }
        _ => None,
    }
}

fn columns(ctx: &mut Ctx<'_>, related: &str, arg: Option<&Arg>) -> Result<Vec<(String, V)>, Gap> {
    let Some(Arg { value: Expr::Array(items), .. }) = arg else { return Err(Gap::Untyped("relation write with computed attributes".into())) };
    let mut out = Vec::new();
    for (k, v) in items {
        let Some(Expr::Str(column)) = k else { return Err(Gap::Untyped("relation write with a computed column".into())) };
        let info = ctx.schema.model(related).ok_or_else(|| Gap::Unbound(related.to_owned()))?;
        let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{related}::${column}")))?;
        let lowered = ctx.expr(v, Some(&ty))?;
        let lowered = match (&lowered.ty, &ty) {
            (Ty::Opt(inner), t) if **inner == *t && t.is_str() => value(format!("{}.unwrap_or_default()", owned(&lowered)), t.clone()),
            (Ty::Opt(inner), t) if **inner == Ty::StrRef && *t == Ty::Str => value(format!("{}.unwrap_or_default().to_owned()", wrap(&lowered)), Ty::Str),
            _ => ctx.insert_value(lowered, &ty, related, column)?,
        };
        out.push((field, lowered));
    }
    Ok(out)
}

fn write(ctx: &mut Ctx<'_>, method: &str, owner: &V, rel: &Rel, args: &[Arg]) -> Result<V, Gap> {
    let related = rel.related.clone();
    ctx.is_async = true;
    ctx.fallible = true;
    if method == "create" {
        let fields = columns(ctx, &related, args.first())?;
        let fields: Vec<String> = fields.iter().map(|(f, v)| format!("{f}: {}", owned(v))).collect();
        return Ok(value(
            format!("laravel::model::create!({}.{}() {{ {} }}).await?", wrap(owner), rel.field, fields.join(", ")),
            Ty::Model(related),
        ));
    }
    let Ty::Model(owner_model) = &owner.ty else { return Err(Gap::Untyped("relation owner".into())) };
    ctx.uses.insert(ctx.schema.path(&related));
    let mut condition = if rel.kind == "MorphMany" {
        let morph = ctx
            .schema
            .model(&related)
            .and_then(|i| i.relations.values().find(|r| r.kind == "MorphTo").map(|r| r.field.clone()))
            .ok_or_else(|| Gap::Unbound(format!("{related} morph_to descriptor")))?;
        let owner_ref = if owner.place { format!("&{}", owner.code) } else { format!("&{}", wrap(owner)) };
        ctx.uses.insert("laravel::model::MorphRelation as _".into());
        vec![format!("{related}::{morph}.is::<{owner_model}>({owner_ref})")]
    } else {
        let owner_info = ctx.schema.model(owner_model).ok_or_else(|| Gap::Unbound(owner_model.clone()))?;
        let (key, _) = owner_info.field(&owner_info.key).ok_or_else(|| Gap::Unbound(format!("{owner_model} key")))?;
        let fk = format!("{}_id", crate::naming::snake(owner_model));
        let (fk_field, _) = ctx
            .schema
            .model(&related)
            .and_then(|i| i.field(&fk))
            .ok_or_else(|| Gap::Unbound(format!("{related}::${fk}")))?;
        vec![format!("{related}::{fk_field}.eq({}.{key})", wrap(owner))]
    };
    for (f, v) in columns(ctx, &related, args.first())? {
        condition.push(format!("{related}::{f}.eq({})", owned(&v)));
    }
    let fields = columns(ctx, &related, args.get(1))?;
    let fields: Vec<String> = fields.iter().map(|(f, v)| format!("{f}: {}", owned(v))).collect();
    Ok(value(
        format!(
            "{related}::update_or_create({}, laravel::model::create!({related} {{ {}, .. }})).await?",
            condition.join(" & "),
            fields.join(", ")
        ),
        Ty::Model(related),
    ))
}
