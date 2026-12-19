use std::collections::HashMap;
use std::sync::{Arc, RwLock, Weak};

use crate::object::{BoxFuture, same_class};
use crate::{Array, Error, Key, Object, ObjectRef, Result, Value};

#[derive(Clone)]
pub struct Ctx {
    pub this: Value,
    pub class: &'static str,
    pub static_class: Arc<str>,
}

impl Ctx {
    pub fn for_static(class: &'static str, static_class: &str) -> Self {
        Self { this: Value::Null, class, static_class: Arc::from(static_class) }
    }

    pub fn rebased(&self, class: &'static str) -> Self {
        Self { this: self.this.clone(), class, static_class: self.static_class.clone() }
    }
}

pub type MethodFn = fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<Value>>;
pub type RefMethodFn = fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<(Value, Vec<Value>)>>;
pub type Lookup = fn(String) -> BoxFuture<'static, Result<Option<Value>>>;
pub type InitProps = fn(Value) -> BoxFuture<'static, Result<()>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

#[derive(Clone, Copy)]
pub struct MethodInfo {
    pub func: MethodFn,
    pub is_static: bool,
    pub visibility: Visibility,
    pub class: &'static str,
}

#[derive(Clone, Copy)]
pub struct ParamMeta {
    pub name: &'static str,
    pub type_name: Option<&'static str>,
    pub by_ref: bool,
    pub variadic: bool,
    pub has_default: bool,
    pub promoted: bool,
}

pub type Defaults = fn(usize) -> BoxFuture<'static, Result<Value>>;

#[derive(Clone, Copy)]
pub struct MethodMeta {
    pub name: &'static str,
    pub params: &'static [ParamMeta],
    pub return_type: Option<&'static str>,
    pub defaults: Option<Defaults>,
    pub is_abstract: bool,
    pub flags: u32,
}

pub mod flags {
    pub const PUBLIC: u32 = 1;
    pub const PROTECTED: u32 = 2;
    pub const PRIVATE: u32 = 4;
    pub const STATIC: u32 = 16;
    pub const FINAL: u32 = 32;
    pub const ABSTRACT: u32 = 64;
    pub const READONLY: u32 = 128;
    pub const PROTECTED_SET: u32 = 2048;
    pub const PRIVATE_SET: u32 = 4096;
    pub const MODIFIERS: u32 = 0xffff;
    pub const HAS_DEFAULT: u32 = 1 << 16;
    pub const PROMOTED: u32 = 1 << 17;
    pub const FROM_TRAIT: u32 = 1 << 18;
}

#[derive(Clone, Copy)]
pub struct PropMeta {
    pub name: &'static str,
    pub flags: u32,
    pub type_name: Option<&'static str>,
}

impl PropMeta {
    pub const fn new(name: &'static str, flags: u32, type_name: Option<&'static str>) -> Self {
        Self { name, flags, type_name }
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn starts_uninitialized(&self) -> bool {
        self.type_name.is_some() && !self.has(flags::STATIC) && !self.has(flags::HAS_DEFAULT)
    }
}

pub type MemberAttributes = fn(String) -> BoxFuture<'static, Result<Value>>;

pub type Attributes = fn() -> BoxFuture<'static, Result<Value>>;

pub struct ClassDef {
    pub name: &'static str,
    pub parent: Option<&'static str>,
    pub interfaces: &'static [&'static str],
    pub traits: &'static [&'static str],
    pub is_abstract: bool,
    pub is_interface: bool,
    pub is_final: bool,
    pub methods: fn(&str) -> Option<MethodInfo>,
    pub method_meta: fn(&str) -> Option<MethodMeta>,
    pub method_names: &'static [&'static str],
    pub property_names: &'static [&'static str],
    pub property_visibility: &'static [(&'static str, Visibility)],
    pub constant_names: &'static [&'static str],
    pub constant_flags: &'static [(&'static str, u32)],
    pub properties: &'static [PropMeta],
    pub member_attributes: Option<MemberAttributes>,
    pub enum_backing: Option<&'static str>,
    pub attributes: Option<Attributes>,
    pub init_props: Option<InitProps>,
    pub constants: Lookup,
    pub statics: Lookup,
    pub ref_methods: Option<fn(&str) -> Option<RefMethodFn>>,
    pub is_trait: bool,
    pub file: &'static str,
    pub method_origins: &'static [(&'static str, &'static str, &'static str)],
}

