use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::super::ast::{Arg, Expr, Stmt};
use super::super::lower::{Ctx, Gap, Hook, Lowered, V};
use super::super::ty::Ty;
use crate::naming::rust_string;

#[derive(Debug, Clone)]
pub struct Callable {
    pub rust: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

#[derive(Debug, Clone)]
pub struct Action {
    pub rust: String,
    pub params: Vec<String>,
    pub defaults: Vec<Option<Expr>>,
}

#[derive(Debug, Default)]
pub struct State {
    pub validates: BTreeSet<String>,
    pub inline_rules: Vec<(String, Vec<(Option<Expr>, Expr)>)>,
    pub notes: BTreeSet<String>,
    pub uses: BTreeSet<String>,
    pub inferred: Vec<(String, Ty)>,
    pub probing: bool,
}

pub struct Livewire<'h> {
    pub senders: &'h BTreeMap<String, Vec<String>>,
    pub route_keys: &'h BTreeMap<String, String>,
    pub policies: &'h BTreeMap<String, String>,
    pub methods: &'h BTreeMap<String, Callable>,
    pub defaults: &'h BTreeMap<String, String>,
    pub numbers: &'h BTreeMap<String, i64>,
    pub limits: BTreeMap<String, (i64, i64)>,
    pub method: String,
    pub validatable: bool,
    pub rules: Option<&'h super::properties::Validation>,
    pub actions: &'h BTreeMap<String, Action>,
    pub uploads: &'h BTreeMap<String, String>,
    pub pagination: bool,
    pub state: RefCell<State>,
}

pub fn limits(body: &[super::super::ast::Stmt]) -> BTreeMap<String, (i64, i64)> {
    let (mut maxes, mut decays) = (BTreeMap::new(), BTreeMap::new());
    super::super::extensions::walk_exprs(body, &mut |e| {
        let Expr::Static(class, name, args) = e else { return };
        let (Some(key), Some(second)) = (args.first(), args.get(1).map(|a| &a.value)) else { return };
        if class.rsplit('\\').next() != Some("RateLimiter") {
            return;
        }
        let value = match second {
            Expr::Int(n) => *n,
            Expr::Call(f, a) if f == "config" => match a.get(1).map(|a| &a.value) {
                Some(Expr::Int(n)) => *n,
                _ => return,
            },
            _ => return,
        };
        match name.as_str() {
            "tooManyAttempts" => maxes.insert(key_of(key), value),
            "hit" | "increment" => decays.insert(key_of(key), value),
            _ => None,
        };
    });
    maxes.into_iter().map(|(key, max)| {
        let decay = decays.get(&key).copied().unwrap_or(60);
        (key, (max, decay))
    }).collect()
}

fn key_of(arg: &Arg) -> String {
    format!("{arg:?}")
}

fn text_arg(cx: &mut Ctx<'_>, args: &[Arg], index: usize, what: &str) -> Lowered<V> {
    let arg = args.get(index).ok_or_else(|| Gap::Unsupported(format!("{what} arity")))?;
    cx.text(&arg.value)
}

fn str_ref(v: &V) -> String {
    match v.ty {
        Ty::Str => format!("&{}", v.wrapped()),
        _ => v.code.clone(),
    }
}

fn owned_text(v: &V) -> String {
    match v.ty {
        Ty::Str if v.place => format!("{}.clone()", v.code),
        Ty::Str => v.code.clone(),
        _ => format!("{}.to_owned()", v.wrapped()),
    }
}

fn named<'a>(args: &'a [Arg], index: usize, name: &str) -> Option<&'a Expr> {
    args.iter().find(|a| a.name.as_deref() == Some(name)).or_else(|| args.get(index).filter(|a| a.name.is_none())).map(|a| &a.value)
}

