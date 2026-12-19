use std::collections::BTreeMap;

use super::php::{self, Classes, camel, is_this, studly};
use crate::native::ast::{Body, Class, Expr, Stmt};
use crate::native::lower::Gap;
use crate::native::schema::{ModelInfo, Schema};
use crate::native::ty::Ty;
use crate::naming::{ident, rust_string, snake};
use crate::probe::Probe;

type Lowered<T> = Result<T, Gap>;

#[derive(Clone)]
struct Meta {
    key: String,
    relation: String,
    item_key: String,
    item_value: String,
}

#[derive(Clone)]
struct Shape {
    fqcn: String,
    model: String,
    leaf: String,
    asynchronous: bool,
    relationships: Vec<(String, Rel)>,
    meta: Option<Meta>,
}

#[derive(Clone)]
enum Rel {
    Resource(String),
    Broken(String),
    Closure,
}

enum Child {
    Ignored,
    Forward,
    Broken(String),
    Loaded { field: String, many: bool, nullable: bool, node: Option<Box<Node>>, shape: String },
}

struct Node {
    name: String,
    shape: String,
    children: Vec<(String, Child)>,
    fallible: bool,
    forwards: bool,
    asynchronous: bool,
}

pub struct Resources<'a> {
    schema: &'a Schema,
    classes: &'a Classes,
    probe: &'a Probe,
    shapes: BTreeMap<String, Shape>,
    leaves: BTreeMap<String, String>,
    nodes: BTreeMap<String, String>,
    pub notes: Vec<String>,
    pub php_lines: BTreeMap<String, usize>,
    fallible: std::collections::BTreeSet<String>,
    asynchronous: std::collections::BTreeSet<String>,
    forwarded: Vec<String>,
    signatures: &'a BTreeMap<(String, String), (crate::native::lower::Signature, Option<String>)>,
}

pub struct Tree {
    pub includes: Option<String>,
    pub leaf: String,
    pub forwarded: Vec<String>,
}

impl<'a> Resources<'a> {
    pub fn new(
        schema: &'a Schema,
        classes: &'a Classes,
        probe: &'a Probe,
        signatures: &'a BTreeMap<(String, String), (crate::native::lower::Signature, Option<String>)>,
    ) -> Self {
        Resources {
            schema,
            classes,
            probe,
            shapes: BTreeMap::new(),
            leaves: BTreeMap::new(),
            nodes: BTreeMap::new(),
            notes: Vec::new(),
            php_lines: BTreeMap::new(),
            fallible: std::collections::BTreeSet::new(),
            asynchronous: std::collections::BTreeSet::new(),
            forwarded: Vec::new(),
            signatures,
        }
    }

    pub fn code(&self) -> String {
        let mut body = String::new();
        for item in self.nodes.values().chain(self.leaves.values()) {
            body.push('\n');
            body.push_str(item);
        }
        let models: std::collections::BTreeSet<&str> = self.shapes.values().map(|s| s.model.as_str()).collect();
        let support: Vec<&str> = [("Attribute as _", ".attribute()"), ("DateOf", "DateOf"), ("Fields", "Fields"), ("Flag", "Flag("), ("Number", "Number"), ("Rendered", "Rendered"), ("Resource", "Resource<"), ("Scaled", "Scaled"), ("has", "has("), ("keyed", "keyed("), ("nested", "nested(")]
            .into_iter()
            .filter(|(_, needle)| body.contains(needle))
            .map(|(name, _)| name)
            .collect();
        let prelude = if body.contains(".load(") { "use laravel::prelude::*;\n\n" } else { "" };
        format!(
            "{prelude}use crate::http::json_api::{{{}}};\nuse crate::models::{{{}}};\n{body}",
            support.join(", "),
            models.into_iter().collect::<Vec<_>>().join(", ")
        )
    }

    pub fn fallible(&self, name: &str) -> bool {
        self.fallible.contains(name)
    }