fn no_meta(_: &str) -> Option<MethodMeta> {
    None
}

fn no_lookup(_: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async { Ok(None) })
}

fn no_methods(_: &str) -> Option<MethodInfo> {
    None
}

impl ClassDef {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            parent: None,
            interfaces: &[],
            traits: &[],
            is_abstract: false,
            is_interface: false,
            is_final: false,
            methods: no_methods,
            method_meta: no_meta,
            method_names: &[],
            property_names: &[],
            property_visibility: &[],
            constant_names: &[],
            constant_flags: &[],
            properties: &[],
            member_attributes: None,
            enum_backing: None,
            attributes: None,
            init_props: None,
            constants: no_lookup,
            statics: no_lookup,
            ref_methods: None,
            is_trait: false,
            file: "",
            method_origins: &[],
        }
    }
}

static CLASSES: RwLock<Option<HashMap<String, &'static ClassDef>>> = RwLock::new(None);

fn key(name: &str) -> String {
    lowercase(name.trim_start_matches('\\')).into_owned()
}

pub fn register_class(def: &'static ClassDef) {
    crate::builtin_classes::ensure();
    insert_class(def);
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

type AncestryCache = (u64, HashMap<String, Vec<&'static ClassDef>>);

thread_local! {
    static ANCESTRY: std::cell::RefCell<AncestryCache> = std::cell::RefCell::new((u64::MAX, HashMap::new()));
}

fn registry_changed() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn insert_class(def: &'static ClassDef) {
    CLASSES.write().expect("classes").get_or_insert_with(HashMap::new).insert(key(def.name), def);
    registry_changed();
}

pub fn alias_class(original: &str, alias: &str) -> bool {
    let Some(def) = class(original) else { return false };
    let mut classes = CLASSES.write().expect("classes");
    let map = classes.get_or_insert_with(HashMap::new);
    if map.contains_key(&key(alias)) {
        return false;
    }
    map.insert(key(alias), def);
    drop(classes);
    registry_changed();
    true
}

pub fn registered_classes() -> Vec<&'static ClassDef> {
    crate::builtin_classes::ensure();
    let mut seen = Vec::new();
    for def in CLASSES.read().expect("classes").iter().flat_map(|m| m.values()) {
        if !seen.iter().any(|known: &&'static ClassDef| std::ptr::eq(*known, *def)) {
            seen.push(*def);
        }
    }
    seen
}

pub fn all_classes() -> Vec<&'static ClassDef> {
    crate::builtin_classes::ensure();
    let mut seen = std::collections::HashSet::new();
    CLASSES
        .read()
        .expect("classes")
        .as_ref()
        .map(|m| m.values().copied().filter(|d| seen.insert(*d as *const ClassDef as usize)).collect())
        .unwrap_or_default()
}

pub fn lookup(name: &str) -> Option<&'static ClassDef> {
    crate::builtin_classes::ensure();
    CLASSES.read().expect("classes").as_ref().and_then(|m| m.get(&key(name)).copied())
}

pub fn class(name: &str) -> Option<&'static ClassDef> {
    lookup(name).or_else(|| if crate::builtins::runtime::autoload(name) { lookup(name) } else { None })
}

pub fn ancestry(name: &str) -> Vec<&'static ClassDef> {
    let generation = GENERATION.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(hit) = ANCESTRY.with(|cache| {
        let cache = cache.borrow();
        (cache.0 == generation).then(|| cache.1.get(name).cloned()).flatten()
    }) {
        return hit;
    }
    let computed = compute_ancestry(name);
    ANCESTRY.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != generation {
            *cache = (generation, HashMap::new());
        }
        cache.1.insert(name.to_owned(), computed.clone());
    });
    computed
}

fn compute_ancestry(name: &str) -> Vec<&'static ClassDef> {
    let mut out = Vec::new();
    let mut current = class(name);
    while let Some(def) = current {
        if out.len() > 64 {
            break;
        }
        out.push(def);
        current = def.parent.and_then(class);
    }
    out
}

