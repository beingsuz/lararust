use crate::harness::{Case, call};

const SAMPLES: &[&str] = &[
    r#"'café'"#,
    r#"'日本語 abc'"#,
    r#"'Привет мир'"#,
    r#"'€ ‚ „ … † ‡ ˆ ‰ Š “ ” ‘ ’ — – ™ ©'"#,
    r#"'ß ẞ ﬁ Ω ñ ç Ø æ Œ ÿ ĳ Ł ł Đ đ ı İ'"#,
    r#"'ÀÖñçØæŒÿ ½ ¼ ¾ µ ¢ £ ¥ § ¶ « » ¿ ¡ ° ± × ÷ ®'"#,
    r#"'😀 emoji 👨‍👩‍👧'"#,
    r#"'Ąą Łł Žž Őő'"#,
    r#"'Αβγ Ωμέγα'"#,
    r#"''"#,
    r#"'plain ascii'"#,
    r#""a\0b""#,
    r#""e\xCC\x81""#,
];

const INVALID: &[&str] = &[
    r#""a\xffb""#,
    r#""\xE3\x81""#,
    r#""ab\xE3\x81""#,
    r#""\xE3\x81x""#,
    r#""\xC0\x80""#,
    r#""\xED\xA0\x80""#,
    r#""\xff""#,
    r#""\xF0\x9F\x98""#,
];

const TARGETS: &[&str] = &[
    "UTF-8", "ASCII", "US-ASCII", "ISO-8859-1", "LATIN1", "ISO-8859-2", "ISO-8859-5", "ISO-8859-7", "ISO-8859-9", "ISO-8859-15", "ISO-8859-16", "CP1252", "WINDOWS-1252", "windows-1252", "CP1251", "CP866", "CP850", "KOI8-R", "KOI8-U", "UTF-16", "UTF-16LE", "UTF-16BE", "UCS-2", "UCS-2LE",
    "UCS-2BE", "UTF-32", "UTF-32LE", "UTF-32BE", "UCS-4", "UCS-4LE", "UCS-4BE", "utf8", "UTF8", "L1", "ISO_8859-1", "ISO8859-1", "ISO-8859-1//", "ISO-8859-1//FOO", "", "ARMSCII-8", "WINDOWS-1254", "CP1254", "ISO-8859-3", "ISO-8859-4", "ISO-8859-13", "ISO-8859-14", "LATIN-1", "nope", "8bit", "binary", "BASE64",
];

