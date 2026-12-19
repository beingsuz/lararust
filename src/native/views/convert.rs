use std::collections::BTreeMap;

use super::super::ast::{self, Arg, Expr, Stmt};
use super::super::lower::Gap;
use super::blade::{self, Token};
use super::component::Library;
use super::context::T;
use super::expr::{Env, Out, parse, string};

pub struct Converter<'a, 'e> {
    pub lib: &'a Library,
    pub env: Env<'e>,
    pub outputs: BTreeMap<String, String>,
    pub stack: Vec<String>,
    pub blocks: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Cursor {
    pub(crate) toks: Vec<Token>,
    pub(crate) i: usize,
}

impl Converter<'_, '_> {
    pub fn view(&mut self, view: &str) -> Result<(), Gap> {
        if let Some(text) = self.lib.jinja.get(view) {
            self.outputs.insert(view.to_owned(), text.clone());
            return Ok(());
        }
        if self.stack.iter().any(|v| v == view) {
            return Err(Gap::Unsupported(format!("view {view} includes itself")));
        }
        let source = self.lib.source(view).ok_or_else(|| Gap::Unbound(format!("view {view}")))?;
        self.stack.push(view.to_owned());
        let result = self.template(&source);
        self.stack.pop();
        let text = result.map_err(|gap| prefix(gap, view))?;
        if let Some(previous) = self.outputs.get(view)
            && *previous != text
        {
            return Err(Gap::Unsupported(format!("{view} converts differently for two callers")));
        }
        self.outputs.insert(view.to_owned(), text);
        Ok(())
    }

    fn template(&mut self, source: &str) -> Result<String, Gap> {
        let mut cursor = Cursor { toks: blade::lex(source), i: 0 };
        let extends = cursor.toks.iter().find_map(|t| match t {
            Token::Directive(n, Some(a)) if n == "extends" => Some(a.clone()),
            _ => None,
        });
        let (body, end) = self.block(&mut cursor, &[])?;
        if let Some(end) = end {
            return Err(Gap::Unsupported(format!("unexpected @{end}")));
        }
        match extends {
            Some(layout) => {
                let layout = literal(&layout)?;
                self.view(&layout)?;
                let mut out = format!("{{% extends {} %}}", string(&layout));
                for block in std::mem::take(&mut self.blocks) {
                    out.push_str(&block);
                }
                Ok(out)
            }
            None => Ok(body),
        }
    }

    pub(super) fn block(&mut self, c: &mut Cursor, ends: &[&str]) -> Result<(String, Option<String>), Gap> {
        let mut out = String::new();
        while c.i < c.toks.len() {
            let token = c.toks[c.i].clone();
            c.i += 1;
            let after_directive = c.i >= 2
                && matches!(c.toks[c.i - 2], Token::Directive(..) | Token::Php(_) | Token::Open(..) | Token::Close(_) | Token::SelfClosing(..));
            match token {
                Token::Text(text) => {
                    let text = if after_directive { text.strip_prefix('\n').map(str::to_owned).unwrap_or(text) } else { text };
                    out.push_str(&raw_text(&text));
                }
                Token::Literal(text) => out.push_str(&format!("{{% raw %}}{text}{{% endraw %}}")),
                Token::Echo(php) => out.push_str(&self.echo(&php, false)?),
                Token::Raw(php) => out.push_str(&self.echo(&php, true)?),
                Token::Php(code) => {
                    out.push_str(&self.php_block(&code)?);
                }
                Token::Directive(name, args) => {
                    if ends.contains(&name.as_str()) {
                        c.i -= 1;
                        return Ok((out, Some(name)));
                    }
                    out.push_str(&self.directive(c, &name, args.as_deref())?);
                }
                Token::Open(name, attrs) => {
                    if name == "slot" || name.starts_with("slot:") {
                        if ends.contains(&"</x>") {
                            c.i -= 1;
                            return Ok((out, None));
                        }
                        return Err(Gap::Unsupported("<x-slot> outside a component".into()));
                    }
                    out.push_str(&self.component(c, &name, &attrs, true)?);
                }
                Token::SelfClosing(name, attrs) => out.push_str(&self.component(c, &name, &attrs, false)?),
                Token::Close(name) => {
                    if ends.contains(&"</x>") {
                        c.i -= 1;
                        return Ok((out, Some(format!("</x-{name}>"))));
                    }
                    return Err(Gap::Unsupported(format!("unbalanced </x-{name}>")));
                }
                Token::Livewire(tag) => out.push_str(&self.livewire_tag(&tag)?),
            }
        }
        Ok((out, None))
    }