fn lowercase(text: &str) -> std::borrow::Cow<'_, str> {
    if text.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(text.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

type MethodCache = (u64, HashMap<String, HashMap<String, Option<MethodInfo>>>);

thread_local! {
    static METHODS: std::cell::RefCell<MethodCache> = std::cell::RefCell::new((u64::MAX, HashMap::new()));
}

pub fn find_method(class_name: &str, method: &str) -> Option<MethodInfo> {
    let generation = GENERATION.load(std::sync::atomic::Ordering::Relaxed);
    let cached = METHODS.with(|cache| {
        let cache = cache.borrow();
        if cache.0 != generation {
            return None;
        }
        cache.1.get(class_name).and_then(|methods| methods.get(method).copied())
    });
    if let Some(found) = cached {
        return found;
    }
    let lower = lowercase(method);
    let found = ancestry(class_name).into_iter().find_map(|def| (def.methods)(&lower));
    METHODS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != generation {
            *cache = (generation, HashMap::new());
        }
        cache.1.entry(class_name.to_owned()).or_default().insert(method.to_owned(), found);
    });
    found
}

pub fn is_a(class_name: &str, ancestor: &str) -> bool {
    if same_class(class_name, ancestor) {
        return true;
    }
    if let Some(def) = class(ancestor)
        && !same_class(def.name, ancestor)
    {
        return is_a(class_name, def.name);
    }
    let mut pending: Vec<String> = vec![class_name.to_owned()];
    let mut seen = 0;
    while let Some(current) = pending.pop() {
        seen += 1;
        if seen > 256 {
            return false;
        }
        let Some(def) = class(&current) else { continue };
        if same_class(def.name, ancestor) {
            return true;
        }
        if let Some(parent) = def.parent {
            pending.push(parent.to_owned());
        }
        pending.extend(def.interfaces.iter().map(|i| (*i).to_owned()));
    }
    false
}

pub struct Instance {
    def: &'static ClassDef,
    me: Weak<Instance>,
    props: RwLock<Array>,
    uninit: std::sync::Mutex<Vec<&'static str>>,
}

thread_local! {
    static DESTRUCTED: std::cell::RefCell<std::collections::HashSet<usize>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

impl Drop for Instance {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let address = self as *const Instance as usize;
        match DESTRUCTED.try_with(|done| done.try_borrow_mut().map(|mut done| done.remove(&address))) {
            Ok(Ok(false)) => {}
            _ => return,
        }
        if METHODS.try_with(|_| ()).is_err() {
            return;
        }
        let def = self.def;
        let props = std::mem::take(&mut *self.props.write().expect("props"));
        let uninit = std::mem::take(&mut *self.uninit.lock().expect("uninit"));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || run_destructor(def, props, uninit)));
    }
}

fn run_destructor(def: &'static ClassDef, props: Array, uninit: Vec<&'static str>) {
    {
        let Some(magic) = find_method(def.name, "__destruct") else { return };
        let revived = Arc::new_cyclic(|me| Instance { def, me: me.clone(), props: RwLock::new(props), uninit: std::sync::Mutex::new(uninit) });
        if DESTRUCTED.try_with(|done| done.borrow_mut().insert(Arc::as_ptr(&revived) as usize)).is_err() {
            return;
        }
        let value = revived.value();
        drop(revived);
        let ctx = Ctx { this: value, class: magic.class, static_class: Arc::from(def.name) };
        let _ = block_on((magic.func)(ctx, vec![]));
    }
}

impl Instance {
    pub fn release_array(&self, name: &str) {
        let mut props = self.props.write().expect("props");
        if let Some(slot) = props.get_key_mut(&Key::from_str(name))
            && matches!(slot, Value::Array(_))
        {
            *slot = Value::Null;
        }
    }

    fn is_uninit(&self, name: &str) -> bool {
        let uninit = self.uninit.lock().expect("uninit");
        !uninit.is_empty() && uninit.contains(&name)
    }

    fn clear_uninit(&self, name: &str) {
        let mut uninit = self.uninit.lock().expect("uninit");
        if !uninit.is_empty() {
            uninit.retain(|n| *n != name);
        }
    }

