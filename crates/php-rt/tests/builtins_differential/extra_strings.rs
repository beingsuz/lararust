use crate::harness::{Case, by_ref, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    out.extend(each("addcslashes", &[
        "'foo[bar]', 'A..Z'", "'zoo[bar]', 'a..f'", "'abc', ''", "'abc', 'b'", "\"a\\tb\\nc\", \"\\0..\\37\"", "'a.b', '.'", "'x\\\\y', '\\\\'",
        "\"line\\r\\nfeed\", \"\\r\\n\"", "'abc', 'z..a'", "'1234', '0..9'", "'', 'a'", "'a-b', '-'", "'Hello', 'A..Z'", "\"\\x07\\x08\\x0b\\x0c\", \"\\0..\\37\"", "123, 2",
        "[], 'a'", "'abc', []", "'abc'",
    ]));
    out.extend(each("count_chars", &[
        "'abca', 1", "'abca', 3", "'abca', 0", "'', 1", "'abc'", "'x', 2", "'abc', 5", "'abc', -1", "'a b', 1", "[]", "'日', 1",
    ]));
    out.extend(each("htmlentities", &[
        "'<a href=\"x\">T&C</a>'", "\"it's\"", "\"it's\", ENT_QUOTES", "\"it's\", ENT_NOQUOTES", "'café ñ ü'", "'© ® ™ € £'", "'日本'", "'&amp; &lt;', ENT_QUOTES, 'UTF-8', false",
        "'&amp; &lt;'", "'a & b'", "'', ENT_QUOTES", "'\"q\"', ENT_COMPAT", "'\"q\"', ENT_NOQUOTES", "'x', ENT_QUOTES, 'UTF-8'", "123", "'×÷'", "'«x»'", "'α β'",
    ]));
    out.extend(each("ip2long", &[
        "'192.168.1.1'", "'0.0.0.0'", "'255.255.255.255'", "'256.1.1.1'", "'1.2.3'", "'1.2.3.4.5'", "'a.b.c.d'", "''", "'01.2.3.4'", "'1.2.3.4 '", "' 1.2.3.4'", "'127.1'",
        "'::1'", "'1.2.3.-4'", "'1..2.3'", "'10.0.0.1'", "1",
    ]));
    out.extend(each("long2ip", &[
        "3232235777", "0", "4294967295", "-1", "4294967296", "2130706433", "'167772161'", "1.5", "'x'", "[]", "-3232235777", "65536",
    ]));
    out.extend(each("levenshtein", &[
        "'kitten', 'sitting'", "'', 'abc'", "'abc', ''", "'', ''", "'abc', 'abc'", "'a', 'b'", "'flaw', 'lawn'", "'kitten', 'sitting', 2, 3, 4", "'abc', '', 2, 3, 4", "'', 'abc', 2, 3, 4",
        "'book', 'back', 1, 5, 1", "'Saturday', 'Sunday'", "'日本', '日'", "123, 124", "'abc', 'cba', 1, 1, 1", "'ab', 'ba', 0, 0, 0", "'abc'",
    ]));
    out.extend(each("mb_strcut", &[
        "'日本語', 0, 4", "'日本語', 1, 4", "'日本語', 3", "'日本語', -3", "'日本語', 0, 100", "'日本語', 10", "'日本語', 0, -1", "'abc', 1, 1", "'abc', -1", "'abc', 0, 0", "'', 0",
        "'日本語', 4, 2", "'日本語', 2, 3", "'aé日', 1, 2", "'aé日', 1, 3", "'日本語', 0, 3, 'UTF-8'", "'abc', 1, 1, 'bogus'", "'abc', 1, null, 'UTF-8'", "'日本語', -4, 3", "'日本語', 9",
    ]));
    out.extend(each("mb_strimwidth", &[
        "'Hello World', 0, 10, '...'", "'Hello', 0, 10, '...'", "'Hello World', 6, 5", "'日本語テキスト', 0, 7, '…'", "'日本語', 0, 6", "'日本語', 0, 5", "'日本語', 0, 5, '..'",
        "'Hello', 0, 3", "'Hello', 0, 0", "'Hello', 2, 10", "'Hello', -3, 10", "'Hello', 0, -1", "'Hello', 0, -10", "'Hello', 10, 1", "'', 0, 5", "'abcdef', 0, 4, '…'",
        "'abcdef', 0, 6, '…'", "'abcdef', 0, 5, '…'", "'abcdef', 1, 3, '..'", "'abc', 0, 2, 'xyz'", "'ＡＢＣ', 0, 4", "'Ａbc', 0, 3, '.'", "'abc', 0, 5, '', 'UTF-8'", "'abc', 0, 5, '', 'zz'",
    ]));
    out.extend(each("str_word_count", &[
        "'Hello World again'", "'Hello fri3nd, you\\'re looking good today!', 1", "'Hello fri3nd, you\\'re looking good today!', 2", "'Hello fri3nd', 1, '0..9'", "'', 1", "'', 0", "' '", "'-a-b-', 1",
        "\"'quoted' word\", 1", "'a-b c-d', 1", "'a  b', 2", "'x', 3", "'x', -1", "'tab\\tsep', 1", "'123', 0", "'ab12cd', 1, '12'", "'Ünï cödé', 1", "'a_b', 1", "'a_b', 1, '_'", "123",
        "[]", "'one two', 1, ''", "'-lead', 1", "'trail-', 1", "'-', 1", "\"'\", 1",
    ]));
    out.extend(each("strcoll", &["'a', 'b'", "'b', 'a'", "'a', 'a'", "'abc', 'ab'", "'', 'a'", "'A', 'a'", "123, 12"]));
    out.extend(each("strspn", &[
        "'42 apples', '0123456789'", "'abcd', 'ab'", "'abcd', 'cd'", "'abcd', 'ab', 1", "'abcd', 'bc', 1, 2", "'abcd', 'bc', 1, 1", "'abcd', 'a', -4", "'abcd', 'd', -1", "'abcd', 'a', 5",
        "'abcd', 'a', 4", "'abcd', 'abcd', 0, -1", "'abcd', 'abcd', 0, -10", "'', 'a'", "'abc', ''", "'abc', 'a..c'", "'abc', 'abc', 1, 100", "'abc', 'a', 0, null", "123, 12", "[]",
    ]));
    out.extend(each("strcspn", &[
        "'abcd', 'cd'", "'abcd', 'x'", "'abcd', 'a'", "'abcd', 'cd', 1", "'abcd', 'd', 1, 2", "'abcd', 'x', -2", "'abcd', 'x', -5, 1", "'abcd', 'x', 9", "'', 'a'", "'abc', ''", "'a b', ' '",
        "'abcd', 'c', 0, -2", "'abcd', 'c', 0, -1", "'hello', 'l', 0, 3",
    ]));
    out.extend(each("strnatcmp", &[
        "'img12.png', 'img10.png'", "'img2.png', 'img10.png'", "'a', 'a'", "'a1', 'a01'", "'a01', 'a1'", "'a1', 'a2'", "'1.5', '1.10'", "'abc', 'abd'", "'', ''", "'', 'a'", "'a', ''", "'abc', 'ABC'",
        "'x 1', 'x  1'", "' a', 'a'", "'0001', '1'", "'1', '0001'", "'a0', 'a00'", "'file9', 'file10'", "'file10', 'file9'", "'a10b', 'a9b'", "'1.001', '1.002'", "'1.010', '1.002'",
        "'12abc', '12abd'", "'abc12', 'abc12'", "'abc', 'abcd'", "'abcd', 'abc'", "'0', '00'", "'00', '0'", "'a 5', 'a 10'", "'  5', '5'", "'x-1', 'x-2'", "'z', 'a1'", "5, 10", "'5', 10",
    ]));
    out.extend(each("strnatcasecmp", &[
        "'img12.png', 'IMG10.png'", "'A1', 'a2'", "'abc', 'ABC'", "'a10', 'A9'", "'', ''", "'Hello', 'hello'", "'File10', 'file9'", "'x', 'Y'", "'Z', 'y'", "'a01', 'A1'", "'ä', 'Ä'",
    ]));
    out.extend(each("strncmp", &[
        "'abc', 'abd', 3", "'abc', 'abd', 2", "'abc', 'ab', 3", "'abc', 'abc', 10", "'a', 'b', 1", "'b', 'a', 1", "'', '', 0", "'abc', 'xyz', 0", "'abc', 'abd', -1", "'abc', 'abcd', 4", "'abcd', 'abc', 4",
        "'Abc', 'abc', 3", "'', 'a', 1", "'a', '', 1", "123, 124, 2", "'abc', 'abd'", "'abc', 'abd', 1, 2", "'x', 'y', 'z'", "[], 'a', 1",
    ]));
    out.extend(each("strncasecmp", &[
        "'ABC', 'abd', 3", "'ABC', 'abc', 3", "'abc', 'ABD', 2", "'Hello', 'hELP', 4", "'Hello', 'hELP', 3", "'a', 'B', 1", "'B', 'a', 1", "'', '', 5", "'abc', 'abcd', 4", "'abc', 'ab', -1",
        "'abc', 'AB', 5", "'ÀB', 'àb', 2",
    ]));
    out.extend(each("strpbrk", &[
        "'This is a test', 'st'", "'This is a test', 'xyz'", "'abc', 'c'", "'abc', 'a'", "'', 'a'", "'abc', ''", "'abc', 'cb'", "'a.b', '.'", "'hello world', ' o'", "123, 2", "'abc', []",
    ]));
    out.extend(each("strrchr", &[
        "'a/b/c', '/'", "'abc', 'x'", "'abc', 'a'", "'a/b/c', '/b'", "'', 'a'", "'abc', ''", "'a.b.c', '.'", "'aaa', 'a'", "'abc', 'c'", "'abc', 98", "'path/to/file.txt', '.'",
    ]));
    out.extend(each("strstr", &[
        "'user@example.com', '@'", "'user@example.com', '@', true", "'abc', 'x'", "'abc', 'x', true", "'abc', ''", "'abc', '', true", "'', 'a'", "'', ''", "'abcabc', 'bc'", "'abcabc', 'bc', true",
        "'ABC', 'b'", "'abc', 'abcd'", "'日本語', '本'", "'日本語', '本', true", "'a-b', '-', 1", "'a-b', '-', 0", "12345, 34", "'abc', 98",
    ]));
    out.extend(each("strtr", &[
        "'Hi all', 'ai', 'eo'", "'abc', 'ab', 'x'", "'abc', 'a', 'xyz'", "'abc', '', 'x'", "'abc', 'a', ''", "'', 'a', 'b'", "'aabb', 'ab', 'ba'", "'Hi all, I said', ['Hi' => 'Hello', 'Hello' => 'x']",
        "'Hi all', ['Hi' => 'Hello', 'Hi a' => 'Bye']", "'abc', ['a' => 'b', 'b' => 'c']", "'abc', []", "'abc', ['' => 'x']", "'abc', ['abc' => '']", "'aaa', ['a' => 'b', 'aa' => 'c']", "'abc', ['x' => 'y']",
        "'12345', [1 => 'a', 23 => 'b']", "'abc', ['a' => 1, 'b' => 2.5]", "'abc', ['a' => true, 'b' => null]", "'abc', 'a'", "'abc', ['a' => 'b'], 'c'", "'abc', 'a', ['b']", "[], 'a', 'b'",
        "'a.b', ['.' => '-']", "'日本', ['日' => 'nichi']", "'<b>x</b>', ['<' => '&lt;', '>' => '&gt;']", "'abc', ['a' => ['x']]", "'cba', ['abc' => '1', 'cb' => '2']",
    ]));
    out.extend(each("substr_compare", &[
        "'abcde', 'bc', 1, 2", "'abcde', 'cd', 1, 2", "'abcde', 'BC', 1, 2, true", "'abcde', 'bc', 1, 3", "'abcde', 'cd', -3, 2", "'abcde', 'abc', 5", "'abcde', 'abc', 6", "'abcde', 'a', -10",
        "'abcde', 'bcd', 1", "'abcde', 'bcdx', 1", "'abcde', 'bc', 1, 0", "'abcde', 'bc', 1, -1", "'abcde', 'BCD', 1, null, true", "'', '', 0", "'abc', '', 0", "'abc', 'abc', 0, 10", "'abc', 'x', 0, 1",
        "'abcde', 'ab', 0, 5", "'Hello', 'hello', 0, 5, true", "'Hello', 'hello', 0", "'abc', 'abd', 0, 2", "'abc', 'abd', 0, 3", "'abc', 'a'", "'abc', 'b', 1, 1, 1", "'abcdef', 'def', -3", "'abcdef', 'deg', -3",
    ]));
    out.extend(each("substr_count", &[
        "'hello hello', 'll'", "'aaa', 'aa'", "'abc', 'x'", "'hello world', 'o', 5", "'hello world', 'o', 0, 5", "'hello world', 'o', -5", "'hello world', 'o', 3, -3", "'abc', ''", "'', 'a'", "'abc', 'a', 4",
        "'abc', 'a', -4", "'abc', 'a', 0, 10", "'abc', 'a', 0, -10", "'abc', 'a', 3", "'abc', 'a', 0, 0", "'aXbXc', 'X'", "'日本日本', '日'", "'abab', 'ab', 1", "'abab', 'ab', 1, 2", "'abab', 'ab', 2, 2",
        "123123, 12", "'a', 'a', null, null", "'ab', 'b', -1", "'ab', 'b', -1, 1", "'ab', 'b', -1, 2", "'abcabc', 'abc', 0, -3", "'abcabc', 'abc', 0, -4",
    ]));
    out.extend(each("substr_replace", &[
        "'Hello', 'J', 0, 1", "'Hello', 'J', 0, 0", "'Hello', 'XX', 1", "'Hello', 'XX', -2", "'Hello', 'XX', 1, -1", "'Hello', 'XX', -3, 2", "'Hello', 'XX', 10", "'Hello', 'XX', -10", "'Hello', 'XX', 2, 0",
        "'Hello', 'XX', 0, 100", "'Hello', 'XX', 0, -100", "'Hello', '', 1, 3", "'', 'abc', 0", "'abc', 'X', 3", "'abc', 'X', 3, 5", "'abc', 'X', 1, null", "'abc', ['X', 'Y'], 1, 1", "'abc', [], 1, 1",
        "['abc', 'def'], 'X', 1, 1", "['abc', 'def'], ['X', 'Y'], 1, 1", "['abc', 'def'], ['X'], 1, 1", "['abc', 'def'], 'X', [0, 1], [1, 2]", "['abc', 'def'], 'X', [0], [1]", "['abc', 'def'], 'X', 0, [1, 2]",
        "['abc', 'def'], 'X', [1]", "['a' => 'abc', 'b' => 'def'], 'X', 1, 1", "'abc', 'X', [1]", "'abc', 'X', 1, [1]", "[], 'X', 1", "['abc', 'def'], [], 1, 1", "123, 9, 1, 1", "'abc', 5, 1",
        "['abc', 'def'], 'X', [1, 2], null", "['abc', 'def'], ['A', 'B', 'C'], 0, 0", "['abc'], 'X', -1, -1",
    ]));
    out.extend(each("chr", &["65", "97", "0", "48", "256", "321", "32", "'65'", "65.7", "true", "null", "'x'", "[]", "126"]));
    out.extend(each("ord", &["'A'", "'a'", "''", "'abc'", "'0'", "' '", "65", "true", "null", "[]", "'é'", "\"\\0\"", "\"\\n\""]));
    out.extend(each("sscanf", &[
        "'age: 25 name: Bob', 'age: %d name: %s'", "'12 apples', '%d %s'", "'', '%d'", "'abc', '%d'", "'abc', '%s'", "'  42', '%d'", "'3.14', '%f'", "'1e3', '%f'", "'ff', '%x'", "'0xff', '%x'", "'0xff', '%i'",
        "'017', '%i'", "'17', '%o'", "'12 34', '%d %d'", "'12', '%d %d'", "'12abc', '%d%s'", "'hello world', '%s %s'", "'hello', '%3s'", "'hello', '%3c'", "'hello', '%c'", "'a,b', '%[^,],%s'", "'a1b2', '%[a-z]'",
        "'12 34', '%*d %d'", "'abc', '%n'", "'abc def', '%s%n'", "'100%', '%d%%'", "'x', '%d'", "'-5', '%d'", "'+5', '%d'", "'5 ', '%d'", "'12345', '%2d%3d'", "'-', '%d'", "'', '%s'", "'', ''", "'abc', ''",
        "'2020-01-15', '%d-%d-%d'", "'2020-01-15', '%4d-%2d-%2d'", "'12:34:56', '%d:%d:%d'", "'a b c', '%s %s %s'", "'a b', '%s %s %s'", "'  ', '%s'", "'9999999999999999999', '%d'", "'-3 -4', '%u %u'",
        "'1,5', '%d,%d'", "'1;5', '%d,%d'", "'Hello World', '%[A-Za-z]'", "'Hello World', '%[^ ]'", "'abc', '%[]'", "'abc', '%q'", "'abc', 'abc'", "'abd', 'abc%d'", "'ab', 'ab%d'", "'12', '%d%c'",
        "'1.5e2x', '%e%s'", "'.5', '%f'", "'5.', '%f'", "'-.5', '%f'", "'0b11', '%i'", "'08', '%i'", "'FF', '%X'", "'1 2', '%d %n'", "'x=5', 'x=%d'", "'x=5', 'y=%d'", "'x=', 'x=%d'", "'x', 'x=%d'",
    ]));
    out.extend(each("levenshtein", &["'ab', 'abc', 5, 1, 1", "'abc', 'ab', 1, 1, 5"]));
    out.extend([
        by_ref("settype", "'123abc'", "'int'"), by_ref("settype", "'12.5'", "'integer'"), by_ref("settype", "12.9", "'int'"), by_ref("settype", "'abc'", "'int'"), by_ref("settype", "true", "'int'"),
        by_ref("settype", "null", "'int'"), by_ref("settype", "[1]", "'int'"), by_ref("settype", "[]", "'int'"), by_ref("settype", "'1.5'", "'float'"), by_ref("settype", "'1.5x'", "'double'"),
        by_ref("settype", "7", "'float'"), by_ref("settype", "7", "'string'"), by_ref("settype", "7.5", "'string'"), by_ref("settype", "true", "'string'"), by_ref("settype", "false", "'string'"),
        by_ref("settype", "null", "'string'"), by_ref("settype", "[1]", "'string'"), by_ref("settype", "'0'", "'bool'"), by_ref("settype", "'a'", "'boolean'"), by_ref("settype", "[]", "'bool'"),
        by_ref("settype", "0.0", "'bool'"), by_ref("settype", "5", "'null'"), by_ref("settype", "5", "'array'"), by_ref("settype", "'a'", "'array'"), by_ref("settype", "null", "'array'"),
        by_ref("settype", "[1, 2]", "'array'"), by_ref("settype", "5", "'foo'"), by_ref("settype", "5", "'resource'"), by_ref("settype", "5", "'INT'"), by_ref("settype", "5", "'Float'"),
        by_ref("settype", "['a' => 1]", "'object'"), by_ref("settype", "null", "'object'"), by_ref("settype", "5", "'object'"), by_ref("settype", "'x'", "'object'"), by_ref("settype", "5", ""),
        by_ref("settype", "'0x1A'", "'int'"), by_ref("settype", "' 12'", "'int'"), by_ref("settype", "'1e3'", "'int'"), by_ref("settype", "1e20", "'int'"), by_ref("settype", "[0 => 'a', 'k' => 'b']", "'array'"),
    ]);
    out
}
