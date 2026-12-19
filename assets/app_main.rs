use std::io::Read;
use std::sync::Arc;

use php_rt::{Array, Key, Value};

fn register_all() {
__REGISTER__}

fn query_array(query: &str) -> Value {
    let mut target = Value::from(Array::new());
    let _ = php_rt::builtins::parse_str(&[Value::from(query)], &mut target);
    target
}

fn server_vars(request: &tiny_http::Request, root: &str, query: &str, path: &str) -> Value {
    let mut server = Array::new();
    let mut set = |key: &str, value: Value| server.insert_key(Key::from_str(key), value);
    for header in request.headers() {
        let name = header.field.as_str().as_str().to_ascii_uppercase().replace('-', "_");
        let value = Value::from(header.value.as_str());
        match name.as_str() {
            "CONTENT_TYPE" | "CONTENT_LENGTH" => set(&name, value.clone()),
            _ => {}
        }
        set(&format!("HTTP_{name}"), value);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    set("REQUEST_METHOD", Value::from(request.method().as_str()));
    set("REQUEST_URI", Value::from(request.url()));
    set("QUERY_STRING", Value::from(query));
    set("PATH_INFO", Value::from(path));
    set("SERVER_PROTOCOL", Value::from("HTTP/1.1"));
    set("SERVER_SOFTWARE", Value::from("lararust"));
    set("GATEWAY_INTERFACE", Value::from("CGI/1.1"));
    set("SCRIPT_NAME", Value::from("/index.php"));
    set("PHP_SELF", Value::from("/index.php"));
    set("SCRIPT_FILENAME", Value::from(format!("{root}/public/index.php")));
    set("DOCUMENT_ROOT", Value::from(format!("{root}/public")));
    set("REMOTE_ADDR", Value::from(request.remote_addr().map(|a| a.ip().to_string()).unwrap_or_default()));
    set("SERVER_NAME", Value::from("localhost"));
    set("SERVER_PORT", Value::from("80"));
    set("REQUEST_TIME", Value::Int(now.as_secs() as i64));
    set("REQUEST_TIME_FLOAT", Value::Float(now.as_secs_f64()));
    for (key, value) in std::env::vars() {
        set(&key, Value::from(value));
    }
    Value::from(server)
}

fn cookies(request: &tiny_http::Request) -> Value {
    let mut out = Array::new();
    for header in request.headers().iter().filter(|h| h.field.equiv("Cookie")) {
        for pair in header.value.as_str().split(';') {
            if let Some((name, value)) = pair.trim().split_once('=') {
                let decoded = php_rt::builtins::urldecode(&[Value::from(value)]).unwrap_or_default();
                out.insert_key(Key::from_str(name), decoded);
            }
        }
    }
    Value::from(out)
}

fn mime_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn static_file(root: &str, path: &str) -> Option<std::path::PathBuf> {
    let decoded = php_rt::builtins::rawurldecode(&[Value::from(path)]).ok()?.to_php_string();
    if decoded.split('/').any(|part| part == "..") || decoded.ends_with(".php") {
        return None;
    }
    let public = std::path::Path::new(root).join("public");
    let candidate = public.join(decoded.trim_start_matches('/'));
    let resolved = candidate.canonicalize().ok()?;
    (resolved.starts_with(public.canonicalize().ok()?) && resolved.is_file()).then_some(resolved)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn disposition_param(header: &str, name: &str) -> Option<String> {
    header.split(';').map(str::trim).find_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().trim_matches('"').to_owned())
    })
}

fn encode_component(text: &str) -> String {
    php_rt::builtins::urlencode(&[Value::from(text)]).map(|v| v.to_php_string()).unwrap_or_default()
}

