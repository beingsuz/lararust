use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::context::{Source, T};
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
                code(format!("{}.merge(class={classes})", base.wrapped()))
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
        match args.get(index).map(|a| &a.value) {
            Some(Expr::Str(s)) => Ok(s.clone()),
            _ => Err(Gap::Unsupported(format!("{what} that is not a string literal"))),
        }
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
            "route" => {
                let route = self.literal_arg(args, 0, "route name")?;
                self.helpers.insert("named_route".into());
                let mut call = vec![string(&route)];
                match args.get(1).map(|a| &a.value) {
                    None => {}
                    Some(Expr::Array(items)) if items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) => {
                        for (k, v) in items {
                            let Some(Expr::Str(k)) = k else { unreachable!() };
                            let value = self.route_param(v)?;
                            call.push(format!("{k}={value}"));
                        }
                    }
                    Some(other) => call.push(self.route_param(other)?),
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
                    _ => match key.strip_prefix("settings.") {
                        Some(setting) => self.setting(setting)?,
                        None => return Err(Gap::Unbound(format!("config('{key}')"))),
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
                let read = self.setting(&format!("theme_default_{key}"))?;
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
                Ok(Out::op(format!("now()|date({})", string(&pattern)), T::Str))
            }
            "now" if args.is_empty() => {
                self.helpers.insert("now".into());
                Ok(Out::new("now()", T::Time))
            }
            "count" => {
                let v = arg(self, 0)?;
                Ok(Out::op(format!("{}|length", v.wrapped()), T::Int))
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
            "csrf_token" => Ok(Out::new("csrf_token()", T::Str)),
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

    fn route_param(&mut self, e: &Expr) -> Result<String, Gap> {
        let v = self.expr(e)?;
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
            _ => Err(Gap::Unbound(format!("{short}::{name}()"))),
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
