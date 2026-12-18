use super::harness::{Case, case, one};

fn round_trip(value: &str) -> Vec<String> {
    vec![
        format!("serialize({value})"),
        format!("unserialize(serialize({value}))"),
        format!("serialize(unserialize(serialize({value})))"),
    ]
}

fn lines_case(label: &str, lines: Vec<String>) -> Case {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    case(label, &[], &refs)
}

pub fn scalars() -> Vec<Case> {
    let values = [
        "null", "true", "false", "0", "1", "-1", "42", "PHP_INT_MAX", "-PHP_INT_MAX", "0.0", "-0.0", "0.1", "1.5", "-2.25", "100.0", "3.0",
        "0.30000000000000004", "1e15", "1e16", "1e17", "1e25", "123456789.125", "1e300", "''", "'abc'", "'héllo'", "'日本語'", "'🎉 party'",
        "\"a\\\"b\"", "\"line\\nbreak\"", "'with;semi:colon{}'", "\"nul\\0byte\"", "'\"quoted\"'", "'0'", "'123'", "' '", "'s:1:\"a\";'",
    ];
    let mut cases: Vec<Case> = values.iter().map(|v| {
        let mut lines = round_trip(v);
        lines.push(format!("unserialize(serialize({v})) === {v}"));
        lines_case(v, lines)
    }).collect();
    cases.push(one(&[], "serialize()"));
    cases.push(one(&[], "serialize(1, 2)"));
    cases
}

pub fn arrays() -> Vec<Case> {
    let values = [
        "[]", "[1, 2, 3]", "['a' => 1, 'b' => [true, null]]", "[5 => 'x', 'k' => 'y', 6 => 'z']", "['10' => 'numeric key']", "[-5 => 1, -6 => 2]",
        "[[[[1]]]]", "['é' => 'ü', 'ключ' => 'значение']", "[1.5, 'mixed', false, null, [0 => []]]", "['' => 'empty key']", "['01' => 'not numeric', '1.5' => 'float key']",
        "[PHP_INT_MAX => 'max']", "[[1, 2], [3, 4], ['x' => ['y' => ['z' => 'deep']]]]", "['a' => 1, 'b' => 2, 'c' => 3, 'd' => 4, 'e' => 5]",
    ];
    values.iter().map(|v| {
        let mut lines = round_trip(v);
        lines.push(format!("unserialize(serialize({v})) === {v}"));
        lines_case(v, lines)
    }).collect()
}

