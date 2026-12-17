use std::collections::BTreeMap;
use std::sync::RwLock;

use php_rt::{BoxFuture, Result, Value};

pub type Constructor = fn(Vec<Value>) -> BoxFuture<'static, Result<Value>>;

#[derive(Clone)]
pub struct ClassEntry {
    pub fqcn: &'static str,
    pub parent: Option<&'static str>,
    pub create: Constructor,
}

static CLASSES: RwLock<BTreeMap<String, ClassEntry>> = RwLock::new(BTreeMap::new());

const BUILTIN_PARENTS: &[(&str, &str)] = &[
    ("App\\Classes\\Extension\\Server", "App\\Classes\\Extension\\Extension"),
    ("App\\Classes\\Extension\\Gateway", "App\\Classes\\Extension\\Extension"),
];

pub fn register(entry: ClassEntry) {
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
