use crate::harness::{Case, case, one};

const TREE: &[(&str, &str)] = &[
    ("a.txt", "A"),
    ("b.txt", "BB"),
    ("c.log", "CCC"),
    (".hidden", "h"),
    ("sub/d.txt", "d"),
    ("sub/e.log", "ee"),
    ("sub/deep/f.txt", "f"),
    ("sub/deep/g.md", "g"),
    ("skip/h.txt", "h"),
    ("empty/", ""),
    ("link->a.txt", "a.txt"),
    ("dlink->sub", "sub"),
    ("lines.txt", "one\ntwo\n\nfour\nfive"),
    ("nl.txt", "x\ny\n"),
    ("crlf.txt", "p\r\nq\r\n"),
    ("data.csv", "a,b,c\n1,\"two words\",3\n\n\"multi\nline\",x,y\n"),
];

fn seq(label: &str, lines: &[&str]) -> Case {
    case(label, TREE, lines)
}

fn lines(items: Vec<String>) -> Vec<String> {
    items
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();

    for p in [
        "a.txt", "sub", "sub/", "missing", "sub/d.txt", "a", "x/y/", "/a", ".hidden", "a.b.c", "dir.d/file", "link", "dlink", "sub//", "a/", "sub/deep/g.md", "noext/", "x.tar.gz",
    ] {
        let ctor = format!("$i = new SplFileInfo('{}')", if p.starts_with('/') { p.to_owned() } else { format!("@/{p}") });
        let methods = [
            "getFilename()", "getPath()", "getPathname()", "getExtension()", "getBasename()", "getBasename('.txt')", "getBasename('.log')", "isFile()", "isDir()", "isLink()", "isReadable()", "isWritable()", "isExecutable()",
            "getRealPath()", "__toString()", "getType()", "getSize()", "is_int($i->getMTime())", "getPerms() & 0777", "getLinkTarget()", "getFileInfo()", "getPathInfo()",
        ];
        let mut all = vec![ctor];
        for m in methods {
            all.push(if let Some(rest) = m.strip_prefix("is_int($i->") { format!("is_int($i->{rest}") } else { format!("$i->{m}") });
        }
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        out.push(seq(&format!("info {p}"), &all));
    }
    out.push(seq("info classes", &[
        "$i = new SplFileInfo('@/a.txt')", "$i->setInfoClass('T_Info')", "$i->getFileInfo()", "$i->getPathInfo()", "$i->getFileInfo('SplFileInfo')", "$i->openFile()", "$i->openFile()->fgets()", "$i->openFile('r')->fgets()", "$i->setFileClass('SplTempFileObject')",
        "new T_Info('@/sub')", "(new T_Info('@/sub/'))->getFilename()", "$i instanceof Stringable", "get_class($i->getPathInfo())",
    ]));
    out.push(seq("info open errors", &["(new SplFileInfo('@/missing'))->openFile()", "(new SplFileInfo('@/sub'))->openFile()", "(new SplFileInfo('@/a.txt'))->openFile('x')", "(new SplFileInfo('@/missing'))->getSize()", "(new SplFileInfo('@/missing'))->getType()"]));

    out.push(seq("dir iter basic", &["$it = new DirectoryIterator('@')", "ITER($it)", "$it->valid()", "$it->key()", "$it->getFilename()", "$it->isDot()", "$it->rewind()", "$it->key()", "$it->valid()"]));
    out.push(seq("dir iter sorted", &["$it = new DirectoryIterator('@/sub')", "ITERS($it)", "ITERV($it)"]));
    out.push(seq("dir iter methods", &[
        "$it = new DirectoryIterator('@/sub')", "$it->getPath()", "$it->getPathname() == ''", "$it->seek(2)", "$it->key()", "$it->getFilename() != ''", "$it->isDot()", "$it->current() === $it", "$it->seek(100)", "$it->valid()", "$it->getFilename()", "$it->getPathname()", "$it->isDir()",
        "$it->rewind()", "$it->seek(0)", "$it->key()", "$it->next()", "$it->key()", "$it->__toString() == $it->getFilename()", "$it->getExtension() == ''",
    ]));
    out.push(seq("dir iter trailing slash", &["$it = new DirectoryIterator('@/sub/')", "$it->getPath()", "count(ITER($it))", "$it->getPathname() != ''"]));
    out.push(seq("dir iter errors", &["new DirectoryIterator('')", "new DirectoryIterator('@/missing')", "new DirectoryIterator('@/a.txt')", "new FilesystemIterator('@/missing')", "new RecursiveDirectoryIterator('@/missing')", "new RecursiveDirectoryIterator('')", "new FilesystemIterator('')"]));
    out.push(seq("dir iter empty", &["$it = new DirectoryIterator('@/empty')", "count(ITER($it))", "$it = new FilesystemIterator('@/empty')", "ITER($it)", "$it->valid()", "$it->current()", "$it->key()"]));
    out.push(seq("dir link", &["ITERS(new DirectoryIterator('@/dlink'))", "ITERS(new FilesystemIterator('@/dlink'))"]));

    let flag_sets = [
        ("default", ""), ("0", ", 0"), ("PATHNAME", ", FilesystemIterator::CURRENT_AS_PATHNAME"), ("PATHNAME|SKIP", ", FilesystemIterator::CURRENT_AS_PATHNAME | FilesystemIterator::SKIP_DOTS"),
        ("FILENAME", ", FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::SKIP_DOTS"), ("SELF", ", FilesystemIterator::CURRENT_AS_SELF | FilesystemIterator::SKIP_DOTS"),
        ("FILEINFO", ", FilesystemIterator::CURRENT_AS_FILEINFO | FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::SKIP_DOTS"),
        ("FILENAME|PATHNAME", ", FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::CURRENT_AS_PATHNAME | FilesystemIterator::SKIP_DOTS"),
        ("UNIX", ", FilesystemIterator::UNIX_PATHS | FilesystemIterator::SKIP_DOTS"), ("FOLLOW", ", FilesystemIterator::FOLLOW_SYMLINKS | FilesystemIterator::SKIP_DOTS"),
        ("SKIP only", ", FilesystemIterator::SKIP_DOTS"), ("NEW_CURRENT_AND_KEY", ", FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::CURRENT_AS_FILEINFO | FilesystemIterator::SKIP_DOTS"),
    ];
    for (label, f) in flag_sets {
        out.push(seq(&format!("fsi {label}"), &[
            &format!("$it = new FilesystemIterator('@/sub'{f})"), "ITER($it)", "$it->getFlags()", "$it->current()", "$it->key()",
        ]));
        out.push(seq(&format!("rdi {label}"), &[&format!("$it = new RecursiveDirectoryIterator('@/sub'{f})"), "ITER($it)", "$it->getFlags()"]));
    }
    out.push(seq("fsi setFlags", &[
        "$it = new FilesystemIterator('@/sub')", "$it->setFlags(FilesystemIterator::CURRENT_AS_PATHNAME)", "$it->getFlags()", "ITERS($it)", "$it->setFlags(FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::SKIP_DOTS)", "$it->getFlags()", "ITERS($it)",
    ]));
    out.push(seq("fsi info class", &["$it = new FilesystemIterator('@/sub')", "$it->setInfoClass('T_Info')", "$it->rewind()", "get_class($it->current())", "$it->current()->getFilename() != ''"]));

    out.push(seq("rdi manual", &[
        "$it = new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS)", "$it->rewind()", "$it->valid()", "$it->getSubPath()", "$it->getSubPathname() == $it->getFilename()", "$it->hasChildren()", "$it->hasChildren(true)",
    ]));
    out.push(seq("rdi children", &[
        "$it = new RecursiveDirectoryIterator('@/sub', FilesystemIterator::SKIP_DOTS)", "$c = $it->getChildren()", "$c->getSubPath()", "$c->getPath()", "$it->getSubPath()",
        "$it = new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS)", "$it->rewind()", "$it->getFlags()", "count(ITER($it))",
    ]));

    for (mode_name, mode) in [("LEAVES", "RecursiveIteratorIterator::LEAVES_ONLY"), ("SELF", "RecursiveIteratorIterator::SELF_FIRST"), ("CHILD", "RecursiveIteratorIterator::CHILD_FIRST")] {
        for (fname, f) in [("skip", "FilesystemIterator::SKIP_DOTS"), ("dots", "0"), ("filename", "FilesystemIterator::SKIP_DOTS | FilesystemIterator::KEY_AS_FILENAME"), ("pathname", "FilesystemIterator::SKIP_DOTS | FilesystemIterator::CURRENT_AS_PATHNAME"), ("follow", "FilesystemIterator::SKIP_DOTS | FilesystemIterator::FOLLOW_SYMLINKS")] {
            let make = format!("$r = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('@', {f}), {mode})");
            out.push(seq(&format!("rii {mode_name} {fname}"), &[&make, "ITERS($r)", "ITER($r)"]));
        }
        for depth in ["-1", "0", "1", "2"] {
            let make = format!("$r = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS), {mode})");
            out.push(seq(&format!("rii depth {depth} {mode_name}"), &[&make, &format!("$r->setMaxDepth({depth})"), "$r->getMaxDepth()", "ITERS($r)"]));
        }
        out.push(seq(&format!("rii steps {mode_name}"), &[
            &format!("$r = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('@/sub', FilesystemIterator::SKIP_DOTS), {mode})"),
            "$r->rewind()", "$r->valid()", "$r->getDepth()", "$r->getSubPath()", "$r->getSubPathname()", "$r->key()", "$r->current()", "$r->next()", "$r->getDepth()", "$r->getSubPathname()", "$r->next()", "$r->getDepth()",
            "$r->next()", "$r->getDepth()", "$r->next()", "$r->getDepth()", "$r->next()", "$r->valid()", "$r->getDepth()", "$r->next()", "$r->valid()", "$r->getDepth()", "$r->key()", "$r->current()",
            "get_class($r->getInnerIterator())", "get_class($r->getSubIterator())", "get_class($r->getSubIterator(0))", "$r->getSubIterator(5)", "$r->getSubIterator(-1)",
        ]));
        out.push(seq(&format!("rii hooks {mode_name}"), &[
            &format!("$r = new T_Hooks(new RecursiveDirectoryIterator('@/sub', FilesystemIterator::SKIP_DOTS), {mode})"), "ITERS($r)", "$r->log",
        ]));
        out.push(seq(&format!("rii hooks order {mode_name}"), &[
            &format!("$r = new T_Hooks(new RecursiveDirectoryIterator('@/sub', FilesystemIterator::SKIP_DOTS), {mode})"), "ITER($r)", "$r->log", "ITERV($r)", "$r->log",
        ]));
        out.push(seq(&format!("rii array {mode_name}"), &[
            &format!("$r = new RecursiveIteratorIterator(new RecursiveArrayIterator([1, [2, 3, [4]], 5, [], [[6]]]), {mode})"), "ITER($r)", "$r->getDepth()", "ITERV($r)",
        ]));
        out.push(seq(&format!("rii array depth {mode_name}"), &[
            &format!("$r = new RecursiveIteratorIterator(new RecursiveArrayIterator(['a' => 1, 'b' => ['c' => 2, 'd' => ['e' => 3]]]), {mode})"), "$r->setMaxDepth(1)", "ITER($r)", "$r->setMaxDepth(0)", "ITER($r)",
        ]));
    }
    out.push(seq("rii errors", &[
        "new RecursiveIteratorIterator(new ArrayIterator([1]))", "new RecursiveIteratorIterator(5)", "$r = new RecursiveIteratorIterator(new RecursiveArrayIterator([1]))", "$r->setMaxDepth(-2)", "$r->setMaxDepth(-1)", "$r->getMaxDepth()", "$r->setMaxDepth(3)", "$r->getMaxDepth()",
        "$r->getDepth()", "$r->valid()", "$r->current()", "$r->key()",
    ]));
    out.push(seq("rii aggregate", &["$r = new RecursiveIteratorIterator(new RecursiveArrayIterator([[1, 2], 3]), RecursiveIteratorIterator::SELF_FIRST)", "ITERV($r)", "$r->callHasChildren()", "ITERV($r)"]));
    out.push(seq("rii reuse", &["$r = new RecursiveIteratorIterator(new RecursiveDirectoryIterator('@/sub', FilesystemIterator::SKIP_DOTS))", "count(ITER($r))", "count(ITER($r))", "ITERS($r) == ITERS($r)"]));
    out.push(seq("rii T_Dir", &["$r = new RecursiveIteratorIterator(new T_Dir('@/sub', FilesystemIterator::SKIP_DOTS))", "ITERS($r)", "get_class($r->getInnerIterator())", "$r->getSubPathname() != ''"]));

    out.push(seq("filter iterator", &[
        "$f = new T_NoTxt(new FilesystemIterator('@'))", "ITERS($f)", "ITER($f)", "$f->valid()", "$f->getInnerIterator() instanceof FilesystemIterator", "ITERV(new T_NoTxt(new FilesystemIterator('@/sub', FilesystemIterator::SKIP_DOTS)))",
    ]));
    out.push(seq("filter counter", &[
        "$f = new T_Counter(new ArrayIterator([1, 2, 3, 4, 5, 6]))", "ITER($f)", "$f->seen", "$f->rewind()", "$f->current()", "$f->key()", "$f->next()", "$f->current()", "$f->seen",
        "$g = new T_Counter(new ArrayIterator([1, 3, 5]))", "ITER($g)", "$g->valid()", "$g->current()", "$g->key()", "$g->seen",
    ]));
    out.push(seq("recursive filter", &[
        "$r = new RecursiveIteratorIterator(new T_NoSkip(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS)), RecursiveIteratorIterator::SELF_FIRST)", "ITERS($r)",
        "$r2 = new RecursiveIteratorIterator(new T_NoSkip(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS)))", "ITERS($r2)",
        "$f = new T_NoSkip(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS))", "$f->rewind()", "get_class($f->getChildren())", "$f->hasChildren() === $f->getInnerIterator()->hasChildren()",
    ]));
    out.push(seq("callback filter", &[
        "ITERS(new CallbackFilterIterator(new FilesystemIterator('@'), @only_txt))", "ITERS(new CallbackFilterIterator(new FilesystemIterator('@'), @not_txt))", "ITERS(new CallbackFilterIterator(new FilesystemIterator('@'), @is_dir_cb))",
        "ITER(new CallbackFilterIterator(new ArrayIterator(['a' => 1, 'b' => 2, 'c' => 3]), @key_not_b))", "ITER(new CallbackFilterIterator(new ArrayIterator([1, 2, 3, 4]), @even))",
        "ITERS(new RecursiveIteratorIterator(new RecursiveCallbackFilterIterator(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS), @not_skip), RecursiveIteratorIterator::SELF_FIRST))",
        "ITERS(new RecursiveIteratorIterator(new RecursiveCallbackFilterIterator(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS), @only_txt)))",
        "ITERS(new RecursiveIteratorIterator(new ParentIterator(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS)), RecursiveIteratorIterator::SELF_FIRST))",
    ]));

    out.push(seq("iterator iterator", &[
        "$i = new IteratorIterator(new ArrayIterator(['a' => 1, 'b' => 2]))", "$i->valid()", "$i->current()", "$i->rewind()", "$i->valid()", "$i->current()", "$i->key()", "$i->next()", "$i->current()", "$i->next()", "$i->valid()", "$i->current()", "$i->key()",
        "ITER(new IteratorIterator(new ArrayObject([5, 6])))", "get_class((new IteratorIterator(new ArrayObject([5])))->getInnerIterator())", "new IteratorIterator([1])", "new IteratorIterator(5)", "ITER(new IteratorIterator(new IteratorIterator(new ArrayIterator([7]))))",
    ]));
    for (o, l) in [("0", "-1"), ("1", "3"), ("2", "1"), ("0", "0"), ("3", "-1"), ("10", "2"), ("4", "5"), ("0", "100")] {
        out.push(seq(&format!("limit {o} {l}"), &[&format!("$l = new LimitIterator(new ArrayIterator([10, 20, 30, 40, 50]), {o}, {l})"), "ITER($l)", "$l->getPosition()", "ITER($l)", "$l->valid()"]));
    }
    out.push(seq("limit seek", &[
        "$l = new LimitIterator(new ArrayIterator([10, 20, 30, 40, 50]), 1, 3)", "$l->rewind()", "$l->seek(2)", "$l->current()", "$l->getPosition()", "$l->seek(1)", "$l->current()", "$l->seek(0)", "$l->seek(4)", "$l->seek(3)", "$l->current()", "$l->key()",
        "new LimitIterator(new ArrayIterator([1]), -1)", "new LimitIterator(new ArrayIterator([1]), 0, -2)", "ITER(new LimitIterator(new ArrayIterator([1, 2, 3])))",
    ]));
    out.push(seq("infinite", &["ITER(new LimitIterator(new InfiniteIterator(new ArrayIterator([1, 2, 3])), 0, 8))", "ITER(new LimitIterator(new InfiniteIterator(new ArrayIterator([])), 0, 3))", "ITER(new LimitIterator(new InfiniteIterator(new ArrayIterator(['a' => 1])), 0, 3))"]));
    out.push(seq("no rewind", &[
        "$a = new ArrayIterator([1, 2, 3, 4])", "$n = new NoRewindIterator($a)", "$n->rewind()", "$n->current()", "$n->next()", "$n->rewind()", "$n->current()", "ITER($n)", "ITER($n)", "$n->valid()",
    ]));
    out.push(seq("append", &[
        "$a = new AppendIterator()", "$a->valid()", "$a->append(new ArrayIterator([1, 2]))", "$a->append(new ArrayIterator([3]))", "$a->append(new ArrayIterator([]))", "$a->append(new ArrayIterator(['k' => 4]))", "ITER($a)", "$a->getIteratorIndex()",
        "$a->rewind()", "$a->getIteratorIndex()", "$a->current()", "$a->next()", "$a->next()", "$a->getIteratorIndex()", "$a->current()", "count($a->getArrayIterator())", "$a->next()", "$a->next()", "$a->valid()", "$a->getIteratorIndex()",
        "ITER(new AppendIterator())", "$b = new AppendIterator()", "$b->append(new ArrayIterator([]))", "ITER($b)", "$b->valid()",
    ]));
    out.push(seq("empty iterator", &["$ex = new EmptyIterator()", "$ex->valid()", "$ex->rewind()", "$ex->next()", "$ex->current()", "$ex->key()", "ITER($ex)", "$ex instanceof Iterator"]));
    out.push(seq("caching", &[
        "$c = new CachingIterator(new ArrayIterator(['a', 'b', 'c']))", "$c->rewind()", "$c->valid()", "$c->current()", "$c->hasNext()", "$c->__toString()", "$c->next()", "$c->current()", "$c->hasNext()", "$c->next()", "$c->hasNext()", "$c->next()", "$c->valid()", "$c->hasNext()",
        "ITER($c)", "$d = new CachingIterator(new ArrayIterator(['x' => 1, 'y' => 2]), CachingIterator::FULL_CACHE)", "ITER($d)", "$d->getCache()", "count($d)", "$d['x']", "$d->getFlags()",
        "$ex = new CachingIterator(new ArrayIterator([1, 2]), CachingIterator::TOSTRING_USE_KEY)", "$ex->rewind()", "$ex->__toString()", "$ex->next()", "$ex->__toString()",
    ]));
    out.push(seq("iterator class checks", &[
        "new ArrayIterator([]) instanceof Traversable", "new RecursiveArrayIterator([]) instanceof RecursiveIterator", "new LimitIterator(new ArrayIterator([])) instanceof OuterIterator", "new RecursiveDirectoryIterator('@') instanceof SeekableIterator",
        "new RecursiveDirectoryIterator('@') instanceof FilesystemIterator", "new RecursiveDirectoryIterator('@') instanceof SplFileInfo", "new SplFileObject('@/a.txt') instanceof RecursiveIterator", "new DirectoryIterator('@') instanceof Iterator",
        "new T_NoTxt(new ArrayIterator([])) instanceof IteratorIterator", "new T_NoSkip(new RecursiveArrayIterator([])) instanceof RecursiveIterator", "new EmptyIterator() instanceof Traversable", "new SplFileInfo('x') instanceof Stringable",
        "new T_Hooks(new RecursiveArrayIterator([])) instanceof OuterIterator", "new AppendIterator() instanceof IteratorIterator", "new CachingIterator(new ArrayIterator([])) instanceof Countable",
    ]));

    let file_flag_sets = [
        ("none", "0"), ("drop", "SplFileObject::DROP_NEW_LINE"), ("ahead", "SplFileObject::READ_AHEAD"), ("skip", "SplFileObject::SKIP_EMPTY"), ("ahead|skip", "SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY"),
        ("drop|ahead|skip", "SplFileObject::DROP_NEW_LINE | SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY"), ("drop|skip", "SplFileObject::DROP_NEW_LINE | SplFileObject::SKIP_EMPTY"), ("drop|ahead", "SplFileObject::DROP_NEW_LINE | SplFileObject::READ_AHEAD"),
        ("csv", "SplFileObject::READ_CSV"), ("csv|drop", "SplFileObject::READ_CSV | SplFileObject::DROP_NEW_LINE"), ("csv|drop|ahead|skip", "SplFileObject::READ_CSV | SplFileObject::DROP_NEW_LINE | SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY"),
        ("csv|ahead", "SplFileObject::READ_CSV | SplFileObject::READ_AHEAD"), ("csv|skip", "SplFileObject::READ_CSV | SplFileObject::SKIP_EMPTY"),
    ];
    for file in ["lines.txt", "nl.txt", "crlf.txt", "data.csv", "a.txt"] {
        for (label, f) in file_flag_sets {
            out.push(seq(&format!("fileobj {file} {label}"), &[
                &format!("$f = new SplFileObject('@/{file}')"), &format!("$f->setFlags({f})"), "$f->getFlags()", "ITER($f)", "$f->valid()", "$f->key()", "$f->current()", "$f->eof()", "$f->rewind()", "$f->current()", "$f->key()", "$f->valid()",
            ]));
        }
    }
    out.push(seq("fileobj manual", &[
        "$f = new SplFileObject('@/lines.txt')", "$f->key()", "$f->current()", "$f->key()", "$f->next()", "$f->key()", "$f->current()", "$f->fgets()", "$f->key()", "$f->fgets()", "$f->key()", "$f->current()", "$f->eof()", "$f->fgets()", "$f->fgets()", "$f->eof()", "$f->fgets()",
        "$f->rewind()", "$f->key()", "$f->fgets()", "$f->key()", "$f->ftell()", "$f->fgetc()", "$f->fgetc()", "$f->key()", "$f->ftell()", "$f->fread(3)", "$f->fread(0)", "$f->fseek(0)", "$f->current()", "$f->ftell()", "$f->fseek(100)", "$f->eof()", "$f->fseek(-1)",
    ]));
    for target in ["0", "1", "2", "3", "4", "5", "10"] {
        for (label, f) in [("none", "0"), ("drop|ahead|skip", "SplFileObject::DROP_NEW_LINE | SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY"), ("ahead", "SplFileObject::READ_AHEAD")] {
            out.push(seq(&format!("fileobj seek {target} {label}"), &["$f = new SplFileObject('@/lines.txt')", &format!("$f->setFlags({f})"), &format!("$f->seek({target})"), "$f->key()", "$f->current()", "$f->next()", "$f->key()", "$f->current()", "$f->valid()"]));
        }
    }
    out.push(seq("fileobj seek errors", &["$f = new SplFileObject('@/lines.txt')", "$f->seek(-1)", "$f->setMaxLineLen(-1)", "$f->setMaxLineLen(3)", "$f->getMaxLineLen()", "ITER($f)", "$f->setMaxLineLen(0)", "$f->fread(-1)"]));
    out.push(seq("fileobj csv", &[
        "$f = new SplFileObject('@/data.csv')", "$f->fgetcsv()", "$f->fgetcsv()", "$f->fgetcsv()", "$f->fgetcsv()", "$f->fgetcsv()", "$f->eof()", "$f->fgetcsv()",
        "$f->getCsvControl()", "$f->setCsvControl(';')", "$f->getCsvControl()", "$f->setCsvControl(';', \"'\", '\\\\')", "$f->getCsvControl()", "$f->rewind()", "$f->fgetcsv(',', '\"', '\\\\')",
    ]));
    out.push(seq("fileobj write", &[
        "$f = new SplFileObject('@/w.txt', 'w+')", "$f->fwrite('hello')", "$f->fwrite(\"\\nworld\\n\")", "$f->fwrite('abc', 2)", "$f->fwrite('abc', 0)", "$f->fputcsv(['a', 'b c', 'd\"e'])", "$f->fputcsv(['x', 'y'], ';', '\"', '\\\\', \"\\r\\n\")", "$f->fflush()", "$f->ftell()", "$f->rewind()", "ITER($f)",
        "$f->ftruncate(3)", "$f->rewind()", "$f->fgets()", "$f->fstat()['size']", "$f->flock(LOCK_EX)", "$f->flock(LOCK_UN)", "file_get_contents('@/w.txt')",
    ]));
    out.push(seq("fileobj open errors", &["new SplFileObject('@/missing')", "new SplFileObject('@/sub')", "new SplFileObject('')", "new SplFileObject('@/a.txt', 'zz')", "new SplFileObject('@/missing/x.txt', 'w')", "$f = new SplFileObject('@/a.txt')", "$f->getFilename()", "$f->getPathname()", "$f->getPath()", "$f->getSize()", "$f->isFile()", "$f->getExtension()", "$f->hasChildren()", "$f->getChildren()", "$f->fwrite('x')", "new SplFileObject('@/sub/')", "new SplFileObject('@/nl.txt', 'a+')"]));
    out.push(seq("fileobj read past eof", &["$f = new SplFileObject('@/nl.txt')", "$f->fgets()", "$f->fgets()", "$f->fgets()", "$f->fgets()", "$f->eof()", "$f->fgets()", "$f->current()", "$f->key()", "$f->valid()"]));
    out.push(seq("fileobj empty", &["$f = new SplFileObject('@/empty/../a.txt')", "ITER($f)", "touch('@/zero.txt')", "$g = new SplFileObject('@/zero.txt')", "ITER($g)", "$g->eof()", "$g->fgets()", "$g->current()", "$g->valid()", "$g->setFlags(SplFileObject::DROP_NEW_LINE | SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY)", "ITER($g)"]));
    out.push(seq("fileobj toString", &["$f = new SplFileObject('@/lines.txt')", "$f->__toString()", "$f->__toString()", "$f->key()", "$f->current()"]));
    out.push(seq("fileobj getCurrentLine", &["$f = new SplFileObject('@/lines.txt')", "$f->getCurrentLine()", "$f->getCurrentLine()", "$f->key()"]));
    out.push(seq("temp file object", &[
        "$t = new SplTempFileObject()", "$t->getPathname()", "$t->getFilename()", "$t->getPath()", "$t->fwrite(\"l1\\nl2\\nl3\")", "$t->rewind()", "ITER($t)", "$t->fstat()['size']",
        "$m = new SplTempFileObject(-1)", "$m->getPathname()", "$m->fwrite('x')", "$k = new SplTempFileObject(1024)", "$k->getPathname()", "$k->fputcsv(['a', 'b'])", "$k->rewind()", "$k->fgets()",
    ]));
    out.push(seq("fileobj via openFile", &["$q = (new SplFileInfo('@/lines.txt'))->openFile()", "$q->fgets()", "get_class($q)", "$p = (new SplFileInfo('@/w.txt'))->openFile('w')", "$p->fwrite('z')", "file_get_contents('@/w.txt')"]));
    out.push(seq("glob iterator", &["$g = new GlobIterator('@/*.txt')", "count($g)", "ITERS($g)", "count(new GlobIterator('@/*.none'))", "ITER(new GlobIterator('@/*.log', FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::CURRENT_AS_PATHNAME))"]));
    out.push(one(TREE, "ITERS(new RecursiveIteratorIterator(new RecursiveDirectoryIterator('@', FilesystemIterator::SKIP_DOTS | FilesystemIterator::KEY_AS_FILENAME | FilesystemIterator::CURRENT_AS_PATHNAME), RecursiveIteratorIterator::SELF_FIRST))"));
    let _ = lines;
    out
}
