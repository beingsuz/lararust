use php_rt::builtins::{dispatch, request_parse_body};
use php_rt::{Value, arr, sapi};

const MP: &[u8] = b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n1\r\n--BB\r\nContent-Disposition: form-data; name=\"b[]\"\r\n\r\n2\r\n--BB\r\nContent-Disposition: form-data; name=\"b[]\"\r\n\r\n3\r\n--BB\r\nContent-Disposition: form-data; name=\"f\"; filename=\"dir/hello.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n--BB\r\nContent-Disposition: form-data; name=\"g[]\"; filename=\"x.bin\"\r\n\r\nxx\r\n--BB\r\nContent-Disposition: form-data; name=\"g[]\"; filename=\"y.txt\"\r\nContent-Type: text/csv; charset=utf-8\r\n\r\nyy\r\n--BB\r\nContent-Disposition: form-data; name=\"h[k][]\"; filename=\"w\\\\win.txt\"\r\nContent-Type: text/plain\r\n\r\nzz\r\n--BB\r\nContent-Disposition: form-data; name=\"e\"; filename=\"\"\r\nContent-Type: text/plain\r\n\r\n\r\n--BB--\r\n";

type Expected = std::result::Result<&'static str, (&'static str, &'static str)>;

const CASES: &[(&str, &str, &[u8], Option<&str>, Expected)] = &[
    ("urlencoded_nested", "application/x-www-form-urlencoded", b"a[b][c]=1&a[b][d]=2&e.f=3&g h=4&=5&i[=6&x=%E2%82%AC&y=a+b%26c&z&k[]=1&k[]=2&k[7]=3&k[]=4&m[a][]=1&m[a][]=2" as &[u8], None, Ok("[{\"a\":{\"b\":{\"c\":\"1\",\"d\":\"2\"}},\"e_f\":\"3\",\"g_h\":\"4\",\"i_\":\"6\",\"x\":\"\\u20ac\",\"y\":\"a b&c\",\"z\":\"\",\"k\":{\"0\":\"1\",\"1\":\"2\",\"7\":\"3\",\"8\":\"4\"},\"m\":{\"a\":[\"1\",\"2\"]}},[]]")),
    ("urlencoded_overwrite", "application/x-www-form-urlencoded", b"a=1&a=2&b[]=1&b[x]=2&c=1&c[]=2&d[]=1&d=2" as &[u8], None, Ok("[{\"a\":\"2\",\"b\":{\"0\":\"1\",\"x\":\"2\"},\"c\":[\"2\"],\"d\":\"2\"},[]]")),
    ("urlencoded_charset", "application/x-www-form-urlencoded; charset=utf-8", b"a=%41&b=c+d" as &[u8], None, Ok("[{\"a\":\"A\",\"b\":\"c d\"},[]]")),
    ("urlencoded_quantity", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"max_input_vars\":\"1K\"}"), Ok("[{\"a\":\"1\"},[]]")),
    ("multipart_full", "multipart/form-data; boundary=BB", MP, None, Ok("[{\"a\":\"1\",\"b\":[\"2\",\"3\"]},{\"f\":{\"name\":\"hello.txt\",\"full_path\":\"dir\\/hello.txt\",\"type\":\"text\\/plain\",\"tmp_name\":\"T:hello\",\"error\":0,\"size\":5},\"g\":{\"name\":[\"x.bin\",\"y.txt\"],\"full_path\":[\"x.bin\",\"y.txt\"],\"type\":[\"\",\"text\\/csv\"],\"tmp_name\":[\"T:xx\",\"T:yy\"],\"error\":[0,0],\"size\":[2,2]},\"h\":{\"name\":{\"k\":[\"win.txt\"]},\"full_path\":{\"k\":[\"w\\\\win.txt\"]},\"type\":{\"k\":[\"text\\/plain\"]},\"tmp_name\":{\"k\":[\"T:zz\"]},\"error\":{\"k\":[0]},\"size\":{\"k\":[2]}},\"e\":{\"name\":\"\",\"full_path\":\"\",\"type\":\"\",\"tmp_name\":\"\",\"error\":4,\"size\":0}}]")),
    ("multipart_upload_max", "multipart/form-data; boundary=BB", MP, Some("{\"upload_max_filesize\":4}"), Ok("[{\"a\":\"1\",\"b\":[\"2\",\"3\"]},{\"f\":{\"name\":\"hello.txt\",\"full_path\":\"dir\\/hello.txt\",\"type\":\"\",\"tmp_name\":\"\",\"error\":1,\"size\":0},\"g\":{\"name\":[\"x.bin\",\"y.txt\"],\"full_path\":[\"x.bin\",\"y.txt\"],\"type\":[\"\",\"text\\/csv\"],\"tmp_name\":[\"T:xx\",\"T:yy\"],\"error\":[0,0],\"size\":[2,2]},\"h\":{\"name\":{\"k\":[\"win.txt\"]},\"full_path\":{\"k\":[\"w\\\\win.txt\"]},\"type\":{\"k\":[\"text\\/plain\"]},\"tmp_name\":{\"k\":[\"T:zz\"]},\"error\":{\"k\":[0]},\"size\":{\"k\":[2]}},\"e\":{\"name\":\"\",\"full_path\":\"\",\"type\":\"\",\"tmp_name\":\"\",\"error\":4,\"size\":0}}]")),
    ("multipart_post_max_ok", "multipart/form-data; boundary=BB", MP, Some("{\"post_max_size\":\"1K\"}"), Ok("[{\"a\":\"1\",\"b\":[\"2\",\"3\"]},{\"f\":{\"name\":\"hello.txt\",\"full_path\":\"dir\\/hello.txt\",\"type\":\"text\\/plain\",\"tmp_name\":\"T:hello\",\"error\":0,\"size\":5},\"g\":{\"name\":[\"x.bin\",\"y.txt\"],\"full_path\":[\"x.bin\",\"y.txt\"],\"type\":[\"\",\"text\\/csv\"],\"tmp_name\":[\"T:xx\",\"T:yy\"],\"error\":[0,0],\"size\":[2,2]},\"h\":{\"name\":{\"k\":[\"win.txt\"]},\"full_path\":{\"k\":[\"w\\\\win.txt\"]},\"type\":{\"k\":[\"text\\/plain\"]},\"tmp_name\":{\"k\":[\"T:zz\"]},\"error\":{\"k\":[0]},\"size\":{\"k\":[2]}},\"e\":{\"name\":\"\",\"full_path\":\"\",\"type\":\"\",\"tmp_name\":\"\",\"error\":4,\"size\":0}}]")),
    ("multipart_post_max_exceeded", "multipart/form-data; boundary=BB", MP, Some("{\"post_max_size\":100}"), Err(("RequestParseBodyException", "POST Content-Length of 666 bytes exceeds the limit of 100 bytes"))),
    ("multipart_file_limit", "multipart/form-data; boundary=BB", MP, Some("{\"max_file_uploads\":3}"), Err(("RequestParseBodyException", "Maximum number of allowable file uploads has been exceeded"))),
    ("multipart_var_limit", "multipart/form-data; boundary=BB", MP, Some("{\"max_input_vars\":2}"), Err(("RequestParseBodyException", "Input variables exceeded 2. To increase the limit change max_input_vars in php.ini."))),
    ("multipart_part_limit", "multipart/form-data; boundary=BB", MP, Some("{\"max_multipart_body_parts\":5}"), Err(("RequestParseBodyException", "Multipart body parts limit exceeded 5. To increase the limit change max_multipart_body_parts in php.ini."))),
    ("multipart_no_boundary", "multipart/form-data", b"x" as &[u8], None, Err(("RequestParseBodyException", "Missing boundary in multipart/form-data POST data"))),
    ("multipart_quoted_boundary", "multipart/form-data; boundary=\"BB\"; foo=bar", b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nvalue\r\n--BB--", None, Ok("[{\"a\":\"value\"},[]]")),
    ("multipart_unterminated", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nvalue" as &[u8], None, Ok("[{\"a\":\"value\"},[]]")),
    ("multipart_garbage", "multipart/form-data; boundary=BB", b"garbage" as &[u8], None, Ok("[[],[]]")),
    ("multipart_names", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a b.c\"\r\n\r\nv\r\n--BB\r\nContent-Disposition: form-data; name=\"x[y]z\"\r\n\r\nw\r\n--BB--\r\n" as &[u8], None, Ok("[{\"a_b_c\":\"v\",\"x\":{\"y\":\"w\"}},[]]")),
    ("multipart_no_name", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data\r\n\r\nv\r\n--BB--\r\n" as &[u8], None, Err(("RequestParseBodyException", "File Upload Mime headers garbled"))),
    ("multipart_no_disposition", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Type: text/plain\r\n\r\nv\r\n--BB--\r\n" as &[u8], None, Ok("[[],[]]")),
    ("multipart_bare_name", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=bare\r\n\r\nv\r\n--BB--\r\n" as &[u8], None, Ok("[{\"bare\":\"v\"},[]]")),
    ("multipart_escaped_quote", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a\\\"q\"\r\n\r\nv\r\n--BB--\r\n" as &[u8], None, Ok("[{\"a\\\"q\":\"v\"},[]]")),
    ("multipart_preamble", "multipart/form-data; boundary=BB", b"preamble\r\n--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nv\r\n--BB--\r\nepilogue" as &[u8], None, Ok("[{\"a\":\"v\"},[]]")),
    ("multipart_trailing_crlf", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nline1\r\nline2\r\n\r\n--BB--\r\n" as &[u8], None, Ok("[{\"a\":\"line1\\r\\nline2\\r\\n\"},[]]")),
    ("multipart_lf_only", "multipart/form-data; boundary=BB", b"--BB\nContent-Disposition: form-data; name=\"a\"\n\nv\n--BB--\n" as &[u8], None, Ok("[{\"a\":\"v\"},[]]")),
    ("multipart_empty_value", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n\r\n--BB--\r\n" as &[u8], None, Ok("[{\"a\":\"\"},[]]")),
    ("multipart_duplicate", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n1\r\n--BB\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n2\r\n--BB--\r\n" as &[u8], None, Ok("[{\"a\":\"2\"},[]]")),
    ("multipart_empty_file", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\r\n\r\n\r\n--BB--\r\n" as &[u8], None, Ok("[[],{\"f\":{\"name\":\"a.txt\",\"full_path\":\"a.txt\",\"type\":\"\",\"tmp_name\":\"T:\",\"error\":0,\"size\":0}}]")),
    ("multipart_header_case", "multipart/form-data; boundary=BB", b"--BB\r\nContent-Disposition: FORM-DATA; NAME=\"a\"; FILENAME=\"q.txt\"\r\nCONTENT-TYPE: Text/Plain\r\n\r\nv\r\n--BB--\r\n" as &[u8], None, Ok("[[],{\"a\":{\"name\":\"q.txt\",\"full_path\":\"q.txt\",\"type\":\"Text\\/Plain\",\"tmp_name\":\"T:v\",\"error\":0,\"size\":1}}]")),
    ("unsupported_json", "application/json; charset=utf-8", b"{}" as &[u8], None, Err(("RequestParseBodyException", "Content-Type \"application/json; charset=utf-8\" is not supported"))),
    ("unsupported_plain", "text/plain", b"a=1" as &[u8], None, Err(("RequestParseBodyException", "Content-Type \"text/plain\" is not supported"))),
    ("option_unknown_key", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"bogus\":1}"), Err(("ValueError", "Invalid key \"bogus\" in $options argument"))),
    ("option_int_key", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("[1]"), Err(("ValueError", "Invalid integer key in $options argument"))),
    ("option_null", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"max_input_vars\":null}"), Err(("ValueError", "Invalid null value in $options argument"))),
    ("option_float", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"max_input_vars\":1.5}"), Err(("ValueError", "Invalid float value in $options argument"))),
    ("option_false", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"max_input_vars\":false}"), Err(("ValueError", "Invalid false value in $options argument"))),
    ("option_array", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"max_input_vars\":[1]}"), Err(("ValueError", "Invalid array value in $options argument"))),
    ("urlencoded_var_limit", "application/x-www-form-urlencoded", b"a=1&b=2&c=3" as &[u8], Some("{\"max_input_vars\":2}"), Err(("ErrorException", "request_parse_body(): Input variables exceeded 2. To increase the limit change max_input_vars in php.ini."))),
    ("urlencoded_post_max", "application/x-www-form-urlencoded", b"a=1&b=2&c=3" as &[u8], Some("{\"post_max_size\":3}"), Err(("ErrorException", "request_parse_body(): POST Content-Length of 11 bytes exceeds the limit of 3 bytes"))),
    ("urlencoded_bad_quantity", "application/x-www-form-urlencoded", b"a=1" as &[u8], Some("{\"post_max_size\":\"x\"}"), Err(("ErrorException", "Invalid quantity \"x\": no valid leading digits, interpreting as \"0\" for backwards compatibility"))),
];

fn normalize(value: Value) -> Value {
    match value {
        Value::Str(s) if s.starts_with("/tmp/php") && std::path::Path::new(&s).is_file() => {
            let content = std::fs::read(&s).unwrap();
            std::fs::remove_file(&s).unwrap();
            Value::Str(format!("T:{}", php_rt::bytes::from_vec(content)))
        }
        Value::Array(items) => {
            let mut out = php_rt::Array::new();
            for (k, v) in items.iter() {
                out.insert_key(k.clone(), normalize(v.clone()));
            }
            Value::from(out)
        }
        other => other,
    }
}

fn run(content_type: &str, body: &[u8], options: Option<&str>) -> Result<String, (String, String)> {
    sapi::reset();
    sapi::set_global("_SERVER", arr!["CONTENT_TYPE" => content_type]);
    sapi::set_input(php_rt::bytes::from_bytes(body));
    let args = match options {
        Some(json) => vec![futures::executor::block_on(dispatch("json_decode", vec![Value::from(json), Value::Bool(true)])).unwrap()],
        None => Vec::new(),
    };
    match request_parse_body(&args) {
        Ok(Value::Array(pair)) => {
            let post = pair.get(&Value::Int(0)).cloned().unwrap();
            let files = normalize(pair.get(&Value::Int(1)).cloned().unwrap());
            let encoded = futures::executor::block_on(dispatch("json_encode", vec![Value::from(vec![post, files])])).unwrap();
            Ok(encoded.to_php_string())
        }
        Ok(other) => panic!("unexpected {other:?}"),
        Err(e) => Err((e.class().to_owned(), e.message().to_owned())),
    }
}

#[test]
fn request_parse_body_matches_php() {
    let mut failures = Vec::new();
    for (name, content_type, body, options, expected) in CASES {
        let got = run(content_type, body, *options);
        let want = expected.map(str::to_owned).map_err(|(c, m)| (c.to_owned(), m.to_owned()));
        if got != want {
            failures.push(format!("{name}\n  want {want:?}\n  got  {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn request_parse_body_rejects_bad_arguments() {
    sapi::reset();
    let error = request_parse_body(&[Value::from("x")]).unwrap_err();
    assert_eq!(error.message(), "request_parse_body(): Argument #1 ($options) must be of type ?array, string given");
    let error = request_parse_body(&[Value::Null, Value::Null]).unwrap_err();
    assert_eq!(error.message(), "request_parse_body() expects at most 1 argument, 2 given");
    let error = request_parse_body(&[]).unwrap_err();
    assert_eq!((error.class(), error.message()), ("RequestParseBodyException", "Request does not provide a content type"));
}

#[test]
fn request_parse_body_creates_removable_uploads() {
    sapi::reset();
    let body = b"--BB\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\r\n\r\nhello\r\n--BB--\r\n";
    sapi::set_global("_SERVER", arr!["CONTENT_TYPE" => "multipart/form-data; boundary=BB"]);
    sapi::set_input(php_rt::bytes::from_bytes(body));
    let Value::Array(pair) = request_parse_body(&[]).unwrap() else { panic!() };
    let files = pair.get(&Value::Int(1)).cloned().unwrap();
    let path = files.index("f").index("tmp_name").to_php_string();
    assert!(php_rt::builtins::is_uploaded_file(&[Value::from(path.as_str())]).unwrap().truthy());
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    sapi::reset();
    php_rt::builtins::runtime::reset();
    assert!(!std::path::Path::new(&path).exists());
}

fn headers(server: Value) -> Value {
    sapi::reset();
    sapi::set_global("_SERVER", server);
    php_rt::builtins::getallheaders(&[]).unwrap()
}

#[test]
fn request_headers_use_php_casing() {
    let server = arr![
        "HTTP_HOST" => "127.0.0.1:8765",
        "HTTP_USER_AGENT" => "curl/8.23.0",
        "HTTP_ACCEPT" => "*/*",
        "HTTP_X_CUSTOM_HEADER" => "v",
        "CONTENT_LENGTH" => "9",
        "HTTP_CONTENT_LENGTH" => "9",
        "CONTENT_TYPE" => "application/x-www-form-urlencoded",
        "HTTP_CONTENT_TYPE" => "application/x-www-form-urlencoded",
        "REQUEST_METHOD" => "PUT",
        "SERVER_NAME" => "x",
    ];
    let expected = arr![
        "Host" => "127.0.0.1:8765",
        "User-Agent" => "curl/8.23.0",
        "Accept" => "*/*",
        "X-Custom-Header" => "v",
        "Content-Length" => "9",
        "Content-Type" => "application/x-www-form-urlencoded",
    ];
    assert_eq!(format!("{:?}", headers(server.clone())), format!("{expected:?}"));
    sapi::set_global("_SERVER", server);
    let same = php_rt::builtins::apache_request_headers(&[]).unwrap();
    assert_eq!(format!("{same:?}"), format!("{expected:?}"));
    assert_eq!(format!("{:?}", headers(arr!["HTTP_ACCEPT_ENCODING" => "gzip", "HTTP_X_FORWARDED_FOR" => "1.2.3.4"])), format!("{:?}", arr!["Accept-Encoding" => "gzip", "X-Forwarded-For" => "1.2.3.4"]));
    assert_eq!(format!("{:?}", headers(Value::Null)), format!("{:?}", arr![]));
}
