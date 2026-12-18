use super::{class_of, is_native_method, protected, public, runtime, with};
use crate::class::{ClassDef, MethodFn, insert_class};
use crate::fs::{arg, native};
use crate::{Array, BoxFuture, Error, MethodInfo, Result, Value};

const CORRUPTED: &str = "Heap is corrupted, heap properties are no longer ensured.";
const LOCKED: &str = "Heap cannot be changed when it is already being modified.";
const NATIVE_COMPARE: &[&str] = &["SplHeap", "SplMinHeap", "SplMaxHeap", "SplPriorityQueue"];

#[derive(Clone, Default)]
pub struct Elem {
    data: Value,
    prio: Value,
}

#[derive(Clone, Default)]
pub struct Heap {
    items: Vec<Elem>,
    extract: i64,
    corrupted: bool,
    locked: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Min,
    Max,
    Queue,
    User,
    UserQueue,
}

fn mode_of(this: &Value, queue: bool) -> Mode {
    let class = class_of(this);
    let native = is_native_method(this, "compare", NATIVE_COMPARE);
    match (queue, native) {
        (true, true) => Mode::Queue,
        (true, false) => Mode::UserQueue,
        (false, false) => Mode::User,
        (false, true) if crate::class::is_a(&class, "SplMinHeap") => Mode::Min,
        (false, true) => Mode::Max,
    }
}

struct Sifter<'a> {
    this: &'a Value,
    mode: Mode,
    failure: Option<Error>,
}

impl Sifter<'_> {
    async fn cmp(&mut self, a: &Elem, b: &Elem) -> i64 {
        if self.failure.is_some() {
            return 0;
        }
        let outcome = match self.mode {
            Mode::Min => Ok(b.data.spaceship(&a.data)),
            Mode::Max => Ok(a.data.spaceship(&b.data)),
            Mode::Queue => Ok(a.prio.spaceship(&b.prio)),
            Mode::User => self.this.call("compare", vec![a.data.clone(), b.data.clone()]).await.map(|v| v.to_int()),
            Mode::UserQueue => self.this.call("compare", vec![a.prio.clone(), b.prio.clone()]).await.map(|v| v.to_int()),
        };
        match outcome {
            Ok(order) => order,
            Err(error) => {
                self.failure = Some(error);
                0
            }
        }
    }
}

fn get(this: &Value, at: usize) -> Elem {
    with::<Heap, _>(this, |h| h.items[at].clone())
}

fn set(this: &Value, at: usize, elem: Elem) {
    with::<Heap, _>(this, |h| if at == h.items.len() { h.items.push(elem) } else { h.items[at] = elem });
}

fn guard_write(this: &Value) -> Result<()> {
    with::<Heap, _>(this, |h| {
        if h.corrupted {
            return Err(runtime(CORRUPTED));
        }
        if h.locked {
            return Err(runtime(LOCKED));
        }
        Ok(())
    })
}

fn finish(this: &Value, failure: Option<Error>) -> Result<()> {
    with::<Heap, _>(this, |h| {
        h.locked = false;
        if failure.is_some() {
            h.corrupted = true;
        }
    });
    failure.map_or(Ok(()), Err)
}

async fn insert(this: &Value, queue: bool, elem: Elem) -> Result<()> {
    guard_write(this)?;
    let mut sifter = Sifter { this, mode: mode_of(this, queue), failure: None };
    let mut at = with::<Heap, _>(this, |h| {
        h.locked = true;
        h.items.len()
    });
    while at > 0 {
        let parent = (at - 1) / 2;
        let above = get(this, parent);
        if sifter.cmp(&above, &elem).await >= 0 {
            break;
        }
        set(this, at, above);
        at = parent;
    }
    set(this, at, elem);
    finish(this, sifter.failure)
}

async fn delete_top(this: &Value, queue: bool) -> Result<Option<Elem>> {
    let count = with::<Heap, _>(this, |h| h.items.len());
    if count == 0 {
        return Ok(None);
    }
    let limit = (count - 1) / 2;
    let remaining = count - 1;
    let top = get(this, 0);
    let bottom = get(this, remaining);
    with::<Heap, _>(this, |h| h.locked = true);
    let mut sifter = Sifter { this, mode: mode_of(this, queue), failure: None };
    let mut at = 0;
    while at < limit {
        let mut child = at * 2 + 1;
        if child != remaining {
            let right = get(this, child + 1);
            let left = get(this, child);
            if sifter.cmp(&right, &left).await > 0 {
                child += 1;
            }
        }
        let candidate = get(this, child);
        if sifter.cmp(&bottom, &candidate).await < 0 {
            set(this, at, candidate);
            at = child;
        } else {
            break;
        }
    }
    if at != remaining {
        set(this, at, bottom);
    }
    with::<Heap, _>(this, |h| h.items.truncate(remaining));
    finish(this, sifter.failure)?;
    Ok(Some(top))
}

