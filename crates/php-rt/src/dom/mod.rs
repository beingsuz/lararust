mod document;
mod entities;
mod html;
mod html_data;
mod list;
mod node;
mod serialize;
mod tree;
mod xml;
mod xpath;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use crate::class::{ClassDef, MethodInfo, Visibility, bare, block_on, insert_class, put, raw_prop};
use crate::{Array, Error, Object, ObjectRef, Result, Value, arg};

pub use tree::{Doc, Kind, Tree, lock};

#[derive(Clone)]
pub struct ParseError {
    pub level: i64,
    pub code: i64,
    pub column: i64,
    pub message: String,
    pub line: i64,
}

thread_local! {
    static INTERNAL: Cell<bool> = const { Cell::new(false) };
    static ERRORS: RefCell<Vec<ParseError>> = const { RefCell::new(Vec::new()) };
    static LAST: RefCell<Option<ParseError>> = const { RefCell::new(None) };
}

pub struct DomState(pub Doc);

impl Object for DomState {
    fn class(&self) -> &str {
        "__DomState"
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn clone_object(&self) -> Option<Value> {
        Some(Value::Object(ObjectRef::new(DomState(self.0.clone()))))
    }
}

pub fn handle(this: &Value) -> Option<(Doc, usize)> {
    let Some(Value::Object(o)) = raw_prop(this, "__dom") else { return None };
    let state = o.0.as_any()?.downcast_ref::<DomState>()?;
    let id = raw_prop(this, "__id").map_or(0, |v| v.to_int().max(0) as usize);
    Some((state.0.clone(), id))
}

pub fn attach(value: &Value, doc: &Doc, id: usize) {
    put(value, "__dom", Value::Object(ObjectRef::new(DomState(doc.clone()))));
    put(value, "__id", Value::Int(id as i64));
    if let Value::Object(o) = value {
        lock(doc).wrappers.insert(id, Arc::downgrade(&o.0));
    }
}

pub fn new_doc(tree: Tree) -> Doc {
    Arc::new(Mutex::new(tree))
}

pub fn this_node(this: &Value) -> Result<(Doc, usize)> {
    if let Some(found) = handle(this) {
        return Ok(found);
    }
    if let Value::Object(o) = this
        && o.instance_of("DOMDocument")
    {
        let doc = new_doc(Tree::new(false));
        attach(this, &doc, 0);
        return Ok((doc, 0));
    }
    let class = this.object().map(|o| o.class().to_owned()).unwrap_or_default();
    Err(Error::of("Error", format!("Couldn't fetch {class}")))
}

fn class_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Element => "DOMElement",
        Kind::Attr => "DOMAttr",
        Kind::Text => "DOMText",
        Kind::CData => "DOMCdataSection",
        Kind::Comment => "DOMComment",
        Kind::Pi => "DOMProcessingInstruction",
        Kind::Document => "DOMDocument",
        Kind::Doctype => "DOMDocumentType",
        Kind::Fragment => "DOMDocumentFragment",
    }
}

pub fn instance(class: &str) -> Result<Value> {
    let def = crate::class::class(class).ok_or_else(|| Error::of("Error", format!("Class \"{class}\" not found")))?;
    block_on(bare(def))
}

pub fn wrap(doc: &Doc, id: usize) -> Value {
    let (existing, kind) = {
        let tree = lock(doc);
        (tree.wrappers.get(&id).and_then(std::sync::Weak::upgrade), tree.kind(id))
    };
    if let Some(object) = existing {
        return Value::Object(ObjectRef(object));
    }
    match instance(class_for(kind)) {
        Ok(value) => {
            attach(&value, doc, id);
            value
        }
        Err(_) => Value::Null,
    }
}

pub fn wrap_opt(doc: &Doc, id: Option<usize>) -> Value {
    id.map_or(Value::Null, |id| wrap(doc, id))
}

