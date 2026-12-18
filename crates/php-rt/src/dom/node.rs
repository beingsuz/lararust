use super::tree::{Kind, Tree, lock};
use super::{Doc, attach, dom_error, handle, public, this_node, wrap, wrap_opt};
use crate::class::{ClassDef, MethodInfo, insert_class, put};
use crate::{Error, Result, Value, arg};

macro_rules! sync {
    ($class:literal, $f:path) => {
        public($class, |ctx, args| Box::pin(async move { $f(&ctx.this, &args) }))
    };
}

pub(super) use sync;

pub fn node_arg(value: &Value, method: &str, position: usize, name: &str) -> Result<(Doc, usize)> {
    handle(value).ok_or_else(|| {
        let given = match value {
            Value::Object(o) => o.class().to_owned(),
            other => other.type_name().to_owned(),
        };
        Error::type_error(format!("{method}(): Argument #{position} (${name}) must be of type DOMNode, {given} given"))
    })
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':' || (c as u32) >= 0x80
}

pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(|c| is_name_start(c) || c.is_ascii_digit() || c == '-' || c == '.')
}

fn element_children(tree: &Tree, id: usize) -> Vec<usize> {
    tree.node(id).children.iter().copied().filter(|c| tree.kind(*c) == Kind::Element).collect()
}

fn sibling_element(tree: &Tree, id: usize, forward: bool) -> Option<usize> {
    let mut current = id;
    loop {
        current = if forward { tree.next_sibling(current)? } else { tree.prev_sibling(current)? };
        if tree.kind(current) == Kind::Element {
            return Some(current);
        }
    }
}

fn whole_text(tree: &Tree, id: usize) -> String {
    let is_text = |n: usize| matches!(tree.kind(n), Kind::Text | Kind::CData);
    let mut start = id;
    while let Some(prev) = tree.prev_sibling(start).filter(|p| is_text(*p)) {
        start = prev;
    }
    let mut out = tree.node(start).value.clone();
    let mut current = start;
    while let Some(next) = tree.next_sibling(current).filter(|n| is_text(*n)) {
        out.push_str(&tree.node(next).value);
        current = next;
    }
    out
}

fn str_or_null(value: Option<String>) -> Value {
    value.map_or(Value::Null, |s| Value::from(s.as_str()))
}

enum Out {
    Value(Value),
    Node(Option<usize>),
    Children(usize),
    Attributes(usize),
    Document,
    Missing,
}