fn multipart(content_type: &str, raw: &[u8], uploads: &mut Vec<std::path::PathBuf>) -> (Value, Value) {
    let Some(boundary) = disposition_param(content_type, "boundary") else {
        return (Value::from(Array::new()), Value::from(Array::new()));
    };
    let delimiter = format!("--{boundary}").into_bytes();
    let mut fields = Vec::new();
    let mut files = Vec::new();
    let mut rest = raw;
    while let Some(start) = find(rest, &delimiter) {
        rest = &rest[start + delimiter.len()..];
        if rest.starts_with(b"--") {
            break;
        }
        let rest_part = rest.strip_prefix(b"\r\n").unwrap_or(rest);
        let Some(header_end) = find(rest_part, b"\r\n\r\n") else { break };
        let headers = String::from_utf8_lossy(&rest_part[..header_end]).into_owned();
        let content_start = header_end + 4;
        let Some(next) = find(&rest_part[content_start..], &delimiter) else { break };
        let content = &rest_part[content_start..content_start + next.saturating_sub(2)];
        rest = &rest_part[content_start + next..];
        let disposition = headers
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-disposition"))
            .unwrap_or_default()
            .to_owned();
        let part_type = headers
            .lines()
            .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-type")).map(|(_, v)| v.trim().to_owned()))
            .unwrap_or_default();
        let Some(name) = disposition_param(&disposition, "name") else { continue };
        match disposition_param(&disposition, "filename") {
            None => fields.push(format!("{}={}", encode_component(&name), encode_component(&String::from_utf8_lossy(content)))),
            Some(filename) => {
                let (base, suffix) = match name.find('[') {
                    Some(at) => (name[..at].to_owned(), name[at..].to_owned()),
                    None => (name.clone(), String::new()),
                };
                let (tmp, error) = if filename.is_empty() {
                    (String::new(), 4)
                } else {
                    let path = std::env::temp_dir().join(format!("php{:016x}", rand_suffix()));
                    match std::fs::write(&path, content) {
                        Ok(()) => {
                            uploads.push(path.clone());
                            (path.display().to_string(), 0)
                        }
                        Err(_) => (String::new(), 7),
                    }
                };
                let size = if error == 0 { content.len() } else { 0 };
                let short = filename.rsplit(['/', '\\']).next().unwrap_or(&filename).to_owned();
                for (key, value) in [
                    ("name", short),
                    ("full_path", filename.clone()),
                    ("type", part_type.clone()),
                    ("tmp_name", tmp),
                    ("error", error.to_string()),
                    ("size", size.to_string()),
                ] {
                    files.push(format!("{}={}", encode_component(&format!("{base}[{key}]{suffix}")), encode_component(&value)));
                }
            }
        }
    }
    let mut parsed_files = query_array(&files.join("&"));
    if let Value::Array(entries) = &mut parsed_files {
        let normalized: Vec<(Key, Value)> = entries
            .iter()
            .map(|(key, entry)| {
                let mut entry = entry.clone();
                if let Value::Array(fields) = &mut entry {
                    let fields = Arc::make_mut(fields);
                    for numeric in ["error", "size"] {
                        if let Some(Value::Str(n)) = fields.get_key(&Key::from_str(numeric)).cloned() {
                            fields.insert_key(Key::from_str(numeric), Value::Int(n.parse().unwrap_or(0)));
                        }
                    }
                }
                (key.clone(), entry)
            })
            .collect();
        let mut out = Array::new();
        for (key, entry) in normalized {
            out.insert_key(key, entry);
        }
        parsed_files = Value::from(out);
    }
    (query_array(&fields.join("&")), parsed_files)
}

fn rand_suffix() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    hasher.finish()
}

async fn handle(mut request: tiny_http::Request, root: Arc<String>) {
    php_rt::class::reset_request_state();
    paymenter_ext::host::reset_request();
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    if let Some(file) = static_file(&root, path)
        && let Ok(bytes) = std::fs::read(&file)
    {
        let mut response = tiny_http::Response::from_data(bytes);
        if let Ok(header) = tiny_http::Header::from_bytes(&b"Content-Type"[..], mime_type(&file).as_bytes()) {
            response.add_header(header);
        }
        let _ = request.respond(response);
        return;
    }
    let mut raw = Vec::new();
    let _ = request.as_reader().read_to_end(&mut raw);
    let content_type = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Content-Type"))
        .map(|h| h.value.as_str().to_owned())
        .unwrap_or_default();
    let get = query_array(query);
    let mut uploads = Vec::new();
    let (post, files) = if content_type.starts_with("application/x-www-form-urlencoded") {
        (query_array(&String::from_utf8_lossy(&raw)), Value::from(Array::new()))
    } else if content_type.starts_with("multipart/form-data") {
        multipart(&content_type, &raw, &mut uploads)
    } else {
        (Value::from(Array::new()), Value::from(Array::new()))
    };
    let body = if content_type.starts_with("multipart/form-data") { String::new() } else { php_rt::bytes::from_bytes(&raw) };
    php_rt::sapi::set_global("_SERVER", server_vars(&request, &root, query, path));
    php_rt::sapi::set_global("_GET", get.clone());
    php_rt::sapi::set_global("_POST", post.clone());
    php_rt::sapi::set_global("_COOKIE", cookies(&request));
    php_rt::sapi::set_global("_FILES", files);
    php_rt::sapi::set_global("_REQUEST", get.add(&post).unwrap_or_default());
    php_rt::sapi::set_global("_ENV", Value::from(Array::new()));
    php_rt::sapi::set_input(body);
    let outcome = paymenter_ext::host::require_file("public/index.php").await;
    if let Err(error) = outcome
        && error.class() != "LararustExit"
    {
        php_rt::sapi::set_status(500);
        php_rt::sapi::write(&format!("{}: {}", error.class(), error.message()));
        eprintln!("uncaught {}: {}", error.class(), error.message());
        let mut previous = error.thrown().cloned();
        for _ in 0..8 {
            let Some(current) = previous.take() else { break };
            let Ok(next) = current.call("getPrevious", vec![]).await else { break };
            if next.is_null() {
                break;
            }
            let message = next.call("getMessage", vec![]).await.map(|m| m.to_php_string()).unwrap_or_default();
            let class = next.object().map(|o| o.class().to_owned()).unwrap_or_default();
            eprintln!("  caused by {class}: {message}");
            previous = Some(next);
        }
    }
    for upload in uploads {
        let _ = std::fs::remove_file(upload);
    }
    let mut response = tiny_http::Response::from_data(php_rt::sapi::take_output_bytes()).with_status_code(php_rt::sapi::status());
    for (name, value) in php_rt::sapi::headers() {
        if let Ok(header) = tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()) {
            response.add_header(header);
        }
    }
    let _ = request.respond(response);
}

