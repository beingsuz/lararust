use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::context::{Source, T, retarget};
use super::date::strftime;
use super::expr::{Env, Out, string};

type R = Result<Out, Gap>;

impl Env<'_> {
    pub(super) fn attributes(&mut self, base: &Out, method: &str, args: &[Arg]) -> R {
        let code = |s: String| Ok(Out::op(s, T::Attrs));
        match method {
            "merge" => {
                let defaults = match args.first().map(|a| &a.value) {
                    Some(Expr::Array(items)) => self.attribute_map(items)?,
                    _ => return Err(Gap::Unsupported("$attributes->merge() without an array literal".into())),
                };
                code(format!("{}.merge({defaults})", base.wrapped()))
            }
            "class" => {
                let classes = match args.first().map(|a| &a.value) {
                    Some(Expr::Array(items)) => self.class_list(items)?,
                    Some(other) => self.expr(other)?.code,
                    None => return Err(Gap::Unsupported("$attributes->class()".into())),
                };
                code(format!("{}.merge({{\"class\": css_classes({classes})}})", base.wrapped()))
            }
            "only" | "except" => {
                let names = match args.first().map(|a| &a.value) {
                    Some(Expr::Str(s)) => string(s),
                    Some(Expr::Array(items)) => {
                        let mut names = Vec::new();
                        for (_, v) in items {
                            names.push(self.expr(v)?.code);
                        }
                        names.join(", ")
                    }
                    _ => return Err(Gap::Unsupported(format!("$attributes->{method}()"))),
                };
                code(format!("{}.{method}({names})", base.wrapped()))
            }
            "has" => {
                let name = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("has()".into()))?.value)?;
                Ok(Out::op(format!("{}.has({})", base.wrapped(), name.code), T::Bool))
            }
            "get" => {
                let name = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("get()".into()))?.value)?;
                let read = format!("{}.get({})", base.wrapped(), name.code);
                match args.get(1) {
                    Some(default) => {
                        let d = self.expr(&default.value)?;
                        Ok(Out::op(format!("{read} if {read} is not none else {}", d.wrapped()), T::Mixed))
                    }
                    None => Ok(Out::new(read, T::Mixed)),
                }
            }
            other => Err(Gap::Unsupported(format!("$attributes->{other}()"))),
        }
    }

    pub fn attribute_map(&mut self, items: &[(Option<Expr>, Expr)]) -> Result<String, Gap> {
        let mut pairs = Vec::new();
        for (k, v) in items {
            let Some(Expr::Str(key)) = k else { return Err(Gap::Unsupported("attribute defaults without string keys".into())) };
            let value = self.expr(v)?;
            pairs.push(format!("{}: {}", string(key), value.code));
        }
        Ok(format!("{{{}}}", pairs.join(", ")))
    }

    pub fn class_list(&mut self, items: &[(Option<Expr>, Expr)]) -> Result<String, Gap> {
        let mut parts = Vec::new();
        for (k, v) in items {
            match k {
                None => parts.push(self.expr(v)?.code),
                Some(Expr::Str(class)) => {
                    let cond = self.expr(v)?;
                    parts.push(format!("{{{}: {}}}", string(class), cond.code));
                }
                Some(_) => return Err(Gap::Unsupported("computed class name".into())),
            }
        }
        Ok(format!("[{}]", parts.join(", ")))
    }

    pub(super) fn literal_arg(&self, args: &[Arg], index: usize, what: &str) -> Result<String, Gap> {
        fn fold(e: &Expr) -> Option<String> {
            match e {
                Expr::Str(s) => Some(s.clone()),
                Expr::Binary(op, l, r) if op == "." => Some(fold(l)? + &fold(r)?),
                _ => None,
            }
        }
        args.get(index).and_then(|a| fold(&a.value)).ok_or_else(|| Gap::Unsupported(format!("{what} that is not a string literal")))
    }

    pub(super) fn call(&mut self, name: &str, args: &[Arg]) -> R {
        let arg = |env: &mut Self, i: usize| -> R {
            match args.get(i) {
                Some(a) => env.expr(&a.value),
                None => Err(Gap::Unsupported(format!("{name}() without argument {}", i + 1))),
            }
        };
        match name {
            "__" | "trans" => {
                let key = arg(self, 0)?;
                self.helpers.insert("trans".into());
                let mut call = vec![key.code];
                if let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) {
                    for (k, v) in items {
                        let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("translation replacement without a string key".into())) };
                        call.push(format!("{}={}", k, self.expr(v)?.code));
                    }
                }
                Ok(Out::new(format!("trans({})", call.join(", ")), T::Str))
            }
            "gettype" => {
                let v = arg(self, 0)?;
                let name = match v.ty.base() {
                    T::List(_) | T::Map(_) => "array",
                    T::Str | T::Html => "string",
                    T::Int => "integer",
                    T::Float => "double",
                    T::Bool => "boolean",
                    other => return Err(Gap::Untyped(format!("gettype() of {other:?}"))),
                };
                Ok(Out::new(string(name), T::Str))
            }
            "trans_choice" => {
                let line = arg(self, 0)?;
                let count = arg(self, 1)?;
                self.helpers.insert("trans_choice".into());
                Ok(Out::new(format!("trans_choice({}, {})", line.code, count.code), T::Str))
            }
            "route" if self.literal_arg(args, 0, "route name").is_err() => {
                let name = arg(self, 0)?;
                let params = match args.get(1).map(|a| &a.value) {
                    None => String::new(),
                    Some(Expr::Binary(op, value, default)) if op == "??" && matches!(&**default, Expr::Array(items) if items.is_empty()) => {
                        let value = self.expr(value)?;
                        format!(", _params=({0} if {0} is defined and {0} is not none else {{}})", value.wrapped())
                    }
                    Some(_) => return Err(Gap::Unsupported("route parameters for a computed route name".into())),
                };
                self.helpers.insert("named_route".into());
                Ok(Out::new(format!("named_route({}{params})", name.code), T::Str))
            }
            "route" => {
                let route = self.literal_arg(args, 0, "route name")?;
                self.helpers.insert("named_route".into());
                let mut call = vec![string(&route)];
                match args.get(1).map(|a| &a.value) {
                    None => {}
                    Some(Expr::Array(items)) if items.iter().all(|(k, _)| matches!(k, None | Some(Expr::Str(_)))) => {
                        let mut named = Vec::new();
                        let mut position = 0;
                        for (k, v) in items {
                            let value = match k {
                                Some(Expr::Str(k)) => self.route_param(v, Some(&format!("route:{route}:{k}")))?,
                                _ => {
                                    position += 1;
                                    self.route_param(v, Some(&format!("route:{route}:#{}", position - 1)))?
                                }
                            };
                            match k {
                                Some(Expr::Str(k)) => named.push(format!("{k}={value}")),
                                _ => call.push(value),
                            }
                        }
                        call.extend(named);
                    }
                    Some(other) => call.push(self.route_param(other, Some(&format!("route:{route}:#0")))?),
                }
                Ok(Out::new(format!("named_route({})", call.join(", ")), T::Str))
            }
            "config" => {
                let key = self.literal_arg(args, 0, "config key")?;
                let default = match args.get(1) {
                    Some(a) => Some(self.expr(&a.value)?),
                    None => None,
                };
                let read = match key.as_str() {
                    "app.name" => Out::new("app_name", T::Str),
                    "app.url" => Out::new("app_url", T::Str),
                    "app.locale" => {
                        self.helpers.insert("locale".into());
                        Out::new("locale()", T::Str)
                    }
                    _ => match (key.strip_prefix("settings."), self.facts.config.get(&key)) {
                        (Some(setting), _) => self.setting(setting)?,
                        (None, Some(literal)) => Out::new(literal.clone(), match literal.chars().next() {
                            Some('[') => T::List(Box::new(T::Str)),
                            Some('{') => T::Map(Box::new(T::Str)),
                            _ => T::Str,
                        }),
                        (None, None) => return Err(Gap::Unbound(format!("config('{key}')"))),
                    },
                };
                match default {
                    Some(d) if read.ty.base() != &T::Str || key.starts_with("settings.") => Ok(Out::op(
                        format!("{} if {} is not none else {}", read.code, read.code, d.wrapped()),
                        read.ty.base().clone(),
                    )),
                    _ => Ok(read),
                }
            }
            "theme" => {
                let key = self.literal_arg(args, 0, "theme key")?;
                let theme = self.ambient_id("theme", Source::AmbientTheme, T::Mixed);
                self.tree.add(Some(theme), &crate::naming::snake(&key), Source::AmbientThemeKey(key.clone()), T::Opt(Box::new(T::Str)));
                let read = Out::new(format!("ambient.theme.{}", crate::naming::snake(&key)), T::Opt(Box::new(T::Str)));
                match args.get(1) {
                    Some(d) => {
                        let d = self.expr(&d.value)?;
                        Ok(Out::op(format!("{} if {} is not none else {}", read.code, read.code, d.wrapped()), T::Str))
                    }
                    None => Ok(read),
                }
            }
            "url" | "asset" => {
                let path = arg(self, 0)?;
                self.helpers.insert("url_to".into());
                Ok(Out::new(format!("url_to({})", path.code), T::Str))
            }
            "date" if args.len() == 1 => {
                let format = self.literal_arg(args, 0, "date format")?;
                let pattern = strftime(&format).ok_or_else(|| Gap::Unsupported(format!("date format `{format}`")))?;
                self.helpers.insert("now".into());
                Ok(Out::op(format!("now()|date({}, tz=app_tz())", string(&pattern)), T::Str))
            }
            "now" if args.is_empty() => {
                self.helpers.insert("now".into());
                Ok(Out::new("now()", T::Time))
            }
            "count" => {
                let v = arg(self, 0)?;
                Ok(Out::op(format!("{}|length", v.wrapped()), T::Int))
            }
            "collect" if args.len() == 1 => {
                let v = arg(self, 0)?;
                match v.ty.base() {
                    T::List(_) => Ok(v),
                    other => Err(Gap::Untyped(format!("collect() of {other:?}"))),
                }
            }
            "json_encode" if args.len() == 1 => {
                let v = arg(self, 0)?;
                Ok(Out::op(format!("{}|json_encode", v.wrapped()), T::Str))
            }
            "in_array" => {
                let needle = arg(self, 0)?;
                let hay = arg(self, 1)?;
                Ok(Out::op(format!("{} in {}", needle.wrapped(), hay.wrapped()), T::Bool))
            }
            "str_replace" => {
                let (from, to, subject) = (arg(self, 0)?, arg(self, 1)?, arg(self, 2)?);
                if from.ty != T::Str || to.ty != T::Str {
                    return Err(Gap::Unsupported("str_replace() with array arguments".into()));
                }
                Ok(Out::op(format!("{}|replace({}, {})", subject.wrapped(), from.code, to.code), T::Str))
            }
            "preg_replace" => {
                let pattern = self.literal_arg(args, 0, "regex")?;
                let replacement = self.literal_arg(args, 1, "regex replacement")?;
                let subject = arg(self, 2)?;
                let (regex, flags) = split_regex(&pattern).ok_or_else(|| Gap::Unsupported(format!("regex `{pattern}`")))?;
                let regex = if flags.is_empty() { regex } else { format!("(?{flags}){regex}") };
                self.helpers.insert("preg_replace".into());
                Ok(Out::op(
                    format!("{}|preg_replace({}, {})", subject.wrapped(), string(&regex), string(&dollar_groups(&replacement))),
                    T::Str,
                ))
            }
            "ucfirst" => {
                let v = arg(self, 0)?;
                self.helpers.insert("ucfirst".into());
                Ok(Out::op(format!("{}|ucfirst", v.wrapped()), T::Str))
            }
            "strtoupper" | "strtolower" | "trim" => {
                let v = arg(self, 0)?;
                let filter = match name {
                    "strtoupper" => "upper",
                    "strtolower" => "lower",
                    _ => "trim",
                };
                Ok(Out::op(format!("{}|{filter}", v.wrapped()), T::Str))
            }
            "is_null" => {
                let v = arg(self, 0)?;
                Ok(Out::op(format!("{} is none", v.wrapped()), T::Bool))
            }
            "isset" => {
                let mut tests = Vec::new();
                for a in args {
                    tests.push(self.defined(&a.value)?);
                }
                Ok(Out::op(tests.join(" and "), T::Bool))
            }
            "empty" => {
                let test = self.defined(&args.first().ok_or_else(|| Gap::Unsupported("empty()".into()))?.value)?;
                let v = arg(self, 0)?;
                Ok(Out::op(format!("not ({test} and {})", v.wrapped()), T::Bool))
            }
            "e" => {
                let v = arg(self, 0)?;
                Ok(Out::op(format!("{}|e", v.wrapped()), T::Html))
            }
            "csrf_token" => {
                self.ambient_id("csrf_token", Source::AmbientValue, T::Opt(Box::new(T::Str)));
                Ok(Out::new("ambient.csrf_token", T::Opt(Box::new(T::Str))))
            }
            "hook" => {
                let name = self.literal_arg(args, 0, "hook name")?;
                Ok(Out::new(format!("hook({})", string(&name)), T::Html))
            }
            "session" if args.len() == 1 => {
                let key = self.literal_arg(args, 0, "session key")?;
                Ok(self.session_value("get", &key))
            }
            "old" => {
                let key = arg(self, 0)?;
                match args.get(1) {
                    Some(d) => {
                        let d = self.expr(&d.value)?;
                        Ok(Out::new(format!("old({}, {})", key.code, d.code), T::Mixed))
                    }
                    None => Ok(Out::new(format!("old({})", key.code), T::Mixed)),
                }
            }
            other => Err(Gap::Unbound(format!("{other}()"))),
        }
    }

    fn route_param(&mut self, e: &Expr, binding: Option<&str>) -> Result<String, Gap> {
        let v = self.expr(e)?;
        if let T::Model(_, node) = v.ty.base()
            && let Some(Expr::Prop(_, column, _)) = binding.and_then(|b| self.facts.route_keys.get(b))
        {
            let key = format!("route_key_{}", crate::naming::snake(column));
            let source = Source::RouteKey(Expr::Prop(Box::new(Expr::Var("this".into())), column.clone(), false));
            self.tree.add(Some(*node), &key, source, T::Str);
            return Ok(format!("{}.{key}", v.wrapped()));
        }
        if let T::Model(model, node) = v.ty.base()
            && let Some(key) = self.facts.route_keys.get(model)
        {
            self.tree.add(Some(*node), "route_key", Source::RouteKey(key.clone()), T::Str);
            return Ok(format!("{}.route_key", v.wrapped()));
        }
        if let T::Model(model, node) = v.ty.base() {
            let info = self.schema.model(model).ok_or_else(|| Gap::Untyped(model.clone()))?;
            let key = info.key.clone();
            let (rust, ty) = info.field(&key).ok_or_else(|| Gap::Untyped(format!("{model} key")))?;
            let t = T::from_ty(&ty).unwrap_or(T::Int);
            self.tree.add(Some(*node), &crate::naming::snake(&key), Source::Field(rust, ty), t);
            return Ok(format!("{}.{}", v.wrapped(), crate::naming::snake(&key)));
        }
        Ok(v.code)
    }

    fn setting(&mut self, key: &str) -> R {
        let root = self.tree.add(None, "settings", Source::Settings, T::Mixed);
        let flag = self.schema.settings.get(key).is_some_and(|t| t == "boolean");
        let ty = if flag { T::Opt(Box::new(T::Bool)) } else { T::Opt(Box::new(T::Str)) };
        let field = crate::naming::snake(key);
        self.tree.add(Some(root), &field, Source::Setting(key.to_owned(), flag), ty.clone());
        Ok(Out::new(format!("settings.{field}"), ty))
    }

    pub(super) fn static_call(&mut self, class: &str, name: &str, args: &[Arg]) -> R {
        let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
        match (short, name) {
            ("Str", "markdown") => {
                let v = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("Str::markdown()".into()))?.value)?;
                let mut options = Vec::new();
                if let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) {
                    for (k, value) in items {
                        let (Some(Expr::Str(k)), value) = (k, value) else { continue };
                        let value = self.expr(value)?;
                        options.push(format!("{k}={}", value.code));
                    }
                }
                self.helpers.insert("markdown".into());
                let opts = if options.is_empty() { String::new() } else { format!("({})", options.join(", ")) };
                Ok(Out::op(format!("{}|markdown{opts}", v.wrapped()), T::Html))
            }
            ("Storage", "url") => {
                let v = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("Storage::url()".into()))?.value)?;
                self.helpers.insert("storage_url".into());
                Ok(Out::new(format!("storage_url({})", v.code), T::Str))
            }
            ("Str", "upper") | ("Str", "lower") => {
                let v = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("Str::upper()".into()))?.value)?;
                Ok(Out::op(format!("{}|{name}", v.wrapped()), T::Str))
            }
            ("BladeCompiler", "render") => {
                let Some(Arg { value: Expr::Prop(recv, field, _), .. }) = args.first() else {
                    return Err(Gap::Unsupported("BladeCompiler::render() of a value that is not a model field".into()));
                };
                let base = self.expr(recv)?;
                let T::Model(model, node) = base.ty.base().clone() else {
                    return Err(Gap::Untyped(format!("->{field} rendered as a template")));
                };
                let v = self.expr(&args[0].value)?;
                if v.ty.base() != &T::Str {
                    return Err(Gap::Untyped(format!("{model}::{field} rendered as a template is not a string")));
                }
                let key = crate::naming::snake(field);
                if let Some(&child) = self.tree.nodes[node].children.get(&key) {
                    self.tree.templates.insert(child);
                }
                Ok(Out::new(v.code, T::Html))
            }
            ("Auth", "user" | "check" | "guest" | "id") => self.auth(name),
            ("Navigation", "getLinks" | "getAccountDropdownLinks" | "getDashboardLinks" | "breadcrumbs") => {
                let field = crate::naming::snake(name.trim_start_matches("get"));
                Ok(self.ambient(&format!("navigation_{field}"), Source::AmbientSeam(format!("navigation_{field}")), T::List(Box::new(T::Map(Box::new(T::Mixed))))))
            }
            _ => Err(Gap::Unbound(format!("{short}::{name}()"))),
        }
    }

    pub(super) fn ambient(&mut self, key: &str, source: Source, ty: T) -> Out {
        let root = self.tree.add(None, "ambient", Source::Ambient, T::Mixed);
        let id = self.tree.add(Some(root), key, source, ty.clone());
        Out::new(format!("ambient.{key}"), retarget(&ty, id))
    }

    pub(super) fn ambient_id(&mut self, key: &str, source: Source, ty: T) -> usize {
        let root = self.tree.add(None, "ambient", Source::Ambient, T::Mixed);
        self.tree.add(Some(root), key, source, ty)
    }

    fn session_value(&mut self, kind: &str, key: &str) -> Out {
        let session = self.ambient_id("session", Source::AmbientSession, T::Mixed);
        let field = format!("{kind}_{}", crate::naming::snake(&key.replace(['.', '-'], "_")));
        let (source, ty) = if kind == "has" {
            (Source::AmbientSessionHas(key.to_owned()), T::Bool)
        } else {
            (Source::AmbientSessionGet(key.to_owned()), T::Opt(Box::new(T::Mixed)))
        };
        self.tree.add(Some(session), &field, source, ty.clone());
        Out::new(format!("ambient.session.{field}"), ty)
    }

    pub(super) fn auth(&mut self, name: &str) -> R {
        let user = self.ambient("user", Source::AmbientUser, T::Opt(Box::new(T::Model("User".into(), 0))));
        Ok(match name {
            "user" => user,
            "check" => Out::op("ambient.user is not none", T::Bool),
            "guest" => Out::op("ambient.user is none", T::Bool),
            _ => self.expr(&Expr::Prop(Box::new(Expr::Method(Box::new(Expr::Call("auth".into(), Vec::new())), "user".into(), Vec::new())), "id".into(), false))?,
        })
    }

    pub(super) fn ambient_method(&mut self, recv: &Expr, name: &str, args: &[Arg]) -> Result<Option<Out>, Gap> {
        let Expr::Call(f, fargs) = recv else { return Ok(None) };
        if !fargs.is_empty() {
            return Ok(None);
        }
        match (f.as_str(), name) {
            ("auth", "user" | "check" | "guest" | "id") => self.auth(name).map(Some),
            ("request", "routeIs" | "is") => {
                let key = if name == "routeIs" { "route_name" } else { "path" };
                self.ambient_id(key, Source::AmbientValue, T::Opt(Box::new(T::Str)));
                let mut tests = Vec::new();
                for a in args {
                    let Expr::Str(pattern) = &a.value else { return Err(Gap::Unsupported(format!("request()->{name}() of a computed pattern"))) };
                    tests.push(match pattern.strip_suffix('*') {
                        Some(prefix) => format!("(ambient.{key} or \"\") is startingwith({})", string(prefix)),
                        None => format!("ambient.{key} == {}", string(pattern)),
                    });
                }
                Ok(Some(Out::op(tests.join(" or "), T::Bool)))
            }
            ("session", "has" | "get") if args.len() == 1 => {
                let key = self.literal_arg(args, 0, "session key")?;
                Ok(Some(self.session_value(name, &key)))
            }
            ("request", "url" | "fullUrl" | "path") => {
                let key = match name {
                    "url" => "url",
                    "fullUrl" => "full_url",
                    _ => "path",
                };
                self.ambient_id(key, Source::AmbientValue, T::Str);
                Ok(Some(Out::new(format!("ambient.{key}"), T::Str)))
            }
            _ => Ok(None),
        }
    }

}

fn split_regex(pattern: &str) -> Option<(String, String)> {
    let delim = pattern.chars().next()?;
    let end = pattern.rfind(delim)?;
    if end == 0 {
        return None;
    }
    let flags = &pattern[end + 1..];
    if !flags.chars().all(|c| matches!(c, 'i' | 'm' | 's' | 'x' | 'u')) {
        return None;
    }
    Some((pattern[1..end].to_owned(), flags.replace('u', "")))
}

fn dollar_groups(replacement: &str) -> String {
    let mut out = String::new();
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == '$' || c == '\\') && chars.peek().is_some_and(char::is_ascii_digit) {
            let mut digits = String::new();
            while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                digits.push(*d);
                chars.next();
            }
            out.push_str(&format!("${{{digits}}}"));
        } else if c == '$' {
            out.push_str("$$");
        } else {
            out.push(c);
        }
    }
    out
}
