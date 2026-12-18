use super::node::{adopt, elements_by_tag, node_arg, sync, valid_name};
use super::tree::{Kind, Node, Tree, lock};
use super::{Doc, attach, dom_error, handle, new_doc, public, report, this_node, wrap, wrap_opt};
use crate::class::{ClassDef, MethodInfo, insert_class};
use crate::{Error, Result, Value, arg};

fn opt_str(value: &Option<String>) -> Value {
    value.as_ref().map_or(Value::Null, |s| Value::from(s.as_str()))
}

pub fn doc_prop(tree: &Tree, name: &str) -> Option<Value> {
    Some(match name {
        "encoding" | "xmlEncoding" | "actualEncoding" | "inputEncoding" => opt_str(&tree.encoding),
        "version" | "xmlVersion" => {
            if tree.html && tree.version.is_none() {
                Value::Null
            } else {
                Value::from(tree.version.as_deref().unwrap_or("1.0"))
            }
        }
        "standalone" | "xmlStandalone" => Value::Bool(tree.standalone || tree.html),
        "formatOutput" => Value::Bool(tree.format_output),
        "preserveWhiteSpace" => Value::Bool(tree.preserve_white_space),
        "validateOnParse" | "resolveExternals" | "recover" | "substituteEntities" => Value::Bool(false),
        "strictErrorChecking" => Value::Bool(true),
        "documentURI" | "config" => Value::Null,
        "implementation" => super::instance("DOMImplementation").unwrap_or(Value::Null),
        _ => return None,
    })
}

pub fn set_doc_prop(tree: &mut Tree, name: &str, value: &Value) -> bool {
    match name {
        "encoding" | "xmlEncoding" => tree.encoding = Some(value.to_php_string()).filter(|s| !s.is_empty()),
        "version" | "xmlVersion" => tree.version = Some(value.to_php_string()),
        "standalone" | "xmlStandalone" => tree.standalone = value.truthy(),
        "formatOutput" => tree.format_output = value.truthy(),
        "preserveWhiteSpace" => tree.preserve_white_space = value.truthy(),
        "validateOnParse" | "resolveExternals" | "recover" | "substituteEntities" | "strictErrorChecking" | "documentURI" => {}
        _ => return false,
    }
    true
}

fn graft(target: &mut Tree, source: Tree) {
    let offset = target.nodes.len();
    let remap = |id: usize| if id == 0 { 0 } else { id - 1 + offset };
    for child in std::mem::take(&mut target.nodes[0].children) {
        target.nodes[child].parent = None;
    }
    for node in source.nodes.iter().skip(1) {
        target.nodes.push(Node {
            parent: node.parent.map(remap),
            owner: node.owner.map(remap),
            children: node.children.iter().map(|c| remap(*c)).collect(),
            attrs: node.attrs.iter().map(|a| remap(*a)).collect(),
            ..node.clone()
        });
    }
    target.nodes[0].children = source.nodes[0].children.iter().map(|c| remap(*c)).collect();
    target.html = source.html;
    target.encoding = source.encoding;
    target.version = source.version;
    target.standalone = source.standalone;
}

fn construct(this: &Value, args: &[Value]) -> Result<Value> {
    let mut tree = Tree::new(false);
    tree.version = Some(if args.is_empty() { "1.0".into() } else { arg(args, 0).to_php_string() });
    tree.encoding = Some(arg(args, 1).to_php_string()).filter(|e| !e.is_empty());
    attach(this, &new_doc(tree), 0);
    Ok(Value::Null)
}

fn source(args: &[Value], method: &str) -> Result<Vec<u8>> {
    let source = arg(args, 0).to_php_string();
    if source.is_empty() {
        return Err(Error::of("ValueError", format!("{method}(): Argument #1 ($source) must not be empty")));
    }
    Ok(crate::bytes::to_bytes(&source).into_owned())
}

fn load_html_bytes(this: &Value, bytes: &[u8], options: i64, method: &str) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let (text, declared) = super::html::decode(bytes);
    let mut parsed = Tree::new(true);
    let errors = super::html::parse(&mut parsed, &text, options);
    parsed.encoding = declared;
    parsed.version = None;
    graft(&mut lock(&doc), parsed);
    report(method, errors, options)?;
    Ok(Value::Bool(true))
}

fn load_html(this: &Value, args: &[Value]) -> Result<Value> {
    let bytes = source(args, "DOMDocument::loadHTML")?;
    load_html_bytes(this, &bytes, arg(args, 1).to_int(), "DOMDocument::loadHTML")
}