    fn uninit_error(&self, name: &str) -> Error {
        let owner = match property_scope(self.def.name, name).1 {
            "" => self.def.name,
            owner => owner,
        };
        Error::of("Error", format!("Typed property {owner}::${name} must not be accessed before initialization"))
    }

    pub fn is_initialized(&self, name: &str) -> bool {
        self.has(name)
    }

    pub fn value(&self) -> Value {
        Value::Object(ObjectRef(self.me.upgrade().expect("instance alive")))
    }

    fn ctx(&self, method: &MethodInfo) -> Ctx {
        Ctx { this: self.value(), class: method.class, static_class: Arc::from(self.def.name) }
    }

    fn raw(&self, name: &str) -> Option<Value> {
        self.props.read().expect("props").get_key(&Key::from_str(name)).cloned()
    }

    fn has(&self, name: &str) -> bool {
        self.props.read().expect("props").get_key(&Key::from_str(name)).is_some()
    }

    pub fn def(&self) -> &'static ClassDef {
        self.def
    }
}

pub async fn instantiate(name: &str, args: Vec<Value>) -> Result<Value> {
    crate::exception::trace_call(name, "__construct", &args);
    let def = class(name).ok_or_else(|| Error::of("Error", format!("Class \"{name}\" not found")))?;
    if def.is_abstract || def.is_interface {
        let kind = if def.is_interface { "interface" } else { "abstract class" };
        return Err(Error::of("Error", format!("Cannot instantiate {kind} {}", def.name)));
    }
    let object = bare(def).await?;
    if let Some(constructor) = find_method(def.name, "__construct") {
        let Value::Object(o) = &object else { unreachable!() };
        let ctx = Ctx { this: object.clone(), class: constructor.class, static_class: Arc::from(o.class()) };
        let args = crate::named::resolve_method(def.name, "__construct", args).await?;
        (constructor.func)(ctx, args).await?;
    } else if let Some(result) = call_foreign(&object, def.name, "__construct", args).await {
        result?;
    }
    Ok(object)
}

pub async fn bare(def: &'static ClassDef) -> Result<Value> {
    let instance = Arc::new_cyclic(|me| Instance { def, me: me.clone(), props: RwLock::new(Array::new()), uninit: Default::default() });
    let value = instance.value();
    let levels = ancestry(def.name);
    for level in levels.iter().rev() {
        if let Some(init) = level.init_props {
            init(value.clone()).await?;
        }
    }
    mark_uninitialized(&instance, &levels);
    Ok(value)
}