impl Livewire<'_> {
    fn rule_tree(&self, cx: &mut Ctx<'_>, field: &str, ty: &Ty, tree: &super::rules::Tree, numeric: bool, names: &[String]) -> Lowered<String> {
        use super::rules::{Part, Tree};
        let parts = match tree {
            Tree::Pick(cond, yes, no) => {
                let cond = cx.expr(cond, None)?;
                let cond = cx.truthy(&cond)?;
                let yes = self.rule_tree(cx, field, ty, yes, numeric, names)?;
                let no = self.rule_tree(cx, field, ty, no, numeric, names)?;
                return Ok(format!("if {cond} {{ {yes} }} else {{ {no} }}"));
            }
            Tree::Parts(parts) => parts,
        };
        let mut calls = Vec::new();
        for part in parts {
            match part {
                Part::Fixed(rule) if rule == "nullable" => {}
                Part::Fixed(rule) => match rule.split_once(':') {
                    Some((bound @ ("min" | "max"), n)) if numeric => calls.push(format!("laravel::validation::Rule::{bound}_value(livewire::rule_number(Some({}))?)", rust_string(n))),
                    _ => {
                        for attr in super::rules::attribute(field, ty, std::slice::from_ref(rule), names)? {
                            calls.push(super::properties::rule_call(&attr));
                        }
                    }
                },
                Part::Arg(prefix, value) => {
                    let v = cx.expr(value, None)?;
                    match prefix.as_str() {
                        "min:" | "max:" if numeric => {
                            let bound = &prefix[..3];
                            let number = match v.ty.base() {
                                Ty::Int(_) | Ty::Float => v.code.clone(),
                                Ty::Str | Ty::StrRef if v.ty.is_opt() => format!("livewire::rule_number({}.as_deref())?", v.wrapped()),
                                Ty::Str | Ty::StrRef => format!("livewire::rule_number(Some(&{}))?", v.wrapped()),
                                other => return Err(Gap::Untyped(format!("a {bound}: bound of type {other}"))),
                            };
                            calls.push(format!("laravel::validation::Rule::{bound}_value({number})"));
                        }
                        other => {
                            let Some(spec) = other.strip_prefix("exists:").and_then(|s| s.strip_suffix(',')) else {
                                return Err(Gap::Untyped(format!("a computed argument to the `{other}` rule")));
                            };
                            let [table, column, filter] = spec.split(',').map(str::trim).collect::<Vec<_>>()[..] else {
                                return Err(Gap::Unsupported(format!("validation rule `{other}`")));
                            };
                            let key = match ty.base() {
                                Ty::Int(_) => "i64",
                                Ty::Str | Ty::StrRef => "String",
                                t => return Err(Gap::Untyped(format!("exists: on a field of type {t}"))),
                            };
                            calls.push(format!(
                                "<laravel::validation::Rule as laravel::validation::DatabaseRules>::exists_in::<{key}>({}, {}).filter(laravel::db::col({}).eq({}))",
                                rust_string(table),
                                rust_string(column),
                                rust_string(filter),
                                v.code
                            ));
                        }
                    }
                }
                Part::In(list) => {
                    let v = cx.expr(list, None)?;
                    if !matches!(v.ty.base(), Ty::List(_)) {
                        return Err(Gap::Untyped(format!("Rule::in() of {}", v.ty)));
                    }
                    calls.push(format!("laravel::validation::Rule::one_of({}.iter().map(ToString::to_string))", v.wrapped()));
                }
            }
        }
        Ok(if calls.is_empty() { "Vec::<laravel::validation::Rule>::new()".to_owned() } else { format!("vec![{}]", calls.join(", ")) })
    }

    fn upload_args(&self) -> Option<String> {
        if self.uploads.is_empty() {
            return None;
        }
        let args: Vec<String> = self.uploads.iter().map(|(field, rules)| format!("({}, &self.{}, {rules})", rust_string(field), crate::naming::ident(&crate::naming::snake(field)))).collect();
        Some(args.join(", "))
    }

    fn upload_method(&self, cx: &mut Ctx<'_>, recv: &Expr, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        if self.uploads.is_empty() || !matches!(name, "getClientOriginalExtension" | "getClientOriginalName" | "storeAs" | "getSize" | "getMimeType") {
            return None;
        }
        let target = match cx.expr(recv, None) {
            Ok(v) if v.ty == Ty::Other(super::uploads::TY.into()) => v,
            _ => return None,
        };
        Some((|| match (name, args) {
            ("getClientOriginalExtension", []) => Ok(V::new(format!("{}.client_original_extension()", target.wrapped()), Ty::StrRef)),
            ("getClientOriginalName", []) => Ok(V::new(format!("{}.client_original_name()", target.wrapped()), Ty::StrRef)),
            ("getSize", []) => Ok(V::new(format!("{}.size()", target.wrapped()), Ty::Int("u64"))),
            ("getMimeType", []) => Ok(V::new(format!("{}.mime_type()", target.wrapped()), Ty::StrRef)),
            ("storeAs", [dir, file]) => {
                let dir = cx.text(&dir.value)?;
                let file = cx.text(&file.value)?;
                Self::asynchronous(cx);
                Ok(V::new(format!("{}.store_as({}, {}).await?", target.wrapped(), str_ref(&dir), str_ref(&file)), Ty::Str))
            }
            _ => Err(Gap::Unsupported(format!("TemporaryUploadedFile::{name}() arity"))),
        })())
    }

    fn file(&self, cx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Lowered<V> {
        let [Arg { value: Expr::Call(f, inner), .. }] = args else { return Err(Gap::Unsupported(format!("File::{name}() of a computed path"))) };
        let [Arg { value: Expr::Binary(op, prefix, path), .. }] = inner.as_slice() else { return Err(Gap::Unsupported(format!("File::{name}() of a computed path"))) };
        if f != "storage_path" || op != "." || !matches!(&**prefix, Expr::Str(p) if p == "app/") {
            return Err(Gap::Unsupported(format!("File::{name}() outside the local disk")));
        }
        let path = cx.text(path)?;
        Self::asynchronous(cx);
        match name {
            "mimeType" => Ok(V::new(format!("laravel::storage::mime_type({}).await?.unwrap_or_default()", str_ref(&path)), Ty::Str)),
            "size" => Ok(V::new(format!("laravel::storage::size({}).await?", str_ref(&path)), Ty::Int("u64"))),
            other => Err(Gap::Unbound(format!("File::{other}()"))),
        }
    }

    fn asynchronous(cx: &mut Ctx<'_>) {
        cx.is_async = true;
        cx.fallible = true;
    }

    fn this_method(&self, cx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Lowered<V> {
        match name {
            "addError" => {
                let field = text_arg(cx, args, 0, "addError")?;
                let message = text_arg(cx, args, 1, "addError")?;
                Ok(V::new(format!("cx.add_error({}, {})", field.owned(), message.owned()), Ty::Unit))
            }
            "resetErrorBag" | "resetValidation" => match args {
                [] => Ok(V::new("cx.reset_errors()", Ty::Unit)),
                [field] => {
                    let field = cx.text(&field.value)?;
                    Ok(V::new(format!("cx.reset_error({})", str_ref(&field)), Ty::Unit))
                }
                _ => Err(Gap::Unsupported(format!("{name} with several fields"))),
            },
            "skipRender" => Ok(V::new("cx.skip_render()", Ty::Unit)),
            "authorize" => {
                let [Arg { value: Expr::Str(ability), .. }, target] = args else { return Err(Gap::Untyped("authorize() arguments".into())) };
                let target = cx.expr(&target.value, None)?;
                let Ty::Model(model) = &target.ty else { return Err(Gap::Untyped(format!("authorize() of {}", target.ty))) };
                let check = self.policies.get(&format!("{model}::{ability}")).ok_or_else(|| Gap::Unbound(format!("{model}Policy::{ability}()")))?;
                cx.ambient = true;
                cx.fallible = true;
                Ok(V::new(
                    format!("{{\n    let policy_user = auth_user.ok_or_else(|| laravel::abort(403))?;\n    let policy_target = &{};\n    if !({check}) {{\n        return Err(laravel::abort(403));\n    }}\n}}", target.wrapped()),
                    Ty::Unit,
                ))
            }
            "redirect" | "redirectRoute" => {
                let url = if name == "redirect" { text_arg(cx, args, 0, name)? } else { self.route(cx, args)? };
                let navigate = match named(args, if name == "redirect" { 1 } else { 2 }, "navigate") {
                    None | Some(Expr::Bool(false)) => None,
                    Some(Expr::Bool(true)) => Some(None),
                    Some(other) => Some(Some(cx.expr(other, Some(&Ty::Bool))?)),
                };
                Ok(match navigate {
                    None => V::new(format!("cx.redirect({})", url.owned()), Ty::Unit),
                    Some(None) => V::new(format!("cx.navigate({})", url.owned()), Ty::Unit),
                    Some(Some(flag)) => V::new(format!("crate::livewire::redirect(cx, {}, {})", url.owned(), flag.code), Ty::Unit),
                })
            }
            "redirectIntended" => {
                let default = match named(args, 0, "default") {
                    Some(e) => owned_text(&cx.text(e)?),
                    None => "laravel::url::to(\"/\")".to_owned(),
                };
                cx.fallible = true;
                let url = format!("cx.request().session()?.pull::<String>(\"url.intended\").unwrap_or_else(|| {default})");
                Ok(match named(args, 1, "navigate") {
                    None | Some(Expr::Bool(false)) => V::new(format!("cx.redirect({url})"), Ty::Unit),
                    Some(Expr::Bool(true)) => V::new(format!("cx.navigate({url})"), Ty::Unit),
                    Some(_) => return Err(Gap::Untyped("redirectIntended() with a computed navigate flag".into())),
                })
            }
            "notify" => {
                let message = text_arg(cx, args, 0, "notify")?;
                let kind = match named(args, 1, "type") {
                    None => V::new("\"success\"", Ty::StrRef),
                    Some(e) => cx.text(e)?,
                };
                match named(args, 2, "redirect") {
                    None | Some(Expr::Bool(false)) => Ok(V::new(format!("crate::livewire::notify(cx, {}, {})", str_ref(&message), str_ref(&kind)), Ty::Unit)),
                    Some(Expr::Bool(true)) => {
                        cx.fallible = true;
                        Ok(V::new(format!("crate::livewire::notify_after_redirect(cx, {}, {})?", str_ref(&message), str_ref(&kind)), Ty::Unit))
                    }
                    Some(_) => Err(Gap::Untyped("notify() with a computed redirect flag".into())),
                }
            }
            "dispatch" => {
                let event = text_arg(cx, args, 0, "dispatch")?;
                let rest = &args[1..];
                let params = if rest.is_empty() {
                    "()".to_owned()
                } else if rest.iter().all(|a| a.name.is_some()) {
                    let mut pairs = Vec::new();
                    for a in rest {
                        let v = cx.expr(&a.value, None)?;
                        pairs.push(format!("{}: {}", rust_string(a.name.as_deref().unwrap_or_default()), v.code));
                    }
                    format!("serde_json::json!({{{}}})", pairs.join(", "))
                } else if rest.iter().all(|a| a.name.is_none()) {
                    let mut values = Vec::new();
                    for a in rest {
                        values.push(self.json(cx, &a.value)?);
                    }
                    format!("({},)", values.join(", "))
                } else {
                    return Err(Gap::Unsupported("dispatch() mixing named and positional parameters".into()));
                };
                Ok(V::new(format!("cx.dispatch({}, {params})", event.owned()), Ty::Unit))
            }
            "js" => {
                let expression = text_arg(cx, args, 0, "js")?;
                Ok(V::new(format!("cx.js({}, ())", expression.owned()), Ty::Unit))
            }
            "resetPage" => Ok(V::new("self.paginators.set(\"page\", 1)", Ty::Unit)),
            "reset" => {
                let mut lines = Vec::new();
                let listed: Vec<Arg> = match args {
                    [Arg { value: Expr::Array(items), .. }] => items.iter().map(|(_, v)| Arg { name: None, value: v.clone() }).collect(),
                    other => other.to_vec(),
                };
                for arg in &listed {
                    let Expr::Str(field) = &arg.value else { return Err(Gap::Untyped("reset() of a computed property".into())) };
                    let (rust, _) = cx.model.field(field).ok_or_else(|| Gap::Unbound(format!("reset(${field})")))?;
                    let value = self.defaults.get(field).cloned().unwrap_or_else(|| "Default::default()".into());
                    lines.push(format!("self.{rust} = {value}"));
                }
                if lines.is_empty() {
                    return Err(Gap::Unsupported("reset() of every property".into()));
                }
                cx.mut_self = true;
                Ok(V::new(lines.join(";\n"), Ty::Unit))
            }
            "validate" | "validateOnly" => {
                Self::asynchronous(cx);
                match (name, args) {
                    ("validate", []) if let Some(rules) = self.rules => {
                        self.state.borrow_mut().validates.insert(self.method.clone());
                        cx.mut_self = true;
                        let order: Vec<String> = rules.order.iter().map(|k| rust_string(k)).collect();
                        let check = format!("let rules = self.dynamic_rules(cx).await?;\ncx.validate_with_rules(&self.validated(), &rules, &self.rule_data(), &[{}], &[]).await?;", order.join(", "));
                        Ok(if rules.properties {
                            V::new(format!("{{\n{}\n}}", super::super::lower::indent(&format!("{check}\ncrate::livewire::properties::validated(self.custom_properties.all(), &self.properties)"), 1)), Ty::Map(Box::new(Ty::Str), Box::new(Ty::Str)))
                        } else {
                            V::new(format!("{{\n{}\n}}", super::super::lower::indent(&check, 1)), Ty::Unit)
                        })
                    }
                    ("validate", []) if self.validatable => {
                        self.state.borrow_mut().validates.insert(self.method.clone());
                        match self.upload_args() {
                            Some(uploads) => Ok(V::new(format!("cx.validate_with_uploads(&*self, &[{uploads}]).await?"), Ty::Unit)),
                            None => Ok(V::new("cx.validate(&*self).await?", Ty::Unit)),
                        }
                    }
                    ("validate", []) => Err(Gap::Unsupported("validate() without rules".into())),
                    ("validate", [Arg { value: Expr::Array(items), .. }, ..]) => {
                        let items: Vec<(Option<Expr>, Expr)> = items.iter().filter(|(k, _)| !matches!(k, Some(Expr::Str(key)) if super::uploads::is_upload_rule(key, self.uploads))).cloned().collect();
                        let names: Vec<String> = cx.model.fields.keys().cloned().collect();
                        let mut fixed = Vec::new();
                        let mut fields = Vec::new();
                        let mut computed = Vec::new();
                        let mut data = Vec::new();
                        let mut order = Vec::new();
                        let mut required = Vec::new();
                        for (k, rule) in &items {
                            let Some(Expr::Str(field)) = k else { return Err(Gap::Untyped("validate() rules with computed keys".into())) };
                            let (rust, ty) = cx.model.field(field).ok_or_else(|| Gap::Unbound(format!("validate() of ${field}")))?;
                            let tree = super::rules::tree(rule)?;
                            let parts = tree.names();
                            order.push(rust_string(field));
                            if let Ty::Opt(inner) = &ty
                                && parts.iter().any(|p| p == "required")
                            {
                                let numeric = **inner == Ty::Str && parts.iter().any(|p| p == "numeric");
                                required.push((field.clone(), rust.clone(), (**inner).clone(), numeric));
                            }
                            match tree.fixed() {
                                Some(list) => {
                                    fields.push(if ty.is_copy() { format!("{rust}: self.{rust}") } else { format!("{rust}: self.{rust}.clone()") });
                                    fixed.push((k.clone(), Expr::Str(list.join("|"))));
                                }
                                None => {
                                    let numeric = parts.iter().any(|p| p == "numeric" || p == "integer") || matches!(ty.base(), Ty::Int(_) | Ty::Float | Ty::Decimal);
                                    let list = self.rule_tree(cx, field, &ty, &tree, numeric, &names)?;
                                    if parts.iter().any(|p| p == "nullable") {
                                        computed.push(format!(".nullable({})", rust_string(field)));
                                    }
                                    computed.push(format!(".field({}, {list})", rust_string(field)));
                                    data.push(format!("({}.to_owned(), serde_json::json!(self.{rust}))", rust_string(field)));
                                }
                            }
                        }
                        let mut state = self.state.borrow_mut();
                        let index = state.inline_rules.len();
                        let name = format!("{}Rules{}", super::emit::pascal(&self.method), if index == 0 { String::new() } else { index.to_string() });
                        state.inline_rules.push((name.clone(), fixed));
                        drop(state);
                        let input = format!("&{name} {{ {} }}", fields.join(", "));
                        let check = match (computed.is_empty(), self.upload_args()) {
                            (true, Some(uploads)) => format!("cx.validate_with_uploads({input}, &[{uploads}]).await?"),
                            (true, None) => format!("cx.validate({input}).await?"),
                            (false, uploads) => format!(
                                "cx.validate_with_rules(\n    {input},\n    &laravel::validation::Rules::new(){},\n    &serde_json::Map::from_iter([{}]),\n    &[{}],\n    &[{}],\n)\n.await?",
                                computed.join(""),
                                data.join(", "),
                                order.join(", "),
                                uploads.unwrap_or_default()
                            ),
                        };
                        let mut lines = vec![check];
                        for (field, rust, inner, numeric) in required {
                            let local = format!("validated_{rust}");
                            if numeric {
                                lines.push(format!("let {local} = self.{rust}.as_deref().unwrap_or_default().trim().parse::<laravel::numeric::Decimal>().map_err(|_| laravel::abort(422))?"));
                                cx.narrow_field(&field, V::place(local, Ty::Decimal));
                                continue;
                            }
                            let read = if inner.is_copy() { format!("self.{rust}") } else { format!("self.{rust}.clone()") };
                            lines.push(format!("let {local} = {read}.ok_or_else(|| laravel::abort(422))?"));
                            cx.narrow_field(&field, V::place(local, inner));
                        }
                        Ok(V::new(lines.join(";\n"), Ty::Unit))
                    }
                    ("validateOnly", [Arg { value: Expr::Str(field), .. }]) if self.validatable => {
                        Ok(V::new(format!("cx.validate_only(&*self, {}).await?", rust_string(field)), Ty::Unit))
                    }
                    _ => Err(Gap::Unsupported(format!("{name}() with computed rules"))),
                }
            }
            "initializeProperties" if self.rules.is_some_and(|r| r.properties) => {
                let [model, class] = args else { return Err(Gap::Unsupported("initializeProperties() arity".into())) };
                let (morph, id) = match (&model.value, &class.value) {
                    (Expr::Null, Expr::ClassConst(name, c)) if c == "class" => {
                        let short = name.rsplit('\\').next().unwrap_or(name);
                        (super::properties::morph(cx.schema, short).ok_or_else(|| Gap::Unbound(format!("{name}::class")))?, "None".to_owned())
                    }
                    (other, _) => {
                        let v = cx.expr(other, None)?;
                        let Ty::Model(m) = &v.ty else { return Err(Gap::Untyped(format!("initializeProperties() for {}", v.ty))) };
                        (super::properties::morph(cx.schema, m).ok_or_else(|| Gap::Unbound(m.clone()))?, format!("Some({}.id)", v.wrapped()))
                    }
                };
                Self::asynchronous(cx);
                cx.mut_self = true;
                Ok(V::new(format!("let (custom_properties, properties) = crate::livewire::properties::initialize({morph}, {id}).await?;\nself.custom_properties = custom_properties;\nself.properties = properties"), Ty::Unit))
            }
            "updateProperties" if self.rules.is_some_and(|r| r.properties) => {
                let [model, values] = args else { return Err(Gap::Unsupported("updateProperties() arity".into())) };
                let model = cx.expr(&model.value, None)?;
                let Ty::Model(m) = &model.ty else { return Err(Gap::Untyped(format!("updateProperties() for {}", model.ty))) };
                let morph = super::properties::morph(cx.schema, m).ok_or_else(|| Gap::Unbound(m.clone()))?;
                let values = cx.expr(&values.value, None)?;
                if !matches!(values.ty, Ty::Map(_, _)) {
                    return Err(Gap::Untyped(format!("updateProperties() of {}", values.ty)));
                }
                Self::asynchronous(cx);
                Ok(V::new(format!("crate::livewire::properties::update({morph}, {}.id, self.custom_properties.all(), &{}).await?", model.wrapped(), values.wrapped()), Ty::Unit))
            }
            "captcha" if self.methods.get("captcha").is_none() => {
                Self::asynchronous(cx);
                Ok(V::new("crate::livewire::captcha().await?", Ty::Unit))
            }
            other => {
                let callable = self.methods.get(other).ok_or_else(|| Gap::Pending(format!("$this->{other}()")))?;
                if callable.params.len() != args.len() {
                    return Err(Gap::Unsupported(format!("$this->{other}() arity")));
                }
                let mut values = Vec::new();
                for (arg, ty) in args.iter().zip(&callable.params) {
                    let v = cx.expr(&arg.value, Some(ty))?;
                    let v = cx.coerce(v, ty)?;
                    values.push(if ty.is_copy() { v.code.clone() } else { v.owned() });
                }
                Self::asynchronous(cx);
                cx.mut_self = true;
                let args = if values.is_empty() { "cx".to_owned() } else { format!("cx, {}", values.join(", ")) };
                Ok(V::new(format!("self.{}({args}).await?", callable.rust), callable.ret.clone()))
            }
        }
    }

    fn json(&self, cx: &mut Ctx<'_>, e: &Expr) -> Lowered<String> {
        match e {
            Expr::Array(items) if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                let mut pairs = Vec::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { unreachable!() };
                    pairs.push(format!("{}: {}", rust_string(k), self.json(cx, v)?));
                }
                Ok(format!("serde_json::json!({{{}}})", pairs.join(", ")))
            }
            other => {
                let v = cx.expr(other, None)?;
                Ok(if v.place && !v.ty.is_copy() { format!("&{}", v.code) } else { v.code })
            }
        }
    }

    fn route(&self, cx: &mut Ctx<'_>, args: &[Arg]) -> Lowered<V> {
        let Some(Expr::Str(name)) = args.first().map(|a| &a.value) else { return Err(Gap::Untyped("route() of a computed name".into())) };
        match args.get(1).filter(|a| a.name.is_none()).map(|a| &a.value) {
            None => Ok(V::new(format!("crate::livewire::route({})", rust_string(name)), Ty::Str)),
            Some(Expr::Array(items)) if items.is_empty() => Ok(V::new(format!("crate::livewire::route({})", rust_string(name)), Ty::Str)),
            Some(Expr::Array(items)) if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                let mut pairs = Vec::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { unreachable!() };
                    pairs.push(format!("({}, {}.to_string())", rust_string(k), cx.text(v)?.wrapped()));
                }
                let absolute = !matches!(args.get(2).map(|a| &a.value), Some(Expr::Bool(false)));
                Ok(V::new(format!("crate::livewire::route_named({}, &[{}], {absolute})", rust_string(name), pairs.join(", ")), Ty::Str))
            }
            Some(Expr::Array(items)) if items.iter().any(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                let mut pairs = Vec::new();
                for (k, v) in items {
                    let key = match k {
                        Some(Expr::Str(k)) => k.clone(),
                        None => String::new(),
                        Some(_) => return Err(Gap::Untyped("route() parameter with a computed key".into())),
                    };
                    let value = match v {
                        Expr::Bool(b) => rust_string(if *b { "1" } else { "0" }).to_owned() + ".to_owned()",
                        other => {
                            let target = cx.expr(other, None)?;
                            match &target.ty {
                                Ty::Model(_) | Ty::Opt(_) if matches!(target.ty.base(), Ty::Model(_)) => {
                                    let Ty::Model(model) = target.ty.base().clone() else { unreachable!() };
                                    let source = match &target.ty {
                                        Ty::Opt(_) => {
                                            cx.fallible = true;
                                            let source = if target.place { format!("{}.as_ref()", target.code) } else { target.wrapped() };
                                            format!("{source}.ok_or_else(|| laravel::Error::msg(\"Missing required parameter for [Route: {name}]\"))?")
                                        }
                                        _ => target.wrapped(),
                                    };
                                    let bound = match self.route_keys.get(&format!("route:{name}:{key}")) {
                                        Some(column) => {
                                            let info = cx.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                                            Some(super::super::views::context::route_key(info, &Expr::Prop(Box::new(Expr::Var("this".into())), column.clone(), false))?)
                                        }
                                        None => None,
                                    };
                                    match bound.as_ref().or_else(|| self.route_keys.get(&model)) {
                                        Some(code) => format!("{{ let m = &{source}; {code} }}"),
                                        None => {
                                            let info = cx.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                                            let (field, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
                                            format!("{source}.{field}.to_string()")
                                        }
                                    }
                                }
                                _ => format!("{}.to_string()", cx.text(other)?.wrapped()),
                            }
                        }
                    };
                    pairs.push(format!("({}, {value})", rust_string(&key)));
                }
                let absolute = !matches!(args.get(2).map(|a| &a.value), Some(Expr::Bool(false)));
                Ok(V::new(format!("crate::livewire::route_named({}, &[{}], {absolute})", rust_string(name), pairs.join(", ")), Ty::Str))
            }
            Some(Expr::Array(items)) => {
                let mut values = Vec::new();
                for (_, v) in items {
                    values.push(format!("{}.to_string()", cx.text(v)?.wrapped()));
                }
                Ok(V::new(format!("crate::livewire::route_with({}, &[{}])", rust_string(name), values.join(", ")), Ty::Str))
            }
            Some(other) => {
                let target = cx.expr(other, None)?;
                let target = match &target.ty {
                    Ty::Opt(inner) if matches!(**inner, Ty::Model(_)) => {
                        cx.fallible = true;
                        let source = if target.place { format!("{}.as_ref()", target.code) } else { target.wrapped() };
                        V::new(format!("{source}.ok_or_else(|| laravel::Error::msg(\"Missing required parameter for [Route: {name}]\"))?"), (**inner).clone())
                    }
                    _ => target,
                };
                if let Ty::Model(model) = &target.ty {
                    let key = match self.route_keys.get(model) {
                        Some(code) => format!("{{ let m = &{}; {code} }}", target.wrapped()),
                        None => {
                            let info = cx.schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                            let (field, _) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
                            format!("{}.{field}.to_string()", target.wrapped())
                        }
                    };
                    return Ok(V::new(format!("crate::livewire::route_with({}, &[{key}])", rust_string(name)), Ty::Str));
                }
                let v = cx.text(other)?;
                Ok(V::new(format!("crate::livewire::route_with({}, &[{}.to_string()])", rust_string(name), v.wrapped()), Ty::Str))
            }
        }
    }

    fn paginate(&self, cx: &mut Ctx<'_>, recv: &Expr, args: &[Arg]) -> Lowered<V> {
        let query = cx.expr(recv, None)?;
        let Ty::Query(model) = query.ty.clone() else { return Err(Gap::Untyped(format!("paginate() on {}", query.ty))) };
        let [per] = args else { return Err(Gap::Unsupported("paginate() arity".into())) };
        let per = match &per.value {
            Expr::Call(f, cargs) if f == "config" => {
                let Some(Arg { value: Expr::Str(key), .. }) = cargs.first() else { return Err(Gap::Untyped("paginate() of a computed config key".into())) };
                let name = key.strip_prefix("settings.").ok_or_else(|| Gap::Unbound(format!("config('{key}')")))?;
                let default = self.numbers.get(name).ok_or_else(|| Gap::Untyped(format!("setting {name} is not a number setting")))?;
                V::new(format!("crate::livewire::number_setting({}, {default}).await?", rust_string(name)), Ty::Int("u64"))
            }
            other => {
                let v = cx.expr(other, Some(&Ty::Int("u64")))?;
                cx.coerce(v, &Ty::Int("u64"))?
            }
        };
        Self::asynchronous(cx);
        let path = cx.schema.path(&model);
        Ok(V::new(
            format!("{}.paginate({}).page(self.paginators.init(\"page\")).await?", query.wrapped(), per.code),
            Ty::Other(format!("laravel::db::Paginated<{path}>")),
        ))
    }

    fn password(&self, cx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Lowered<V> {
        match (name, args) {
            ("reset", [Arg { value: Expr::Array(credentials), .. }, Arg { value: Expr::Closure(closure), .. }]) => {
                let field = |key: &str| credentials.iter().find(|(k, _)| matches!(k, Some(Expr::Str(k)) if k == key)).map(|(_, v)| v.clone());
                let (Some(email), Some(token)) = (field("email"), field("token")) else { return Err(Gap::Untyped("Password::reset() without email and token".into())) };
                let ([param], super::super::ast::Body::Block(body)) = (closure.params.as_slice(), &closure.body) else {
                    return Err(Gap::Unsupported("Password::reset() callback shape".into()));
                };
                let email = cx.text(&email)?;
                let token = cx.text(&token)?;
                Self::asynchronous(cx);
                let user = V::place("user", Ty::Model("User".into()));
                let lines = cx.block_with(vec![(param.name.clone(), user)], body)?;
                let binding = if lines.iter().any(|l| l.contains("update!(user")) { "mut user" } else { "user" };
                let inner: Vec<String> = lines.iter().map(|l| super::super::lower::indent(l, 2)).collect();
                Ok(V::new(
                    format!(
                        "match crate::livewire::password_broker({}, {}).await? {{\n    Ok({binding}) => {{\n{}\n        crate::livewire::forget_password_token({}).await?;\n        \"passwords.reset\".to_owned()\n    }}\n    Err(status) => status.to_owned(),\n}}",
                        str_ref(&email),
                        str_ref(&token),
                        inner.join("\n"),
                        str_ref(&email)
                    ),
                    Ty::Str,
                ))
            }
            ("createToken", [user]) => {
                let user = cx.expr(&user.value, None)?;
                let Ty::Model(_) = user.ty else { return Err(Gap::Untyped(format!("Password::createToken() for {}", user.ty))) };
                Self::asynchronous(cx);
                Ok(V::new(format!("crate::livewire::create_password_token(&{}.email).await?", user.wrapped()), Ty::Str))
            }
            ("tokenExists", [user, token]) => {
                let user = cx.expr(&user.value, None)?;
                let token = cx.text(&token.value)?;
                Self::asynchronous(cx);
                let check = |email: &str| format!("crate::livewire::password_token_exists(&{email}.email, {}).await?", str_ref(&token));
                match &user.ty {
                    Ty::Model(_) => Ok(V::new(check(&user.wrapped()), Ty::Bool)),
                    Ty::Opt(inner) if matches!(**inner, Ty::Model(_)) => Ok(V::new(
                        format!("match {}.as_ref() {{\n    Some(user) => {},\n    None => false,\n}}", user.wrapped(), check("user")),
                        Ty::Bool,
                    )),
                    other => Err(Gap::Untyped(format!("Password::tokenExists() for {other}"))),
                }
            }
            _ => Err(Gap::Unbound(format!("Password::{name}()"))),
        }
    }

    fn session(&self, cx: &mut Ctx<'_>, method: &str, args: &[Arg]) -> Option<Lowered<V>> {
        cx.fallible = true;
        let session = "cx.request().session()?";
        Some((|| match (method, args) {
            ("put", [key, value]) => {
                let key = cx.text(&key.value)?;
                let value = self.json(cx, &value.value)?;
                Ok(V::new(format!("{session}.put({}, {value})", str_ref(&key)), Ty::Unit))
            }
            ("put", [Arg { value: Expr::Array(items), .. }]) if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                let mut puts = Vec::new();
                for (key, value) in items {
                    let Some(Expr::Str(key)) = key else { unreachable!() };
                    let value = self.json(cx, value)?;
                    puts.push(format!("{session}.put({}, {value})", rust_string(key)));
                }
                Ok(V::new(puts.join(";\n"), Ty::Unit))
            }
            ("has" | "exists", [key]) => {
                let key = cx.text(&key.value)?;
                Ok(V::new(format!("{session}.{method}({})", str_ref(&key)), Ty::Bool))
            }
            ("forget", [key]) => {
                let key = cx.text(&key.value)?;
                Ok(V::new(format!("{session}.forget({})", str_ref(&key)), Ty::Unit))
            }
            ("regenerate", []) => Ok(V::new(format!("{session}.regenerate()?"), Ty::Unit)),
            ("pull", [key, default]) => {
                let key = cx.text(&key.value)?;
                let default = cx.text(&default.value)?;
                Ok(V::new(format!("{session}.pull::<String>({}).unwrap_or_else(|| {})", str_ref(&key), default.owned()), Ty::Str))
            }
            _ => Err(Gap::Unbound(format!("Session::{method}() with {} arguments", args.len()))),
        })())
    }
}