pub fn dom_error(code: i64) -> Error {
    let message = match code {
        1 => "Index Size Error",
        3 => "Hierarchy Request Error",
        4 => "Wrong Document Error",
        5 => "Invalid Character Error",
        7 => "No Modification Allowed Error",
        8 => "Not Found Error",
        9 => "Not Supported Error",
        14 => "Namespace Error",
        _ => "Invalid State Error",
    };
    match block_on(crate::class::instantiate("DOMException", vec![Value::from(message), Value::Int(code)])) {
        Ok(object) => Error::from_value(&object),
        Err(err) => err,
    }
}

pub fn warning(message: String) -> Error {
    let args = vec![Value::from(message.as_str()), Value::Int(0), Value::Int(2)];
    match block_on(crate::class::instantiate("ErrorException", args)) {
        Ok(object) => Error::from_value(&object),
        Err(_) => Error::of("ErrorException", message),
    }
}

pub fn report(function: &str, errors: Vec<ParseError>, options: i64) -> Result<()> {
    let errors: Vec<ParseError> = errors
        .into_iter()
        .filter(|e| !(options & 32 != 0 && e.level >= 2) && !(options & 64 != 0 && e.level == 1))
        .collect();
    let Some(last) = errors.last().cloned() else { return Ok(()) };
    LAST.with(|l| *l.borrow_mut() = Some(last));
    if INTERNAL.with(Cell::get) {
        ERRORS.with(|store| store.borrow_mut().extend(errors));
        return Ok(());
    }
    let first = &errors[0];
    Err(warning(format!("{function}(): {} in Entity, line: {}", first.message.trim_end_matches('\n'), first.line)))
}

fn error_object(error: &ParseError) -> Value {
    let Ok(object) = instance("LibXMLError") else { return Value::Null };
    put(&object, "level", Value::Int(error.level));
    put(&object, "code", Value::Int(error.code));
    put(&object, "column", Value::Int(error.column));
    put(&object, "message", Value::from(error.message.as_str()));
    put(&object, "file", Value::from(""));
    put(&object, "line", Value::Int(error.line));
    object
}

pub fn libxml_use_internal_errors(args: &[Value]) -> Result<Value> {
    let previous = INTERNAL.with(Cell::get);
    if !args.is_empty() && !arg(args, 0).is_null() {
        let enable = arg(args, 0).truthy();
        INTERNAL.with(|i| i.set(enable));
        if !enable {
            ERRORS.with(|store| store.borrow_mut().clear());
        }
    }
    Ok(Value::Bool(previous))
}

pub fn libxml_get_errors(_: &[Value]) -> Result<Value> {
    let mut out = Array::new();
    ERRORS.with(|store| {
        for error in store.borrow().iter() {
            out.push(error_object(error));
        }
    });
    Ok(Value::from(out))
}

pub fn libxml_clear_errors(_: &[Value]) -> Result<Value> {
    ERRORS.with(|store| store.borrow_mut().clear());
    LAST.with(|l| *l.borrow_mut() = None);
    Ok(Value::Null)
}

pub fn libxml_get_last_error(_: &[Value]) -> Result<Value> {
    Ok(LAST.with(|l| l.borrow().as_ref().map_or(Value::Bool(false), error_object)))
}

