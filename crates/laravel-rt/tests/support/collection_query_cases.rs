use super::collection_basic_cases::{ASSOC, USERS};
use super::expr::*;

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(first_last());
    v.extend(where_family());
    v.extend(pluck_and_keys());
    v.extend(searching());
    v
}

fn users() -> Expr {
    col(USERS)
}

fn first_last() -> Vec<Case> {
    vec![
        case("first callback", col("[1,2,3,4]").m("first", [cb("gt2")])),
        case("first callback none", col("[1,2]").m("first", [cb("gt2")])),
        case("first callback none default", col("[1,2]").m("first", [cb("gt2"), s("none")])),
        case("first default on empty", col("[]").m("first", [null(), s("d")])),
        case("first default closure", col("[]").m("first", [null(), cb("default42")])),
        case("first receives key", col("[5,6,7]").m("first", [cb("keyGt1")])),
        case("last callback", col("[1,2,3,4]").m("last", [cb("gt2")])),
        case("last callback none default", col("[1,2]").m("last", [cb("gt2"), s("none")])),
        case("last default", col("[]").m("last", [null(), n(7)])),
        case("last callback assoc", col(r#"{"a":1,"b":5,"c":3}"#).m("last", [cb("gt2")])),
    ]
}

fn where_family() -> Vec<Case> {
    vec![
        case("where two args", users().m("where", [s("role"), s("admin")]).m0("values").arr()),
        case("where keeps keys", users().m("where", [s("role"), s("admin")]).arr()),
        case("where op eq", users().m("where", [s("age"), s("="), n(25)]).m0("values").arr()),
        case("where op ==", users().m("where", [s("age"), s("=="), n(25)]).m0("values").arr()),
        case("where op !=", users().m("where", [s("age"), s("!="), n(25)]).m0("values").arr()),
        case("where op <>", users().m("where", [s("age"), s("<>"), n(25)]).m0("values").arr()),
        case("where op ===", users().m("where", [s("age"), s("==="), n(25)]).m0("values").arr()),
        case("where op === type", users().m("where", [s("age"), s("==="), s("25")]).m0("values").arr()),
        case("where op !==", users().m("where", [s("age"), s("!=="), n(25)]).m0("values").arr()),
        case("where op <", users().m("where", [s("age"), s("<"), n(30)]).m0("values").arr()),
        case("where op >", users().m("where", [s("age"), s(">"), n(30)]).m0("values").arr()),
        case("where op <=", users().m("where", [s("age"), s("<="), n(30)]).m0("values").arr()),
        case("where op >=", users().m("where", [s("age"), s(">="), n(30)]).m0("values").arr()),
        case("where loose string number", users().m("where", [s("age"), s("25")]).m0("values").arr()),
        case("where truthy one arg", col(r#"[{"on":1},{"on":0},{"on":true}]"#).m("where", [s("on")]).m0("values").arr()),
        case("where dot key", col(r#"[{"a":{"b":1}},{"a":{"b":2}}]"#).m("where", [s("a.b"), n(2)]).m0("values").arr()),
        case("where missing key", users().m("where", [s("nope"), s("x")]).m0("values").arr()),
        case("where missing key null", users().m("where", [s("nope"), null()]).m0("values").arr()),
        case("where closure", col("[1,2,3,4]").m("where", [cb("isEven")]).arr()),
        case("where null value", col(r#"[{"a":null},{"a":0},{"a":""}]"#).m("where", [s("a"), null()]).arr()),
        case("where string vs int loose", col(r#"[{"a":"abc"},{"a":0}]"#).m("where", [s("a"), n(0)]).arr()),
        case("where float", col(r#"[{"a":1.5},{"a":2.5}]"#).m("where", [s("a"), s(">"), f(2.0)]).m0("values").arr()),
        case("where string cmp", col(r#"[{"a":"b"},{"a":"c"}]"#).m("where", [s("a"), s(">"), s("b")]).m0("values").arr()),
        case("whereStrict", users().m("whereStrict", [s("age"), n(25)]).m0("values").arr()),
        case("whereIn", users().m("whereIn", [s("id"), j("[1,3]")]).m0("values").arr()),
        case("whereIn strings loose", users().m("whereIn", [s("id"), j(r#"["1","3"]"#)]).m0("values").arr()),
        case("whereIn strict", users().m("whereIn", [s("id"), j(r#"["1","3"]"#), b(true)]).m0("values").arr()),
        case("whereNotIn", users().m("whereNotIn", [s("id"), j("[1,3]")]).m0("values").arr()),
        case("whereNull", col(r#"[{"a":null},{"a":0},{"b":1}]"#).m("whereNull", [s("a")]).arr()),
        case("whereNotNull", col(r#"[{"a":null},{"a":0},{"b":1}]"#).m("whereNotNull", [s("a")]).arr()),
        case("whereBetween", users().m("whereBetween", [s("age"), j("[26,31]")]).m0("values").arr()),
        case("whereNotBetween", users().m("whereNotBetween", [s("age"), j("[26,31]")]).m0("values").arr()),
        case("firstWhere", users().m("firstWhere", [s("role"), s("user")])),
        case("firstWhere op", users().m("firstWhere", [s("age"), s(">"), n(30)])),
        case("firstWhere none", users().m("firstWhere", [s("age"), n(99)])),
        case("firstWhere closure", col("[1,2,3]").m("firstWhere", [cb("gt2")])),
        case("firstWhere one arg", col(r#"[{"on":0},{"on":1,"n":"x"}]"#).m("firstWhere", [s("on")])),
    ]
}

fn pluck_and_keys() -> Vec<Case> {
    vec![
        case("pluck value", users().m("pluck", [s("name")]).arr()),
        case("pluck value key", users().m("pluck", [s("name"), s("id")]).arr()),
        case("pluck dot", users().m("pluck", [s("tags.0")]).arr()),
        case("pluck missing", users().m("pluck", [s("zip")]).arr()),
        case("pluck key collision", users().m("pluck", [s("name"), s("age")]).arr()),
        case("pluck null key", users().m("pluck", [s("name"), null()]).arr()),
        case("pluck int key spec", col("[[1,2],[3,4]]").m("pluck", [n(1)]).arr()),
        case("pluck wildcard", users().m("pluck", [s("tags.*")]).arr()),
        case("pluck closure", users().m("pluck", [cb("nameLen")]).arr()),
        case("keyBy string", users().m("keyBy", [s("id")]).arr()),
        case("keyBy closure", users().m("keyBy", [cb("firstChar")]).arr()),
        case("keyBy collision", users().m("keyBy", [s("age")]).arr()),
        case("keyBy missing", users().m("keyBy", [s("zip")]).arr()),
        case("groupBy string", users().m("groupBy", [s("role")]).arr()),
        case("groupBy closure", users().m("groupBy", [cb("firstChar")]).arr()),
        case("groupBy preserveKeys", users().m("groupBy", [s("role"), b(true)]).arr()),
        case("groupBy count", users().m("groupBy", [s("age")]).m0("count")),
        case("groupBy nested", users().m("groupBy", [j(r#"["role","age"]"#)]).arr()),
        case("groupBy array keys", users().m("groupBy", [s("tags")]).arr()),
        case("groupBy bool", col(r#"[{"v":true},{"v":false},{"v":true}]"#).m("groupBy", [s("v")]).arr()),
        case("groupBy null", col(r#"[{"v":null},{"v":"x"}]"#).m("groupBy", [s("v")]).arr()),
        case("groupBy map count", users().m("groupBy", [s("role")]).m("map", [cb("countOf")]).arr()),
        case("countBy", col(r#"["a","b","a","c","a"]"#).m0("countBy").arr()),
        case("countBy closure", col("[1,2,3,4,5]").m("countBy", [cb("mod3")]).arr()),
        case("partition", col("[1,2,3,4]").m("partition", [cb("isEven")]).arr()),
        case("partition key", users().m("partition", [s("role"), s("admin")]).m("map", [cb("countOf")]).arr()),
        case("data_get on items", users().m("map", [cb("userTag")]).arr()),
    ]
}

fn searching() -> Vec<Case> {
    vec![
        case("contains value", col("[1,2,3]").m("contains", [n(2)])),
        case("contains missing", col("[1,2,3]").m("contains", [n(9)])),
        case("contains loose", col("[1,2,3]").m("contains", [s("2")])),
        case("contains closure", col("[1,2,3]").m("contains", [cb("gt2")])),
        case("contains key value", users().m("contains", [s("name"), s("Bob")])),
        case("contains key value missing", users().m("contains", [s("name"), s("Zed")])),
        case("contains key op value", users().m("contains", [s("age"), s(">"), n(33)])),
        case("contains strings", col(r#"["a","b"]"#).m("contains", [s("b")])),
        case("contains zero string", col(r#"[0]"#).m("contains", [s("a")])),
        case("containsStrict", col("[1,2]").m("containsStrict", [s("2")])),
        case("doesntContain", col("[1,2]").m("doesntContain", [n(5)])),
        case("search found", col("[1,2,3]").m("search", [n(2)])),
        case("search missing", col("[1,2,3]").m("search", [n(9)])),
        case("search strict", col("[1,2,3]").m("search", [s("2"), b(true)])),
        case("search loose", col("[1,2,3]").m("search", [s("2")])),
        case("search closure", col("[1,2,3,4]").m("search", [cb("gt2")])),
        case("search assoc key", col(ASSOC).m("search", [n(3)])),
        case("every true", col("[2,4]").m("every", [cb("isEven")])),
        case("every false", col("[2,3]").m("every", [cb("isEven")])),
        case("every key value", users().m("every", [s("age"), s(">"), n(20)])),
        case("every empty", col("[]").m("every", [cb("isEven")])),
    ]
}
