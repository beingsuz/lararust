use php_rt::class::{ClassDef, bare, put, register_class, static_var};
use php_rt::{BoxFuture, Ctx, Error, MethodFn, MethodInfo, Result, Value, Visibility, arg};

pub const PHP_CLASSES: &str = r#"
date_default_timezone_set('UTC');
eval(<<<'CLASSES'
class T_Plain { public $a = 1; public $b = 'x'; public $c = null; }
class T_Box { public $v; public function __construct($v = null) { $this->v = $v; } }
class T_Pair { public $l; public $r; public function __construct($l = null, $r = null) { $this->l = $l; $this->r = $r; } }
class T_Base { public $p = 'parent'; }
class T_Derived extends T_Base { public $c = 'child'; }
class T_Secret { private $secret = 's'; public function getSecret() { return $this->secret; } }
class T_SecretChild extends T_Secret { }
class T_Hidden { protected $prot = 'p'; private $priv = 'q'; public function peek() { return $this->prot . '/' . $this->priv; } }
class T_Magic {
    public $x = 5; public $restored = false;
    public function __serialize(): array { return ['x2' => $this->x + 10, 'list' => [1, 'two']]; }
    public function __unserialize(array $d): void { $this->x = $d['x2'] - 10; $this->restored = $d; }
}
class T_MagicBad { public function __serialize() { return 'nope'; } }
class T_UnserOnly { public $a = 1; public $seen = null; public function __unserialize(array $d): void { $this->seen = $d; } }
class T_Sleep { public $a = 1; public $b = 2; public $c = 3; public function __sleep() { return ['a', 'c']; } public function __wakeup() { $this->b = 'woke'; } }
class T_SleepMissing { public $a = 1; public function __sleep() { return ['a', 'zz']; } }
class T_SleepDup { public $a = 1; public function __sleep() { return ['a', 'a']; } }
class T_SleepScalar { public $a = 1; public function __sleep() { return 5; } }
class T_SleepInt { public $a = 1; public function __sleep() { return [0]; } }
class T_Custom implements Serializable {
    public $data = 'd';
    public function serialize() { return 'P:' . $this->data; }
    public function unserialize($s) { $this->data = 'U:' . $s; }
}
class T_CustomNull implements Serializable { public function serialize() { return null; } public function unserialize($s) { } }
class T_CustomBad implements Serializable { public function serialize() { return 5; } public function unserialize($s) { } }
class T_Both implements Serializable {
    public $v = 1;
    public function serialize() { return 'old'; }
    public function unserialize($s) { $this->v = 'old:' . $s; }
    public function __serialize(): array { return ['v' => $this->v]; }
    public function __unserialize(array $d): void { $this->v = 'new:' . $d['v']; }
}
class T_Wake { public $log = 'init'; public function __wakeup() { $this->log = $this->log . '+w'; } }
class T_WakeThrow { public $a = 1; public function __wakeup() { throw new RuntimeException('no wake'); } }
class T_UnserThrow { public function __serialize(): array { return []; } public function __unserialize(array $d): void { throw new LogicException('bad data'); } }
abstract class T_Abstract { }
interface T_Iface { }
enum T_Suit { case Hearts; case Spades; const Joker = 1; const Alias = self::Hearts; }
enum T_Status: string { case Active = 'a'; case Off = 'o'; }
class T_Bag extends ArrayObject { public $z = 1; }
CLASSES);
"#;

macro_rules! body {
    (|$ctx:pat_param, $args:pat_param| $e:expr) => {
        (|$ctx: Ctx, $args: Vec<Value>| -> BoxFuture<'static, Result<Value>> { Box::pin(async move { $e }) }) as MethodFn
    };
}

macro_rules! props {
    ($($name:literal => $value:expr),* $(,)?) => {
        Some(|this: Value| -> BoxFuture<'static, Result<()>> {
            Box::pin(async move {
                $(put(&this, $name, $value);)*
                Ok(())
            })
        })
    };
}

