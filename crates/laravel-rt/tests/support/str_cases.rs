use super::expr::*;

fn sc<const N: usize>(name: &str, method: &'static str, args: [Expr; N]) -> Case {
    case(name, st("Str", method, args))
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(casing());
    v.extend(slug_cases());
    v.extend(searching());
    v.extend(slicing());
    v.extend(editing());
    v.extend(padding_and_limits());
    v.extend(inflection());
    v.extend(predicates());
    v
}

fn casing() -> Vec<Case> {
    vec![
        sc("lower", "lower", [s("HeLLo WoRLD")]),
        sc("lower unicode", "lower", [s("ÀÉÎ ÕÜ")]),
        sc("upper", "upper", [s("hello wörld")]),
        sc("title", "title", [s("hello wORLD foo-bar")]),
        sc("title apostrophe", "title", [s("it's a 3rd o'clock-test")]),
        sc("title unicode", "title", [s("émile école")]),
        sc("title dots", "title", [s("foo.bar baz_qux")]),
        sc("ucfirst", "ucfirst", [s("hello world")]),
        sc("ucfirst unicode", "ucfirst", [s("élan")]),
        sc("ucfirst empty", "ucfirst", [s("")]),
        sc("lcfirst", "lcfirst", [s("Hello")]),
        sc("snake simple", "snake", [s("fooBar")]),
        sc("snake studly", "snake", [s("FooBarBaz")]),
        sc("snake spaces", "snake", [s("foo bar baz")]),
        sc("snake title spaces", "snake", [s("Foo Bar")]),
        sc("snake underscores", "snake", [s("foo_Bar")]),
        sc("snake already", "snake", [s("foo_bar")]),
        sc("snake delimiter", "snake", [s("fooBarBaz"), s("-")]),
        sc("snake acronym", "snake", [s("HTMLParser")]),
        sc("snake numbers", "snake", [s("version2Beta")]),
        sc("snake empty", "snake", [s("")]),
        sc("kebab", "kebab", [s("fooBarBaz")]),
        sc("kebab spaces", "kebab", [s("Foo Bar")]),
        sc("camel", "camel", [s("foo_bar_baz")]),
        sc("camel dashes", "camel", [s("foo-bar baz")]),
        sc("camel studly", "camel", [s("FooBar")]),
        sc("camel mixed", "camel", [s("foo__bar--baz")]),
        sc("studly", "studly", [s("foo_bar_baz")]),
        sc("studly spaces", "studly", [s("foo bar  baz")]),
        sc("studly dashes", "studly", [s("foo-bar")]),
        sc("studly unicode", "studly", [s("élan_vital")]),
        sc("headline snake", "headline", [s("foo_bar_baz")]),
        sc("headline studly", "headline", [s("FooBarBaz")]),
        sc("headline spaces", "headline", [s("hello  world foo")]),
        sc("headline dashes", "headline", [s("steve_jobs-apple")]),
        sc("headline single", "headline", [s("laravel")]),
        sc("headline email", "headline", [s("emailNotificationSent")]),
    ]
}

