use super::expr::*;

fn sc<const N: usize>(name: &str, method: &'static str, args: [Expr; N]) -> Case {
    case(name, st("Str", method, args))
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(casing());
    v.extend(slugs());
    v.extend(slices());
    v.extend(edits());
    v.extend(plural_singular());
    v
}

fn casing() -> Vec<Case> {
    let inputs = [
        "XMLHttpRequest", "getHTTPResponse", "user_id", "userID", "User ID", "iPhone", "ABC", "abc", "A", "a1b2", "1abc", "foo-bar_baz qux",
        "  leading", "trailing  ", "mixed_Case-Words here", "snake_case_with_numbers_123", "ÉcoleNormale", "über_cool", "with.dot", "with/slash",
        "Hello World", "HELLO", "hello_", "_hello", "__hello__world__", "a_b", "aB", "Ab", "hello  world", "tab\there", "new\nline",
    ];
    let mut v = Vec::new();
    for input in inputs {
        for method in ["snake", "kebab", "camel", "studly", "headline", "title", "ucfirst", "lcfirst"] {
            v.push(sc(&format!("{method} {input:?}"), method, [s(input)]));
        }
    }
    v
}

fn slugs() -> Vec<Case> {
    let inputs = [
        "Hello World", "  Spaces  everywhere  ", "Ünïcödé ñ ç", "Mixed_CASE-and under_scores", "100% pure", "a--b__c", "email@example.com",
        "C++ & C#", "Ελληνικά", "日本語 text", "snake_case_title", "Trailing-", "-Leading", "dots.and.more", "tabs\tand\nnewlines", "'quoted' \"text\"",
        "ÀÉÎÕÜ àéîõü", "Æsop œuvre Straße", "Привет, Мир!", "123 456", "x y   z",
    ];
    let mut v = Vec::new();
    for input in inputs {
        v.push(sc(&format!("slug {input:?}"), "slug", [s(input)]));
        v.push(sc(&format!("slug _ {input:?}"), "slug", [s(input), s("_")]));
    }
    v.push(sc("slug unicode off", "slug", [s("Ünï cöde"), s("-"), null()]));
    v.push(sc("slug custom dict", "slug", [s("Tom & Jerry @ home"), s("-"), s("en"), j(r#"{"&":"and","@":"at"}"#)]));
    v.push(sc("slug empty dict", "slug", [s("Tom & Jerry @ home"), s("-"), s("en"), j("[]")]));
    v
}

fn slices() -> Vec<Case> {
    vec![
        sc("limit exact", "limit", [s("12345"), n(5)]),
        sc("limit one over", "limit", [s("123456"), n(5)]),
        sc("limit trailing spaces cut", "limit", [s("hello   world"), n(7)]),
        sc("limit preserve long word", "limit", [s("supercalifragilistic word"), n(10), s("..."), b(true)]),
        sc("limit preserve exact word", "limit", [s("one two three"), n(7), s("..."), b(true)]),
        sc("limit preserve newline", "limit", [s("one\ntwo three four"), n(10), s("..."), b(true)]),
        sc("limit emoji", "limit", [s("😀😀😀😀"), n(3)]),
        sc("limit negative", "limit", [s("abc"), n(-1)]),
        sc("limit empty end", "limit", [s("abcdef"), n(3), s("")]),
        sc("words zero words", "words", [s("a b c"), n(1)]),
        sc("words punctuation", "words", [s("Hello, world! How are you?"), n(2)]),
        sc("words tabs", "words", [s("a\tb\tc"), n(2)]),
        sc("words unicode", "words", [s("héllo wörld ça va"), n(2)]),
        sc("words only spaces", "words", [s("   "), n(2)]),
        sc("substr emoji", "substr", [s("a😀b"), n(1), n(1)]),
        sc("substr zero length", "substr", [s("abc"), n(1), n(0)]),
        sc("substr neg start beyond", "substr", [s("abc"), n(-10)]),
        sc("substr neg length beyond", "substr", [s("abc"), n(1), n(-10)]),
        sc("after multibyte", "after", [s("héllo→wörld"), s("→")]),
        sc("afterLast multibyte", "afterLast", [s("a→b→c"), s("→")]),
        sc("before multibyte", "before", [s("héllo→wörld"), s("→")]),
        sc("beforeLast multibyte", "beforeLast", [s("a→b→c"), s("→")]),
        sc("between multibyte", "between", [s("«x»"), s("«"), s("»")]),
        sc("between same delim", "between", [s("a|b|c|d"), s("|"), s("|")]),
        sc("between missing end", "between", [s("a[b"), s("["), s("]")]),
        sc("between missing start", "between", [s("ab]"), s("["), s("]")]),
        sc("charAt multibyte", "charAt", [s("héllo"), n(1)]),
        sc("charAt boundary", "charAt", [s("abc"), n(3)]),
        sc("charAt neg boundary", "charAt", [s("abc"), n(-3)]),
        sc("charAt neg beyond", "charAt", [s("abc"), n(-4)]),
        sc("take beyond", "take", [s("abc"), n(10)]),
        sc("take neg beyond", "take", [s("abc"), n(-10)]),
        sc("length emoji", "length", [s("😀a")]),
        sc("length number", "length", [n(12345)]),
        sc("wordCount multiple spaces", "wordCount", [s("a  b   c")]),
        sc("position missing", "position", [s("abc"), s("z")]),
        sc("position offset", "position", [s("abcabc"), s("b"), n(2)]),
        sc("substrCount overlapping", "substrCount", [s("aaaa"), s("aa")]),
    ]
}

fn edits() -> Vec<Case> {
    vec![
        sc("replace multibyte", "replace", [s("é"), s("e"), s("été")]),
        sc("replace ci multibyte", "replace", [s("É"), s("e"), s("été"), b(false)]),
        sc("replace overlapping", "replace", [s("aa"), s("b"), s("aaaa")]),
        sc("replace sequential", "replace", [j(r#"["a","b"]"#), j(r#"["b","c"]"#), s("ab")]),
        sc("replace more search than replace", "replace", [j(r#"["a","b","c"]"#), j(r#"["1"]"#), s("abc")]),
        sc("replace array replace scalar search", "replace", [s("a"), j(r#"["1","2"]"#), s("a")]),
        sc("replace keyed subject", "replace", [s("a"), s("b"), j(r#"{"x":"aa","y":"ba"}"#)]),
        sc("replaceFirst empty search", "replaceFirst", [s(""), s("x"), s("abc")]),
        sc("replaceLast multibyte", "replaceLast", [s("é"), s("e"), s("été")]),
        sc("replaceFirst overlapping", "replaceFirst", [s("aa"), s("b"), s("aaa")]),
        sc("remove multi", "remove", [j(r#"["ab","c"]"#), s("abcabc")]),
        sc("swap overlapping keys", "swap", [j(r#"{"a":"1","ab":"2"}"#), s("abab")]),
        sc("padLeft longer pad", "padLeft", [s("a"), n(3), s("xyz")]),
        sc("padLeft multibyte pad", "padLeft", [s("a"), n(4), s("é")]),
        sc("padRight zero", "padRight", [s("abc"), n(0)]),
        sc("padBoth odd", "padBoth", [s("abc"), n(8), s("-=")]),
        sc("padBoth multibyte", "padBoth", [s("é"), n(5), s("ö")]),
        sc("mask neg length", "mask", [s("abcdefgh"), s("*"), n(2), n(-2)]),
        sc("mask start neg beyond", "mask", [s("abcd"), s("*"), n(-10)]),
        sc("mask full", "mask", [s("abcd"), s("#"), n(0)]),
        sc("mask length zero", "mask", [s("abcd"), s("#"), n(1), n(0)]),
        sc("mask index at end", "mask", [s("abcd"), s("#"), n(4)]),
        sc("squish nbsp", "squish", [s("a\u{a0}\u{a0}b")]),
        sc("squish zero width", "squish", [s("a\u{3164}b")]),
        sc("squish empty", "squish", [s("   ")]),
        sc("trim null byte", "trim", [s("\0abc\0")]),
        sc("trim custom multibyte", "trim", [s("ééaéé"), s("é")]),
        sc("trim zero width", "trim", [s("\u{200b}abc\u{200b}")]),
        sc("ltrim custom", "ltrim", [s("xxabcxx"), s("x")]),
        sc("rtrim default newline", "rtrim", [s("abc\n\r\t ")]),
        sc("finish empty", "finish", [s("abc"), s("")]),
        sc("finish multi char", "finish", [s("abcabc"), s("bc")]),
        sc("finish multi char dup", "finish", [s("abcbcbc"), s("bc")]),
        sc("start multi char", "start", [s("abab"), s("ab")]),
        sc("start multi dup", "start", [s("ababab"), s("ab")]),
        sc("reverse empty", "reverse", [s("")]),
        sc("repeat zero", "repeat", [s("ab"), n(0)]),
        sc("wrap empty", "wrap", [s(""), s("'")]),
        sc("unwrap partial", "unwrap", [s("\"abc"), s("\"")]),
        sc("unwrap single char value", "unwrap", [s("\""), s("\"")]),
        sc("deduplicate array", "deduplicate", [s("a--b__c"), j(r#"["-","_"]"#)]),
        sc("numbers none", "numbers", [s("abc")]),
        sc("chopStart miss", "chopStart", [s("abc"), s("x")]),
        sc("chopEnd multibyte", "chopEnd", [s("abcé"), s("é")]),
        sc("ucsplit unicode", "ucsplit", [s("ÉcoleNormaleSup")]),
        sc("ucsplit lowercase start", "ucsplit", [s("fooBarBaz")]),
        sc("is slash star", "is", [s("/admin/*"), s("/admin/users/1")]),
        sc("is middle star", "is", [s("a*c*e"), s("abcde")]),
        sc("is trailing literal star", "is", [s("a*"), s("a")]),
        sc("is empty", "is", [s(""), s("")]),
        sc("is special chars", "is", [s("a+b(c)"), s("a+b(c)")]),
        sc("is question mark literal", "is", [s("a?c"), s("abc")]),
        sc("is ci array", "is", [j(r#"["X*","y*"]"#), s("yes"), b(true)]),
        sc("is newline", "is", [s("a*"), s("a\nb")]),
        sc("contains ci array", "contains", [s("Hello"), j(r#"["X","LL"]"#), b(true)]),
        sc("contains multibyte ci", "contains", [s("ÉCOLE"), s("école"), b(true)]),
        sc("containsAll ci", "containsAll", [s("Hello World"), j(r#"["HELLO","world"]"#), b(true)]),
        sc("startsWith numeric", "startsWith", [s("123"), n(12)]),
        sc("startsWith empty array", "startsWith", [s("abc"), j("[]")]),
        sc("endsWith multibyte", "endsWith", [s("abcé"), s("é")]),
        sc("doesntContain", "doesntContain", [s("abc"), s("z")]),
        sc("doesntStartWith", "doesntStartWith", [s("abc"), s("z")]),
        sc("doesntEndWith", "doesntEndWith", [s("abc"), s("c")]),
        sc("isUuid mixed case", "isUuid", [s("a0A2a2d2-0b87-4a18-83f2-2529882be2dE")]),
        sc("isUuid trailing newline", "isUuid", [s("a0a2a2d2-0b87-4a18-83f2-2529882be2de\n")]),
        sc("isUuid short", "isUuid", [s("a0a2a2d2-0b87-4a18-83f2-2529882be2d")]),
        sc("isUlid lower", "isUlid", [s("01arz3ndektsv4rrffq69g5fav")]),
        sc("isUlid too big first", "isUlid", [s("81ARZ3NDEKTSV4RRFFQ69G5FAV")]),
        sc("isJson string", "isJson", [s("\"a\"")]),
        sc("isJson null", "isJson", [s("null")]),
        sc("isJson nested", "isJson", [s(r#"{"a":[1,{"b":null}]}"#)]),
        sc("isJson single quotes", "isJson", [s("{'a':1}")]),
        sc("isJson whitespace", "isJson", [s("  [1] ")]),
        sc("isJson leading zero", "isJson", [s("01")]),
        sc("isJson nan", "isJson", [s("NaN")]),
        sc("isAscii empty", "isAscii", [s("")]),
        sc("toBase64 unicode", "toBase64", [s("héllo")]),
        sc("fromBase64 invalid", "fromBase64", [s("***")]),
        sc("match multi group", "match", [s("/(\\d+)-(\\d+)/"), s("ab 12-34")]),
        sc("match ci", "match", [s("/HELLO/i"), s("say hello")]),
        sc("isMatch array", "isMatch", [j(r#"["/^x/","/y$/"]"#), s("abcy")]),
        sc("isMatch lookahead", "isMatch", [s("/^(?=.*\\d)(?=.*[a-z]).{6,}$/"), s("abc123")]),
    ]
}

fn plural_singular() -> Vec<Case> {
    let words = [
        "bureau", "chateau", "tableau", "gateau", "quiz", "buzz", "bus", "gas", "lens", "iris", "atlas", "canvas", "alumnus", "stimulus",
        "ellipsis", "diagnosis", "parenthesis", "hypothesis", "nucleus", "curriculum", "memorandum", "phenomenon", "stadium", "ganglion",
        "cherry", "key", "monkey", "valley", "holiday", "play", "toy", "lady", "party", "story", "wife", "half", "shelf", "self", "calf",
        "roof", "chief", "proof", "belief", "cliff", "staff", "tooth", "goose", "louse", "die", "penny", "mother-in-law", "passerby",
        "sex", "move", "zombie", "cow", "brother", "hoof", "turf", "avalanche", "cache", "niche", "domino", "echo", "embargo", "veto",
        "volcano", "tornado", "motto", "mosquito", "torpedo", "cargo", "buffalo", "synopsis", "basis", "axis", "oasis", "neurosis",
        "datum", "bacterium", "medium", "agenda", "formula", "antenna", "vertebra", "appendix", "index", "matrix", "vortex", "apex",
        "cat", "Cat", "CAT", "Dog", "iPhone", "e-mail", "x", "s", "A", "1", "10", "tax", "ax", "fax", "wax", "class", "Class", "address",
        "business", "process", "success", "witness", "campus", "bonus", "virus", "census", "chorus", "minus", "plus", "status", "us",
        "pokemon", "emoji", "metadata", "firmware", "hardware", "software", "feedback", "traffic", "luggage", "advice", "homework",
        "chassis", "corps", "series", "species", "headquarters", "scissors", "pants", "jeans", "glasses", "news", "mathematics", "physics",
        "people", "children", "men", "women", "feet", "teeth", "geese", "mice", "lice", "dice", "oxen", "criteria", "phenomena", "media",
        "data", "analyses", "theses", "bases", "axes", "indices", "matrices", "vertices", "appendices", "wives", "leaves", "knives",
        "wolves", "heroes", "potatoes", "tomatoes", "babies", "cities", "stories", "keys", "boys", "days", "buses", "gases", "quizzes",
        "boxes", "churches", "dishes", "statuses", "aliases", "viruses", "campuses", "cacti", "fungi", "radii", "alumni", "syllabi",
        "movies", "cookies", "zombies", "brownies", "shoes", "slaves", "tives", "olives", "hives", "drives", "dives", "waves", "caves",
        "Children", "PEOPLE", "Women", "Men", "Mice", "VIRUSES", "Boxes", "Cities", "Series", "Fish", "Sheep", "deer", "moose",
    ];
    let mut v = Vec::new();
    for word in words {
        v.push(sc(&format!("plural {word}"), "plural", [s(word)]));
        v.push(sc(&format!("singular {word}"), "singular", [s(word)]));
    }
    for (word, count) in [("apple", 0), ("apple", 1), ("apple", -1), ("apple", 2), ("apple", -2), ("child", 1)] {
        v.push(sc(&format!("plural {word} {count}"), "plural", [s(word), n(count)]));
    }
    v.push(sc("plural countable collection", "plural", [s("apple"), j("[1]")]));
    v.push(sc("plural countable empty", "plural", [s("apple"), j("[]")]));
    v.push(sc("plural prepend one", "plural", [s("apple"), n(1), b(true)]));
    v.push(sc("plural prepend big", "plural", [s("apple"), n(1_234_567), b(true)]));
    v.push(sc("plural prepend zero", "plural", [s("apple"), n(0), b(true)]));
    v
}