fn info(func: MethodFn, class: &'static str) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

fn concat(a: Value, b: &str) -> Value {
    Value::Str(format!("{}{b}", a.to_php_string()))
}

fn prefixed(prefix: &str, a: Value) -> Value {
    Value::Str(format!("{prefix}{}", a.to_php_string()))
}

fn ok(value: Value) -> Result<Value> {
    Ok(value)
}

static T_PLAIN: ClassDef = ClassDef {
    property_names: &["a", "b", "c"],
    init_props: props!("a" => Value::Int(1), "b" => Value::from("x"), "c" => Value::Null),
    ..ClassDef::new("T_Plain")
};

static T_BOX: ClassDef = ClassDef {
    property_names: &["v"],
    init_props: props!("v" => Value::Null),
    methods: |name| match name {
        "__construct" => info(body!(|ctx, args| {
            put(&ctx.this, "v", arg(&args, 0));
            ok(Value::Null)
        }), "T_Box"),
        _ => None,
    },
    ..ClassDef::new("T_Box")
};

static T_PAIR: ClassDef = ClassDef {
    property_names: &["l", "r"],
    init_props: props!("l" => Value::Null, "r" => Value::Null),
    methods: |name| match name {
        "__construct" => info(body!(|ctx, args| {
            put(&ctx.this, "l", arg(&args, 0));
            put(&ctx.this, "r", arg(&args, 1));
            ok(Value::Null)
        }), "T_Pair"),
        _ => None,
    },
    ..ClassDef::new("T_Pair")
};

static T_BASE: ClassDef = ClassDef { property_names: &["p"], init_props: props!("p" => Value::from("parent")), ..ClassDef::new("T_Base") };

static T_DERIVED: ClassDef = ClassDef {
    parent: Some("T_Base"),
    property_names: &["c"],
    init_props: props!("c" => Value::from("child")),
    ..ClassDef::new("T_Derived")
};

static T_SECRET: ClassDef = ClassDef {
    property_names: &["secret"],
    init_props: props!("secret" => Value::from("s")),
    methods: |name| match name {
        "getsecret" => info(body!(|ctx, _| ok(ctx.this.prop("secret"))), "T_Secret"),
        _ => None,
    },
    ..ClassDef::new("T_Secret")
};

static T_SECRET_CHILD: ClassDef = ClassDef { parent: Some("T_Secret"), ..ClassDef::new("T_SecretChild") };

static T_HIDDEN: ClassDef = ClassDef {
    property_names: &["prot", "priv"],
    init_props: props!("prot" => Value::from("p"), "priv" => Value::from("q")),
    methods: |name| match name {
        "peek" => info(body!(|ctx, _| ok(Value::Str(format!("{}/{}", ctx.this.prop("prot").to_php_string(), ctx.this.prop("priv").to_php_string())))), "T_Hidden"),
        _ => None,
    },
    ..ClassDef::new("T_Hidden")
};

static T_MAGIC: ClassDef = ClassDef {
    property_names: &["x", "restored"],
    init_props: props!("x" => Value::Int(5), "restored" => Value::Bool(false)),
    methods: |name| match name {
        "__serialize" => info(body!(|ctx, _| {
            let mut out = php_rt::Array::new();
            out.insert(Value::from("x2"), Value::Int(ctx.this.prop("x").to_int() + 10));
            out.insert(Value::from("list"), Value::from(vec![Value::Int(1), Value::from("two")]));
            ok(Value::from(out))
        }), "T_Magic"),
        "__unserialize" => info(body!(|ctx, args| {
            let data = arg(&args, 0);
            put(&ctx.this, "x", Value::Int(data.index_strict("x2")?.to_int() - 10));
            put(&ctx.this, "restored", data);
            ok(Value::Null)
        }), "T_Magic"),
        _ => None,
    },
    ..ClassDef::new("T_Magic")
};

static T_MAGIC_BAD: ClassDef = ClassDef {
    methods: |name| match name {
        "__serialize" => info(body!(|_, _| ok(Value::from("nope"))), "T_MagicBad"),
        _ => None,
    },
    ..ClassDef::new("T_MagicBad")
};

static T_UNSER_ONLY: ClassDef = ClassDef {
    property_names: &["a", "seen"],
    init_props: props!("a" => Value::Int(1), "seen" => Value::Null),
    methods: |name| match name {
        "__unserialize" => info(body!(|ctx, args| {
            put(&ctx.this, "seen", arg(&args, 0));
            ok(Value::Null)
        }), "T_UnserOnly"),
        _ => None,
    },
    ..ClassDef::new("T_UnserOnly")
};

static T_SLEEP: ClassDef = ClassDef {
    property_names: &["a", "b", "c"],
    init_props: props!("a" => Value::Int(1), "b" => Value::Int(2), "c" => Value::Int(3)),
    methods: |name| match name {
        "__sleep" => info(body!(|_, _| ok(Value::from(vec![Value::from("a"), Value::from("c")]))), "T_Sleep"),
        "__wakeup" => info(body!(|ctx, _| {
            put(&ctx.this, "b", Value::from("woke"));
            ok(Value::Null)
        }), "T_Sleep"),
        _ => None,
    },
    ..ClassDef::new("T_Sleep")
};

static T_SLEEP_MISSING: ClassDef = ClassDef {
    property_names: &["a"],
    init_props: props!("a" => Value::Int(1)),
    methods: |name| match name {
        "__sleep" => info(body!(|_, _| ok(Value::from(vec![Value::from("a"), Value::from("zz")]))), "T_SleepMissing"),
        _ => None,
    },
    ..ClassDef::new("T_SleepMissing")
};

static T_SLEEP_DUP: ClassDef = ClassDef {
    property_names: &["a"],
    init_props: props!("a" => Value::Int(1)),
    methods: |name| match name {
        "__sleep" => info(body!(|_, _| ok(Value::from(vec![Value::from("a"), Value::from("a")]))), "T_SleepDup"),
        _ => None,
    },
    ..ClassDef::new("T_SleepDup")
};

static T_SLEEP_SCALAR: ClassDef = ClassDef {
    property_names: &["a"],
    init_props: props!("a" => Value::Int(1)),
    methods: |name| match name {
        "__sleep" => info(body!(|_, _| ok(Value::Int(5))), "T_SleepScalar"),
        _ => None,
    },
    ..ClassDef::new("T_SleepScalar")
};

static T_SLEEP_INT: ClassDef = ClassDef {
    property_names: &["a"],
    init_props: props!("a" => Value::Int(1)),
    methods: |name| match name {
        "__sleep" => info(body!(|_, _| ok(Value::from(vec![Value::Int(0)]))), "T_SleepInt"),
        _ => None,
    },
    ..ClassDef::new("T_SleepInt")
};

static T_CUSTOM: ClassDef = ClassDef {
    interfaces: &["Serializable"],
    property_names: &["data"],
    init_props: props!("data" => Value::from("d")),
    methods: |name| match name {
        "serialize" => info(body!(|ctx, _| ok(prefixed("P:", ctx.this.prop("data")))), "T_Custom"),
        "unserialize" => info(body!(|ctx, args| {
            put(&ctx.this, "data", prefixed("U:", arg(&args, 0)));
            ok(Value::Null)
        }), "T_Custom"),
        _ => None,
    },
    ..ClassDef::new("T_Custom")
};

static T_CUSTOM_NULL: ClassDef = ClassDef {
    interfaces: &["Serializable"],
    methods: |name| match name {
        "serialize" | "unserialize" => info(body!(|_, _| ok(Value::Null)), "T_CustomNull"),
        _ => None,
    },
    ..ClassDef::new("T_CustomNull")
};

static T_CUSTOM_BAD: ClassDef = ClassDef {
    interfaces: &["Serializable"],
    methods: |name| match name {
        "serialize" => info(body!(|_, _| ok(Value::Int(5))), "T_CustomBad"),
        "unserialize" => info(body!(|_, _| ok(Value::Null)), "T_CustomBad"),
        _ => None,
    },
    ..ClassDef::new("T_CustomBad")
};

static T_BOTH: ClassDef = ClassDef {
    interfaces: &["Serializable"],
    property_names: &["v"],
    init_props: props!("v" => Value::Int(1)),
    methods: |name| match name {
        "serialize" => info(body!(|_, _| ok(Value::from("old"))), "T_Both"),
        "unserialize" => info(body!(|ctx, args| {
            put(&ctx.this, "v", prefixed("old:", arg(&args, 0)));
            ok(Value::Null)
        }), "T_Both"),
        "__serialize" => info(body!(|ctx, _| {
            let mut out = php_rt::Array::new();
            out.insert(Value::from("v"), ctx.this.prop("v"));
            ok(Value::from(out))
        }), "T_Both"),
        "__unserialize" => info(body!(|ctx, args| {
            put(&ctx.this, "v", prefixed("new:", arg(&args, 0).index("v")));
            ok(Value::Null)
        }), "T_Both"),
        _ => None,
    },
    ..ClassDef::new("T_Both")
};

static T_WAKE: ClassDef = ClassDef {
    property_names: &["log"],
    init_props: props!("log" => Value::from("init")),
    methods: |name| match name {
        "__wakeup" => info(body!(|ctx, _| {
            put(&ctx.this, "log", concat(ctx.this.prop("log"), "+w"));
            ok(Value::Null)
        }), "T_Wake"),
        _ => None,
    },
    ..ClassDef::new("T_Wake")
};

static T_WAKE_THROW: ClassDef = ClassDef {
    property_names: &["a"],
    init_props: props!("a" => Value::Int(1)),
    methods: |name| match name {
        "__wakeup" => info(body!(|_, _| Err(Error::of("RuntimeException", "no wake"))), "T_WakeThrow"),
        _ => None,
    },
    ..ClassDef::new("T_WakeThrow")
};

static T_UNSER_THROW: ClassDef = ClassDef {
    methods: |name| match name {
        "__serialize" => info(body!(|_, _| ok(Value::from(php_rt::Array::new()))), "T_UnserThrow"),
        "__unserialize" => info(body!(|_, _| Err(Error::of("LogicException", "bad data"))), "T_UnserThrow"),
        _ => None,
    },
    ..ClassDef::new("T_UnserThrow")
};

static T_ABSTRACT: ClassDef = ClassDef { is_abstract: true, ..ClassDef::new("T_Abstract") };
static T_IFACE: ClassDef = ClassDef { is_interface: true, ..ClassDef::new("T_Iface") };

async fn enum_case(def: &'static ClassDef, name: &'static str, value: Value) -> Result<Value> {
    let key = format!("enum:{}::{name}", def.name);
    let cell = static_var(&key, || async move {
        let object = bare(def).await?;
        put(&object, "name", Value::from(name));
        put(&object, "value", value);
        put(&object, "__enum_case", Value::Bool(true));
        Ok(object)
    })
    .await?;
    let case = cell.lock().expect("enum").clone();
    Ok(case)
}

static T_SUIT: ClassDef = ClassDef {
    interfaces: &["UnitEnum"],
    is_final: true,
    constant_names: &["Hearts", "Spades", "Joker", "Alias"],
    constants: |name| Box::pin(async move {
        Ok(Some(match name.as_str() {
            "Hearts" | "Alias" => enum_case(&T_SUIT, "Hearts", Value::Null).await?,
            "Spades" => enum_case(&T_SUIT, "Spades", Value::Null).await?,
            "Joker" => Value::Int(1),
            _ => return Ok(None),
        }))
    }),
    ..ClassDef::new("T_Suit")
};

static T_STATUS: ClassDef = ClassDef {
    interfaces: &["BackedEnum"],
    is_final: true,
    constant_names: &["Active", "Off"],
    constants: |name| Box::pin(async move {
        Ok(Some(match name.as_str() {
            "Active" => enum_case(&T_STATUS, "Active", Value::from("a")).await?,
            "Off" => enum_case(&T_STATUS, "Off", Value::from("o")).await?,
            _ => return Ok(None),
        }))
    }),
    ..ClassDef::new("T_Status")
};

static T_BAG: ClassDef = ClassDef {
    parent: Some("ArrayObject"),
    property_names: &["z"],
    init_props: props!("z" => Value::Int(1)),
    ..ClassDef::new("T_Bag")
};

pub fn register() {
    for def in [
        &T_PLAIN, &T_BOX, &T_PAIR, &T_BASE, &T_DERIVED, &T_SECRET, &T_SECRET_CHILD, &T_HIDDEN, &T_MAGIC, &T_MAGIC_BAD,
        &T_UNSER_ONLY, &T_SLEEP, &T_SLEEP_MISSING, &T_SLEEP_DUP, &T_SLEEP_SCALAR, &T_SLEEP_INT, &T_CUSTOM, &T_CUSTOM_NULL,
        &T_CUSTOM_BAD, &T_BOTH, &T_WAKE, &T_WAKE_THROW, &T_UNSER_THROW, &T_ABSTRACT, &T_IFACE, &T_SUIT, &T_STATUS, &T_BAG,
    ] {
        register_class(def);
    }
    php_rt::datetime::date_default_timezone_set(&[Value::from("UTC")]).expect("timezone");
}