fn compute(tree: &Tree, id: usize, name: &str) -> Out {
    let node = tree.node(id);
    let kind = node.kind();
    let value = |v: Value| Out::Value(v);
    match (name, kind) {
        ("nodeType", _) => value(Value::Int(match kind {
            Kind::Element => 1,
            Kind::Attr => 2,
            Kind::Text => 3,
            Kind::CData => 4,
            Kind::Pi => 7,
            Kind::Comment => 8,
            Kind::Document => if tree.html { 13 } else { 9 },
            Kind::Doctype => 10,
            Kind::Fragment => 11,
        })),
        ("nodeName", _) => value(Value::from(match kind {
            Kind::Element | Kind::Attr => node.qualified(),
            Kind::Text => "#text".into(),
            Kind::CData => "#cdata-section".into(),
            Kind::Comment => "#comment".into(),
            Kind::Document => "#document".into(),
            Kind::Fragment => "#document-fragment".into(),
            Kind::Doctype | Kind::Pi => node.name.clone(),
        })),
        ("nodeValue", Kind::Element) => value(Value::from(tree.text_content(id))),
        ("nodeValue", Kind::Attr | Kind::Text | Kind::CData | Kind::Comment | Kind::Pi) => value(Value::from(node.value.as_str())),
        ("nodeValue", _) => value(Value::Null),
        ("textContent", Kind::Doctype) => value(Value::Null),
        ("textContent", _) => value(Value::from(tree.text_content(id))),
        ("parentNode", Kind::Attr) => Out::Node(node.owner),
        ("doctype", Kind::Document) => Out::Node(tree.doctype()),
        ("documentElement", Kind::Document) => Out::Node(tree.document_element()),
        ("parentNode", _) => Out::Node(node.parent),
        ("parentElement", _) => Out::Node(node.parent.filter(|p| tree.kind(*p) == Kind::Element)),
        ("childNodes", _) => Out::Children(id),
        ("firstChild", _) => Out::Node(node.children.first().copied()),
        ("lastChild", _) => Out::Node(node.children.last().copied()),
        ("previousSibling", _) => Out::Node(tree.prev_sibling(id)),
        ("nextSibling", _) => Out::Node(tree.next_sibling(id)),
        ("attributes", Kind::Element) => Out::Attributes(id),
        ("attributes", _) => value(Value::Null),
        ("ownerDocument", Kind::Document) => value(Value::Null),
        ("ownerDocument", _) => if tree.orphan { value(Value::Null) } else { Out::Document },
        ("namespaceURI", Kind::Element | Kind::Attr) => {
            let ns = if kind == Kind::Element { node.ns.clone() } else { node.prefix.as_deref().and_then(|p| tree.lookup_ns(id, Some(p))) };
            value(str_or_null(ns))
        }
        ("namespaceURI", _) => value(Value::Null),
        ("prefix", Kind::Element | Kind::Attr) => value(Value::from(node.prefix.clone().unwrap_or_default())),
        ("prefix", _) => value(Value::from("")),
        ("localName", Kind::Element | Kind::Attr) => value(Value::from(node.name.as_str())),
        ("localName", _) => value(Value::Null),
        ("baseURI", _) => value(Value::Null),
        ("isConnected", _) => value(Value::Bool(!tree.orphan && tree.root(id) == 0)),
        ("tagName", Kind::Element) => value(Value::from(node.qualified())),
        ("id", Kind::Element) => value(Value::from(tree.attr_value(id, "id").unwrap_or_default())),
        ("className", Kind::Element) => value(Value::from(tree.attr_value(id, "class").unwrap_or_default())),
        ("childElementCount", Kind::Element | Kind::Document | Kind::Fragment) => value(Value::Int(element_children(tree, id).len() as i64)),
        ("firstElementChild", Kind::Element | Kind::Document | Kind::Fragment) => Out::Node(element_children(tree, id).first().copied()),
        ("lastElementChild", Kind::Element | Kind::Document | Kind::Fragment) => Out::Node(element_children(tree, id).last().copied()),
        ("previousElementSibling", Kind::Element | Kind::Text | Kind::CData | Kind::Comment | Kind::Pi) => Out::Node(sibling_element(tree, id, false)),
        ("nextElementSibling", Kind::Element | Kind::Text | Kind::CData | Kind::Comment | Kind::Pi) => Out::Node(sibling_element(tree, id, true)),
        ("schemaTypeInfo", Kind::Element | Kind::Attr) => value(Value::Null),
        ("data", Kind::Text | Kind::CData | Kind::Comment | Kind::Pi) => value(Value::from(node.value.as_str())),
        ("length", Kind::Text | Kind::CData | Kind::Comment) => value(Value::Int(node.value.chars().count() as i64)),
        ("wholeText", Kind::Text | Kind::CData) => value(Value::from(whole_text(tree, id))),
        ("name", Kind::Attr) => value(Value::from(node.qualified())),
        ("value", Kind::Attr) => value(Value::from(node.value.as_str())),
        ("ownerElement", Kind::Attr) => Out::Node(node.owner),
        ("specified", Kind::Attr) => value(Value::Bool(true)),
        ("name", Kind::Doctype) => value(Value::from(node.name.as_str())),
        ("publicId", Kind::Doctype) => value(Value::from(node.public_id.clone().unwrap_or_default())),
        ("systemId", Kind::Doctype) => value(Value::from(node.system_id.clone().unwrap_or_default())),
        ("internalSubset", Kind::Doctype) => value(Value::Null),
        ("target", Kind::Pi) => value(Value::from(node.name.as_str())),
        _ => Out::Missing,
    }
}

pub fn get_prop(this: &Value, name: &str) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let out = {
        let tree = lock(&doc);
        if tree.kind(id) == Kind::Document
            && let Some(value) = super::document::doc_prop(&tree, name)
        {
            return Ok(value);
        }
        compute(&tree, id, name)
    };
    Ok(match out {
        Out::Value(v) => v,
        Out::Node(n) => wrap_opt(&doc, n),
        Out::Children(id) => super::list::node_list(&doc, super::list::Spec::Children(id))?,
        Out::Attributes(id) => super::list::attr_map(&doc, id)?,
        Out::Document => wrap(&doc, 0),
        Out::Missing => crate::class::raw_prop(this, name).unwrap_or(Value::Null),
    })
}

pub fn set_prop(this: &Value, name: &str, value: &Value) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let mut tree = lock(&doc);
    let kind = tree.kind(id);
    if kind == Kind::Document && super::document::set_doc_prop(&mut tree, name, value) {
        return Ok(Value::Null);
    }
    let text = value.to_php_string();
    match (name, kind) {
        ("nodeValue" | "textContent", Kind::Document) => {}
        ("nodeValue", Kind::Element | Kind::Attr) => {
            tree.set_text_content(id, &super::document::parse_content(&text).unwrap_or_default());
            drop(tree);
            super::document::content_error("DOMNode::$nodeValue", &text)?;
        }
        ("nodeValue" | "textContent", _) => tree.set_text_content(id, &text),
        ("data", Kind::Text | Kind::CData | Kind::Comment | Kind::Pi) | ("value", Kind::Attr) => tree.set_text_content(id, &text),
        ("id", Kind::Element) => {
            tree.set_attr(id, "id", &text);
        }
        ("className", Kind::Element) => {
            tree.set_attr(id, "class", &text);
        }
        _ => {
            drop(tree);
            put(this, name, value.clone());
        }
    }
    Ok(Value::Null)
}