fn read_file(args: &[Value], method: &str) -> Result<Vec<u8>> {
    let path = arg(args, 0).to_php_string();
    if path.is_empty() {
        return Err(Error::of("ValueError", format!("{method}(): Argument #1 ($filename) must not be empty")));
    }
    std::fs::read(&path).map_err(|_| super::warning(format!("{method}(): I/O warning : failed to load external entity \"{path}\"")))
}

fn load_html_file(this: &Value, args: &[Value]) -> Result<Value> {
    let bytes = read_file(args, "DOMDocument::loadHTMLFile")?;
    load_html_bytes(this, &bytes, arg(args, 1).to_int(), "DOMDocument::loadHTMLFile")
}

fn load_xml_bytes(this: &Value, bytes: &[u8], options: i64, method: &str) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let keep_blanks = lock(&doc).preserve_white_space && options & 256 == 0;
    let text = super::xml::decode(bytes);
    let parsed = super::xml::parse(&text, keep_blanks);
    if !parsed.ok {
        report(method, parsed.errors, options)?;
        return Ok(Value::Bool(false));
    }
    let mut tree = parsed.tree;
    if options & 16384 != 0 {
        for node in tree.nodes.iter_mut() {
            if node.kind() == Kind::CData {
                node.kind = Some(Kind::Text);
                node.name = "#text".into();
            }
        }
    }
    graft(&mut lock(&doc), tree);
    report(method, parsed.errors, options)?;
    Ok(Value::Bool(true))
}

fn load_xml(this: &Value, args: &[Value]) -> Result<Value> {
    let bytes = source(args, "DOMDocument::loadXML")?;
    load_xml_bytes(this, &bytes, arg(args, 1).to_int(), "DOMDocument::loadXML")
}

fn load(this: &Value, args: &[Value]) -> Result<Value> {
    let bytes = read_file(args, "DOMDocument::load")?;
    load_xml_bytes(this, &bytes, arg(args, 1).to_int(), "DOMDocument::load")
}

fn node_in_doc(doc: &Doc, value: &Value, method: &str) -> Result<Option<usize>> {
    match value {
        Value::Null => Ok(None),
        other => {
            let (node_doc, id) = node_arg(other, method, 1, "node")?;
            if !std::sync::Arc::ptr_eq(&node_doc, doc) {
                return Err(dom_error(4));
            }
            Ok(Some(id))
        }
    }
}

fn save_html(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let node = node_in_doc(&doc, &arg(args, 0), "DOMDocument::saveHTML")?;
    let tree = lock(&doc);
    Ok(Value::from(match node {
        None => super::serialize::html_document(&tree),
        Some(id) => {
            let mut out = String::new();
            super::serialize::html_node(&tree, id, tree.format_output, &mut out);
            out
        }
    }))
}

fn save_xml(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let node = node_in_doc(&doc, &arg(args, 0), "DOMDocument::saveXML")?;
    let options = arg(args, 1).to_int();
    let tree = lock(&doc);
    let mut writer = super::serialize::XmlWriter {
        tree: &tree,
        escape: node.is_none() && tree.encoding.is_none(),
        format: tree.format_output,
        no_empty: options & 4 != 0,
        out: String::new(),
    };
    writer.node(node.unwrap_or(0), 0, tree.format_output);
    Ok(Value::from(writer.out))
}

fn save(this: &Value, args: &[Value]) -> Result<Value> {
    let path = arg(args, 0).to_php_string();
    let xml = save_xml(this, &[])?.to_php_string();
    let bytes = crate::bytes::to_bytes(&xml).into_owned();
    std::fs::write(&path, &bytes).map_err(|e| super::warning(format!("DOMDocument::save({path}): {e}")))?;
    Ok(Value::Int(bytes.len() as i64))
}

fn save_html_file(this: &Value, args: &[Value]) -> Result<Value> {
    let path = arg(args, 0).to_php_string();
    let html = save_html(this, &[])?.to_php_string();
    let bytes = crate::bytes::to_bytes(&html).into_owned();
    std::fs::write(&path, &bytes).map_err(|e| super::warning(format!("DOMDocument::saveHTMLFile({path}): {e}")))?;
    Ok(Value::Int(bytes.len() as i64))
}

fn create(this: &Value, kind: Kind, name: &str, value: &str) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let id = lock(&doc).add(kind, name, value);
    Ok(wrap(&doc, id))
}

