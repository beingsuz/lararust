use crate::harness::{Case, case, one};

const TREE: &[(&str, &str)] = &[
    ("a.txt", "hello\nworld\n"),
    ("b.txt", "bee"),
    ("empty.txt", ""),
    ("d/in.txt", "inner"),
    ("d/sub/deep.txt", "deep"),
    ("d/sub/other.log", "log"),
    ("e/", ""),
    (".hidden", "h"),
    ("link->a.txt", "a.txt"),
    ("broken->nowhere", "nowhere"),
    ("dlink->d", "d"),
    ("x.php", "<?php"),
    ("y.PHP", "<?php"),
    ("sp ace.txt", "s"),
    ("{b}.txt", "braces"),
];

fn seq(label: &str, lines: &[&str]) -> Case {
    case(label, TREE, lines)
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();

    let paths = ["a.txt", "d", "missing", "link", "broken", "dlink", "e", "empty.txt", ".hidden", "d/in.txt/x", "d/../a.txt", "a.txt/"];
    for p in paths {
        for f in ["file_exists", "is_file", "is_dir", "is_link", "is_readable", "is_writable", "is_writeable", "is_executable"] {
            out.push(one(TREE, &format!("{f}('@/{p}')")));
        }
        for f in ["filesize", "filemtime", "filetype", "fileperms('@/X') & 0777", "fileowner == 0", "stat('@/X')['size']", "lstat('@/X')['size']"] {
            let line = if f.contains("== 0") {
                format!("is_int({}('@/{p}'))", f.split(' ').next().unwrap())
            } else if f.contains("@/X") {
                f.replace("@/X", &format!("@/{p}"))
            } else {
                format!("{f}('@/{p}')")
            };
            out.push(one(TREE, &line));
        }
    }
    for p in ["''", "'x\\0y'", "'file://' . '@/a.txt'", "'php://memory'", "'data:,x'"] {
        for f in ["file_exists", "is_file", "is_dir", "is_readable", "filesize"] {
            out.push(one(TREE, &format!("{f}({p})")));
        }
    }

    out.push(seq("touch", &[
        "touch('@/new.txt')", "file_exists('@/new.txt')", "filesize('@/new.txt')", "touch('@/new.txt', 1000000)", "filemtime('@/new.txt')", "fileatime('@/new.txt')",
        "touch('@/new.txt', 2000000, 3000000)", "filemtime('@/new.txt')", "fileatime('@/new.txt')", "touch('@/a.txt', 5)", "file_get_contents('@/a.txt')",
        "touch('@/missing/new.txt')", "touch('@/d')", "touch('')", "touch('@/n2.txt', null, 5)", "is_int(filectime('@/a.txt'))",
    ]));
    out.push(seq("unlink", &["unlink('@/a.txt')", "file_exists('@/a.txt')", "unlink('@/a.txt')", "unlink('@/d')", "unlink('@/link')", "file_exists('@/link')", "file_exists('@/a.txt')", "unlink('@/broken')", "unlink('@/e')", "unlink('')"]));
    out.push(seq("mkdir", &[
        "mkdir('@/n1')", "is_dir('@/n1')", "mkdir('@/n1')", "mkdir('@/zz/n2')", "mkdir('@/zz/n2/n3', 0777, true)", "is_dir('@/zz/n2/n3')", "mkdir('@/zz/n2/n3', 0777, true)",
        "mkdir('@/a.txt/n')", "mkdir('@/a.txt/n', 0777, true)", "mkdir('@/m700', 0700)", "fileperms('@/m700') & 0777", "mkdir('@/m750/x', 0750, true)", "fileperms('@/m750') & 0777", "fileperms('@/m750/x') & 0777",
        "mkdir('@/m777', 0777)", "fileperms('@/m777') & 0777", "mkdir('')", "mkdir('@/d')", "mkdir('@/a.txt')", "mkdir('@/trail/', 0755)", "is_dir('@/trail')", "mkdir('@/p/q/', 0755, true)",
    ]));
    out.push(seq("rmdir", &["rmdir('@/e')", "is_dir('@/e')", "rmdir('@/e')", "rmdir('@/d')", "rmdir('@/a.txt')", "rmdir('@/missing')", "rmdir('@/dlink')", "is_dir('@/d')", "rmdir('')"]));
    out.push(seq("rename", &[
        "rename('@/a.txt', '@/r.txt')", "file_exists('@/a.txt')", "file_get_contents('@/r.txt')", "rename('@/missing', '@/x')", "rename('@/b.txt', '@/r.txt')", "file_get_contents('@/r.txt')",
        "rename('@/e', '@/e2')", "is_dir('@/e2')", "rename('@/d', '@/e2')", "rename('@/d', '@/e3/x/y')", "rename('@/r.txt', '@/d')", "rename('@/e2', '@/d')", "rename('', '')",
    ]));
    out.push(seq("copy", &[
        "copy('@/a.txt', '@/c.txt')", "file_get_contents('@/c.txt')", "copy('@/missing', '@/c2.txt')", "file_exists('@/c2.txt')", "copy('@/a.txt', '@/c.txt')", "copy('@/b.txt', '@/c.txt')", "file_get_contents('@/c.txt')",
        "copy('@/d', '@/c3')", "copy('@/a.txt', '@/nodir/c')", "copy('@/a.txt', '@/d')", "copy('@/a.txt', '@/a.txt')", "file_get_contents('@/a.txt')", "copy('@/empty.txt', '@/c4')", "filesize('@/c4')", "copy('', '@/c5')",
        "copy('data:,xyz', '@/c6')", "file_get_contents('@/c6')", "copy('@/a.txt', 'php://memory')",
    ]));
    for p in ["a.txt", "d/../a.txt", "d/./sub", "link", "broken", "dlink/sub", "missing", "", "d/sub/../..", ".", "d//sub", "a.txt/..", "e/"] {
        out.push(one(TREE, &format!("realpath('@/{p}')")));
    }
    out.push(one(TREE, "realpath('')==getcwd()"));
    out.push(seq("tempnam", &[
        "$t := tempnam('@', 'pre')", "str_starts_with(basename($t), 'pre')", "strlen(basename($t))", "file_exists($t)", "filesize($t)", "fileperms($t) & 0777", "dirname($t) == '@'",
        "$u := tempnam('@/d', '')", "strlen(basename($u))", "$v := tempnam('@/d/', 'a/b/c')", "str_starts_with(basename($v), 'c')", "$w := tempnam('@', str_repeat('p', 100))", "strlen(basename($w))",
    ]));
    out.push(one(TREE, "sys_get_temp_dir()"));

    for (label, line) in [
        ("scandir", "scandir('@')"), ("scandir d", "scandir('@/d')"), ("scandir desc", "scandir('@/d', SCANDIR_SORT_DESCENDING)"), ("scandir asc", "scandir('@/d', SCANDIR_SORT_ASCENDING)"),
        ("scandir e", "scandir('@/e')"), ("scandir missing", "scandir('@/missing')"), ("scandir file", "scandir('@/a.txt')"), ("scandir empty", "scandir('')"), ("scandir link", "scandir('@/dlink')"),
    ] {
        out.push(one(TREE, line).with_label(label));
    }
    out.push(seq("opendir", &[
        "$h = opendir('@/d')", "RDIR($h)", "readdir($h)", "rewinddir($h)", "RDIR($h)", "closedir($h)", "is_resource($h)", "readdir($h)",
        "opendir('@/missing')", "opendir('@/a.txt')", "opendir('')", "$g = opendir('@/e')", "count(RDIR($g))",
    ]));

    let globs = [
        "*", "*.txt", "*.TXT", "?.txt", "[ab].txt", "[!a].txt", "[a-b].txt", ".*", "*/", "d/*", "d/*/*", "d/*/*.txt", "*/*.txt", "d/sub/*", "d/sub/*.{txt,log}", "{a,b}.txt", "{b,a}.txt", "*.{php,PHP}",
        "{x,y}.{php,PHP}", "missing*", "missing", "a.txt", "d", "d/", "*link", "\\{b\\}.txt", "?", "??", "sp*", "[[:alpha:]].txt", "*.t[x]t", "d/../*.txt", "nonexistent/*", "d/sub/deep.txt", "{d,e}/*", "{e,d}/*",
        "[", "[a", "*[", "d/s*/", "d/*/",
    ];
    for g in globs {
        out.push(one(TREE, &format!("glob('@/{g}')")));
        out.push(one(TREE, &format!("glob('@/{g}', GLOB_BRACE)")));
    }
    for (flags, g) in [
        ("GLOB_MARK", "*"), ("GLOB_ONLYDIR", "*"), ("GLOB_ONLYDIR", "d/*"), ("GLOB_NOSORT", "*.txt"), ("GLOB_NOCHECK", "missing*"), ("GLOB_NOCHECK", "*.txt"), ("GLOB_MARK | GLOB_BRACE", "{d,e,a.txt}"),
        ("GLOB_ONLYDIR | GLOB_BRACE", "{d,e,a.txt}"), ("GLOB_NOESCAPE", "\\{b\\}.txt"), ("GLOB_NOESCAPE", "*"), ("GLOB_ERR", "*"), ("GLOB_NOCHECK | GLOB_BRACE", "{m1,m2}"), ("GLOB_MARK", "d/sub/*"),
    ] {
        out.push(one(TREE, &format!("glob('@/{g}', {flags})")));
    }
    out.push(one(TREE, "glob('@/*', 99999)"));
    out.push(one(TREE, "glob('')"));

    out.push(seq("chmod", &[
        "chmod('@/a.txt', 0600)", "fileperms('@/a.txt') & 0777", "chmod('@/a.txt', 0755)", "fileperms('@/a.txt')", "is_executable('@/a.txt')", "chmod('@/missing', 0644)", "chmod('@/d', 0500)", "fileperms('@/d') & 0777", "is_writable('@/d')",
        "chmod('@/d', 0755)", "chmod('@/a.txt', 0)", "is_readable('@/a.txt')",
        "chown('@/missing', 0)", "clearstatcache()", "clearstatcache(true, '@/a.txt')",
    ]));
    out.push(seq("symlinks", &[
        "symlink('@/a.txt', '@/s1')", "is_link('@/s1')", "readlink('@/s1')", "file_get_contents('@/s1')", "symlink('@/a.txt', '@/s1')", "readlink('@/a.txt')", "readlink('@/missing')", "filetype('@/s1')", "filetype('@/d')", "filetype('@/a.txt')",
        "link('@/a.txt', '@/h1')", "file_get_contents('@/h1')", "link('@/missing', '@/h2')", "stat('@/h1')['nlink']", "lstat('@/s1')['size']", "unlink('@/s1')", "file_exists('@/a.txt')",
    ]));
    out.push(seq("disk", &["is_float(disk_free_space('@'))", "is_float(disk_total_space('@'))", "disk_free_space('@/missing')", "is_float(diskfreespace('@/d'))", "disk_total_space('@/missing')"]));
    out.push(seq("cwd", &[
        "chdir('@/d')", "getcwd()", "file_exists('in.txt')", "file_get_contents('in.txt')", "realpath('sub')", "chdir('sub')", "getcwd()", "scandir('.')", "chdir('../..')", "getcwd()", "chdir('@/missing')", "chdir('@/a.txt')", "touch('rel.txt')", "file_exists('@/rel.txt')", "chdir('/')",
    ]));
    out.push(seq("umask", &["umask()", "umask(077)", "umask()", "touch('@/u.txt')", "fileperms('@/u.txt') & 0777", "mkdir('@/ud')", "fileperms('@/ud') & 0777", "umask(022)", "umask(01022)", "umask(022)"]));

    for p in [
        "", "a", "/", "//", "/a", "/a/", "a/b", "a/b/", "a//b", "/a/b/c.txt", "a/b/c.txt/", ".", "..", "./a", "../a", "a/.", "/.", "///a///b///", "a.b.c", "dir.d/file", "dir/.hidden", ".hidden",
        "C:\\\\win\\\\path", "x/y/", "/usr/local/lib", "no_slash", "trailing/slash//", "\\u{e9}/\\u{e8}",
    ] {
        out.push(one(TREE, &format!("dirname('{p}')")));
        out.push(one(TREE, &format!("basename('{p}')")));
        out.push(one(TREE, &format!("pathinfo('{p}')")));
    }
    for (p, extra) in [
        ("a/b/c/d", "2"), ("a/b/c/d", "3"), ("a/b/c/d", "10"), ("/a/b/c", "2"), ("/a/b/c", "3"), ("/a/b/c", "4"), ("a", "2"), ("", "2"), ("/", "5"), ("a/b", "0"), ("a/b", "-1"),
    ] {
        out.push(one(TREE, &format!("dirname('{p}', {extra})")));
    }
    for (p, suffix) in [
        ("a/b.txt", ".txt"), ("a/b.txt", "b.txt"), ("a/b.txt", "xt"), ("a/b.txt", ""), ("b.txt/", ".txt"), (".txt", ".txt"), ("a.tar.gz", ".gz"), ("a.tar.gz", ".tar.gz"), ("/", "/"), ("a/", "a"), ("x", "x"),
    ] {
        out.push(one(TREE, &format!("basename('{p}', '{suffix}')")));
    }
    for (p, f) in [
        ("/a/b/c.tar.gz", "PATHINFO_DIRNAME"), ("/a/b/c.tar.gz", "PATHINFO_BASENAME"), ("/a/b/c.tar.gz", "PATHINFO_EXTENSION"), ("/a/b/c.tar.gz", "PATHINFO_FILENAME"), ("/a/b/c.tar.gz", "PATHINFO_ALL"),
        ("/a/b/c", "PATHINFO_EXTENSION"), ("/a/b/c", "PATHINFO_FILENAME"), ("c.", "PATHINFO_EXTENSION"), ("c.", "PATHINFO_ALL"), (".htaccess", "PATHINFO_ALL"), (".htaccess", "PATHINFO_FILENAME"), ("", "PATHINFO_BASENAME"), ("", "PATHINFO_DIRNAME"),
        ("/a/b/c.txt", "PATHINFO_DIRNAME | PATHINFO_EXTENSION"), ("/a/b/c.txt", "PATHINFO_BASENAME | PATHINFO_FILENAME"), ("a/b", "PATHINFO_DIRNAME"), ("a", "PATHINFO_DIRNAME"), ("/a", "PATHINFO_DIRNAME"), ("a/b/", "PATHINFO_ALL"),
    ] {
        out.push(one(TREE, &format!("pathinfo('{p}', {f})")));
    }

    for (pattern, text, flags) in [
        ("*.txt", "a.txt", ""), ("*.txt", "a.php", ""), ("a?c", "abc", ""), ("a?c", "ac", ""), ("[abc]x", "bx", ""), ("[!abc]x", "bx", ""), ("[a-c]x", "dx", ""), ("*", "", ""), ("", "", ""), ("a*b*c", "aXXbYYc", ""),
        ("*/b", "a/b", ""), ("*/b", "a/x/b", ""), ("*/b", "a/x/b", ", FNM_PATHNAME"), ("a/*", "a/b/c", ", FNM_PATHNAME"), ("*", ".hidden", ""), ("*", ".hidden", ", FNM_PERIOD"), (".*", ".hidden", ", FNM_PERIOD"),
        ("ABC", "abc", ""), ("ABC", "abc", ", FNM_CASEFOLD"), ("a\\\\*", "a*", ""), ("a\\\\*", "a*", ", FNM_NOESCAPE"), ("a\\\\*", "a\\\\x", ", FNM_NOESCAPE"), ("[[:digit:]]*", "1abc", ""), ("[[:alpha:]]", "1", ""),
        ("a[", "a[", ""), ("[]]", "]", ""), ("[a-]", "-", ""), ("*.*", "noext", ""), ("**", "x", ""), ("a?", "a/", ", FNM_PATHNAME"), ("a/?", "a/.", ", FNM_PATHNAME | FNM_PERIOD"),
    ] {
        out.push(one(TREE, &format!("fnmatch('{pattern}', '{text}'{flags})")));
    }
    out
}

trait Relabel {
    fn with_label(self, label: &str) -> Self;
}

impl Relabel for Case {
    fn with_label(mut self, label: &str) -> Self {
        self.label = label.to_owned();
        self
    }
}
