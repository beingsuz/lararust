use super::super::ast::Expr;
use super::super::lower::Gap;
use super::super::schema::Schema;
use super::super::ty::Ty;
use super::super::views::context::T;
use super::class::{LwClass, Prop};

pub enum Wire {
    Ready(&'static str),
    Pending(&'static str),
}

pub const CLASSES: &[(&str, Wire)] = &[
    ("Illuminate\\Database\\Eloquent\\Collection", Wire::Pending("an Eloquent Collection property; the generator does not bind it to livewire::Records yet")),
    ("Illuminate\\Support\\Collection", Wire::Pending("a support Collection property, which has no wire type")),
    ("Carbon\\Carbon", Wire::Pending("a Carbon property; the generator does not bind it to the runtime date wire types yet")),
    ("Illuminate\\Support\\Carbon", Wire::Pending("a Carbon property; the generator does not bind it to the runtime date wire types yet")),
    ("App\\Classes\\Price", Wire::Pending("a Price property; the generator does not emit the livewire::synth::Synth impl yet")),
    ("Livewire\\Features\\SupportFileUploads\\TemporaryUploadedFile", Wire::Pending("a file upload property; the generator does not bind it to TemporaryUpload yet")),
];

pub const TRAITS: &[(&str, Wire)] = &[
    ("Livewire\\WithPagination", Wire::Ready("pagination")),
    ("Livewire\\Features\\SupportPagination\\WithPagination", Wire::Ready("pagination")),
    ("Livewire\\WithFileUploads", Wire::Pending("WithFileUploads; the generator does not bind uploads to TemporaryUpload yet")),
    ("Livewire\\Features\\SupportFileUploads\\WithFileUploads", Wire::Pending("WithFileUploads; the generator does not bind uploads to TemporaryUpload yet")),
    ("App\\Traits\\Captchable", Wire::Ready("captcha")),
    ("App\\Livewire\\Traits\\Disabled", Wire::Ready("disabled")),
    ("App\\Livewire\\Traits\\HasNotifications", Wire::Ready("notifications")),
];

#[derive(Debug, Clone)]
pub struct Typed {
    pub ty: Ty,
    pub rust: String,
    pub view: Option<T>,
    pub default: Option<String>,
}

pub fn prop(schema: &Schema, class: &LwClass, prop: &Prop, assigned: bool) -> Result<Typed, Gap> {
    if prop.ty.is_none() && matches!(prop.default, None | Some(Expr::Null)) && !assigned {
        return Ok(Typed { ty: Ty::Opt(Box::new(Ty::Str)), rust: "Option<String>".into(), view: Some(T::Opt(Box::new(T::Str))), default: None });
    }
    let declared = prop.ty.as_deref().map(str::trim);
    let (nullable, base) = match declared {
        Some(t) if t.starts_with('?') => (true, Some(&t[1..])),
        other => (false, other),
    };
    let (ty, view) = match base {
        Some("string") => (Ty::Str, T::Str),
        Some("bool") => (Ty::Bool, T::Bool),
        Some("int") => (Ty::Int("i64"), T::Int),
        Some("float") => (Ty::Float, T::Float),
        Some("array") => return Err(Gap::Untyped(format!("array property ${} without a typed element", prop.name))),
        Some(t) if t.contains('|') => return Err(Gap::Untyped(format!("union-typed property ${}", prop.name))),
        Some(t) => {
            let fqcn = super::class::resolve(&class.class, t);
            if let Some((_, wire)) = CLASSES.iter().find(|(c, _)| *c == fqcn) {
                return Err(match wire {
                    Wire::Pending(reason) => Gap::Unsupported(format!("${} is {reason}", prop.name)),
                    Wire::Ready(_) => Gap::Unsupported(format!("${} of {fqcn}", prop.name)),
                });
            }
            if let Some(model) = schema.by_fqcn.get(&fqcn).and_then(|k| schema.model(k)).filter(|m| m.is_model) {
                if nullable {
                    return Err(Gap::Unsupported(format!("${} holds an optional model", prop.name)));
                }
                return Ok(Typed { ty: Ty::Model(model.name.clone()), rust: format!("livewire::Record<{}>", schema.path(&model.name)), view: Some(T::Model(model.name.clone(), 0)), default: None });
            }
            return Err(Gap::Unbound(format!("property type {fqcn} of ${}", prop.name)));
        }
        None => match &prop.default {
            Some(Expr::Str(_)) => (Ty::Str, T::Str),
            Some(Expr::Bool(_)) => (Ty::Bool, T::Bool),
            Some(Expr::Int(_)) => (Ty::Int("i64"), T::Int),
            Some(Expr::Float(_)) => (Ty::Float, T::Float),
            _ => return Err(Gap::Untyped(format!("untyped property ${}", prop.name))),
        },
    };
    let (ty, view) = if nullable { (Ty::Opt(Box::new(ty)), T::Opt(Box::new(view))) } else { (ty, view) };
    let rust = ty.to_string();
    let default = match (&prop.default, &ty) {
        (None | Some(Expr::Null), _) => None,
        (Some(Expr::Str(s)), Ty::Str) if s.is_empty() => None,
        (Some(Expr::Str(s)), Ty::Str) => Some(format!("{}.to_owned()", crate::naming::rust_string(s))),
        (Some(Expr::Str(s)), Ty::Opt(_)) => Some(format!("Some({}.to_owned())", crate::naming::rust_string(s))),
        (Some(Expr::Bool(false)), Ty::Bool) | (Some(Expr::Int(0)), Ty::Int(_)) => None,
        (Some(Expr::Bool(b)), Ty::Bool) => Some(b.to_string()),
        (Some(Expr::Int(i)), Ty::Int(_)) => Some(i.to_string()),
        (Some(Expr::Int(i)), Ty::Float) => Some(format!("{i}.0")),
        (Some(Expr::Float(f)), Ty::Float) => Some(format!("{f:?}")),
        (Some(Expr::Bool(b)), Ty::Opt(_)) => Some(format!("Some({b})")),
        (Some(Expr::Int(i)), Ty::Opt(_)) => Some(format!("Some({i})")),
        (Some(other), _) => return Err(Gap::Untyped(format!("default {other:?} of ${}", prop.name))),
    };
    Ok(Typed { ty, rust, view: Some(view), default })
}