pub fn objects() -> Vec<Case> {
    let mut cases: Vec<Case> = [
        "new T_Plain", "new T_Box(1)", "new T_Box('str')", "new T_Box([1, 2])", "new T_Box(new T_Plain)", "new T_Pair(new T_Plain, new T_Box(null))",
        "new T_Derived", "new T_Magic", "new T_UnserOnly", "new T_Sleep", "new T_Custom", "new T_Both", "new T_Wake", "[new T_Wake, new T_Wake]",
        "new T_Box(new T_Magic)", "new T_Box(new T_Sleep)", "new T_Box(new T_Custom)", "new T_Box(new T_Both)", "new T_Pair(new T_Magic, new T_Magic)",
        "new T_UnserThrow", "new ArrayObject([1, 2])", "new ArrayObject(['a' => 1, 'b' => [2]])", "new ArrayIterator(['x' => 'y'])", "new T_Bag([3])",
        "new ArrayObject([])", "[new ArrayObject([new T_Plain])]", "new T_Box(T_Suit::Hearts)",
    ]
    .iter()
    .map(|v| {
        let mut lines = round_trip(v);
        lines.push(format!("get_object_vars(unserialize(serialize({v})))"));
        lines_case(v, lines)
    })
    .collect();
    let failing = [
        "serialize(new T_MagicBad)", "serialize(new T_SleepMissing)", "serialize(new T_SleepDup)", "serialize(new T_SleepScalar)",
        "serialize(new T_SleepInt)", "serialize(new T_CustomBad)", "serialize(new T_CustomNull)", "serialize([new T_CustomNull, 1])",
        "serialize(@even)", "serialize([1, @even])", "serialize(new T_Box(@even))", "serialize(new SplFileInfo('x'))",
        "serialize(new T_Box(new SplFileInfo('x')))", "serialize(new ReflectionClass('T_Plain'))",
        "unserialize(serialize(new T_Magic))->x", "unserialize(serialize(new T_Magic))->restored", "unserialize(serialize(new T_Sleep))->b",
        "unserialize(serialize(new T_Sleep))->c", "unserialize(serialize(new T_Custom))->data", "unserialize(serialize(new T_Both))->v",
        "unserialize(serialize(new T_Wake))->log", "unserialize(serialize(new T_UnserOnly))->seen", "unserialize(serialize(new T_UnserOnly))->a",
        "unserialize(serialize(new T_Pair(new T_Wake, new T_Wake)))->r->log", "unserialize(serialize(new ArrayObject([1, 2])))->count()",
        "unserialize(serialize(new ArrayObject(['k' => 'v'])))->getArrayCopy()", "unserialize(serialize(new T_Bag([4, 5])))->getArrayCopy()",
        "unserialize(serialize(new T_Bag([4, 5])))->z", "unserialize(serialize(new ArrayIterator([7, 8])))->current()",
        "unserialize(serialize(new T_WakeThrow))", "serialize(new T_WakeThrow)", "unserialize(serialize(new T_UnserThrow))",
    ];
    cases.extend(failing.iter().map(|line| one(&[], line)));
    cases.push(case("shared object", &[], &[
        "$p = new T_Plain",
        "serialize(new T_Pair($p, $p))",
        "serialize([$p, $p, [$p]])",
        "$u = unserialize(serialize(new T_Pair($p, $p)))",
        "$u->l === $u->r",
        "$u->l === $p",
        "serialize([$p, new T_Box($p), new T_Magic, $p])",
        "$m = new T_Magic",
        "serialize([$m, $m])",
        "$back = unserialize(serialize([$m, $m]))",
        "$back[0] === $back[1]",
        "$c = new T_Custom",
        "serialize([$c, $c, $c])",
        "$n = new T_CustomNull",
        "serialize([$n, $n, 1])",
        "$s = new T_Sleep",
        "serialize([$s, 1, $s])",
        "$t = unserialize(serialize([$s, 1, $s]))",
        "$t[0] === $t[2]",
    ]));
    cases.push(case("cycles", &[], &[
        "$w = unserialize('O:5:\"T_Box\":1:{s:1:\"v\";r:1;}')",
        "$w->v === $w",
        "serialize($w)",
        "$q = unserialize('a:2:{i:0;O:6:\"T_Pair\":2:{s:1:\"l\";i:1;s:1:\"r\";r:2;}i:1;r:2;}')",
        "$q[0] === $q[1]",
        "$q[0]->r === $q[0]",
        "serialize($q)",
    ]));
    cases
}

pub fn enums() -> Vec<Case> {
    let mut cases: Vec<Case> = ["T_Suit::Hearts", "T_Suit::Spades", "T_Status::Active", "[T_Suit::Hearts, T_Suit::Hearts, T_Status::Off]", "['k' => T_Status::Off, 'j' => T_Status::Off]"]
        .iter()
        .map(|v| {
            let mut lines = round_trip(v);
            lines.push(format!("unserialize(serialize({v})) === {v}"));
            lines_case(v, lines)
        })
        .collect();
    let lines = [
        "unserialize('E:13:\"T_Suit:Hearts\";')",
        "unserialize('E:13:\"T_Suit:Hearts\";') === T_Suit::Hearts",
        "unserialize('E:15:\"T_Status:Active\";')->value",
        "unserialize('E:12:\"T_Suit:Joker\";')",
        "unserialize('E:12:\"T_Suit:Alias\";')",
        "unserialize('E:12:\"T_Suit:Clubs\";')",
        "unserialize('E:11:\"T_SuitJoker\";')",
        "unserialize('E:10:\"Nope:Clubs\";')",
        "unserialize('E:15:\"T_Plain:Anycase\";')",
        "unserialize('E:12:\"T_Suit:Hearts\";')",
        "unserialize('E:14:\"T_Suit:Hearts\";')",
        "unserialize('E:13:\"T_Suit:Hearts\"')",
        "unserialize('E:13:\"T_Suit:Hearts\":')",
        "unserialize('E:0:\"\";')",
        "unserialize('E:4:\"a-b:\";')",
        "unserialize('a:2:{i:0;E:13:\"T_Suit:Hearts\";i:1;r:2;}')",
        "unserialize('a:2:{i:0;E:13:\"T_Suit:Hearts\";i:1;r:2;}')[1] === T_Suit::Hearts",
        "unserialize('E:13:\"T_Suit:Hearts\";', ['allowed_classes' => false])",
        "unserialize('O:6:\"T_Suit\":0:{}')",
        "unserialize('a:1:{E:13:\"T_Suit:Hearts\";i:1;}')",
    ];
    cases.extend(lines.iter().map(|line| one(&[], line)));
    cases
}