fn mark_uninitialized(instance: &Instance, levels: &[&'static ClassDef]) {
    if !levels.iter().any(|level| level.properties.iter().any(PropMeta::starts_uninitialized)) {
        return;
    }
    let mut seen: Vec<&'static str> = Vec::new();
    let mut uninit = Vec::new();
    for level in levels {
        for prop in level.properties.iter().filter(|p| !p.has(flags::STATIC)) {
            if seen.contains(&prop.name) {
                continue;
            }
            seen.push(prop.name);
            if prop.starts_uninitialized() {
                uninit.push(prop.name);
            }
        }
    }
    let mut props = instance.props.write().expect("props");
    for name in &uninit {
        props.remove(&Value::from(*name));
    }
    drop(props);
    *instance.uninit.lock().expect("uninit") = uninit;
}

pub async fn default_props(def: &'static ClassDef) -> Result<Array> {
    let instance = Arc::new_cyclic(|me| Instance { def, me: me.clone(), props: RwLock::new(Array::new()), uninit: Default::default() });
    if let Some(init) = def.init_props {
        init(instance.value()).await?;
    }
    let props = instance.props.read().expect("props").clone();
    Ok(props)
}

pub async fn call_static(class_name: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    crate::exception::trace_call(class_name, method, &args);
    let def = class(class_name).ok_or_else(|| Error::of("Error", format!("Class \"{class_name}\" not found")))?;
    if let Some(info) = find_method(def.name, method) {
        let args = crate::named::resolve_method(def.name, method, args).await?;
        return (info.func)(Ctx::for_static(info.class, def.name), args).await;
    }
    if let Some(magic) = find_method(def.name, "__callstatic") {
        let ctx = Ctx::for_static(magic.class, def.name);
        return (magic.func)(ctx, vec![Value::from(method), crate::named::args_array(args)]).await;
    }
    Err(Error::of("Error", format!("Call to undefined method {}::{method}()", def.name)))
}

pub async fn call_in(ctx: &Ctx, from_class: &str, method: &str, args: Vec<Value>) -> Result<Value> {
    let Some(info) = find_method(from_class, method) else {
        if let Some(result) = call_foreign(&ctx.this, from_class, method, args.clone()).await {
            return result;
        }
        let magic_name = if matches!(ctx.this, Value::Object(_)) { "__call" } else { "__callstatic" };
        if let Some(magic) = find_method(from_class, magic_name) {
            let magic_ctx = Ctx { this: if magic.is_static { Value::Null } else { ctx.this.clone() }, class: magic.class, static_class: ctx.static_class.clone() };
            return (magic.func)(magic_ctx, vec![Value::from(method), crate::named::args_array(args)]).await;
        }
        return Err(Error::of("Error", format!("Call to undefined method {from_class}::{method}()")));
    };
    let ctx = Ctx { this: if info.is_static { Value::Null } else { ctx.this.clone() }, class: info.class, static_class: ctx.static_class.clone() };
    let args = crate::named::resolve_method(from_class, method, args).await?;
    (info.func)(ctx, args).await
}

pub async fn class_constant(class_name: &str, name: &str) -> Result<Option<Value>> {
    for def in ancestry(class_name) {
        if let Some(value) = (def.constants)(name.to_owned()).await? {
            return Ok(Some(value));
        }
    }
    let interfaces: Vec<&'static str> = ancestry(class_name).iter().flat_map(|d| d.interfaces.iter().copied()).collect();
    for interface in interfaces {
        if let Some(value) = Box::pin(class_constant(interface, name)).await? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn noop(_: *const ()) {}
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    // SAFETY: every vtable function is a no-op that never reads the null data pointer.
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

impl Object for Instance {
    fn class(&self) -> &str {
        self.def.name
    }

    fn get(&self, name: &str) -> Value {
        if let Some(value) = self.raw(name) {
            return value;
        }
        if self.is_uninit(name) {
            return Value::Null;
        }
        match find_method(self.def.name, "__get") {
            Some(magic) => block_on((magic.func)(self.ctx(&magic), vec![Value::from(name)])).unwrap_or_default(),
            None => Value::Null,
        }
    }

    fn fetch<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            if let Some(value) = self.raw(name) {
                return Ok(value);
            }
            if self.is_uninit(name) {
                return Err(self.uninit_error(name));
            }
            match find_method(self.def.name, "__get") {
                Some(magic) => (magic.func)(self.ctx(&magic), vec![Value::from(name)]).await,
                None => Err(Error::of("ErrorException", format!("Undefined property: {}::${name}", self.def.name))),
            }
        })
    }

    fn fetch_quiet<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            if let Some(value) = self.raw(name) {
                return Ok(value);
            }
            if self.is_uninit(name) {
                return Ok(Value::Null);
            }
            if let Some(isset) = find_method(self.def.name, "__isset")
                && !(isset.func)(self.ctx(&isset), vec![Value::from(name)]).await?.truthy()
            {
                return Ok(Value::Null);
            }
            match find_method(self.def.name, "__get") {
                Some(magic) => (magic.func)(self.ctx(&magic), vec![Value::from(name)]).await,
                None => Ok(Value::Null),
            }
        })
    }

    fn set(&self, name: &str, value: Value) -> Result<()> {
        if !self.has(name)
            && !self.is_uninit(name)
            && let Some(magic) = find_method(self.def.name, "__set")
        {
            return block_on((magic.func)(self.ctx(&magic), vec![Value::from(name), value])).map(|_| ());
        }
        self.props.write().expect("props").insert_key(Key::from_str(name), value);
        self.clear_uninit(name);
        Ok(())
    }

    fn unset(&self, name: &str) -> Result<()> {
        if self.is_uninit(name) {
            self.clear_uninit(name);
            return Ok(());
        }
        if self.props.write().expect("props").remove(&Value::from(name)).is_none()
            && let Some(magic) = find_method(self.def.name, "__unset")
        {
            return block_on((magic.func)(self.ctx(&magic), vec![Value::from(name)])).map(|_| ());
        }
        Ok(())
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            if let Some(info) = find_method(self.def.name, method) {
                let ctx = if info.is_static { Ctx::for_static(info.class, self.def.name) } else { self.ctx(&info) };
                let args = crate::named::resolve_method(self.def.name, method, args).await?;
                return (info.func)(ctx, args).await;
            }
            if let Some(result) = call_foreign(&self.value(), self.def.name, method, args.clone()).await {
                return result;
            }
            if let Some(magic) = find_method(self.def.name, "__call") {
                return (magic.func)(self.ctx(&magic), vec![Value::from(method), crate::named::args_array(args)]).await;
            }
            Err(Error::of("Error", format!("Call to undefined method {}::{method}()", self.def.name)))
        })
    }

    fn to_array(&self) -> Option<Value> {
        let props = self.props.read().expect("props").clone();
        let Some(base) = NATIVE_STATE.iter().find(|base| is_a(self.def.name, base)) else {
            return Some(Value::from(props));
        };
        let mut visible = crate::Array::new();
        for (key, value) in props.iter() {
            if !key.to_value().to_php_string().starts_with("__") {
                visible.insert_key(key.clone(), value.clone());
            }
        }
        if matches!(*base, "DateTimeInterface" | "DateTimeZone" | "DateInterval" | "DatePeriod")
            && let Some(serialize) = find_method(self.def.name, "__serialize")
            && let Ok(Value::Array(state)) = block_on((serialize.func)(self.ctx(&serialize), vec![]))
        {
            for (key, value) in state.iter() {
                if visible.get_key(key).is_none() {
                    visible.insert_key(key.clone(), value.clone());
                }
            }
        }
        Some(Value::from(visible))
    }

    fn to_string(&self) -> Option<String> {
        let magic = find_method(self.def.name, "__tostring")?;
        block_on((magic.func)(self.ctx(&magic), vec![])).ok().map(|v| v.to_php_string())
    }

    fn instance_of(&self, class: &str) -> bool {
        is_a(self.def.name, class)
    }

    fn clone_object(&self) -> Option<Value> {
        let props = detached_state(self.props.read().expect("props").clone());
        let uninit = std::sync::Mutex::new(self.uninit.lock().expect("uninit").clone());
        let copy = Arc::new_cyclic(|me| Instance { def: self.def, me: me.clone(), props: RwLock::new(props), uninit });
        let value = copy.value();
        if let Some(magic) = find_method(self.def.name, "__clone") {
            let ctx = Ctx { this: value.clone(), class: magic.class, static_class: Arc::from(self.def.name) };
            let _ = block_on((magic.func)(ctx, vec![]));
        }
        Some(value)
    }

    fn as_instance(&self) -> Option<&Instance> {
        Some(self)
    }
}

