use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::super::ast::Expr;
use super::super::lower::Gap;
use super::blade::{self, Attr, AttrValue, Piece, Token};
use super::context::T;
use super::convert::{Converter, Cursor};
use super::expr::{Env, Out, parse, string};

#[derive(Debug, Clone)]
pub struct Component {
    pub view: String,
    pub props: Vec<(String, Option<Expr>)>,
    pub free: BTreeSet<String>,
    pub icon: bool,
}

#[derive(Debug, Default)]
pub struct Library {
    pub files: BTreeMap<String, PathBuf>,
    pub sources: BTreeMap<String, String>,
    pub jinja: BTreeMap<String, String>,
    pub classes: BTreeMap<String, (String, Vec<(String, Option<Expr>)>)>,
}

impl Library {
    pub fn source(&self, view: &str) -> Option<String> {
        if let Some(source) = self.sources.get(view) {
            return Some(source.clone());
        }
        std::fs::read_to_string(self.files.get(view)?).ok()
    }

    pub fn component(&self, name: &str) -> Result<Component, Gap> {
        let dotted = name.replace(':', ".");
        if let Some(icon) = name.strip_prefix("ri-")
            && self.jinja.contains_key(&format!("icons.ri.{icon}"))
        {
            return Ok(Component { view: format!("icons.ri.{icon}"), props: Vec::new(), free: BTreeSet::new(), icon: true });
        }
        let class_key = dotted.clone();
        if let Some((view, props)) = self.classes.get(&class_key) {
            let free = self.source(view).map(|s| free_vars(&s)).unwrap_or_default();
            return Ok(Component { view: view.clone(), props: props.clone(), free, icon: false });
        }
        let candidates = [format!("components.{dotted}"), format!("components.{dotted}.index"), format!("components.{dotted}.{}", dotted.rsplit('.').next().unwrap_or(&dotted))];
        let view = candidates
            .into_iter()
            .find(|v| self.files.contains_key(v) || self.sources.contains_key(v))
            .ok_or_else(|| Gap::Unbound(format!("<x-{name}>")))?;
        let source = self.source(&view).unwrap_or_default();
        let props = props_of(&source)?;
        Ok(Component { view, props, free: free_vars(&source), icon: false })
    }
}

pub fn props_of(source: &str) -> Result<Vec<(String, Option<Expr>)>, Gap> {
    for token in blade::lex(source) {
        if let Token::Directive(name, Some(args)) = token
            && name == "props"
        {
            let Expr::Array(items) = parse(&args)? else { return Err(Gap::Unsupported("@props without an array".into())) };
            let mut props = Vec::new();
            for (k, v) in items {
                match (k, v) {
                    (None, Expr::Str(name)) => props.push((name, None)),
                    (Some(Expr::Str(name)), value) => props.push((name, Some(value))),
                    _ => return Err(Gap::Unsupported("@props entry".into())),
                }
            }
            return Ok(props);
        }
    }
    Ok(Vec::new())
}

fn free_vars(source: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let bytes = source.as_bytes();
    for (i, _) in source.match_indices('$') {
        let name: String = source[i + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.is_empty() || !bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_') {
            continue;
        }
        if !matches!(name.as_str(), "attributes" | "slot" | "loop" | "this" | "errors" | "message" | "component" | "__env" | "__data" | "persist" | "wire" | "el" | "event" | "dispatch" | "refs" | "nextTick" | "watch" | "store" | "root") {
            out.insert(name);
        }
    }
    out
}

const AMBIENT_ROOTS: &[&str] = &["settings", "ambient"];