fn shape(this: &Value, elem: &Elem) -> Value {
    match with::<Heap, _>(this, |h| h.extract) {
        2 => elem.prio.clone(),
        3 => {
            let mut out = Array::new();
            out.insert(Value::from("data"), elem.data.clone());
            out.insert(Value::from("priority"), elem.prio.clone());
            Value::from(out)
        }
        _ => elem.data.clone(),
    }
}

fn corrupted_guard(this: &Value) -> Result<()> {
    if with::<Heap, _>(this, |h| h.corrupted) { Err(runtime(CORRUPTED)) } else { Ok(()) }
}

fn debug_info(this: &Value, queue: bool) -> Value {
    let owner = if queue { "SplPriorityQueue" } else { "SplHeap" };
    let (extract, corrupted, items) = with::<Heap, _>(this, |h| (h.extract, h.corrupted, h.items.clone()));
    let mut heap = Array::new();
    for elem in &items {
        heap.push(if queue { shape_both(elem) } else { elem.data.clone() });
    }
    let mut out = super::members(this);
    out.insert(Value::from(format!("\0{owner}\0flags")), Value::Int(if queue { extract } else { 0 }));
    out.insert(Value::from(format!("\0{owner}\0isCorrupted")), Value::Bool(corrupted));
    out.insert(Value::from(format!("\0{owner}\0heap")), Value::from(heap));
    Value::from(out)
}

fn shape_both(elem: &Elem) -> Value {
    let mut out = Array::new();
    out.insert(Value::from("data"), elem.data.clone());
    out.insert(Value::from("priority"), elem.prio.clone());
    Value::from(out)
}

fn heap_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "extract" => native!(|ctx, _a| {
            with::<Heap, _>(&ctx.this, |h| if h.locked { Err(runtime(LOCKED)) } else { Ok(()) })?;
            corrupted_guard(&ctx.this)?;
            match delete_top(&ctx.this, false).await? {
                Some(elem) => Ok(elem.data),
                None => Err(runtime("Can't extract from an empty heap")),
            }
        }),
        "insert" => native!(|ctx, args| {
            insert(&ctx.this, false, Elem { data: arg(&args, 0), prio: Value::Null }).await?;
            Ok(Value::Bool(true))
        }),
        "top" => native!(|ctx, _a| {
            corrupted_guard(&ctx.this)?;
            with::<Heap, _>(&ctx.this, |h| {
                h.items.first().map(|e| e.data.clone()).ok_or_else(|| runtime("Can't peek at an empty heap"))
            })
        }),
        "count" => native!(|ctx, _a| Ok(Value::Int(with::<Heap, _>(&ctx.this, |h| h.items.len() as i64)))),
        "isempty" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| h.items.is_empty())))),
        "rewind" => native!(|_c, _a| Ok(Value::Null)),
        "current" => native!(|ctx, _a| Ok(with::<Heap, _>(&ctx.this, |h| {
            h.items.first().map_or(Value::Null, |e| e.data.clone())
        }))),
        "key" => native!(|ctx, _a| Ok(Value::Int(with::<Heap, _>(&ctx.this, |h| h.items.len() as i64 - 1)))),
        "next" => native!(|ctx, _a| {
            delete_top(&ctx.this, false).await?;
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| !h.items.is_empty())))),
        "recoverfromcorruption" => native!(|ctx, _a| {
            with::<Heap, _>(&ctx.this, |h| h.corrupted = false);
            Ok(Value::Bool(true))
        }),
        "iscorrupted" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| h.corrupted)))),
        "__debuginfo" => native!(|ctx, _a| Ok(debug_info(&ctx.this, false))),
        _ => return None,
    };
    public("SplHeap", func)
}

fn min_method(name: &str) -> Option<MethodInfo> {
    match name {
        "compare" => protected("SplMinHeap", native!(|_c, args| Ok(Value::Int(arg(&args, 1).spaceship(&arg(&args, 0)))))),
        _ => None,
    }
}

