use super::expr::*;

pub const USERS: &str = r#"[{"id":1,"name":"Alice","age":30,"role":"admin","tags":["a","b"]},{"id":2,"name":"Bob","age":25,"role":"user","tags":["c"]},{"id":3,"name":"Carol","age":35,"role":"user","tags":[]},{"id":4,"name":"Dave","age":25,"role":"admin","tags":["a"]}]"#;

pub const ASSOC: &str = r#"{"a":1,"b":2,"c":3}"#;

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(reading());
    v.extend(mutation());
    v.extend(reshaping());
    v.extend(combining());
    v.extend(statics());
    v
}

fn reading() -> Vec<Case> {
    vec![
        case("all list", col("[1,2,3]").m0("all")),
        case("all assoc", col(ASSOC).m0("all")),
        case("toArray nested collection", col("[1,2]").m("push", [col("[3,4]")]).arr()),
        case("toArray deep", col("[[1,2],[3]]").arr()),
        case("toJson list", col("[1,2,3]").m0("toJson")),
        case("toJson assoc", col(ASSOC).m0("toJson")),
        case("toJson unicode slash", col(r#"["é","a/b"]"#).m0("toJson")),
        case("toJson floats", col("[1.5,2.0,3]").m0("toJson")),
        case("toJson empty", col("[]").m0("toJson")),
        case("toJson nested", col(USERS).m0("toJson")),
        case("count list", col("[1,2,3]").m0("count")),
        case("count empty", col("[]").m0("count")),
        case("isEmpty true", col("[]").m0("isEmpty")),
        case("isEmpty false", col("[0]").m0("isEmpty")),
        case("isNotEmpty", col("[0]").m0("isNotEmpty")),
        case("keys assoc", col(ASSOC).m0("keys").arr()),
        case("keys list", col("[5,6]").m0("keys").arr()),
        case("values reindex", col(r#"{"3":"a","7":"b"}"#).m0("values").arr()),
        case("get present", col(ASSOC).m("get", [s("b")])),
        case("get missing null", col(ASSOC).m("get", [s("z")])),
        case("get missing default", col(ASSOC).m("get", [s("z"), s("dflt")])),
        case("get missing closure default", col(ASSOC).m("get", [s("z"), cb("default42")])),
        case("get int key", col("[10,20,30]").m("get", [n(1)])),
        case("has true", col(ASSOC).m("has", [s("a")])),
        case("has false", col(ASSOC).m("has", [s("q")])),
        case("has array", col(ASSOC).m("has", [j(r#"["a","b"]"#)])),
        case("has array partial", col(ASSOC).m("has", [j(r#"["a","z"]"#)])),
        case("has variadic", col(ASSOC).m("has", [s("a"), s("c")])),
        case("hasAny", col(ASSOC).m("hasAny", [s("z"), s("c")])),
        case("first plain", col("[7,8,9]").m0("first")),
        case("first empty", col("[]").m0("first")),
        case("last plain", col("[7,8,9]").m0("last")),
        case("last empty", col("[]").m0("last")),
        case("toBase", col("[1,2]").m0("toBase").arr()),
        case("collect copy", col("[1,2]").m0("collect").arr()),
        case("containsOneItem", col("[1]").m0("containsOneItem")),
    ]
}

fn mutation() -> Vec<Case> {
    vec![
        case("push single", col("[1,2]").m("push", [n(3)]).arr()),
        case("push many", col("[1]").m("push", [n(2), n(3), s("x")]).arr()),
        case("push mutates original", bind("c", col("[1]"), bind("d", var("c").m("push", [n(2)]), var("c").arr()))),
        case("put new key", col(ASSOC).m("put", [s("d"), n(4)]).arr()),
        case("put overwrite", col(ASSOC).m("put", [s("a"), n(9)]).arr()),
        case("put null key appends", col("[1]").m("put", [null(), n(5)]).arr()),
        case("pop", col("[1,2,3]").m0("pop")),
        case("pop empty", col("[]").m0("pop")),
        case("pop many", col("[1,2,3,4]").m("pop", [n(2)]).arr()),
        case("pop mutates", bind("c", col("[1,2,3]"), bind("p", var("c").m0("pop"), var("c").arr()))),
        case("shift", col("[1,2,3]").m0("shift")),
        case("shift mutates", bind("c", col("[1,2,3]"), bind("p", var("c").m0("shift"), var("c").arr()))),
        case("shift many", col("[1,2,3,4]").m("shift", [n(2)]).arr()),
        case("prepend value", col("[1,2]").m("prepend", [n(0)]).arr()),
        case("prepend keyed", col(ASSOC).m("prepend", [n(0), s("z")]).arr()),
        case("pull", bind("c", col(ASSOC), bind("p", var("c").m("pull", [s("b")]), var("c").arr()))),
        case("pull value", col(ASSOC).m("pull", [s("b")])),
        case("pull default", col(ASSOC).m("pull", [s("q"), n(5)])),
        case("forget single", col(ASSOC).m("forget", [s("a")]).arr()),
        case("forget array", col(ASSOC).m("forget", [j(r#"["a","b"]"#)]).arr()),
        case("add", col("[1]").m("add", [n(2)]).arr()),
        case("transform", col("[1,2]").m("transform", [cb("double")]).arr()),
    ]
}

fn reshaping() -> Vec<Case> {
    vec![
        case("merge lists", col("[1,2]").m("merge", [j("[3,4]")]).arr()),
        case("merge assoc override", col(ASSOC).m("merge", [j(r#"{"a":9,"d":4}"#)]).arr()),
        case("merge collection", col("[1]").m("merge", [col("[2]")]).arr()),
        case("merge numeric keys renumber", col(r#"{"5":"a","6":"b"}"#).m("merge", [j(r#"["c"]"#)]).arr()),
        case("concat", col("[1,2]").m("concat", [j("[3]")]).arr()),
        case("only keys", col(ASSOC).m("only", [j(r#"["a","c"]"#)]).arr()),
        case("only variadic", col(ASSOC).m("only", [s("a"), s("b")]).arr()),
        case("only missing", col(ASSOC).m("only", [j(r#"["z"]"#)]).arr()),
        case("only null returns all", col(ASSOC).m("only", [null()]).arr()),
        case("except keys", col(ASSOC).m("except", [j(r#"["a"]"#)]).arr()),
        case("except variadic", col(ASSOC).m("except", [s("a"), s("b")]).arr()),
        case("except list keys", col("[10,20,30]").m("except", [j("[1]")]).arr()),
        case("flip", col(ASSOC).m0("flip").arr()),
        case("flip strings", col(r#"["x","y"]"#).m0("flip").arr()),
        case("take positive", col("[1,2,3,4]").m("take", [n(2)]).arr()),
        case("take negative", col("[1,2,3,4]").m("take", [n(-2)]).arr()),
        case("take more than len", col("[1,2]").m("take", [n(9)]).arr()),
        case("skip", col("[1,2,3,4]").m("skip", [n(2)]).arr()),
        case("slice offset", col("[1,2,3,4]").m("slice", [n(1)]).arr()),
        case("slice offset length", col("[1,2,3,4]").m("slice", [n(1), n(2)]).arr()),
        case("slice negative offset", col("[1,2,3,4]").m("slice", [n(-2)]).arr()),
        case("slice negative length", col("[1,2,3,4]").m("slice", [n(0), n(-1)]).arr()),
        case("slice keeps assoc keys", col(ASSOC).m("slice", [n(1)]).arr()),
        case("chunk", col("[1,2,3,4,5]").m("chunk", [n(2)]).arr()),
        case("chunk exact", col("[1,2,3,4]").m("chunk", [n(2)]).arr()),
        case("chunk zero", col("[1,2]").m("chunk", [n(0)]).arr()),
        case("chunk preserves keys", col(ASSOC).m("chunk", [n(2)]).arr()),
        case("chunk not preserve", col(ASSOC).m("chunk", [n(2), b(false)]).arr()),
        case("reverse list", col("[1,2,3]").m0("reverse").arr()),
        case("reverse assoc", col(ASSOC).m0("reverse").arr()),
        case("flatten nested", col("[[1,[2]],[3],4]").m0("flatten").arr()),
        case("flatten depth 1", col("[[1,[2]],[3],4]").m("flatten", [n(1)]).arr()),
        case("flatten collection items", col("[1]").m("push", [col("[2,3]")]).m0("flatten").arr()),
        case("flatten assoc", col(r#"{"a":[1,2],"b":[3]}"#).m0("flatten").arr()),
        case("collapse", col("[[1,2],[3,4],[5]]").m0("collapse").arr()),
        case("collapse skips scalars", col("[[1],2,[3]]").m0("collapse").arr()),
        case("pad right", col("[1,2]").m("pad", [n(4), n(0)]).arr()),
        case("pad left", col("[1,2]").m("pad", [n(-4), n(0)]).arr()),
        case("pad noop", col("[1,2,3]").m("pad", [n(2), n(0)]).arr()),
        case("forPage", col("[1,2,3,4,5,6]").m("forPage", [n(2), n(2)]).arr()),
        case("nth", col("[1,2,3,4,5,6]").m("nth", [n(2)]).arr()),
        case("nth offset", col("[1,2,3,4,5,6]").m("nth", [n(2), n(1)]).arr()),
        case("splice remove", bind("c", col("[1,2,3,4,5]"), bind("r", var("c").m("splice", [n(1), n(2)]), var("c").arr()))),
        case("splice removed", col("[1,2,3,4,5]").m("splice", [n(1), n(2)]).arr()),
        case("splice replace", bind("c", col("[1,2,3,4,5]"), bind("r", var("c").m("splice", [n(1), n(1), j("[9,9]")]), var("c").arr()))),
    ]
}

fn combining() -> Vec<Case> {
    vec![
        case("combine", col(r#"["a","b"]"#).m("combine", [j("[1,2]")]).arr()),
        case("diff", col("[1,2,3,4]").m("diff", [j("[2,4]")]).arr()),
        case("diff strings", col(r#"["a","b","c"]"#).m("diff", [j(r#"["b"]"#)]).arr()),
        case("intersect", col("[1,2,3,4]").m("intersect", [j("[2,4,6]")]).arr()),
        case("diffKeys", col(ASSOC).m("diffKeys", [j(r#"{"a":0}"#)]).arr()),
        case("intersectByKeys", col(ASSOC).m("intersectByKeys", [j(r#"{"a":0,"c":0}"#)]).arr()),
        case("zip", col("[1,2,3]").m("zip", [j(r#"["a","b","c"]"#)]).arr()),
        case("zip uneven", col("[1,2,3]").m("zip", [j(r#"["a"]"#)]).arr()),
        case("implode plain", col("[1,2,3]").m("implode", [s(",")])),
        case("implode key", col(USERS).m("implode", [s("name"), s(", ")])),
        case("implode closure", col("[1,2,3]").m("implode", [cb("prefixItem"), s("|")])),
        case("implode floats bools", col("[1.5,true,null,\"x\"]").m("implode", [s("-")])),
        case("join glue", col(r#"["a","b","c"]"#).m("join", [s(", ")])),
        case("join final", col(r#"["a","b","c"]"#).m("join", [s(", "), s(" and ")])),
        case("join two final", col(r#"["a","b"]"#).m("join", [s(", "), s(" and ")])),
        case("join one final", col(r#"["a"]"#).m("join", [s(", "), s(" and ")])),
        case("join empty final", col("[]").m("join", [s(", "), s(" and ")])),
    ]
}

fn statics() -> Vec<Case> {
    vec![
        case("Collection::make array", st("Collection", "make", [j("[1,2]")]).arr()),
        case("Collection::make null", st("Collection", "make", [null()]).arr()),
        case("Collection::make collection", st("Collection", "make", [col("[1]")]).arr()),
        case("Collection::make scalar", st("Collection", "make", [n(5)]).arr()),
        case("Collection::wrap scalar", st("Collection", "wrap", [n(5)]).arr()),
        case("Collection::wrap array", st("Collection", "wrap", [j("[1,2]")]).arr()),
        case("Collection::wrap null", st("Collection", "wrap", [null()]).arr()),
        case("Collection::times", st("Collection", "times", [n(3)]).arr()),
        case("Collection::times callback", st("Collection", "times", [n(3), cb("double")]).arr()),
        case("collect null", func("collect", [null()]).arr()),
        case("collect collection", func("collect", [col("[4]")]).arr()),
        case("collect scalar", func("collect", [s("x")]).arr()),
    ]
}