    pub fn asynchronous(&self, name: &str) -> bool {
        self.asynchronous.contains(name)
    }

    fn model_info(&self, model: &str) -> Lowered<&'a ModelInfo> {
        self.schema
            .model(model)
            .filter(|m| m.is_model)
            .ok_or_else(|| Gap::Unbound(format!("model {model}")))
    }

    fn shape(&mut self, fqcn: &str, model: &str) -> Lowered<String> {
        if let Some(existing) = self.shapes.get(fqcn) {
            if existing.model != model {
                return Err(Gap::Unsupported(format!("{} renders both {} and {model}", php::short(fqcn), existing.model)));
            }
            return Ok(fqcn.to_owned());
        }
        let class = self.classes.load(fqcn).ok_or_else(|| Gap::Unbound(fqcn.to_owned()))?;
        if class.extends.as_deref().map(|e| php::resolve(&class, e)).as_deref() != Some("TiMacDonald\\JsonApi\\JsonApiResource") {
            return Err(Gap::Unbound(format!("{} does not extend JsonApiResource directly", class.name)));
        }
        for method in &class.methods {
            let trivial = matches!(method.body.as_slice(), [Stmt::Return(Some(Expr::Array(items)))] if items.is_empty());
            match method.name.as_str() {
                "toRelationships" | "toMeta" => {}
                _ if trivial => {}
                other => return Err(Gap::Unbound(format!("{}::{other}", class.name))),
            }
        }
        for (prop, _, _) in &class.props {
            if !matches!(prop.as_str(), "attributes" | "relationships") {
                return Err(Gap::Unbound(format!("{}::${prop}", class.name)));
            }
        }
        let info = self.model_info(model)?;
        let attributes = self
            .classes
            .property(fqcn, "attributes")
            .map(|e| php::strings(&e).ok_or_else(|| Gap::Unsupported(format!("{}::$attributes is not a list of names", class.name))))
            .transpose()?
            .unwrap_or_default();
        let kind = camel(&self.table(model)?);
        let leaf = snake(class.name.strip_suffix("Resource").unwrap_or(&class.name));
        let mut lines = vec![
            String::new(),
            format!("    let mut resource = Resource::new({}, &model.{}, fields);", rust_string(&kind), self.key_field(info)?),
            "    resource".to_owned(),
        ];
        for name in &attributes {
            let value = self.attribute(model, info, &class, "model", name)?;
            lines.push(format!("        .attr({}, {value})", rust_string(name)));
        }
        if let Some(last) = lines.last_mut() {
            last.push(';');
        }
        let asynchronous = lines.iter().any(|l| l.contains(".await"));
        lines[0] = if asynchronous {
            format!("pub async fn {leaf}<'f>(model: &{model}, fields: &'f Fields) -> laravel::Result<Resource<'f>> {{")
        } else {
            format!("pub fn {leaf}<'f>(model: &{model}, fields: &'f Fields) -> Resource<'f> {{")
        };
        lines.push(if asynchronous { "    Ok(resource)".to_owned() } else { "    resource".to_owned() });
        lines.push("}\n".to_owned());
        if asynchronous {
            self.asynchronous.insert(leaf.clone());
        }
        let mut relationships = Vec::new();
        if let Some(e) = self.classes.property(fqcn, "relationships") {
            let Expr::Array(items) = e else {
                return Err(Gap::Unsupported(format!("{}::$relationships is not an array", class.name)));
            };
            for (key, value) in items {
                let (name, target) = match (key, value) {
                    (Some(Expr::Str(name)), Expr::ClassConst(target, c)) if c == "class" => (name.clone(), php::resolve(&class, &target)),
                    (None, Expr::Str(name)) => (name.clone(), self.guess(&name)?),
                    _ => return Err(Gap::Unsupported(format!("{}::$relationships entry", class.name))),
                };
                relationships.push((name, Rel::Resource(target)));
            }
        }
        if let Some(method) = class.methods.iter().find(|m| m.name == "toRelationships") {
            let [Stmt::Return(Some(Expr::Array(items)))] = method.body.as_slice() else {
                return Err(Gap::Unsupported(format!("{}::toRelationships is not an array literal", class.name)));
            };
            for (key, value) in items {
                let Some(Expr::Str(name)) = key else {
                    return Err(Gap::Unsupported(format!("{}::toRelationships key", class.name)));
                };
                let rel = match value {
                    Expr::Closure(_) => Rel::Closure,
                    _ => Rel::Broken(format!(
                        "{}::toRelationships()['{name}'] is not callable, so JsonApiResource throws a TypeError when it is included",
                        class.name
                    )),
                };
                relationships.retain(|(n, _)| n != name);
                relationships.push((name.clone(), rel));
            }
        }
        let meta = match class.methods.iter().find(|m| m.name == "toMeta") {
            None => None,
            Some(method) => Some(meta_shape(&method.body).ok_or_else(|| Gap::Unsupported(format!("{}::toMeta shape", class.name)))?),
        };
        let php_lines = self.classes.lines(fqcn);
        self.php_lines.insert(fqcn.to_owned(), php_lines);
        self.leaves.insert(leaf.clone(), lines.join("\n"));
        self.shapes.insert(
            fqcn.to_owned(),
            Shape { fqcn: fqcn.to_owned(), model: model.to_owned(), leaf, asynchronous, relationships, meta },
        );
        Ok(fqcn.to_owned())
    }

    fn guess(&self, relation: &str) -> Lowered<String> {
        Err(Gap::Unsupported(format!("relationship {relation} without a resource class")))
    }

    fn table(&self, model: &str) -> Lowered<String> {
        self.probe
            .models
            .iter()
            .find(|m| m.short == model)
            .map(|m| m.table.clone())
            .ok_or_else(|| Gap::Unbound(format!("model {model}")))
    }

    fn key_field(&self, info: &ModelInfo) -> Lowered<String> {
        info.field(&info.key).map(|(f, _)| f).ok_or_else(|| Gap::Unbound(format!("{} key", info.name)))
    }

    fn cast(&self, model: &str, column: &str) -> Option<String> {
        let probe = self.probe.models.iter().find(|m| m.short == model)?;
        if let Some(cast) = probe.casts.get(column) {
            return Some(cast.clone());
        }
        (probe.timestamps && (column == "created_at" || column == "updated_at")).then(|| "datetime".to_owned())
    }

    fn attribute(&self, model: &str, info: &ModelInfo, class: &Class, var: &str, name: &str) -> Lowered<String> {
        let model_class = self.classes.load(&format!("App\\Models\\{model}"));
        let accessor = format!("get{}Attribute", studly(name));
        let attribute = camel(name);
        if model_class.as_ref().is_some_and(|c| {
            c.methods.iter().any(|m| m.name == accessor || (m.name == attribute && m.returns.as_deref().is_some_and(|r| r.ends_with("Attribute"))))
        }) {
            let found = self.signatures.iter().find(|((m, _), (_, attr))| m == model && attr.as_deref() == Some(name));
            let Some((_, (sig, _))) = found else {
                return Err(Gap::Unbound(format!("{}::$attributes '{name}' reads the untranslated {model} accessor", class.name)));
            };
            if sig.ambient_request || sig.ambient_session || !sig.params.is_empty() || sig.receiver != crate::native::lower::Receiver::Ref {
                return Err(Gap::Unsupported(format!("{}::$attributes '{name}' reads an accessor that needs the request", class.name)));
            }
            let call = format!("{var}.{}({})", sig.name, if sig.ambient { "None" } else { "" });
            let call = if sig.is_async { format!("{call}.await") } else { call };
            let call = if sig.fallible { format!("{call}?") } else { call };
            return match sig.ret.base() {
                Ty::Str | Ty::Int(_) | Ty::Bool | Ty::Float => Ok(format!("&{call}")),
                other => Err(Gap::Untyped(format!("{}::$attributes '{name}' accessor returns {other}", class.name))),
            };
        }
        let Some((field, ty)) = info.field(name) else {
            if info.relation(name).is_some() || info.is_raw_relation(name) {
                return Err(Gap::Unsupported(format!("{}::$attributes '{name}' reads the {model} relation", class.name)));
            }
            return Ok("serde_json::Value::Null".into());
        };
        let cast = self.cast(model, name);
        let optional = matches!(ty, Ty::Opt(_));
        let base = ty.base().clone();
        let place = format!("{var}.{field}");
        let wrap = |wrapper: &str| {
            if optional { format!("{place}.as_ref().map({wrapper})") } else { format!("{wrapper}(&{place})") }
        };
        let fits: Result<String, String> = match (&base, cast.as_deref()) {
            (Ty::Timestamp, Some("datetime" | "immutable_datetime" | "timestamp")) => Ok(format!("&{place}")),
            (Ty::Date, Some("date" | "immutable_date")) => Ok(format!("&{place}")),
            (Ty::Timestamp, Some("date" | "immutable_date")) => Ok(wrap("DateOf")),
            (Ty::Timestamp | Ty::Date, other) => Err(format!("{} cast {other:?}", base)),
            (Ty::Bool, Some("bool" | "boolean")) => Ok(format!("&{place}")),
            (Ty::Bool, None) if self.probe.stored(model, name).native_bool => Ok(format!("&{place}")),
            (Ty::Bool, None) => Ok(if optional { format!("{place}.map(Flag)") } else { format!("Flag({place})") }),
            (Ty::Decimal, None) => Ok(match self.probe.stored(model, name).scale {
                Some(places) if optional => format!("{place}.as_ref().map(|value| Scaled(value, {places}))"),
                Some(places) => format!("Scaled(&{place}, {places})"),
                None => wrap("Number"),
            }),
            (Ty::Decimal, Some(cast)) if cast.starts_with("decimal:") => {
                match cast["decimal:".len()..].parse::<i64>() {
                    Ok(places) if optional => Ok(format!("{place}.as_ref().map(|value| Scaled(value, {places}))")),
                    Ok(places) => Ok(format!("Scaled(&{place}, {places})")),
                    Err(_) => Err(format!("decimal cast {cast}")),
                }
            }
            (Ty::Int(_), None | Some("int" | "integer")) => Ok(format!("&{place}")),
            (Ty::Float, None | Some("float" | "double" | "real")) => Ok(format!("&{place}")),
            (Ty::Str, None | Some("string")) => Ok(format!("&{place}")),
            (Ty::Json, Some("array" | "json")) => Ok(format!("&{place}")),
            (Ty::Uuid, None) => Ok(format!("&{place}")),
            (Ty::Other(text), None) if text.starts_with("MorphType<") => Ok(format!("&{place}")),
            (other, cast) => Err(format!("{other} with cast {cast:?}")),
        };
        fits.map_err(|why| Gap::Untyped(format!("{}::$attributes '{name}': no JSON binding for {why}", class.name)))
    }

    pub fn tree(&mut self, prefix: &str, fqcn: &str, model: &str, includes: Option<&[String]>) -> Lowered<Tree> {
        let shape = self.shape(fqcn, model)?;
        let leaf = self.shapes[&shape].leaf.clone();
        let Some(includes) = includes else {
            return Ok(Tree { includes: None, leaf, forwarded: Vec::new() });
        };
        let paths: Vec<Vec<String>> = includes.iter().map(|i| i.split('.').map(str::to_owned).collect()).collect();
        self.forwarded.clear();
        let node = self.node(&format!("{prefix}Includes"), &shape, &paths, "")?;
        let name = node.name.clone();
        self.emit(&node)?;
        Ok(Tree { includes: Some(name), leaf, forwarded: std::mem::take(&mut self.forwarded) })
    }

    fn node(&mut self, name: &str, shape: &str, paths: &[Vec<String>], at: &str) -> Lowered<Node> {
        let model = self.shapes[shape].model.clone();
        let info = self.model_info(&model)?;
        let mut order: Vec<String> = Vec::new();
        for path in paths {
            if let Some(head) = path.first()
                && !order.contains(head)
            {
                order.push(head.clone());
            }
        }
        let mut children = Vec::new();
        let mut fallible = false;
        let mut forwards = false;
        for child in order {
            let sub: Vec<Vec<String>> = paths
                .iter()
                .filter(|p| p.first() == Some(&child) && p.len() > 1)
                .map(|p| p[1..].to_vec())
                .collect();
            let relationship = self.shapes[shape].relationships.iter().find(|(n, _)| *n == child).map(|(_, r)| r.clone());
            let class_name = php::short(shape).to_owned();
            let kind = match relationship {
                None => {
                    let exists = self
                        .probe
                        .models
                        .iter()
                        .find(|m| m.short == model)
                        .is_some_and(|m| m.relations.iter().any(|r| r.name == camel(&child)));
                    if exists {
                        self.notes.push(format!("{class_name} has no '{child}' relationship, so including it only eager-loads it in PHP"));
                        Child::Ignored
                    } else {
                        fallible = true;
                        Child::Broken(format!("{model} has no {} relation, so eager-loading '{child}' throws", camel(&child)))
                    }
                }
                Some(Rel::Broken(why)) => {
                    fallible = true;
                    Child::Broken(why)
                }
                Some(Rel::Closure) => {
                    forwards = true;
                    self.forwarded.push(format!("{at}{child}: {class_name}::toRelationships closure is not translated"));
                    Child::Forward
                }
                Some(Rel::Resource(target)) => {
                    if info.field(&child).is_some() {
                        fallible = true;
                        Child::Broken(format!(
                            "'{child}' is also a {model} column, so {class_name} reads the column instead of the relation and fails to identify it"
                        ))
                    } else {
                        match self.loaded(name, &model, &child, &target, &sub, at) {
                            Ok(child) => {
                                if let Child::Loaded { node: Some(node), .. } = &child {
                                    fallible |= node.fallible;
                                    forwards |= node.forwards;
                                }
                                child
                            }
                            Err(gap) => {
                                forwards = true;
                                self.forwarded.push(format!("{at}{child}: {}", gap.detail()));
                                Child::Forward
                            }
                        }
                    }
                }
            };
            children.push((child, kind));
        }
        let asynchronous = self.shapes[shape].asynchronous
            || children.iter().any(|(_, c)| match c {
                Child::Loaded { node: Some(n), .. } => n.asynchronous,
                Child::Loaded { shape, .. } => self.shapes[shape].asynchronous,
                _ => false,
            });
        let fallible = fallible || asynchronous;
        Ok(Node { name: name.to_owned(), shape: shape.to_owned(), children, fallible, forwards, asynchronous })
    }

    fn loaded(&mut self, name: &str, model: &str, child: &str, target: &str, sub: &[Vec<String>], at: &str) -> Lowered<Child> {
        let info = self.model_info(model)?;
        if camel(child) != child {
            return Err(Gap::Unsupported(format!("include '{child}' loads {} but the resource reads '{child}'", camel(child))));
        }
        let rel = info.relation(child).ok_or_else(|| {
            Gap::Unbound(format!(
                "{model}::{child}: {}",
                info.raw_relations.get(child).cloned().unwrap_or_else(|| "not a translated relation".into())
            ))
        })?;
        let (many, nullable) = match rel.kind.as_str() {
            "HasMany" | "MorphMany" | "BelongsToMany" | "HasManyThrough" => (true, false),
            "BelongsTo" => (false, rel.nullable),
            "HasOne" | "MorphOne" => (false, true),
            other => return Err(Gap::Unsupported(format!("{other} relation {model}::{child} in an include"))),
        };
        let target = self.shape(target, &rel.related)?;
        let node = if sub.is_empty() {
            None
        } else {
            let inner = format!("{}{}Includes", name.trim_end_matches("Includes"), studly(child));
            Some(Box::new(self.node(&inner, &target, sub, &format!("{at}{child}."))?))
        };
        Ok(Child::Loaded { field: rel.field.clone(), many, nullable, node, shape: target })
    }

    fn emit(&mut self, node: &Node) -> Lowered<()> {
        for (_, child) in &node.children {
            if let Child::Loaded { node: Some(inner), .. } = child {
                self.emit(inner)?;
            }
        }
        let shape = self.shapes[&node.shape].clone();
        let model = shape.model.clone();
        let mut fields = Vec::new();
        let mut parse = Vec::new();
        let mut load = Vec::new();
        for (name, child) in &node.children {
            let field = ident(name);
            match child {
                Child::Ignored => {}
                Child::Broken(_) | Child::Forward => {
                    fields.push(format!("    pub {field}: bool,"));
                    parse.push(format!("            {field}: has(paths, {}),", rust_string(name)));
                }
                Child::Loaded { field: rel, many, nullable, node: inner, .. } => {
                    match inner {
                        Some(inner) => {
                            fields.push(format!("    pub {field}: Option<{}>,", inner.name));
                            parse.push(format!(
                                "            {field}: nested(paths, {}).map(|paths| {}::parse(&paths)),",
                                rust_string(name),
                                inner.name
                            ));
                            let (read, write) = if *many {
                                (format!("m.{rel}.iter()"), format!("model.{rel}.iter_mut()"))
                            } else if *nullable {
                                (format!("(*m.{rel}).iter()"), format!("(*model.{rel}).iter_mut()"))
                            } else {
                                (format!("std::iter::once(&*m.{rel})"), format!("std::iter::once(&mut *model.{rel})"))
                            };
                            load.push(format!(
                                "        if let Some(next) = &self.{field} {{\n            models.load({model}::{rel}).await?;\n            let mut related: Vec<_> = models.iter().flat_map(|m| {read}.cloned()).collect();\n            next.load(&mut related).await?;\n            let mut related = related.into_iter();\n            for model in models.iter_mut() {{\n                for slot in {write} {{\n                    if let Some(loaded) = related.next() {{\n                        *slot = loaded;\n                    }}\n                }}\n            }}\n        }}"
                            ));
                        }
                        None => {
                            fields.push(format!("    pub {field}: bool,"));
                            parse.push(format!("            {field}: has(paths, {}),", rust_string(name)));
                            load.push(format!("        if self.{field} {{ models.load({model}::{rel}).await?; }}"));
                        }
                    }
                }
            }
        }
        let mut render = Vec::new();
        for (name, child) in &node.children {
            if let Child::Broken(why) = child {
                render.push(format!(
                    "        if self.{} {{\n            return Err(laravel::Error::msg({}));\n        }}",
                    ident(name),
                    rust_string(why)
                ));
            }
        }
        let wrap = |fallible: bool, code: String| if fallible { format!("{code}?") } else { code };
        for (name, _) in &shape.relationships {
            let Some((_, Child::Loaded { field: rel, many, nullable, node: inner, shape: target })) =
                node.children.iter().find(|(n, _)| n == name)
            else {
                continue;
            };
            let field = ident(name);
            let leaf = self.shapes[target].leaf.clone();
            let leaf_async = self.shapes[target].asynchronous;
            let (guard, item) = match inner {
                Some(inner) if inner.asynchronous => (format!("if let Some(next) = &self.{field}"), (true, "next.render(m, fields).await?".to_owned())),
                Some(inner) => (format!("if let Some(next) = &self.{field}"), (inner.fallible, "next.render(m, fields)".to_owned())),
                None if leaf_async => (format!("if self.{field}"), (true, format!("{leaf}(m, fields).await?.render()"))),
                None => (format!("if self.{field}"), (false, format!("{leaf}(m, fields).render()"))),
            };
            let awaits = item.1.contains(".await");
            let method = if *many { "many" } else { "one" };
            if awaits {
                let value = if *many {
                    format!("let mut items = Vec::new();\n            for m in model.{rel}.iter() {{\n                items.push({});\n            }}", item.1)
                } else if *nullable {
                    format!("let items = match model.{rel}.as_ref() {{\n                Some(m) => Some({}),\n                None => None,\n            }};", item.1)
                } else {
                    format!("let m = &*model.{rel};\n            let items = Some({});", item.1)
                };
                render.push(format!("        {guard} {{\n            {value}\n            resource.{method}({}, items);\n        }}", rust_string(name)));
                continue;
            }
            let value = if *many {
                let iter = format!("model.{rel}.iter().map(|m| {})", item.1);
                if item.0 { format!("{iter}.collect::<laravel::Result<Vec<_>>>()?") } else { iter }
            } else if *nullable {
                let opt = format!("model.{rel}.as_ref().map(|m| {})", item.1);
                if item.0 { format!("{opt}.transpose()?") } else { opt }
            } else {
                let one = format!("{{ let m = &*model.{rel}; {} }}", item.1);
                format!("Some({})", wrap(item.0, one))
            };
            render.push(format!("        {guard} {{ resource.{method}({}, {value}); }}", rust_string(name)));
        }
        if let Some(meta) = &shape.meta {
            let loaded = node.children.iter().find(|(n, _)| *n == meta.relation);
            if let Some((_, Child::Loaded { field: rel, node: inner, shape: target, many: true, .. })) = loaded {
                let target_model = self.shapes[target].model.clone();
                let info = self.model_info(&target_model)?;
                let class = self.classes.load(target).unwrap_or_default();
                let (key, key_ty) = info
                    .field(&meta.item_key)
                    .ok_or_else(|| Gap::Unbound(format!("{target_model}::${}", meta.item_key)))?;
                if key_ty != Ty::Str {
                    return Err(Gap::Untyped(format!("toMeta keys by {key_ty}")));
                }
                let value = self.attribute(&target_model, info, &class, "m", &meta.item_value)?;
                let flag = if inner.is_some() { format!("self.{}.is_some()", ident(&meta.relation)) } else { format!("self.{}", ident(&meta.relation)) };
                render.push(format!(
                    "        if {flag} {{\n            resource.meta({}, keyed(model.{rel}.iter().map(|m| (m.{key}.clone(), ({value}).attribute()))));\n        }}",
                    rust_string(&meta.key)
                ));
            } else if loaded.is_some() {
                return Err(Gap::Unsupported(format!("{}::toMeta reads '{}' without loading it", php::short(&shape.fqcn), meta.relation)));
            }
        }
        let mut forwards = Vec::new();
        for (name, child) in &node.children {
            match child {
                Child::Forward => forwards.push(format!("self.{}", ident(name))),
                Child::Loaded { node: Some(inner), .. } if inner.forwards => {
                    forwards.push(format!("self.{}.as_ref().is_some_and({}::forwards)", ident(name), inner.name))
                }
                _ => {}
            }
        }
        let forwards = if forwards.is_empty() {
            String::new()
        } else {
            format!("\n    pub fn forwards(&self) -> bool {{\n        {}\n    }}\n", forwards.join(" || "))
        };
        let ret = if node.fallible { "laravel::Result<Rendered>" } else { "Rendered" };
        let done = if node.fallible { "Ok(resource.render())" } else { "resource.render()" };
        let (render_kw, leaf_call) = if shape.asynchronous { ("pub async fn render", format!("{}(model, fields).await?", shape.leaf)) } else if node.asynchronous { ("pub async fn render", format!("{}(model, fields)", shape.leaf)) } else { ("pub fn render", format!("{}(model, fields)", shape.leaf)) };
        let name = &node.name;
        let code = format!(
            "pub struct {name} {{\n{}\n}}\n\nimpl {name} {{\n    pub fn parse(paths: &[String]) -> Self {{\n        {name} {{\n{}\n        }}\n    }}\n{forwards}\n    pub async fn load(&self, models: &mut [{model}]) -> laravel::Result<()> {{\n{}\n        Ok(())\n    }}\n\n    {render_kw}(&self, model: &{model}, fields: &Fields) -> {ret} {{\n        let mut resource = {leaf_call};\n{}\n        {done}\n    }}\n}}\n",
            fields.join("\n"),
            parse.join("\n"),
            load.join("\n"),
            render.join("\n"),
        );
        let code = if load.is_empty() { code.replace("load(&self, models:", "load(&self, _models:") } else { code };
        let code = code.replace("{\n\n}", "{}").replace("    {\n\n        }", "    {}").replace("{\n\n        Ok(())", "{\n        Ok(())");
        if node.fallible {
            self.fallible.insert(name.clone());
        }
        if node.asynchronous {
            self.asynchronous.insert(name.clone());
        }
        self.nodes.insert(name.clone(), code);
        Ok(())
    }
}