fn max_method(name: &str) -> Option<MethodInfo> {
    match name {
        "compare" => protected("SplMaxHeap", native!(|_c, args| Ok(Value::Int(arg(&args, 0).spaceship(&arg(&args, 1)))))),
        _ => None,
    }
}

fn queue_method(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "compare" => native!(|_c, args| Ok(Value::Int(arg(&args, 0).spaceship(&arg(&args, 1))))),
        "insert" => native!(|ctx, args| {
            insert(&ctx.this, true, Elem { data: arg(&args, 0), prio: arg(&args, 1) }).await?;
            Ok(Value::Bool(true))
        }),
        "setextractflags" => native!(|ctx, args| {
            let flags = arg(&args, 0).to_int() & 3;
            if flags == 0 {
                return Err(runtime("Must specify at least one extract flag"));
            }
            with::<Heap, _>(&ctx.this, |h| h.extract = flags);
            Ok(Value::Int(flags))
        }),
        "getextractflags" => native!(|ctx, _a| Ok(Value::Int(with::<Heap, _>(&ctx.this, |h| h.extract)))),
        "top" => native!(|ctx, _a| {
            corrupted_guard(&ctx.this)?;
            let top = with::<Heap, _>(&ctx.this, |h| h.items.first().cloned());
            match top {
                Some(elem) => Ok(shape(&ctx.this, &elem)),
                None => Err(runtime("Can't peek at an empty heap")),
            }
        }),
        "extract" => native!(|ctx, _a| {
            with::<Heap, _>(&ctx.this, |h| if h.locked { Err(runtime(LOCKED)) } else { Ok(()) })?;
            corrupted_guard(&ctx.this)?;
            match delete_top(&ctx.this, true).await? {
                Some(elem) => Ok(shape(&ctx.this, &elem)),
                None => Err(runtime("Can't extract from an empty heap")),
            }
        }),
        "count" => native!(|ctx, _a| Ok(Value::Int(with::<Heap, _>(&ctx.this, |h| h.items.len() as i64)))),
        "isempty" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| h.items.is_empty())))),
        "rewind" => native!(|_c, _a| Ok(Value::Null)),
        "current" => native!(|ctx, _a| {
            let top = with::<Heap, _>(&ctx.this, |h| h.items.first().cloned());
            Ok(top.map_or(Value::Null, |elem| shape(&ctx.this, &elem)))
        }),
        "key" => native!(|ctx, _a| Ok(Value::Int(with::<Heap, _>(&ctx.this, |h| h.items.len() as i64 - 1)))),
        "next" => native!(|ctx, _a| {
            delete_top(&ctx.this, true).await?;
            Ok(Value::Null)
        }),
        "valid" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| !h.items.is_empty())))),
        "recoverfromcorruption" => native!(|ctx, _a| {
            with::<Heap, _>(&ctx.this, |h| h.corrupted = false);
            Ok(Value::Bool(true))
        }),
        "iscorrupted" => native!(|ctx, _a| Ok(Value::Bool(with::<Heap, _>(&ctx.this, |h| h.corrupted)))),
        "__debuginfo" => native!(|ctx, _a| Ok(debug_info(&ctx.this, true))),
        _ => return None,
    };
    public("SplPriorityQueue", func)
}

fn init_queue(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        with::<Heap, _>(&this, |h| h.extract = 1);
        Ok(())
    })
}

fn queue_constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move {
        Ok(match name.as_str() {
            "EXTR_DATA" => Some(Value::Int(1)),
            "EXTR_PRIORITY" => Some(Value::Int(2)),
            "EXTR_BOTH" => Some(Value::Int(3)),
            _ => None,
        })
    })
}

static HEAP: ClassDef = ClassDef {
    is_abstract: true,
    interfaces: &["Iterator", "Countable"],
    methods: heap_method,
    ..ClassDef::new("SplHeap")
};

static MIN_HEAP: ClassDef = ClassDef { parent: Some("SplHeap"), methods: min_method, ..ClassDef::new("SplMinHeap") };

static MAX_HEAP: ClassDef = ClassDef { parent: Some("SplHeap"), methods: max_method, ..ClassDef::new("SplMaxHeap") };

static QUEUE: ClassDef = ClassDef {
    interfaces: &["Iterator", "Countable"],
    methods: queue_method,
    init_props: Some(init_queue),
    constants: queue_constants,
    ..ClassDef::new("SplPriorityQueue")
};

pub fn register() {
    insert_class(&HEAP);
    insert_class(&MIN_HEAP);
    insert_class(&MAX_HEAP);
    insert_class(&QUEUE);
}
