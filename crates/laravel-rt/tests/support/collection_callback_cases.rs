use super::collection_basic_cases::{ASSOC, USERS};
use super::expr::*;

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(mapping());
    v.extend(filtering());
    v.extend(aggregates());
    v.extend(sorting());
    v.extend(flow());
    v
}

fn users() -> Expr {
    col(USERS)
}

fn mapping() -> Vec<Case> {
    vec![
        case("map double", col("[1,2,3]").m("map", [cb("double")]).arr()),
        case("map keeps keys", col(ASSOC).m("map", [cb("double")]).arr()),
        case("map receives key", col(ASSOC).m("map", [cb("concatKey")]).arr()),
        case("map strings", col(r#"["a","b"]"#).m("map", [cb("upper")]).arr()),
        case("map empty", col("[]").m("map", [cb("double")]).arr()),
        case("map returns collection", col("[1]").m("map", [cb("double")]).m0("all")),
        case("mapWithKeys", users().m("mapWithKeys", [cb("idName")]).arr()),
        case("flatMap", col("[1,2]").m("flatMap", [cb("pairSelf")]).arr()),
        case("map then values", col(ASSOC).m("map", [cb("inc")]).m0("values").arr()),
        case("chain map filter", col("[1,2,3,4]").m("map", [cb("double")]).m("filter", [cb("gt2")]).arr()),
        case("chain filter values", col("[1,2,3,4]").m("filter", [cb("isEven")]).m0("values").arr()),
    ]
}

fn filtering() -> Vec<Case> {
    vec![
        case("filter callback", col("[1,2,3,4]").m("filter", [cb("isEven")]).arr()),
        case("filter null removes falsy", col(r#"[0,1,"",null,false,"a",[],"0"]"#).m("filter", [null()]).arr()),
        case("filter no args", col(r#"[0,1,"",null,2]"#).m0("filter").arr()),
        case("filter key arg", col("[5,6,7]").m("filter", [cb("keyGt1")]).arr()),
        case("filter assoc", col(ASSOC).m("filter", [cb("gt2")]).arr()),
        case("reject callback", col("[1,2,3,4]").m("reject", [cb("isEven")]).arr()),
        case("reject value", col("[1,2,1,3]").m("reject", [n(1)]).arr()),
        case("reject loose value", col("[1,2,1,3]").m("reject", [s("1")]).arr()),
        case("unique plain", col("[1,2,2,3,1]").m0("unique").arr()),
        case("unique strings", col(r#"["a","b","a"]"#).m0("unique").arr()),
        case("unique loose", col(r#"[1,"1",2]"#).m0("unique").arr()),
        case("unique key", users().m("unique", [s("age")]).m0("values").arr()),
        case("unique closure", col("[1,2,3,4,5,6]").m("unique", [cb("mod3")]).arr()),
        case("unique strict", col(r#"[1,"1",2]"#).m("unique", [null(), b(true)]).arr()),
    ]
}

fn aggregates() -> Vec<Case> {
    vec![
        case("sum plain", col("[1,2,3]").m0("sum")),
        case("sum floats", col("[1.5,2.5]").m0("sum")),
        case("sum mixed", col("[1,2.5]").m0("sum")),
        case("sum key", users().m("sum", [s("age")])),
        case("sum closure", col("[1,2,3]").m("sum", [cb("double")])),
        case("sum empty", col("[]").m0("sum")),
        case("sum numeric strings", col(r#"["1","2"]"#).m0("sum")),
        case("avg plain", col("[1,2,3,4]").m0("avg")),
        case("avg exact", col("[2,4]").m0("avg")),
        case("avg key", users().m("avg", [s("age")])),
        case("avg empty", col("[]").m0("avg")),
        case("avg skips null", col(r#"[{"a":1},{"a":null},{"a":3}]"#).m("avg", [s("a")])),
        case("average alias", col("[1,2]").m0("average")),
        case("min plain", col("[3,1,2]").m0("min")),
        case("min key", users().m("min", [s("age")])),
        case("min empty", col("[]").m0("min")),
        case("max plain", col("[3,1,2]").m0("max")),
        case("max key", users().m("max", [s("age")])),
        case("max strings", col(r#"["a","c","b"]"#).m0("max")),
        case("max skips null", col(r#"[null,2,1]"#).m0("max")),
        case("median odd", col("[3,1,2]").m0("median")),
        case("median even", col("[4,1,3,2]").m0("median")),
        case("median key", users().m("median", [s("age")])),
        case("reduce sum", col("[1,2,3]").m("reduce", [cb("add"), n(0)])),
        case("reduce no initial", col("[1,2]").m("reduce", [cb("add")])),
        case("reduce empty", col("[]").m("reduce", [cb("add"), n(10)])),
    ]
}

fn sorting() -> Vec<Case> {
    vec![
        case("sortBy key", users().m("sortBy", [s("age")]).m0("values").arr()),
        case("sortBy keeps keys", users().m("sortBy", [s("age")]).arr()),
        case("sortBy closure", users().m("sortBy", [cb("nameLen")]).m0("values").arr()),
        case("sortByDesc key", users().m("sortByDesc", [s("age")]).m0("values").arr()),
        case("sortBy desc flag", users().m("sortBy", [s("age"), n(0), b(true)]).m0("values").arr()),
        case("sortBy string key", users().m("sortBy", [s("name")]).m("pluck", [s("name")]).arr()),
        case("sortBy stable ties", users().m("sortBy", [s("age")]).m("pluck", [s("name")]).m0("values").arr()),
        case("sortBy many", users().m("sortBy", [j(r#"[["age","asc"],["name","desc"]]"#)]).m("pluck", [s("name")]).m0("values").arr()),
        case("sortBy many desc", users().m("sortBy", [j(r#"[["age","desc"],["name","asc"]]"#)]).m("pluck", [s("name")]).m0("values").arr()),
        case("sortBy many string spec", users().m("sortBy", [j(r#"["role","age"]"#)]).m("pluck", [s("name")]).m0("values").arr()),
        case("sort default", col("[3,1,2]").m0("sort").arr()),
        case("sort strings", col(r#"["b","a","c"]"#).m0("sort").arr()),
        case("sort mixed numeric strings", col(r#"["10","9","2"]"#).m0("sort").arr()),
        case("sort callback", col("[3,1,2]").m("sort", [cb("cmpDesc")]).arr()),
        case("sortDesc", col("[3,1,2]").m0("sortDesc").arr()),
        case("sortKeys", col(r#"{"b":1,"a":2,"c":3}"#).m0("sortKeys").arr()),
        case("sortKeys desc", col(r#"{"b":1,"a":2,"c":3}"#).m("sortKeys", [n(0), b(true)]).arr()),
        case("sortKeysDesc", col(r#"{"b":1,"a":2,"c":3}"#).m0("sortKeysDesc").arr()),
        case("sortKeys numeric", col(r#"{"10":"a","9":"b","2":"c"}"#).m0("sortKeys").arr()),
        case("sort floats", col("[1.5,0.5,1.25]").m0("sort").arr()),
        case("sortBy string flag", col(r#"[{"v":"10"},{"v":"9"}]"#).m("sortBy", [s("v"), n(2)]).m0("values").arr()),
        case("sortBy natural flag", col(r#"[{"v":"img12"},{"v":"img10"},{"v":"img2"}]"#).m("sortBy", [s("v"), n(6)]).m0("values").arr()),
    ]
}

fn flow() -> Vec<Case> {
    vec![
        case("each returns collection", col("[1,2]").m("each", [cb("double")]).arr()),
        case("each break on false", col("[1,2,3]").m("each", [cb("not3")]).arr()),
        case("pipe", col("[1,2,3]").m("pipe", [cb("countOf")])),
        case("tap returns collection", col("[1,2]").m("tap", [cb("countOf")]).arr()),
        case("when true", col("[1]").m("when", [b(true), cb("greetCb")]).arr()),
        case("when false", col("[1]").m("when", [b(false), cb("greetCb")]).arr()),
        case("when false default", col("[1]").m("when", [b(false), cb("greetCb"), cb("greetCb")]).arr()),
        case("unless true", col("[1]").m("unless", [b(true), cb("greetCb")]).arr()),
        case("unless false", col("[1]").m("unless", [b(false), cb("greetCb")]).arr()),
    ]
}
