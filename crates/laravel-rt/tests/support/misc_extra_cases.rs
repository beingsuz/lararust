use super::expr::*;

const DEEP: &str = r#"{"a":{"b":{"c":[1,2,{"d":"deep"}]}},"u":[{"n":"x","t":["p","q"]},{"n":"y","t":[]},{"n":"z"}],"s":"str","z":0,"f":false,"e":""}"#;

fn ac<const N: usize>(name: &str, method: &'static str, args: [Expr; N]) -> Case {
    case(name, st("Arr", method, args))
}

fn dg<const N: usize>(name: &str, args: [Expr; N]) -> Case {
    case(name, func("data_get", args))
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(array_cases());
    v.extend(data_cases());
    v.extend(number_cases());
    v
}

fn array_cases() -> Vec<Case> {
    vec![
        ac("get deep index", "get", [j(DEEP), s("a.b.c.2.d")]),
        ac("get through scalar", "get", [j(DEEP), s("s.x"), s("dflt")]),
        ac("get falsy values", "get", [j(DEEP), s("f"), s("dflt")]),
        ac("get empty string value", "get", [j(DEEP), s("e"), s("dflt")]),
        ac("get zero value", "get", [j(DEEP), s("z"), s("dflt")]),
        ac("get float key", "get", [j("[1,2]"), f(1.0)]),
        ac("get empty key", "get", [j(r#"{"":"x"}"#), s("")]),
        ac("get dot only", "get", [j(r#"{"":{"":"y"}}"#), s(".")]),
        ac("get trailing dot", "get", [j(r#"{"a":1}"#), s("a."), s("d")]),
        ac("has dot partial", "has", [j(DEEP), s("a.b.x")]),
        ac("has scalar array", "has", [j(DEEP), s("s.x")]),
        ac("has list index", "has", [j(DEEP), s("u.1.n")]),
        ac("has int key", "has", [j("[1,2]"), n(1)]),
        ac("has literal dotted", "has", [j(r#"{"a.b":1}"#), s("a.b")]),
        ac("hasAny scalar", "hasAny", [j(DEEP), s("s")]),
        ac("hasAny null keys", "hasAny", [j(DEEP), null()]),
        ac("first assoc", "first", [j(r#"{"x":1,"y":2}"#)]),
        ac("first callback key", "first", [j(r#"{"x":1,"y":5}"#), cb("keyGt1")]),
        ac("last assoc callback", "last", [j(r#"{"x":1,"y":5,"z":6}"#), cb("gt2")]),
        ac("last callback none", "last", [j("[1,2]"), cb("gt2"), s("none")]),
        ac("only dotted not supported", "only", [j(DEEP), s("a.b")]),
        ac("only int keys", "only", [j("[10,20,30]"), j("[2,0]")]),
        ac("except nested missing", "except", [j(DEEP), s("a.b.c.9")]),
        ac("except many dot", "except", [j(DEEP), j(r#"["s","a.b.c","u.0.n"]"#)]),
        ac("pluck deep", "pluck", [j(DEEP), s("n")]),
        ac("pluck u n", "pluck", [j(r#"[{"n":"x","t":["p"]},{"n":"y","t":[]}]"#), s("n"), s("t.0")]),
        ac("pluck assoc input", "pluck", [j(r#"{"a":{"v":1},"b":{"v":2}}"#), s("v")]),
        ac("pluck closure", "pluck", [j(r#"[{"v":1},{"v":2}]"#), cb("age")]),
        ac("pluck scalars", "pluck", [j("[1,2]"), s("x")]),
        ac("flatten empty", "flatten", [j("[]")]),
        ac("flatten empty nested", "flatten", [j("[[],[[]]]")]),
        ac("flatten keeps null", "flatten", [j("[null,[null]]")]),
        ac("flatten depth 3", "flatten", [j("[1,[2,[3,[4,[5]]]]]"), n(3)]),
        ac("wrap string", "wrap", [s("")]),
        ac("wrap zero", "wrap", [n(0)]),
        ac("wrap false", "wrap", [b(false)]),
        ac("wrap collection", "wrap", [col("[1]")]),
        ac("dot numeric keys", "dot", [j(r#"{"1":{"2":3},"x":[[4]]}"#)]),
        ac("dot depth", "dot", [j(r#"{"a":{"b":{"c":1}}}"#), s(""), n(1)]),
        ac("dot null values", "dot", [j(r#"{"a":null,"b":{"c":null}}"#)]),
        ac("dot empty", "dot", [j("[]")]),
        ac("undot nested numeric", "undot", [j(r#"{"a.0.b":1,"a.1.b":2}"#)]),
        ac("undot conflicting", "undot", [j(r#"{"a.b":1,"a":2}"#)]),
        ac("undot plain", "undot", [j(r#"{"a":1,"b":[1,2]}"#)]),
        ac("collapse empty", "collapse", [j("[]")]),
        ac("collapse nested one level", "collapse", [j("[[[1]],[[2]]]")]),
        ac("collapse collections", "collapse", [j("[[1]]")]),
        ac("map keyed", "map", [j(r#"{"a":1,"b":2}"#), cb("concatKey")]),
        ac("keyBy dot", "keyBy", [j(r#"[{"u":{"id":"a"}},{"u":{"id":"b"}}]"#), s("u.id")]),
        ac("sort strings", "sort", [j(r#"["b","a","C"]"#)]),
        ac("sort null callback", "sort", [j("[3,1,2]"), null()]),
        ac("sortDesc key", "sortDesc", [j(r#"[{"v":1},{"v":3},{"v":2}]"#), s("v")]),
        ac("where all", "where", [j("[1,2,3]"), cb("alwaysTrue")]),
        ac("where none", "where", [j("[1,2,3]"), cb("alwaysFalse")]),
        ac("query empty", "query", [j("[]")]),
        ac("query numeric strings", "query", [j(r#"{"a":"1","b":2,"c":2.50}"#)]),
        ac("query nested assoc list", "query", [j(r#"{"f":{"a":[{"b":1}]}}"#)]),
        ac("query spaces", "query", [j(r#"{"a b":"c d"}"#)]),
        ac("query symbols", "query", [j(r#"{"k":"~!*'()-_."}"#)]),
        ac("query unicode", "query", [j(r#"{"k":"日本"}"#)]),
        ac("isAssoc nested", "isAssoc", [j("[[1],[2]]")]),
        ac("isList reordered", "isList", [j(r#"{"1":"b","0":"a"}"#)]),
        ac("join empty", "join", [j("[]"), s(",")]),
        ac("join single final", "join", [j(r#"["a"]"#), s(","), s(" and ")]),
        ac("divide empty", "divide", [j("[]")]),
        ac("exists int string", "exists", [j("[1,2]"), s("1")]),
        ac("exists float", "exists", [j("[1,2]"), f(1.0)]),
        ac("add existing null", "add", [j(r#"{"a":null}"#), s("a"), n(1)]),
        ac("add dot", "add", [j(r#"{"a":{"b":1}}"#), s("a.c"), n(2)]),
        ac("prepend assoc", "prepend", [j(r#"{"a":1}"#), n(0)]),
        ac("take zero", "take", [j("[1,2]"), n(0)]),
        ac("take over", "take", [j(r#"{"a":1,"b":2}"#), n(5)]),
        ac("take assoc negative", "take", [j(r#"{"a":1,"b":2,"c":3}"#), n(-2)]),
        ac("whereNotNull list", "whereNotNull", [j("[1,null,2]")]),
        case("set deep", by_ref("Arr", "set", j(DEEP), [s("a.b.c.2.d"), s("new")])),
        case("set into null leaf", by_ref("Arr", "set", j(r#"{"a":null}"#), [s("a.b"), n(1)])),
        case("set int key list append", by_ref("Arr", "set", j("[1]"), [n(1), n(2)])),
        case("set empty string key", by_ref("Arr", "set", j("[]"), [s(""), n(2)])),
        case("set overwrite scalar with path", by_ref("Arr", "set", j(r#"{"a":"s"}"#), [s("a.b.c"), n(1)])),
        case("forget scalar leaf parent", by_ref("Arr", "forget", j(DEEP), [s("s.x")])),
        case("forget int", by_ref("Arr", "forget", j("[1,2,3]"), [j("[0,2]")])),
        case("forget empty keys", by_ref("Arr", "forget", j("[1,2,3]"), [j("[]")])),
        case("forget literal dotted", by_ref("Arr", "forget", j(r#"{"a.b":1,"a":{"b":2}}"#), [s("a.b")])),
        case("forget deep list", by_ref("Arr", "forget", j(DEEP), [s("u.0")])),
    ]
}

fn data_cases() -> Vec<Case> {
    vec![
        dg("deep wildcard t", [j(DEEP), s("u.*.t.*")]),
        dg("deep wildcard n", [j(DEEP), s("u.*.n")]),
        dg("deep wildcard missing t", [j(DEEP), s("u.*.t.0")]),
        dg("wildcard on assoc", [j(r#"{"a":{"x":1},"b":{"x":2}}"#), s("*.x")]),
        dg("double wildcard", [j(r#"{"a":{"x":[1,2]},"b":{"x":[3]}}"#), s("*.x.*")]),
        dg("wildcard first segment", [j("[[1,2],[3]]"), s("*.0")]),
        dg("wildcard scalar items", [j("[1,2]"), s("*.x")]),
        dg("escaped wildcard", [j(r#"{"*":{"x":1}}"#), s("\\*.x")]),
        dg("first and last", [j(r#"{"b":1,"a":2}"#), s("{first}")]),
        dg("last assoc", [j(r#"{"b":1,"a":2}"#), s("{last}")]),
        dg("first on empty", [j("[]"), s("{first}"), s("d")]),
        dg("falsy zero", [j(DEEP), s("z"), s("d")]),
        dg("falsy false", [j(DEEP), s("f"), s("d")]),
        dg("falsy empty", [j(DEEP), s("e"), s("d")]),
        dg("scalar string target", [s("abc"), s("0"), s("d")]),
        dg("null target", [null(), s("a"), s("d")]),
        dg("int segment on assoc", [j(r#"{"1":"x"}"#), s("1")]),
        dg("array key with int", [j("[[5,6]]"), j("[0,1]")]),
        dg("array key wildcard", [j("[[5],[6]]"), j(r#"["*",0]"#)]),
        dg("array key with null segment", [j(r#"{"a":1}"#), j(r#"["a",null,"b"]"#)]),
        dg("closure default evaluated", [j("[]"), s("a"), cb("default42")]),
        dg("nested collection", [col(r#"{"a":{"b":1}}"#), s("a.b")]),
        dg("collection of collections", [col("[]").m("push", [col(r#"{"v":7}"#)]), s("0.v")]),
        case("data_set list index", func("data_set", [j("[[1,2],[3]]"), s("0.1"), n(9)])),
        case("data_set wildcard lists", func("data_set", [j("[[1,2],[3]]"), s("*.0"), n(0)])),
        case("data_set wildcard no overwrite", func("data_set", [j(r#"[{"a":1},{"b":2}]"#), s("*.a"), n(0), b(false)])),
        case("data_set array key", func("data_set", [j("[]"), j(r#"["x","y"]"#), n(1)])),
        case("data_set over scalar", func("data_set", [j(r#"{"a":5}"#), s("a.b"), n(1)])),
        case("data_set deep new", func("data_set", [j(r#"{"a":{}}"#), s("a.b.c.d"), s("v")])),
        case("data_set wildcard empty", func("data_set", [j("[]"), s("*.x"), n(1)])),
        case("data_set wildcard scalar target", func("data_set", [n(5), s("*.x"), n(1)])),
        case("value nested closure", func("value", [cb("add"), n(5), n(6)])),
        case("head on assoc empty", func("head", [j("{}")])),
        case("last on single", func("last", [j("[5]")])),
        case("blank nested", func("blank", [j("[[]]")])),
        case("blank float zero", func("blank", [f(0.0)])),
        case("blank string zero", func("blank", [s("0")])),
        case("blank spaces newline", func("blank", [s(" \n ")])),
        case("blank nbsp", func("blank", [s("\u{a0}")])),
        case("filled zero string", func("filled", [s("0")])),
        case("filled null", func("filled", [null()])),
        case("class_basename nested ns", func("class_basename", [s("\\A\\B\\C")])),
        case("class_basename empty", func("class_basename", [s("")])),
        case("e quotes", func("e", [s("\"'")])),
        case("e array like string", func("e", [s("a<b>&c")])),
        case("e numeric entity keep", func("e", [s("&#039; &#x27; &copy;"), b(false)])),
        case("e lone ampersand", func("e", [s("a & b &c; d"), b(false)])),
        case("str helper empty", func("str", [s("")]).m0("isEmpty")),
        case("str helper unicode upper", func("str", [s("straße")]).m0("upper")),
        case("tap with closure", func("tap", [s("x"), cb("upper")])),
        case("with null callback", func("with", [s("x"), null()])),
    ]
}

fn number_cases() -> Vec<Case> {
    let mut v = Vec::new();
    for (label, num) in [
        ("0.125", "0.125"), ("0.375", "0.375"), ("2.675", "2.675"), ("1.045", "1.045"), ("999.9995", "999.9995"), ("1e3", "1000.0"), ("0.00049", "0.00049"),
        ("0.0005", "0.0005"), ("123456789012", "123456789012"), ("-0.0004", "-0.0004"), ("-2.5", "-2.5"), ("12.5", "12.5"), ("13.5", "13.5"), ("0.995", "0.995"),
    ] {
        v.push(case(&format!("format {label}"), st("Number", "format", [j(num)])));
        v.push(case(&format!("format {label} p1"), st("Number", "format", [j(num), n(1)])));
        v.push(case(&format!("format {label} max1"), st("Number", "format", [j(num), null(), n(1)])));
        v.push(case(&format!("currency {label}"), st("Number", "currency", [j(num)])));
        v.push(case(&format!("percentage {label}"), st("Number", "percentage", [j(num), n(1)])));
    }
    for code in ["USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CHF", "SEK", "CNY", "INR", "BRL", "MXN", "KRW", "NZD", "PLN", "RUB", "TRY", "ZAR", "SGD", "HKD"] {
        v.push(case(&format!("currency {code}"), st("Number", "currency", [f(1234.567), s(code)])));
        v.push(case(&format!("currency neg {code}"), st("Number", "currency", [f(-0.5), s(code)])));
    }
    for bytes in [1, 1023, 1024, 1025, 1536, 1048575, 1048576, 123456789, 1099511627776, 5497558138880] {
        v.push(case(&format!("fileSize {bytes}"), st("Number", "fileSize", [n(bytes)])));
        v.push(case(&format!("fileSize p2 {bytes}"), st("Number", "fileSize", [n(bytes), n(2)])));
        v.push(case(&format!("fileSize max {bytes}"), st("Number", "fileSize", [n(bytes), n(0), n(3)])));
    }
    for value in [0i64, 1, 999, 1000, 1001, 1500, 9999, 10000, 99999, 100000, 999999, 1000000, 1234567, 999999999, 1000000000, 12345678901, 1000000000000, 9999999999999, 1000000000000000, 5000000000000000] {
        v.push(case(&format!("abbreviate {value}"), st("Number", "abbreviate", [n(value)])));
        v.push(case(&format!("forHumans p1 {value}"), st("Number", "forHumans", [n(value), n(1)])));
        v.push(case(&format!("abbreviate max2 {value}"), st("Number", "abbreviate", [n(value), n(0), n(2)])));
    }
    v
}
