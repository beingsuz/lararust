use crate::harness::{Case, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    let texts = [
        "''", "'abc'", "'Hello World'", "'  padded  '", "'ÄÖÜ äöü'", "'日本語'", "'a-b_c d'", "\"tab\\there\\nnew\"",
        "'123'", "'MiXeD cAsE'", "0", "12.5", "true", "null", "[]", "[1]",
    ];
    let mut out = Vec::new();
    for name in ["strlen", "strtolower", "strtoupper", "ucfirst", "lcfirst", "ucwords", "addslashes", "nl2br", "trim", "ltrim", "rtrim"] {
        out.extend(each(name, &texts));
    }
    out.extend(each("strrev", &["''", "'abc'", "'Hello World'", "'  padded  '", "'123'", "12.5", "true", "null", "[]", "'a'"]));
    out.extend(each("ucwords", &["'hello-world foo_bar', '-'", "'a.b.c', '.'", "'x  y', ' '", "\"a\\tb\\nc\""]));
    out.extend(each("addslashes", &["\"O'Reilly \\\"q\\\" back\\\\slash\"", "\"nul\\0byte\""]));
    out.extend(each("nl2br", &["\"a\\nb\"", "\"a\\r\\nb\"", "\"a\\n\\rb\"", "\"a\\r\\rb\\n\\n\"", "\"x\\ny\", false"]));
    out.extend(each("trim", &[
        "'xxhixx', 'x'", "'abcba', 'a..b'", "'  a  ', ''", "\"\\0\\t x \\n\"", "'0012300', '0'", "'abc', 'a..'", "'[abc]', '[]'",
        "'hello', 'a..z'", "'ABC', 'a..z'", "'-a-', '-'",
    ]));
    out.extend(each("ltrim", &["'xxhixx', 'x'", "\"\\n\\n a\"", "'abc', 'a..b'"]));
    out.extend(each("rtrim", &["'xxhixx', 'x'", "\"a \\n\"", "'1.500', '0'", "'abc', 'b..c'"]));
    out.extend(each("substr", &[
        "'abcdef', 1", "'abcdef', -2", "'abcdef', 1, 3", "'abcdef', 1, -1", "'abcdef', -3, 2", "'abcdef', 10", "'abcdef', 6", "'abcdef', 0, 0",
        "'abcdef', -10, 2", "'abcdef', 2, -10", "'', 0", "'abc', 1, null", "'abcdef', '2'", "'abcdef', 'x'", "'日本語', 3, 3", "'abcdef', 1.9",
        "12345, 1, 2", "'abc', 3", "'abc', -3, -1", "[]", "'abc', []",
    ]));
    out.extend(each("str_repeat", &["'ab', 3", "'ab', 0", "'', 5", "'x', -1", "'-', 1", "5, 2", "'é', 2", "'a'"]));
    out.extend(each("str_contains", &["'abc', 'b'", "'abc', ''", "'', ''", "'abc', 'abcd'", "'ABC', 'b'", "'日本語', '本'", "123, 2", "'a', null"]));
    out.extend(each("str_starts_with", &["'abc', 'a'", "'abc', ''", "'abc', 'abcd'", "'', 'a'", "'Abc', 'a'"]));
    out.extend(each("str_ends_with", &["'abc', 'c'", "'abc', ''", "'abc', 'zabc'", "'', 'a'", "'abC', 'c'"]));
    out.extend(each("strpos", &[
        "'hello', 'l'", "'hello', 'l', 3", "'hello', 'l', 4", "'hello', 'z'", "'hello', ''", "'hello', '', 5", "'hello', 'l', -2", "'hello', 'l', -1",
        "'hello', 'h', 1", "'hello', 'l', 6", "'hello', 'l', -6", "'', 'a'", "'', ''", "'日本語', '語'", "'abc', 98", "'a,b', ','", "'hello', 'LL'",
    ]));
    out.extend(each("stripos", &["'HeLLo', 'l'", "'hello', 'LL'", "'hello', 'L', 3", "'hello', 'Z'", "'hello', 'L', 9", "'hello', ''"]));
    out.extend(each("strrpos", &[
        "'hello', 'l'", "'hello', 'l', 3", "'hello', 'l', -3", "'hello', 'l', -2", "'hello', 'z'", "'hello', ''", "'hello', 'l', 9", "'hello', 'o', -1",
        "'hello', 'he', -4", "'hello', 'lo', -2", "'hello', 'lo', -1", "'abcabc', 'abc', 1", "'hello', 'l', -9",
    ]));
    out.extend(each("str_pad", &[
        "'ab', 5", "'ab', 5, '*'", "'ab', 5, '*', STR_PAD_LEFT", "'ab', 6, 'xy', STR_PAD_BOTH", "'ab', 7, 'xy', STR_PAD_BOTH", "'ab', 1", "'ab', -3",
        "'ab', 5, ''", "'ab', 5, '-', 7", "5, 3, '0', STR_PAD_LEFT", "'', 3, 'abc'", "'abc', 8, '12345', STR_PAD_BOTH",
    ]));
    out.extend(each("str_split", &["'abcdef', 2", "'abcde', 2", "'abc'", "'', 3", "'abc', 5", "'abc', 0", "'abc', -1", "'a', 1"]));
    out.extend(each("implode", &[
        "', ', [1, 2, 3]", "'', ['a', 'b']", "',', []", "',', ['a']", "'-', [1.5, true, false, null, 'x']", "['a', 'b']", "[1, 2, 3]", "', ', ['k' => 'v', 'z' => 'w']",
        "'ab'", "',', 'str'", "', ', [[1], 2]", "[1, 2], ','",
    ]));
    out.extend(each("join", &["'+', [1, 2]", "['x', 'y']"]));
    out.extend(each("explode", &[
        "',', 'a,b,c'", "',', 'a,b,c', 2", "',', 'a,b,c', 1", "',', 'a,b,c', 0", "',', 'a,b,c', -1", "',', 'a,b,c', -3", "',', 'a,b,c', -5", "',', ''", "',', '', -1",
        "', ', 'a, b, c'", "',', ',a,,b,'", "'', 'abc'", "'ab', 'xabyabz'", "',', 'abc'", "'日', 'a日b日c'", "'1', 12131", "',', 'a,b', 100",
    ]));
    out.extend(each("strcmp", &[
        "'a', 'a'", "'a', 'b'", "'b', 'a'", "'abc', 'abd'", "'abc', 'ab'", "'', 'a'", "'A', 'a'", "'10', '9'", "'a', ''", "1, 1", "'é', 'e'",
    ]));
    out.extend(each("strcasecmp", &["'HELLO', 'hello'", "'a', 'B'", "'b', 'A'", "'abc', 'ABCD'", "'', ''", "'Z', 'a'"]));
    out.extend(each("wordwrap", &[
        "'The quick brown fox sat over the lazy dog', 15, \"\\n\", true", "'A very long woooooooooooord.', 8, \"\\n\", true", "'A very long woooooooooooord.', 8, \"\\n\", false",
        "'short', 20", "'The quick brown fox', 10", "'', 5", "'a b c d e f', 3, '|'", "'abc def', 0, '|'", "'abc def', 0, '|', true", "'abcdef', 3, '', true",
        "\"line one\\nline two is longer\", 8", "'word word word', 4, '<br>', true", "'  lead  spaces', 6", "'123456789', 3, '-', true", "'a  b', 1", "'ab cd ef', 2, '/'",
    ]));
    out.extend(each("str_replace", &[
        "'a', 'b', 'banana'", "['a', 'n'], ['1', '2'], 'banana'", "['a', 'n'], 'x', 'banana'", "['a', 'b'], ['1'], 'abab'", "'a', ['x'], 'banana'", "'', 'x', 'abc'",
        "'a', 'b', ['aa', 'ba', 'k' => 'ca']", "['a', 'b'], ['b', 'c'], 'ab'", "'a', '', 'banana'", "'ana', 'X', 'banana'", "'A', 'x', 'banana'", "1, 2, 'a1b1'", "'a', 'b', 12", "'a', 'b', [['a'], 'a']", "'é', 'e', 'café'",
        "'a', 'b', null", "[], 'x', 'abc'", "'x', 'y', ''", "'aa', 'a', 'aaaa'",
    ]));
    out.extend(each("str_ireplace", &["'A', 'x', 'banana'", "['A', 'N'], ['1', '2'], 'banana'", "'b', 'X', ['Abc', 'aBc']", "'', 'x', 'abc'", "'ANA', '-', 'banAna'"]));
    out.extend(each("htmlspecialchars", &[
        "'<a href=\"x\">T&C\\'s</a>'", "'a & b'", "'&amp; &lt; &#39; &#x27; &unknown;'", "'&amp; &lt;', ENT_QUOTES, 'UTF-8', false", "'&amp; & &bogus;', ENT_QUOTES, 'UTF-8', false",
        "'\"q\" \\'s\\'', ENT_NOQUOTES", "'\"q\" \\'s\\'', ENT_COMPAT", "'\"q\" \\'s\\'', ENT_QUOTES | ENT_HTML5", "'', ENT_QUOTES", "'日本 <b>'", "123", "null", "[]",
        "'&#xZZ; &#; &a1;', ENT_QUOTES, 'UTF-8', false",
    ]));
    out.extend(each("strip_tags", &[
        "'<p>Hello <b>World</b></p>'", "'a < b and c > d'", "'<a href=\"x>y\">link</a>'", "'<!-- c -->text'", "'<?php echo 1; ?>after'", "'1 <2 3'", "'<br/>x<br />y'",
        "'<p>Hello <b>World</b></p>', '<b>'", "'<p>Hello <b>World</b></p>', ['p']", "'<B>bold</B>', '<b>'", "'no tags'", "''", "'<script>alert(1)</script>x'", "'a<'", "'<<b>>x'",
    ]));
    out.extend(each("sprintf", &[
        "'%s', 'x'", "'%d', '12abc'", "'%d', 3.99", "'%d', -3.99", "'%5d|%-5d|%05d', 42, 42, 42", "'%05d', -42", "'%+d %+d', 5, -5", "'%x %X %o %b', 255, 255, 8, 5", "'%c', 65",
        "'%5.1f', 3.14159", "'%.3f', 2", "'%.0f', 2.5", "'%.0f', 3.5", "'%f', 1.5", "'%10.4f|', M_PI", "'%e', 1234.5678", "'%.2e', 0.000123", "'%E', 12345.678", "'%g', 0.00001234", "'%g', 123456789.0", "'%G', 1.5e-10",
        "'%s %s', 'a', 'b'", "'%2\\$s %1\\$s', 'a', 'b'", "'%1\\$s %1\\$s', 'a'", "'%%'", "'100%%'", "'%5s|%-5s|', 'ab', 'ab'", "\"%'*8s\", 'ab'", "\"%'010d\", 42", "'%.2s', 'abcdef'", "'%u', -1", "'%s', true", "'%s', null", "'%s', 1.0", "'%s', 0.1",
        "'%d', '9999999999999999999'", "'%s'", "'%d %d', 1", "'%z', 1", "'%', 1", "'%s', []", "'%.1f', 0.05", "'%.2f', 1.005", "'%.2f', 0.125", "'%.15f', 0.1", "'%5.2f%%', 45.678", "'%08.3f', -3.14159", "'%-8.2f|', 3.14159", "'%+.1f', 2.55", "'%1\\$d %2\\$d', 1, 2", "'%0\\$s', 1",
        "'%.3s|%5.1s|', 'abcdef', 'xyz'", "'%b', -1", "'%x', -255", "'%s', 1e25", "'%d', 1e25", "'%s', 123456789012345678", "'%f', 1e15", "'%.1f', -0.04", "'%5s', 'é'", "'%d', true", "'%s', 'a', 'extra'",
    ]));
    out.extend(each("vsprintf", &["'%s-%s', ['a', 'b']", "'%d', []", "'%2\\$s', ['a', 'b']", "'%s', 'str'", "'no placeholders', []", "'%s %s', [1]", "'%.1f', [1.25]"]));
    for value in ["0.5", "1.5", "2.5", "1.005", "-1.5", "1234.5", "0.125", "0.375", "99.995", "1e-5", "123456789.987654321", "-0.0001", "0.1 + 0.2"] {
        for spec in ["%d", "%.0f", "%.1f", "%.2f", "%.3f", "%e", "%.2e", "%g", "%10.3f", "%-10.2f|", "%+.1f", "%05.1f", "%s", "%5d", "%x"] {
            out.push(call("sprintf", &format!("'{spec}', {value}")));
        }
    }
    out.extend(each("number_format", &[
        "1234.5678", "1234.5678, 2", "1234.5678, 2, ',', '.'", "1234.5678, 2, '.', ''", "0.5", "1.5", "2.5", "-0.4", "-0.5", "-1234.567, 2", "1234567.891, 3, ' ', '_'", "0", "0, 2", "1000", "999.999, 2", "999.995, 2", "1.005, 2",
        "-1234.567, -2", "1234.5, -1", "12345678, -3", "1e15, 2", "1234.5678, 2, null, null", "'1234.5', 1", "'abc'", "null", "-0.0, 2", "0.129, 2", "1.0E+25", "123456789012345678", "1234.5678, 5", "-999.9996, 3", "0.0005, 3", "1.45, 1", "2.675, 2", "5.055, 2", "1234.5678, 2, '', ''", "1234.5678, 2, 'ab', 'cd'", "PHP_INT_MAX", "NAN", "INF", "-INF",
    ]));
    out
}