fn detached_state(mut props: Array) -> Array {
    let key = Key::from_str("__state");
    if let Some(Value::Object(state)) = props.get_key(&key)
        && let Some(copy) = state.0.clone_object()
    {
        props.insert_key(key, copy);
    }
    props
}

pub fn property_scope(class_name: &str, property: &str) -> (Visibility, &'static str) {
    for def in ancestry(class_name) {
        if let Some((_, visibility)) = def.property_visibility.iter().find(|(name, _)| *name == property) {
            return (*visibility, def.name);
        }
        if def.property_names.contains(&property) {
            return (Visibility::Public, def.name);
        }
    }
    (Visibility::Public, "")
}

pub fn mangled_property(class_name: &str, property: &str) -> String {
    match property_scope(class_name, property) {
        (Visibility::Protected, _) => format!("\0*\0{property}"),
        (Visibility::Private, owner) => format!("\0{owner}\0{property}"),
        _ => property.to_owned(),
    }
}

pub fn visible_props(target: &Value, scope: &str) -> Option<Value> {
    let Value::Object(o) = target else { return None };
    let all = declared_props(target).or_else(|| o.to_array())?;
    let Value::Array(entries) = all else { return Some(all) };
    let class_name = o.class().to_owned();
    let mut out = crate::Array::new();
    for (key, value) in entries.iter() {
        let visible = match property_scope(&class_name, &key.to_string()) {
            (Visibility::Public, _) => true,
            (Visibility::Protected, owner) => !scope.is_empty() && (is_a(scope, owner) || is_a(owner, scope)),
            (Visibility::Private, owner) => owner.eq_ignore_ascii_case(scope),
        };
        if visible {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Some(Value::from(out))
}

pub fn declared_props(target: &Value) -> Option<Value> {
    let Value::Object(o) = target else { return None };
    let instance = o.0.as_instance()?;
    let props = instance.props.read().expect("props");
    let mut out = crate::Array::new();
    for (key, value) in props.iter() {
        if !(NATIVE_STATE.iter().any(|base| is_a(instance.def.name, base)) && key.to_value().to_php_string().starts_with("__")) {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Some(Value::from(out))
}

pub fn cast_object(value: Value) -> Value {
    if matches!(value, Value::Object(_)) {
        return value;
    }
    let Some(def) = class("stdClass") else { return value };
    let Ok(object) = block_on(bare(def)) else { return value };
    match value {
        Value::Array(items) => {
            for (key, item) in items.iter() {
                put(&object, &key.to_string(), item.clone());
            }
        }
        Value::Null => {}
        scalar => put(&object, "scalar", scalar),
    }
    object
}

pub fn declares_private(class_name: &str, name: &str) -> bool {
    class(class_name).is_some_and(|def| def.property_visibility.iter().any(|(n, v)| *n == name && *v == Visibility::Private))
}

pub fn prop_key(target: &Value, owner: &str, name: &str) -> String {
    let Value::Object(object) = target else { return name.to_owned() };
    let shadowed = ancestry(object.class())
        .iter()
        .any(|def| !def.name.eq_ignore_ascii_case(owner) && def.property_names.contains(&name));
    if shadowed {
        let owner = class(owner).map_or(owner, |def| def.name);
        format!("\0{owner}\0{name}")
    } else {
        name.to_owned()
    }
}

pub fn raw_props(target: &Value) -> Option<Value> {
    match target {
        Value::Object(o) => match o.0.as_instance() {
            Some(instance) => Some(Value::from(instance.props.read().expect("props").clone())),
            None => o.to_array(),
        },
        _ => None,
    }
}

pub fn put(target: &Value, name: &str, value: Value) {
    if let Value::Object(o) = target
        && let Some(instance) = o.0.as_instance()
    {
        instance.props.write().expect("props").insert_key(Key::from_str(name), value);
        instance.clear_uninit(name);
    }
}

pub fn raw_prop(target: &Value, name: &str) -> Option<Value> {
    match target {
        Value::Object(o) => o.0.as_instance().and_then(|instance| instance.raw(name)),
        _ => None,
    }
}

pub type Cell = Arc<std::sync::Mutex<Value>>;

thread_local! {
    static STATICS: std::cell::RefCell<HashMap<String, Cell>> = std::cell::RefCell::new(HashMap::new());
}

fn existing_static(key: &str) -> Option<Cell> {
    STATICS.with(|statics| statics.borrow().get(key).cloned())
}

fn store_static(key: String, value: Value) -> Cell {
    STATICS.with(|statics| {
        statics
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| Arc::new(std::sync::Mutex::new(value)))
            .clone()
    })
}

pub fn reset_request_state() {
    STATICS.with(|statics| statics.borrow_mut().clear());
    crate::frames::reset();
    crate::sapi::reset();
    crate::builtins::runtime::reset();
    crate::builtins::mbstring::reset();
}

pub async fn static_prop_cell(class_name: &str, name: &str) -> Result<Cell> {
    for def in ancestry(class_name) {
        let slot = format!("{}::${name}", key(def.name));
        if let Some(cell) = existing_static(&slot) {
            return Ok(cell);
        }
        if let Some(default) = (def.statics)(name.to_owned()).await? {
            return Ok(store_static(slot, default));
        }
    }
    Err(Error::of(
        "Error",
        format!("Access to undeclared static property {}::${name}", class_name.trim_start_matches('\\')),
    ))
}

pub async fn static_prop(class_name: &str, name: &str) -> Result<Value> {
    let cell = static_prop_cell(class_name, name).await?;
    let value = cell.lock().expect("static").clone();
    Ok(value)
}

pub async fn set_static_prop(class_name: &str, name: &str, value: Value) -> Result<()> {
    let cell = static_prop_cell(class_name, name).await?;
    *cell.lock().expect("static") = value;
    Ok(())
}

pub async fn static_var<F, Fut>(site: &str, init: F) -> Result<Cell>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value>>,
{
    let slot = format!("fn:{site}");
    if let Some(cell) = existing_static(&slot) {
        return Ok(cell);
    }
    let value = init().await?;
    Ok(store_static(slot, value))
}

pub type ForeignHook = fn(Value, String, String, Vec<Value>) -> BoxFuture<'static, Option<Result<Value>>>;

static FOREIGN: RwLock<Option<ForeignHook>> = RwLock::new(None);

pub fn set_foreign_hook(hook: ForeignHook) {
    *FOREIGN.write().expect("foreign") = Some(hook);
}

fn foreign_parent(class_name: &str) -> Option<&'static str> {
    ancestry(class_name).last().and_then(|def| def.parent).filter(|parent| class(parent).is_none())
}

pub async fn call_foreign(this: &Value, class_name: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let parent = foreign_parent(class_name)?;
    let hook = (*FOREIGN.read().expect("foreign"))?;
    hook(this.clone(), parent.to_owned(), method.to_owned(), args).await
}

pub fn ref_mask(class_name: &str, method: &str, count: usize) -> Vec<bool> {
    let Some((_, meta)) = find_method_meta(class_name, method) else { return vec![false; count] };
    (0..count)
        .map(|i| match meta.params.get(i) {
            Some(param) => param.by_ref,
            None => meta.params.last().is_some_and(|p| p.variadic && p.by_ref),
        })
        .collect()
}

pub fn ref_entry(class_name: &str, method: &str) -> Option<RefMethodFn> {
    let lower = lowercase(method);
    let info = find_method(class_name, method)?;
    let def = class(info.class)?;
    def.ref_methods.and_then(|lookup| lookup(&lower))
}

pub async fn call_method_refs(target: &Value, method: &str, args: Vec<Value>, scope: &str) -> Result<(Value, Vec<Value>, Vec<bool>)> {
    if let Value::Object(object) = target
        && let Some(entry) = ref_entry(object.class(), method)
        && let Some(info) = find_method(object.class(), method)
    {
        let mask = ref_mask(object.class(), method, args.len());
        let ctx = Ctx { this: if info.is_static { Value::Null } else { target.clone() }, class: info.class, static_class: object.class().into() };
        let (result, args) = entry(ctx, args).await?;
        return Ok((result, args, mask));
    }
    let count = args.len();
    let result = target.call_in(method, args.clone(), scope).await?;
    Ok((result, args, vec![false; count]))
}

pub fn null_defaults(_: usize) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async { Ok(Value::Null) })
}