    fn echo(&mut self, php: &str, raw: bool) -> Result<String, Gap> {
        let e = parse(php)?;
        if let Expr::Static(class, method, args) = &e
            && class.ends_with("BladeCompiler")
            && method == "render"
        {
            return self.dynamic_render(args);
        }
        let outer = self.env.sets.replace(Vec::new());
        let v = self.env.top(&e);
        let sets = std::mem::replace(&mut self.env.sets, outer).unwrap_or_default().concat();
        let v = v?;
        Ok(sets + &match (v.ty.base(), raw) {
            (T::Bool, _) => format!("{{{{ \"1\" if {} else \"\" }}}}", v.wrapped()),
            (T::Float, _) => format!("{{{{ {}|php_float }}}}", v.wrapped()),
            (T::Attrs, _) => format!("{{{{ {}|attributes_html }}}}", v.wrapped()),
            (T::Html, _) | (_, false) => format!("{{{{ {} }}}}", v.code),
            (_, true) => format!("{{{{ {}|safe }}}}", v.wrapped()),
        })
    }

    fn dynamic_render(&mut self, args: &[Arg]) -> Result<String, Gap> {
        let source = args.first().map(|a| &a.value).ok_or_else(|| Gap::Unsupported("BladeCompiler::render()".into()))?;
        match source {
            Expr::Call(f, cargs) if f == "config" => match cargs.first().map(|a| &a.value) {
                Some(Expr::Str(key)) if key.starts_with("settings.") => {
                    if !self.lib.sources.contains_key(key) {
                        return Err(Gap::Unbound(format!("stored template {key}")));
                    }
                    self.view(key)?;
                    Ok(format!("{{{{ stored_{} }}}}", crate::naming::snake(key.trim_start_matches("settings."))))
                }
                _ => Err(Gap::Unsupported("BladeCompiler::render() of a config value".into())),
            },
            other => {
                let v = self.env.expr(other)?;
                if v.ty != T::ViewName {
                    return Err(Gap::Unsupported("BladeCompiler::render() of a string that is not a stored template".into()));
                }
                Ok(format!("{{{{ stored_{} }}}}", v.code))
            }
        }
    }

    fn php_block(&mut self, code: &str) -> Result<String, Gap> {
        let source = format!("<?php class V {{ function f() {{ {code} }} }}");
        let class = ast::parse_class(&source).ok_or_else(|| Gap::Unsupported("@php block".into()))?;
        let mut out = String::new();
        for stmt in &class.methods.first().ok_or_else(|| Gap::Unsupported("@php block".into()))?.body {
            match stmt {
                Stmt::Expr(Expr::Assign(target, value)) => {
                    let Expr::Var(name) = &**target else { return Err(Gap::Unsupported("@php assignment to a property".into())) };
                    let v = self.env.expr(value)?;
                    let jinja = Env::var_name(name);
                    out.push_str(&format!("{{% set {jinja} = {} %}}", v.code));
                    self.env.bind(&jinja, v.ty);
                }
                other => return Err(Gap::Unsupported(format!("@php statement {}", stmt_kind(other)))),
            }
        }
        Ok(out)
    }

    fn cond(&mut self, args: Option<&str>) -> Result<Out, Gap> {
        let args = args.ok_or_else(|| Gap::Unsupported("condition without arguments".into()))?;
        let e = parse(args)?;
        self.env.condition(&e)
    }