pub fn dates() -> Vec<Case> {
    let mut cases: Vec<Case> = [
        "new DateTime('2024-01-02 03:04:05.678901', new DateTimeZone('Europe/Paris'))",
        "new DateTimeImmutable('2024-07-15 23:59:59', new DateTimeZone('America/New_York'))",
        "new DateTime('2020-02-29 12:00:00+05:30')",
        "new DateTime('2021-11-07 01:30:00 EST')",
        "new DateTimeImmutable('@86400')",
        "new DateTimeZone('Asia/Tokyo')",
        "new DateTimeZone('+02:00')",
        "new DateTimeZone('CEST')",
        "new DateInterval('P1Y2M3DT4H5M6S')",
        "new DateInterval('PT0S')",
        "new DateInterval('P2W')",
        "(new DateTime('2024-01-01'))->diff(new DateTime('2024-03-15 10:00'))",
        "[new DateTime('2000-01-01 00:00:00', new DateTimeZone('UTC')), new DateTimeZone('Europe/London')]",
        "new T_Box(new DateTimeImmutable('1999-12-31 23:59:59.5', new DateTimeZone('Australia/Sydney')))",
    ]
    .iter()
    .map(|v| lines_case(v, round_trip(v)))
    .collect();
    let lines = [
        "unserialize(serialize(new DateTime('2024-01-02 03:04:05.678901', new DateTimeZone('Europe/Paris'))))->format('Y-m-d H:i:s.u e P')",
        "unserialize(serialize(new DateTimeImmutable('2024-07-15 23:59:59', new DateTimeZone('America/New_York'))))->format('Y-m-d\\TH:i:sP')",
        "unserialize(serialize(new DateTimeZone('Asia/Tokyo')))->getName()",
        "unserialize(serialize(new DateInterval('P1Y2M3DT4H5M6S')))->format('%y %m %d %h %i %s %a')",
        "unserialize(serialize((new DateTime('2024-01-01'))->diff(new DateTime('2024-03-15 10:00'))))->format('%a %R %d')",
        "unserialize('O:8:\"DateTime\":3:{s:4:\"date\";s:26:\"2024-03-10 12:00:00.000000\";s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:13:\"Europe/Berlin\";}')->format('c u e')",
        "unserialize('O:17:\"DateTimeImmutable\":3:{s:4:\"date\";s:26:\"2010-05-06 07:08:09.123456\";s:13:\"timezone_type\";i:1;s:8:\"timezone\";s:6:\"+02:00\";}')->format('c u e')",
        "unserialize('O:8:\"DateTime\":3:{s:4:\"date\";s:26:\"2010-05-06 07:08:09.000000\";s:13:\"timezone_type\";i:2;s:8:\"timezone\";s:3:\"EST\";}')->format('c T')",
        "unserialize('O:12:\"DateTimeZone\":2:{s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:13:\"Europe/Berlin\";}')->getName()",
        "unserialize('O:8:\"DateTime\":0:{}')",
        "unserialize('O:8:\"DateTime\":1:{s:4:\"date\";s:3:\"bad\";}')",
        "unserialize('O:12:\"DateTimeZone\":2:{s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:7:\"Nowhere\";}')",
        "serialize(unserialize('O:8:\"DateTime\":3:{s:4:\"date\";s:26:\"2024-03-10 12:00:00.000000\";s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:13:\"Europe/Berlin\";}'))",
        "unserialize('a:1:{s:4:\"when\";O:8:\"DateTime\":3:{s:4:\"date\";s:26:\"2024-03-10 12:00:00.000000\";s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:3:\"UTC\";}}')['when']->getTimestamp()",
    ];
    cases.extend(lines.iter().map(|line| one(&[], line)));
    cases
}

