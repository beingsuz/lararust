use super::lower::{HelperKind, Lower, Lowered, Val};
use super::shape::{coerce_field, is_config_arg, is_this, stored_name};
use crate::native::ast::{Arg, Expr};
use crate::native::lower::Gap;
use crate::native::ty::Ty;
use crate::naming::{ident, rust_string, snake};

impl Lower<'_> {
    pub(super) fn translate(&mut self, args: &[Arg]) -> Lowered<Val> {
        let Some(Arg { value: Expr::Str(key), .. }) = args.first() else {
            return Err(Gap::Unsupported("__() with a computed key".into()));
        };
        let text = self.env.lang.get(key).ok_or_else(|| Gap::Unbound(format!("translation {key}")))?;
        let mut code = rust_string(text);
        let mut ty = Ty::StrRef;
        if let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) {
            code.push_str(".to_owned()");
            for (k, v) in items {
                let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("translation replacement key".into())) };
                let v = self.expr(v)?;
                code = format!("{code}.replace({}, &{}.to_string())", rust_string(&format!(":{k}")), v.code);
            }
            ty = Ty::Str;
        }
        self.notes.push(format!("__('{key}') is bound to lang/en"));
        Ok(Val::new(code, ty))
    }

    pub(super) fn model_query(&mut self, model: &str, chain: &[(&str, &[Arg])]) -> Lowered<Val> {
        let info = self.env.schema.model(model).ok_or_else(|| Gap::Unbound(format!("model {model}")))?.clone();
        let mut code = format!("crate::models::{model}::query()");
        let mut calls = chain.iter();
        let mut finish = None;
        for (name, args) in calls.by_ref() {
            match (*name, *args) {
                ("whereNotNull" | "whereNull", [Arg { value: Expr::Str(col), .. }]) => {
                    let (field, _) = info.field(col).ok_or_else(|| Gap::Unbound(format!("{model}.{col}")))?;
                    let op = if *name == "whereNull" { "is_null" } else { "is_not_null" };
                    code.push_str(&format!(".filter(crate::models::{model}::{field}.{op}())"));
                }
                ("where", [Arg { value: Expr::Str(col), .. }, rest @ ..]) => {
                    let (field, fty) = info.field(col).ok_or_else(|| Gap::Unbound(format!("{model}.{col}")))?;
                    let (op, value) = match rest {
                        [v] => ("eq", &v.value),
                        [Arg { value: Expr::Str(op), .. }, v] => (
                            match op.as_str() {
                                "<" => "lt",
                                ">" => "gt",
                                "=" => "eq",
                                "<=" => "le",
                                ">=" => "ge",
                                other => return Err(Gap::Unsupported(format!("where operator {other}"))),
                            },
                            &v.value,
                        ),
                        _ => return Err(Gap::Unsupported("where arity".into())),
                    };
                    let v = self.expr(value)?;
                    let arg = match (&fty, &v.ty) {
                        (Ty::Timestamp | Ty::Opt(_), Ty::Zoned) => format!("&{}", v.code),
                        (Ty::Str, Ty::StrRef) => v.code.clone(),
                        _ if fty == v.ty => format!("&{}", v.code),
                        _ => return Err(Gap::Untyped(format!("{model}.{col} compared with {:?}", v.ty))),
                    };
                    code.push_str(&format!(".filter(crate::models::{model}::{field}.{op}({arg}))"));
                }
                ("delete", []) => {
                    finish = Some(("delete", Ty::Unit));
                    break;
                }
                ("first", []) => {
                    finish = Some(("first", Ty::Opt(Box::new(Ty::Model(model.to_owned())))));
                    break;
                }
                (other, _) => return Err(Gap::Unbound(format!("{model}::{other}() in a query"))),
            }
        }
        let Some((last, ty)) = finish else { return Err(Gap::Unsupported("query without a terminal call".into())) };
        if calls.next().is_some() {
            return Err(Gap::Unsupported("chained call after a query terminal".into()));
        }
        self.is_async = true;
        self.fallible = true;
        Ok(Val::new(format!("{code}.{last}().await?"), ty))
    }

    pub(super) fn ulid_lookup(&mut self, model: &str, method: &str, value: Val) -> Lowered<Val> {
        self.is_async = true;
        self.fallible = true;
        let parse = match value.ty {
            Ty::Opt(_) => format!("{}.and_then(|ulid| ulid.parse::<laravel::str::Ulid>().ok())", value.code),
            Ty::Str | Ty::StrRef => format!("{}.parse::<laravel::str::Ulid>().ok()", value.code),
            other => return Err(Gap::Untyped(format!("{other:?} as a ulid"))),
        };
        let call = match method {
            "findValid" => format!("crate::models::{model}::find_valid(ulid).await?"),
            _ => format!("crate::models::{model}::first_where(crate::models::{model}::ulid.eq(ulid)).await?"),
        };
        Ok(Val::new(
            format!("match {parse} {{ Some(ulid) => {call}, None => None }}"),
            Ty::Opt(Box::new(Ty::Model(model.to_owned()))),
        ))
    }

    pub(super) fn model_has(&self, model: &str, method: &str) -> bool {
        self.env.model_methods.get(model).is_some_and(|m| m.contains(method))
    }

    pub(super) fn call(&mut self, name: &str, args: &[Arg]) -> Lowered<Val> {
        match (name, args) {
            ("now", []) => Ok(Val::new("laravel::now()", Ty::Zoned)),
            ("auth", []) => Ok(Val::new("", Ty::Other("AuthFacade".into()))),
            ("config", [Arg { value: Expr::Str(key), .. }, default]) if key.starts_with("settings.") => {
                let read = self.call("config", &args[..1])?;
                let d = self.expr(&default.value)?;
                match (&read.ty, &d.ty) {
                    (Ty::Opt(inner), Ty::StrRef) if **inner == Ty::Str => {
                        Ok(Val::new(format!("{}.unwrap_or_else(|| {}.to_owned())", read.code, d.code), Ty::Str))
                    }
                    (Ty::Opt(inner), Ty::Bool) if **inner == Ty::Bool => Ok(Val::new(format!("{}.unwrap_or({})", read.code, d.code), Ty::Bool)),
                    _ => Err(Gap::Untyped(format!("default for {key}"))),
                }
            }
            ("in_array", [needle, haystack, Arg { value: Expr::Bool(true), .. }]) => {
                let n = self.expr(&needle.value)?;
                let h = self.expr(&haystack.value)?;
                if h.ty != Ty::List(Box::new(Ty::StrRef)) {
                    return Err(Gap::Untyped(format!("in_array over {:?}", h.ty)));
                }
                let needle = match n.ty {
                    Ty::Str => format!("&{}.as_str()", n.code),
                    Ty::StrRef => format!("&{}", n.code),
                    other => return Err(Gap::Untyped(format!("in_array needle {other:?}"))),
                };
                Ok(Val::new(format!("{}.contains({needle})", h.code), Ty::Bool))
            }
            ("hash", [Arg { value: Expr::Str(algo), .. }, value]) if algo == "sha256" => {
                let v = self.expr(&value.value)?;
                let input = match &v.ty {
                    Ty::Opt(inner) if **inner == Ty::StrRef => format!("{}.unwrap_or_default()", v.code),
                    Ty::Str => format!("&{}", v.code),
                    Ty::StrRef => v.code.clone(),
                    other => return Err(Gap::Untyped(format!("hash of {other:?}"))),
                };
                self.needs.insert("sha2");
                Ok(Val::new(format!("hex::encode(<sha2::Sha256 as sha2::Digest>::digest({input}))"), Ty::Str))
            }
            ("config", [Arg { value: Expr::Str(key), .. }]) if key.starts_with("settings.") => {
                let setting = &key["settings.".len()..];
                let kind = self.env.schema.settings.get(setting).ok_or_else(|| Gap::Unbound(format!("setting {setting}")))?;
                let (accessor, ty) = match kind.as_str() {
                    "boolean" => ("flag", Ty::Bool),
                    "" | "string" | "text" => ("text", Ty::Str),
                    other => return Err(Gap::Unbound(format!("setting {setting} of type {other}"))),
                };
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("crate::settings::{accessor}({}).await?", rust_string(setting)), Ty::Opt(Box::new(ty))))
            }
            ("request", []) => Ok(self.vars["request"].clone()),
            ("session", []) => Ok(Val::new(self.session(), Ty::Other("SessionRef".into()))),
            ("__", _) => self.translate(args),
            ("route", [Arg { value: Expr::Str(route), .. }]) => {
                let path = self.env.schema.routes.get(route).ok_or_else(|| Gap::Unbound(format!("route {route}")))?;
                Ok(Val::new(format!("laravel::url::to({})", rust_string(&format!("/{}", path.trim_start_matches('/')))), Ty::Str))
            }
            ("url", [Arg { value: Expr::Str(path), .. }]) => Ok(Val::new(format!("laravel::url::to({})", rust_string(path)), Ty::Str)),
            ("strtolower", [v]) => {
                let v = self.expr(&v.value)?;
                match v.ty {
                    Ty::Str | Ty::StrRef => Ok(Val::new(format!("{}.to_lowercase()", v.code), Ty::Str)),
                    _ => Err(Gap::Untyped("strtolower operand".into())),
                }
            }
            ("str_starts_with", [h, n]) => {
                let h = self.expr(&h.value)?;
                let n = self.expr(&n.value)?;
                let needle = if n.ty == Ty::Str { format!("&{}", n.code) } else { n.code };
                Ok(Val::new(format!("{}.starts_with({needle})", h.code), Ty::Bool))
            }
            ("substr", [s, Arg { value: Expr::Int(0), .. }, Arg { value: Expr::Int(len), .. }]) => {
                let s = self.expr(&s.value)?;
                if s.ty != Ty::StrRef {
                    return Err(Gap::Untyped("substr subject".into()));
                }
                Ok(Val::new(
                    format!("{{\n    let subject = {};\n    subject[..subject.floor_char_boundary({len})].to_owned()\n}}", s.code),
                    Ty::Str,
                ))
            }
            ("redirect", [url]) => {
                let url = self.url(&url.value)?;
                Ok(Val::new(format!("laravel::http::Redirect::to({url}).into_response()"), Ty::Other("Response".into())))
            }
            ("redirect", []) => Ok(Val::new("", Ty::Other("Redirector".into()))),
            ("app", [Arg { value: Expr::ClassConst(class, c), .. }]) if c == "class" => {
                let fqcn = self.resolve(class);
                let action = self.env.actions.get(&fqcn).ok_or_else(|| Gap::Unbound(format!("app({class})")))?;
                Ok(Val::new(action.clone(), Ty::Other("Action".into())))
            }
            ("event", [Arg { value: Expr::New(class, ctor), .. }]) => {
                let fqcn = self.resolve(class);
                let (rust, fields) = self.env.events.get(&fqcn).ok_or_else(|| Gap::Unbound(format!("event {class}")))?.clone();
                if fields.len() != ctor.len() {
                    return Err(Gap::Unsupported(format!("event {class} arity")));
                }
                let mut inits = Vec::new();
                for (field, arg) in fields.iter().zip(ctor) {
                    let v = self.expr(&arg.value)?;
                    let value = match v.ty {
                        Ty::Model(_) => format!("{}.clone()", v.code),
                        _ => v.code,
                    };
                    inits.push(if value == *field { value } else { format!("{field}: {value}") });
                }
                self.is_async = true;
                self.fallible = true;
                let event = format!("crate::events::{rust} {{ {} }}", inits.join(", "));
                let mut code = format!("laravel::event::dispatch({event}).await?");
                for listener in self.env.request_listeners.get(&rust).into_iter().flatten() {
                    code = format!("{code};\ncrate::listeners::{listener}(request, &{event}).await?");
                }
                Ok(Val::new(if code.contains('\n') { format!("{{\n{}\n}}", super::super::lower::indent(&code, 1)) } else { code }, Ty::Unit))
            }
            ("random_int", [Arg { value: Expr::Int(1), .. }, _]) if self.vars.contains_key("@lottery") => {
                Ok(Val::new("", Ty::Other("LotteryDraw".into())))
            }
            (other, _) => Err(Gap::Unbound(format!("{other}()"))),
        }
    }

    pub(super) fn resolve(&self, class: &str) -> String {
        if let Some(fq) = class.strip_prefix('\\') {
            return fq.to_owned();
        }
        let (head, tail) = class.split_once('\\').map_or((class, None), |(h, t)| (h, Some(t)));
        match self.unit.uses.iter().find(|(alias, _)| alias == head) {
            Some((_, fq)) => tail.map_or_else(|| fq.clone(), |t| format!("{fq}\\{t}")),
            None => class.to_owned(),
        }
    }

    pub(super) fn borrow(&self, v: &Val) -> String {
        if self.refs.contains(&v.code) { v.code.clone() } else { format!("&{}", v.code) }
    }

    pub(super) fn static_call(&mut self, class: &str, name: &str, args: &[Arg]) -> Lowered<Val> {
        let short = class.rsplit('\\').next().unwrap_or(class);
        match (short, name, args) {
            ("Session", _, _) => {
                let session = self.session();
                self.session_call(&session, name, args)
            }
            ("Auth", _, _) => self.auth_call(name, args),
            ("App", "setLocale", [locale]) => {
                let locale = self.expr(&locale.value)?;
                match locale.ty {
                    Ty::Str => Ok(Val::new(format!("crate::support::set_locale(&{})", locale.code), Ty::Unit)),
                    Ty::StrRef => Ok(Val::new(format!("crate::support::set_locale({})", locale.code), Ty::Unit)),
                    Ty::Opt(inner) if *inner == Ty::Str => Ok(Val::new(format!("crate::support::set_locale({}.as_deref().unwrap_or_default())", locale.code), Ty::Unit)),
                    other => Err(Gap::Untyped(format!("{other:?} passed to App::setLocale()"))),
                }
            }
            ("Cookie", "get", [Arg { value: Expr::Str(n), .. }]) => Ok(Val::new(format!("request.cookie({})", rust_string(n)), Ty::Opt(Box::new(Ty::Str)))),
            ("Cookie", "queue", [Arg { value: Expr::Static(c, forget, fargs), .. }]) if c == "Cookie" && forget == "forget" => {
                let [Arg { value: Expr::Str(n), .. }] = fargs.as_slice() else { return Err(Gap::Unsupported("Cookie::forget".into())) };
                self.fallible = true;
                self.needs.insert("queue_cookie");
                Ok(Val::new(format!("super::queue_cookie(request, laravel::cookie::Removal::from({}))?", rust_string(n)), Ty::Unit))
            }
            ("Cookie", "queue", [Arg { value: Expr::Str(n), .. }, value, minutes]) => {
                let v = self.expr(&value.value)?;
                let value = match v.ty {
                    Ty::Ulid | Ty::Int(_) => format!("{}.to_string()", v.code),
                    Ty::Str | Ty::StrRef => v.code,
                    other => return Err(Gap::Untyped(format!("cookie value {other:?}"))),
                };
                let m = self.expr(&minutes.value)?;
                if !matches!(m.ty, Ty::Int(_)) {
                    return Err(Gap::Untyped("cookie lifetime".into()));
                }
                self.fallible = true;
                self.needs.insert("queue_cookie");
                Ok(Val::new(
                    format!(
                        "super::queue_cookie(request, laravel::cookie::Cookie::new({}, {value}).max_age(laravel::time::ToSpan::minutes(i64::from({}))))?",
                        rust_string(n),
                        m.code
                    ),
                    Ty::Unit,
                ))
            }
            ("RateLimiter", "increment" | "hit" | "clear", [key, rest @ ..]) => {
                let key = self.string(&key.value)?;
                self.is_async = true;
                self.fallible = true;
                if name == "clear" {
                    return Ok(Val::new(format!("laravel::rate_limit::clear(&{}).await?", key.code), Ty::Unit));
                }
                let max = self
                    .throttles
                    .iter()
                    .find(|(k, _)| *k == key.code)
                    .map(|(_, m)| *m)
                    .ok_or_else(|| Gap::Unsupported(format!("RateLimiter::{name} without a tooManyAttempts check")))?;
                if !rest.is_empty() {
                    return Err(Gap::Unsupported("RateLimiter decay".into()));
                }
                Ok(Val::new(
                    format!("laravel::rate_limit::hit(&{}, laravel::rate_limit::Limit::per_minute({max})).await?", key.code),
                    Ty::Unit,
                ))
            }
            ("RateLimiter", "availableIn", [key]) => {
                let key = self.string(&key.value)?;
                let t = self.vars.get(&format!("@throttle:{}", key.code)).cloned().ok_or_else(|| Gap::Unsupported("availableIn without a check".into()))?;
                Ok(Val::new(format!("{}.as_ref().err().map_or(0, |throttle| throttle.retry_after().as_secs())", t.code), Ty::Int("u64")))
            }
            ("Hash", "check", [plain, hashed]) => {
                let p = self.expr(&plain.value)?;
                let h = self.expr(&hashed.value)?;
                if !matches!(p.ty, Ty::StrRef | Ty::Str) || h.ty != Ty::Other("laravel::hash::PasswordHash".into()) {
                    return Err(Gap::Untyped("Hash::check operands".into()));
                }
                self.is_async = true;
                Ok(Val::new(format!("laravel::hash::check({}, &{}).await", p.code, h.code), Ty::Bool))
            }
            ("Cache", "has", [key]) => {
                let key = self.string(&key.value)?;
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("laravel::cache::has(&{}).await?", key.code), Ty::Bool))
            }
            ("Cache", "put", [key, value, Arg { value: Expr::Int(seconds), .. }]) => {
                let key = self.string(&key.value)?;
                let v = self.expr(&value.value)?;
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(
                    format!("laravel::cache::put(&{}, {}, laravel::time::ToSpan::seconds({seconds}_i64)).await?", key.code, v.code),
                    Ty::Unit,
                ))
            }
            ("Carbon", "now", []) => Ok(Val::new("laravel::now()", Ty::Zoned)),
            (model, "findValid" | "firstWhere", _) if self.env.schema.model(model).is_some() => {
                let (lookup, value) = match (name, args) {
                    ("findValid", [v]) => ("findValid", &v.value),
                    ("firstWhere", [Arg { value: Expr::Str(col), .. }, v]) if col == "ulid" => ("firstWhere", &v.value),
                    _ => return Err(Gap::Unsupported(format!("{model}::{name}"))),
                };
                if lookup == "findValid" && !self.model_has(model, "find_valid") {
                    return Err(Gap::Pending(format!("{model}::findValid")));
                }
                let v = self.expr(value)?;
                self.ulid_lookup(model, lookup, v)
            }
            (model, "findOrfail" | "findOrFail", [id]) if self.env.schema.model(model).is_some() => {
                let id = self.expr(&id.value)?;
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("crate::models::{model}::find_or_fail({}).await?", id.code), Ty::Model(model.to_owned())))
            }
            (model, "create", [Arg { value: Expr::Array(items), .. }]) if self.env.schema.model(model).is_some() => self.create(model, items),
            (model, "where" | "whereNull" | "whereNotNull", _) if self.env.schema.model(model).is_some() => {
                let (base, chain) = (model.to_owned(), vec![(name, args)]);
                self.model_query(&base, &chain)
            }
            _ => Err(Gap::Unbound(format!("{short}::{name}()"))),
        }
    }

    pub(super) fn create(&mut self, model: &str, items: &[(Option<Expr>, Expr)]) -> Lowered<Val> {
        let info = self.env.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?.clone();
        let mut fields = Vec::new();
        for (key, value) in items {
            let Some(Expr::Str(col)) = key else { return Err(Gap::Unsupported("create() with a computed key".into())) };
            let (field, ty) = info.field(col).ok_or_else(|| Gap::Unbound(format!("{model}.{col}")))?;
            let v = self.expr(value)?;
            let code = coerce_field(&v, &ty).ok_or_else(|| Gap::Untyped(format!("{model}.{col} = {:?}", v.ty)))?.replace('\n', "\n    ");
            fields.push(format!("    {field}: {code},"));
        }
        self.is_async = true;
        self.fallible = true;
        Ok(Val::new(
            format!("laravel::model::create!(crate::models::{model} {{\n{}\n}})\n.await?", fields.join("\n")),
            Ty::Model(model.to_owned()),
        ))
    }

    pub(super) fn session_call(&mut self, session: &str, name: &str, args: &[Arg]) -> Lowered<Val> {
        match (name, args) {
            ("get", [key]) if !matches!(key.value, Expr::Str(_)) => {
                let k = self.expr(&key.value)?;
                if k.ty != Ty::StrRef {
                    return Err(Gap::Untyped("session key".into()));
                }
                Ok(Val::new(format!("{session}.get::<String>({})", k.code), Ty::Opt(Box::new(Ty::Str))))
            }
            ("put", [key, value]) if !matches!(key.value, Expr::Str(_)) => {
                let k = self.expr(&key.value)?;
                let v = self.expr(&value.value)?;
                if k.ty != Ty::StrRef || !matches!(v.ty, Ty::StrRef | Ty::Str) {
                    return Err(Gap::Untyped("session key or value".into()));
                }
                Ok(Val::new(format!("{session}.put({}, {})", k.code, v.code), Ty::Unit))
            }
            ("has", [Arg { value: Expr::Str(k), .. }]) => Ok(Val::new(format!("{session}.has({})", rust_string(k)), Ty::Bool)),
            ("get", [Arg { value: Expr::Str(k), .. }]) => {
                let ty = self.stored_type(k);
                let rust = match &ty {
                    Ty::Other(s) => s.clone(),
                    _ => "String".into(),
                };
                Ok(Val::new(format!("{session}.get::<{rust}>({})", rust_string(k)), Ty::Opt(Box::new(ty))))
            }
            ("forget", [Arg { value: Expr::Str(k), .. }]) => Ok(Val::new(format!("{session}.forget({})", rust_string(k)), Ty::Unit)),
            ("put", [Arg { value: Expr::Str(k), .. }, value]) => {
                let v = match &value.value {
                    Expr::Array(items) => self.stored(k, items)?,
                    other => self.expr(other)?,
                };
                let code = match v.ty {
                    Ty::Ulid => format!("{}.to_string()", v.code),
                    _ => v.code,
                };
                Ok(Val::new(format!("{session}.put({}, {code})", rust_string(k)), Ty::Unit))
            }
            ("pull", [Arg { value: Expr::Str(k), .. }, default]) => {
                let d = self.expr(&default.value)?;
                if d.ty != Ty::Str {
                    return Err(Gap::Untyped("pull default".into()));
                }
                Ok(Val::new(format!("{session}.pull::<String>({}).unwrap_or_else(|| {})", rust_string(k), d.code), Ty::Str))
            }
            ("regenerate" | "invalidate" | "regenerateToken", []) => {
                self.fallible = true;
                Ok(Val::new(format!("{session}.{}()?", snake(name)), Ty::Unit))
            }
            (other, _) => Err(Gap::Unbound(format!("Session::{other}()"))),
        }
    }

    pub(super) fn stored_type(&self, key: &str) -> Ty {
        let name = stored_name(key);
        if self.env.stored.contains_key(&name) { Ty::Other(name) } else { Ty::Str }
    }

    pub(super) fn stored(&mut self, key: &str, items: &[(Option<Expr>, Expr)]) -> Lowered<Val> {
        let name = stored_name(key);
        let fields = self.env.stored.get(&name).ok_or_else(|| Gap::Untyped(format!("session value {key}")))?.clone();
        let mut inits = Vec::new();
        for ((k, v), (field, ty)) in items.iter().zip(&fields) {
            let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("stored key".into())) };
            if k != field {
                return Err(Gap::Unsupported("stored field order".into()));
            }
            let v = self.expr(v)?;
            let code = match (ty, &v.ty) {
                (Ty::Zoned, Ty::Zoned) => format!("{}.timestamp()", v.code),
                (a, b) if a == b => v.code,
                (Ty::Int(_), Ty::Int(_)) => v.code,
                (Ty::Bool, Ty::Bool) => v.code,
                _ => return Err(Gap::Untyped(format!("{name}.{field}"))),
            };
            let f = ident(field);
            inits.push(if code == f { f } else { format!("{f}: {code}") });
        }
        self.needs.insert("stored");
        Ok(Val::new(format!("{name} {{ {} }}", inits.join(", ")), Ty::Other(name)))
    }

    pub(super) fn auth_call(&mut self, name: &str, args: &[Arg]) -> Lowered<Val> {
        let session = self.session();
        self.needs.insert("auth");
        match (name, args) {
            ("check", []) => {
                self.is_async = true;
                Ok(Val::new(format!("super::auth_check({session}).await?"), Ty::Bool))
            }
            ("id", []) => {
                self.is_async = true;
                Ok(Val::new(format!("super::auth_id({session}).await?"), Ty::Opt(Box::new(Ty::Int("u64")))))
            }
            ("user", []) => {
                self.is_async = true;
                Ok(Val::new(format!("super::auth_user({session}).await?"), Ty::Opt(Box::new(Ty::Model("User".into())))))
            }
            ("login", [user]) => {
                let u = self.expr(&user.value)?;
                if u.ty != Ty::Model("User".into()) {
                    return Err(Gap::Untyped("Auth::login argument".into()));
                }
                let arg = self.borrow(&u);
                Ok(Val::new(format!("super::auth_login({session}, {arg})?"), Ty::Unit))
            }
            ("logout", []) => {
                let mut code = format!("super::auth_logout({session})");
                for listener in self.env.request_listeners.get("logout").into_iter().flatten() {
                    self.is_async = true;
                    self.fallible = true;
                    code = format!("{{\n    {code};\n    crate::listeners::{listener}(request).await?\n}}");
                }
                Ok(Val::new(code, Ty::Unit))
            }
            (other, _) => Err(Gap::Unbound(format!("Auth::{other}()"))),
        }
    }

    pub(super) fn method(&mut self, recv: &Expr, name: &str, args: &[Arg]) -> Lowered<Val> {
        let mut chain = vec![(name, args)];
        let mut base = recv;
        while let Expr::Method(r, n, a) = base {
            chain.push((n.as_str(), a.as_slice()));
            base = r;
        }
        if let Expr::Static(class, n, a) = base
            && self.env.schema.model(class).is_some()
            && matches!(n.as_str(), "where" | "whereNull" | "whereNotNull")
        {
            chain.push((n.as_str(), a.as_slice()));
            chain.reverse();
            return self.model_query(&class.clone(), &chain);
        }
        if is_this(recv) {
            if let Some(helper) = self.unit.helpers.get(name) {
                let mut kinds: Vec<String> = self.unit.helpers.get(&format!("#{name}")).map(|k| k.split(',').map(str::to_owned).collect()).unwrap_or_default();
                let mut call_args = Vec::new();
                if kinds.first().is_some_and(|k| k == "implicit") {
                    kinds.remove(0);
                    let request = self.vars["request"].clone();
                    call_args.push(if request.ty == Ty::Other("OwnedRequest".into()) { "&request".to_owned() } else { "request".to_owned() });
                }
                for (i, arg) in args.iter().enumerate() {
                    let v = self.expr(&arg.value)?;
                    call_args.push(match (kinds.get(i).map(String::as_str), &v.ty) {
                        (_, Ty::Other(o)) if o == "OwnedRequest" => format!("&{}", v.code),
                        (Some("str"), Ty::Str) => format!("&{}", v.code),
                        (Some("str"), Ty::Ip) => format!("&{}.to_string()", v.code),
                        (Some("str"), Ty::StrRef) => v.code,
                        (Some("str"), other) => return Err(Gap::Untyped(format!("{other:?} for a string parameter"))),
                        _ => v.code,
                    });
                }
                let ret = self.helper_returns(name);
                let call = format!("{helper}({})", call_args.join(", "));
                return Ok(match ret {
                    HelperKind::Sync(ty) => Val::new(call, ty),
                    HelperKind::Async(Ty::Other(o)) if o == "Response" => {
                        self.is_async = true;
                        Val::new(format!("{call}.await"), Ty::Other("ResultResponse".into()))
                    }
                    HelperKind::Async(ty) => {
                        self.is_async = true;
                        self.fallible = true;
                        Val::new(format!("{call}.await?"), ty)
                    }
                });
            }
            return Err(Gap::Unbound(format!("$this->{name}()")));
        }
        if let Expr::Call(f, fargs) = recv
            && f == "redirect"
            && fargs.is_empty()
            && name == "route"
        {
            let url = self.call("route", args)?;
            return Ok(Val::new(format!("laravel::http::Redirect::to({}).into_response()", url.code), Ty::Other("Response".into())));
        }
        if let Expr::Prop(r, attrs, _) = recv
            && attrs == "attributes"
            && name == "set"
            && let [_, value] = args
        {
            let req = self.expr(r)?;
            if req.ty != Ty::Other("OwnedRequest".into()) {
                return Err(Gap::Unsupported("request attributes on a borrowed request".into()));
            }
            let v = self.expr(&value.value)?;
            return Ok(Val::new(format!("{}.extensions_mut().insert({}.clone())", req.code, v.code), Ty::Unit));
        }
        let r = self.expr(recv)?;
        match (&r.ty, name) {
            (Ty::Other(o), _) if o == "Session" || o == "SessionRef" => {
                let code = r.code.clone();
                self.session_call(&code, name, args)
            }
            (Ty::Other(o), "session") if o == "OwnedRequest" || o == "Request" => {
                self.fallible = true;
                Ok(Val::new(format!("{}.session()?", r.code), Ty::Other("SessionRef".into())))
            }
            (Ty::Other(o), "ip") if o == "OwnedRequest" || o == "Request" => Ok(Val::new(format!("{}.ip()", r.code), Ty::Ip)),
            (Ty::Other(o), "userAgent") if o == "OwnedRequest" || o == "Request" => {
                Ok(Val::new(format!("{}.header(\"user-agent\")", r.code), Ty::Opt(Box::new(Ty::StrRef))))
            }
            (Ty::Other(o), "user") if o == "OwnedRequest" || o == "Request" => self.auth_call("user", &[]),
            (Ty::Other(o), "header") if o == "OwnedRequest" || o == "Request" => {
                let [Arg { value: Expr::Str(h), .. }] = args else { return Err(Gap::Untyped("header name".into())) };
                Ok(Val::new(format!("{}.header({})", r.code, rust_string(&h.to_ascii_lowercase())), Ty::Opt(Box::new(Ty::StrRef))))
            }
            (Ty::Other(o), _) if o == "AuthFacade" => self.auth_call(name, args),
            (Ty::Other(o), "execute") if o == "Action" => {
                let mut call_args = vec!["request".to_owned()];
                if self.vars["request"].ty == Ty::Other("OwnedRequest".into()) {
                    call_args[0] = "&request".into();
                }
                for arg in args {
                    let v = self.expr(&arg.value)?;
                    call_args.push(match v.ty {
                        Ty::Model(_) => self.borrow(&v),
                        _ => v.code,
                    });
                }
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("super::{}({}).await?", r.code, call_args.join(", ")), Ty::Unit))
            }
            (Ty::Other(o), "verifyCode") if o == "TwoFactorAuth" => {
                let [secret, code] = args else { return Err(Gap::Unsupported("verifyCode arity".into())) };
                let s = self.expr(&secret.value)?;
                let c = self.expr(&code.value)?;
                if s.ty != Ty::Opt(Box::new(Ty::Str)) || c.ty != Ty::StrRef {
                    return Err(Gap::Untyped("verifyCode operands".into()));
                }
                self.needs.insert("totp");
                Ok(Val::new(format!("super::verify_totp({}.as_deref(), {})", s.code, c.code), Ty::Bool))
            }
            (Ty::Zoned, "copy") => Ok(r),
            (Ty::Zoned, "subMinutes") if is_config_arg(args, "session.lifetime") => {
                Ok(Val::new(format!("({} - *laravel::config().session.lifetime)", r.code), Ty::Zoned))
            }
            (Ty::Zoned, "addDays" | "addMinutes") => {
                let [Arg { value: Expr::Int(n), .. }] = args else { return Err(Gap::Untyped("date offset".into())) };
                let unit = if name == "addDays" { "days" } else { "minutes" };
                Ok(Val::new(format!("({} + laravel::time::ToSpan::{unit}({n}_i64))", r.code), Ty::Zoned))
            }
            (Ty::Model(m), _) => self.model_method(&r, m.clone(), name, args),
            (Ty::Opt(inner), "hasVerifiedEmail") if **inner == Ty::Model("User".into()) => {
                Ok(Val::new(format!("{}.as_ref().is_some_and(|user| user.email_verified_at.is_some())", r.code), Ty::Bool))
            }
            (Ty::Other(o), "run") if o == "Next" => Err(Gap::Unsupported("$next->run".into())),
            (other, _) => Err(Gap::Unbound(format!("->{name}() on {other:?}"))),
        }
    }

    pub(super) fn model_method(&mut self, r: &Val, model: String, name: &str, args: &[Arg]) -> Lowered<Val> {
        match (name, args) {
            ("delete", []) => {
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("{}.delete().await?", r.code), Ty::Unit))
            }
            ("touchRequest", [req]) if self.model_has(&model, "touch_request") => {
                let q = self.expr(&req.value)?;
                let arg = if q.ty == Ty::Other("OwnedRequest".into()) { format!("&{}", q.code) } else { q.code };
                self.is_async = true;
                self.fallible = true;
                Ok(Val::new(format!("{}.touch_request({arg}).await?", r.code), Ty::Bool))
            }
            ("hasVerifiedEmail", []) => Ok(Val::new(format!("{}.email_verified_at.is_some()", r.code), Ty::Bool)),
            (other, _) => Err(Gap::Pending(format!("{model}::{other}"))),
        }
    }

    pub(super) fn new_object(&mut self, class: &str, _args: &[Arg]) -> Lowered<Val> {
        Err(Gap::Unbound(format!("new {class}")))
    }

    pub(super) fn helper_returns(&self, name: &str) -> HelperKind {
        self.unit.helpers.get(&format!("@{name}")).map(|k| match k.as_str() {
            "sync:bool" => HelperKind::Sync(Ty::Bool),
            "async:response" => HelperKind::Async(Ty::Other("Response".into())),
            "async:bool" => HelperKind::Async(Ty::Bool),
            "async:optresponse" => HelperKind::Async(Ty::Opt(Box::new(Ty::Other("Response".into())))),
            _ => HelperKind::Async(Ty::Unit),
        }).unwrap_or(HelperKind::Async(Ty::Unit))
    }
}