    fn directive(&mut self, c: &mut Cursor, name: &str, args: Option<&str>) -> Result<String, Gap> {
        match name {
            "if" | "unless" => {
                let cond = self.cond(args)?;
                let mut out = if name == "if" { format!("{{% if {} %}}", cond.wrapped()) } else { format!("{{% if not {} %}}", cond.wrapped()) };
                let end = if name == "if" { "endif" } else { "endunless" };
                loop {
                    let (body, term) = self.block(c, &["elseif", "else", end])?;
                    out.push_str(&body);
                    match term.as_deref() {
                        Some("elseif") => {
                            let Some(Token::Directive(_, a)) = c.toks.get(c.i).cloned() else { unreachable!() };
                            c.i += 1;
                            let cond = self.cond(a.as_deref())?;
                            out.push_str(&format!("{{% elif {} %}}", cond.wrapped()));
                        }
                        Some("else") => {
                            c.i += 1;
                            out.push_str("{% else %}");
                        }
                        Some(_) => {
                            c.i += 1;
                            out.push_str("{% endif %}");
                            return Ok(out);
                        }
                        None => return Err(Gap::Unsupported(format!("missing @{end}"))),
                    }
                }
            }
            "isset" | "empty" => {
                let e = parse(args.unwrap_or_default())?;
                let test = self.env.defined(&e)?;
                let cond = if name == "isset" {
                    test
                } else {
                    let v = self.env.expr(&e)?;
                    format!("not ({test} and {})", v.wrapped())
                };
                let end = format!("end{name}");
                let (body, term) = self.block(c, &[end.as_str()])?;
                if term.is_none() {
                    return Err(Gap::Unsupported(format!("missing @{end}")));
                }
                c.i += 1;
                Ok(format!("{{% if {cond} %}}{body}{{% endif %}}"))
            }
            "foreach" | "forelse" => self.foreach(c, name, args.unwrap_or_default()),
            "switch" => self.switch(c, args.unwrap_or_default()),
            "break" | "continue" => match args {
                Some(a) => {
                    let cond = self.cond(Some(a))?;
                    Ok(format!("{{% if {} %}}{{% {name} %}}{{% endif %}}", cond.code))
                }
                None => Ok(format!("{{% {name} %}}")),
            },
            "php" => match args {
                Some(a) => self.php_block(&format!("{a};")),
                None => Err(Gap::Unsupported("@php without @endphp".into())),
            },
            "include" | "includeif" | "includewhen" | "includeunless" => self.include(name, args.unwrap_or_default()),
            "section" => self.section(c, args.unwrap_or_default()),
            "yield" => {
                let call = call_args(args.unwrap_or_default())?;
                let Some(Expr::Str(block)) = call.first().map(|a| &a.value) else { return Err(Gap::Unsupported("@yield of a computed name".into())) };
                let default = match call.get(1) {
                    Some(a) => {
                        let v = self.env.expr(&a.value)?;
                        format!("{{{{ {} }}}}", v.code)
                    }
                    None => String::new(),
                };
                Ok(format!("{{% block {} %}}{default}{{% endblock %}}", block_name(block)))
            }
            "csrf" => Ok("{{ csrf_field() }}".into()),
            "method" => {
                let method = literal(args.unwrap_or_default())?;
                Ok(format!("<input type=\"hidden\" name=\"_method\" value=\"{}\">", method.to_uppercase()))
            }
            "class" => {
                let Expr::Array(items) = parse(args.unwrap_or_default())? else { return Err(Gap::Unsupported("@class of a computed value".into())) };
                let list = self.env.class_list(&items)?;
                Ok(format!("class=\"{{{{ css_classes({list}) }}}}\""))
            }
            "checked" | "selected" | "disabled" | "required" | "readonly" => {
                let cond = self.cond(args)?;
                Ok(format!("{{% if {} %}}{name}{{% endif %}}", cond.wrapped()))
            }
            "error" => {
                let call = call_args(args.unwrap_or_default())?;
                if call.len() != 1 {
                    return Err(Gap::Unsupported("@error with a named bag".into()));
                }
                let field = self.env.expr(&call[0].value)?;
                self.env.scopes.push(BTreeMap::from([("message".to_owned(), T::Str)]));
                let result = self.block(c, &["enderror"]);
                self.env.scopes.pop();
                let (body, term) = result?;
                if term.is_none() {
                    return Err(Gap::Unsupported("missing @enderror".into()));
                }
                c.i += 1;
                Ok(format!(
                    "{{% if error({f}) %}}{{% with message = error({f}) %}}{body}{{% endwith %}}{{% endif %}}",
                    f = field.code
                ))
            }
            "props" => Ok(String::new()),
            "auth" | "guest" => {
                let test = self.env.auth(if name == "auth" { "check" } else { "guest" })?;
                let end = format!("end{name}");
                let (body, term) = self.block(c, &["else", end.as_str()])?;
                let mut out = format!("{{% if {} %}}{body}", test.code);
                let mut term = term;
                if term.as_deref() == Some("else") {
                    c.i += 1;
                    let (otherwise, t) = self.block(c, &[end.as_str()])?;
                    out.push_str(&format!("{{% else %}}{otherwise}"));
                    term = t;
                }
                if term.is_none() {
                    return Err(Gap::Unsupported(format!("missing @{end}")));
                }
                c.i += 1;
                out.push_str("{% endif %}");
                Ok(out)
            }
            "livewirestyles" => Ok("{{ livewire_styles() }}".into()),
            "livewirescripts" => Ok("{{ livewire_scripts() }}".into()),
            "livewirescriptconfig" => Ok("{{ livewire_script_config() }}".into()),
            "livewire" => {
                let call = call_args(args.unwrap_or_default())?;
                let mut parts = Vec::new();
                for (i, a) in call.iter().enumerate() {
                    match (&a.value, i) {
                        (Expr::Array(items), 1) => {
                            for (k, v) in items {
                                let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("@livewire data without string keys".into())) };
                                parts.push(format!("{}={}", crate::naming::snake(k), self.env.expr(v)?.code));
                            }
                        }
                        (value, _) => parts.push(self.env.expr(value)?.code),
                    }
                }
                Ok(format!("{{{{ livewire({}) }}}}", parts.join(", ")))
            }
            "vite" => {
                let call = call_args(args.unwrap_or_default())?;
                let mut parts = Vec::new();
                for (i, a) in call.iter().enumerate() {
                    let code = self.env.expr(&a.value)?.code;
                    parts.push(if i == 0 && !matches!(a.value, Expr::Array(_)) { format!("[{code}]") } else { code });
                }
                Ok(format!("{{{{ theme_vite({}) }}}}", parts.join(", ")))
            }
            "lang" => {
                let e = parse(&format!("__({})", args.unwrap_or_default()))?;
                let v = self.env.expr(&e)?;
                Ok(format!("{{{{ {} }}}}", v.code))
            }
            "extends" => Ok(String::new()),
            other if super::super::livewire::blade::handles(other) => super::super::livewire::blade::directive(self, c, other, args),
            other => Err(Gap::Unsupported(format!("@{other}"))),
        }
    }

    fn foreach(&mut self, c: &mut Cursor, name: &str, args: &str) -> Result<String, Gap> {
        let (subject, binding) = split_as(args).ok_or_else(|| Gap::Unsupported(format!("@{name}({args})")))?;
        if let Some(out) = self.unrolled(c, name, subject, binding)? {
            return Ok(out);
        }
        let subject = self.env.php(subject)?;
        let (key, value) = match binding.split_once("=>") {
            Some((k, v)) => (Some(k.trim().trim_start_matches('$').to_owned()), v.trim().trim_start_matches('$').to_owned()),
            None => (None, binding.trim().trim_start_matches('$').to_owned()),
        };
        let element = match subject.ty.base() {
            T::List(inner) | T::Map(inner) => (**inner).clone(),
            T::Mixed => T::Mixed,
            other => return Err(Gap::Untyped(format!("@{name} over {other:?}"))),
        };
        let mut scope = BTreeMap::from([(Env::var_name(&value), element), ("loop".to_owned(), T::Loop)]);
        let head = match &key {
            Some(k) if matches!(subject.ty.base(), T::List(_)) => {
                scope.insert(Env::var_name(k), T::Int);
                format!("{{% for {} in {} %}}{{% set {} = loop.index0 %}}", Env::var_name(&value), subject.wrapped(), Env::var_name(k))
            }
            Some(k) => {
                scope.insert(Env::var_name(k), T::Mixed);
                format!("{{% for {}, {} in {}|items %}}", Env::var_name(k), Env::var_name(&value), subject.wrapped())
            }
            None => format!("{{% for {} in {} %}}", Env::var_name(&value), subject.wrapped()),
        };
        self.env.scopes.push(scope);
        let end = format!("end{name}");
        let result = self.block(c, &["empty", end.as_str()]);
        self.env.scopes.pop();
        let (body, term) = result?;
        let mut out = format!("{head}{body}");
        match term.as_deref() {
            Some("empty") if name == "forelse" => {
                c.i += 1;
                let (otherwise, term) = self.block(c, &[end.as_str()])?;
                if term.is_none() {
                    return Err(Gap::Unsupported(format!("missing @{end}")));
                }
                c.i += 1;
                out.push_str(&format!("{{% else %}}{otherwise}"));
            }
            Some(t) if t == end => c.i += 1,
            _ => return Err(Gap::Unsupported(format!("missing @{end}"))),
        }
        out.push_str("{% endfor %}");
        Ok(out)
    }

    fn unrolled(&mut self, c: &mut Cursor, name: &str, subject: &str, binding: &str) -> Result<Option<String>, Gap> {
        let Ok(Expr::Array(items)) = super::expr::parse(subject) else { return Ok(None) };
        let literals: Vec<&String> = items.iter().filter_map(|(k, v)| match (k, v) { (None, Expr::Str(s)) => Some(s), _ => None }).collect();
        if name != "foreach" || binding.contains("=>") || literals.is_empty() || literals.len() != items.len() {
            return Ok(None);
        }
        let mut depth = 0usize;
        let mut end = None;
        for (i, token) in c.toks.iter().enumerate().skip(c.i) {
            match token {
                Token::Directive(n, _) if n == "foreach" || n == "forelse" => depth += 1,
                Token::Directive(n, _) if (n == "endforeach" || n == "endforelse") && depth == 0 => {
                    end = Some(i);
                    break;
                }
                Token::Directive(n, _) if n == "endforeach" || n == "endforelse" => depth -= 1,
                _ => {}
            }
        }
        let end = end.ok_or_else(|| Gap::Unsupported("missing @endforeach".into()))?;
        let var = regex::Regex::new(&format!(r"\${}\b", regex::escape(binding.trim().trim_start_matches('$')))).map_err(|e| Gap::Unsupported(e.to_string()))?;
        let body: Vec<Token> = c.toks[c.i..end].to_vec();
        let mut out = String::new();
        for literal in literals {
            let quoted = format!("'{}'", literal.replace('\\', "\\\\").replace('\'', "\\'"));
            let toks = body.iter().map(|t| substitute(t, &var, &quoted)).collect();
            let mut inner = Cursor { toks, i: 0 };
            let (text, _) = self.block(&mut inner, &[])?;
            out.push_str(&text);
        }
        c.i = end + 1;
        Ok(Some(out))
    }

    fn switch(&mut self, c: &mut Cursor, args: &str) -> Result<String, Gap> {
        let subject = self.env.php(args)?;
        let mut out = String::new();
        let mut first = true;
        let (_, term) = self.block(c, &["case", "default", "endswitch"])?;
        let mut term = term;
        loop {
            match term.as_deref() {
                Some("case") => {
                    let mut values = Vec::new();
                    while let Some(Token::Directive(n, a)) = c.toks.get(c.i).cloned() {
                        if n != "case" {
                            break;
                        }
                        c.i += 1;
                        values.push(self.env.php(a.as_deref().unwrap_or_default())?.code);
                        while matches!(c.toks.get(c.i), Some(Token::Text(t)) if t.trim().is_empty()) {
                            c.i += 1;
                        }
                    }
                    let test: Vec<String> = values.iter().map(|v| format!("{} == {v}", subject.wrapped())).collect();
                    out.push_str(&format!("{{% {} {} %}}", if first { "if" } else { "elif" }, test.join(" or ")));
                    first = false;
                    let (body, t) = self.block(c, &["break", "case", "default", "endswitch"])?;
                    out.push_str(&body);
                    if t.as_deref() == Some("break") {
                        c.i += 1;
                        let (_, t2) = self.block(c, &["case", "default", "endswitch"])?;
                        term = t2;
                    } else {
                        return Err(Gap::Unsupported("@case falling through".into()));
                    }
                }
                Some("default") => {
                    c.i += 1;
                    out.push_str(if first { "{% if true %}" } else { "{% else %}" });
                    first = false;
                    let (body, t) = self.block(c, &["break", "endswitch"])?;
                    out.push_str(&body);
                    if t.as_deref() == Some("break") {
                        c.i += 1;
                        let (_, t2) = self.block(c, &["endswitch"])?;
                        term = t2;
                    } else {
                        term = t;
                    }
                }
                Some("endswitch") => {
                    c.i += 1;
                    if !first {
                        out.push_str("{% endif %}");
                    }
                    return Ok(out);
                }
                _ => return Err(Gap::Unsupported("missing @endswitch".into())),
            }
        }
    }

    fn include(&mut self, name: &str, args: &str) -> Result<String, Gap> {
        let mut call = call_args(args)?;
        let mut guard = None;
        if name == "includewhen" || name == "includeunless" {
            let cond = self.env.expr(&call.remove(0).value)?;
            guard = Some(if name == "includewhen" { cond.code } else { format!("not {}", cond.wrapped()) });
        }
        let Some(Expr::Str(view)) = call.first().map(|a| a.value.clone()) else { return Err(Gap::Unsupported("@include of a computed view".into())) };
        if name == "includeif" && self.lib.source(&view).is_none() {
            return Ok(String::new());
        }
        let mut with = Vec::new();
        let mut scope = BTreeMap::new();
        if let Some(Arg { value: Expr::Array(items), .. }) = call.get(1) {
            for (k, v) in items {
                let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("@include data without string keys".into())) };
                let value = self.env.expr(v)?;
                let var = Env::var_name(k);
                with.push(format!("{var}={}", value.code));
                scope.insert(var, value.ty);
            }
        }
        self.env.scopes.push(scope);
        let result = self.view(&view);
        self.env.scopes.pop();
        result?;
        let include = format!("{{% include {} %}}", string(&view));
        let body = if with.is_empty() { include } else { format!("{{% with {} %}}{include}{{% endwith %}}", with.join(", ")) };
        Ok(match guard {
            Some(cond) => format!("{{% if {cond} %}}{body}{{% endif %}}"),
            None => body,
        })
    }

    fn section(&mut self, c: &mut Cursor, args: &str) -> Result<String, Gap> {
        let call = call_args(args)?;
        let Some(Expr::Str(block)) = call.first().map(|a| &a.value) else { return Err(Gap::Unsupported("@section of a computed name".into())) };
        let block = block_name(block);
        let body = match call.get(1) {
            Some(a) => {
                let v = self.env.expr(&a.value)?;
                format!("{{{{ {} }}}}", v.code)
            }
            None => {
                let (body, term) = self.block(c, &["endsection", "show", "stop"])?;
                if term.is_none() {
                    return Err(Gap::Unsupported("missing @endsection".into()));
                }
                c.i += 1;
                if term.as_deref() == Some("show") {
                    return Ok(format!("{{% block {block} %}}{body}{{% endblock %}}"));
                }
                body
            }
        };
        self.blocks.push(format!("{{% block {block} %}}{body}{{% endblock %}}"));
        Ok(String::new())
    }
}

