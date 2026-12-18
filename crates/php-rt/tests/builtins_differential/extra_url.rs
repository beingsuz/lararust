use crate::harness::{Case, call};

pub fn cases() -> Vec<Case> {
    let urls = [
        "http://u:p@h:80/p?q#f", "http://example.com", "http://example.com/", "https://example.com:8080/path/to/page.php?x=1&y=2#top", "//example.com/path", "//example.com:81", "/just/a/path", "path/only", "", "?query=1", "#frag",
        "mailto:user@example.com", "mailto:user@example.com?subject=hi", "tel:+1234567890", "file:///etc/passwd", "file://host/path", "file:///C:/Windows/x.txt", "file:///c:/x", "javascript:alert(1)", "data:text/plain;base64,SGk=",
        "ftp://user:pass@ftp.example.com:21/dir/file.txt", "http://[::1]/", "http://[::1]:8080/path", "http://[2001:db8::1]:80/", "http://user@host", "http://user:@host", "http://:pass@host", "http://:@host", "http://host:", "http://host:/path",
        "http://host:0/", "http://host:65535/", "http://host:65536/", "http://host:99999/", "http://host:123456/", "http://host:abc/", "http://host:80abc/", "http://host:-1/", "http://host:+80/", "http://host:80:90/", "example.com:80", "example.com:80/path",
        "example.com:8080", "localhost:3000", "localhost:3000/x", "host:port", "a:b", "a:", ":80", ":", "::", "a.com:", "http:", "http:/", "http://", "http:///x", "http:///", "http://?", "http://#", "http://a?b", "http://a#b", "http://a?b#c", "http://a/?b#c",
        "http://a/b?c?d#e#f", "http://a/b#c?d", "http://a b/", "http://a/b c", "http://a/\\x01", "x://y", "x:y", "x:/y", "x://y/z", "1x://y", "x1://y", "+x://y", "x+y://z", "x.y://z", "x-y://z", "_x://y", "x_y://z", "a b://c",
        "http://user:pass:word@host", "http://u@s@host", "http://host/@x", "http://h@/", "http://@h/", "http://a@b@c", "/a:b", "/a:80", "a/b:c", "a/b:80/c", "a?b:c", "a#b:c", "http://a.com/p;x=1?y=2", "http://%41.com/%42", "http://ü.com/ü?ü#ü",
        "http://a.com:80?x", "http://a.com:80#x", "http://a.com:80", "//a.com:80/x?y#z", "//a.com@b.com", "///x", "////x", "//", "//?x", "//#x", "/?x", "/#x", "?", "#", "?#", "#?", "a?", "a#", "http://a.com?", "http://a.com#", "http://a.com/?", "http://a.com/#",
        "http://a.com/a/b/../c", "HTTP://A.COM/X", "Http://A.Com:80/X?Y#Z", "http://a.com//b", "http://a.com:8080//b", "scheme://user:pw@host:123/path;params?query=1#frag", "  http://a.com", "http://a.com  ", "\\\\server\\share", "c:\\x", "c:/x", "c:",
        "a.b.c", "1.2.3.4", "1.2.3.4:80", "http://1.2.3.4:80/", "news:comp.lang.php", "urn:isbn:0451450523", "git@github.com:user/repo.git", "ssh://git@github.com:22/user/repo.git", "ldap://[::1]/c=GB?objectClass?one", "http://a.com/\\t", "https://a.com/%20x",
        "/path?x=1&y=2", "path?x=1#f", "//host:80:90", "//[::1]", "//[::1]:80", "http://[::1", "http://::1]/", "http://[::1]x/", "http://a:1b/", "http://a:1", "http://a:12345", "http://a:123456", "http://a:/", "http://a::80/", "a:80/b:90", "a:80b",
        "123", "1:2", "12:34", "12:345678", "12:3456789", "12:34567/x", "12:345678/x", "k:1/x", "k:12345", "k:123456", "k:1234567",
    ];
    let mut out: Vec<Case> = urls.iter().map(|u| call("parse_url", &format!("\"{}\"", u.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$")))).collect();
    for component in 0..8 {
        for u in ["http://u:p@h:80/p?q#f", "http://example.com", "/path", "//h:1", "mailto:a@b", "", "http://h?", "http://h#"] {
            out.push(call("parse_url", &format!("'{u}', {component}")));
        }
    }
    out.extend(["'http://a.com', -1", "'http://a.com', 8", "'http://a.com', 99", "'http://a.com', -2", "'http://a.com', 'x'", "'http://a.com', null", "'http://a.com', []", "", "[]", "123", "null", "true", "'http://a.com', 1, 2"].iter().map(|a| call("parse_url", a)));
    out.extend(["'http://a.com:80', PHP_URL_PORT", "'http://a.com', PHP_URL_PORT", "'http://a.com/x', PHP_URL_PATH", "'http://a.com', PHP_URL_PATH", "'http://a.com/x?y=1', PHP_URL_QUERY", "'http://a.com#f', PHP_URL_FRAGMENT", "'http://u@a.com', PHP_URL_USER", "'http://u:p@a.com', PHP_URL_PASS", "'x://a', PHP_URL_SCHEME", "'x://a', PHP_URL_HOST"].iter().map(|a| call("parse_url", a)));
    out
}