pub fn parse_content(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let end = tail.find(';')?;
        let name = &tail[..end];
        let decoded = if let Some(num) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
            u32::from_str_radix(num, 16).ok().and_then(char::from_u32)?
        } else if let Some(num) = name.strip_prefix('#') {
            num.parse::<u32>().ok().and_then(char::from_u32)?
        } else {
            match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => return None,
            }
        };
        out.push(decoded);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn create_element(this: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let (doc, _) = this_node(this)?;
    let id = {
        let mut tree = lock(&doc);
        let id = tree.element(&name);
        let value = arg(args, 1).to_php_string();
        if !value.is_empty()
            && let Some(content) = parse_content(&value)
            && !content.is_empty()
        {
            let text = tree.text(&content);
            tree.append(id, text);
        }
        id
    };
    content_error("DOMDocument::createElement", &arg(args, 1).to_php_string())?;
    Ok(wrap(&doc, id))
}

pub fn content_error(method: &str, value: &str) -> Result<()> {
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        let tail = &rest[at + 1..];
        match tail.find(';') {
            Some(end) => rest = &tail[end + 1..],
            None => {
                let shown: String = tail.chars().take(15).collect();
                let error = super::ParseError { level: 2, code: 1302, column: 0, message: format!("unterminated entity reference {shown:>15}\n"), line: -1 };
                return report_plain(method, error);
            }
        }
    }
    Ok(())
}

fn report_plain(method: &str, error: super::ParseError) -> Result<()> {
    match report(method, vec![error.clone()], 0) {
        Err(_) => Err(super::warning(format!("{method}(): {}", error.message.trim_end_matches('\n')))),
        Ok(()) => Ok(()),
    }
}

fn create_element_ns(this: &Value, args: &[Value]) -> Result<Value> {
    let uri = arg(args, 0).to_php_string();
    let name = arg(args, 1).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let (doc, _) = this_node(this)?;
    let id = {
        let mut tree = lock(&doc);
        let id = tree.element(&name);
        if let Some((prefix, local)) = name.split_once(':') {
            tree.nodes[id].prefix = Some(prefix.to_owned());
            tree.nodes[id].name = local.to_owned();
        }
        let prefix = tree.node(id).prefix.clone();
        if !uri.is_empty() {
            tree.nodes[id].ns = Some(uri.clone());
            tree.nodes[id].ns_decls.push((prefix, uri));
        }
        let value = arg(args, 2).to_php_string();
        if !value.is_empty() {
            let text = tree.text(&value);
            tree.append(id, text);
        }
        id
    };
    Ok(wrap(&doc, id))
}

fn create_text_node(this: &Value, args: &[Value]) -> Result<Value> {
    create(this, Kind::Text, "#text", &arg(args, 0).to_php_string())
}

fn create_comment(this: &Value, args: &[Value]) -> Result<Value> {
    create(this, Kind::Comment, "#comment", &arg(args, 0).to_php_string())
}

fn create_cdata(this: &Value, args: &[Value]) -> Result<Value> {
    create(this, Kind::CData, "#cdata-section", &arg(args, 0).to_php_string())
}

fn create_fragment(this: &Value, _: &[Value]) -> Result<Value> {
    create(this, Kind::Fragment, "#document-fragment", "")
}

fn create_attribute(this: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    create(this, Kind::Attr, &name, "")
}

fn create_pi(this: &Value, args: &[Value]) -> Result<Value> {
    let target = arg(args, 0).to_php_string();
    if !valid_name(&target) {
        return Err(dom_error(5));
    }
    create(this, Kind::Pi, &target, &arg(args, 1).to_php_string())
}

fn element_by_id(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let found = lock(&doc).element_by_id(&arg(args, 0).to_php_string());
    Ok(wrap_opt(&doc, found))
}

fn import_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let (source_doc, id) = node_arg(&arg(args, 0), "DOMDocument::importNode", 1, "node")?;
    let deep = args.get(1).is_some_and(Value::truthy);
    let new_id = if std::sync::Arc::ptr_eq(&source_doc, &doc) {
        lock(&doc).clone_node(id, deep)
    } else {
        let source = lock(&source_doc);
        let mut tree = lock(&doc);
        tree.import_from(&source, id, deep)
    };
    Ok(wrap(&doc, new_id))
}