impl Converter<'_, '_> {
    fn livewire_tag(&mut self, tag: &str) -> Result<String, Gap> {
        let inner = tag.trim_start_matches("<livewire:");
        let name: String = inner.chars().take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>').collect();
        let (attrs, _, _) = blade::attributes(&inner[name.len()..]).ok_or_else(|| Gap::Unsupported(format!("<livewire:{name}> attributes")))?;
        let mut parts = vec![string(&name)];
        for attr in attrs {
            let value = match &attr.value {
                blade::AttrValue::Bound(php) => self.env.php(php)?.code,
                blade::AttrValue::Text(pieces) => match pieces.as_slice() {
                    [blade::Piece::Text(t)] => string(t),
                    _ => return Err(Gap::Unsupported(format!("<livewire:{name}> attribute with echoes"))),
                },
                blade::AttrValue::Bare => "true".into(),
                blade::AttrValue::Spread(_) => return Err(Gap::Unsupported(format!("<livewire:{name}> attribute spread"))),
            };
            parts.push(format!("{}={value}", crate::naming::snake(&attr.name.replace(['-', ':', '.'], "_"))));
        }
        Ok(format!("{{{{ livewire({}) }}}}", parts.join(", ")))
    }
}

fn prefix(gap: Gap, view: &str) -> Gap {
    let wrap = |s: String| if s.contains(" in view ") { s } else { format!("{s} in view {view}") };
    match gap {
        Gap::Unbound(s) => Gap::Unbound(wrap(s)),
        Gap::Untyped(s) => Gap::Untyped(wrap(s)),
        Gap::Unsupported(s) => Gap::Unsupported(wrap(s)),
        Gap::Pending(s) => Gap::Pending(wrap(s)),
        Gap::Hook(s) => Gap::Hook(wrap(s)),
    }
}