pub fn no_attributes() -> BoxFuture<'static, Result<Value>> {
    Box::pin(async { Ok(Value::from(crate::Array::new())) })
}

pub fn find_property(class_name: &str, property: &str) -> Option<(&'static ClassDef, PropMeta)> {
    ancestry(class_name)
        .into_iter()
        .find_map(|def| def.properties.iter().find(|p| p.name == property).map(|p| (def, *p)))
}

pub fn find_method_meta(class_name: &str, method: &str) -> Option<(&'static ClassDef, MethodMeta)> {
    let lower = method.to_ascii_lowercase();
    ancestry(class_name).into_iter().find_map(|def| (def.method_meta)(&lower).map(|meta| (def, meta)))
}

const NATIVE_STATE: &[&str] = &[
    "DateTimeInterface", "DateTimeZone", "DateInterval", "DatePeriod", "ArrayIterator", "ArrayObject", "SplFileInfo",
    "SplObjectStorage", "SplDoublyLinkedList", "SplHeap", "SplPriorityQueue", "SplFixedArray", "InternalIterator", "DOMNode",
    "DOMNodeList", "DOMNamedNodeMap", "DOMXPath",
];

pub fn scope_name(value: &Value) -> String {
    match value {
        Value::Object(object) => object.class().to_owned(),
        other => other.to_php_string(),
    }
}