pub fn libxml_disable_entity_loader(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn libxml_set_streams_context(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

pub fn constant(name: &str) -> Option<i64> {
    Some(match name {
        "XML_ELEMENT_NODE" => 1,
        "XML_ATTRIBUTE_NODE" => 2,
        "XML_TEXT_NODE" => 3,
        "XML_CDATA_SECTION_NODE" => 4,
        "XML_ENTITY_REF_NODE" => 5,
        "XML_ENTITY_NODE" => 6,
        "XML_PI_NODE" => 7,
        "XML_COMMENT_NODE" => 8,
        "XML_DOCUMENT_NODE" => 9,
        "XML_DOCUMENT_TYPE_NODE" => 10,
        "XML_DOCUMENT_FRAG_NODE" => 11,
        "XML_NOTATION_NODE" => 12,
        "XML_HTML_DOCUMENT_NODE" => 13,
        "XML_DTD_NODE" => 14,
        "XML_ELEMENT_DECL_NODE" => 15,
        "XML_ATTRIBUTE_DECL_NODE" => 16,
        "XML_ENTITY_DECL_NODE" => 17,
        "XML_NAMESPACE_DECL_NODE" => 18,
        "XML_LOCAL_NAMESPACE" => 18,
        "XML_ATTRIBUTE_CDATA" => 1,
        "XML_ATTRIBUTE_ID" => 2,
        "XML_ATTRIBUTE_IDREF" => 3,
        "XML_ATTRIBUTE_IDREFS" => 4,
        "XML_ATTRIBUTE_ENTITY" => 5,
        "XML_ATTRIBUTE_NMTOKEN" => 7,
        "XML_ATTRIBUTE_NMTOKENS" => 8,
        "XML_ATTRIBUTE_ENUMERATION" => 9,
        "XML_ATTRIBUTE_NOTATION" => 10,
        "LIBXML_VERSION" => 20914,
        "LIBXML_NOENT" => 2,
        "LIBXML_DTDLOAD" => 4,
        "LIBXML_DTDATTR" => 8,
        "LIBXML_DTDVALID" => 16,
        "LIBXML_NOERROR" => 32,
        "LIBXML_NOWARNING" => 64,
        "LIBXML_PEDANTIC" => 128,
        "LIBXML_NOBLANKS" => 256,
        "LIBXML_XINCLUDE" => 1024,
        "LIBXML_NONET" => 2048,
        "LIBXML_NSCLEAN" => 8192,
        "LIBXML_NOCDATA" => 16384,
        "LIBXML_COMPACT" => 65536,
        "LIBXML_PARSEHUGE" => 524_288,
        "LIBXML_BIGLINES" => 4_194_304,
        "LIBXML_NOXMLDECL" => 2,
        "LIBXML_NOEMPTYTAG" => 4,
        "LIBXML_SCHEMA_CREATE" => 1,
        "LIBXML_HTML_NOIMPLIED" => 8192,
        "LIBXML_HTML_NODEFDTD" => 4,
        "LIBXML_ERR_NONE" => 0,
        "LIBXML_ERR_WARNING" => 1,
        "LIBXML_ERR_ERROR" => 2,
        "LIBXML_ERR_FATAL" => 3,
        "DOM_PHP_ERR" => 0,
        "DOM_INDEX_SIZE_ERR" => 1,
        "DOMSTRING_SIZE_ERR" => 2,
        "DOM_HIERARCHY_REQUEST_ERR" => 3,
        "DOM_WRONG_DOCUMENT_ERR" => 4,
        "DOM_INVALID_CHARACTER_ERR" => 5,
        "DOM_NO_DATA_ALLOWED_ERR" => 6,
        "DOM_NO_MODIFICATION_ALLOWED_ERR" => 7,
        "DOM_NOT_FOUND_ERR" => 8,
        "DOM_NOT_SUPPORTED_ERR" => 9,
        "DOM_INUSE_ATTRIBUTE_ERR" => 10,
        "DOM_INVALID_STATE_ERR" => 11,
        "DOM_SYNTAX_ERR" => 12,
        "DOM_INVALID_MODIFICATION_ERR" => 13,
        "DOM_NAMESPACE_ERR" => 14,
        "DOM_INVALID_ACCESS_ERR" => 15,
        "DOM_VALIDATION_ERR" => 16,
        _ => return None,
    })
}

pub fn public(class: &'static str, func: crate::class::MethodFn) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

static LIBXML_ERROR: ClassDef = ClassDef {
    property_names: &["level", "code", "column", "message", "file", "line"],
    ..ClassDef::new("LibXMLError")
};

static DOM_EXCEPTION: ClassDef = ClassDef { parent: Some("Exception"), is_final: true, ..ClassDef::new("DOMException") };

pub fn register() {
    insert_class(&LIBXML_ERROR);
    insert_class(&DOM_EXCEPTION);
    node::register();
    document::register();
    list::register();
}