fn q(s: &str) -> String {
    format!("'{s}'")
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for text in SAMPLES {
        for to in TARGETS {
            out.push(call("iconv", &format!("'UTF-8', {}, {text}", q(to))));
        }
        for suffix in ["//TRANSLIT", "//IGNORE", "//TRANSLIT//IGNORE", "//IGNORE//TRANSLIT", "//translit", "//ignore", "//Translit//IGNORE", "//FOO//IGNORE", "//IGNORE//FOO", "//IGNORE//IGNORE", "//FOO", "/IGNORE", "// IGNORE", "//IGNOREX"] {
            for to in ["ASCII", "ISO-8859-1", "ISO-8859-15", "CP1252", "UTF-8", "ISO-8859-5", "UTF-16LE", "KOI8-R", "ISO-8859-2"] {
                out.push(call("iconv", &format!("'UTF-8', '{to}{suffix}', {text}")));
            }
        }
    }
    for text in INVALID {
        for to in ["UTF-8", "ASCII", "ISO-8859-1", "UTF-16LE", "UTF-8//IGNORE", "ASCII//IGNORE", "ASCII//TRANSLIT", "ASCII//TRANSLIT//IGNORE", "ISO-8859-1//IGNORE", "UTF-16//IGNORE", "UTF-8//TRANSLIT", "nope"] {
            out.push(call("iconv", &format!("'UTF-8', {}, {text}", q(to))));
        }
        out.push(call("iconv", &format!("'UTF-8//IGNORE', 'UTF-16LE', {text}")));
        out.push(call("iconv", &format!("'UTF-8//TRANSLIT', 'UTF-8', {text}")));
    }
    let raws = [
        r#""caf\xe9""#, r#""\x80\x81\x82\x9f\xa0""#, r#""\xa4\xa5\xc4""#, r#""\xff\xfea\0b\0""#, r#""\xfe\xff\0a\0b""#, r#""a\0b\0""#, r#""\0a\0b""#, r#""\xd8\x3d\xde\x00""#, r#""\xd8\x3d""#, r#""\0\0\0a""#, r#""a\0\0\0""#, r#""\xff\xfe\0\0a\0\0\0""#, r#""\0\0\xfe\xff\0\0\0a""#,
        r#""a\0b""#, r#""\0\0\0""#, r#""\xff\xff\xff\xff""#, r#""\0\x11\0\0""#, r#""\0\0\xd8\0""#, r#""\xd0\xd2\xc9\xd7\xc5\xd4""#, r#""\xcf\xf0\xe8\xe2\xe5\xf2""#,
    ];
    let sources = [
        "UTF-8", "ASCII", "ISO-8859-1", "latin1", "ISO-8859-15", "ISO-8859-2", "ISO-8859-5", "CP1252", "WINDOWS-1252", "CP1251", "CP866", "KOI8-R", "UTF-16", "UTF-16LE", "UTF-16BE", "UCS-2", "UCS-2LE", "UCS-2BE", "UTF-32", "UTF-32LE", "UTF-32BE", "UCS-4", "UCS-4LE", "UCS-4BE", "", "nope", "8bit",
    ];
    for raw in raws {
        for from in sources {
            out.push(call("iconv", &format!("{}, 'UTF-8', {raw}", q(from))));
        }
        for from in ["UTF-16", "UTF-32", "UCS-2", "UCS-4"] {
            for to in ["UTF-8//IGNORE", "ASCII//TRANSLIT", "ISO-8859-1"] {
                out.push(call("iconv", &format!("'{from}', '{to}', {raw}")));
            }
        }
    }
    for raw in [r#""\x80\x81\x8d\x8f\x90\x9d\x9f""#, r#""\x80\x9f""#] {
        for to in ["UTF-8", "UTF-8//IGNORE"] {
            out.push(call("iconv", &format!("'CP1252', '{to}', {raw}")));
        }
    }
    for text in ["'\u{80}\u{81}\u{8d}\u{9f}'", "'€'", "'\u{152}'"] {
        for to in ["CP1252", "CP1252//IGNORE", "CP1252//TRANSLIT", "ISO-8859-1", "ISO-8859-15"] {
            out.push(call("iconv", &format!("'UTF-8', '{to}', {text}")));
        }
    }
    out.push(call("iconv", "'UTF-8', 'UTF-8', 'abc'"));
    out.push(call("iconv", "'UTF-8', 'UTF-8'"));
    out.push(call("iconv", "'UTF-8'"));
    out.push(call("iconv", "'UTF-8', 'UTF-8', []"));
    out.push(call("iconv", "'UTF-8', 'UTF-8', 123"));
    out.push(call("iconv", "'UTF-8', 'UTF-8', null"));
    out.push(call("iconv", "[], 'UTF-8', 'a'"));
    out.push(call("iconv", "'nope', 'UTF-8', ''"));
    out.push(call("iconv", "'UTF-8', 'nope', ''"));
    out.push(call("iconv", "'', '', ''"));
    out.push(call("iconv", "'x', 'UTF-8', 'abc'"));
    out.push(call("iconv", &format!("'{}', 'UTF-8', 'abc'", "a".repeat(64))));
    out.push(call("iconv", &format!("'{}', 'UTF-8', 'abc'", "a".repeat(63))));
    out.push(call("iconv", &format!("'UTF-8', '{}', 'abc'", "a".repeat(64))));
    for text in SAMPLES.iter().chain(INVALID.iter()) {
        out.push(call("iconv_strlen", text));
        for enc in ["null", "'UTF-8'", "'ISO-8859-1'", "'ASCII'", "'UTF-16LE'", "'UTF-16'", "'UCS-2'", "'UTF-32'", "'UCS-4'", "'CP1252'", "'KOI8-R'", "'nope'", "''", "'8bit'"] {
            out.push(call("iconv_strlen", &format!("{text}, {enc}")));
        }
    }
    out.push(call("iconv_strlen", "[]"));
    out.push(call("iconv_strlen", "123"));
    out.push(call("iconv_strlen", ""));
    out.push(call("iconv_strlen", "'a', 'UTF-8', 1"));
    for text in ["'日本語abc'", "'abc'", "''", "'😀a😀'", "'Привет'", r#""a\xffb""#, r#""ab\xE3\x81""#] {
        for range in ["0", "1", "1, 3", "-3", "1, -1", "-100, 2", "100", "3", "0, 0", "0, null", "-1, -1", "2, -100", "2, 100", "-2, 1", "0, 10", "1, 1, 'UTF-8'", "0, 2, 'ISO-8859-1'", "0, 2, 'UTF-16LE'", "1, 2, 'nope'", "1, 2, null", "0, null, 'UTF-8'"] {
            out.push(call("iconv_substr", &format!("{text}, {range}")));
        }
    }
    out.push(call("iconv_substr", "'a'"));
    out.push(call("iconv_substr", "[], 0"));
    out.push(call("iconv_substr", "'abc', 'x'"));
    out.push(call("iconv_substr", "'abc', 0, 'x'"));
    let pairs = [
        ("'日本語日本'", "'本'"),
        ("'日本語日本'", "'日本'"),
        ("'abcabc'", "'bc'"),
        ("'abcabc'", "''"),
        ("''", "'a'"),
        ("''", "''"),
        ("'abc'", "'abcd'"),
        ("'aaaa'", "'aa'"),
        ("'aabaabaaab'", "'aaab'"),
        ("'aéb'", "'b'"),
        ("'😀a😀'", "'😀'"),
        (r#""a\xffb""#, "'b'"),
        (r#""a\xffb""#, "'a'"),
        ("'abc'", r#""\xff""#),
        ("'abc'", "'x'"),
    ];
    for name in ["iconv_strpos", "iconv_strrpos"] {
        for (h, n) in pairs {
            out.push(call(name, &format!("{h}, {n}")));
            out.push(call(name, &format!("{h}, {n}, 'UTF-8'")));
            out.push(call(name, &format!("{h}, {n}, 'nope'")));
            out.push(call(name, &format!("{h}, {n}, 'ISO-8859-1'")));
        }
    }
    for (h, n) in pairs {
        for off in ["0", "1", "2", "3", "4", "5", "6", "7", "-1", "-2", "-3", "-5", "-6", "-7", "-100", "100"] {
            out.push(call("iconv_strpos", &format!("{h}, {n}, {off}")));
            out.push(call("iconv_strpos", &format!("{h}, {n}, {off}, 'UTF-8'")));
        }
    }
    out.push(call("iconv_strpos", "'abc'"));
    out.push(call("iconv_strpos", "'abc', 'b', 'x'"));
    out.push(call("iconv_strpos", "[], 'b'"));
    out.push(call("iconv_strrpos", "'abc'"));
    out.push(call("iconv_strrpos", "'abc', 'b', 'UTF-8', 1"));
    out
}