pub fn payloads() -> Vec<Case> {
    let inputs = [
        "N;", "b:0;", "b:1;", "i:0;", "i:-17;", "i:+5;", "i:007;", "i:-0;", "i:9223372036854775807;", "i:-9223372036854775808;", "d:0.1;", "d:1.0E+25;",
        "d:-0;", "d:INF;", "d:-INF;", "d:NAN;", "d:1.5E-7;", "d:1e5;", "d:.5;", "d:1.;", "d:+1.5;", "d:-.5e-3;", "d:1.e2;", "d:12;", "d:1E+400;",
        "s:0:\"\";", "s:3:\"abc\";", "s:2:\"é\";", "s:4:\"🎉\";", "s:5:\"a\"b\"c\";", "S:3:\"\\61bc\";", "S:4:\"x\\4a\\4B\";", "a:0:{}",
        "a:2:{i:0;s:1:\"a\";i:1;s:1:\"b\";}", "a:2:{s:1:\"5\";i:1;s:2:\"05\";i:2;}", "a:2:{i:0;i:1;i:0;i:2;}", "a:1:{s:1:\"k\";a:1:{s:1:\"j\";b:1;}}",
        "O:8:\"stdClass\":0:{}", "O:8:\"stdClass\":2:{s:1:\"a\";i:1;s:1:\"b\";a:0:{}}", "O:8:\"stdclass\":1:{i:0;i:1;}", "O:7:\"T_Plain\":0:{}",
        "O:7:\"T_Plain\":1:{s:1:\"a\";i:99;}", "O:7:\"t_plain\":1:{s:1:\"b\";s:1:\"B\";}", "O:7:\"T_Plain\":1:{s:5:\"extra\";i:1;}",
        "O:7:\"T_Plain\":2:{s:1:\"a\";i:1;s:1:\"a\";i:2;}", "O:7:\"T_Plain\":1:{i:5;s:3:\"int\";}", "O:9:\"T_Derived\":2:{s:1:\"p\";s:1:\"P\";s:1:\"c\";s:1:\"C\";}",
        "O:7:\"T_Magic\":2:{s:2:\"x2\";i:30;s:4:\"list\";a:0:{}}", "O:7:\"T_Magic\":0:{}", "O:11:\"T_UnserOnly\":1:{i:0;s:4:\"zero\";}",
        "O:7:\"T_Sleep\":1:{s:1:\"a\";i:7;}", "O:6:\"T_Wake\":1:{s:3:\"log\";s:3:\"old\";}", "O:6:\"T_Wake\":0:{}",
        "C:8:\"T_Custom\":3:{abc}", "C:8:\"T_Custom\":0:{}", "O:6:\"T_Both\":1:{s:1:\"v\";i:7;}", "C:6:\"T_Both\":3:{abc}",
        "O:6:\"Zzzzzz\":1:{s:1:\"a\";i:1;}", "O:6:\"Zzzzzz\":0:{}", "O:9:\"Foo\\Bar_9\":1:{s:1:\"x\";a:1:{i:0;i:1;}}",
        "a:2:{i:0;O:7:\"T_Plain\":0:{}i:1;r:2;}", "a:2:{i:0;s:1:\"x\";i:1;R:2;}", "a:3:{i:0;i:5;i:1;R:2;i:2;r:1;}", "a:2:{i:0;a:1:{i:0;i:1;}i:1;R:2;}",
        "O:6:\"T_Pair\":2:{s:1:\"l\";O:7:\"T_Plain\":0:{}s:1:\"r\";r:2;}", "O:6:\"T_Pair\":2:{s:1:\"l\";s:1:\"q\";s:1:\"r\";R:2;}",
        "O:11:\"ArrayObject\":4:{i:0;i:0;i:1;a:2:{i:0;i:1;s:1:\"x\";i:2;}i:2;a:0:{}i:3;N;}", "O:13:\"ArrayIterator\":4:{i:0;i:0;i:1;a:1:{i:0;i:1;}i:2;a:0:{}i:3;N;}",
        "O:5:\"T_Bag\":4:{i:0;i:0;i:1;a:1:{i:0;i:3;}i:2;a:1:{s:1:\"z\";i:9;}i:3;N;}", "O:11:\"ArrayObject\":1:{i:0;i:0;}",
    ];
    inputs
        .iter()
        .map(|input| {
            let literal = format!("'{}'", input.replace('\\', "\\\\").replace('\'', "\\'"));
            let mut lines = vec![format!("unserialize({literal})")];
            if !input.contains("R:") {
                lines.push(format!("serialize(unserialize({literal}))"));
            }
            if input.starts_with(['O', 'C']) {
                lines.push(format!("get_class(unserialize({literal}))"));
                lines.push(format!("get_object_vars(unserialize({literal}))"));
            }
            lines_case(input, lines)
        })
        .collect()
}