fn adopt_node(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    let value = arg(args, 0);
    let (source_doc, id) = node_arg(&value, "DOMDocument::adoptNode", 1, "node")?;
    if std::sync::Arc::ptr_eq(&source_doc, &doc) {
        lock(&doc).detach(id);
        return Ok(value);
    }
    let new_id = {
        let mut source = lock(&source_doc);
        source.detach(id);
        let mut tree = lock(&doc);
        tree.import_from(&source, id, true)
    };
    attach(&value, &doc, new_id);
    Ok(value)
}

fn doc_append(this: &Value, args: &[Value]) -> Result<Value> {
    let (doc, _) = this_node(this)?;
    for value in args {
        let id = if handle(value).is_some() { adopt(&doc, value)? } else { lock(&doc).text(&value.to_php_string()) };
        lock(&doc).append(0, id);
    }
    Ok(Value::Null)
}

fn noop_true(_: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

fn noop_false(_: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(false))
}

fn noop_null(_: &Value, _: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

fn document_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => sync!("DOMDocument", construct),
        "loadhtml" => sync!("DOMDocument", load_html),
        "loadhtmlfile" => sync!("DOMDocument", load_html_file),
        "loadxml" => sync!("DOMDocument", load_xml),
        "load" => sync!("DOMDocument", load),
        "savehtml" => sync!("DOMDocument", save_html),
        "savehtmlfile" => sync!("DOMDocument", save_html_file),
        "savexml" => sync!("DOMDocument", save_xml),
        "save" => sync!("DOMDocument", save),
        "createelement" => sync!("DOMDocument", create_element),
        "createelementns" => sync!("DOMDocument", create_element_ns),
        "createtextnode" => sync!("DOMDocument", create_text_node),
        "createcomment" => sync!("DOMDocument", create_comment),
        "createcdatasection" => sync!("DOMDocument", create_cdata),
        "createdocumentfragment" => sync!("DOMDocument", create_fragment),
        "createattribute" => sync!("DOMDocument", create_attribute),
        "createprocessinginstruction" => sync!("DOMDocument", create_pi),
        "getelementsbytagname" => sync!("DOMDocument", elements_by_tag),
        "getelementsbytagnamens" => sync!("DOMDocument", super::node::elements_by_tag_ns),
        "getelementbyid" => sync!("DOMDocument", element_by_id),
        "importnode" => sync!("DOMDocument", import_node),
        "adoptnode" => sync!("DOMDocument", adopt_node),
        "append" => sync!("DOMDocument", doc_append),
        "normalizedocument" => sync!("DOMDocument", noop_null),
        "validate" | "registernodeclass" => sync!("DOMDocument", noop_true),
        _ => None,
    }
}

fn create_document_type(_: &Value, args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if !valid_name(&name) {
        return Err(dom_error(5));
    }
    let mut tree = Tree::new(false);
    tree.orphan = true;
    let id = tree.add(Kind::Doctype, &name, "");
    tree.nodes[id].public_id = Some(arg(args, 1).to_php_string()).filter(|s| !s.is_empty());
    tree.nodes[id].system_id = Some(arg(args, 2).to_php_string()).filter(|s| !s.is_empty());
    Ok(wrap(&new_doc(tree), id))
}

fn create_document(_: &Value, args: &[Value]) -> Result<Value> {
    let document = crate::class::block_on(crate::class::instantiate("DOMDocument", Vec::new()))?;
    let (doc, _) = this_node(&document)?;
    let doctype = arg(args, 2);
    if !doctype.is_null() {
        let id = adopt(&doc, &doctype)?;
        lock(&doc).append(0, id);
    }
    let name = arg(args, 1).to_php_string();
    if !name.is_empty() {
        let element = create_element_ns(&document, &[arg(args, 0), Value::from(name)])?;
        let (_, id) = this_node(&element)?;
        lock(&doc).append(0, id);
    }
    Ok(document)
}

fn implementation_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "createdocumenttype" => sync!("DOMImplementation", create_document_type),
        "createdocument" => sync!("DOMImplementation", create_document),
        "hasfeature" => sync!("DOMImplementation", noop_false),
        _ => None,
    }
}

static IMPLEMENTATION: ClassDef = ClassDef { methods: implementation_methods, ..ClassDef::new("DOMImplementation") };

static DOCUMENT: ClassDef = ClassDef {
    parent: Some("DOMNode"),
    interfaces: &["DOMParentNode"],
    methods: document_methods,
    ..ClassDef::new("DOMDocument")
};

pub fn register() {
    insert_class(&DOCUMENT);
    insert_class(&IMPLEMENTATION);
}