impl Hook for Livewire<'_> {
    fn method(&self, cx: &mut Ctx<'_>, recv: &Expr, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        match recv {
            _ if let Some(found) = self.upload_method(cx, recv, name, args) => Some(found),
            Expr::Var(v) if v == "this" => {
                if cx.model.relation(name).is_some() {
                    return None;
                }
                Some(self.this_method(cx, name, args))
            }
            Expr::Call(f, fargs) if f == "session" && fargs.is_empty() => self.session(cx, name, args),
            Expr::Call(f, fargs) if f == "app" && fargs.is_empty() && name == "setLocale" => Some((|| {
                let [locale] = args else { return Err(Gap::Unsupported("app()->setLocale() arity".into())) };
                let locale = cx.text(&locale.value)?;
                Ok(V::new(format!("crate::support::set_locale({})", str_ref(&locale)), Ty::Unit))
            })()),
            Expr::Call(f, fargs) if f == "app" && fargs.is_empty() && name == "getLocale" && args.is_empty() => Some(Ok(V::new("crate::support::locale()", Ty::Str))),
            Expr::Call(f, fargs) if f == "redirect" && fargs.is_empty() && name == "guest" => Some((|| {
                let path = text_arg(cx, args, 0, "redirect()->guest")?;
                cx.fallible = true;
                Ok(V::new(
                    format!("{{\n    let intended = cx.request().header(\"referer\").map(str::to_owned).unwrap_or_else(|| laravel::url::to(\"/\"));\n    cx.request().session()?.put(\"url.intended\", intended);\n    cx.redirect(laravel::url::to({}))\n}}", str_ref(&path)),
                    Ty::Unit,
                ))
            })()),
            Expr::Call(f, fargs) if f == "redirect" && fargs.is_empty() && name == "route" => Some((|| {
                let url = self.route(cx, args)?;
                Ok(V::new(format!("cx.redirect({})", url.owned()), Ty::Unit))
            })()),
            _ if name == "hasVerifiedEmail" && args.is_empty() => Some((|| {
                let user = cx.expr(recv, None)?;
                match &user.ty {
                    Ty::Model(m) if m == "User" => Ok(V::new(format!("{}.email_verified_at.is_some()", user.wrapped()), Ty::Bool)),
                    other => Err(Gap::Untyped(format!("hasVerifiedEmail() on {other}"))),
                }
            })()),
            _ if name == "paginate" && self.pagination => Some(self.paginate(cx, recv, args)),
            _ if name == "delete" && args.is_empty() && !matches!(recv, Expr::Var(_)) => Some((|| {
                let query = cx.expr(recv, None)?;
                let Ty::Query(_) = query.ty else { return Err(Gap::Unbound(format!("{}::delete()", query.ty))) };
                Self::asynchronous(cx);
                Ok(V::new(format!("{}.delete().await?", query.wrapped()), Ty::Unit))
            })()),
            _ => None,
        }
    }

    fn static_call(&self, cx: &mut Ctx<'_>, class: &str, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
        match short {
            "Session" => self.session(cx, name, args),
            "Auth" if args.is_empty() && matches!(name, "user" | "id") => {
                cx.ambient = true;
                cx.fallible = true;
                let user = "auth_user.ok_or_else(|| laravel::abort(401))?";
                Some(Ok(match name {
                    "user" => V::new(format!("{user}.clone()"), Ty::Model("User".into())),
                    _ => V::new(format!("{user}.id"), Ty::Int("u64")),
                }))
            }
            _ if name == "execute" && self.actions.contains_key(class.trim_start_matches('\\')) => Some((|| {
                let action = &self.actions[class.trim_start_matches('\\')];
                let mut values = vec!["cx.request()".to_owned()];
                for (i, ty) in action.params.iter().enumerate() {
                    let arg = args.get(i).map(|a| a.value.clone()).or_else(|| action.defaults[i].clone()).ok_or_else(|| Gap::Unsupported(format!("{class}::execute() arity")))?;
                    let v = cx.expr(&arg, None)?;
                    values.push(match (&v.ty, ty.as_str()) {
                        (Ty::Model(_), t) if t.starts_with('&') => format!("&{}", v.wrapped()),
                        (Ty::Bool, "bool") => v.code.clone(),
                        (other, _) => return Err(Gap::Untyped(format!("{other} passed as {ty} to {class}::execute()"))),
                    });
                }
                Self::asynchronous(cx);
                Ok(V::new(format!("crate::auth::{}({}).await?", action.rust, values.join(", ")), Ty::Unit))
            })()),
            "Password" => Some(self.password(cx, name, args)),
            "Storage" if name == "url" && args.len() == 1 => Some((|| {
                let path = cx.text(&args[0].value)?;
                Ok(V::new(format!("crate::support::storage_url({})", str_ref(&path)), Ty::Str))
            })()),
            "File" if matches!(name, "mimeType" | "size") => Some(self.file(cx, name, args)),
            "NotificationHelper" => Some((|| {
                let sender = crate::naming::snake(name);
                let params = self.senders.get(&sender).ok_or_else(|| Gap::Unbound(format!("NotificationHelper::{name}()")))?;
                let flat: Vec<&Expr> = args.iter().flat_map(|a| match &a.value {
                    Expr::Array(items) if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => items.iter().map(|(_, v)| v).collect(),
                    other => vec![other],
                }).collect();
                if params.len() != flat.len() {
                    return Err(Gap::Unsupported(format!("NotificationHelper::{name}() arity")));
                }
                let mut values = Vec::new();
                for (arg, ty) in flat.into_iter().zip(params) {
                    if ty == "String" {
                        values.push(owned_text(&cx.text(arg)?));
                        continue;
                    }
                    let v = cx.expr(arg, None)?;
                    values.push(match (&v.ty, ty.starts_with("Option<")) {
                        (Ty::Model(_), false) => format!("&{}", v.wrapped()),
                        (Ty::Model(_), true) => format!("Some(&{})", v.wrapped()),
                        (other, _) => return Err(Gap::Untyped(format!("{other} passed to NotificationHelper::{name}()"))),
                    });
                }
                Self::asynchronous(cx);
                Ok(V::new(format!("crate::notifications::{sender}({}).await?", values.join(", ")), Ty::Unit))
            })()),
            "Hash" if name == "check" && args.len() == 2 => Some((|| {
                let plain = cx.text(&args[0].value)?;
                let hash = cx.text(&args[1].value)?;
                Self::asynchronous(cx);
                Ok(V::new(format!("laravel::hash::check({}, {}).await", str_ref(&plain), str_ref(&hash)), Ty::Bool))
            })()),
            "Hash" if name == "make" && args.len() == 1 => Some((|| {
                let plain = cx.text(&args[0].value)?;
                Self::asynchronous(cx);
                Ok(V::new(format!("laravel::hash::make({}).await?", str_ref(&plain)), Ty::Other("laravel::hash::PasswordHash".into())))
            })()),
            "Request" if name == "has" && args.len() == 1 => Some((|| {
                let key = cx.text(&args[0].value)?;
                Ok(V::new(format!("crate::livewire::request_has(cx.request(), {})", str_ref(&key)), Ty::Bool))
            })()),
            "RateLimiter" => Some((|| {
                let key = text_arg(cx, args, 0, "RateLimiter")?;
                let (max, decay) = self.limits.get(&key_of(&args[0])).copied().ok_or_else(|| Gap::Untyped(format!("RateLimiter::{name}() for a key never checked with tooManyAttempts()")))?;
                let limit = format!("{max}, {decay}");
                Self::asynchronous(cx);
                let key = str_ref(&key);
                match name {
                    "tooManyAttempts" => Ok(V::new(format!("crate::livewire::too_many_attempts({key}, {limit}).await?"), Ty::Bool)),
                    "availableIn" => Ok(V::new(format!("crate::livewire::available_in({key}, {limit}).await?"), Ty::Int("i64"))),
                    "increment" | "hit" => Ok(V::new(format!("crate::livewire::hit({key}, {limit}).await?"), Ty::Unit)),
                    "clear" => Ok(V::new(format!("laravel::rate_limit::clear({key}).await?"), Ty::Unit)),
                    other => Err(Gap::Unbound(format!("RateLimiter::{other}()"))),
                }
            })()),
            _ => None,
        }
    }

    fn class_const(&self, _cx: &mut Ctx<'_>, class: &str, name: &str) -> Option<Lowered<V>> {
        let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
        let value = match (short, name) {
            ("Password", "PASSWORD_RESET") => "passwords.reset",
            ("Password", "RESET_LINK_SENT") => "passwords.sent",
            ("Password", "INVALID_USER") => "passwords.user",
            ("Password", "INVALID_TOKEN") => "passwords.token",
            ("Password", "RESET_THROTTLED") => "passwords.throttled",
            _ => return None,
        };
        Some(Ok(V::new(rust_string(value), Ty::StrRef)))
    }

    fn call(&self, cx: &mut Ctx<'_>, name: &str, args: &[Arg]) -> Option<Lowered<V>> {
        match name {
            "__" | "trans" => Some((|| {
                let key = match args.first().map(|a| &a.value) {
                    Some(Expr::Str(key)) => rust_string(key),
                    Some(other) => str_ref(&cx.text(other)?),
                    None => return Err(Gap::Unsupported("__() arity".into())),
                };
                let mut pairs = Vec::new();
                if let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) {
                    for (k, v) in items {
                        let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("translation replacement with a computed key".into())) };
                        let v = cx.expr(v, None)?;
                        pairs.push(format!("({}, {})", rust_string(k), super::super::cart::bind::replacement(&v)));
                    }
                }
                Ok(V::new(format!("crate::livewire::trans({key}, &[{}])", pairs.join(", ")), Ty::Str))
            })()),
            "route" => Some(self.route(cx, args)),
            "session" if matches!(args, [Arg { value: Expr::Array(_), .. }]) => Some((|| {
                let [Arg { value: Expr::Array(items), .. }] = args else { unreachable!() };
                cx.fallible = true;
                let mut puts = Vec::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("session() with a computed key".into())) };
                    puts.push(format!("cx.request().session()?.put({}, {});", rust_string(k), self.json(cx, v)?));
                }
                let last = puts.pop().unwrap_or_default();
                Ok(V::new(format!("{}{}", puts.iter().map(|p| format!("{p}\n")).collect::<String>(), last.trim_end_matches(';')), Ty::Unit))
            })()),
            "url" if args.len() == 1 => Some((|| {
                let path = cx.text(&args[0].value)?;
                Ok(V::new(format!("laravel::url::to({})", str_ref(&path)), Ty::Str))
            })()),
            "report" if args.len() == 1 => Some((|| {
                let error = cx.expr(&args[0].value, None)?;
                if error.ty != Ty::Other("laravel::Error".into()) {
                    return Err(Gap::Untyped(format!("report() of {}", error.ty)));
                }
                Ok(V::new(format!("laravel::report({})", error.code), Ty::Unit))
            })()),
            "abort" => Some((|| {
                let Some(Expr::Int(code)) = args.first().map(|a| &a.value) else { return Err(Gap::Untyped("abort() with a computed status".into())) };
                cx.fallible = true;
                match args.get(1) {
                    None => Ok(V::new(format!("crate::livewire::abort({code}, None)?"), Ty::Unit)),
                    Some(message) => {
                        let message = cx.text(&message.value)?;
                        Ok(V::new(format!("crate::livewire::abort({code}, Some({}))?", message.owned()), Ty::Unit))
                    }
                }
            })()),
            "session" if args.is_empty() => None,
            _ => None,
        }
    }
}

