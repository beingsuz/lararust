use super::expr::*;

fn ac<const N: usize>(name: &str, method: &'static str, args: [Expr; N]) -> Case {
    case(name, st("Arr", method, args))
}

const NESTED: &str = r#"{"a":{"b":{"c":1}},"x":[10,20,{"y":5}],"n":null,"e":[]}"#;

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(getting());
    v.extend(setting());
    v.extend(shapes());
    v.extend(callbacks());
    v
}

fn getting() -> Vec<Case> {
    vec![
        ac("get top", "get", [j(NESTED), s("a")]),
        ac("get dot", "get", [j(NESTED), s("a.b.c")]),
        ac("get dot list index", "get", [j(NESTED), s("x.1")]),
        ac("get dot deep", "get", [j(NESTED), s("x.2.y")]),
        ac("get missing", "get", [j(NESTED), s("a.z")]),
        ac("get missing default", "get", [j(NESTED), s("a.z"), s("dflt")]),
        ac("get closure default", "get", [j(NESTED), s("q"), cb("default42")]),
        ac("get null key returns array", "get", [j("[1,2]"), null()]),
        ac("get null value present", "get", [j(NESTED), s("n"), s("dflt")]),
        ac("get int key", "get", [j("[5,6,7]"), n(1)]),
        ac("get string int key", "get", [j("[5,6,7]"), s("2")]),
        ac("get literal dotted key", "get", [j(r#"{"a.b":1,"a":{"b":2}}"#), s("a.b")]),
        ac("get non array", "get", [s("str"), s("a"), s("dflt")]),
        ac("get collection", "get", [col(r#"{"a":1}"#), s("a")]),
        ac("has top", "has", [j(NESTED), s("a")]),
        ac("has dot", "has", [j(NESTED), s("a.b.c")]),
        ac("has missing", "has", [j(NESTED), s("a.q")]),
        ac("has null value", "has", [j(NESTED), s("n")]),
        ac("has many", "has", [j(NESTED), j(r#"["a","x.0"]"#)]),
        ac("has many partial", "has", [j(NESTED), j(r#"["a","zz"]"#)]),
        ac("has empty array", "has", [j("[]"), s("a")]),
        ac("has empty keys", "has", [j(NESTED), j("[]")]),
        ac("hasAny", "hasAny", [j(NESTED), j(r#"["zz","a.b"]"#)]),
        ac("hasAny none", "hasAny", [j(NESTED), j(r#"["zz","yy"]"#)]),
        ac("exists", "exists", [j(NESTED), s("a")]),
        ac("exists missing", "exists", [j(NESTED), s("zz")]),
        ac("exists null", "exists", [j(NESTED), s("n")]),
        ac("accessible array", "accessible", [j("[1]")]),
        ac("accessible scalar", "accessible", [s("a")]),
        ac("first", "first", [j("[5,6,7]")]),
        ac("first empty", "first", [j("[]")]),
        ac("first empty default", "first", [j("[]"), null(), s("d")]),
        ac("first callback", "first", [j("[1,2,3,4]"), cb("gt2")]),
        ac("first callback none", "first", [j("[1]"), cb("gt2"), s("d")]),
        ac("last", "last", [j("[5,6,7]")]),
        ac("last empty default", "last", [j("[]"), null(), n(9)]),
        ac("last callback", "last", [j("[1,2,3,4]"), cb("gt2")]),
        ac("isAssoc list", "isAssoc", [j("[1,2]")]),
        ac("isAssoc assoc", "isAssoc", [j(r#"{"a":1}"#)]),
        ac("isAssoc sparse", "isAssoc", [j(r#"{"1":"a","2":"b"}"#)]),
        ac("isAssoc empty", "isAssoc", [j("[]")]),
        ac("isList list", "isList", [j("[1,2]")]),
        ac("isList assoc", "isList", [j(r#"{"a":1}"#)]),
        ac("isList sparse", "isList", [j(r#"{"1":"a"}"#)]),
    ]
}

fn setting() -> Vec<Case> {
    vec![
        case("set top", by_ref("Arr", "set", j(r#"{"a":1}"#), [s("b"), n(2)])),
        case("set dot new", by_ref("Arr", "set", j("[]"), [s("a.b.c"), n(5)])),
        case("set dot existing", by_ref("Arr", "set", j(NESTED), [s("a.b.c"), n(99)])),
        case("set dot into scalar", by_ref("Arr", "set", j(r#"{"a":1}"#), [s("a.b"), n(2)])),
        case("set overwrite subtree", by_ref("Arr", "set", j(NESTED), [s("a.b"), s("x")])),
        case("set null key", by_ref("Arr", "set", j("[1]"), [null(), j("[9]")])),
        case("set numeric segment", by_ref("Arr", "set", j("[]"), [s("a.0"), s("x")])),
        case("set into list", by_ref("Arr", "set", j("[1,2]"), [s("1"), s("x")])),
        case("forget top", by_ref("Arr", "forget", j(NESTED), [s("a")])),
        case("forget dot", by_ref("Arr", "forget", j(NESTED), [s("a.b.c")])),
        case("forget missing", by_ref("Arr", "forget", j(NESTED), [s("zz.yy")])),
        case("forget many", by_ref("Arr", "forget", j(NESTED), [j(r#"["a.b","n"]"#)])),
        case("forget list index", by_ref("Arr", "forget", j("[1,2,3]"), [n(1)])),
        ac("except", "except", [j(r#"{"a":1,"b":2,"c":3}"#), j(r#"["a","c"]"#)]),
        ac("except scalar key", "except", [j(r#"{"a":1,"b":2}"#), s("a")]),
        ac("except dot", "except", [j(NESTED), s("a.b")]),
        ac("only", "only", [j(r#"{"a":1,"b":2,"c":3}"#), j(r#"["a","c"]"#)]),
        ac("only scalar key", "only", [j(r#"{"a":1,"b":2}"#), s("b")]),
        ac("only missing", "only", [j(r#"{"a":1}"#), j(r#"["z"]"#)]),
        ac("only order", "only", [j(r#"{"a":1,"b":2,"c":3}"#), j(r#"["c","a"]"#)]),
        ac("add new", "add", [j(r#"{"a":1}"#), s("b"), n(2)]),
        ac("add existing", "add", [j(r#"{"a":1}"#), s("a"), n(2)]),
        ac("prepend", "prepend", [j("[1,2]"), n(0)]),
        ac("prepend key", "prepend", [j(r#"{"a":1}"#), n(0), s("z")]),
        ac("take", "take", [j("[1,2,3,4]"), n(2)]),
        ac("take negative", "take", [j("[1,2,3,4]"), n(-2)]),
    ]
}

fn shapes() -> Vec<Case> {
    vec![
        ac("wrap scalar", "wrap", [s("a")]),
        ac("wrap array", "wrap", [j("[1,2]")]),
        ac("wrap null", "wrap", [null()]),
        ac("wrap assoc", "wrap", [j(r#"{"a":1}"#)]),
        ac("flatten", "flatten", [j("[1,[2,[3,[4]]]]")]),
        ac("flatten depth", "flatten", [j("[1,[2,[3,[4]]]]"), n(1)]),
        ac("flatten depth 2", "flatten", [j("[1,[2,[3,[4]]]]"), n(2)]),
        ac("flatten assoc", "flatten", [j(r#"{"a":[1,2],"b":{"c":3}}"#)]),
        ac("dot", "dot", [j(NESTED)]),
        ac("dot prepend", "dot", [j(r#"{"a":{"b":1}}"#), s("pre.")]),
        ac("dot list", "dot", [j("[[1,2],[3]]")]),
        ac("dot empty array kept", "dot", [j(r#"{"a":[],"b":{"c":[]}}"#)]),
        ac("undot", "undot", [j(r#"{"a.b":1,"a.c":2,"d":3}"#)]),
        ac("undot numeric", "undot", [j(r#"{"a.0":"x","a.1":"y"}"#)]),
        ac("undot overlap", "undot", [j(r#"{"a":1,"a.b":2}"#)]),
        ac("collapse", "collapse", [j("[[1,2],[3],[4,5]]")]),
        ac("collapse assoc", "collapse", [j(r#"[{"a":1},{"b":2}]"#)]),
        ac("collapse mixed", "collapse", [j("[[1],2,[3]]")]),
        ac("divide", "divide", [j(r#"{"a":1,"b":2}"#)]),
        ac("join", "join", [j(r#"["a","b","c"]"#), s(", ")]),
        ac("join final", "join", [j(r#"["a","b","c"]"#), s(", "), s(" and ")]),
        ac("join two", "join", [j(r#"["a","b"]"#), s(", "), s(" and ")]),
        ac("query simple", "query", [j(r#"{"a":1,"b":"x y"}"#)]),
        ac("query nested", "query", [j(r#"{"a":{"b":1,"c":[1,2]}}"#)]),
        ac("query bool null", "query", [j(r#"{"a":true,"b":false,"c":null,"d":"é/"}"#)]),
        ac("query list", "query", [j(r#"["x","y"]"#)]),
        ac("query reserved", "query", [j(r#"{"q":"a&b=c+d"}"#)]),
        ac("query float", "query", [j(r#"{"p":1.5}"#)]),
        ac("whereNotNull", "whereNotNull", [j(r#"{"a":1,"b":null,"c":0}"#)]),
    ]
}

fn callbacks() -> Vec<Case> {
    vec![
        ac("where", "where", [j("[1,2,3,4]"), cb("isEven")]),
        ac("where keys preserved", "where", [j(r#"{"a":1,"b":5}"#), cb("gt2")]),
        ac("where key arg", "where", [j("[5,6,7]"), cb("keyGt1")]),
        ac("map", "map", [j("[1,2,3]"), cb("double")]),
        ac("map assoc", "map", [j(r#"{"a":1,"b":2}"#), cb("double")]),
        ac("map key arg", "map", [j(r#"{"a":"x"}"#), cb("concatKey")]),
        ac("pluck", "pluck", [j(r#"[{"id":1,"n":"a"},{"id":2,"n":"b"}]"#), s("n")]),
        ac("pluck key", "pluck", [j(r#"[{"id":1,"n":"a"},{"id":2,"n":"b"}]"#), s("n"), s("id")]),
        ac("pluck dot", "pluck", [j(r#"[{"a":{"b":1}},{"a":{"b":2}}]"#), s("a.b")]),
        ac("pluck missing", "pluck", [j(r#"[{"a":1},{"b":2}]"#), s("a")]),
        ac("keyBy", "keyBy", [j(r#"[{"id":1,"n":"a"},{"id":2,"n":"b"}]"#), s("id")]),
        ac("keyBy closure", "keyBy", [j(r#"[{"name":"Al"},{"name":"Bo"}]"#), cb("firstChar")]),
        ac("sort", "sort", [j("[3,1,2]")]),
        ac("sort key", "sort", [j(r#"[{"v":3},{"v":1}]"#), s("v")]),
        ac("sort closure", "sort", [j(r#"[{"age":3},{"age":1}]"#), cb("age")]),
        ac("sortDesc", "sortDesc", [j("[3,1,2]")]),
        ac("mapWithKeys", "mapWithKeys", [j(r#"[{"id":1,"name":"a"},{"id":2,"name":"b"}]"#), cb("idName")]),
    ]
}