fn console(root: &str, args: &[String]) -> i32 {
    php_rt::sapi::set_cli(true);
    php_rt::class::reset_request_state();
    paymenter_ext::host::reset_request();
    let argv = Value::from(args.iter().map(|a| Value::from(a.as_str())).collect::<Vec<_>>());
    let mut server = Array::new();
    for (key, value) in std::env::vars() {
        server.insert_key(Key::from_str(&key), Value::from(value));
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    server.insert_key(Key::from_str("argv"), argv.clone());
    server.insert_key(Key::from_str("argc"), Value::Int(args.len() as i64));
    server.insert_key(Key::from_str("SCRIPT_NAME"), Value::from("artisan"));
    server.insert_key(Key::from_str("SCRIPT_FILENAME"), Value::from(format!("{root}/artisan")));
    server.insert_key(Key::from_str("PHP_SELF"), Value::from("artisan"));
    server.insert_key(Key::from_str("REQUEST_TIME"), Value::Int(now.as_secs() as i64));
    server.insert_key(Key::from_str("REQUEST_TIME_FLOAT"), Value::Float(now.as_secs_f64()));
    php_rt::sapi::set_global("_SERVER", Value::from(server));
    php_rt::sapi::set_global("argv", argv);
    php_rt::sapi::set_global("argc", Value::Int(args.len() as i64));
    for name in ["_GET", "_POST", "_COOKIE", "_FILES", "_REQUEST", "_ENV"] {
        php_rt::sapi::set_global(name, Value::from(Array::new()));
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    match runtime.block_on(paymenter_ext::host::require_file("artisan")) {
        Ok(_) => 0,
        Err(error) if error.class() == "LararustExit" => error.message().parse().unwrap_or(0),
        Err(error) => {
            eprintln!("{}: {}", error.class(), error.message());
            let mut previous = error.thrown().cloned();
            for _ in 0..8 {
                let Some(current) = previous.take() else { break };
                let Ok(next) = runtime.block_on(current.call("getPrevious", vec![])) else { break };
                if next.is_null() {
                    break;
                }
                let message = runtime.block_on(next.call("getMessage", vec![])).map(|m| m.to_php_string()).unwrap_or_default();
                let class = next.object().map(|o| o.class().to_owned()).unwrap_or_default();
                eprintln!("  caused by {class}: {message}");
                previous = Some(next);
            }
            1
        }
    }
}

fn stack_size() -> usize {
    std::env::var("LARARUST_STACK_MB").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(256) * 1024 * 1024
}

unsafe extern "C" {
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
}

fn allow_profiler_attach() {
    if std::env::var_os("LARARUST_ALLOW_PTRACE").is_some() {
        // SAFETY: PR_SET_PTRACER with PR_SET_PTRACER_ANY only widens who may ptrace this process.
        unsafe { prctl(0x59616d61, usize::MAX, 0, 0, 0) };
    }
}

fn main() {
    allow_profiler_attach();
    let root = Arc::new(std::env::var("LARARUST_APP_ROOT").unwrap_or_else(|_| "__ROOT__".to_owned()));
    php_rt::sapi::set_root(&root);
    paymenter_ext::runtime::install(Arc::new(paymenter_ext::runtime::NullRuntime));
    php_pdo::register();
    register_all();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "artisan") {
        let root = root.clone();
        let code = std::thread::Builder::new()
            .stack_size(stack_size())
            .spawn(move || console(&root, &args))
            .expect("console thread")
            .join()
            .unwrap_or(70);
        std::process::exit(code);
    }
    let address = std::env::var("LARARUST_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
    let workers: usize = std::env::var("LARARUST_WORKERS").ok().and_then(|w| w.parse().ok()).unwrap_or(4);
    let server = Arc::new(tiny_http::Server::http(&address).expect("listen"));
    eprintln!("listening on http://{address} with {workers} workers");
    let threads: Vec<_> = (0..workers)
        .map(|_| {
            let server = server.clone();
            let root = root.clone();
            std::thread::Builder::new().stack_size(stack_size()).spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
                for request in server.incoming_requests() {
                    let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.block_on(handle(request, root.clone()))));
                    if served.is_err() {
                        php_rt::class::reset_request_state();
                        paymenter_ext::host::reset_request();
                    }
                }
            })
            .expect("worker thread")
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
}
