use super::{Kind, NetError, NetResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub userinfo: Option<String>,
    pub host: String,
    pub port: u16,
    pub explicit_port: bool,
    pub target: String,
}

fn malformed(reason: &str) -> NetError {
    NetError::new(Kind::Url, 3, format!("URL rejected: {reason}"))
}

pub fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

pub fn remove_dot_segments(path: &str) -> String {
    if !path.contains('.') {
        return path.to_owned();
    }
    let mut out: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    let last = segments.len().saturating_sub(1);
    let mut trailing = false;
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            "." => trailing = i == last,
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                trailing = i == last;
            }
            other => {
                out.push(other);
                trailing = false;
            }
        }
    }
    let mut joined = out.join("/");
    if trailing && !joined.ends_with('/') {
        joined.push('/');
    }
    if path.starts_with('/') && !joined.starts_with('/') {
        joined.insert(0, '/');
    }
    joined
}

fn split_target(target: &str) -> (&str, &str) {
    match target.find('?') {
        Some(i) => (&target[..i], &target[i..]),
        None => (target, ""),
    }
}

fn normalize_target(raw: &str) -> String {
    let raw = raw.split('#').next().unwrap_or("");
    let (path, query) = split_target(raw);
    let path = if path.is_empty() { "/".to_owned() } else { remove_dot_segments(path) };
    format!("{path}{query}")
}

pub fn encode_unsafe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in crate::bytes::to_bytes(text).iter() {
        if *byte <= 0x20 || *byte >= 0x7f {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(*byte as char);
        }
    }
    out
}

impl Url {
    pub fn parse(input: &str) -> NetResult<Url> {
        if input.is_empty() {
            return Err(NetError::new(Kind::Url, 3, "No URL set"));
        }
        if input.bytes().any(|b| b <= 0x20 || b == 0x7f) {
            return Err(malformed("Malformed input to a URL function"));
        }
        let (scheme, rest) = match input.find("://") {
            Some(i) if i > 0 && input[..i].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) => {
                (input[..i].to_ascii_lowercase(), &input[i + 3..])
            }
            Some(_) => return Err(malformed("Malformed input to a URL function")),
            None => ("http".to_owned(), input),
        };
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let target = normalize_target(&rest[authority_end..]);
        let (userinfo, hostport) = match authority.rfind('@') {
            Some(i) => (Some(authority[..i].to_owned()), &authority[i + 1..]),
            None => (None, authority),
        };
        let (host, port_text) = if let Some(inner) = hostport.strip_prefix('[') {
            let Some(close) = inner.find(']') else {
                return Err(malformed("Bad IPv6 address"));
            };
            let after = &inner[close + 1..];
            let port = match after.strip_prefix(':') {
                Some(p) => Some(p),
                None if after.is_empty() => None,
                None => return Err(malformed("Bad IPv6 address")),
            };
            let host = &inner[..close];
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(malformed("Bad IPv6 address"));
            }
            (host.to_owned(), port)
        } else {
            match hostport.rfind(':') {
                Some(i) => (hostport[..i].to_owned(), Some(&hostport[i + 1..])),
                None => (hostport.to_owned(), None),
            }
        };
        if host.is_empty() {
            return Err(malformed("No host part in the URL"));
        }
        if host.contains(['%', '<', '>', '\\', '^', '`', '{', '|', '}', '"']) {
            return Err(malformed("Bad hostname"));
        }
        let fallback = default_port(&scheme);
        let (port, explicit_port) = match port_text {
            None | Some("") => (fallback.unwrap_or(0), false),
            Some(p) => match p.parse::<u16>() {
                Ok(n) if p.bytes().all(|b| b.is_ascii_digit()) => (n, true),
                _ => return Err(malformed("Port number was not a decimal number between 0 and 65535")),
            },
        };
        if fallback.is_none() {
            return Err(NetError::new(Kind::Protocol, 1, format!("Protocol \"{scheme}\" not supported")));
        }
        Ok(Url { scheme, userinfo, host, port, explicit_port, target })
    }

    pub fn is_tls(&self) -> bool {
        self.scheme == "https"
    }

    pub fn host_for_uri(&self) -> String {
        if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() }
    }

    pub fn host_header(&self) -> String {
        if default_port(&self.scheme) == Some(self.port) {
            self.host_for_uri()
        } else {
            format!("{}:{}", self.host_for_uri(), self.port)
        }
    }

    pub fn origin(&self) -> String {
        let port = if self.explicit_port { format!(":{}", self.port) } else { String::new() };
        let user = self.userinfo.as_ref().map(|u| format!("{u}@")).unwrap_or_default();
        format!("{}://{user}{}{port}", self.scheme, self.host_for_uri())
    }

    pub fn href(&self) -> String {
        format!("{}{}", self.origin(), self.target)
    }

    pub fn same_origin(&self, other: &Url) -> bool {
        self.scheme == other.scheme && self.host.eq_ignore_ascii_case(&other.host) && self.port == other.port
    }

    pub fn join(&self, reference: &str) -> String {
        let reference = encode_unsafe(reference.trim());
        if let Some(i) = reference.find("://")
            && reference[..i].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            && i > 0
        {
            return reference;
        }
        if let Some(rest) = reference.strip_prefix("//") {
            return format!("{}://{rest}", self.scheme);
        }
        let reference = reference.split('#').next().unwrap_or("").to_owned();
        let (base_path, base_query) = split_target(&self.target);
        let target = if reference.is_empty() {
            format!("{base_path}{base_query}")
        } else if reference.starts_with('/') {
            normalize_target(&reference)
        } else if reference.starts_with('?') {
            format!("{base_path}{reference}")
        } else {
            let dir = match base_path.rfind('/') {
                Some(i) => &base_path[..=i],
                None => "/",
            };
            normalize_target(&format!("{dir}{reference}"))
        };
        format!("{}{target}", self.origin())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_joins() {
        let url = Url::parse("http://Example.com:8080/a/b/../c?x=1#frag").unwrap();
        assert_eq!(url.target, "/a/c?x=1");
        assert_eq!(url.host_header(), "Example.com:8080");
        assert_eq!(url.join("d"), "http://Example.com:8080/a/d");
        assert_eq!(url.join("/z?q"), "http://Example.com:8080/z?q");
        assert_eq!(url.join("?y=2"), "http://Example.com:8080/a/c?y=2");
        assert_eq!(url.join("//other/p"), "http://other/p");
        assert_eq!(url.join("https://x.test/"), "https://x.test/");
        assert_eq!(Url::parse("https://h").unwrap().href(), "https://h/");
        assert_eq!(Url::parse("h.test/p").unwrap().href(), "http://h.test/p");
        assert_eq!(Url::parse("http://[::1]:81/").unwrap().host, "::1");
        assert_eq!(Url::parse("ftpx://x/").unwrap_err().code, 1);
        assert_eq!(Url::parse("http://:80/").unwrap_err().message, "URL rejected: No host part in the URL");
        assert_eq!(Url::parse("http://a b/").unwrap_err().code, 3);
        assert_eq!(Url::parse("http://h:99999/").unwrap_err().code, 3);
        assert_eq!(remove_dot_segments("/a/./b/../../c/"), "/c/");
    }
}