impl Converter<'_, '_> {
    pub(super) fn component(&mut self, c: &mut Cursor, name: &str, attrs: &[Attr], open: bool) -> Result<String, Gap> {
        if name == "dynamic-component" {
            return self.dynamic_icon(attrs);
        }
        let component = self.lib.component(name)?;
        let mut slots: Vec<(String, String)> = Vec::new();
        let mut default_slot = String::new();
        if open {
            loop {
                let (body, term) = self.block_until_close(c)?;
                default_slot.push_str(&body);
                match term {
                    Close::Component => break,
                    Close::Slot(slot_name) => {
                        let (body, term) = self.block_until_close(c)?;
                        if !matches!(term, Close::Component) {
                            return Err(Gap::Unsupported("nested <x-slot>".into()));
                        }
                        slots.push((slot_name, body));
                    }
                }
            }
        }
        let mut sets = String::new();
        let mut with = Vec::new();
        let mut scope: BTreeMap<String, T> = BTreeMap::new();
        if open && !default_slot.trim().is_empty() {
            sets.push_str(&format!("{{% set component_slot %}}{default_slot}{{% endset %}}"));
            with.push("slot=component_slot|trim".to_owned());
        } else {
            with.push("slot=\"\"".to_owned());
        }
        scope.insert("slot".into(), T::Html);
        let mut passed = BTreeSet::new();
        for (slot_name, body) in &slots {
            let var = Env::var_name(slot_name);
            sets.push_str(&format!("{{% set component_slot_{var} %}}{body}{{% endset %}}"));
            with.push(format!("{var}=component_slot_{var}|trim"));
            scope.insert(var.clone(), T::Html);
            passed.insert(var);
        }
        let outer_sets = self.env.sets.replace(Vec::new());
        let mut given: Vec<&Attr> = attrs.iter().collect();
        if component.props.is_empty() && !component.icon {
            for attr in attrs {
                if attr.name.is_empty() || attr.name.contains(':') || attr.name.starts_with('@') {
                    continue;
                }
                let var = Env::var_name(&attr.name.replace('-', "_"));
                let value = self.prop_value(&attr.value)?;
                with.push(format!("{var}={}", value.code));
                scope.insert(var.clone(), value.ty);
                passed.insert(var);
            }
        }
        for (prop, default) in &component.props {
            let var = Env::var_name(prop);
            if passed.contains(&var) {
                continue;
            }
            let kebab = crate::naming::snake(prop).replace('_', "-");
            let found = given.iter().position(|a| a.name == *prop || a.name == kebab);
            let value = match found {
                Some(i) => {
                    let attr = given.remove(i);
                    self.prop_value(&attr.value)?
                }
                None => match default {
                    Some(d) => self.env.expr(d)?,
                    None => Out::new("none", T::Opt(Box::new(T::Mixed))),
                },
            };
            with.push(format!("{var}={}", value.code));
            scope.insert(var.clone(), value.ty);
            passed.insert(var);
        }
        let mut pairs = Vec::new();
        let mut spread = None;
        for attr in given {
            match &attr.value {
                AttrValue::Spread(php) => {
                    let v = self.env.php(php)?;
                    if v.ty != T::Attrs {
                        return Err(Gap::Unsupported(format!("{{{{ {php} }}}} inside a component tag")));
                    }
                    spread = Some(v.code);
                }
                AttrValue::Bare => {
                    let value = if attr.name == "x-data" || attr.name.starts_with("wire:") { String::new() } else { attr.name.clone() };
                    pairs.push(format!("{}: {}", string(&attr.name), string(&value)));
                }
                AttrValue::Text(pieces) => pairs.push(format!("{}: {}", string(&attr.name), self.attr_text(pieces)?)),
                AttrValue::Bound(php) => {
                    let v = self.env.php(php)?;
                    let code = if v.ty == T::Bool { format!("{} if {} else false", string(&attr.name), v.wrapped()) } else { v.code };
                    pairs.push(format!("{}: {code}", string(&attr.name)));
                }
            }
        }
        if component.icon
            && let Some(i) = pairs.iter().position(|p| p.starts_with("\"class\": "))
        {
            let class = pairs.remove(i);
            pairs.push(class);
        }
        let map = format!("{{{}}}", pairs.join(", "));
        let attrs_code = match spread {
            Some(parent) => format!("{parent}.merge_raw({map})"),
            None => format!("attribute_bag({map})"),
        };
        with.push(format!("attrs={attrs_code}"));
        scope.insert("attrs".into(), T::Attrs);
        for free in &component.free {
            let var = Env::var_name(free);
            if !passed.contains(&var) && !scope.contains_key(&var) {
                with.push(format!("{var}=none"));
                scope.insert(var, T::Opt(Box::new(T::Mixed)));
            }
        }
        sets.insert_str(0, &std::mem::replace(&mut self.env.sets, outer_sets).unwrap_or_default().concat());
        let saved = std::mem::replace(&mut self.env.scopes, vec![scope]);
        let saved_roots = self.hide_roots();
        let result = self.view(&component.view);
        self.env.scopes = saved;
        self.restore_roots(saved_roots);
        result?;
        let include = format!("{{% with {} %}}{{% include {} %}}{{% endwith %}}", with.join(", "), string(&component.view));
        Ok(if sets.is_empty() { include } else { format!("{{% with %}}{sets}{include}{{% endwith %}}") })
    }

