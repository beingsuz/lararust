use crate::harness::{Case, call, matches};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

const MATCH_PAIRS: &[(&str, &str)] = &[
    ("'/a/'", "'banana'"), ("'/x/'", "'banana'"), ("'/(a)(n)?/'", "'banana'"), ("'/(\\d+)-(\\d+)/'", "'tel 555-1234 ok'"), ("'/(?<year>\\d{4})-(?<month>\\d{2})/'", "'on 2024-05-17'"), ("'/^$/'", "''"), ("'/^\\s*$/'", "\"  \\n\""),
    ("'/(a)|(b)/'", "'b'"), ("'/(a)|(b)|(c)/'", "'a'"), ("'/(a)?(b)/'", "'b'"), ("'/(a)?b/'", "'b'"), ("'/(?:a|b)+/'", "'abba!'"), ("'/colou?r/i'", "'COLOR'"), ("'/^abc$/m'", "\"x\\nabc\\ny\""), ("'/a.c/s'", "\"a\\nc\""), ("'/a.c/'", "\"a\\nc\""),
    ("'/\\bfoo\\b/'", "'a foo b'"), ("'/\\w+@\\w+\\.com/'", "'mail bob@example.com now'"), ("'#^/api/(\\w+)/(\\d+)$#'", "'/api/users/42'"), ("'~a~'", "'cat'"), ("'{a+}'", "'caaat'"), ("'(a+)'", "'caaat'"), ("'[a+]'", "'caaat'"), ("'<a+>'", "'caaat'"),
    ("'/é+/u'", "'caféé!'"), ("'/\\p{L}+/u'", "'123 héllo wörld'"), ("'/./u'", "'日本'"), ("'/^.{2}$/u'", "'日本'"), ("'/\\d+/'", "'abc 123 def 456'"), ("'/(\\w)\\1/'", "'hello'"), ("'/(?=foo)f/'", "'foobar'"), ("'/(?<!x)y/'", "'xy zy'"), ("'/(?<=x)y/'", "'xy zy'"),
    ("'/a{2,3}/'", "'aaaa'"), ("'/a{2}/'", "'aaaa'"), ("'/a{,2}/'", "'a{,2}'"), ("'/a{/'", "'a{'"), ("'/[[:alpha:]]+/'", "'123abc456'"), ("'/[^a-c]+/'", "'abcdefabc'"), ("'/[\\d.]+/'", "'v1.2.3-beta'"), ("'/[a-z]+/i'", "'ABC'"), ("'/x*/'", "'abc'"), ("'/(?i)abc/'", "'ABC'"),
    ("'/a b c/x'", "'abc'"), ("'/a # comment\\n b/x'", "'ab'"), ("'/(?<a>x)(?<b>y)?/'", "'x'"), ("'/(\\d)(\\d)?(\\d)?/'", "'12'"), ("'/\\//'", "'a/b'"), ("'/^\\/path\\/(.+)$/'", "'/path/to/x'"), ("'/$/'", "\"abc\\n\""), ("'/abc$/'", "\"abc\\n\""), ("'/abc$/D'", "\"abc\\n\""), ("'/abc\\z/'", "\"abc\\n\""), ("'/abc\\Z/'", "\"abc\\n\""),
    ("'/\\s+/'", "\"a \\t\\nb\""), ("'/\\S+/'", "'  word  '"), ("'/\\D+/'", "'123abc456'"), ("'/\\W+/'", "'ab-- cd'"), ("'/\\h+/'", "\"a \\t b\""), ("'/\\R/'", "\"a\\r\\nb\""), ("'/./'", "''"), ("'/(.)(.)(.)(.)(.)(.)(.)(.)(.)(.)(.)/'", "'abcdefghijk'"), ("'/é/'", "'café'"), ("'/\\x41/'", "'A'"), ("'/\\e/'", "\"\\x1b\""),
    ("'/[\\]]/'", "'a]b'"), ("'/[]a]+/'", "'a]]a'"), ("'/[^]a]+/'", "'a]xyz'"), ("'/[a-]+/'", "'a-a'"), ("'/[[]/'", "'a[b'"), ("'/(?P<n>a)(?P=n)/'", "'aa'"), ("'/a|/'", "'b'"), ("'/(?:)/'", "'b'"), ("'/(a*)*/'", "'b'"), ("'/(a+)+$/'", "'aaaa'"),
    ("''", "'abc'"), ("'abc'", "'abc'"), ("'/abc'", "'abc'"), ("'/abc/z'", "'abc'"), ("'/(/'", "'abc'"), ("'/[/'", "'abc'"), ("'/*/'", "'abc'"), ("'1abc1'", "'abc'"), ("' /abc/'", "'abc'"), ("'/(?<n>a)(?<n>b)/'", "'ab'"),
];

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (pattern, subject) in MATCH_PAIRS {
        out.push(matches("preg_match", pattern, subject, ""));
    }
    for (pattern, subject) in &MATCH_PAIRS[..60] {
        out.push(matches("preg_match", pattern, subject, "PREG_OFFSET_CAPTURE"));
    }
    for (pattern, subject) in &MATCH_PAIRS[..30] {
        out.push(matches("preg_match", pattern, subject, "PREG_UNMATCHED_AS_NULL"));
        out.push(matches("preg_match_all", pattern, subject, ""));
        out.push(matches("preg_match_all", pattern, subject, "PREG_SET_ORDER"));
    }
    for (pattern, subject) in &MATCH_PAIRS[..20] {
        out.push(matches("preg_match_all", pattern, subject, "PREG_OFFSET_CAPTURE"));
        out.push(matches("preg_match_all", pattern, subject, "PREG_SET_ORDER | PREG_OFFSET_CAPTURE"));
        out.push(matches("preg_match_all", pattern, subject, "PREG_PATTERN_ORDER | PREG_UNMATCHED_AS_NULL"));
        out.push(matches("preg_match_all", pattern, subject, "PREG_SET_ORDER | PREG_UNMATCHED_AS_NULL"));
    }
    for (pattern, subject) in &MATCH_PAIRS[60..] {
        out.push(matches("preg_match_all", pattern, subject, ""));
    }
    out.push(matches("preg_match", "'/a/'", "'banana'", "0, 2"));
    out.push(matches("preg_match", "'/a/'", "'banana'", "0, -2"));
    out.push(matches("preg_match", "'/^a/'", "'banana'", "0, 1"));
    out.push(matches("preg_match", "'/a/'", "'banana'", "PREG_OFFSET_CAPTURE, 3"));
    out.push(matches("preg_match", "'/a/'", "'banana'", "0, 10"));
    out.push(matches("preg_match_all", "'/a/'", "'banana'", "PREG_PATTERN_ORDER, 2"));
    out.push(matches("preg_match_all", "'/(?<l>a)(n)?/'", "'banana'", "PREG_SET_ORDER"));
    out.push(matches("preg_match_all", "'/\\d/'", "'none'", ""));
    out.push(matches("preg_match_all", "'/\\d/'", "'none'", "PREG_SET_ORDER"));
    out.push(matches("preg_match_all", "'/(\\d)(x)?/'", "'none'", ""));
    out.push(matches("preg_match_all", "'/(\\d)(x)?/'", "'1 2x 3'", ""));
    out.push(matches("preg_match_all", "'/(\\d)(x)?/'", "'1 2x 3'", "PREG_SET_ORDER"));
    out.extend(each("preg_replace", &[
        "'/a/', 'b', 'banana'", "'/a/', 'b', 'banana', 2", "'/a/', 'b', 'banana', 0", "'/a/', 'b', 'banana', -1", "'/(a)(n)/', '[$2$1]', 'banana'", "'/(a)(n)/', '[\\\\2\\\\1]', 'banana'", "'/(a)(n)/', '[${2}${1}]', 'banana'", "'/(a)/', '$0$0', 'banana'", "'/a/', '$', 'banana'", "'/a/', '\\\\', 'banana'", "'/a/', '\\\\\\\\', 'banana'", "'/a/', '$5', 'banana'", "'/(a)/', '\\\\11', 'banana'", "'/(a)/', '$11', 'banana'", "'/(a)/', '${1}1', 'banana'", "'/(a)/', '${', 'banana'", "'/(a)/', '${1', 'banana'", "'/(a)/', '\\\\$1', 'banana'", "'/a/', '\\\\n', 'banana'",
        "'/\\s+/', ' ', \"a  b\\t\\nc\"", "'/^\\s+|\\s+$/', '', '  trim me  '", "'/x*/', '-', 'abc'", "'/x*/', '-', ''", "'/(?<w>\\w+)/', '<$1>', 'ab cd'", "'/é/u', 'e', 'café'", "'/./u', '.', '日本'", "'/[aeiou]/i', '*', 'Education'", "'/\\bcat\\b/', 'dog', 'cat concat cat'",
        "['/a/', '/b/'], ['1', '2'], 'aabb'", "['/a/', '/b/'], 'X', 'aabb'", "['/a/', '/b/'], ['1'], 'aabb'", "['/a/', '/1/'], ['1', '2'], 'aa'", "'/a/', ['1'], 'a'", "'/a/', 'b', ['aa', 'k' => 'ba', 'c']", "'/a/', 'b', []", "'/a/', 'b', 123", "'/a/', 'b', null", "'/(/', 'b', 'a'", "'bad', 'b', 'a'", "['/a/', 'bad'], 'x', 'a'", "'/a/', 'b', ['a', 'x']", "'/(a)|b/', '[$1]', 'ab'", "'/(?:)/', '-', 'ab'", "'/$/', '!', 'abc'", "'/^/m', '> ', \"a\\nb\"", "'/a/', 5, 'a'", "'/1/', 2.5, '1'",
        "'/(\\d+)/', '${1}0', 'a1b22'", "'/\\//', '-', 'a/b/c'", "'#/#', '-', 'a/b/c'", "'/a/i', 'x', 'AaAa'", "'/a/u', 'é', 'aa'", "'/\\$/', 'USD', 'a$b'", "'/\\d(?=px)/', 'N', '1px 2em 3px'", "'/(?<!\\d)\\d(?!\\d)/', 'D', '1 22 3'", "'~(\\w+) (\\w+)~', '$2 $1', 'hello world'",
    ]));
    out.extend(each("preg_replace_callback", &[
        "'/a/', @first_upper, 'banana'", "'/(a)(n)/', @bracket, 'banana'", "'/a/', @first_upper, 'banana', 2", "'/a/', @first_upper, 'banana', 0", "'/x/', @first_upper, 'banana'", "'/(a)|(b)/', @count_groups, 'ab'", "'/(a)?(b)/', @count_groups, 'b'", "'/(?<n>a)/', @count_groups, 'a'", "'/a/', @throws, 'a'", "'/a/', 'strtoupper', 'banana'", "['/a/', '/n/'], @first_upper, 'banana'", "'/a/', @first_upper, ['banana', 'k' => 'cab']", "'/\\d+/', @double_first, '1 22'", "'/(/', @first_upper, 'a'", "'/a/', 'nonexistent_fn', 'a'", "'/é/u', @first_upper, 'café'", "'/x*/', @first_upper, 'ab'",
    ]));
    out.extend(each("preg_split", &[
        "'/,/', 'a,b,c'", "'/,/', 'a,b,c', 2", "'/,/', 'a,b,c', -1", "'/,/', 'a,b,c', 0", "'/,/', 'a,b,c', 1", "'/,/', ',a,,b,'", "'/,/', ',a,,b,', -1, PREG_SPLIT_NO_EMPTY", "'/,/', ',a,,b,', 2, PREG_SPLIT_NO_EMPTY", "'/(,)/', 'a,b', -1, PREG_SPLIT_DELIM_CAPTURE", "'/(,)(;)?/', 'a,b', -1, PREG_SPLIT_DELIM_CAPTURE", "'/(,)/', 'a,b,c', 2, PREG_SPLIT_DELIM_CAPTURE", "'/,/', 'a,b', -1, PREG_SPLIT_OFFSET_CAPTURE", "'/,/', ',a', -1, PREG_SPLIT_OFFSET_CAPTURE | PREG_SPLIT_NO_EMPTY", "'/(,)/', 'a,b', -1, PREG_SPLIT_DELIM_CAPTURE | PREG_SPLIT_OFFSET_CAPTURE",
        "'//', 'abc'", "'//', 'abc', -1, PREG_SPLIT_NO_EMPTY", "'//', 'abc', 2", "'//u', '日本', -1, PREG_SPLIT_NO_EMPTY", "'/\\s*/', 'a b'", "'/\\d*/', 'ab1c'", "'/x*/', ''", "'/,/', ''", "'/,/', '', -1, PREG_SPLIT_NO_EMPTY", "'/[\\s,]+/', \"a, b  c,d\"", "'/\\R/', \"a\\r\\nb\\nc\"", "'/(?=[A-Z])/', 'helloWorldFoo'", "'/(?=[A-Z])/', 'helloWorldFoo', -1, PREG_SPLIT_NO_EMPTY", "'/(?<=,)/', 'a,b,c'", "'/-/', 'a-b-c', 2, PREG_SPLIT_OFFSET_CAPTURE", "'bad', 'abc'", "'/(/', 'abc'", "'/,/', 123", "'/ /', 'a b', 5", "'/,/', 'a,b', null", "'/,/', 'a,b,c', -1, 0", "'/(-)|(\\+)/', 'a-b+c', -1, PREG_SPLIT_DELIM_CAPTURE", "'/(-)|(\\+)/', 'a-b+c', -1, PREG_SPLIT_DELIM_CAPTURE | PREG_SPLIT_NO_EMPTY",
    ]));
    out.extend(each("preg_quote", &[
        "'Hello.World?'", "'a+b*c'", "'(x)[y]{z}'", "'^$|\\\\'", "'a/b', '/'", "'a#b'", "'a-b=c!d<e>f:g'", "'\\0'", "'', '/'", "'日本.語'", "'a~b', '~'", "'a/b', '#'", "'a.b', '.'", "'1+1=2'", "'x@y', '@'", "123", "null", "'a b'", "'%&'", "'a\\'b', '\\''", "'abc', 'ab'",
    ]));
    out
}