pub fn mangled() -> Vec<Case> {
    let lines = [
        "unserialize(\"O:7:\\\"T_Plain\\\":1:{s:4:\\\"\\0*\\0a\\\";i:9;}\")->a",
        "unserialize(\"O:7:\\\"T_Plain\\\":1:{s:10:\\\"\\0T_Plain\\0b\\\";s:2:\\\"bb\\\";}\")->b",
        "serialize(unserialize(\"O:7:\\\"T_Plain\\\":1:{s:4:\\\"\\0*\\0a\\\";i:9;}\"))",
        "serialize(unserialize(\"O:7:\\\"T_Plain\\\":1:{s:8:\\\"\\0Other\\0c\\\";i:9;}\"))",
        "serialize(unserialize(\"O:7:\\\"T_Plain\\\":1:{s:8:\\\"\\0*\\0extra\\\";i:9;}\"))",
        "unserialize(\"O:7:\\\"T_Plain\\\":1:{s:2:\\\"\\0x\\\";i:1;}\")",
        "unserialize(\"O:7:\\\"T_Plain\\\":1:{s:3:\\\"\\0x\\0\\\";i:1;}\")",
        "unserialize(\"O:7:\\\"T_Plain\\\":1:{s:3:\\\"\\0\\0a\\\";i:1;}\")",
        "unserialize(\"O:8:\\\"T_Hidden\\\":2:{s:7:\\\"\\0*\\0prot\\\";s:1:\\\"X\\\";s:14:\\\"\\0T_Hidden\\0priv\\\";s:1:\\\"Y\\\";}\")->peek()",
        "unserialize('O:8:\"T_Hidden\":2:{s:4:\"prot\";s:1:\"X\";s:4:\"priv\";s:1:\"Y\";}')->peek()",
        "unserialize(\"O:13:\\\"T_SecretChild\\\":1:{s:16:\\\"\\0T_Secret\\0secret\\\";s:3:\\\"new\\\";}\")->getSecret()",
        "unserialize(\"O:8:\\\"T_Secret\\\":1:{s:16:\\\"\\0T_Secret\\0secret\\\";s:3:\\\"own\\\";}\")->getSecret()",
        "serialize(unserialize(\"O:8:\\\"stdClass\\\":1:{s:4:\\\"\\0*\\0x\\\";i:1;}\"))",
        "serialize(unserialize(\"O:6:\\\"Zzzzzz\\\":2:{s:4:\\\"\\0*\\0x\\\";i:1;s:9:\\\"\\0Zzzzzz\\0y\\\";i:2;}\"))",
        "serialize(unserialize(\"O:8:\\\"stdClass\\\":1:{s:2:\\\"\\0x\\\";i:1;}\"))",
    ];
    lines.iter().map(|line| one(&[], line)).collect()
}