fn magic_get(this: &Value, args: &[Value]) -> Result<Value> {
    get_prop(this, &arg(args, 0).to_php_string())
}

fn magic_set(this: &Value, args: &[Value]) -> Result<Value> {
    set_prop(this, &arg(args, 0).to_php_string(), &arg(args, 1))
}

fn magic_isset(this: &Value, args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(!get_prop(this, &arg(args, 0).to_php_string())?.is_null()))
}

pub fn adopt(target: &Doc, value: &Value) -> Result<usize> {
    let (doc, id) = handle(value).ok_or_else(|| Error::type_error("Argument must be of type DOMNode"))?;
    if std::sync::Arc::ptr_eq(&doc, target) {
        return Ok(id);
    }
    let orphan = lock(&doc).orphan;
    if !orphan {
        return Err(dom_error(4));
    }
    let new_id = {
        let source = lock(&doc);
        let mut tree = lock(target);
        let new_id = tree.import_from(&source, id, true);
        drop(tree);
        new_id
    };
    attach(value, target, new_id);
    Ok(new_id)
}

fn check_insert(tree: &Tree, parent: usize, child: usize) -> Result<()> {
    let parent_kind = tree.kind(parent);
    let child_kind = tree.kind(child);
    if !matches!(parent_kind, Kind::Element | Kind::Document | Kind::Fragment) {
        return Err(dom_error(3));
    }
    if matches!(child_kind, Kind::Attr | Kind::Document) || tree.is_ancestor(child, parent) {
        return Err(dom_error(3));
    }
    if parent_kind == Kind::Document && child_kind == Kind::Element && tree.document_element().is_some_and(|e| e != child) {
        return Err(dom_error(3));
    }
    Ok(())
}

fn append_child(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let child_value = arg(args, 0);
    node_arg(&child_value, "DOMNode::appendChild", 1, "node")?;
    let child = adopt(&doc, &child_value)?;
    let mut tree = lock(&doc);
    check_insert(&tree, id, child)?;
    tree.insert_reconciled(id, child, None);
    Ok(child_value)
}

fn insert_before(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let child_value = arg(args, 0);
    node_arg(&child_value, "DOMNode::insertBefore", 1, "node")?;
    let reference = match arg(args, 1) {
        Value::Null => None,
        other => Some(node_arg(&other, "DOMNode::insertBefore", 2, "child")?.1),
    };
    let child = adopt(&doc, &child_value)?;
    let mut tree = lock(&doc);
    if let Some(r) = reference
        && tree.parent(r) != Some(id)
    {
        return Err(dom_error(8));
    }
    check_insert(&tree, id, child)?;
    if reference == Some(child) {
        return Ok(child_value);
    }
    tree.insert_reconciled(id, child, reference);
    Ok(child_value)
}

fn remove_child(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let child_value = arg(args, 0);
    let (_, child) = node_arg(&child_value, "DOMNode::removeChild", 1, "child")?;
    let mut tree = lock(&doc);
    if tree.parent(child) != Some(id) {
        return Err(dom_error(8));
    }
    tree.detach(child);
    Ok(child_value)
}

fn replace_child(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let new_value = arg(args, 0);
    node_arg(&new_value, "DOMNode::replaceChild", 1, "node")?;
    let old_value = arg(args, 1);
    let (_, old) = node_arg(&old_value, "DOMNode::replaceChild", 2, "child")?;
    let new = adopt(&doc, &new_value)?;
    let mut tree = lock(&doc);
    if tree.parent(old) != Some(id) {
        return Err(dom_error(8));
    }
    if new == old {
        return Ok(old_value);
    }
    if tree.is_ancestor(new, id) || matches!(tree.kind(new), Kind::Attr | Kind::Document) {
        return Err(dom_error(3));
    }
    tree.insert_reconciled(id, new, Some(old));
    tree.detach(old);
    Ok(old_value)
}

fn clone_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let deep = args.first().is_some_and(Value::truthy);
    let copy = lock(&doc).clone_node(id, deep);
    Ok(wrap(&doc, copy))
}

fn has_child_nodes(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    Ok(Value::Bool(!lock(&doc).node(id).children.is_empty()))
}

fn has_attributes(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    Ok(Value::Bool(!lock(&doc).node(id).attrs.is_empty()))
}

fn is_same_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    Ok(Value::Bool(handle(&arg(args, 0)).is_some_and(|(d, i)| std::sync::Arc::ptr_eq(&d, &doc) && i == id)))
}

fn contains(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let Some((other_doc, other)) = handle(&arg(args, 0)) else { return Ok(Value::Bool(false)) };
    Ok(Value::Bool(std::sync::Arc::ptr_eq(&doc, &other_doc) && lock(&doc).is_ancestor(id, other)))
}

