use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::super::ast::{Arg, Expr, Method, Stmt};
use super::super::lower::{Ctx, Gap, ParamInfo, V, indent};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use super::super::views::context::T;
use super::class::{Func, LwClass, Vis};
use super::hook::{Callable, Livewire, State};
use super::view::{Root, Views};
use super::{rules, types};
use crate::naming::{ident, rust_string, snake};

pub struct Unit {
    pub ambient: super::super::views::context::Tree,
    pub records: BTreeSet<String>,
    pub rust: String,
    pub module: String,
    pub code: String,
    pub templates: BTreeMap<String, String>,
    pub layout: Layout,
    pub notes: BTreeSet<String>,
    pub lines: usize,
    pub synths: BTreeSet<String>,
    pub record_fields: Vec<(String, String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub title: Option<String>,
    pub sidebar: bool,
    pub computed: Vec<(String, Expr)>,
}

const SKIPPED: &[&str] = &["notify", "bootHasNotifications", "bootDisabled", "paginationView", "exception", "turnstile", "hcaptcha", "recaptchaV2", "recaptchaV3"];
const HOOKS: &[&str] = &["mount", "boot", "booted", "hydrate", "dehydrate", "updating", "updated", "rendering", "rendered"];

pub fn pascal(name: &str) -> String {
    name.split(['.', '-', '_', ':', '\\'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

pub fn livewire_name(fqcn: &str) -> String {
    let rest = fqcn.strip_prefix("App\\Livewire\\").unwrap_or(fqcn);
    let name = rest.split('\\').map(|s| snake(s).replace('_', "-")).collect::<Vec<_>>().join(".");
    match name.strip_suffix(".index") {
        Some(stripped) => stripped.to_owned(),
        None => name,
    }
}

struct Field {
    php: String,
    rust: String,
    typed: types::Typed,
    public: bool,
    attrs: Vec<String>,
    rules: Vec<String>,
}

pub struct Flow {
    pub is_async: bool,
    pub params: Vec<(String, String)>,
}

pub struct Env<'a> {
    pub senders: &'a BTreeMap<String, Vec<String>>,
    pub route_keys: &'a BTreeMap<String, String>,
    pub policies: &'a BTreeMap<String, String>,
    pub signatures: &'a BTreeMap<String, super::super::lower::Signature>,
    pub auth: &'a BTreeMap<String, Flow>,
    pub numbers: &'a BTreeMap<String, i64>,
    pub schema: &'a Schema,
    pub views: &'a Views<'a>,
    pub listened: &'a BTreeSet<String>,
    pub validation: Option<&'a super::properties::Validation>,
    pub rule_keys: &'a [String],
    pub actions: &'a BTreeMap<String, super::hook::Action>,
    pub class: Option<&'a super::super::ast::Class>,
    pub uploads: &'a BTreeMap<String, String>,
    pub synths: &'a BTreeMap<String, super::synths::Synth>,
}

fn dynamic_locals(class: &LwClass) -> LwClass {
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for func in &class.funcs {
        super::super::extensions::walk_exprs(&func.method.body, &mut |e| {
            if let Expr::Prop(this, name, _) = e
                && matches!(&**this, Expr::Var(v) if v == "this")
                && !class.props.iter().any(|p| p.name == *name)
                && class.func(name).is_none()
            {
                owners.entry(name.clone()).or_default().insert(func.method.name.clone());
            }
        });
    }
    let locals: BTreeSet<String> = owners.into_iter().filter(|(_, funcs)| funcs.len() == 1).map(|(name, _)| name).collect();
    let mut out = class.clone();
    for func in &mut out.funcs {
        func.method.body = super::super::extensions::map_stmts(&func.method.body, &mut |e| match e {
            Expr::Prop(this, name, _) if matches!(&**this, Expr::Var(v) if v == "this") && locals.contains(name) => Some(Expr::Var(name.clone())),
            _ => None,
        });
    }
    out
}

pub fn component(outer: &Env<'_>, class: &LwClass) -> Result<Unit, Gap> {
    let class = &dynamic_locals(class);
    let mut ruleset = match class.func("rules") {
        Some(func) => super::properties::rule_set(&func.method.body)?,
        None => super::properties::RuleSet::default(),
    };
    ruleset.labelled = class.func("validationAttributes").is_some_and(|f| format!("{:?}", f.method.body).contains("\"getAttributesForProperties\""));
    let validation = super::properties::Validation { order: ruleset.order.clone(), properties: ruleset.properties };
    let rule_keys: Vec<String> = ruleset.order.clone();
    let uploads = super::uploads::fields(class)?;
    let env = &Env { validation: ruleset.dynamic().then_some(&validation), rule_keys: &rule_keys, class: Some(&class.class), uploads: &uploads, ..*outer };
    let name = livewire_name(&class.fqcn);
    let rust = pascal(&name);
    let mut notes = BTreeSet::new();
    if !class.extends("Component") {
        return Err(Gap::Unsupported(format!("{} does not extend a Livewire component", class.fqcn)));
    }
    let with_properties = class.extends("ComponentWithProperties");
    let mut pagination = false;
    for t in &class.traits {
        match types::TRAITS.iter().find(|(name, _)| name == t) {
            Some((_, types::Wire::Pending(reason))) => return Err(Gap::Unsupported(reason.to_string())),
            Some((_, types::Wire::Ready("pagination"))) => pagination = true,
            Some(_) => {}
            None => return Err(Gap::Unbound(format!("trait {t}"))),
        }
    }
    let mut fields = Vec::new();
    let mut to_infer = Vec::new();
    let mut synthetic = BTreeSet::new();
    let mut inferred_records: Vec<String> = Vec::new();
    for prop in &class.props {
        let marker = format!("Prop(Var(\"this\"), \"{}\"", prop.name);
        let assigned = class.funcs.iter().any(|f| {
            let text = format!("{:?}", f.method.body);
            text.contains(&format!("Assign({marker}")) || text.contains(&format!("Assign(Index({marker}"))
        });
        let upload = (env.uploads.contains_key(&prop.name) && prop.ty.as_deref() == Some("array")).then(|| types::Typed {
            ty: Ty::List(Box::new(Ty::Other(super::uploads::TY.into()))),
            rust: format!("Vec<{}>", super::uploads::TY),
            view: None,
            default: None,
        });
        let typed = match upload.or_else(|| super::properties::typed(env.schema, class, prop)).map_or_else(|| types::prop(env.schema, class, prop, assigned), Ok) {
            Ok(typed) if prop.ty.is_none() && typed.rust == "Option<String>" && render_view(class).is_some_and(|view| env.views.binds_checkbox(&view, &prop.name)) => {
                notes.insert(format!("{name}: untyped ${} is a checkbox set from the browser, so it is typed Option<bool>", prop.name));
                types::Typed { ty: Ty::Opt(Box::new(Ty::Bool)), rust: "Option<bool>".into(), view: Some(T::Opt(Box::new(T::Bool))), default: None }
            }
            Ok(typed) => {
                if prop.ty.is_none() && typed.rust == "Option<String>" {
                    notes.insert(format!("{name}: untyped ${} is only set from the browser or mount parameters, so it is typed Option<String>", prop.name));
                }
                typed
            }
            Err(gap) if assigned && (gap.detail().starts_with("untyped property") || gap.detail().starts_with("array property")) => {
                to_infer.push(prop.name.clone());
                types::Typed { ty: Ty::Infer, rust: String::new(), view: None, default: None }
            }
            Err(gap) if prop.vis != Vis::Public => {
                notes.insert(format!("{name}: private ${} left out: {}", prop.name, gap.detail()));
                continue;
            }
            Err(gap) => return Err(gap),
        };
        let mut attrs = Vec::new();
        let field_rust = ident(&snake(&prop.name));
        if field_rust.trim_start_matches("r#") != prop.name {
            attrs.push(format!("rename = {}", rust_string(&prop.name)));
        }
        if prop.vis != Vis::Public {
            attrs.push("skip".into());
        }
        let mut url = None;
        for attr in &prop.attrs {
            match attr.name.as_str() {
                "Locked" => attrs.push("locked".into()),
                "Url" => url = Some(url_attr(attr, prop.ty.as_deref().is_some_and(|t| t.starts_with('?')))?),
                "Validate" => {}
                other => return Err(Gap::Unsupported(format!("#[{other}] on ${}", prop.name))),
            }
        }
        if let Some(url) = url {
            attrs.push(url);
        }
        fields.push(Field { php: prop.name.clone(), rust: field_rust, typed, public: prop.vis == Vis::Public, attrs, rules: Vec::new() });
    }
    let names: Vec<String> = fields.iter().map(|f| f.php.clone()).collect();
    let mut rule_sources: Vec<(String, Expr)> = Vec::new();
    for prop in &class.props {
        for attr in prop.attrs.iter().filter(|a| a.name == "Validate") {
            match attr.args.first().map(|a| &a.value) {
                Some(rule @ Expr::Str(_)) => rule_sources.push((prop.name.clone(), rule.clone())),
                Some(Expr::Array(items)) => {
                    for (k, v) in items {
                        let Some(Expr::Str(key)) = k else { return Err(Gap::Untyped(format!("#[Validate] keys on ${}", prop.name))) };
                        rule_sources.push((key.clone(), v.clone()));
                    }
                }
                _ => return Err(Gap::Untyped(format!("#[Validate] on ${}", prop.name))),
            }
        }
    }
    let realtime: Vec<String> = rule_sources.iter().map(|(f, _)| f.clone()).collect();
    rule_sources.extend(ruleset.fixed.iter().cloned());
    rule_sources.retain(|(key, _)| !super::uploads::is_upload_rule(key, env.uploads));
    for (key, rule) in &rule_sources {
        let field = fields.iter_mut().find(|f| f.php == *key).ok_or_else(|| Gap::Unsupported(format!("validation rules for {key}, which is not a property")))?;
        let parsed = rules::parse(rule)?;
        field.rules.extend(rules::attribute(key, &field.typed.ty, &parsed, &names)?);
    }
    let validatable = fields.iter().any(|f| !f.rules.is_empty()) || ruleset.dynamic();
    let mut info = ModelInfo { name: rust.clone(), dir: "app/Livewire".into(), ..Default::default() };
    for f in fields.iter().filter(|f| !matches!(f.typed.ty, Ty::Model(_))) {
        info.fields.insert(f.php.clone(), (f.rust.clone(), f.typed.ty.clone()));
    }
    let mut records: Vec<Rec> = fields.iter().filter_map(|f| match &f.typed.ty {
        Ty::Model(model) => Some(Rec { php: f.php.clone(), rust: f.rust.clone(), model: model.clone() }),
        _ => None,
    }).collect();
    info.aliases = super::super::classes::aliases(&class.class, env.schema);
    info.declared.extend(class.props.iter().filter(|p| p.ty.as_deref().is_some_and(|t| !t.starts_with('?'))).map(|p| format!("prop:{}", p.name)));
    let defaults: BTreeMap<String, String> = fields
        .iter()
        .map(|f| (f.php.clone(), f.typed.default.clone().unwrap_or_else(|| "Default::default()".into())))
        .collect();
    let mut callables: BTreeMap<String, Callable> = BTreeMap::new();
    let mut methods: BTreeMap<String, String> = BTreeMap::new();
    let state = RefCell::new(State::default());
    let pending: Vec<&Func> = class
        .funcs
        .iter()
        .filter(|f| !SKIPPED.contains(&f.method.name.as_str()) && !matches!(f.method.name.as_str(), "render" | "rules" | "validationAttributes" | "captcha"))
        .filter(|f| !(with_properties && f.origin == super::properties::BASE))
        .collect();
    if !to_infer.is_empty() {
        let probe = RefCell::new(State { probing: true, ..State::default() });
        let silent = |name: &str| {
            let fqcn = super::class::resolve(&class.class, name);
            !fqcn.starts_with("App\\") && !env.listened.contains(&fqcn)
        };
        let mut probe_info = info.clone();
        let mut inferred = Vec::new();
        for _ in 0..2 {
            let mut known: BTreeMap<String, Callable> = BTreeMap::new();
            let mut left = pending.clone();
            loop {
                let before = left.len();
                left.retain(|func| match lower(env, &probe_info, func, &silent, &known, &defaults, validatable, &probe, &records) {
                    Ok((_, callable)) => {
                        known.insert(func.method.name.clone(), callable);
                        false
                    }
                    Err(_) => true,
                });
                if left.is_empty() || left.len() == before {
                    break;
                }
            }
            let round = std::mem::take(&mut probe.borrow_mut().inferred);
            let typed_before: BTreeSet<&String> = round.iter().map(|(f, _)| f).collect();
            inferred.retain(|(f, _)| !typed_before.contains(f));
            inferred.extend(round);
            let mut learned = false;
            for php in &to_infer {
                let mut types: Vec<&Ty> = inferred.iter().filter(|(f, t)| f == php && *t != Ty::Infer && !matches!(t, Ty::Opt(inner) if **inner == Ty::Infer)).map(|(_, t)| t).collect();
                types.dedup();
                let scalar = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Str | Ty::Bool | Ty::Decimal | Ty::Float);
                let unset = class.props.iter().any(|p| p.name == *php && matches!(p.default, None | Some(Expr::Null)));
                let learn = match types.as_slice() {
                    [ty @ (Ty::List(_) | Ty::Models(_))] => Some((*ty).clone()),
                    [ty] if unset && scalar(ty) => Some(Ty::Opt(Box::new((*ty).clone()))),
                    _ => None,
                };
                if let Some(ty) = learn
                    && probe_info.fields.get(php).is_none_or(|(_, t)| *t != ty)
                {
                    let rust = probe_info.fields.get(php).map_or_else(|| ident(&snake(php)), |(r, _)| r.clone());
                    probe_info.fields.insert(php.clone(), (rust, ty));
                    learned = true;
                }
            }
            if !learned {
                break;
            }
        }
        for php in &to_infer {
            let seen: Vec<Ty> = inferred.iter().filter(|(f, _)| f == php).map(|(_, t)| t.clone()).collect();
            let null = seen.iter().any(|t| matches!(t, Ty::Opt(inner) if **inner == Ty::Infer));
            let mut concrete: Vec<Ty> = seen.into_iter().filter(|t| !matches!(t, Ty::Opt(inner) if **inner == Ty::Infer) && *t != Ty::Infer).map(|t| if t == Ty::StrRef { Ty::Str } else { t }).collect();
            concrete.dedup();
            let prop = class.props.iter().find(|p| p.name == *php).ok_or_else(|| Gap::Untyped(format!("untyped property ${php}")))?;
            let [ty] = concrete.as_slice() else { return Err(Gap::Untyped(format!("untyped property ${php}, assigned {} types", concrete.len()))) };
            let bound = render_view(class).is_some_and(|view| env.views.binds(&view, php));
            if bound && let Ty::Model(model) = ty.base() {
                let input = Ty::Other(format!("livewire::Input<{}>", env.schema.path(model)));
                notes.insert(format!("{name}: ${php} holds browser text or a {model} record, typed livewire::Input"));
                let field = fields.iter_mut().find(|f| f.php == *php).ok_or_else(|| Gap::Untyped(format!("untyped property ${php}")))?;
                field.typed = types::Typed { rust: input.to_string(), view: Some(T::Opt(Box::new(T::Model(model.clone(), 0)))), ty: input.clone(), default: None };
                if let Some(entry) = info.fields.get_mut(php) {
                    entry.1 = input;
                }
                continue;
            }
            let collection = matches!(ty, Ty::List(_) | Ty::Map(..) | Ty::Models(_));
            let record = !null && matches!(ty, Ty::Model(m) if env.schema.model(m).is_some_and(|i| i.is_model));
            let ty = if collection || record || ty.is_opt() || (!null && !matches!(prop.default, None | Some(Expr::Null))) { ty.clone() } else { Ty::Opt(Box::new(ty.clone())) };
            notes.insert(format!("{name}: untyped ${php} is typed {ty} from its assignments"));
            let field = fields.iter_mut().find(|f| f.php == *php).ok_or_else(|| Gap::Untyped(format!("untyped property ${php}")))?;
            let rust = match ty.base() {
                Ty::Model(model) if env.synths.contains_key(model) => {
                    synthetic.insert(model.clone());
                    info.wrapped.insert(php.clone(), "livewire::Synthetic::new".into());
                    let wrapped = format!("livewire::Synthetic<{}>", env.schema.path(model));
                    if ty.is_opt() { format!("Option<{wrapped}>") } else { wrapped }
                }
                Ty::Model(model) if !ty.is_opt() && env.schema.model(model).is_some_and(|m| m.is_model) => {
                    info.wrapped.insert(php.clone(), "livewire::Record::new".into());
                    inferred_records.push(php.clone());
                    format!("livewire::Record<{}>", env.schema.path(model))
                }
                Ty::Models(model) => {
                    info.wrapped.insert(php.clone(), "livewire::Records::from".into());
                    format!("livewire::Records<{}>", env.schema.path(model))
                }
                Ty::List(inner) if matches!(&**inner, Ty::Model(m) if env.schema.model(m).is_some_and(|i| i.is_model)) => {
                    let Ty::Model(model) = &**inner else { unreachable!() };
                    info.wrapped.insert(php.clone(), "livewire::RecordList::from".into());
                    format!("livewire::RecordList<{}>", env.schema.path(model))
                }
                _ => ty.to_string(),
            };
            let view = match &ty {
                Ty::Models(model) => Some(T::List(Box::new(T::Model(model.clone(), 0)))),
                Ty::List(inner) if matches!(&**inner, Ty::Model(_)) => {
                    let Ty::Model(model) = &**inner else { unreachable!() };
                    Some(T::List(Box::new(T::Model(model.clone(), 0))))
                }
                Ty::Model(model) => Some(T::Model(model.clone(), 0)),
                other => T::from_ty(other),
            };
            field.typed = types::Typed { rust, view, ty: ty.clone(), default: None };
            if let Some(entry) = info.fields.get_mut(php) {
                entry.1 = ty;
            }
        }
    }
    for php in &inferred_records {
        if let Some(field) = fields.iter().find(|f| f.php == *php)
            && let Ty::Model(model) = &field.typed.ty
        {
            records.push(Rec { php: field.php.clone(), rust: field.rust.clone(), model: model.clone() });
        }
    }
    let mut remaining = pending.clone();
    let mut last_gap = None;
    loop {
        let before = remaining.len();
        let mut next = Vec::new();
        for func in remaining {
            let silent = |name: &str| {
                let fqcn = super::class::resolve(&class.class, name);
                !fqcn.starts_with("App\\") && !env.listened.contains(&fqcn)
            };
            let flow_key = format!("{}_{}", snake(&class.class.name), snake(&func.method.name));
            let flow = env.auth.get(&flow_key).filter(|_| class.fqcn.starts_with("App\\Livewire\\Auth\\"));
            let lowered = match flow {
                Some(flow) => delegate(env, &info, func, &flow_key, flow, &silent, &callables, &defaults, validatable, &state, &records),
                None => lower(env, &info, func, &silent, &callables, &defaults, validatable, &state, &records),
            };
            match lowered {
                Ok((code, callable)) => {
                    callables.insert(func.method.name.clone(), callable);
                    methods.insert(func.method.name.clone(), code);
                }
                Err(gap) => {
                    last_gap = Some((func.method.name.clone(), gap));
                    next.push(func);
                }
            }
        }
        remaining = next;
        if remaining.is_empty() || remaining.len() == before {
            break;
        }
    }
    if let Some((method, gap)) = last_gap.filter(|_| !remaining.is_empty()) {
        return Err(prefix(gap, &format!("{method}()")));
    }
    let render = class.func("render").ok_or_else(|| Gap::Unsupported("no render()".into()))?;
    let (prefix_stmts, view_name, data, layout) = render_parts(&render.method)?;
    let mut roots: Vec<Root> = Vec::new();
    let mut this_names = BTreeSet::new();
    for f in &fields {
        if let Some(view_ty) = &f.typed.view {
            let arg = match &f.typed.ty {
                Ty::Other(t) if t.starts_with("livewire::Input<") => format!("self.{}.record()", f.rust),
                Ty::Model(_) => format!("self.{}.get().ok_or_else(|| laravel::abort(404))?", f.rust),
                Ty::Models(_) => format!("self.{}.all()", f.rust),
                Ty::List(inner) if matches!(&**inner, Ty::Model(_)) => format!("&self.{}", f.rust),
                Ty::Int(kind) if *kind != "i64" => format!("self.{} as i64", f.rust),
                Ty::Opt(inner) if matches!(&**inner, Ty::Int(kind) if *kind != "i64") => format!("self.{}.map(|v| v as i64)", f.rust),
                ty if ty.is_copy() => format!("self.{}", f.rust),
                _ => format!("self.{}.clone()", f.rust),
            };
            roots.push(Root { php: f.php.clone(), ty: view_ty.clone(), arg });
            this_names.insert(f.php.clone());
        }
    }
    roots.push(Root { php: "authUser".into(), ty: T::Opt(Box::new(T::Model("User".into(), 0))), arg: "auth_user".into() });
    if env.views.uses_cart_items(&view_name) {
        roots.push(Root { php: "cartItems".into(), ty: T::List(Box::new(T::Model("CartItem".into(), 0))), arg: "&crate::classes::CartClass::items(cx.request()).await?".into() });
    }
    for func in class.funcs.iter().filter(|f| computed(f)) {
        let Some(callable) = callables.get(&func.method.name) else { continue };
        let call = format!("self.{}(cx).await?", callable.rust);
        let (ty, arg) = match &callable.ret {
            Ty::Models(model) => (T::List(Box::new(T::Model(model.clone(), 0))), format!("&{call}")),
            Ty::Model(model) => (T::Model(model.clone(), 0), format!("&{call}")),
            other => match T::from_ty(other) {
                Some(t) => (t, format!("(*{call}).clone()")),
                None => return Err(Gap::Untyped(format!("#[Computed] {}() of type {other} in the view", func.method.name))),
            },
        };
        roots.push(Root { php: func.method.name.clone(), ty, arg });
        this_names.insert(func.method.name.clone());
    }
    let mut paginated = BTreeSet::new();
    let mut extra_values = Vec::new();
    let mut render_data = data.clone();
    render_data.extend(layout.computed.iter().map(|(k, e)| (format!("__layout_{k}"), e.clone())));
    let lowered = lower_render(env, &info, &prefix_stmts, &render_data, &callables, &defaults, validatable, &state, pagination, &records)?;
    let (layout_values, view_values): (Vec<_>, Vec<_>) = lowered.values.clone().into_iter().partition(|(k, _, _)| k.starts_with("__layout_"));
    let lowered = LoweredRender { values: view_values, ..lowered };
    let render_uses_user = lowered.ambient;
    let dynamic_items = if ruleset.dynamic() { dynamic_rules(env, &info, &ruleset, &fields, &names, &callables, &defaults, &state, &records)? } else { Vec::new() };
    let mut render_lines = lowered.lines;
    for (key, code, value_ty) in &lowered.values {
        let local = ident(&snake(key));
        render_lines.push(format!("let {local} = {code};"));
        let (ty, arg) = match value_ty {
            Ty::Other(t) if t.starts_with("laravel::db::Paginated<") => {
                let model = t.trim_start_matches("laravel::db::Paginated<").trim_end_matches('>').rsplit("::").next().unwrap_or_default().to_owned();
                paginated.insert(key.clone());
                let links = super::view::links_var(key);
                render_lines.push(format!("let {links} = livewire::Links::new({local}.current_page(), {local}.per_page(), {local}.total());"));
                extra_values.push(links);
                (T::List(Box::new(T::Model(model, 0))), format!("{local}.items()"))
            }
            Ty::Models(model) => (T::List(Box::new(T::Model(model.clone(), 0))), format!("&{local}")),
            Ty::List(inner) if matches!(&**inner, Ty::Model(_)) => {
                let Ty::Model(model) = &**inner else { unreachable!() };
                (T::List(Box::new(T::Model(model.clone(), 0))), format!("&{local}"))
            }
            Ty::Model(model) => (T::Model(model.clone(), 0), format!("&{local}")),
            other => {
                let t = T::from_ty(other).ok_or_else(|| Gap::Untyped(format!("view data {key} of type {other}")))?;
                (t, local.clone())
            }
        };
        roots.push(Root { php: key.clone(), ty, arg });
    }
    let property_names: BTreeSet<String> = fields.iter().map(|f| f.php.clone()).collect();
    let lowerer = |e: &Expr, bound: Option<(&str, &str)>| -> Result<super::super::views::expr::Lowering, Gap> {
        match bound {
            None => {
                let stmt = Stmt::Expr(e.clone());
                let mapped = super::super::extensions::map_stmts(std::slice::from_ref(&stmt), &mut |x| match x {
                    Expr::Var(v) if property_names.contains(v) => Some(Expr::Prop(Box::new(Expr::Var("this".into())), v.clone(), false)),
                    _ => None,
                });
                let Some(Stmt::Expr(e)) = mapped.into_iter().next() else { return Err(Gap::Unsupported("view expression".into())) };
                let lowered = lower_render(env, &info, &[], &[("value".into(), e)], &callables, &defaults, validatable, &state, false, &records)?;
                let ambient = |l: &str| matches!(l, "let request = cx.request();" | "let session = cx.request().session().ok();");
                let reads: Vec<&String> = lowered.lines.iter().filter(|l| !ambient(l)).collect();
                if reads.iter().any(|l| !(l.starts_with("let ") && l.contains(" = self.") && l.ends_with(".get().ok_or_else(|| laravel::abort(404))?;"))) {
                    return Err(Gap::Unsupported("a view expression that needs statements".into()));
                }
                let (_, code, ty) = lowered.values.into_iter().next().ok_or_else(|| Gap::Unsupported("view expression".into()))?;
                let code = if reads.is_empty() { code } else { format!("{{ {} {code} }}", reads.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(" ")) };
                Ok(null_tolerant(owned_lowering(code, ty, false)))
            }
            Some((var, model)) => {
                let model_info = env.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
                let params = vec![ParamInfo { php: var.to_owned(), rust: "m".into(), ty: Ty::Model(model.to_owned()), refined: false }];
                let body = [Stmt::Expr(e.clone())];
                let mut ctx = Ctx::new(env.schema, model_info, env.signatures, true, params, None, &body);
                ctx.is_async = true;
                ctx.fallible = true;
                let v = ctx.expr(e, None)?;
                if ctx.ambient_request || !ctx.hoisted.is_empty() {
                    return Err(Gap::Unsupported("a view expression that reads the request".into()));
                }
                state.borrow_mut().uses.extend(ctx.uses.iter().cloned());
                Ok(null_tolerant(owned_lowering(v.code, v.ty, ctx.ambient_session)))
            }
        }
    };
    let converted = env.views.convert(&view_name, &roots, &this_names, &paginated, Some(&lowerer))?;
    let mut render_code = String::new();
    let needs_user = render_uses_user || converted.call.contains("auth_user");
    let mentions = |name: &str| regex::Regex::new(&format!(r"(^|[^.\w]){name}\b")).is_ok_and(|r| r.is_match(&converted.call));
    if mentions("request") && !render_lines.iter().any(|l| l == "let request = cx.request();") {
        render_lines.insert(0, "let request = cx.request();".to_owned());
    }
    if mentions("session") && !render_lines.iter().any(|l| l == "let session = cx.request().session().ok();") {
        render_lines.insert(0, "let session = cx.request().session().ok();".to_owned());
    }
    if needs_user {
        render_code.push_str("let auth_user = cx.request().user::<crate::models::User>().await?;\nlet auth_user = auth_user.as_ref();\n");
    }
    let unused: Vec<String> = lowered.values.iter().map(|(key, _, _)| ident(&snake(key))).filter(|local| !converted.call.contains(local.as_str()) && !paginated.iter().any(|p| ident(&snake(p)) == *local)).collect();
    for line in render_lines.iter().filter(|l| !unused.iter().any(|u| l.starts_with(&format!("let {u} = ")))) {
        render_code.push_str(line);
        render_code.push('\n');
    }
    for (key, code, ty) in &layout_values {
        let key = key.trim_start_matches("__layout_");
        let value = match ty {
            Ty::Str | Ty::Opt(_) if code.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') => format!("{code}.clone()"),
            Ty::Str | Ty::Opt(_) => code.clone(),
            Ty::StrRef => format!("{code}.to_owned()"),
            other => return Err(Gap::Untyped(format!("layout {key} of type {other}"))),
        };
        let _ = writeln!(render_code, "cx.layout({}, {value});", rust_string(key));
    }
    let _ = writeln!(render_code, "let context = {};", converted.call);
    let mut view_expr = format!("laravel::view::view({}, context)", rust_string(&converted.view));
    for value in &extra_values {
        view_expr = format!("{view_expr}\n    .with_value({}, laravel::view::minijinja::Value::from_serialize(&{value}))", rust_string(value));
    }
    let _ = write!(render_code, "Ok({view_expr})");
    let render_takes_cx = render_code.contains("cx");
    let mut items: Vec<String> = Vec::new();
    let mut boot = Vec::new();
    if let Some(attr) = class.attr("DisabledIf") {
        let Some(Expr::Str(setting)) = attr.arg(0, "setting") else { return Err(Gap::Untyped("#[DisabledIf] with a computed setting".into())) };
        let flag = |i: usize, n: &str| matches!(attr.arg(i, n), Some(Expr::Bool(true)));
        boot.push(format!("crate::livewire::disabled({}, {}, {}).await?;", rust_string(setting), flag(1, "default"), flag(2, "reverse")));
    }
    if class.func("bootHasNotifications").is_some() {
        boot.push("crate::livewire::boot_has_notifications(cx)?;".into());
    }
    if let Some(own) = methods.remove("boot") {
        boot.push(format!("self.boot_component(cx).await?;"));
        items.push(rename_fn(&own, "boot", "boot_component"));
    }
    if !boot.is_empty() {
        boot.push("Ok(())".into());
        items.push(format!("async fn boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {{\n{}\n}}", indent(&boot.join("\n"), 1)));
    }
    if !realtime.is_empty() {
        let own = methods.remove("updated").map(|code| {
            items.push(rename_fn(&code, "updated", "after_update"));
            "\n    self.after_update(cx, path, value).await?;"
        });
        let fields: Vec<String> = realtime.iter().map(|f| rust_string(f)).collect();
        let value = if own.is_some() { "value" } else { "_value" };
        items.push(format!(
            "async fn updated(&mut self, cx: &mut Cx<'_>, path: &str, {value}: &serde_json::Value) -> laravel::Result<()> {{\n    if matches!(path, {}) {{\n        cx.validate_only(&*self, path).await?;\n    }}{}\n    Ok(())\n}}",
            fields.join(" | "),
            own.unwrap_or_default()
        ));
    }
    for (_, code) in methods {
        items.push(code);
    }
    items.extend(dynamic_items);
    if class.func("exception").is_some_and(|f| f.origin == "App\\Livewire\\Component") {
        items.push("fn exception(&mut self, cx: &mut Cx<'_>, error: &laravel::Error) -> bool {\n    crate::livewire::exception(cx, error)\n}".into());
    }
    let cx_param = if render_takes_cx { ", cx: &mut Cx<'_>" } else { "" };
    items.push(format!("async fn render(&mut self{cx_param}) -> laravel::Result<View> {{\n{}\n}}", indent(&render_code, 1)));
    let state = state.into_inner();
    notes.extend(state.notes.iter().cloned());
    let body_text = items.join("\n");
    fields.retain(|f| f.public || !f.rules.is_empty() || body_text.contains(&format!("self.{}", f.rust)) || state.inline_rules.iter().any(|(_, items)| items.iter().any(|(k, _)| matches!(k, Some(Expr::Str(key)) if *key == f.php))));
    let mut code = String::new();
    code.push_str("use laravel::view::View;\nuse livewire::Cx;\n");
    for path in &state.uses {
        let short = path.rsplit("::").next().unwrap_or(path);
        let used = path.ends_with(" as _") || regex::Regex::new(&format!(r"(^|[^\w:]){}\b", regex::escape(short))).is_ok_and(|r| r.is_match(&body_text));
        if used {
            let _ = writeln!(code, "use {path};");
        }
    }
    code.push('\n');
    let mut derives = vec!["livewire::State"];
    let custom_default = fields.iter().any(|f| f.typed.default.is_some());
    if !custom_default {
        derives.insert(0, "Default");
    }
    let separate = validatable && (ruleset.dynamic() || !env.uploads.is_empty() || fields.iter().any(|f| matches!(f.typed.ty, Ty::Model(_)) || f.typed.rust.starts_with("livewire::RecordList<") || (!f.rules.is_empty() && f.rust.trim_start_matches("r#") != f.php)));
    if validatable && !separate {
        derives.push("laravel::validation::Validate");
    }
    let _ = writeln!(code, "#[derive({})]\n#[livewire(name = {})]\npub struct {rust} {{", derives.join(", "), rust_string(&name));
    for f in &fields {
        if !f.attrs.is_empty() {
            let _ = writeln!(code, "    #[livewire({})]", f.attrs.join(", "));
        }
        if !f.rules.is_empty() && !separate {
            let _ = writeln!(code, "    #[validate({})]", f.rules.join(", "));
        }
        let vis = if f.public { "pub " } else { "" };
        let _ = writeln!(code, "    {vis}{}: {},", f.rust, f.typed.rust);
    }
    if pagination {
        code.push_str("    #[livewire(pagination)]\n    pub paginators: livewire::Paginators,\n");
    }
    code.push_str("}\n\n");
    if custom_default {
        let inits: Vec<String> = fields.iter().map(|f| format!("{}: {}", f.rust, f.typed.default.clone().unwrap_or_else(|| "Default::default()".into()))).collect();
        let extra = if pagination { ", paginators: Default::default()" } else { "" };
        let _ = write!(code, "impl Default for {rust} {{\n    fn default() -> Self {{\n        Self {{ {}{extra} }}\n    }}\n}}\n\n", inits.join(", "));
    }
    let mut items = items;
    if separate {
        for item in &mut items {
            *item = item.replace("cx.validate(&*self)", "cx.validate(&self.validated())").replace("cx.validate_with_uploads(&*self, ", "cx.validate_with_uploads(&self.validated(), ").replace("cx.validate_only(&*self, ", "cx.validate_only(&self.validated(), ");
        }
    }
    let _ = writeln!(code, "#[livewire::component]\nimpl {rust} {{\n{}\n}}", items.iter().map(|i| indent(i, 1)).collect::<Vec<_>>().join("\n\n"));
    if separate {
        let confirmed: Vec<String> = fields.iter().filter(|f| f.rules.iter().any(|r| r == "confirmed")).map(|f| format!("{}_confirmation", f.php)).collect();
        let validated: Vec<&Field> = fields.iter().filter(|f| !f.rules.is_empty() || confirmed.contains(&f.php)).collect();
        let decls: Vec<String> = validated
            .iter()
            .map(|f| format!("{}{}    {}: {},", serde_rename(f), if f.rules.is_empty() { String::new() } else { format!("    #[validate({})]\n", f.rules.join(", ")) }, f.rust, f.typed.rust))
            .collect();
        let inits: Vec<String> = validated.iter().map(|f| if f.typed.ty.is_copy() { format!("{0}: self.{0}", f.rust) } else { format!("{0}: self.{0}.clone()", f.rust) }).collect();
        let _ = write!(
            code,
            "\n#[derive(laravel::validation::Validate)]\nstruct {rust}Rules {{\n{}\n}}\n\nimpl {rust} {{\n    fn validated(&self) -> {rust}Rules {{\n        {rust}Rules {{ {} }}\n    }}\n}}\n",
            decls.join("\n"),
            inits.join(", ")
        );
    }
    for (struct_name, items) in &state.inline_rules {
        let mut lines = Vec::new();
        for (k, v) in items {
            let Some(Expr::Str(key)) = k else { continue };
            let field = fields.iter().find(|f| f.php == *key).ok_or_else(|| Gap::Unbound(format!("validate() of ${key}")))?;
            let attrs = rules::attribute(key, &field.typed.ty, &rules::parse(v)?, &names)?;
            lines.push(format!("{}    #[validate({})]\n    {}: {},", serde_rename(field), attrs.join(", "), field.rust, field.typed.rust));
        }
        let _ = write!(code, "\n#[derive(laravel::validation::Validate)]\nstruct {struct_name} {{\n{}\n}}\n", lines.join("\n"));
    }
    code.push('\n');
    code.push_str(&converted.code);
    if code.contains("Timestamp") && !code.contains("use laravel::time::Timestamp;") {
        code = format!("use laravel::time::Timestamp;\n{code}");
    }
    let lines = code.lines().count();
    let mut record_models: BTreeSet<String> = records.iter().map(|r| r.model.clone()).collect();
    record_models.extend(fields.iter().filter_map(|f| match &f.typed.ty {
        Ty::Models(model) => Some(model.clone()),
        Ty::List(inner) if f.typed.rust.starts_with("livewire::RecordList<") => match &**inner {
            Ty::Model(model) => Some(model.clone()),
            _ => None,
        },
        Ty::Other(t) if t.starts_with("livewire::Input<") => t.trim_end_matches('>').rsplit("::").next().map(str::to_owned),
        _ => None,
    }));
    let mount_params: BTreeSet<String> = class.func("mount").map(|f| f.method.params.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
    let record_fields = records.iter().filter(|r| !mount_params.contains(&r.php)).map(|r| (r.php.clone(), r.rust.clone(), r.model.clone())).collect();
    Ok(Unit { ambient: converted.ambient, records: record_models, module: snake(&rust), rust, code, templates: converted.outputs, layout, notes, lines, synths: synthetic, record_fields })
}

#[allow(clippy::too_many_arguments)]
fn dynamic_rules(
    env: &Env<'_>,
    info: &ModelInfo,
    ruleset: &super::properties::RuleSet,
    fields: &[Field],
    names: &[String],
    callables: &BTreeMap<String, Callable>,
    defaults: &BTreeMap<String, String>,
    state: &RefCell<State>,
    records: &[Rec],
) -> Result<Vec<String>, Gap> {
    let mut exprs = Vec::new();
    for (i, unique) in ruleset.unique.iter().enumerate() {
        if let Some(e) = &unique.ignore {
            exprs.push((format!("ignore{i}"), e.clone()));
        }
    }
    for (i, (cond, _, _)) in ruleset.when.iter().enumerate() {
        exprs.push((format!("when{i}"), Expr::Cast("bool".into(), Box::new(cond.clone()))));
    }
    let lowered = lower_render(env, info, &[], &exprs, callables, defaults, true, state, false, records)?;
    let value = |key: &str| lowered.values.iter().find(|(k, _, _)| k == key).map(|(_, code, ty)| (code.clone(), ty.clone()));
    let mut body = Vec::new();
    if lowered.ambient {
        body.push("let auth_user = cx.request().user::<crate::models::User>().await?;".to_owned());
        body.push("let auth_user = auth_user.as_ref();".to_owned());
    }
    body.extend(lowered.lines.iter().cloned());
    if !ruleset.unique.is_empty() {
        body.insert(0, "use laravel::validation::DatabaseRules as _;".to_owned());
    }
    body.push("let mut rules = laravel::validation::Rules::new();".to_owned());
    for (i, unique) in ruleset.unique.iter().enumerate() {
        let mut call = super::properties::unique_code(env.schema, unique)?;
        if let Some((code, _)) = value(&format!("ignore{i}")) {
            call = format!("{call}.ignore({code})");
        }
        body.push(format!("rules = rules.field({}, [{call}]);", rust_string(&unique.field)));
    }
    for (i, (_, field, rule)) in ruleset.when.iter().enumerate() {
        let Some((cond, Ty::Bool)) = value(&format!("when{i}")) else { return Err(Gap::Untyped(format!("the condition of the {field} rule"))) };
        let target = fields.iter().find(|f| f.php == *field).ok_or_else(|| Gap::Unsupported(format!("validation rules for {field}, which is not a property")))?;
        let calls: Vec<String> = rules::attribute(field, &target.typed.ty, &rules::parse(rule)?, names)?.iter().map(|a| super::properties::rule_call(a)).collect();
        body.push(format!("if {cond} {{\n    rules = rules.field({}, [{}]);\n}}", rust_string(field), calls.join(", ")));
    }
    body.push(if ruleset.properties { format!("crate::livewire::properties::rules(rules, self.custom_properties.all(), {})", ruleset.labelled) } else { "Ok(rules)".to_owned() });
    let text = body.join("\n");
    let cx = if text.contains("cx.") { "cx" } else { "_cx" };
    let mut items = vec![format!("async fn dynamic_rules(&self, {cx}: &mut Cx<'_>) -> laravel::Result<laravel::validation::Rules> {{\n{}\n}}", indent(&text, 1))];
    let mut data = Vec::new();
    for field in ruleset.dynamic_fields() {
        let target = fields.iter().find(|f| f.php == field).ok_or_else(|| Gap::Unsupported(format!("validation rules for {field}, which is not a property")))?;
        data.push(format!("({}.to_owned(), serde_json::json!(self.{}))", rust_string(&field), target.rust));
    }
    if ruleset.properties {
        data.push("(\"properties\".to_owned(), serde_json::json!(self.properties))".to_owned());
    }
    items.push(format!("fn rule_data(&self) -> serde_json::Map<String, serde_json::Value> {{\n    serde_json::Map::from_iter([{}])\n}}", data.join(", ")));
    Ok(items)
}

#[allow(clippy::too_many_arguments)]
fn delegate(
    env: &Env<'_>,
    info: &ModelInfo,
    func: &Func,
    key: &str,
    flow: &Flow,
    silent: &dyn Fn(&str) -> bool,
    callables: &BTreeMap<String, Callable>,
    defaults: &BTreeMap<String, String>,
    validatable: bool,
    state: &RefCell<State>,
    records: &[Rec],
) -> Result<(String, Callable), Gap> {
    let leading = func.method.body.iter().take_while(|s| {
        matches!(s, Stmt::Expr(Expr::Method(recv, name, _)) if matches!(&**recv, Expr::Var(v) if v == "this") && matches!(name.as_str(), "captcha" | "validate"))
    });
    let mut shell = func.clone();
    shell.method.params.clear();
    shell.method.returns = None;
    shell.method.body = leading.cloned().collect();
    let (code, callable) = lower(env, info, &shell, silent, callables, defaults, validatable, state, records)?;
    let mut args = vec!["cx.request()".to_owned()];
    for (name, ty) in flow.params.iter().skip(1) {
        let (rust, field) = info.fields.values().find(|(rust, _)| rust == name).ok_or_else(|| Gap::Unbound(format!("crate::auth::{key}() parameter {name}")))?;
        args.push(match (ty.as_str(), field) {
            ("&str", Ty::Str) => format!("&self.{rust}"),
            ("&str", Ty::Opt(inner)) if **inner == Ty::Str => format!("self.{rust}.as_deref().unwrap_or_default()"),
            ("bool", Ty::Bool) => format!("self.{rust}"),
            _ => return Err(Gap::Untyped(format!("{field} passed as {ty} to crate::auth::{key}()"))),
        });
    }
    let call = format!("crate::auth::{key}({}){}?", args.join(", "), if flow.is_async { ".await" } else { "" });
    let at = code.rfind("Ok(())").ok_or_else(|| Gap::Unsupported(format!("{}() delegated to crate::auth::{key}()", func.method.name)))?;
    let code = format!("{}let outcome = {call};\n    crate::livewire::outcome(cx, outcome);\n    {}", &code[..at], &code[at..]).replacen("_cx: &mut Cx<'_>", "cx: &mut Cx<'_>", 1);
    Ok((code, callable))
}

fn serde_rename(field: &Field) -> String {
    if field.rust.trim_start_matches("r#") == field.php { String::new() } else { format!("    #[serde(rename = {})]\n", rust_string(&field.php)) }
}

pub struct Rec {
    php: String,
    rust: String,
    model: String,
}

fn bind_records(body: &[Stmt], records: &[Rec]) -> (Vec<Stmt>, Vec<(String, V)>, Vec<String>) {
    let held: Vec<Stmt> = super::super::extensions::map_stmts(body, &mut |e| match e {
        Expr::Assign(target, value) => match &**target {
            Expr::Prop(this, name, n) if matches!(&**this, Expr::Var(v) if v == "this") && records.iter().any(|r| r.php == *name) => {
                Some(Expr::Assign(Box::new(Expr::Prop(Box::new(Expr::Var(HELD.into())), name.clone(), *n)), value.clone()))
            }
            _ => None,
        },
        _ => None,
    });
    let body = held.as_slice();
    let text = format!("{body:?}");
    let mut binds = Vec::new();
    let mut prelude = Vec::new();
    let mut names = BTreeMap::new();
    for rec in records {
        let read = format!("Prop(Var(\"this\"), \"{}\"", rec.php);
        if !text.contains(&read) {
            continue;
        }
        let local = if text.contains(&format!("Var(\"{}\")", rec.php)) { format!("current_{}", rec.php) } else { rec.php.clone() };
        let mutated = [format!("Assign(Prop({read}, false)"), format!("Method({read}, false), \"save\""), format!("Method({read}, false), \"update\""), format!("Method({read}, false), \"refresh\"")].iter().any(|m| text.contains(m.as_str()));
        let access = if mutated { "get_mut" } else { "get" };
        let rust = ident(&snake(&local));
        prelude.push(format!("let {rust} = self.{}.{access}().ok_or_else(|| laravel::abort(404))?;", rec.rust));
        binds.push((local.clone(), V::place(rust, Ty::Model(rec.model.clone()))));
        names.insert(rec.php.clone(), local);
    }
    let mut swap = |e: &Expr| match e {
        Expr::Prop(this, name, _) if matches!(&**this, Expr::Var(v) if v == "this") => names.get(name).map(|local| Expr::Var(local.clone())),
        _ => None,
    };
    let swapped = super::super::extensions::map_stmts(body, &mut swap);
    let restored = super::super::extensions::map_stmts(&swapped, &mut |e| match e {
        Expr::Prop(held, name, n) if matches!(&**held, Expr::Var(v) if v == HELD) => Some(Expr::Prop(Box::new(Expr::Var("this".into())), name.clone(), *n)),
        _ => None,
    });
    (restored, binds, prelude)
}

const HELD: &str = "__held_record";

fn null_tolerant(lowering: super::super::views::expr::Lowering) -> super::super::views::expr::Lowering {
    if !lowering.code.contains("laravel::Error::msg(\"Call to a member function ") {
        return lowering;
    }
    let (found, ty) = match lowering.ty {
        Ty::Opt(inner) => ("found".to_owned(), Ty::Opt(inner)),
        other => ("Some(found)".to_owned(), Ty::Opt(Box::new(other))),
    };
    let code = format!(
        "match async {{ Ok::<_, laravel::Error>({}) }}.await {{ Ok(found) => {found}, Err(error) if error.to_string().starts_with(\"Call to a member function \") => None, Err(error) => return Err(error) }}",
        lowering.code
    );
    super::super::views::expr::Lowering { code, ty, session: lowering.session }
}

fn owned_lowering(code: String, ty: Ty, session: bool) -> super::super::views::expr::Lowering {
    let (code, ty) = match ty {
        Ty::StrRef => (format!("{code}.to_owned()"), Ty::Str),
        Ty::Opt(inner) if *inner == Ty::StrRef => (format!("{code}.map(str::to_owned)"), Ty::Opt(Box::new(Ty::Str))),
        other => (code, other),
    };
    super::super::views::expr::Lowering { code, ty, session }
}

fn render_view(class: &LwClass) -> Option<String> {
    render_parts(&class.func("render")?.method).ok().map(|(_, view, _, _)| view)
}

fn computed(func: &Func) -> bool {
    func.attrs.iter().any(|a| a.name == "Computed")
}

fn rename_fn(code: &str, from: &str, to: &str) -> String {
    code.replacen(&format!("fn {from}("), &format!("fn {to}("), 1)
}

fn prefix(gap: Gap, at: &str) -> Gap {
    match gap {
        Gap::Unbound(s) => Gap::Unbound(format!("{s} in {at}")),
        Gap::Untyped(s) => Gap::Untyped(format!("{s} in {at}")),
        Gap::Unsupported(s) => Gap::Unsupported(format!("{s} in {at}")),
        Gap::Pending(s) => Gap::Pending(format!("{s} in {at}")),
        Gap::Hook(s) => Gap::Hook(format!("{s} in {at}")),
    }
}

fn url_attr(attr: &super::class::Attr, nullable_type: bool) -> Result<String, Gap> {
    let mut parts = Vec::new();
    if let Some(Expr::Str(alias)) = attr.arg(0, "as") {
        parts.push(format!("as = {}", rust_string(alias)));
    }
    if matches!(attr.arg(1, "history"), Some(Expr::Bool(true))) {
        parts.push("history".into());
    }
    if matches!(attr.arg(2, "keep"), Some(Expr::Bool(true))) {
        parts.push("keep".into());
    }
    match attr.arg(3, "except") {
        None => {}
        Some(Expr::Bool(b)) => parts.push(format!("except = {}", rust_string(&b.to_string()))),
        Some(Expr::Str(s)) => parts.push(format!("except = {}", rust_string(&serde_json::to_string(s).unwrap_or_default()))),
        Some(Expr::Int(i)) => parts.push(format!("except = {}", rust_string(&i.to_string()))),
        Some(_) => return Err(Gap::Untyped("#[Url] with a computed except".into())),
    }
    match attr.args.iter().find(|a| a.name.as_deref() == Some("nullable")).map(|a| &a.value) {
        Some(Expr::Bool(true)) => parts.push("nullable".into()),
        Some(Expr::Bool(false)) => {}
        None if nullable_type => parts.push("nullable".into()),
        None => {}
        Some(_) => return Err(Gap::Untyped("#[Url] with a computed nullable".into())),
    }
    Ok(if parts.is_empty() { "url".into() } else { format!("url({})", parts.join(", ")) })
}

type RenderParts = (Vec<Stmt>, String, Vec<(String, Expr)>, Layout);

fn render_parts(method: &Method) -> Result<RenderParts, Gap> {
    let Some((Stmt::Return(Some(expr)), prefix)) = method.body.split_last() else { return Err(Gap::Unsupported("render() that does not end in a return".into())) };
    let prefix = prefix.to_vec();
    let mut layout = Layout::default();
    let mut current = expr;
    loop {
        match current {
            Expr::Method(inner, name, args) if name == "layoutData" => {
                let Some(Arg { value: Expr::Array(items), .. }) = args.first() else { return Err(Gap::Untyped("layoutData() of a computed array".into())) };
                for (k, v) in items {
                    match (k, v) {
                        (Some(Expr::Str(k)), Expr::Bool(b)) if k == "sidebar" => layout.sidebar = *b,
                        (Some(Expr::Str(k)), Expr::Str(s)) if k == "title" => layout.title = Some(format!("{}.to_owned()", rust_string(s))),
                        (Some(Expr::Str(k)), Expr::Call(f, a)) if k == "title" && f == "__" && a.len() == 1 => {
                            let Expr::Str(key) = &a[0].value else { return Err(Gap::Untyped("a computed layout title".into())) };
                            layout.title = Some(format!("crate::livewire::trans({}, &[])", rust_string(key)));
                        }
                        (Some(Expr::Str(k)), value) if matches!(k.as_str(), "title" | "image" | "description") => layout.computed.push((k.clone(), value.clone())),
                        _ => return Err(Gap::Untyped("layoutData() computed from component state".into())),
                    }
                }
                current = inner;
            }
            Expr::Method(_, name, _) => return Err(Gap::Unsupported(format!("render() chaining ->{name}()"))),
            Expr::Call(f, args) if f == "view" => {
                let Some(Expr::Str(view)) = args.first().map(|a| &a.value) else { return Err(Gap::Untyped("render() of a computed view".into())) };
                let data = match args.get(1).map(|a| &a.value) {
                    None => Vec::new(),
                    Some(Expr::Call(f, names)) if f == "compact" => {
                        let mut out = Vec::new();
                        for name in names {
                            let Expr::Str(name) = &name.value else { return Err(Gap::Untyped("compact() of a computed name".into())) };
                            out.push((name.clone(), Expr::Var(name.clone())));
                        }
                        out
                    }
                    Some(Expr::Array(items)) => {
                        let mut out = Vec::new();
                        for (k, v) in items {
                            let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("view data with computed keys".into())) };
                            out.push((k.clone(), v.clone()));
                        }
                        out
                    }
                    Some(_) => return Err(Gap::Untyped("view data that is not an array literal".into())),
                };
                return Ok((prefix, view.clone(), data, layout));
            }
            _ => return Err(Gap::Unsupported("render() that does not return view()".into())),
        }
    }
}

struct LoweredRender {
    lines: Vec<String>,
    values: Vec<(String, String, Ty)>,
    ambient: bool,
}

#[allow(clippy::too_many_arguments)]
fn lower_render(
    env: &Env<'_>,
    info: &ModelInfo,
    prefix: &[Stmt],
    data: &[(String, Expr)],
    callables: &BTreeMap<String, Callable>,
    defaults: &BTreeMap<String, String>,
    validatable: bool,
    state: &RefCell<State>,
    pagination: bool,
    records: &[Rec],
) -> Result<LoweredRender, Gap> {
    let hook = Livewire {
        senders: env.senders,
        route_keys: env.route_keys,
        policies: env.policies,
        methods: callables,
        defaults,
        numbers: env.numbers,
        limits: BTreeMap::new(),
        method: "render".into(),
        validatable,
        rules: env.validation,
        actions: env.actions,
        uploads: env.uploads,
        pagination,
        state: RefCell::new(State::default()),
    };
    let combined: Vec<Stmt> = prefix.iter().cloned().chain(data.iter().map(|(_, e)| Stmt::Expr(e.clone()))).collect();
    let (mut combined, binds, mut prelude) = bind_records(&combined, records);
    let rebound: Vec<Stmt> = combined.split_off(prefix.len());
    let prefix = combined;
    let data: Vec<(String, Expr)> = data.iter().zip(rebound).map(|((k, _), s)| match s { Stmt::Expr(e) => (k.clone(), e), _ => unreachable!() }).collect();
    let body: Vec<Stmt> = prefix.iter().cloned().chain(data.iter().map(|(_, e)| Stmt::Expr(e.clone()))).collect();
    let mut ctx = Ctx::new(env.schema, info, env.signatures, false, Vec::new(), None, &body);
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let (lines, values) = ctx.scoped(binds, |ctx| -> Result<_, Gap> {
        let lines = ctx.body(&prefix)?;
        let mut values = Vec::new();
        for (key, expr) in &data {
            let want = key.starts_with("__layout_").then(|| Ty::Opt(Box::new(Ty::Str)));
            let v = ctx.expr(expr, want.as_ref())?;
            values.push((key.clone(), v.code, v.ty));
        }
        Ok((lines, values))
    })?;
    prelude.extend(lines);
    let mut lines = prelude;
    let (ambient, ambient_request, ambient_session) = (ctx.ambient, ctx.ambient_request, ctx.ambient_session);
    let uses = std::mem::take(&mut ctx.uses);
    drop(ctx);
    let inner = hook.state.into_inner();
    state.borrow_mut().notes.extend(inner.notes);
    state.borrow_mut().uses.extend(uses);
    if ambient_session {
        lines.insert(0, "let session = cx.request().session().ok();".to_owned());
    }
    if ambient_request {
        lines.insert(0, "let request = cx.request();".to_owned());
    }
    Ok(LoweredRender { lines, values, ambient })
}

fn param_ty(declared: Option<&str>, name: &str) -> Result<Ty, Gap> {
    Ok(match declared.map(str::trim) {
        Some("string") => Ty::Str,
        Some("int") => Ty::Int("i64"),
        Some("bool") => Ty::Bool,
        Some("float") => Ty::Float,
        Some("?string") => Ty::Opt(Box::new(Ty::Str)),
        Some("?int") => Ty::Opt(Box::new(Ty::Int("i64"))),
        Some(other) if other.starts_with(|c: char| c == '\\' || c.is_ascii_uppercase()) => {
            return Err(Gap::Unsupported(format!("method-injected ${name} of class {other}, whose class is not lowered")));
        }
        Some(other) => return Err(Gap::Unbound(format!("parameter ${name} of type {other}"))),
        None => Ty::Infer,
    })
}

#[allow(clippy::too_many_arguments)]
fn lower(
    env: &Env<'_>,
    info: &ModelInfo,
    func: &Func,
    silent: &dyn Fn(&str) -> bool,
    callables: &BTreeMap<String, Callable>,
    defaults: &BTreeMap<String, String>,
    validatable: bool,
    state: &RefCell<State>,
    records: &[Rec],
) -> Result<(String, Callable), Gap> {
    let method = &func.method;
    let php = method.name.as_str();
    let hook_name = php.strip_prefix("updated").or_else(|| php.strip_prefix("updating"));
    let property_hook = hook_name.filter(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase())).map(|rest| {
        let prefix = if php.starts_with("updated") { "updated" } else { "updating" };
        let mut chars = rest.chars();
        let php_field: String = chars.next().map(|c| c.to_ascii_lowercase()).into_iter().chain(chars).collect();
        let field = if info.fields.contains_key(&php_field) { php_field } else { snake(rest) };
        (prefix, field)
    });
    let is_hook = HOOKS.contains(&php);
    let generic = matches!(php, "updating" | "updated") && matches!(method.params.as_slice(), [p] if p.ty.as_deref().is_none_or(|t| t == "string") && p.default.is_none());
    if !generic && matches!(php, "updating" | "updated" | "hydrate" | "dehydrate" | "rendering" | "rendered" | "booted") {
        return Err(Gap::Unsupported(format!("the {php}() hook")));
    }
    let mut injected = BTreeMap::new();
    for p in &method.params {
        if let Some(ty) = &p.ty {
            let Some(class) = env.class else { continue };
            let fqcn = super::class::resolve(class, ty);
            if env.actions.contains_key(&fqcn) {
                injected.insert(p.name.clone(), fqcn);
            }
        }
    }
    let mut params = Vec::new();
    for (index, p) in method.params.iter().filter(|p| !injected.contains_key(&p.name)).enumerate() {
        let ty = match (&property_hook, index) {
            (Some(_), 0) => match p.ty.as_deref() {
                Some(t) => param_ty(Some(t), &p.name)?,
                None => info.fields.get(&property_hook.as_ref().map(|(_, f)| f.clone()).unwrap_or_default()).map(|(_, t)| t.clone()).ok_or_else(|| Gap::Untyped(format!("${}", p.name)))?.owned(),
            },
            _ if generic => Ty::StrRef,
            _ => param_ty(p.ty.as_deref(), &p.name)?,
        };
        if p.default.is_some() {
            return Err(Gap::Unsupported(format!("default value of ${}", p.name)));
        }
        params.push(ParamInfo { php: p.name.clone(), rust: ident(&snake(&p.name)), ty, refined: false });
    }
    let declared_ret = match method.returns.as_deref().map(str::trim) {
        None | Some("void") => None,
        Some("bool") => Some(Ty::Bool),
        Some("int") => Some(Ty::Int("i64")),
        Some("string") => Some(Ty::Str),
        Some(other) => return Err(Gap::Unbound(format!("return type {other}"))),
    };
    let mut rewrite_notes = BTreeSet::new();
    let body = super::hook::rewrite(&method.body, silent, &mut rewrite_notes);
    let body = if env.validation.is_some() { super::properties::rewrite(&body, env.rule_keys) } else { body };
    let body = if injected.is_empty() {
        body
    } else {
        super::super::extensions::map_stmts(&body, &mut |e| match e {
            Expr::Method(recv, name, args) => match &**recv {
                Expr::Var(v) if injected.contains_key(v) => Some(Expr::Static(injected[v].clone(), name.clone(), args.clone())),
                _ => None,
            },
            _ => None,
        })
    };
    let (body, binds, record_prelude) = bind_records(&body, records);
    state.borrow_mut().notes.extend(rewrite_notes);
    let schema = env.schema;
    let hook = Livewire {
        senders: env.senders,
        route_keys: env.route_keys,
        policies: env.policies,
        methods: callables,
        defaults,
        numbers: env.numbers,
        limits: super::hook::limits(&body),
        method: php.to_owned(),
        validatable,
        rules: env.validation,
        actions: env.actions,
        uploads: env.uploads,
        pagination: false,
        state: RefCell::new(State::default()),
    };
    let mut ctx = Ctx::new(schema, info, env.signatures, false, params.clone(), declared_ret.clone(), &body);
    ctx.resilient = state.borrow().probing;
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let result = ctx.scoped(binds, |ctx| ctx.body(&body));
    state.borrow_mut().inferred.append(&mut ctx.inferred);
    let mut lines = result?;
    let params: Vec<ParamInfo> = ctx.params.clone();
    if let Some(p) = params.iter().find(|p| p.ty == Ty::Infer) {
        return Err(Gap::Untyped(format!("untyped parameter ${}", p.php)));
    }
    let returns: Vec<Ty> = ctx.returns.iter().filter(|t| **t != Ty::Unit).cloned().collect();
    let ret = match (&declared_ret, returns.first()) {
        (Some(t), _) => t.clone(),
        (None, None) => Ty::Unit,
        (None, Some(t)) if computed(func) && returns.iter().all(|r| r == t) => t.owned(),
        (None, Some(t)) => return Err(Gap::Untyped(format!("an undeclared {t} return value"))),
    };
    if !matches!(body.last(), Some(Stmt::Return(_))) {
        if ret != Ty::Unit {
            return Err(Gap::Unsupported("implicit null return".into()));
        }
        lines.push("Ok(())".into());
    }
    let mut prelude = record_prelude;
    let (ambient, ambient_request, ambient_session) = (ctx.ambient, ctx.ambient_request, ctx.ambient_session);
    let uses = std::mem::take(&mut ctx.uses);
    drop(ctx);
    state.borrow_mut().uses.extend(uses);
    if ambient_session {
        prelude.push("let session = cx.request().session().ok();".to_owned());
    }
    if ambient {
        prelude.push("let auth_user = cx.request().user::<crate::models::User>().await?;".to_owned());
        prelude.push("let auth_user = auth_user.as_ref();".to_owned());
    }
    if ambient_request {
        prelude.push("let request = cx.request();".to_owned());
    }
    let inner = hook.state.into_inner();
    {
        let mut shared = state.borrow_mut();
        shared.notes.extend(inner.notes);
        shared.validates.extend(inner.validates);
        shared.inline_rules.extend(inner.inline_rules);
    }
    let rust_name = match &property_hook {
        Some((prefix, field)) => format!("{prefix}_{}", snake(field)),
        None => ident(&snake(php)),
    };
    let mut vis = if func.vis == Vis::Public && !is_hook && property_hook.is_none() { "pub ".to_owned() } else { String::new() };
    if computed(func) {
        if ret == Ty::Unit {
            return Err(Gap::Untyped("#[Computed] without a return value".into()));
        }
        vis = "#[computed]\n".to_owned();
    }
    if computed(func) || vis.starts_with("pub") {
        for attr in func.attrs.iter().filter(|a| a.name == "On") {
            let Some(Expr::Str(event)) = attr.arg(0, "event") else { return Err(Gap::Untyped("#[On] with a computed event".into())) };
            vis = format!("#[on({})]\n{vis}", rust_string(event));
        }
    }
    let mut args = vec!["&mut self".to_owned(), "cx: &mut Cx<'_>".to_owned()];
    for p in &params {
        args.push(format!("{}: {}", p.rust, p.ty));
    }
    if generic {
        args.push("_value: &serde_json::Value".into());
    }
    if property_hook.is_some() && params.len() > 1 {
        return Err(Gap::Unsupported("property hook with a key parameter".into()));
    }
    let ret_code = if ret == Ty::Unit { "()".to_owned() } else { ret.to_string() };
    let body: Vec<String> = prelude.into_iter().chain(lines).collect();
    let body = drop_unused_narrowing(&body.join("\n"));
    let body = vec![body];
    let code = format!("{vis}async fn {rust_name}({}) -> laravel::Result<{ret_code}> {{\n{}\n}}", args.join(", "), indent(&body.join("\n"), 1));
    let body_text = body.join("\n");
    let code = if body_text.contains("cx.") || body_text.contains("(cx") || body_text.contains(", cx") { code } else { code.replacen("cx: &mut Cx<'_>", "_cx: &mut Cx<'_>", 1) };
    Ok((code, Callable { rust: rust_name, params: params.iter().map(|p| p.ty.clone()).collect(), ret }))
}

fn drop_unused_narrowing(body: &str) -> String {
    let unused = |line: &str| {
        let name = line.trim_start().strip_prefix("let validated_").and_then(|rest| rest.split_once(" = ")).map(|(n, _)| format!("validated_{n}"));
        name.is_some_and(|n| body.matches(n.as_str()).count() == 1)
    };
    body.lines().filter(|line| !unused(line)).collect::<Vec<_>>().join("\n")
}