fn slug_cases() -> Vec<Case> {
    vec![
        sc("slug basic", "slug", [s("Hello World")]),
        sc("slug punctuation", "slug", [s("Hello, World! It's 2024.")]),
        sc("slug accents", "slug", [s("Crème Brûlée à la mode")]),
        sc("slug separator", "slug", [s("Hello World"), s("_")]),
        sc("slug underscores", "slug", [s("hello_world foo")]),
        sc("slug underscore sep dashes", "slug", [s("hello-world foo"), s("_")]),
        sc("slug at sign", "slug", [s("john@example.com")]),
        sc("slug multiple spaces", "slug", [s("  a   b  ")]),
        sc("slug numbers", "slug", [s("Version 2.0 Release")]),
        sc("slug german", "slug", [s("Über Größe"), s("-"), s("de")]),
        sc("slug cyrillic", "slug", [s("Привет мир")]),
        sc("slug empty", "slug", [s("")]),
        sc("slug symbols only", "slug", [s("!!!")]),
        sc("slug dashes", "slug", [s("--foo--bar--")]),
        sc("slug no language", "slug", [s("Hello Wörld"), s("-"), b(false)]),
        sc("slug dictionary", "slug", [s("a & b"), s("-"), s("en"), j(r#"{"&":"and"}"#)]),
        sc("slug dot separator", "slug", [s("foo bar baz"), s(".")]),
    ]
}

fn searching() -> Vec<Case> {
    vec![
        sc("contains yes", "contains", [s("Hello World"), s("World")]),
        sc("contains no", "contains", [s("Hello World"), s("world")]),
        sc("contains ignore case", "contains", [s("Hello World"), s("world"), b(true)]),
        sc("contains array", "contains", [s("Hello World"), j(r#"["x","Hello"]"#)]),
        sc("contains empty needle", "contains", [s("abc"), s("")]),
        sc("contains null haystack", "contains", [null(), s("a")]),
        sc("containsAll yes", "containsAll", [s("Hello World"), j(r#"["Hello","World"]"#)]),
        sc("containsAll no", "containsAll", [s("Hello World"), j(r#"["Hello","x"]"#)]),
        sc("containsAll empty", "containsAll", [s("abc"), j("[]")]),
        sc("startsWith", "startsWith", [s("Hello"), s("He")]),
        sc("startsWith array", "startsWith", [s("Hello"), j(r#"["x","He"]"#)]),
        sc("startsWith no", "startsWith", [s("Hello"), s("he")]),
        sc("startsWith empty", "startsWith", [s("Hello"), s("")]),
        sc("endsWith", "endsWith", [s("Hello"), s("lo")]),
        sc("endsWith array", "endsWith", [s("Hello"), j(r#"["x","lo"]"#)]),
        sc("endsWith no", "endsWith", [s("Hello"), s("LO")]),
        sc("after", "after", [s("This is my name"), s("This is")]),
        sc("after missing", "after", [s("abc"), s("x")]),
        sc("after empty", "after", [s("abc"), s("")]),
        sc("after first occurrence", "after", [s("a-b-c"), s("-")]),
        sc("afterLast", "afterLast", [s("App\\Http\\Controllers\\Controller"), s("\\")]),
        sc("afterLast missing", "afterLast", [s("abc"), s("x")]),
        sc("before", "before", [s("This is my name"), s("my name")]),
        sc("before missing", "before", [s("abc"), s("x")]),
        sc("before first", "before", [s("a-b-c"), s("-")]),
        sc("beforeLast", "beforeLast", [s("This is my name"), s("is")]),
        sc("beforeLast missing", "beforeLast", [s("abc"), s("x")]),
        sc("between", "between", [s("This is my name"), s("This"), s("name")]),
        sc("between nested", "between", [s("[a][b]"), s("["), s("]")]),
        sc("between empty", "between", [s("abc"), s(""), s("c")]),
        sc("betweenFirst", "betweenFirst", [s("[a][b]"), s("["), s("]")]),
    ]
}

fn slicing() -> Vec<Case> {
    vec![
        sc("substr", "substr", [s("Hello World"), n(6)]),
        sc("substr length", "substr", [s("Hello World"), n(0), n(5)]),
        sc("substr negative", "substr", [s("Hello World"), n(-5)]),
        sc("substr negative length", "substr", [s("Hello World"), n(0), n(-6)]),
        sc("substr unicode", "substr", [s("héllo wörld"), n(1), n(4)]),
        sc("substr beyond", "substr", [s("abc"), n(10)]),
        sc("length", "length", [s("hello")]),
        sc("length unicode", "length", [s("héllo wörld")]),
        sc("length empty", "length", [s("")]),
        sc("take", "take", [s("Hello"), n(2)]),
        sc("take negative", "take", [s("Hello"), n(-2)]),
        sc("limit short", "limit", [s("Hello"), n(10)]),
        sc("limit long", "limit", [s("The quick brown fox jumps"), n(10)]),
        sc("limit end", "limit", [s("The quick brown fox jumps"), n(10), s(" [more]")]),
        sc("limit trailing space", "limit", [s("The quick brown"), n(10)]),
        sc("limit preserve words", "limit", [s("The quick brown fox jumps"), n(12), s("..."), b(true)]),
        sc("limit preserve words boundary", "limit", [s("The quick brown fox"), n(9), s("..."), b(true)]),
        sc("limit unicode", "limit", [s("héllo wörld foo"), n(7)]),
        sc("limit cjk width", "limit", [s("日本語のテキスト"), n(6)]),
        sc("limit zero", "limit", [s("abc"), n(0)]),
        sc("limit default", "limit", [s("short")]),
        sc("words", "words", [s("Perfectly balanced, as all things should be."), n(3)]),
        sc("words end", "words", [s("Perfectly balanced, as all things should be."), n(3), s(" >>>")]),
        sc("words short", "words", [s("one two"), n(5)]),
        sc("words exact", "words", [s("one two"), n(2)]),
        sc("words leading space", "words", [s("  one two three"), n(2)]),
        sc("words trailing space", "words", [s("one two  "), n(5)]),
        sc("words newlines", "words", [s("one\ntwo\nthree"), n(2)]),
        sc("words empty", "words", [s(""), n(3)]),
        sc("charAt", "charAt", [s("hello"), n(1)]),
        sc("charAt out", "charAt", [s("hello"), n(9)]),
        sc("charAt negative", "charAt", [s("hello"), n(-1)]),
        sc("ucsplit", "ucsplit", [s("FooBarBaz")]),
        sc("wordCount", "wordCount", [s("Hello fine world")]),
        sc("position", "position", [s("héllo"), s("l")]),
        sc("substrCount", "substrCount", [s("aaa bbb aaa"), s("aaa")]),
    ]
}

fn editing() -> Vec<Case> {
    vec![
        sc("replace", "replace", [s("a"), s("b"), s("banana")]),
        sc("replace array search", "replace", [j(r#"["a","n"]"#), s("_"), s("banana")]),
        sc("replace array both", "replace", [j(r#"["a","n"]"#), j(r#"["1","2"]"#), s("banana")]),
        sc("replace case insensitive", "replace", [s("A"), s("x"), s("banana"), b(false)]),
        sc("replace subject array", "replace", [s("a"), s("o"), j(r#"["cat","bat"]"#)]),
        sc("replace empty search", "replace", [s(""), s("x"), s("abc")]),
        sc("replaceFirst", "replaceFirst", [s("the"), s("a"), s("the quick the")]),
        sc("replaceFirst missing", "replaceFirst", [s("zzz"), s("a"), s("abc")]),
        sc("replaceLast", "replaceLast", [s("the"), s("a"), s("the quick the")]),
        sc("replaceStart", "replaceStart", [s("Hello"), s("Bye"), s("Hello World")]),
        sc("replaceStart no", "replaceStart", [s("World"), s("Bye"), s("Hello World")]),
        sc("replaceEnd", "replaceEnd", [s("World"), s("There"), s("Hello World")]),
        sc("remove", "remove", [s("a"), s("banana")]),
        sc("remove array", "remove", [j(r#"["a","n"]"#), s("banana")]),
        sc("remove ci", "remove", [s("A"), s("banana"), b(false)]),
        sc("swap", "swap", [j(r#"{"Tacos":"Burritos","great":"fantastic"}"#), s("Tacos are great!")]),
        sc("padLeft", "padLeft", [s("5"), n(3), s("0")]),
        sc("padLeft default", "padLeft", [s("ab"), n(5)]),
        sc("padLeft multi", "padLeft", [s("ab"), n(7), s("xy")]),
        sc("padLeft noop", "padLeft", [s("abcdef"), n(3), s("0")]),
        sc("padRight", "padRight", [s("5"), n(3), s("0")]),
        sc("padRight multi", "padRight", [s("ab"), n(7), s("xy")]),
        sc("padRight unicode", "padRight", [s("é"), n(3), s("ö")]),
        sc("padBoth", "padBoth", [s("ab"), n(7), s("-")]),
        sc("padBoth even", "padBoth", [s("ab"), n(6), s("-")]),
        sc("mask", "mask", [s("taylor@example.com"), s("*"), n(3)]),
        sc("mask length", "mask", [s("taylor@example.com"), s("*"), n(3), n(4)]),
        sc("mask negative", "mask", [s("taylor@example.com"), s("*"), n(-12), n(5)]),
        sc("mask negative start", "mask", [s("taylor@example.com"), s("*"), n(-4)]),
        sc("mask beyond", "mask", [s("abc"), s("*"), n(10)]),
        sc("mask unicode", "mask", [s("héllo"), s("•"), n(1), n(3)]),
        sc("mask empty char", "mask", [s("abc"), s(""), n(1)]),
        sc("mask multi char", "mask", [s("abcdef"), s("xy"), n(1), n(2)]),
        sc("squish", "squish", [s("  laravel   framework  ")]),
        sc("squish tabs", "squish", [s("a\t\n b")]),
        sc("trim", "trim", [s("  hi  ")]),
        sc("trim chars", "trim", [s("xxhixx"), s("x")]),
        sc("trim range", "trim", [s("abchicba"), s("a..c")]),
        sc("ltrim", "ltrim", [s("  hi  ")]),
        sc("rtrim", "rtrim", [s("  hi  ")]),
        sc("rtrim chars", "rtrim", [s("hi!!"), s("!")]),
        sc("trim nbsp", "trim", [s("\u{a0}hi\u{a0}")]),
        sc("finish", "finish", [s("this/string"), s("/")]),
        sc("finish already", "finish", [s("this/string/"), s("/")]),
        sc("finish multiple", "finish", [s("this/string//"), s("/")]),
        sc("start", "start", [s("this/string"), s("/")]),
        sc("start already", "start", [s("/this/string"), s("/")]),
        sc("start multiple", "start", [s("//this/string"), s("/")]),
        sc("reverse", "reverse", [s("héllo")]),
        sc("repeat", "repeat", [s("ab"), n(3)]),
        sc("wrap", "wrap", [s("Laravel"), s("\"")]),
        sc("wrap after", "wrap", [s("Laravel"), s("<"), s(">")]),
        sc("unwrap", "unwrap", [s("\"Laravel\""), s("\"")]),
        sc("unwrap after", "unwrap", [s("<Laravel>"), s("<"), s(">")]),
        sc("numbers", "numbers", [s("(555) 123-4567")]),
        sc("deduplicate", "deduplicate", [s("hello   world    foo")]),
        sc("deduplicate char", "deduplicate", [s("a---b--c"), s("-")]),
        sc("chopStart", "chopStart", [s("https://laravel.com"), s("https://")]),
        sc("chopEnd", "chopEnd", [s("laravel.com/"), s("/")]),
        sc("chopStart array", "chopStart", [s("abc"), j(r#"["x","a"]"#)]),
        sc("toBase64", "toBase64", [s("Laravel")]),
        sc("fromBase64", "fromBase64", [s("TGFyYXZlbA==")]),
        sc("ascii", "ascii", [s("Ünïcödé")]),
        sc("match", "match", [s("/bar/"), s("foo bar baz")]),
        sc("match group", "match", [s("/foo (.*)/"), s("foo bar baz")]),
        sc("match none", "match", [s("/xyz/"), s("foo bar")]),
    ]
}

fn padding_and_limits() -> Vec<Case> {
    vec![
        sc("padLeft numeric int", "padLeft", [n(7), n(3), s("0")]),
        sc("limit preserve html", "limit", [s("<b>Hello</b> world again"), n(8), s("..."), b(true)]),
        sc("substr null length", "substr", [s("hello"), n(1), null()]),
        sc("after numeric", "after", [s("a1b1c"), s("1")]),
        sc("contains numeric needle", "contains", [s("abc123"), n(123)]),
        sc("replace numeric", "replace", [n(1), n(2), s("a1b1")]),
    ]
}

fn inflection() -> Vec<Case> {
    let plurals = [
        "child", "person", "man", "woman", "mouse", "tooth", "foot", "goose", "ox", "dog", "cat", "bus", "box", "church", "dish",
        "quiz", "city", "boy", "day", "baby", "leaf", "knife", "wolf", "life", "hero", "potato", "tomato", "photo", "piano",
        "criterion", "analysis", "thesis", "crisis", "datum", "medium", "bacterium", "fungus", "cactus", "radius", "status",
        "series", "species", "sheep", "fish", "deer", "news", "money", "equipment", "information", "software", "user", "post",
        "category", "company", "address", "class", "glass", "movie", "cookie", "axis", "index", "matrix", "vertex", "Apple",
        "BOX", "Child", "API", "syllabus", "virus", "alias", "campus", "hive", "wave", "fez", "bamboo", "kiss", "tax",
    ];
    let mut v = Vec::new();
    for word in plurals {
        v.push(case(&format!("plural {word}"), st("Str", "plural", [s(word)])));
    }
    let singulars = [
        "children", "people", "men", "women", "mice", "teeth", "feet", "geese", "oxen", "dogs", "cats", "buses", "boxes",
        "churches", "dishes", "quizzes", "cities", "boys", "days", "babies", "leaves", "knives", "wolves", "lives", "heroes",
        "potatoes", "tomatoes", "photos", "pianos", "criteria", "analyses", "theses", "crises", "data", "media", "bacteria",
        "fungi", "cacti", "radii", "statuses", "series", "species", "sheep", "fish", "news", "users", "posts", "categories",
        "companies", "addresses", "classes", "glasses", "movies", "cookies", "axes", "indices", "matrices", "Apples", "Children",
        "VIRUSES", "aliases", "campuses", "hives", "waves", "kisses", "taxes", "tests", "bus", "status",
    ];
    for word in singulars {
        v.push(case(&format!("singular {word}"), st("Str", "singular", [s(word)])));
    }
    v.push(sc("plural count one", "plural", [s("child"), n(1)]));
    v.push(sc("plural count zero", "plural", [s("child"), n(0)]));
    v.push(sc("plural count array", "plural", [s("child"), j("[1,2]")]));
    v.push(sc("plural prepend", "plural", [s("child"), n(5), b(true)]));
    v.push(sc("plural prepend thousands", "plural", [s("item"), n(1234), b(true)]));
    v.push(sc("plural trailing punctuation", "plural", [s("child!")]));
    v.push(sc("plural empty", "plural", [s("")]));
    v.push(sc("plural recommended", "plural", [s("recommended")]));
    v.push(sc("pluralStudly", "pluralStudly", [s("VerifiedHuman")]));
    v.push(sc("pluralStudly count", "pluralStudly", [s("UserFeedback"), n(1)]));
    v.push(sc("pluralStudly child", "pluralStudly", [s("MyChild")]));
    v
}

fn predicates() -> Vec<Case> {
    vec![
        sc("is exact", "is", [s("foo"), s("foo")]),
        sc("is wildcard", "is", [s("foo*"), s("foobar")]),
        sc("is wildcard mid", "is", [s("f*r"), s("foobar")]),
        sc("is no match", "is", [s("foo"), s("bar")]),
        sc("is star", "is", [s("*"), s("anything")]),
        sc("is array", "is", [j(r#"["a*","b*"]"#), s("bcd")]),
        sc("is ignore case", "is", [s("FOO*"), s("foobar"), b(true)]),
        sc("is path", "is", [s("admin/*/edit"), s("admin/users/edit")]),
        sc("is regexish chars", "is", [s("a.c"), s("abc")]),
        sc("isUuid valid", "isUuid", [s("a0a2a2d2-0b87-4a18-83f2-2529882be2de")]),
        sc("isUuid upper", "isUuid", [s("A0A2A2D2-0B87-4A18-83F2-2529882BE2DE")]),
        sc("isUuid invalid", "isUuid", [s("not-a-uuid")]),
        sc("isUuid no dashes", "isUuid", [s("a0a2a2d20b874a1883f22529882be2de")]),
        sc("isUuid int", "isUuid", [n(5)]),
        sc("isUlid valid", "isUlid", [s("01ARZ3NDEKTSV4RRFFQ69G5FAV")]),
        sc("isUlid invalid", "isUlid", [s("01ARZ3NDEKTSV4RRFFQ69G5FAU!")]),
        sc("isJson object", "isJson", [s(r#"{"a":1}"#)]),
        sc("isJson array", "isJson", [s("[1,2]")]),
        sc("isJson invalid", "isJson", [s("{a:1}")]),
        sc("isJson empty", "isJson", [s("")]),
        sc("isJson scalar", "isJson", [s("5")]),
        sc("isJson trailing comma", "isJson", [s("[1,2,]")]),
        sc("isAscii yes", "isAscii", [s("hello")]),
        sc("isAscii no", "isAscii", [s("héllo")]),
        sc("isMatch", "isMatch", [s("/^a.*z$/"), s("abcz")]),
        sc("isMatch no", "isMatch", [s("/^a.*z$/"), s("abc")]),
        sc("isMatch flags", "isMatch", [s("/ABC/i"), s("xabcx")]),
    ]
}