fn normalize_tree(tree: &mut Tree, id: usize) {
    let children = tree.node(id).children.clone();
    let mut previous_text: Option<usize> = None;
    for child in children {
        match tree.kind(child) {
            Kind::Text => {
                if tree.node(child).value.is_empty() {
                    tree.detach(child);
                    continue;
                }
                if let Some(prev) = previous_text {
                    let value = tree.node(child).value.clone();
                    tree.nodes[prev].value.push_str(&value);
                    tree.detach(child);
                } else {
                    previous_text = Some(child);
                }
            }
            Kind::Element => {
                previous_text = None;
                normalize_tree(tree, child);
            }
            _ => previous_text = None,
        }
    }
}

fn normalize(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    normalize_tree(&mut lock(&doc), id);
    Ok(Value::Null)
}

fn node_path(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let tree = lock(&doc);
    let mut parts = Vec::new();
    let mut current = id;
    loop {
        let node = tree.node(current);
        let part = match node.kind() {
            Kind::Document => break,
            Kind::Attr => format!("@{}", node.qualified()),
            kind => {
                let label = match kind {
                    Kind::Element => node.qualified(),
                    Kind::Text | Kind::CData => "text()".into(),
                    Kind::Comment => "comment()".into(),
                    Kind::Pi => "processing-instruction()".into(),
                    _ => String::new(),
                };
                match node.parent {
                    Some(parent) => {
                        let same: Vec<usize> = tree
                            .node(parent)
                            .children
                            .iter()
                            .copied()
                            .filter(|c| {
                                let n = tree.node(*c);
                                let same_text = matches!(kind, Kind::Text | Kind::CData) && matches!(n.kind(), Kind::Text | Kind::CData);
                                same_text || (n.kind() == kind && (kind != Kind::Element || n.qualified() == node.qualified()))
                            })
                            .collect();
                        if same.len() > 1 {
                            let at = same.iter().position(|c| *c == current).unwrap_or(0) + 1;
                            format!("{label}[{at}]")
                        } else {
                            label
                        }
                    }
                    None => label,
                }
            }
        };
        parts.push(part);
        let next = if node.kind() == Kind::Attr { node.owner } else { node.parent };
        match next {
            Some(n) => current = n,
            None => break,
        }
    }
    parts.reverse();
    Ok(Value::from(format!("/{}", parts.join("/"))))
}

fn lookup_namespace_uri(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let prefix = match arg(args, 0) {
        Value::Null => None,
        v => Some(v.to_php_string()).filter(|s| !s.is_empty()),
    };
    let tree = lock(&doc);
    let start = if id == 0 { tree.document_element().unwrap_or(0) } else { id };
    Ok(str_or_null(tree.lookup_ns(start, prefix.as_deref())))
}

fn line_no(_: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Int(0))
}

fn c14n(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let tree = lock(&doc);
    Ok(Value::from(super::serialize::xml(&tree, id)))
}

fn clone_magic(this: &Value, _: &[Value]) -> Result<Value> {
    let Some((doc, id)) = handle(this) else { return Ok(Value::Null) };
    let copy = lock(&doc).clone_node(id, true);
    attach(this, &doc, copy);
    Ok(Value::Null)
}

fn get_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let name = arg(args, 0).to_php_string();
    let tree = lock(&doc);
    if let Some(prefix) = name.strip_prefix("xmlns") {
        let prefix = prefix.strip_prefix(':');
        if (prefix.is_some() || name == "xmlns")
            && let Some((_, uri)) = tree.node(id).ns_decls.iter().find(|(p, _)| p.as_deref() == prefix)
        {
            return Ok(Value::from(uri.as_str()));
        }
    }
    Ok(Value::from(tree.attr_value(id, &name).unwrap_or_default()))
}

fn get_attribute_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let local = arg(args, 1).to_php_string();
    let tree = lock(&doc);
    let ns = Some(arg(args, 0).to_php_string()).filter(|s| !s.is_empty());
    let found = tree.node(id).attrs.iter().copied().find(|a| {
        let n = tree.node(*a);
        n.name == local && n.prefix.as_deref().and_then(|p| tree.lookup_ns(*a, Some(p))) == ns
    });
    Ok(Value::from(found.map(|a| tree.node(a).value.clone()).unwrap_or_default()))
}

fn has_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let name = arg(args, 0).to_php_string();
    let tree = lock(&doc);
    let is_ns = name == "xmlns" || name.starts_with("xmlns:");
    let declared = is_ns && tree.node(id).ns_decls.iter().any(|(p, _)| p.as_deref() == name.strip_prefix("xmlns:"));
    Ok(Value::Bool(declared || tree.attr(id, &name).is_some()))
}

