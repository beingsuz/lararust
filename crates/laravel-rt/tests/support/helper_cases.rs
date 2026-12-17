use super::collection_basic_cases::USERS;
use super::expr::*;

const DEEP: &str = r#"{"a":{"b":[{"c":1},{"c":2},{"c":3}],"d":null},"list":[{"v":1,"w":[1,2]},{"v":2,"w":[3]}],"k":0}"#;

fn fc<const N: usize>(name: &str, function: &'static str, args: [Expr; N]) -> Case {
    case(name, func(function, args))
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(data_access());
    v.extend(small_helpers());
    v.extend(blank_filled());
    v
}

fn data_access() -> Vec<Case> {
    vec![
        fc("data_get top", "data_get", [j(DEEP), s("k")]),
        fc("data_get nested", "data_get", [j(DEEP), s("a.b.1.c")]),
        fc("data_get missing", "data_get", [j(DEEP), s("a.x.y")]),
        fc("data_get missing default", "data_get", [j(DEEP), s("a.x.y"), s("dflt")]),
        fc("data_get null value default", "data_get", [j(DEEP), s("a.d"), s("dflt")]),
        fc("data_get closure default", "data_get", [j(DEEP), s("zz"), cb("default42")]),
        fc("data_get null key", "data_get", [j("[1,2]"), null()]),
        fc("data_get array key", "data_get", [j(DEEP), j(r#"["a","b",0,"c"]"#)]),
        fc("data_get wildcard", "data_get", [j(DEEP), s("a.b.*.c")]),
        fc("data_get wildcard list", "data_get", [j(DEEP), s("list.*.v")]),
        fc("data_get wildcard nested", "data_get", [j(DEEP), s("list.*.w.*")]),
        fc("data_get wildcard missing", "data_get", [j(DEEP), s("list.*.zz"), s("d")]),
        fc("data_get wildcard non iterable", "data_get", [j(DEEP), s("k.*"), s("d")]),
        fc("data_get first", "data_get", [j(DEEP), s("list.{first}.v")]),
        fc("data_get last", "data_get", [j(DEEP), s("list.{last}.v")]),
        fc("data_get on collection", "data_get", [col(USERS), s("1.name")]),
        fc("data_get collection wildcard", "data_get", [col(USERS), s("*.name")]),
        fc("data_get int key", "data_get", [j("[5,6]"), n(1)]),
        fc("data_get scalar target", "data_get", [n(5), s("a"), s("d")]),
        fc("data_get dotted literal key", "data_get", [j(r#"{"a.b":1}"#), s("a.b"), s("d")]),
        fc("data_set top", "data_set", [j(r#"{"a":1}"#), s("b"), n(2)]),
        fc("data_set nested", "data_set", [j("[]"), s("a.b.c"), n(1)]),
        fc("data_set overwrite", "data_set", [j(DEEP), s("a.b.0.c"), n(100)]),
        fc("data_set no overwrite", "data_set", [j(DEEP), s("a.b.0.c"), n(100), b(false)]),
        fc("data_set no overwrite new", "data_set", [j(DEEP), s("a.q"), n(100), b(false)]),
        fc("data_set wildcard", "data_set", [j(DEEP), s("a.b.*.c"), n(0)]),
        fc("data_set wildcard new key", "data_set", [j(DEEP), s("list.*.z"), s("n")]),
        fc("data_set wildcard no overwrite", "data_set", [j(DEEP), s("a.b.*.c"), n(0), b(false)]),
        fc("data_set null target", "data_set", [null(), s("a.b"), n(1)]),
    ]
}

fn small_helpers() -> Vec<Case> {
    vec![
        fc("value plain", "value", [n(5)]),
        fc("value closure", "value", [cb("default42")]),
        fc("value closure args", "value", [cb("add"), n(1), n(2)]),
        fc("head", "head", [j("[7,8,9]")]),
        fc("head empty", "head", [j("[]")]),
        fc("head assoc", "head", [j(r#"{"x":1,"y":2}"#)]),
        fc("last", "last", [j("[7,8,9]")]),
        fc("last empty", "last", [j("[]")]),
        fc("last assoc", "last", [j(r#"{"x":1,"y":2}"#)]),
        fc("tap returns value", "tap", [n(5), cb("double")]),
        fc("tap collection", "tap", [col("[1,2]"), cb("countOf")]),
        fc("with value", "with", [n(5)]),
        fc("with callback", "with", [n(5), cb("double")]),
        fc("class_basename string", "class_basename", [s("App\\Models\\User")]),
        fc("class_basename plain", "class_basename", [s("User")]),
        fc("class_basename object", "class_basename", [col("[1]")]),
        fc("class_basename slash", "class_basename", [s("App/Models/Post")]),
        fc("e basic", "e", [s("<a href=\"x\">T&C's</a>")]),
        fc("e unicode", "e", [s("é & ü")]),
        fc("e double encode", "e", [s("&amp; &lt; &"), b(true)]),
        fc("e no double encode", "e", [s("&amp; &lt; & &#39;"), b(false)]),
        fc("e null", "e", [null()]),
        fc("e int", "e", [n(5)]),
    ]
}

fn blank_filled() -> Vec<Case> {
    let blanks = ["null", "\"\"", "\"  \"", "\"0\"", "0", "0.0", "false", "true", "[]", "[0]", "\"a\"", "\"\\n\\t\"", "1", "-1"];
    let mut v = Vec::new();
    for json in blanks {
        v.push(case(&format!("blank {json}"), func("blank", [j(json)])));
        v.push(case(&format!("filled {json}"), func("filled", [j(json)])));
    }
    v.push(fc("blank empty collection", "blank", [col("[]")]));
    v.push(fc("blank collection", "blank", [col("[1]")]));
    v.push(fc("filled collection", "filled", [col("[]")]));
    v
}
