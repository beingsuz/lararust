use crate::harness::{Case, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    let texts = ["''", "'a'", "'abc'", "'Hello, World!'", "'日本語'", "'café'", "'with space+plus'", "\"new\\nline\\ttab\"", "'a=b&c=d'", "'~-_.'", "'*()!\\'/'", "'%41%zz%4'", "'ünï'", "123", "null", "1.5", "true", "[]"];
    let mut out = Vec::new();
    for name in ["md5", "sha1", "crc32", "base64_encode", "bin2hex", "urlencode", "rawurlencode", "urldecode", "rawurldecode"] {
        out.extend(each(name, &texts));
    }
    for algo in ["md5", "sha1", "sha256", "sha512", "crc32b", "MD5", "SHA256", "nope", ""] {
        for data in ["''", "'abc'", "'The quick brown fox'", "'日本語'", "123"] {
            out.push(call("hash", &format!("'{algo}', {data}")));
        }
    }
    for algo in ["md5", "sha1", "sha256", "sha512", "crc32b", "nope"] {
        for (data, key) in [("''", "''"), ("'abc'", "'key'"), ("'The quick brown fox'", "'secret key longer than the block size of the hash algorithm used here, honest, it really is'"), ("'日本語'", "'k'")] {
            out.push(call("hash_hmac", &format!("'{algo}', {data}, {key}")));
        }
    }
    out.extend(each("base64_decode", &[
        "'YWJj'", "'YQ=='", "'YQ'", "'YWJjZA'", "'YW Jj'", "'YW*Jj'", "'YW*Jj', true", "'YQ', true", "'YQ==', true", "'YQ=', true", "'Y', true", "'Y'", "'====', true", "'YWJj====', true", "'!!!!'", "'!!!!', true", "''", "'SGVsbG8sIFdvcmxkIQ=='", "'5pel5pys6Kqe'",
        "\"YW\\nJj\", true", "'YQ==YQ==', true", "'YQ==YQ=='", "'-_-_'", "'YWJj', false", "'a'", "'YR=='", "'YWJjZA==', true", "'YWJjZA=', true",
    ]));
    out.extend(each("hex2bin", &["'616263'", "'6'", "'zz'", "''", "'41'", "'4A4b'"]));
    out.extend(each("http_build_query", &[
        "['a' => 1, 'b' => 'two']", "['a' => [1, 2, 3]]", "['a' => ['x' => 1, 'y' => ['z' => 2]]]", "['a' => null, 'b' => false, 'c' => true, 'd' => 0, 'e' => '', 'f' => 1.5]", "['a b' => 'c d', 'é' => 'ü']", "[1, 2, 3]", "[1, 2], 'p_'", "['a' => 1, 'b' => 2], '', ';'",
        "['a' => 'x y'], '', '&', PHP_QUERY_RFC3986", "['a' => 'x y~'], '', '&', PHP_QUERY_RFC1738", "[]", "['a' => []]", "['a' => [[1, 2], [3]]]", "['k' => 'a&b=c']", "['x' => 1e25, 'y' => -0.0, 'z' => 0.1]", "[5 => 'a', 'k' => ['q', 'r']], 'n'", "['a' => '%']", "'str'", "['a' => ['b' => null]]", "['a' => 1], null, '&amp;'",
    ]));
    out
}