fn set_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let value = arg(args, 1).to_php_string();
    let attr = {
        let mut tree = lock(&doc);
        if tree.kind(id) != Kind::Element {
            return Err(dom_error(7));
        }
        if !tree.html && (name == "xmlns" || name.starts_with("xmlns:")) {
            let prefix = name.strip_prefix("xmlns:").map(str::to_owned);
            let decls = &mut tree.nodes[id].ns_decls;
            match decls.iter_mut().find(|(p, _)| *p == prefix) {
                Some(entry) => entry.1 = value,
                None => decls.push((prefix, value)),
            }
            return Ok(Value::Bool(true));
        }
        tree.set_attr(id, &name, &value)
    };
    Ok(wrap(&doc, attr))
}

fn set_attribute_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let uri = arg(args, 0).to_php_string();
    let name = arg(args, 1).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let value = arg(args, 2).to_php_string();
    let mut tree = lock(&doc);
    if name == "xmlns" || name.starts_with("xmlns:") {
        let prefix = name.strip_prefix("xmlns:").map(str::to_owned);
        let decls = &mut tree.nodes[id].ns_decls;
        match decls.iter_mut().find(|(p, _)| *p == prefix) {
            Some(entry) => entry.1 = value,
            None => decls.push((prefix, value)),
        }
        return Ok(Value::Null);
    }
    let attr = tree.set_attr(id, &name, &value);
    if let Some(prefix) = tree.node(attr).prefix.clone()
        && !uri.is_empty()
        && tree.lookup_ns(id, Some(&prefix)).is_none()
    {
        tree.nodes[id].ns_decls.push((Some(prefix), uri));
    }
    Ok(Value::Null)
}

fn remove_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let name = arg(args, 0).to_php_string();
    let mut tree = lock(&doc);
    if !tree.html && (name == "xmlns" || name.starts_with("xmlns:")) {
        let prefix = name.strip_prefix("xmlns:").map(str::to_owned);
        let before = tree.nodes[id].ns_decls.len();
        tree.nodes[id].ns_decls.retain(|(p, _)| *p != prefix);
        return Ok(Value::Bool(before != tree.nodes[id].ns_decls.len()));
    }
    Ok(Value::Bool(tree.remove_attr(id, &name)))
}

fn toggle_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let force = args.get(1).filter(|v| !v.is_null()).map(Value::truthy);
    let mut tree = lock(&doc);
    let present = tree.attr(id, &name).is_some();
    let want = force.unwrap_or(!present);
    if want && !present {
        tree.set_attr(id, &name, "");
    } else if !want && present {
        tree.remove_attr(id, &name);
    }
    Ok(Value::Bool(want))
}

fn attribute_names(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let tree = lock(&doc);
    let names: Vec<Value> = tree.node(id).attrs.iter().map(|a| Value::from(tree.node(*a).qualified())).collect();
    Ok(Value::from(names))
}

fn get_attribute_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let found = lock(&doc).attr(id, &arg(args, 0).to_php_string());
    Ok(found.map_or(Value::Bool(false), |a| wrap(&doc, a)))
}

fn set_attribute_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let attr_value = arg(args, 0);
    node_arg(&attr_value, "DOMElement::setAttributeNode", 1, "attr")?;
    let attr = adopt(&doc, &attr_value)?;
    let mut tree = lock(&doc);
    if tree.kind(attr) != Kind::Attr {
        return Err(dom_error(3));
    }
    let name = tree.node(attr).qualified();
    let previous = tree.attr(id, &name).filter(|p| *p != attr);
    if let Some(prev) = previous {
        tree.detach(prev);
    }
    tree.attach_attr(id, attr);
    drop(tree);
    Ok(previous.map_or(Value::Null, |p| wrap(&doc, p)))
}

fn remove_attribute_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let attr_value = arg(args, 0);
    let (_, attr) = node_arg(&attr_value, "DOMElement::removeAttributeNode", 1, "attr")?;
    let mut tree = lock(&doc);
    if tree.node(attr).owner != Some(id) {
        return Err(dom_error(8));
    }
    tree.detach(attr);
    Ok(attr_value)
}

pub fn elements_by_tag(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    super::list::node_list(&doc, super::list::Spec::Tag(id, arg(args, 0).to_php_string()))
}

pub fn elements_by_tag_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let ns = match arg(args, 0) {
        Value::Null => None,
        v => Some(v.to_php_string()).filter(|s| !s.is_empty()),
    };
    let local = arg(args, 1).to_php_string();
    let found: Vec<usize> = {
        let tree = lock(&doc);
        tree.descendants(id)
            .into_iter()
            .filter(|n| {
                let node = tree.node(*n);
                node.kind() == Kind::Element && (local == "*" || node.name == local) && (ns.as_deref() == Some("*") || node.ns == ns)
            })
            .collect()
    };
    super::list::node_list(&doc, super::list::Spec::Static(found))
}

fn attr_ns(tree: &Tree, id: usize, args: &[Value]) -> Option<usize> {
    let ns = Some(arg(args, 0).to_php_string()).filter(|s| !s.is_empty());
    let local = arg(args, 1).to_php_string();
    tree.node(id).attrs.iter().copied().find(|a| {
        let n = tree.node(*a);
        n.name == local && n.prefix.as_deref().and_then(|p| tree.lookup_ns(*a, Some(p))) == ns
    })
}

