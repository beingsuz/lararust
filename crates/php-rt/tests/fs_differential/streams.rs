use crate::harness::{Case, case, one};

const TREE: &[(&str, &str)] = &[
    ("a.txt", "hello\nworld\n"),
    ("b.txt", "no newline"),
    ("empty.txt", ""),
    ("crlf.txt", "one\r\ntwo\r\n\r\nthree"),
    ("d/in.txt", "inner"),
    ("long.txt", "0123456789abcdefghijklmnopqrstuvwxyz"),
];

fn seq(label: &str, lines: &[&str]) -> Case {
    case(label, TREE, lines)
}

pub fn cases() -> Vec<Case> {
    let mut out = vec![
        seq("read exact", &["$h = fopen('@/a.txt', 'r')", "fread($h, 12)", "feof($h)", "ftell($h)", "fread($h, 1)", "feof($h)", "ftell($h)"]),
        seq("read over", &["$h = fopen('@/a.txt', 'r')", "fread($h, 100)", "feof($h)", "ftell($h)", "fread($h, 5)"]),
        seq("read partial", &["$h = fopen('@/a.txt', 'r')", "fread($h, 5)", "feof($h)", "fread($h, 3)", "ftell($h)", "fread($h, 4)", "feof($h)", "fread($h, 1)", "feof($h)"]),
        seq("fread zero", &["$h = fopen('@/a.txt', 'r')", "fread($h, 0)", "fread($h, -1)"]),
        seq("fgets lines", &["$h = fopen('@/a.txt', 'r')", "fgets($h)", "feof($h)", "fgets($h)", "feof($h)", "fgets($h)", "feof($h)", "ftell($h)"]),
        seq("fgets no newline", &["$h = fopen('@/b.txt', 'r')", "fgets($h)", "feof($h)", "fgets($h)", "feof($h)"]),
        seq("fgets length", &["$h = fopen('@/a.txt', 'r')", "fgets($h, 3)", "fgets($h, 3)", "fgets($h, 100)", "fgets($h, 1)", "fgets($h, 0)", "ftell($h)"]),
        seq("fgets crlf", &["$h = fopen('@/crlf.txt', 'r')", "fgets($h)", "fgets($h)", "fgets($h)", "fgets($h)", "fgets($h)"]),
        seq("fgets empty", &["$h = fopen('@/empty.txt', 'r')", "fgets($h)", "feof($h)", "fgetc($h)", "fread($h, 2)"]),
        seq("fgetc", &["$h = fopen('@/a.txt', 'r')", "fgetc($h)", "fgetc($h)", "ftell($h)", "fseek($h, 10)", "fgetc($h)", "fgetc($h)", "feof($h)", "fgetc($h)", "feof($h)"]),
        seq("fseek whence", &[
            "$h = fopen('@/long.txt', 'r')", "fseek($h, 5)", "ftell($h)", "fread($h, 3)", "fseek($h, 2, SEEK_CUR)", "ftell($h)", "fread($h, 2)",
            "fseek($h, -4, SEEK_END)", "fread($h, 10)", "feof($h)", "fseek($h, 0, SEEK_SET)", "feof($h)", "fread($h, 1)",
        ]),
        seq("fseek failures", &["$h = fopen('@/long.txt', 'r')", "fseek($h, -1)", "ftell($h)", "fseek($h, -100, SEEK_END)", "fseek($h, 1000)", "ftell($h)", "fseek($h, 0, 7)", "fread($h, 2)"]),
        seq("rewind", &["$h = fopen('@/a.txt', 'r')", "fgets($h)", "rewind($h)", "ftell($h)", "fgets($h)", "rewind($h)", "feof($h)"]),
        seq("write on read handle", &["$h = fopen('@/a.txt', 'r')", "fwrite($h, 'x')", "fputs($h, 'y')", "ftruncate($h, 0)", "fread($h, 5)"]),
        seq("read on write handle", &["$h = fopen('@/new.txt', 'w')", "fread($h, 5)", "fgets($h)", "fgetc($h)", "fwrite($h, 'abc')", "ftell($h)"]),
        seq("w mode", &["$h = fopen('@/a.txt', 'w')", "fwrite($h, 'abc')", "fclose($h)", "file_get_contents('@/a.txt')"]),
        seq("w+ mode", &["$h = fopen('@/a.txt', 'w+')", "fwrite($h, 'abcdef')", "ftell($h)", "rewind($h)", "fread($h, 3)", "fread($h, 10)", "feof($h)"]),
        seq("r+ mode", &["$h = fopen('@/a.txt', 'r+')", "fwrite($h, 'HE')", "fgets($h)", "rewind($h)", "fread($h, 20)", "fclose($h)", "file_get_contents('@/a.txt')"]),
        seq("a mode", &["$h = fopen('@/a.txt', 'a')", "ftell($h)", "fwrite($h, 'tail')", "ftell($h)", "fseek($h, 0)", "fwrite($h, 'Z')", "fclose($h)", "file_get_contents('@/a.txt')"]),
        seq("a+ mode", &["$h = fopen('@/a.txt', 'a+')", "ftell($h)", "fread($h, 5)", "fwrite($h, 'X')", "ftell($h)", "rewind($h)", "fread($h, 100)"]),
        seq("a creates", &["$h = fopen('@/fresh.txt', 'a')", "fwrite($h, 'n')", "fclose($h)", "file_get_contents('@/fresh.txt')"]),
        seq("x mode", &["fopen('@/a.txt', 'x')", "$h = fopen('@/fresh.txt', 'x')", "fwrite($h, 'q')", "fclose($h)", "file_get_contents('@/fresh.txt')"]),
        seq("x+ mode", &["$h = fopen('@/fresh.txt', 'x+')", "fwrite($h, 'qq')", "rewind($h)", "fread($h, 5)", "fopen('@/fresh.txt', 'x+')"]),
        seq("c mode", &["$h = fopen('@/a.txt', 'c')", "fwrite($h, 'J')", "fclose($h)", "file_get_contents('@/a.txt')", "$g = fopen('@/c.txt', 'c+')", "fwrite($g, 'new')", "rewind($g)", "fread($g, 9)"]),
        seq("binary flags", &["$h = fopen('@/a.txt', 'rb')", "fread($h, 3)", "$g = fopen('@/a.txt', 'r+b')", "fread($g, 2)", "$k = fopen('@/a.txt', 'rt')", "fread($k, 2)", "$m = fopen('@/w.txt', 'wb+')", "fwrite($m, 'x')", "$n = fopen('@/w2.txt', 'w+t')", "fwrite($n, 'y')"]),
        seq("open missing", &["fopen('@/missing.txt', 'r')", "fopen('@/missing/x.txt', 'w')", "fopen('@/d', 'w')", "fopen('@/d/in.txt/x', 'r')", "fopen('', 'r')"]),
        seq("open dir for read", &["$h = fopen('@/d', 'r')", "fread($h, 10)", "fgets($h)", "feof($h)"]),
        seq("bad mode", &["fopen('@/a.txt', 'z')", "fopen('@/a.txt', '')", "fopen('@/a.txt', 'rw')"]),
        seq("fopen args", &["fopen('@/a.txt')", "fopen()", "fopen([], 'r')", "fopen('@/a.txt', 'r', true)"]),
        seq("close semantics", &["$h = fopen('@/a.txt', 'r')", "is_resource($h)", "get_resource_type($h)", "fclose($h)", "is_resource($h)", "get_resource_type($h)", "fclose($h)", "fread($h, 1)", "feof($h)", "ftell($h)", "$h"]),
        seq("non-resource args", &["fclose('x')", "fread(5, 1)", "feof(null)", "fgets([])", "fwrite(true, 'a')", "ftell(1.5)", "get_resource_type('x')"]),
        seq("is_resource", &["is_resource(1)", "is_resource(null)", "is_resource('x')", "is_resource(fopen('@/a.txt', 'r'))", "is_resource(opendir('@/'))"]),
        seq("ftruncate", &["$h = fopen('@/a.txt', 'r+')", "ftruncate($h, 5)", "ftell($h)", "filesize('@/a.txt')", "ftruncate($h, 10)", "clearstatcache()", "filesize('@/a.txt')", "file_get_contents('@/a.txt')", "ftruncate($h, -1)", "ftruncate($h, 0)", "file_get_contents('@/a.txt')"]),
        seq("flock", &["$h = fopen('@/a.txt', 'r+')", "flock($h, LOCK_SH)", "flock($h, LOCK_EX)", "flock($h, LOCK_UN)", "flock($h, LOCK_EX | LOCK_NB)", "flock($h, 0)", "flock($h, 8)"]),
        seq("fstat file", &["$h = fopen('@/a.txt', 'r')", "fstat($h)['size']", "count(fstat($h))", "fstat($h)['nlink']", "fstat($h)[7]", "fstat($h)['mode'] & 0777"]),
        seq("fflush", &["$h = fopen('@/a.txt', 'r+')", "fflush($h)", "fclose($h)", "fflush($h)"]),
        seq("stream_get_contents", &["$h = fopen('@/a.txt', 'r')", "fread($h, 2)", "stream_get_contents($h)", "feof($h)", "stream_get_contents($h)", "stream_get_contents($h, -1, 3)", "stream_get_contents($h, 4, 1)", "stream_get_contents($h, 0)", "stream_get_contents($h, -5)", "stream_get_contents($h, null, 100)"]),
        seq("stream_copy_to_stream", &["$a = fopen('@/a.txt', 'r')", "$b = fopen('@/copy.txt', 'w')", "stream_copy_to_stream($a, $b)", "fclose($b)", "file_get_contents('@/copy.txt')", "rewind($a)", "$c = fopen('php://memory', 'w+')", "stream_copy_to_stream($a, $c, 4)", "stream_copy_to_stream($a, $c, 100, 2)", "rewind($c)", "stream_get_contents($c)"]),
        seq("fpassthru", &["$h = fopen('@/a.txt', 'r')", "fgets($h)", "fpassthru($h)", "OUT()", "feof($h)"]),
        seq("readfile", &["readfile('@/a.txt')", "OUT()", "readfile('@/missing')", "readfile('@/empty.txt')", "readfile('')"]),
    ];

    for (mode, uri) in [("w+", "php://memory"), ("w+", "php://temp"), ("w+", "php://temp/maxmemory:16"), ("r+", "php://memory"), ("r", "php://memory"), ("a", "php://memory")] {
        let label = format!("memory {mode} {uri}");
        let open = format!("$h = fopen('{uri}', '{mode}')");
        out.push(seq(&label, &[
            &open, "fwrite($h, 'hello world')", "ftell($h)", "feof($h)", "rewind($h)", "fread($h, 5)", "feof($h)", "fread($h, 100)", "feof($h)", "ftell($h)",
            "fseek($h, 100)", "ftell($h)", "fseek($h, -3, SEEK_END)", "fread($h, 10)", "fstat($h)['size']", "ftruncate($h, 3)", "rewind($h)", "stream_get_contents($h)",
            "fgets($h)", "rewind($h)", "fgets($h)", "fgetc($h)",
        ]));
    }

    for target in ["php://memory", "php://temp", "php://temp/maxmemory:5", "php://input", "php://output", "php://stdin"] {
        out.push(seq(&format!("meta {target}"), &[&format!("$h = fopen('{target}', 'r')"), "stream_get_meta_data($h)"]));
    }
    for target in ["php://memory", "php://temp", "php://output", "php://stdout"] {
        out.push(seq(&format!("meta w {target}"), &[&format!("$h = fopen('{target}', 'w+')"), "stream_get_meta_data($h)"]));
    }
    for mode in ["r", "r+", "w", "w+", "a", "a+", "rb", "x", "c"] {
        out.push(seq(&format!("meta file {mode}"), &[&format!("$h = fopen('@/{}', '{mode}')", if mode.starts_with('x') { "nx.txt" } else { "a.txt" }), "stream_get_meta_data($h)", "fgets($h)", "stream_get_meta_data($h)['eof']"]));
    }
    out.push(seq("meta dir", &["$h = opendir('@/d')", "stream_get_meta_data($h)", "stream_get_meta_data('x')"]));

    out.push(seq("php://output", &["$h = fopen('php://output', 'w')", "fwrite($h, 'to output')", "fputs($h, '!')", "OUT()", "fread($h, 1)", "ftell($h)", "fclose($h)"]));
    out.push(seq("php://input", &["$h = fopen('php://input', 'r')", "stream_get_contents($h)", "fread($h, 5)", "feof($h)", "file_get_contents('php://input')", "fwrite($h, 'x')"]));
    out.push(seq("php://stdout write", &["$h = fopen('php://stdout', 'w')", "fwrite($h, '')", "fclose($h)"]));
    out.push(seq("php unknown", &["fopen('php://nope', 'r')", "fopen('php://', 'r')"]));

    for (uri, label) in [
        ("data:,hello", "plain"),
        ("data:text/plain,hello%20world", "percent"),
        ("data:text/plain;base64,aGVsbG8=", "base64"),
        ("data://text/plain;base64,aGVsbG8gd29ybGQ=", "double slash"),
        ("data:;base64,Zm9v", "no mime"),
        ("data:text/plain;charset=utf-8,x%2Cy", "charset"),
        ("data:text/plain", "no comma"),
        ("data:,", "empty"),
    ] {
        out.push(seq(&format!("data {label}"), &[
            &format!("file_get_contents('{uri}')"),
            &format!("$h = fopen('{uri}', 'r')"),
            "fread($h, 3)", "ftell($h)", "feof($h)", "stream_get_contents($h)", "feof($h)", "stream_get_meta_data($h)", "fwrite($h, 'x')", "rewind($h)", "fgets($h)",
        ]));
    }

    let gets = [
        "file_get_contents('@/a.txt')", "file_get_contents('@/empty.txt')", "file_get_contents('@/missing')", "file_get_contents('@/d')", "file_get_contents('')",
        "file_get_contents('@/a.txt', false, null, 6)", "file_get_contents('@/a.txt', false, null, 6, 3)", "file_get_contents('@/a.txt', false, null, 0, 0)",
        "file_get_contents('@/a.txt', false, null, -6)", "file_get_contents('@/a.txt', false, null, 0, -1)", "file_get_contents('@/a.txt', false, null, 100)",
        "file_get_contents('@/a.txt', false, null, 3, 100)", "file_get_contents('php://memory')", "file_get_contents('file://' . '@/a.txt')", "file_get_contents('@/d/in.txt')",
        "file_get_contents('nowrapper://x')", "file_get_contents('@/a.txt/x')", "file_get_contents()", "file_get_contents([])", "file_get_contents('@/crlf.txt')",
    ];
    for g in gets {
        out.push(one(TREE, g));
    }

    let puts: &[&str] = &[
        "file_put_contents('@/p.txt', 'abc')", "file_put_contents('@/p.txt', ['a', 'b', 'c'])", "file_put_contents('@/p.txt', 12345)", "file_put_contents('@/p.txt', 1.5)",
        "file_put_contents('@/p.txt', true)", "file_put_contents('@/p.txt', null)", "file_put_contents('@/p.txt', '')", "file_put_contents('@/missing/p.txt', 'x')",
        "file_put_contents('@/d', 'x')", "file_put_contents('', 'x')", "file_put_contents('@/p.txt')",
    ];
    for p in puts {
        out.push(seq(p, &[p, "file_get_contents('@/p.txt')"]));
    }
    out.push(seq("put append", &["file_put_contents('@/a.txt', 'more', FILE_APPEND)", "file_put_contents('@/a.txt', '!', FILE_APPEND | LOCK_EX)", "file_get_contents('@/a.txt')", "file_put_contents('@/a.txt', 'over', LOCK_EX)", "file_get_contents('@/a.txt')"]));
    out.push(seq("put resource", &["$h = fopen('@/a.txt', 'r')", "file_put_contents('@/q.txt', $h)", "file_get_contents('@/q.txt')"]));
    out.push(seq("put array append", &["file_put_contents('@/a.txt', ['x', 'y'], FILE_APPEND)", "file_get_contents('@/a.txt')"]));
    out.push(seq("put to data/php", &["file_put_contents('php://memory', 'x')", "file_put_contents('php://output', 'direct')", "OUT()", "file_put_contents('data:,x', 'y')"]));

    let files = [
        "file('@/a.txt')", "file('@/a.txt', FILE_IGNORE_NEW_LINES)", "file('@/b.txt')", "file('@/b.txt', FILE_IGNORE_NEW_LINES)", "file('@/crlf.txt')",
        "file('@/crlf.txt', FILE_IGNORE_NEW_LINES)", "file('@/crlf.txt', FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES)", "file('@/crlf.txt', FILE_SKIP_EMPTY_LINES)",
        "file('@/empty.txt')", "file('@/missing')", "file('@/a.txt', 99)", "file('@/a.txt', FILE_SKIP_EMPTY_LINES | FILE_IGNORE_NEW_LINES)", "file('data:,a%0A%0Ab%0A', FILE_IGNORE_NEW_LINES)",
        "file('data:,a%0A%0Ab%0A', FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES)", "file('data:,x%0D', FILE_IGNORE_NEW_LINES)",
    ];
    for f in files {
        out.push(one(TREE, f));
    }

    out.push(seq("csv write", &[
        "$h = fopen('php://memory', 'w+')", "fputcsv($h, ['a', 'b', 'c'])", "fputcsv($h, ['has space', 'q\"uote', 'com,ma'])", "fputcsv($h, ['', null, 5, 1.5, true, false])",
        "fputcsv($h, ['x;y', 'z'], ';')", "fputcsv($h, ['a b', 'c'], ',', \"'\")", "fputcsv($h, ['line\nbreak', 'tab\there'])", "fputcsv($h, ['back\\\\slash', 'a\\\\\"b'])",
        "fputcsv($h, ['a', 'b'], ',', '\"', '\\\\', \"\\r\\n\")", "rewind($h)", "stream_get_contents($h)",
    ]));
    out.push(seq("csv read", &[
        "$h = fopen('php://memory', 'w+')", "fwrite($h, \"a,b,c\\n1,2,3\\n\\n\\\"q,1\\\",\\\"x\\\"\\\"y\\\",z\\n\\\"multi\\nline\\\",end\\n  sp , a \\n\")", "rewind($h)",
        "fgetcsv($h)", "fgetcsv($h)", "fgetcsv($h)", "fgetcsv($h)", "fgetcsv($h)", "fgetcsv($h)", "fgetcsv($h)", "feof($h)",
    ]));
    for line in [
        "a,b,c", "a,,c", ",", "", "a", "\"a\",\"b\"", "\"a,b\",c", "\"a\"\"b\",c", " a , b ", "a,\"b", "\"a\" x,b", "a,b,", ",,", "\"\"", "a\\\"b,c", "\"a\\\"b\",c", "  \"a\" ,b",
        "x,\"y\nz\",w", "a;b",
    ] {
        let escaped = line.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        out.push(one(TREE, &format!("str_getcsv(\"{escaped}\")")));
    }
    out.push(one(TREE, "str_getcsv('a;b;c', ';')"));
    out.push(one(TREE, "str_getcsv(\"'a;b';c\", ';', \"'\")"));
    out.push(one(TREE, "str_getcsv('a,b', 'xx')"));
    out.push(one(TREE, "str_getcsv('a,b', ',', '')"));

    out.push(seq("fprintf", &["$h = fopen('php://memory', 'w+')", "fprintf($h, '%s-%05d', 'a', 42)", "vfprintf($h, '%s/%s', ['x', 'y'])", "rewind($h)", "stream_get_contents($h)", "fprintf($h)"]));
    out.push(seq("tmpfile", &["$h = tmpfile()", "is_resource($h)", "fwrite($h, 'temp data')", "rewind($h)", "fread($h, 100)", "stream_get_meta_data($h)['mode']", "fclose($h)", "is_resource($h)"]));
    out.push(seq("fgets after write", &["$h = fopen('php://memory', 'w+')", "fwrite($h, \"l1\\nl2\\nl3\")", "rewind($h)", "fgets($h)", "fgets($h)", "feof($h)", "fgets($h)", "feof($h)", "fgets($h)"]));
    out.push(seq("write return", &["$h = fopen('@/w.txt', 'w')", "fwrite($h, 'abcdef', 3)", "fwrite($h, 'xyz', 0)", "fwrite($h, '')", "fwrite($h, 'k', -1)", "fwrite($h, 5)", "fputs($h, 'zz')", "fclose($h)", "file_get_contents('@/w.txt')"]));
    out.push(seq("write overlap", &["$h = fopen('@/a.txt', 'r+')", "fseek($h, 3)", "fwrite($h, 'XYZ')", "ftell($h)", "fseek($h, 20)", "fwrite($h, 'end')", "fclose($h)", "strlen(file_get_contents('@/a.txt'))", "bin2hex(substr(file_get_contents('@/a.txt'), 10, 14))"]));
    out
}
