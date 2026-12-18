use crate::harness::{Case, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

fn filter(filter: &str, values: &[&str], extra: &str) -> Vec<Case> {
    let tail = if extra.is_empty() { String::new() } else { format!(", {extra}") };
    values.iter().map(|v| call("filter_var", &format!("{v}, {filter}{tail}"))).collect()
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let ints = [
        "'123'", "'-123'", "'+123'", "'0'", "'-0'", "'+0'", "'007'", "'00'", "' 12 '", "'12 3'", "'1.5'", "'1e3'", "''", "' '", "'abc'", "'12abc'", "'0x1A'", "'0755'", "'9223372036854775807'", "'9223372036854775808'",
        "'-9223372036854775808'", "'-9223372036854775809'", "123", "-5", "0", "1.0", "1.5", "true", "false", "null", "[]", "[1]", "'1_000'", "'١٢٣'", "\"12\\n\"", "\"\\t12\"", "'- 1'", "'--1'", "'+-1'", "'0b11'", "'1,000'",
    ];
    out.extend(filter("FILTER_VALIDATE_INT", &ints, ""));
    out.extend(filter("FILTER_VALIDATE_INT", &ints, "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'0x1A'", "'0X1a'", "'0x'", "'0xG'", "'1A'", "'0'", "'0xffffffffffffffff'", "'0x7fffffffffffffff'"], "FILTER_FLAG_ALLOW_HEX"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'0755'", "'0o17'", "'0O17'", "'089'", "'0'", "'0o'", "'00'", "'0778'", "'01777777777777777777777'", "'0x1A'"], "FILTER_FLAG_ALLOW_OCTAL"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'0x1A'", "'0755'", "'12'", "'0'"], "FILTER_FLAG_ALLOW_HEX | FILTER_FLAG_ALLOW_OCTAL"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'5'", "'0'", "'10'", "'11'", "'-1'", "'abc'", "'1'"], "['options' => ['min_range' => 1, 'max_range' => 10]]"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'5'", "'abc'", "''", "'11'"], "['options' => ['default' => 42, 'min_range' => 1, 'max_range' => 10]]"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'5'", "'abc'", "'11'"], "['options' => ['default' => 42, 'max_range' => 10], 'flags' => FILTER_NULL_ON_FAILURE]"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'-5'", "'-6'", "'5'"], "['options' => ['min_range' => -5]]"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'1'", "['1', 'x', '3']", "[['1']]", "'1'"], "FILTER_REQUIRE_ARRAY"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'1'", "['1', 'x', '3']", "[['1', ['2']]]", "[]"], "FILTER_FORCE_ARRAY"));
    out.extend(filter("FILTER_VALIDATE_INT", &["['1']", "'1'"], "['flags' => FILTER_REQUIRE_ARRAY | FILTER_NULL_ON_FAILURE]"));
    out.extend(filter("FILTER_VALIDATE_INT", &["['1']", "'1'"], "0"));
    out.extend(filter("FILTER_VALIDATE_INT", &["'1'"], "null"));

    let bools = [
        "'1'", "'0'", "'true'", "'false'", "'TRUE'", "'False'", "'on'", "'off'", "'ON'", "'yes'", "'no'", "'YES'", "'No'", "''", "' '", "' true '", "'maybe'", "'2'", "'-1'", "'01'", "'t'", "'y'", "'n'", "true", "false", "null", "1", "0", "2",
        "1.0", "0.0", "[]", "['1']", "'tru'", "'truee'",
    ];
    out.extend(filter("FILTER_VALIDATE_BOOLEAN", &bools, ""));
    out.extend(filter("FILTER_VALIDATE_BOOLEAN", &bools, "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_BOOL", &["'yes'", "'x'"], "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_BOOLEAN", &["'x'", "'no'", "'yes'"], "['options' => ['default' => 'D']]"));
    out.extend(filter("FILTER_VALIDATE_BOOLEAN", &["'x'", "'no'", "'yes'"], "['options' => ['default' => 'D'], 'flags' => FILTER_NULL_ON_FAILURE]"));

    let floats = [
        "'1.5'", "'1'", "'-1.5'", "'+1.5'", "'.5'", "'5.'", "'.'", "'1e3'", "'1E3'", "'1e'", "'1e+3'", "'1e-3'", "'1.5e3'", "'abc'", "''", "' '", "' 1.5 '", "'1,5'", "'1,000.5'", "'1.000,5'", "'1 000'", "'0'", "'0.0'", "'-0'", "'00.5'",
        "'1.5.5'", "'1..5'", "'--1'", "'1e400'", "'1e-400'", "'0e0'", "1.5", "1", "0", "true", "false", "null", "[]", "'INF'", "'NAN'", "'0x1A'", "'1_0'", "'٣'", "'12345678901234567890'", "'1.7976931348623157e308'",
    ];
    out.extend(filter("FILTER_VALIDATE_FLOAT", &floats, ""));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &floats, "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'1,000'", "'1,000.5'", "'1,00'", "'10,000,000'", "'1,0000'", "',1'", "'1,'", "'1.000'", "'1,000,'", "'12,345.67'", "'123,456'", "'1234,567'", "'1.000.000'", "'1,000e3'"], "FILTER_FLAG_ALLOW_THOUSAND"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'1,5'", "'1.5'", "'1,000,5'", "'1,5e2'"], "['options' => ['decimal' => ',']]"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'1.000,5'", "'1 000,5'", "'1.000'"], "['options' => ['decimal' => ','], 'flags' => FILTER_FLAG_ALLOW_THOUSAND]"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'1,5'"], "['options' => ['decimal' => ',,']]"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'1.5'", "'0.5'", "'2.5'", "'abc'", "'1'", "'2'"], "['options' => ['min_range' => 1, 'max_range' => 2]]"));
    out.extend(filter("FILTER_VALIDATE_FLOAT", &["'abc'", "'1.5'"], "['options' => ['default' => 9.5]]"));

    let emails = [
        "'user@example.com'", "'user.name+tag@example.co.uk'", "'user@localhost'", "'user@'", "'@example.com'", "'user'", "''", "'user@exam ple.com'", "'user@@example.com'", "'a@b.c'", "'a@b.cd'", "'a@b.c1'", "'a@1.com'", "'a@-b.com'", "'a@b-.com'",
        "'a@b..com'", "'.a@b.com'", "'a.@b.com'", "'a..b@c.com'", "'\"quoted\"@example.com'", "'\"with space\"@example.com'", "'\"a\\\\\"b\"@example.com'", "'user@[127.0.0.1]'", "'user@[IPv6:::1]'", "'user@[999.0.0.1]'",
        "'USER@EXAMPLE.COM'", "'us_er@exa-mple.com'", "'us!er@example.com'", "'us#er@example.com'", "'us%er@example.com'", "'us(er@example.com'", "'us,er@example.com'", "'us;er@example.com'", "'us<er@example.com'",
        "'üser@example.com'", "'user@exämple.com'", "'user@xn--exmple-cua.com'", "'user@example.com.'", "'user@.example.com'", "'user@example.c'", "'user@example.123'", "'user@example.c-m'", "'user@a.b.c.d.e.f'", "'very.long.local.part.that.is.fine@example.com'",
        "'12345@example.com'", "'a@b.co m'", "\"a@b.com\\n\"", "' a@b.com'", "123", "null", "true", "[]", "'a@b.museum'", "'a@sub.domain.example.org'", "'a+b@c.io'", "'a=b@c.io'", "'a?b@c.io'", "'a/b@c.io'", "'a|b@c.io'", "'a{b}@c.io'", "'a~b@c.io'", "'a^b@c.io'", "\"a'b@c.io\"",
        "'a`b@c.io'", "'a*b@c.io'", "'a&b@c.io'", "'a$b@c.io'", "'a-b@c.io'", "'a:b@c.io'", "'a\\\\b@c.io'", "'a b@c.io'", "'a@b_c.io'", "'a@b.c_d'",
    ];
    out.extend(filter("FILTER_VALIDATE_EMAIL", &emails, ""));
    out.extend(filter("FILTER_VALIDATE_EMAIL", &["'üser@example.com'", "'user@exämple.com'", "'用户@example.com'", "'a@b.com'"], "FILTER_FLAG_EMAIL_UNICODE"));
    out.extend(filter("FILTER_VALIDATE_EMAIL", &["'bad'", "'a@b.com'"], "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_EMAIL", &["'bad'", "'a@b.com'"], "['options' => ['default' => 'none']]"));

    let urls = [
        "'http://example.com'", "'https://example.com/path?x=1#frag'", "'http://example.com:8080/'", "'ftp://ftp.example.com/file.txt'", "'example.com'", "'//example.com'", "'/path/only'", "'http://'", "'http:///path'", "'http://localhost'",
        "'http://a'", "'http://-a.com'", "'http://a-.com'", "'http://a_b.com'", "'http://a.com.'", "'http://[::1]/'", "'http://[::1]:80/'", "'http://[zzz]/'", "'http://192.168.1.1/'", "'http://user:pass@host.com/'", "'http://user@host.com/'",
        "'http://us er@host.com/'", "'http://user:pa ss@host.com/'", "'http://host.com/with space'", "'http://host.com/ü'", "'mailto:user@example.com'", "'mailto:'", "'news:comp.lang.php'", "'file:///etc/passwd'", "'file://host/path'", "'urn:isbn:123'",
        "'javascript:alert(1)'", "'data:text/plain,hi'", "'http://exa mple.com'", "'http://example.com/a|b'", "'http://example.com/{x}'", "'http://example.com/\\\\'", "'HTTP://EXAMPLE.COM'", "'tel:+123'", "'http://a.b/c?d=e&f=g'", "''", "'http:example.com'",
        "'http://example.com:99999/'", "'http://example.com:abc/'", "'http://example.com#frag'", "'http://example.com?q'", "'http://münchen.de'", "'http://xn--mnchen-3ya.de'", "'git+ssh://git@github.com/x.git'", "'x://y'", "'1://a'", "'a1://b'", "'http://exa..mple.com'",
        "'http://123.com'", "'http://a.1'", "'https://example.com:443'", "'ssh://user@host:22'", "'ldap://[::1]'", "'http://%41.com'", "'http://example.com/%'", "'http://example.com/%zz'", "'http://u%40:p@h.com'", "'http://u:p:q@h.com'", "'http://h.com@evil.com'", "123", "null", "[]",
    ];
    out.extend(filter("FILTER_VALIDATE_URL", &urls, ""));
    out.extend(filter("FILTER_VALIDATE_URL", &["'http://example.com'", "'http://example.com/'", "'http://example.com/p'", "'mailto:a@b.c'", "'http://example.com?x'", "'http://example.com/?x'"], "FILTER_FLAG_PATH_REQUIRED"));
    out.extend(filter("FILTER_VALIDATE_URL", &["'http://example.com'", "'http://example.com/'", "'http://example.com/?x=1'", "'http://example.com?x=1'", "'http://example.com/?'"], "FILTER_FLAG_QUERY_REQUIRED"));
    out.extend(filter("FILTER_VALIDATE_URL", &["'nope'", "'http://a.com'"], "FILTER_NULL_ON_FAILURE"));

    let ips = [
        "'127.0.0.1'", "'0.0.0.0'", "'255.255.255.255'", "'256.0.0.1'", "'1.2.3'", "'1.2.3.4.5'", "'01.2.3.4'", "'1.2.3.04'", "'1.2.3.4 '", "' 1.2.3.4'", "'1.2.3.-4'", "'a.b.c.d'", "''", "'::1'", "'::'", "'2001:db8::1'", "'2001:0db8:0000:0000:0000:0000:0000:0001'",
        "'2001:db8:::1'", "'12345::1'", "'g::1'", "'::ffff:1.2.3.4'", "'::ffff:1.2.3'", "'1::2::3'", "'fe80::1%eth0'", "'1:2:3:4:5:6:7:8'", "'1:2:3:4:5:6:7:8:9'", "'1:2:3:4:5:6:7'", "'[::1]'", "'1.2.3.4/24'", "'1.2.3.4:80'", "'10.0.0.1'", "'172.16.0.1'",
        "'172.31.255.255'", "'172.32.0.1'", "'192.168.1.1'", "'169.254.1.1'", "'100.64.0.1'", "'192.0.2.1'", "'198.18.0.1'", "'224.0.0.1'", "'240.0.0.1'", "'8.8.8.8'", "'fc00::1'", "'fd12::1'", "'fe80::1'", "'2001:db8::1'", "'ff02::1'", "'::ffff:10.0.0.1'",
        "'2606:4700::1111'", "'5f00::1'", "'3ff3::1'", "'2001:10::1'", "'2001:20::1'", "1", "null", "[]", "'1.2.3.4\\n'", "'0x7f.0.0.1'", "'127.1'", "'2130706433'", "'1.2.3.256'", "'999.999.999.999'",
    ];
    out.extend(filter("FILTER_VALIDATE_IP", &ips, ""));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_IPV4"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_IPV6"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_IPV4 | FILTER_FLAG_IPV6"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_NO_PRIV_RANGE"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_NO_RES_RANGE"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_GLOBAL_RANGE"));
    out.extend(filter("FILTER_VALIDATE_IP", &ips, "FILTER_FLAG_IPV4 | FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE | FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_IP", &["'bad'", "'1.2.3.4'"], "['options' => ['default' => 'x']]"));

    let domains = [
        "'example.com'", "'a'", "''", "'-a.com'", "'a-.com'", "'a_b.com'", "'a..com'", "'.a.com'", "'a.com.'", "'a.com..'", "'localhost'", "'EXAMPLE.COM'", "'sub.example.co.uk'", "'1.2.3.4'", "'a b.com'", "'xn--mnchen-3ya.de'", "'münchen.de'", "'-'", "'a.-.b'", "'a.b-'",
        "'exa mple'", "'example.com\\n'", "'*.example.com'", "'a@b.com'", "'http://a.com'", "123", "null", "[]",
    ];
    out.extend(filter("FILTER_VALIDATE_DOMAIN", &domains, ""));
    out.extend(filter("FILTER_VALIDATE_DOMAIN", &domains, "FILTER_FLAG_HOSTNAME"));
    out.extend(filter("FILTER_VALIDATE_DOMAIN", &["'a'", "'-a'"], "FILTER_NULL_ON_FAILURE"));

    let long_label = format!("'{}.com'", "a".repeat(63));
    let too_long_label = format!("'{}.com'", "a".repeat(64));
    let long_domain = format!("'{}'", vec!["abcdefghi"; 25].join("."));
    let too_long_domain = format!("'{}'", vec!["abcdefghi"; 26].join("."));
    for flags in ["0", "FILTER_FLAG_HOSTNAME"] {
        for value in [&long_label, &too_long_label, &long_domain, &too_long_domain] {
            out.push(call("filter_var", &format!("{value}, FILTER_VALIDATE_DOMAIN, {flags}")));
        }
    }

    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'", "'ABC'", "'xyz'", "''", "123", "null", "[]", "'abcabc'"], "['options' => ['regexp' => '/^abc$/']]"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'", "'ABC'"], "['options' => ['regexp' => '/^abc$/i']]"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'", "'ABC'"], "['options' => ['regexp' => '/^abc$/', 'default' => 'dflt']]"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'"], "['options' => ['regexp' => '/^abc$/'], 'flags' => FILTER_NULL_ON_FAILURE]"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'", "'x'"], "FILTER_NULL_ON_FAILURE"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'"], "['options' => []]"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'"], "0"));
    out.extend(filter("FILTER_VALIDATE_REGEXP", &["'abc'"], "['options' => ['regexp' => '/(/']]"));

    out.extend(filter("FILTER_VALIDATE_MAC", &["'00:1A:2B:3C:4D:5E'", "'00-1a-2b-3c-4d-5e'", "'001a.2b3c.4d5e'", "'00:1A:2B:3C:4D'", "'00:1A:2B:3C:4D:5G'", "'001A2B3C4D5E'", "'00:1A-2B:3C:4D:5E'", "''", "123"], ""));
    out.extend(filter("FILTER_VALIDATE_MAC", &["'00:1A:2B:3C:4D:5E'", "'00-1a-2b-3c-4d-5e'"], "['options' => ['separator' => ':']]"));

    let raws = ["'abc'", "'a<b>&\"c\"'", "123", "1.5", "true", "false", "null", "''", "\"a\\x01b\"", "'é'", "[]", "['a']", "'`tick`'", "'a&b'"];
    out.extend(filter("FILTER_DEFAULT", &raws, ""));
    out.extend(filter("FILTER_UNSAFE_RAW", &raws, ""));
    out.extend(filter("FILTER_UNSAFE_RAW", &["\"a\\x01b\\x7f\"", "'abc'"], "FILTER_FLAG_STRIP_LOW"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["'a`b`c'", "'abc'"], "FILTER_FLAG_STRIP_BACKTICK"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["'a&b'", "'abc'"], "FILTER_FLAG_ENCODE_AMP"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["\"a\\x01b\"", "'abc'"], "FILTER_FLAG_ENCODE_LOW"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["['a', 'b']", "'a'"], "FILTER_REQUIRE_ARRAY"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["['a', ['b']]", "'a'"], "FILTER_FORCE_ARRAY"));
    out.extend(filter("FILTER_UNSAFE_RAW", &["['a']"], "FILTER_NULL_ON_FAILURE"));
    out.extend(each("filter_var", &["'abc'", "123", "[]", "null", "true", "1.5"]));
    out.extend(each("filter_var", &["'5', 9999", "'5', -1", "'5', 0", "'5', FILTER_CALLBACK"]));
    out.extend(each("filter_var", &["'a1b2', FILTER_SANITIZE_NUMBER_INT", "'a@b.com(x)', FILTER_SANITIZE_EMAIL", "\"it's\", FILTER_SANITIZE_ADD_SLASHES", "'<a href=\"x\">&', FILTER_SANITIZE_FULL_SPECIAL_CHARS", "'http://a.com/ü x', FILTER_SANITIZE_URL"]));
    out.extend(each("filter_var", &["'1', FILTER_VALIDATE_INT, 'x'", "'1', FILTER_VALIDATE_INT, []", "'1', FILTER_VALIDATE_INT, ['options' => 5]", "'1', FILTER_VALIDATE_INT, ['flags' => 'x']", "'1', 'x'", "'1', FILTER_VALIDATE_INT, 0, 1", ""]));
    out
}