fn has_attribute_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    Ok(Value::Bool(attr_ns(&lock(&doc), id, args).is_some()))
}

fn remove_attribute_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let mut tree = lock(&doc);
    if let Some(attr) = attr_ns(&tree, id, args) {
        tree.detach(attr);
    }
    Ok(Value::Null)
}

fn get_attribute_node_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let found = attr_ns(&lock(&doc), id, args);
    Ok(wrap_opt(&doc, found))
}

fn child_nodes_arg(doc: &Doc, args: &[Value]) -> Result<Vec<usize>> {
    let mut out = Vec::new();
    for value in args {
        let id = if handle(value).is_some() {
            adopt(doc, value)?
        } else {
            let text = value.to_php_string();
            lock(doc).text(&text)
        };
        out.push(id);
    }
    Ok(out)
}

fn append(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let nodes = child_nodes_arg(&doc, args)?;
    let mut tree = lock(&doc);
    for node in nodes {
        check_insert(&tree, id, node)?;
        tree.append(id, node);
    }
    Ok(Value::Null)
}

fn prepend(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let nodes = child_nodes_arg(&doc, args)?;
    let mut tree = lock(&doc);
    let first = tree.node(id).children.first().copied();
    for node in nodes {
        check_insert(&tree, id, node)?;
        tree.insert_at(id, node, first);
    }
    Ok(Value::Null)
}

fn before(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let nodes = child_nodes_arg(&doc, args)?;
    let mut tree = lock(&doc);
    let Some(parent) = tree.parent(id) else { return Ok(Value::Null) };
    for node in nodes {
        tree.insert_at(parent, node, Some(id));
    }
    Ok(Value::Null)
}

fn after(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let nodes = child_nodes_arg(&doc, args)?;
    let mut tree = lock(&doc);
    let Some(parent) = tree.parent(id) else { return Ok(Value::Null) };
    let next = tree.next_sibling(id);
    for node in nodes {
        tree.insert_at(parent, node, next);
    }
    Ok(Value::Null)
}

fn replace_with(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let nodes = child_nodes_arg(&doc, args)?;
    let mut tree = lock(&doc);
    let Some(parent) = tree.parent(id) else { return Ok(Value::Null) };
    for node in nodes {
        tree.insert_at(parent, node, Some(id));
    }
    tree.detach(id);
    Ok(Value::Null)
}

fn remove(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    lock(&doc).detach(id);
    Ok(Value::Null)
}

fn char_offsets(text: &str, offset: i64, count: i64) -> Result<(usize, usize)> {
    let len = text.chars().count() as i64;
    if offset < 0 || offset > len || count < 0 {
        return Err(dom_error(1));
    }
    let end = (offset + count).min(len);
    let byte = |i: i64| text.char_indices().nth(i as usize).map_or(text.len(), |(b, _)| b);
    Ok((byte(offset), byte(end)))
}

fn substring_data(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let tree = lock(&doc);
    let text = &tree.node(id).value;
    let (a, b) = char_offsets(text, arg(args, 0).to_int(), arg(args, 1).to_int())?;
    Ok(Value::from(&text[a..b]))
}

fn append_data(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    lock(&doc).nodes[id].value.push_str(&arg(args, 0).to_php_string());
    Ok(Value::Bool(true))
}

fn insert_data(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let mut tree = lock(&doc);
    let (a, _) = char_offsets(&tree.node(id).value, arg(args, 0).to_int(), 0)?;
    tree.nodes[id].value.insert_str(a, &arg(args, 1).to_php_string());
    Ok(Value::Bool(true))
}

fn delete_data(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let mut tree = lock(&doc);
    let (a, b) = char_offsets(&tree.node(id).value, arg(args, 0).to_int(), arg(args, 1).to_int())?;
    tree.nodes[id].value.replace_range(a..b, "");
    Ok(Value::Bool(true))
}

fn replace_data(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let mut tree = lock(&doc);
    let (a, b) = char_offsets(&tree.node(id).value, arg(args, 0).to_int(), arg(args, 1).to_int())?;
    tree.nodes[id].value.replace_range(a..b, &arg(args, 2).to_php_string());
    Ok(Value::Bool(true))
}

fn split_text(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let new = {
        let mut tree = lock(&doc);
        let (a, _) = char_offsets(&tree.node(id).value, arg(args, 0).to_int(), 0)?;
        let rest = tree.nodes[id].value.split_off(a);
        let kind = tree.kind(id);
        let name = tree.node(id).name.clone();
        let new = tree.add(kind, &name, &rest);
        if let Some(parent) = tree.parent(id) {
            let next = tree.next_sibling(id);
            tree.insert_at(parent, new, next);
        }
        new
    };
    Ok(wrap(&doc, new))
}