fn db_call(stmt: &Stmt, method: &str) -> bool {
    matches!(stmt, Stmt::Expr(Expr::Static(class, name, args)) if class.trim_start_matches('\\').rsplit('\\').next() == Some("DB") && name == method && args.is_empty())
}

fn assigned_vars(stmts: &[Stmt], top: bool, out: &mut Vec<(String, bool)>) {
    for stmt in stmts {
        match stmt {
            Stmt::Expr(Expr::Assign(target, _)) => {
                if let Expr::Var(v) = &**target
                    && !out.iter().any(|(n, _)| n == v)
                {
                    out.push((v.clone(), top));
                }
            }
            Stmt::If(arms, otherwise) => {
                for (_, body) in arms {
                    assigned_vars(body, false, out);
                }
                if let Some(body) = otherwise {
                    assigned_vars(body, false, out);
                }
            }
            Stmt::Foreach(_, _, _, body) => assigned_vars(body, false, out),
            _ => {}
        }
    }
}

fn manual_transaction(body: &[Stmt], catches: &[(Vec<String>, Option<String>, Vec<Stmt>)]) -> Option<(Vec<Stmt>, Stmt)> {
    let commit = body.iter().position(|s| db_call(s, "commit"))?;
    let (inside, after) = (&body[..commit], &body[commit + 1..]);
    let [(types, var, handler)] = catches else { return None };
    let handler: Vec<Stmt> = handler.iter().filter(|s| !db_call(s, "rollBack")).cloned().collect();
    let mut closure_body = Vec::new();
    for stmt in inside {
        match stmt {
            Stmt::If(arms, None) if arms.len() == 1 && arms[0].1.first().is_some_and(|s| db_call(s, "rollBack")) => {
                let (cond, block) = &arms[0];
                let Some((Stmt::Return(Some(last)), middle)) = block[1..].split_last() else { return None };
                let mut exit = middle.to_vec();
                exit.push(Stmt::Expr(last.clone()));
                exit.push(Stmt::Return(Some(Expr::Call(super::super::lower::ROLLED_BACK.into(), Vec::new()))));
                closure_body.push(Stmt::If(vec![(cond.clone(), exit)], None));
            }
            other => closure_body.push(other.clone()),
        }
    }
    let used_after = format!("{after:?}");
    let mut assigned = Vec::new();
    assigned_vars(inside, true, &mut assigned);
    let escaping: Vec<(String, bool)> = assigned.into_iter().filter(|(name, _)| used_after.contains(&format!("Var({name:?})"))).collect();
    let declared: Vec<Stmt> = escaping.iter().filter(|(_, top)| !top).map(|(name, _)| Stmt::Expr(Expr::Assign(Box::new(Expr::Var(name.clone())), Box::new(Expr::Null)))).collect();
    let names = escaping.iter().filter(|(_, top)| *top).map(|(name, _)| (None, Expr::Str(name.clone()))).collect();
    let closure = super::super::ast::Closure { params: Vec::new(), body: super::super::ast::Body::Block(closure_body) };
    let mut try_body = vec![Stmt::Expr(Expr::Call(super::super::lower::TRANSACTION.into(), vec![Arg { name: None, value: Expr::Closure(closure) }, Arg { name: None, value: Expr::Array(names) }]))];
    try_body.extend(after.iter().cloned());
    Some((declared, Stmt::Try(try_body, vec![(types.clone(), var.clone(), handler)])))
}