pub fn raw_text(text: &str) -> String {
    if text.contains("{{") || text.contains("{%") || text.contains("{#") {
        format!("{{% raw %}}{text}{{% endraw %}}")
    } else {
        text.to_owned()
    }
}

fn literal(args: &str) -> Result<String, Gap> {
    match parse(args)? {
        Expr::Str(s) => Ok(s),
        _ => Err(Gap::Unsupported(format!("computed name `{args}`"))),
    }
}

fn call_args(args: &str) -> Result<Vec<Arg>, Gap> {
    match parse(&format!("f({args})"))? {
        Expr::Call(_, args) => Ok(args),
        _ => Err(Gap::Unsupported(format!("arguments `{args}`"))),
    }
}

fn block_name(name: &str) -> String {
    name.replace(['-', '.', ' '], "_")
}

fn split_as(args: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let bytes = args.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b' ' if depth == 0 && args[i..].starts_with(" as ") => return Some((args[..i].trim(), args[i + 4..].trim())),
            _ => {}
        }
    }
    None
}

fn stmt_kind(stmt: &Stmt) -> &'static str {
    match stmt {
        Stmt::Return(_) => "return",
        Stmt::Expr(_) => "expression",
        Stmt::If(..) => "if",
        Stmt::Try(..) => "try",
        Stmt::Foreach(..) => "foreach",
        Stmt::While(..) => "while",
        Stmt::Unsupported(_) => "unsupported",
    }
}