fn is_whitespace(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    Ok(Value::Bool(lock(&doc).node(id).value.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))))
}

fn construct_element(this: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let mut tree = Tree::new(false);
    tree.orphan = true;
    let id = tree.element(&name);
    if let Some((prefix, local)) = name.split_once(':') {
        tree.nodes[id].prefix = Some(prefix.to_owned());
        tree.nodes[id].name = local.to_owned();
    }
    let value = arg(args, 1).to_php_string();
    if !value.is_empty() {
        let text = tree.text(&value);
        tree.append(id, text);
    }
    if args.len() > 2 && !arg(args, 2).is_null() {
        let uri = arg(args, 2).to_php_string();
        let prefix = tree.node(id).prefix.clone();
        tree.nodes[id].ns_decls.push((prefix, uri));
    }
    attach(this, &super::new_doc(tree), id);
    Ok(Value::Null)
}

fn construct_simple(this: &Value, kind: Kind, name: &str, value: &str) {
    let mut tree = Tree::new(false);
    tree.orphan = true;
    let id = tree.add(kind, name, value);
    attach(this, &super::new_doc(tree), id);
}

fn construct_text(this: &Value, args: &[Value]) -> Result<Value> {
    construct_simple(this, Kind::Text, "#text", &arg(args, 0).to_php_string());
    Ok(Value::Null)
}

fn construct_comment(this: &Value, args: &[Value]) -> Result<Value> {
    construct_simple(this, Kind::Comment, "#comment", &arg(args, 0).to_php_string());
    Ok(Value::Null)
}

fn construct_cdata(this: &Value, args: &[Value]) -> Result<Value> {
    construct_simple(this, Kind::CData, "#cdata-section", &arg(args, 0).to_php_string());
    Ok(Value::Null)
}

fn construct_attr(this: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    construct_simple(this, Kind::Attr, &name, &arg(args, 1).to_php_string());
    Ok(Value::Null)
}

fn construct_pi(this: &Value, args: &[Value]) -> Result<Value> {
    construct_simple(this, Kind::Pi, &arg(args, 0).to_php_string(), &arg(args, 1).to_php_string());
    Ok(Value::Null)
}

fn construct_fragment(this: &Value, _: &[Value]) -> Result<Value> {
    construct_simple(this, Kind::Fragment, "#document-fragment", "");
    Ok(Value::Null)
}

fn append_xml(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let source = format!("<__fragment>{}</__fragment>", arg(args, 0).to_php_string());
    let parsed = super::xml::parse(&source, true);
    if !parsed.ok {
        super::report("DOMDocumentFragment::appendXML", parsed.errors, 0)?;
        return Ok(Value::Bool(false));
    }
    let mut tree = lock(&doc);
    let Some(wrapper) = parsed.tree.document_element() else { return Ok(Value::Bool(false)) };
    for child in parsed.tree.node(wrapper).children.clone() {
        let copy = tree.import_from(&parsed.tree, child, true);
        tree.append(id, copy);
    }
    Ok(Value::Bool(true))
}

fn node_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__get" => sync!("DOMNode", magic_get),
        "__set" => sync!("DOMNode", magic_set),
        "__isset" => sync!("DOMNode", magic_isset),
        "__clone" => sync!("DOMNode", clone_magic),
        "appendchild" => sync!("DOMNode", append_child),
        "insertbefore" => sync!("DOMNode", insert_before),
        "removechild" => sync!("DOMNode", remove_child),
        "replacechild" => sync!("DOMNode", replace_child),
        "clonenode" => sync!("DOMNode", clone_node),
        "haschildnodes" => sync!("DOMNode", has_child_nodes),
        "hasattributes" => sync!("DOMNode", has_attributes),
        "issamenode" => sync!("DOMNode", is_same_node),
        "contains" => sync!("DOMNode", contains),
        "normalize" => sync!("DOMNode", normalize),
        "getnodepath" => sync!("DOMNode", node_path),
        "lookupnamespaceuri" => sync!("DOMNode", lookup_namespace_uri),
        "getlineno" => sync!("DOMNode", line_no),
        "c14n" => sync!("DOMNode", c14n),
        _ => None,
    }
}