pub fn malformed() -> Vec<Case> {
    let inputs = [
        "", "x", "i:1", "i:1;x", "i:;", "i:a;", "i:1.5;", "i:99999999999999999999;", "i:9223372036854775808;", "i:-9223372036854775809;", "b:2;", "b:;",
        "N", "n;", "d:;", "d:abc;", "d:1e;", "d:1.5", "d:.;", "d:inf;", "s:5:\"abc\";", "s:3:\"abc\"", "s:3:\"abc\";;", "s:3:\"abc';", "s:-1:\"\";",
        "s:3:abc;", "s:99999999999999999999999:\"a\";", "S:3:\"\\6\";", "S:2:\"\\zz\";", "a:1:{i:0;i:1;", "a:1:{i:0;i:1;}}", "a:2:{i:0;i:1;}",
        "a:3:{i:0;N;}", "a:1:{s:1:\"a\";}", "a:1:{N;i:1;}", "a:1:{d:1.5;i:1;}", "a:1:{b:1;i:1;}", "a:1:{a:0:{}i:1;}", "a:1:{R:1;i:1;}", "a:1:{i:0;r:1;}",
        "a:-1:{}", "a:1:[i:0;i:1;]", "a:1:{}", "a:1:", "a:99999999999999999999:{}", "}", "a:1:{i:0;}", "O:1:\"T_Plain\":0:{}", "O:7:\"T_Plain\":0:{",
        "O:7:\"T_Plain\":1:{}", "O:7:\"T_Plain\":-1:{}", "O:7:\"T_Plain\":0:[]", "O:7:\"T_Plain\":0", "O:0:\"\":0:{}", "O:7:\"T_Plain\"", "O:7:\"T_Plain\";",
        "O:3:\"1ab\":0:{}", "O:3:\"a-b\":0:{}", "O:4:\"\\Foo\":0:{}", "O:7:\"T_Plain\":1:{N;i:1;}", "O:7:\"T_Plain\":1:{a:0:{}i:1;}",
        "O:7:\"T_Plain\":1:{s:1:\"a\";}", "O:7:\"T_Plain\":x:{}", "O:7:\"T_Plain\":99999999999999999999:{}", "O:10:\"T_Abstract\":0:{}",
        "O:7:\"T_Iface\":0:{}", "O:11:\"SplFileInfo\":0:{}", "O:7:\"Closure\":0:{}", "O:8:\"T_Custom\":0:{}", "C:8:\"T_Custom\":5:{abc}",
        "C:8:\"T_Custom\":3:{abc", "C:8:\"T_Custom\":3:[abc]", "C:8:\"T_Custom\":-1:{}", "C:7:\"T_Plain\":1:{x}", "C:3:\"Zzz\":1:{x}",
        "C:8:\"T_Custom\":3:{abcd}", "R:1;", "r:1;", "R:0;", "a:1:{i:0;R:5;}", "a:2:{i:0;i:1;i:1;R:3;}", "a:1:{i:0;r:0;}", "O:13:\"T_UnserThrow\":0:{}",
        "O:11:\"T_WakeThrow\":0:{}", "a:2:{i:0;O:11:\"T_WakeThrow\":0:{}i:1;i:1;}x", "O:6:\"T_Wake\":0:{}trailing", "i:1;i:2;",
        "O:13:\"ArrayIterator\":1:{i:0;s:1:\"x\";}", "a:1:{i:0;O:7:\"T_Plain\":0:{}", "o:7:\"T_Plain\":0:{}", "a:1:{i:0;s:1:\"a\"}",
    ];
    let mut cases: Vec<Case> = inputs
        .iter()
        .map(|input| one(&[], &format!("unserialize('{}')", input.replace('\\', "\\\\").replace('\'', "\\'"))))
        .collect();
    cases.extend(["unserialize(null)", "unserialize(false)", "unserialize(true)", "unserialize(5)", "unserialize([])", "unserialize('i:1;', 5)", "unserialize('i:1;', 'x')"].iter().map(|l| one(&[], l)));
    cases
}