pub fn rewrite(stmts: &[Stmt], silent: &dyn Fn(&str) -> bool, notes: &mut BTreeSet<String>) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut iter = stmts.iter().peekable();
    while let Some(stmt) = iter.next() {
        if db_call(stmt, "beginTransaction")
            && let Some(Stmt::Try(body, catches)) = iter.peek()
            && let Some((declared, rewritten)) = manual_transaction(body, catches)
        {
            iter.next();
            out.extend(declared);
            out.push(stmt.clone());
            out.extend(rewrite(&[rewritten], silent, notes));
            continue;
        }
        if let Stmt::Expr(Expr::Assign(target, value)) = stmt
            && let (Expr::Var(var), Expr::New(class, args)) = (&**target, &**value)
            && let [Arg { value: Expr::Array(_), name: None }] = args.as_slice()
            && let Some(Stmt::Expr(Expr::Method(owner, save, save_args))) = iter.peek()
            && save == "save"
            && save_args.is_empty()
            && matches!(&**owner, Expr::Var(v) if v == var)
        {
            iter.next();
            out.push(Stmt::Expr(Expr::Assign(target.clone(), Box::new(Expr::Static(class.clone(), "create".into(), args.clone())))));
            continue;
        }
        match stmt {
            Stmt::Expr(Expr::Call(f, args)) if f == "event" => {
                if let [Arg { value: Expr::New(class, _), .. }] = args.as_slice()
                    && silent(class)
                {
                    notes.insert(format!("event({class}) has no listeners and is dropped"));
                    continue;
                }
                out.push(stmt.clone());
            }
            Stmt::Expr(Expr::Method(recv, name, args)) if matches!(name.as_str(), "forceFill" | "fill") && matches!(&**recv, Expr::Var(_)) => {
                match args.as_slice() {
                    [Arg { value: Expr::Array(items), .. }] if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                        for (k, v) in items {
                            let Some(Expr::Str(k)) = k else { continue };
                            out.push(Stmt::Expr(Expr::Assign(Box::new(Expr::Prop(recv.clone(), k.clone(), false)), Box::new(v.clone()))));
                        }
                    }
                    _ => out.push(stmt.clone()),
                }
            }
            Stmt::If(arms, None) if arms.len() == 1 && matches!(&arms[0].0, Expr::Var(_)) && saved_later(stmts, stmt, &arms[0].1) => {
                let (cond, body) = &arms[0];
                for inner in body {
                    let Stmt::Expr(Expr::Assign(target, value)) = inner else { unreachable!() };
                    out.push(Stmt::Expr(Expr::Assign(target.clone(), Box::new(Expr::Ternary(Box::new(cond.clone()), Some(value.clone()), target.clone())))));
                }
            }
            Stmt::If(arms, otherwise) => out.push(Stmt::If(
                arms.iter().map(|(c, b)| (rewrite_expr(&exists_test(c), silent, notes), rewrite(b, silent, notes))).collect(),
                otherwise.as_ref().map(|b| rewrite(b, silent, notes)),
            )),
            Stmt::Foreach(subject, key, value, body) => out.push(Stmt::Foreach(subject.clone(), key.clone(), value.clone(), rewrite(body, silent, notes))),
            Stmt::Try(body, catches) => out.push(Stmt::Try(
                rewrite(body, silent, notes),
                catches.iter().map(|(t, v, b)| (t.clone(), v.clone(), rewrite(b, silent, notes))).collect(),
            )),
            Stmt::Expr(e) => out.push(Stmt::Expr(rewrite_expr(e, silent, notes))),
            Stmt::Return(Some(e)) => out.push(Stmt::Return(Some(rewrite_expr(e, silent, notes)))),
            other => out.push(other.clone()),
        }
    }
    out
}