    fn hide_roots(&mut self) -> BTreeMap<String, usize> {
        let keep: BTreeMap<String, usize> = self.env.tree.roots.iter().filter(|(k, _)| AMBIENT_ROOTS.contains(&k.as_str())).map(|(k, v)| (k.clone(), *v)).collect();
        std::mem::replace(&mut self.env.tree.roots, keep)
    }

    fn restore_roots(&mut self, mut saved: BTreeMap<String, usize>) {
        for root in AMBIENT_ROOTS {
            if let Some(id) = self.env.tree.roots.get(*root).copied() {
                saved.insert((*root).into(), id);
            }
        }
        self.env.tree.roots = saved;
    }

    fn prop_value(&mut self, value: &AttrValue) -> Result<Out, Gap> {
        match value {
            AttrValue::Bare => Ok(Out::new("true", T::Bool)),
            AttrValue::Bound(php) => self.env.php(php),
            AttrValue::Text(pieces) => {
                if let [Piece::Text(t)] = pieces.as_slice() {
                    return Ok(Out::new(string(t), T::Str));
                }
                Ok(Out::new(self.attr_text(pieces)?, T::Str))
            }
            AttrValue::Spread(_) => Err(Gap::Unsupported("attribute spread as a prop".into())),
        }
    }

    fn attr_text(&mut self, pieces: &[Piece]) -> Result<String, Gap> {
        let mut parts = Vec::new();
        let mut markup = false;
        for piece in pieces {
            match piece {
                Piece::Text(t) => {
                    markup |= t.contains(['&', '<', '>', '"', '\'']);
                    parts.push(string(t));
                }
                Piece::Echo(php) => {
                    let v = self.env.php(php)?;
                    markup = true;
                    parts.push(format!("{}|e", v.wrapped()));
                }
            }
        }
        if parts.is_empty() {
            return Ok("\"\"".into());
        }
        let joined = parts.join(" ~ ");
        Ok(if markup { format!("({joined})|safe") } else { joined })
    }

    fn block_until_close(&mut self, c: &mut Cursor) -> Result<(String, Close), Gap> {
        let mut out = String::new();
        loop {
            let (body, term) = self.block(c, &["</x>"])?;
            out.push_str(&body);
            match term {
                Some(_) => {
                    c.i += 1;
                    return Ok((out, Close::Component));
                }
                None => {}
            }
            match c.toks.get(c.i).cloned() {
                Some(Token::Open(name, attrs)) if name == "slot" || name.starts_with("slot:") => {
                    c.i += 1;
                    let slot_name = match name.strip_prefix("slot:") {
                        Some(n) => n.to_owned(),
                        None => attrs
                            .iter()
                            .find_map(|a| match (&a.name[..], &a.value) {
                                ("name", AttrValue::Text(p)) => match p.as_slice() {
                                    [Piece::Text(t)] => Some(t.clone()),
                                    _ => None,
                                },
                                _ => None,
                            })
                            .ok_or_else(|| Gap::Unsupported("<x-slot> without a literal name".into()))?,
                    };
                    return Ok((out, Close::Slot(slot_name)));
                }
                _ => return Err(Gap::Unsupported("component without a closing tag".into())),
            }
        }
    }

    fn dynamic_icon(&mut self, attrs: &[Attr]) -> Result<String, Gap> {
        let mut target = None;
        let mut pairs = Vec::new();
        let mut class = None;
        for attr in attrs {
            match (&attr.name[..], &attr.value) {
                ("component", AttrValue::Bound(php)) => target = Some(self.env.php(php)?),
                (name, AttrValue::Text(pieces)) => {
                    let value = format!("{}: {}", string(name), self.attr_text(pieces)?);
                    if name == "class" { class = Some(value) } else { pairs.push(value) }
                }
                (name, AttrValue::Bound(php)) => {
                    let value = format!("{}: {}", string(name), self.env.php(php)?.code);
                    if name == "class" { class = Some(value) } else { pairs.push(value) }
                }
                _ => return Err(Gap::Unsupported("<x-dynamic-component> attribute".into())),
            }
        }
        pairs.extend(class);
        let target = target.ok_or_else(|| Gap::Unsupported("<x-dynamic-component> without :component".into()))?;
        Ok(format!(
            "{{% with slot=\"\", attrs=attribute_bag({{{}}}) %}}{{% include \"icons.ri.\" ~ {}[3:] %}}{{% endwith %}}",
            pairs.join(", "),
            target.wrapped()
        ))
    }
}

enum Close {
    Component,
    Slot(String),
}