pub fn options() -> Vec<Case> {
    let plain = "'O:7:\"T_Plain\":1:{s:1:\"a\";i:5;}'";
    let nested = "'a:2:{i:0;O:7:\"T_Plain\":0:{}i:1;O:5:\"T_Box\":1:{s:1:\"v\";O:7:\"T_Plain\":0:{}}}'";
    let mut lines: Vec<String> = Vec::new();
    for opts in [
        "['allowed_classes' => true]", "['allowed_classes' => false]", "['allowed_classes' => []]", "['allowed_classes' => ['T_Plain']]",
        "['allowed_classes' => ['t_plain']]", "['allowed_classes' => ['T_PLAIN']]", "['allowed_classes' => ['Other']]", "['allowed_classes' => ['T_Box']]",
        "['allowed_classes' => ['T_Box', 'T_Plain']]", "['allowed_classes' => ['1x']]", "[]", "['unknown' => 1]",
    ] {
        for data in [plain, nested] {
            lines.push(format!("unserialize({data}, {opts})"));
            lines.push(format!("serialize(unserialize({data}, {opts}))"));
            lines.push(format!("get_object_vars(unserialize({plain}, {opts}))"));
        }
    }
    lines.dedup();
    let mut cases: Vec<Case> = lines.iter().map(|l| one(&[], l)).collect();
    let more = [
        "unserialize('i:1;', ['allowed_classes' => 'x'])", "unserialize('i:1;', ['allowed_classes' => 1])", "unserialize('i:1;', ['allowed_classes' => null])",
        "unserialize('i:1;', ['allowed_classes' => [1]])", "unserialize('i:1;', ['allowed_classes' => [null]])", "unserialize('i:1;', ['allowed_classes' => [true]])",
        "unserialize('i:1;', ['allowed_classes' => [[]]])", "unserialize('i:1;', ['max_depth' => 'x'])", "unserialize('i:1;', ['max_depth' => true])",
        "unserialize('i:1;', ['max_depth' => 1.5])", "unserialize('i:1;', ['max_depth' => null])", "unserialize('i:1;', ['max_depth' => -1])",
        "unserialize('', ['max_depth' => 'x'])", "unserialize('a:1:{i:0;a:1:{i:0;i:1;}}', ['max_depth' => 1])",
        "unserialize('a:1:{i:0;a:1:{i:0;i:1;}}', ['max_depth' => 2])", "unserialize('a:1:{i:0;a:0:{}}', ['max_depth' => 1])",
        "unserialize('a:1:{i:0;a:1:{i:0;i:1;}}', ['max_depth' => 0])", "unserialize('O:7:\"T_Plain\":0:{}', ['max_depth' => 1])",
        "unserialize('a:1:{i:0;O:7:\"T_Plain\":0:{}}', ['max_depth' => 1])", "unserialize('a:1:{i:0;O:7:\"T_Magic\":0:{}}', ['max_depth' => 1])",
        "unserialize('a:1:{i:0;O:6:\"Zzzzzz\":0:{}}', ['max_depth' => 1])", "unserialize('O:5:\"T_Box\":1:{s:1:\"v\";a:1:{i:0;i:1;}}', ['max_depth' => 2])",
        "unserialize('O:5:\"T_Box\":1:{s:1:\"v\";a:1:{i:0;i:1;}}', ['max_depth' => 1])",
        "count(unserialize(str_repeat('a:1:{i:0;', 4096) . 'i:1;' . str_repeat('}', 4096)))",
        "unserialize(str_repeat('a:1:{i:0;', 4097) . 'i:1;' . str_repeat('}', 4097))",
        "count(unserialize(str_repeat('a:1:{i:0;', 4200) . 'i:1;' . str_repeat('}', 4200), ['max_depth' => 0]))",
        "unserialize(str_repeat('a:1:{i:0;', 50) . 'i:1;' . str_repeat('}', 50), ['max_depth' => 49])",
        "unserialize('E:13:\"T_Suit:Hearts\";', ['allowed_classes' => []])",
        "unserialize('C:8:\"T_Custom\":3:{abc}', ['allowed_classes' => false])",
        "get_class(unserialize('O:8:\"stdClass\":0:{}', ['allowed_classes' => false]))",
        "get_class(unserialize('O:8:\"DateTime\":3:{s:4:\"date\";s:26:\"2024-03-10 12:00:00.000000\";s:13:\"timezone_type\";i:3;s:8:\"timezone\";s:3:\"UTC\";}', ['allowed_classes' => false]))",
        "serialize(unserialize('O:6:\"T_Wake\":1:{s:3:\"log\";s:1:\"x\";}', ['allowed_classes' => false]))",
        "serialize(unserialize('O:7:\"T_Magic\":1:{s:2:\"x2\";i:1;}', ['allowed_classes' => false]))",
    ];
    cases.extend(more.iter().map(|l| one(&[], l)));
    cases
}