fn substitute(token: &Token, var: &regex::Regex, value: &str) -> Token {
    let swap = |text: &str| var.replace_all(text, regex::NoExpand(value)).into_owned();
    let attrs = |attrs: &[super::blade::Attr]| -> Vec<super::blade::Attr> {
        attrs
            .iter()
            .map(|a| super::blade::Attr {
                name: a.name.clone(),
                value: match &a.value {
                    super::blade::AttrValue::Bound(e) => super::blade::AttrValue::Bound(swap(e)),
                    super::blade::AttrValue::Spread(e) => super::blade::AttrValue::Spread(swap(e)),
                    super::blade::AttrValue::Text(pieces) => super::blade::AttrValue::Text(
                        pieces
                            .iter()
                            .map(|p| match p {
                                super::blade::Piece::Echo(e) => super::blade::Piece::Echo(swap(e)),
                                other => other.clone(),
                            })
                            .collect(),
                    ),
                    other => other.clone(),
                },
            })
            .collect()
    };
    match token {
        Token::Echo(e) => Token::Echo(swap(e)),
        Token::Raw(e) => Token::Raw(swap(e)),
        Token::Php(e) => Token::Php(swap(e)),
        Token::Directive(n, Some(a)) => Token::Directive(n.clone(), Some(swap(a))),
        Token::Open(n, a) => Token::Open(n.clone(), attrs(a)),
        Token::SelfClosing(n, a) => Token::SelfClosing(n.clone(), attrs(a)),
        other => other.clone(),
    }
}