fn meta_shape(body: &[Stmt]) -> Option<Meta> {
    let [Stmt::Expr(Expr::Assign(var, empty)), Stmt::If(arms, None), Stmt::Return(Some(Expr::Var(ret)))] = body else {
        return None;
    };
    let (Expr::Var(var), Expr::Array(items)) = (&**var, &**empty) else { return None };
    if !items.is_empty() || ret != var || arms.len() != 1 {
        return None;
    }
    let (condition, then) = &arms[0];
    let Expr::Method(recv, loaded, args) = condition else { return None };
    let (Expr::Prop(this, resource, _), "relationLoaded", [arg]) = (&**recv, loaded.as_str(), args.as_slice()) else {
        return None;
    };
    let Expr::Str(relation) = &arg.value else { return None };
    if !is_this(this) || resource != "resource" {
        return None;
    }
    let [Stmt::Expr(Expr::Assign(target, value))] = then.as_slice() else { return None };
    let Expr::Index(base, Some(key)) = &**target else { return None };
    let (Expr::Var(base), Expr::Str(key)) = (&**base, &**key) else { return None };
    if base != var {
        return None;
    }
    let Expr::Method(list, method, args) = &**value else { return None };
    if method != "mapWithKeys" {
        return None;
    }
    let Expr::Prop(owner, rel, _) = &**list else { return None };
    if rel != relation || !matches!(&**owner, Expr::Prop(this, r, _) if is_this(this) && r == "resource") {
        return None;
    }
    let [arg] = args.as_slice() else { return None };
    let Expr::Closure(closure) = &arg.value else { return None };
    let [param] = closure.params.as_slice() else { return None };
    let ret = match &closure.body {
        Body::Block(stmts) => match stmts.as_slice() {
            [Stmt::Return(Some(e))] => e.clone(),
            _ => return None,
        },
        Body::Expr(e) => (**e).clone(),
    };
    let Expr::Array(pairs) = ret else { return None };
    let [(Some(Expr::Prop(k, item_key, _)), Expr::Prop(v, item_value, _))] = pairs.as_slice() else { return None };
    let is_param = |e: &Expr| matches!(e, Expr::Var(n) if *n == param.name);
    if !is_param(k) || !is_param(v) {
        return None;
    }
    Some(Meta { key: key.clone(), relation: relation.clone(), item_key: item_key.clone(), item_value: item_value.clone() })
}
