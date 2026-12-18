use php_rt::class::{ClassDef, call_in, put, register_class};
use php_rt::{Array, MethodFn, MethodInfo, Value, Visibility};

pub const PHP_CLASSES: &str = r#"
class T_NoTxt extends FilterIterator { public function accept(): bool { return !str_ends_with($this->current()->getFilename(), '.txt'); } }
class T_NoSkip extends RecursiveFilterIterator { public function accept(): bool { return $this->current()->getFilename() !== 'skip'; } }
class T_Hooks extends RecursiveIteratorIterator {
    public $log = [];
    public function beginIteration(): void { $this->log[] = 'bI'; }
    public function endIteration(): void { $this->log[] = 'eI'; }
    public function beginChildren(): void { $this->log[] = 'bC'.$this->getDepth(); }
    public function endChildren(): void { $this->log[] = 'eC'.$this->getDepth(); }
    public function nextElement(): void { $this->log[] = 'nE'; }
    public function callHasChildren(): bool { $r = parent::callHasChildren(); $this->log[] = 'hC'.($r ? 1 : 0); return $r; }
}
class T_Info extends SplFileInfo { }
class T_Dir extends RecursiveDirectoryIterator {
    #[\ReturnTypeWillChange]
    public function current() { return 'X:'.parent::current()->getFilename(); }
}
class T_Counter extends FilterIterator {
    public $seen = 0;
    public function accept(): bool { $this->seen++; return $this->current() % 2 == 0; }
}
"#;

fn push_log(this: &Value, entry: String) {
    let mut log = match this.prop("log") {
        Value::Array(a) => (*a).clone(),
        _ => Array::new(),
    };
    log.push(Value::Str(entry));
    put(this, "log", Value::from(log));
}

fn info(func: MethodFn, class: &'static str) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

fn no_txt(name: &str) -> Option<MethodInfo> {
    match name {
        "accept" => info(
            |ctx, _| Box::pin(async move {
                let current = ctx.this.call("current", vec![]).await?;
                let name = current.call("getFilename", vec![]).await?.to_php_string();
                Ok(Value::Bool(!name.ends_with(".txt")))
            }),
            "T_NoTxt",
        ),
        _ => None,
    }
}

fn no_skip(name: &str) -> Option<MethodInfo> {
    match name {
        "accept" => info(
            |ctx, _| Box::pin(async move {
                let current = ctx.this.call("current", vec![]).await?;
                let name = current.call("getFilename", vec![]).await?.to_php_string();
                Ok(Value::Bool(name != "skip"))
            }),
            "T_NoSkip",
        ),
        _ => None,
    }
}

fn counter(name: &str) -> Option<MethodInfo> {
    match name {
        "accept" => info(
            |ctx, _| Box::pin(async move {
                put(&ctx.this, "seen", Value::Int(ctx.this.prop("seen").to_int() + 1));
                let current = ctx.this.call("current", vec![]).await?;
                Ok(Value::Bool(current.to_int() % 2 == 0))
            }),
            "T_Counter",
        ),
        _ => None,
    }
}

fn hooks(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "beginiteration" => |ctx, _| Box::pin(async move {
            push_log(&ctx.this, "bI".into());
            Ok(Value::Null)
        }),
        "enditeration" => |ctx, _| Box::pin(async move {
            push_log(&ctx.this, "eI".into());
            Ok(Value::Null)
        }),
        "beginchildren" => |ctx, _| Box::pin(async move {
            let depth = ctx.this.call("getDepth", vec![]).await?.to_int();
            push_log(&ctx.this, format!("bC{depth}"));
            Ok(Value::Null)
        }),
        "endchildren" => |ctx, _| Box::pin(async move {
            let depth = ctx.this.call("getDepth", vec![]).await?.to_int();
            push_log(&ctx.this, format!("eC{depth}"));
            Ok(Value::Null)
        }),
        "nextelement" => |ctx, _| Box::pin(async move {
            push_log(&ctx.this, "nE".into());
            Ok(Value::Null)
        }),
        "callhaschildren" => |ctx, _| Box::pin(async move {
            let result = call_in(&ctx, "RecursiveIteratorIterator", "callHasChildren", vec![]).await?;
            push_log(&ctx.this, format!("hC{}", i32::from(result.truthy())));
            Ok(result)
        }),
        _ => return None,
    };
    info(func, "T_Hooks")
}

fn dir(name: &str) -> Option<MethodInfo> {
    match name {
        "current" => info(
            |ctx, _| Box::pin(async move {
                let parent = call_in(&ctx, "RecursiveDirectoryIterator", "current", vec![]).await?;
                let name = parent.call("getFilename", vec![]).await?.to_php_string();
                Ok(Value::Str(format!("X:{name}")))
            }),
            "T_Dir",
        ),
        _ => None,
    }
}

static T_NO_TXT: ClassDef = ClassDef { parent: Some("FilterIterator"), methods: no_txt, ..ClassDef::new("T_NoTxt") };
static T_NO_SKIP: ClassDef = ClassDef { parent: Some("RecursiveFilterIterator"), methods: no_skip, ..ClassDef::new("T_NoSkip") };
static T_COUNTER: ClassDef = ClassDef {
    parent: Some("FilterIterator"),
    methods: counter,
    init_props: Some(|this| Box::pin(async move {
        put(&this, "seen", Value::Int(0));
        Ok(())
    })),
    ..ClassDef::new("T_Counter")
};
static T_HOOKS: ClassDef = ClassDef {
    parent: Some("RecursiveIteratorIterator"),
    methods: hooks,
    init_props: Some(|this| Box::pin(async move {
        put(&this, "log", Value::from(Array::new()));
        Ok(())
    })),
    ..ClassDef::new("T_Hooks")
};
static T_INFO: ClassDef = ClassDef { parent: Some("SplFileInfo"), ..ClassDef::new("T_Info") };
static T_DIR: ClassDef = ClassDef { parent: Some("RecursiveDirectoryIterator"), methods: dir, ..ClassDef::new("T_Dir") };

pub fn register() {
    for def in [&T_NO_TXT, &T_NO_SKIP, &T_COUNTER, &T_HOOKS, &T_INFO, &T_DIR] {
        register_class(def);
    }
}
