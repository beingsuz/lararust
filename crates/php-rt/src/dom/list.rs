use std::collections::HashMap;

use super::node::sync;
use super::tree::{Kind, lock};
use super::{Doc, DomState, handle, instance, public, this_node, warning, wrap};
use crate::class::{ClassDef, MethodInfo, insert_class, put, raw_prop};
use crate::{Array, Error, Generator, ObjectRef, Result, Value, arg};

pub enum Spec {
    Children(usize),
    Tag(usize, String),
    Static(Vec<usize>),
}

fn holder(class: &str, doc: &Doc) -> Result<Value> {
    let object = instance(class)?;
    put(&object, "__dom", Value::Object(ObjectRef::new(DomState(doc.clone()))));
    Ok(object)
}

pub fn node_list(doc: &Doc, spec: Spec) -> Result<Value> {
    let object = holder("DOMNodeList", doc)?;
    match spec {
        Spec::Children(id) => {
            put(&object, "__kind", Value::from("children"));
            put(&object, "__id", Value::Int(id as i64));
        }
        Spec::Tag(id, name) => {
            put(&object, "__kind", Value::from("tag"));
            put(&object, "__id", Value::Int(id as i64));
            put(&object, "__name", Value::from(name));
        }
        Spec::Static(items) => {
            put(&object, "__kind", Value::from("static"));
            put(&object, "__items", Value::from(items.into_iter().map(|i| Value::Int(i as i64)).collect::<Vec<_>>()));
        }
    }
    Ok(object)
}

pub fn attr_map(doc: &Doc, id: usize) -> Result<Value> {
    let object = holder("DOMNamedNodeMap", doc)?;
    put(&object, "__id", Value::Int(id as i64));
    Ok(object)
}

fn items(this: &Value) -> Option<(Doc, Vec<usize>)> {
    let (doc, id) = handle(this)?;
    let kind = raw_prop(this, "__kind").map(|v| v.to_php_string());
    let tree = lock(&doc);
    let list = match kind.as_deref() {
        Some("children") => tree.node(id).children.clone(),
        Some("tag") => {
            let name = raw_prop(this, "__name").map(|v| v.to_php_string()).unwrap_or_default();
            tree.elements_by_tag(id, &name)
        }
        Some("static") => raw_prop(this, "__items").map(|v| v.to_array().values().map(|i| i.to_int() as usize).collect()).unwrap_or_default(),
        _ => tree.node(id).attrs.clone(),
    };
    drop(tree);
    Some((doc, list))
}

fn length(this: &Value) -> i64 {
    items(this).map_or(0, |(_, l)| l.len() as i64)
}

fn item(this: &Value, args: &[Value]) -> Result<Value> {
    let index = arg(args, 0).to_int();
    let Some((doc, list)) = items(this) else { return Ok(Value::Null) };
    Ok(usize::try_from(index).ok().and_then(|i| list.get(i).copied()).map_or(Value::Null, |id| wrap(&doc, id)))
}

fn count(this: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Int(length(this)))
}

fn list_get(this: &Value, args: &[Value]) -> Result<Value> {
    Ok(match arg(args, 0).to_php_string().as_str() {
        "length" => Value::Int(length(this)),
        name => raw_prop(this, name).unwrap_or(Value::Null),
    })
}

fn list_isset(this: &Value, args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(arg(args, 0).to_php_string() == "length" || raw_prop(this, &arg(args, 0).to_php_string()).is_some()))
}

fn named_item(this: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    let Some((doc, list)) = items(this) else { return Ok(Value::Null) };
    let found = {
        let tree = lock(&doc);
        list.into_iter().find(|a| tree.node(*a).qualified() == name)
    };
    Ok(found.map_or(Value::Null, |id| wrap(&doc, id)))
}

fn named_item_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let ns = Some(arg(args, 0).to_php_string()).filter(|s| !s.is_empty());
    let local = arg(args, 1).to_php_string();
    let Some((doc, list)) = items(this) else { return Ok(Value::Null) };
    let found = {
        let tree = lock(&doc);
        list.into_iter().find(|a| {
            let n = tree.node(*a);
            n.name == local && n.prefix.as_deref().and_then(|p| tree.lookup_ns(*a, Some(p))) == ns
        })
    };
    Ok(found.map_or(Value::Null, |id| wrap(&doc, id)))
}

fn list_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__get" => sync!("DOMNodeList", list_get),
        "__isset" => sync!("DOMNodeList", list_isset),
        "item" => sync!("DOMNodeList", item),
        "count" => sync!("DOMNodeList", count),
        "getiterator" => public("DOMNodeList", |ctx, _| Box::pin(async move {
            let entries: Vec<Value> = match items(&ctx.this) {
                Some((doc, list)) => list.into_iter().map(|id| wrap(&doc, id)).collect(),
                None => Vec::new(),
            };
            Ok(Generator::create(move |yielder| async move {
                for (i, value) in entries.into_iter().enumerate() {
                    let _ = yielder.yield_value(Some(Value::Int(i as i64)), value).await;
                }
                Ok(Value::Null)
            }))
        })),
        _ => None,
    }
}

