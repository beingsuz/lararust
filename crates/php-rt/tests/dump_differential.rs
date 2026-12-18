#[allow(dead_code)]
#[path = "fs_differential/harness.rs"]
mod harness;
#[allow(dead_code)]
#[path = "serialize_differential/classes.rs"]
mod classes;

use php_rt::class::{ClassDef, put, register_class};
use php_rt::{BoxFuture, Result, Value, Visibility};

const PHP_CLASSES: &str = r#"
eval(<<<'CLASSES'
class D_Vis { public $a = 1; protected $b = 2; private $c = 3; public $d = [1, 2]; }
class D_Child extends D_Vis { public $z = 'z'; private $w = 'w'; }
class D_Self { public $me; public $n = 1; public function __construct() { $this->me = $this; } }
class D_Pair { public $left; public $right; public function __construct($l = null, $r = null) { $this->left = $l; $this->right = $r; } }
CLASSES);
class_exists('T_Plain') || eval(<<<'MORE'
class T_Plain { public $a = 1; public $b = 'x'; public $c = null; }
class T_Box { public $v; public function __construct($v = null) { $this->v = $v; } }
enum T_Suit { case Hearts; case Spades; }
enum T_Status: string { case Active = 'a'; case Off = 'o'; }
MORE);
"#;

fn props(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        put(&this, "a", Value::Int(1));
        put(&this, "b", Value::Int(2));
        put(&this, "c", Value::Int(3));
        put(&this, "d", Value::from(vec![Value::Int(1), Value::Int(2)]));
        Ok(())
    })
}

fn child_props(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        put(&this, "z", Value::from("z"));
        put(&this, "w", Value::from("w"));
        Ok(())
    })
}

fn self_props(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        put(&this, "me", this.clone());
        put(&this, "n", Value::Int(1));
        Ok(())
    })
}

static D_VIS: ClassDef = ClassDef {
    property_names: &["a", "b", "c", "d"],
    property_visibility: &[("b", Visibility::Protected), ("c", Visibility::Private)],
    init_props: Some(props),
    ..ClassDef::new("D_Vis")
};

static D_CHILD: ClassDef = ClassDef {
    parent: Some("D_Vis"),
    property_names: &["z", "w"],
    property_visibility: &[("w", Visibility::Private)],
    init_props: Some(child_props),
    ..ClassDef::new("D_Child")
};

static D_SELF: ClassDef = ClassDef { property_names: &["me", "n"], init_props: Some(self_props), ..ClassDef::new("D_Self") };

static D_PAIR: ClassDef = ClassDef {
    property_names: &["left", "right"],
    init_props: Some(|this| {
        Box::pin(async move {
            put(&this, "left", Value::Null);
            put(&this, "right", Value::Null);
            Ok(())
        })
    }),
    methods: |name| match name {
        "__construct" => Some(php_rt::MethodInfo {
            func: |ctx, args| {
                Box::pin(async move {
                    put(&ctx.this, "left", php_rt::arg(&args, 0));
                    put(&ctx.this, "right", php_rt::arg(&args, 1));
                    Ok(Value::Null)
                })
            },
            is_static: false,
            visibility: Visibility::Public,
            class: "D_Pair",
        }),
        _ => None,
    },
    ..ClassDef::new("D_Pair")
};

pub fn prepare_environment() {
    classes::register();
    for def in [&D_VIS, &D_CHILD, &D_SELF, &D_PAIR] {
        register_class(def);
    }
}

fn dumps(expressions: &[&str]) -> Vec<harness::Case> {
    expressions
        .iter()
        .map(|expression| harness::case(expression, &[], &[&format!("var_dump({expression})"), "OUTN()"]))
        .collect()
}

#[test]
fn var_dump_objects_and_enums_match_php() {
    let cases = dumps(&[
        "new D_Vis",
        "new D_Child",
        "new D_Self",
        "new D_Pair(new D_Vis, new D_Vis)",
        "new D_Pair([1, 'a' => new D_Vis], null)",
        "[new D_Vis, new D_Child]",
        "new T_Plain",
        "new T_Box(T_Suit::Hearts)",
        "T_Suit::Hearts",
        "T_Suit::Spades",
        "T_Status::Active",
        "[T_Status::Off, 1]",
        "[[new T_Plain]]",
    ]);
    harness::compare("dump-objects", cases, PHP_CLASSES);
}

#[test]
fn get_mangled_object_vars_matches_php() {
    let cases = ["new D_Vis", "new D_Child", "new T_Plain", "new D_Pair(1, 2)"]
        .iter()
        .map(|expression| harness::case(expression, &[], &[&format!("get_mangled_object_vars({expression})"), &format!("array_keys(get_mangled_object_vars({expression}))")]))
        .collect();
    harness::compare("mangled", cases, PHP_CLASSES);
}
