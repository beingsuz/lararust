use std::collections::{BTreeMap, HashMap};
use std::sync::RwLock;

use php_rt::{BoxFuture, Result, Value};

pub type Constructor = fn(Vec<Value>) -> BoxFuture<'static, Result<Value>>;
pub type Lookup = fn(String) -> BoxFuture<'static, Result<Option<Value>>>;
pub type StaticCall = fn(String, Vec<Value>) -> BoxFuture<'static, Result<Value>>;

fn no_lookup(_: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async { Ok(None) })
}

fn no_static_call(method: String, _: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move { Err(php_rt::Error::of("Error", format!("Call to undefined method {method}()"))) })
}

#[derive(Clone)]
pub struct ClassEntry {
    pub fqcn: &'static str,
    pub parent: Option<&'static str>,
    pub create: Constructor,
    pub statics: Lookup,
    pub constant: Lookup,
    pub static_call: StaticCall,
}

impl ClassEntry {
    pub fn new(fqcn: &'static str, parent: Option<&'static str>, create: Constructor) -> Self {
        Self { fqcn, parent, create, statics: no_lookup, constant: no_lookup, static_call: no_static_call }
    }
}

static CLASSES: RwLock<BTreeMap<String, ClassEntry>> = RwLock::new(BTreeMap::new());

const BUILTIN_PARENTS: &[(&str, &str)] = &[
    ("App\\Classes\\Extension\\Server", "App\\Classes\\Extension\\Extension"),
    ("App\\Classes\\Extension\\Gateway", "App\\Classes\\Extension\\Extension"),
];

pub fn register(entry: ClassEntry) {
    php_rt::set_resolver(resolve_callable);
    CLASSES.write().expect("classes").insert(entry.fqcn.to_ascii_lowercase(), entry);
}

pub fn lookup(class: &str) -> Option<ClassEntry> {
    CLASSES
        .read()
        .expect("classes")
        .get(&class.trim_start_matches('\\').to_ascii_lowercase())
        .cloned()
}

pub fn parent_of(class: &str) -> Option<String> {
    if let Some(entry) = lookup(class) {
        return entry.parent.map(str::to_owned);
    }
    BUILTIN_PARENTS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(class))
        .map(|(_, p)| (*p).to_owned())
}

pub fn is_subclass(class: &str, ancestor: &str) -> bool {
    let mut current = Some(class.trim_start_matches('\\').to_owned());
    let mut guard = 0;
    while let Some(c) = current {
        if c.eq_ignore_ascii_case(ancestor.trim_start_matches('\\')) {
            return true;
        }
        guard += 1;
        if guard > 32 {
            return false;
        }
        current = parent_of(&c);
    }
    false
}

pub async fn create(class: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let entry = lookup(class)?;
    Some((entry.create)(args).await)
}

pub fn ancestry(class: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = Some(class.trim_start_matches('\\').to_owned());
    while let Some(c) = current {
        if out.len() > 32 {
            break;
        }
        current = parent_of(&c);
        out.push(c);
    }
    out
}

static FUNCTIONS: RwLock<BTreeMap<String, Constructor>> = RwLock::new(BTreeMap::new());

fn resolve_callable(name: String, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        match name.split_once("::") {
            Some((class, method)) => crate::host::static_call(class, method, args).await,
            None => crate::host::function(&name, args).await,
        }
    })
}

pub type RefFunction = fn(Vec<Value>) -> BoxFuture<'static, Result<(Value, Vec<Value>)>>;

static REF_FUNCTIONS: std::sync::RwLock<Option<HashMap<String, (RefFunction, &'static [usize])>>> = std::sync::RwLock::new(None);

pub fn register_function_refs(name: &str, function: RefFunction, positions: &'static [usize]) {
    REF_FUNCTIONS
        .write()
        .expect("ref functions")
        .get_or_insert_with(HashMap::new)
        .insert(name.trim_start_matches('\\').to_ascii_lowercase(), (function, positions));
}

pub fn ref_function(name: &str) -> Option<(RefFunction, &'static [usize])> {
    let functions = REF_FUNCTIONS.read().expect("ref functions");
    let map = functions.as_ref()?;
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    map.get(&name).copied().or_else(|| map.get(name.rsplit('\\').next().unwrap_or(&name)).copied())
}

pub fn register_function(name: &str, function: Constructor) {
    php_rt::set_resolver(resolve_callable);
    php_rt::set_function_exists(|name| self::function(name).is_some());
    php_rt::set_function_list(|| FUNCTIONS.read().expect("functions").keys().cloned().collect());
    FUNCTIONS
        .write()
        .expect("functions")
        .insert(name.trim_start_matches('\\').to_ascii_lowercase(), function);
}

pub fn function(name: &str) -> Option<Constructor> {
    let functions = FUNCTIONS.read().expect("functions");
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    functions.get(&name).copied().or_else(|| {
        let short = name.rsplit('\\').next().unwrap_or(&name);
        functions.get(short).copied()
    })
}

static FILES: RwLock<BTreeMap<String, Constructor>> = RwLock::new(BTreeMap::new());

pub fn declarations_only(_: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async { Ok(Value::Int(1)) })
}

pub fn register_file(path: &str, run: Constructor) {
    FILES.write().expect("files").insert(path.trim_start_matches('/').to_owned(), run);
}

pub fn file(path: &str) -> Option<Constructor> {
    let files = FILES.read().expect("files");
    let root = php_rt::sapi::root();
    let wanted = path.replace('\\', "/");
    let wanted = normalize(wanted.strip_prefix(&format!("{root}/")).unwrap_or(&wanted));
    if let Some(run) = files.get(&wanted) {
        return Some(*run);
    }
    files
        .iter()
        .filter(|(relative, _)| wanted == **relative || wanted.ends_with(&format!("/{relative}")))
        .max_by_key(|(relative, _)| relative.len())
        .map(|(_, run)| *run)
}

fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}