fn element_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => sync!("DOMElement", construct_element),
        "getattribute" => sync!("DOMElement", get_attribute),
        "getattributens" => sync!("DOMElement", get_attribute_ns),
        "hasattribute" => sync!("DOMElement", has_attribute),
        "setattribute" => sync!("DOMElement", set_attribute),
        "setattributens" => sync!("DOMElement", set_attribute_ns),
        "removeattribute" => sync!("DOMElement", remove_attribute),
        "toggleattribute" => sync!("DOMElement", toggle_attribute),
        "getattributenames" => sync!("DOMElement", attribute_names),
        "getattributenode" => sync!("DOMElement", get_attribute_node),
        "setattributenode" => sync!("DOMElement", set_attribute_node),
        "removeattributenode" => sync!("DOMElement", remove_attribute_node),
        "getelementsbytagname" => sync!("DOMElement", elements_by_tag),
        "getelementsbytagnamens" => sync!("DOMElement", elements_by_tag_ns),
        "hasattributens" => sync!("DOMElement", has_attribute_ns),
        "removeattributens" => sync!("DOMElement", remove_attribute_ns),
        "getattributenodens" => sync!("DOMElement", get_attribute_node_ns),
        "append" => sync!("DOMElement", append),
        "prepend" => sync!("DOMElement", prepend),
        "before" => sync!("DOMElement", before),
        "after" => sync!("DOMElement", after),
        "replacewith" => sync!("DOMElement", replace_with),
        "remove" => sync!("DOMElement", remove),
        _ => None,
    }
}

fn character_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "substringdata" => sync!("DOMCharacterData", substring_data),
        "appenddata" => sync!("DOMCharacterData", append_data),
        "insertdata" => sync!("DOMCharacterData", insert_data),
        "deletedata" => sync!("DOMCharacterData", delete_data),
        "replacedata" => sync!("DOMCharacterData", replace_data),
        "before" => sync!("DOMCharacterData", before),
        "after" => sync!("DOMCharacterData", after),
        "replacewith" => sync!("DOMCharacterData", replace_with),
        "remove" => sync!("DOMCharacterData", remove),
        _ => None,
    }
}

fn text_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => sync!("DOMText", construct_text),
        "splittext" => sync!("DOMText", split_text),
        "iswhitespaceinelementcontent" | "iselementcontentwhitespace" => sync!("DOMText", is_whitespace),
        _ => None,
    }
}

fn fragment_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => sync!("DOMDocumentFragment", construct_fragment),
        "appendxml" => sync!("DOMDocumentFragment", append_xml),
        "append" => sync!("DOMDocumentFragment", append),
        "prepend" => sync!("DOMDocumentFragment", prepend),
        _ => None,
    }
}

static NODE: ClassDef = ClassDef { methods: node_methods, ..ClassDef::new("DOMNode") };

static PARENT_NODE: ClassDef = ClassDef { is_interface: true, ..ClassDef::new("DOMParentNode") };

static CHILD_NODE: ClassDef = ClassDef { is_interface: true, ..ClassDef::new("DOMChildNode") };

static ELEMENT: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    interfaces: &["DOMParentNode", "DOMChildNode"],
    methods: element_methods,
    ..ClassDef::new("DOMElement")
};

static CHARACTER_DATA: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    interfaces: &["DOMChildNode"],
    methods: character_methods,
    ..ClassDef::new("DOMCharacterData")
};

static TEXT: ClassDef = ClassDef { parent: Some("DOMCharacterData"), methods: text_methods, ..ClassDef::new("DOMText") };

static CDATA: ClassDef = ClassDef {
    parent: Some("DOMText"),
    methods: |name| match name {
        "__construct" => sync!("DOMCdataSection", construct_cdata),
        _ => None,
    },
    ..ClassDef::new("DOMCdataSection")
};

static COMMENT: ClassDef = ClassDef {
    parent: Some("DOMCharacterData"),
    methods: |name| match name {
        "__construct" => sync!("DOMComment", construct_comment),
        _ => None,
    },
    ..ClassDef::new("DOMComment")
};

static ATTR: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    methods: |name| match name {
        "__construct" => sync!("DOMAttr", construct_attr),
        "isid" => sync!("DOMAttr", is_id),
        _ => None,
    },
    ..ClassDef::new("DOMAttr")
};

fn is_id(this: &Value, _: &[Value]) -> Result<Value> {
    let (doc, id) = this_node(this)?;
    let tree = lock(&doc);
    let node = tree.node(id);
    Ok(Value::Bool(if tree.html { node.name == "id" } else { node.prefix.as_deref() == Some("xml") && node.name == "id" }))
}

static DOCTYPE: ClassDef = ClassDef { parent: Some("DOMNode"), ..ClassDef::new("DOMDocumentType") };

static PI: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    methods: |name| match name {
        "__construct" => sync!("DOMProcessingInstruction", construct_pi),
        _ => None,
    },
    ..ClassDef::new("DOMProcessingInstruction")
};

static FRAGMENT: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    interfaces: &["DOMParentNode"],
    methods: fragment_methods,
    ..ClassDef::new("DOMDocumentFragment")
};

static ENTITY_REFERENCE: ClassDef = ClassDef { parent: Some("DOMNode"), ..ClassDef::new("DOMEntityReference") };

pub fn register() {
    for def in [&NODE, &PARENT_NODE, &CHILD_NODE, &ELEMENT, &CHARACTER_DATA, &TEXT, &CDATA, &COMMENT, &ATTR, &DOCTYPE, &PI, &FRAGMENT, &ENTITY_REFERENCE] {
        insert_class(def);
    }
}