fn exists_test(cond: &Expr) -> Expr {
    match cond {
        Expr::Prop(owner, name, false) if name == "exists" && matches!(&**owner, Expr::Var(_)) => (**owner).clone(),
        other => other.clone(),
    }
}

fn saved_later(stmts: &[Stmt], at: &Stmt, body: &[Stmt]) -> bool {
    let mut owner = None;
    for inner in body {
        let Stmt::Expr(Expr::Assign(target, _)) = inner else { return false };
        let Expr::Prop(recv, _, false) = &**target else { return false };
        let Expr::Var(v) = &**recv else { return false };
        if v == "this" || owner.is_some_and(|o: &String| o != v) {
            return false;
        }
        owner = Some(v);
    }
    let Some(owner) = owner else { return false };
    let after = stmts.iter().skip_while(|s| !std::ptr::eq(*s, at)).skip(1);
    after.into_iter().any(|s| matches!(s, Stmt::Expr(Expr::Method(recv, name, args)) if name == "save" && args.is_empty() && matches!(&**recv, Expr::Var(v) if v == owner)))
}

fn rewrite_expr(e: &Expr, silent: &dyn Fn(&str) -> bool, notes: &mut BTreeSet<String>) -> Expr {
    match e {
        Expr::Assign(target, value) => Expr::Assign(target.clone(), Box::new(rewrite_expr(value, silent, notes))),
        Expr::Static(class, name, args) => Expr::Static(class.clone(), name.clone(), args.iter().map(|a| rewrite_arg(a, silent, notes)).collect()),
        Expr::Method(recv, name, args) => Expr::Method(recv.clone(), name.clone(), args.iter().map(|a| rewrite_arg(a, silent, notes)).collect()),
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(|a| rewrite_arg(a, silent, notes)).collect()),
        other => other.clone(),
    }
}

fn rewrite_arg(arg: &Arg, silent: &dyn Fn(&str) -> bool, notes: &mut BTreeSet<String>) -> Arg {
    let value = match &arg.value {
        Expr::Closure(closure) => {
            let mut closure = closure.clone();
            if let super::super::ast::Body::Block(body) = &closure.body {
                closure.body = super::super::ast::Body::Block(rewrite(body, silent, notes));
            }
            Expr::Closure(closure)
        }
        other => rewrite_expr(other, silent, notes),
    };
    Arg { name: arg.name.clone(), value }
}