fn map_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__get" => sync!("DOMNamedNodeMap", list_get),
        "__isset" => sync!("DOMNamedNodeMap", list_isset),
        "item" => sync!("DOMNamedNodeMap", item),
        "count" => sync!("DOMNamedNodeMap", count),
        "getnameditem" => sync!("DOMNamedNodeMap", named_item),
        "getnameditemns" => sync!("DOMNamedNodeMap", named_item_ns),
        "getiterator" => public("DOMNamedNodeMap", |ctx, _| Box::pin(async move {
            let entries: Vec<(String, Value)> = match items(&ctx.this) {
                Some((doc, list)) => {
                    let names: Vec<String> = {
                        let tree = lock(&doc);
                        list.iter().map(|a| tree.node(*a).qualified()).collect()
                    };
                    names.into_iter().zip(list).map(|(n, id)| (n, wrap(&doc, id))).collect()
                }
                None => Vec::new(),
            };
            Ok(Generator::create(move |yielder| async move {
                for (name, value) in entries {
                    let _ = yielder.yield_value(Some(Value::from(name)), value).await;
                }
                Ok(Value::Null)
            }))
        })),
        _ => None,
    }
}

fn xpath_construct(this: &Value, args: &[Value]) -> Result<Value> {
    let target = arg(args, 0);
    let Some((doc, _)) = handle(&target).filter(|_| target.object().is_some_and(|o| o.instance_of("DOMDocument"))) else {
        let given = target.object().map_or_else(|| target.type_name().to_owned(), |o| o.class().to_owned());
        return Err(Error::type_error(format!("DOMXPath::__construct(): Argument #1 ($document) must be of type DOMDocument, {given} given")));
    };
    put(this, "__dom", Value::Object(ObjectRef::new(DomState(doc))));
    put(this, "__document", target);
    put(this, "__ns", Value::from(Array::new()));
    Ok(Value::Null)
}

fn register_namespace(this: &Value, args: &[Value]) -> Result<Value> {
    let mut map = raw_prop(this, "__ns").map(|v| (*v.to_array()).clone()).unwrap_or_default();
    map.insert(arg(args, 0), Value::from(arg(args, 1).to_php_string()));
    put(this, "__ns", Value::from(map));
    Ok(Value::Bool(true))
}

fn run_xpath(this: &Value, args: &[Value], method: &str, query: bool) -> Result<Value> {
    let (doc, _) = handle(this).ok_or_else(|| Error::of("Error", "Invalid DOMXPath"))?;
    let expression = arg(args, 0).to_php_string();
    let context = match arg(args, 1) {
        Value::Null => None,
        other => {
            let (context_doc, id) = this_node(&other)?;
            if !std::sync::Arc::ptr_eq(&context_doc, &doc) {
                return Err(super::dom_error(4));
            }
            Some(id)
        }
    };
    let namespaces: HashMap<String, String> = raw_prop(this, "__ns")
        .map(|v| v.to_array().iter().map(|(k, v)| (k.to_string(), v.to_php_string())).collect())
        .unwrap_or_default();
    let compiled = match super::xpath::compile(&expression) {
        Ok(compiled) => compiled,
        Err(_) => return Err(warning(format!("DOMXPath::{method}(): Invalid expression"))),
    };
    let result = {
        let tree = lock(&doc);
        let node = context.unwrap_or(0);
        let ctx = super::xpath::Context::new(&tree, node, namespaces);
        compiled.evaluate(&ctx)
    };
    let result = match result {
        Ok(result) => result,
        Err(err) => return Err(warning(format!("DOMXPath::{method}(): {}", err.0))),
    };
    Ok(match result {
        super::xpath::Value::Nodes(nodes) => {
            let nodes: Vec<usize> = {
                let tree = lock(&doc);
                nodes.into_iter().filter(|n| tree.kind(*n) != Kind::Document || *n == 0).collect()
            };
            node_list(&doc, Spec::Static(nodes))?
        }
        _ if query => node_list(&doc, Spec::Static(Vec::new()))?,
        super::xpath::Value::Bool(b) => Value::Bool(b),
        super::xpath::Value::Num(n) => Value::Float(n),
        super::xpath::Value::Str(s) => Value::from(s),
    })
}

fn xpath_query(this: &Value, args: &[Value]) -> Result<Value> {
    run_xpath(this, args, "query", true)
}

fn xpath_evaluate(this: &Value, args: &[Value]) -> Result<Value> {
    run_xpath(this, args, "evaluate", false)
}

fn xpath_get(this: &Value, args: &[Value]) -> Result<Value> {
    Ok(match arg(args, 0).to_php_string().as_str() {
        "document" => raw_prop(this, "__document").unwrap_or(Value::Null),
        "registerNodeNamespaces" => Value::Bool(true),
        name => raw_prop(this, name).unwrap_or(Value::Null),
    })
}

fn noop(_: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

fn xpath_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => sync!("DOMXPath", xpath_construct),
        "__get" => sync!("DOMXPath", xpath_get),
        "query" => sync!("DOMXPath", xpath_query),
        "evaluate" => sync!("DOMXPath", xpath_evaluate),
        "registernamespace" => sync!("DOMXPath", register_namespace),
        "registerphpfunctions" | "registerphpfunctionns" => sync!("DOMXPath", noop),
        _ => None,
    }
}

static NODE_LIST: ClassDef = ClassDef { interfaces: &["IteratorAggregate", "Countable"], methods: list_methods, ..ClassDef::new("DOMNodeList") };

static NAMED_NODE_MAP: ClassDef = ClassDef { interfaces: &["IteratorAggregate", "Countable"], methods: map_methods, ..ClassDef::new("DOMNamedNodeMap") };

static XPATH: ClassDef = ClassDef { methods: xpath_methods, ..ClassDef::new("DOMXPath") };

pub fn register() {
    insert_class(&NODE_LIST);
    insert_class(&NAMED_NODE_MAP);
    insert_class(&XPATH);
}
