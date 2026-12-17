use super::collection_basic_cases::{ASSOC, USERS};
use super::expr::*;

const MIXED: &str = r#"[3,"10",2,"9","abc",1.5,true,null,"2"]"#;
const NAMES: &str = r#"["banana","Apple","cherry","apple","10","9"]"#;
const ROWS: &str = r#"[{"k":"b","n":2,"p":1.5},{"k":"a","n":10,"p":2.5},{"k":"c","n":2,"p":null},{"k":"a","n":1,"p":0.5}]"#;

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(sorting());
    v.extend(math());
    v.extend(structure());
    v.extend(lookup());
    v.extend(paymenter_style());
    v
}

fn sorting() -> Vec<Case> {
    vec![
        case("sort mixed", col(MIXED).m0("sort").m0("values").arr()),
        case("sort names", col(NAMES).m0("sort").m0("values").arr()),
        case("sort names string flag", col(NAMES).m("sort", [n(2)]).m0("values").arr()),
        case("sort names flag case", col(NAMES).m("sort", [n(10)]).m0("values").arr()),
        case("sort names natural", col(NAMES).m("sort", [n(6)]).m0("values").arr()),
        case("sortDesc names", col(NAMES).m0("sortDesc").m0("values").arr()),
        case("sortBy n", col(ROWS).m("sortBy", [s("n")]).m("pluck", [s("k")]).arr()),
        case("sortBy n desc", col(ROWS).m("sortByDesc", [s("n")]).m("pluck", [s("k")]).arr()),
        case("sortBy k", col(ROWS).m("sortBy", [s("k")]).m("pluck", [s("n")]).arr()),
        case("sortBy null p", col(ROWS).m("sortBy", [s("p")]).m("pluck", [s("k")]).arr()),
        case("sortBy null p desc", col(ROWS).m("sortByDesc", [s("p")]).m("pluck", [s("k")]).arr()),
        case("sortBy many n then k", col(ROWS).m("sortBy", [j(r#"[["n","asc"],["k","asc"]]"#)]).m("pluck", [s("k")]).m0("values").arr()),
        case("sortBy many mixed dir", col(ROWS).m("sortBy", [j(r#"[["n","desc"],["k","desc"]]"#)]).m("pluck", [s("k")]).m0("values").arr()),
        case("sortBy many bool dir", col(ROWS).m("sortBy", [j(r#"[["k",false],["n",true]]"#)]).m("pluck", [s("n")]).m0("values").arr()),
        case("sortBy many bad dir", col(ROWS).m("sortBy", [j(r#"[["k","sideways"]]"#)]).m("pluck", [s("n")]).m0("values").arr()),
        case("sortBy many closure", col(ROWS).m("sortBy", [j(r#"["k"]"#)]).m("pluck", [s("n")]).m0("values").arr()),
        case("sortBy dot", col(r#"[{"a":{"b":3}},{"a":{"b":1}},{"a":{"b":2}}]"#).m("sortBy", [s("a.b")]).m("pluck", [s("a.b")]).m0("values").arr()),
        case("sortBy keeps assoc keys", col(r#"{"x":{"v":3},"y":{"v":1}}"#).m("sortBy", [s("v")]).arr()),
        case("sortKeys mixed", col(r#"{"b":1,"10":2,"a":3,"9":4}"#).m0("sortKeys").arr()),
        case("sortKeysDesc mixed", col(r#"{"b":1,"10":2,"a":3,"9":4}"#).m0("sortKeysDesc").arr()),
        case("sortKeys string flag", col(r#"{"b":1,"10":2,"a":3,"9":4}"#).m("sortKeys", [n(2)]).arr()),
        case("sortKeysUsing", col(r#"{"b":1,"a":3,"c":4}"#).m("sortKeysUsing", [cb("cmpDesc")]).arr()),
        case("sort floats and ints", col("[2,1.5,1,2.5,0]").m0("sort").m0("values").arr()),
        case("sort with callback strings", col(r#"["ccc","a","bb"]"#).m("sort", [cb("sizeCmp")]).m0("values").arr()),
        case("sort strings numeric", col(r#"["1e2","50","7"]"#).m0("sort").m0("values").arr()),
        case("sort negative", col("[-1,5,-10,0]").m0("sort").m0("values").arr()),
        case("sortBy callback desc", col(ROWS).m("sortByDesc", [cb("nameLen")]).m("pluck", [s("n")]).arr()),
    ]
}

fn math() -> Vec<Case> {
    vec![
        case("sum with null", col("[1,null,2]").m0("sum")),
        case("sum strings", col(r#"["1.5","2"]"#).m0("sum")),
        case("sum key floats", col(ROWS).m("sum", [s("p")])),
        case("sum big ints", col("[9223372036854775807,1]").m0("sum")),
        case("sum bools", col("[true,true,false]").m0("sum")),
        case("avg floats", col(ROWS).m("avg", [s("p")])),
        case("avg ints divisible", col("[2,4,6]").m0("avg")),
        case("avg ints fraction", col("[1,2]").m0("avg")),
        case("avg strings", col(r#"["2","4"]"#).m0("avg")),
        case("avg closure", col("[1,2,3]").m("avg", [cb("double")])),
        case("min strings", col(r#"["b","a","c"]"#).m0("min")),
        case("min mixed", col(r#"[3,"2",1.5]"#).m0("min")),
        case("min key with nulls", col(ROWS).m("min", [s("p")])),
        case("max key with nulls", col(ROWS).m("max", [s("p")])),
        case("max closure", col("[1,5,3]").m("max", [cb("double")])),
        case("max numeric strings", col(r#"["10","9"]"#).m0("max")),
        case("median floats", col("[1.5,2.5,3.5,4.5]").m0("median")),
        case("median single", col("[7]").m0("median")),
        case("median empty", col("[]").m0("median")),
        case("sum closure floats", col("[1,2]").m("sum", [cb("inc")])),
        case("sum empty key", col("[]").m("sum", [s("x")])),
    ]
}

fn structure() -> Vec<Case> {
    vec![
        case("put then push index", col("[]").m("put", [n(5), s("a")]).m("push", [s("b")]).arr()),
        case("push after pop index", col("[1,2,3]").m0("pop").m("push", [n(9)]).arr()),
        case("pop assoc", bind("c", col(ASSOC), bind("p", var("c").m0("pop"), var("c").arr()))),
        case("shift assoc", bind("c", col(ASSOC), bind("p", var("c").m0("shift"), var("c").arr()))),
        case("shift numeric keys renumbered", bind("c", col(r#"{"5":"a","6":"b","x":"c"}"#), bind("p", var("c").m0("shift"), var("c").arr()))),
        case("reverse mixed keys", col(r#"{"a":1,"5":2,"b":3}"#).m0("reverse").arr()),
        case("take zero", col("[1,2]").m("take", [n(0)]).arr()),
        case("slice beyond", col("[1,2]").m("slice", [n(5)]).arr()),
        case("slice neg beyond", col("[1,2]").m("slice", [n(-5)]).arr()),
        case("slice zero length", col("[1,2]").m("slice", [n(0), n(0)]).arr()),
        case("chunk larger", col("[1,2]").m("chunk", [n(5)]).arr()),
        case("chunk map count", col("[1,2,3,4,5]").m("chunk", [n(2)]).m("map", [cb("countOf")]).arr()),
        case("forPage beyond", col("[1,2,3]").m("forPage", [n(5), n(2)]).arr()),
        case("forPage first", col("[1,2,3]").m("forPage", [n(1), n(2)]).arr()),
        case("flatten deep assoc", col(r#"{"a":{"b":{"c":[1,2]},"d":3}}"#).m0("flatten").arr()),
        case("flatten depth 0", col("[[1],[2]]").m("flatten", [n(0)]).arr()),
        case("flatten with null", col("[[1,null],null]").m0("flatten").arr()),
        case("collapse assoc", col(r#"[{"a":1},{"a":2,"b":3}]"#).m0("collapse").arr()),
        case("merge both assoc", col(r#"{"a":1,"b":2}"#).m("merge", [j(r#"{"b":3,"c":4}"#)]).arr()),
        case("merge empty", col("[]").m("merge", [j("[1]")]).arr()),
        case("merge null", col("[1]").m("merge", [null()]).arr()),
        case("merge scalar", col("[1]").m("merge", [n(2)]).arr()),
        case("only list keys", col("[10,20,30]").m("only", [j("[0,2]")]).arr()),
        case("except assoc missing", col(ASSOC).m("except", [s("z")]).arr()),
        case("flip dup values", col(r#"{"a":1,"b":1}"#).m0("flip").arr()),
        case("flip non scalar", col(r#"{"a":[1],"b":"x"}"#).m0("flip").arr()),
        case("values after filter", col("[1,2,3,4]").m("filter", [cb("isEven")]).m0("values").arr()),
        case("keys after filter", col("[1,2,3,4]").m("filter", [cb("isEven")]).m0("keys").arr()),
        case("unique nested arrays", col(r#"[[1,2],[1,2],[2,1]]"#).m0("unique").arr()),
        case("unique assoc", col(r#"{"a":1,"b":1,"c":2}"#).m0("unique").arr()),
        case("unique key dot", col(r#"[{"a":{"b":1}},{"a":{"b":1}},{"a":{"b":2}}]"#).m("unique", [s("a.b")]).arr()),
        case("unique floats", col("[1.0,1,2.5,2.5]").m0("unique").arr()),
        case("diff mixed", col(r#"[1,"2",3]"#).m("diff", [j("[2]")]).arr()),
        case("intersect strings", col(r#"["a","b"]"#).m("intersect", [j(r#"["b","c"]"#)]).arr()),
        case("zip three", col("[1,2]").m("zip", [j("[3,4]"), j("[5,6]")]).arr()),
        case("combine uneven", col(r#"["a","b","c"]"#).m("combine", [j("[1,2]")]).arr()),
        case("pad zero", col("[]").m("pad", [n(2), s("x")]).arr()),
        case("nth zero offset big", col("[1,2,3]").m("nth", [n(2), n(5)]).arr()),
        case("toJson nested collections", col("[1]").m("push", [col(r#"{"a":2}"#)]).m0("toJson")),
        case("toJson pretty", col(r#"{"a":[1,2],"b":{}}"#).m("toJson", [n(128)])),
        case("toJson null and bool", col(r#"[null,true,false,"x"]"#).m0("toJson")),
        case("toJson int keys", col(r#"{"1":"a","3":"b"}"#).m0("toJson")),
        case("toJson large float", col("[1.0e25,0.1,-0.5]").m0("toJson")),
        case("toArray keeps nested raw arrays", col(r#"[[1,2],{"a":3}]"#).arr()),
        case("count after shift", bind("c", col("[1,2,3]"), bind("p", var("c").m0("shift"), var("c").m0("count")))),
        case("join numbers", col("[1,2,3]").m("join", [s("-"), s("+")])),
        case("implode assoc values", col(ASSOC).m("implode", [s(",")])),
        case("implode empty", col("[]").m("implode", [s(",")])),
        case("implode key missing", col(USERS).m("implode", [s("zip"), s(",")])),
    ]
}

fn lookup() -> Vec<Case> {
    vec![
        case("whereIn scalar arg", col(USERS).m("whereIn", [s("id"), n(1)]).m0("values").arr()),
        case("whereIn collection arg", col(USERS).m("whereIn", [s("id"), col("[2,3]")]).m0("values").arr()),
        case("whereIn dot", col(r#"[{"a":{"b":1}},{"a":{"b":2}}]"#).m("whereIn", [s("a.b"), j("[2]")]).m0("values").arr()),
        case("whereNotIn strict", col(USERS).m("whereNotInStrict", [s("id"), j(r#"["1"]"#)]).m("pluck", [s("id")]).m0("values").arr()),
        case("where op on strings", col(r#"[{"v":"10"},{"v":"9"}]"#).m("where", [s("v"), s(">"), n(9)]).m0("values").arr()),
        case("where op numeric strings", col(r#"[{"v":"10"},{"v":"9"}]"#).m("where", [s("v"), s(">"), s("9")]).m0("values").arr()),
        case("where op strings lexical", col(r#"[{"v":"abc"},{"v":"abd"}]"#).m("where", [s("v"), s(">"), s("abc")]).m0("values").arr()),
        case("where bool value", col(r#"[{"on":true},{"on":false}]"#).m("where", [s("on"), b(true)]).m0("values").arr()),
        case("where false matches zero", col(r#"[{"on":0},{"on":1}]"#).m("where", [s("on"), b(false)]).m0("values").arr()),
        case("where null matches empty", col(r#"[{"on":""},{"on":"x"}]"#).m("where", [s("on"), null()]).m0("values").arr()),
        case("where spaceship op", col(r#"[{"v":1},{"v":2}]"#).m("where", [s("v"), s("<=>"), n(1)]).m0("values").arr()),
        case("where unknown op", col(r#"[{"v":1},{"v":2}]"#).m("where", [s("v"), s("like"), n(1)]).m0("values").arr()),
        case("where on scalars null key", col("[1,2,3]").m("where", [null(), s(">"), n(1)]).m0("values").arr()),
        case("where array value", col(r#"[{"v":[1]},{"v":[2]}]"#).m("where", [s("v"), j("[1]")]).m0("values").arr()),
        case("firstWhere dot", col(r#"[{"a":{"b":1}},{"a":{"b":2}}]"#).m("firstWhere", [s("a.b"), n(2)])),
        case("pluck nested key", col(USERS).m("pluck", [s("name"), s("tags.0")]).arr()),
        case("pluck wildcard keyed", col(USERS).m("pluck", [s("tags.*"), s("id")]).arr()),
        case("pluck value and key same", col(USERS).m("pluck", [s("id"), s("id")]).arr()),
        case("pluck from keyed collection", col(r#"{"x":{"a":1},"y":{"a":2}}"#).m("pluck", [s("a")]).arr()),
        case("keyBy float key", col(r#"[{"k":1.7,"v":"a"}]"#).m("keyBy", [s("k")]).arr()),
        case("keyBy bool key", col(r#"[{"k":true,"v":"a"},{"k":false,"v":"b"}]"#).m("keyBy", [s("k")]).arr()),
        case("keyBy null key", col(r#"[{"k":null,"v":"a"}]"#).m("keyBy", [s("k")]).arr()),
        case("groupBy int keys order", col(r#"[{"g":3},{"g":1},{"g":3},{"g":2}]"#).m("groupBy", [s("g")]).m("map", [cb("countOf")]).arr()),
        case("groupBy float key", col(r#"[{"g":1.5},{"g":1.5}]"#).m("groupBy", [s("g")]).m("map", [cb("countOf")]).arr()),
        case("groupBy numeric string key", col(r#"[{"g":"5"},{"g":5}]"#).m("groupBy", [s("g")]).m("map", [cb("countOf")]).arr()),
        case("groupBy multi nested keys preserved", col(USERS).m("groupBy", [j(r#"["role","age"]"#), b(true)]).arr()),
        case("groupBy then pluck", col(USERS).m("groupBy", [s("role")]).m("map", [cb("userTag")]).arr()),
        case("groupBy missing key", col(USERS).m("groupBy", [s("zip")]).arr()),
        case("countBy numbers", col("[1,1,2,3,3,3]").m0("countBy").arr()),
        case("countBy bool", col("[true,false,true]").m0("countBy").arr()),
        case("partition keys preserved", col(ASSOC).m("partition", [cb("gt2")]).arr()),
        case("search first match strict", col("[0,false,null]").m("search", [b(false), b(true)])),
        case("search null", col("[0,false,null]").m("search", [null()])),
        case("contains zero", col(r#"["a"]"#).m("contains", [n(0)])),
        case("contains null", col("[0]").m("contains", [null()])),
        case("contains array item", col("[[1,2]]").m("contains", [j("[1,2]")])),
        case("has int key", col("[1,2]").m("has", [n(1)])),
        case("has string int key", col("[1,2]").m("has", [s("1")])),
        case("get null key", col(r#"{"":"empty"}"#).m("get", [null()])),
        case("get nested", col(USERS).m("get", [n(1)]).p("x")),
        case("first on assoc", col(ASSOC).m0("first")),
        case("last on assoc", col(ASSOC).m0("last")),
        case("every strings", col(r#"["a","b"]"#).m("every", [cb("longerThan3")])),
        case("each key", col(ASSOC).m("each", [cb("keyGt1")]).arr()),
        case("reduce string concat", col(r#"["a","b"]"#).m("reduce", [cb("add"), s("")])),
        case("mapWithKeys collision", col(r#"[{"id":1,"name":"a"},{"id":1,"name":"b"}]"#).m("mapWithKeys", [cb("idName")]).arr()),
        case("flatMap assoc", col(r#"[{"a":1},{"b":2}]"#).m("flatMap", [cb("userTag")]).arr()),
    ]
}

fn paymenter_style() -> Vec<Case> {
    let settings = r#"[{"key":"currency","value":"USD","type":"string"},{"key":"tax","value":"20","type":"int"},{"key":"mail","value":"x@y.z","type":"string"},{"key":"debug","value":"0","type":"bool"}]"#;
    vec![
        case("settings pluck value key", col(settings).m("pluck", [s("value"), s("key")]).arr()),
        case("settings where first", col(settings).m("where", [s("key"), s("tax")]).m0("first").p("x")),
        case("settings where first value", col(settings).m("where", [s("key"), s("tax")]).m0("first")),
        case("settings firstWhere value", col(settings).m("firstWhere", [s("key"), s("mail")])),
        case("settings keyBy", col(settings).m("keyBy", [s("key")]).m("map", [cb("userTag")]).arr()),
        case("settings pluck toArray", col(settings).m("pluck", [s("value")]).arr()),
        case("settings filter type", col(settings).m("where", [s("type"), s("string")]).m("pluck", [s("key")]).m0("values").arr()),
        case("settings count by type", col(settings).m("groupBy", [s("type")]).m("map", [cb("countOf")]).arr()),
        case("settings contains", col(settings).m("pluck", [s("key")]).m("contains", [s("tax")])),
        case("settings mapWithKeys", col(settings).m("mapWithKeys", [cb("idName")]).arr()),
        case("settings sortByDesc key", col(settings).m("sortByDesc", [s("key")]).m("pluck", [s("key")]).m0("values").arr()),
        case("settings implode", col(settings).m("pluck", [s("key")]).m("implode", [s(", ")])),
        case("settings first or default", col("[]").m("first", [null(), cb("default42")])),
        case("settings collect nested", func("collect", [j(settings)]).m("map", [cb("userTag")]).arr()),
        case("settings map into collect", col(settings).m("map", [cb("userTag")]).m0("toJson")),
        case("empty collection chain", col("[]").m("where", [s("a"), n(1)]).m("pluck", [s("b")]).m0("first")),
        case("nested wrap", st("Collection", "make", [j(r#"[{"a":1},{"a":2}]"#)]).m("sum", [s("a")])),
    ]
}
