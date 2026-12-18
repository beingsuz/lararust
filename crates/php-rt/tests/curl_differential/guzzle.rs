use std::sync::{Arc, Mutex};

use php_rt::builtins::{dispatch, dispatch_outs};
use php_rt::{Array, Value};

fn block<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

fn call(name: &str, args: Vec<Value>) -> Value {
    block(dispatch(name, args)).unwrap_or_else(|e| panic!("{name}: {} {}", e.class(), e.message()))
}

fn constant(name: &str) -> Value {
    Value::Int(php_rt::constant(name).unwrap_or_else(|| panic!("missing constant {name}")))
}

fn options(pairs: Vec<(&str, Value)>) -> Value {
    let mut a = Array::new();
    for (name, value) in pairs {
        a.insert(constant(name), value);
    }
    Value::from(a)
}

struct Recorder {
    headers: Arc<Mutex<Vec<String>>>,
    body: Arc<Mutex<Vec<u8>>>,
    handles: Arc<Mutex<Vec<String>>>,
}

impl Recorder {
    fn new() -> Self {
        Self { headers: Arc::default(), body: Arc::default(), handles: Arc::default() }
    }

    fn header_fn(&self) -> Value {
        let headers = self.headers.clone();
        let handles = self.handles.clone();
        Value::closure(move |args| {
            let headers = headers.clone();
            let handles = handles.clone();
            async move {
                let line = args[1].to_php_string();
                handles.lock().unwrap().push(match &args[0] {
                    Value::Object(o) => o.class().to_owned(),
                    _ => "?".into(),
                });
                headers.lock().unwrap().push(line.trim_end().to_owned());
                Ok(Value::Int(php_rt::bytes::byte_len(&line) as i64))
            }
        })
    }

    fn write_fn(&self) -> Value {
        let body = self.body.clone();
        Value::closure(move |args| {
            let body = body.clone();
            async move {
                let bytes = php_rt::bytes::to_bytes(&args[1].to_php_string()).into_owned();
                let n = bytes.len();
                body.lock().unwrap().extend(bytes);
                Ok(Value::Int(n as i64))
            }
        })
    }
}

fn guzzle_options(url: &str, rec: &Recorder, extra: Vec<(&'static str, Value)>) -> Value {
    let mut pairs: Vec<(&str, Value)> = vec![
        ("CURLOPT_URL", Value::from(url)),
        ("CURLOPT_RETURNTRANSFER", Value::Bool(false)),
        ("CURLOPT_HEADER", Value::Bool(false)),
        ("CURLOPT_CONNECTTIMEOUT", Value::Int(300)),
        ("CURLOPT_PROTOCOLS", Value::Int(3)),
        ("CURLOPT_HTTP_VERSION", constant("CURL_HTTP_VERSION_1_1")),
        ("CURLOPT_SSL_VERIFYPEER", Value::Bool(true)),
        ("CURLOPT_SSL_VERIFYHOST", Value::Int(2)),
        ("CURLOPT_ENCODING", Value::from("")),
        ("CURLOPT_HEADERFUNCTION", rec.header_fn()),
        ("CURLOPT_WRITEFUNCTION", rec.write_fn()),
    ];
    pairs.extend(extra);
    options(pairs)
}

fn sync_requests(base: &str) {
    let rec = Recorder::new();
    let h = call("curl_init", vec![]);
    let headers = Value::from(vec![Value::from("Content-Type: application/json"), Value::from("Expect:"), Value::from("Accept-Encoding:")]);
    let opts = guzzle_options(
        &format!("{base}/echo"),
        &rec,
        vec![("CURLOPT_CUSTOMREQUEST", Value::from("POST")), ("CURLOPT_POSTFIELDS", Value::from("{\"a\":1}")), ("CURLOPT_HTTPHEADER", headers)],
    );
    assert!(call("curl_setopt_array", vec![h.clone(), opts]).truthy());
    assert!(matches!(call("curl_exec", vec![h.clone()]), Value::Bool(true)));
    assert_eq!(call("curl_errno", vec![h.clone()]).to_int(), 0);
    assert_eq!(call("curl_getinfo", vec![h.clone(), constant("CURLINFO_HTTP_CODE")]).to_int(), 200);
    let body = String::from_utf8(rec.body.lock().unwrap().clone()).unwrap();
    assert!(body.starts_with("POST /echo HTTP/1.1\r\n"), "{body}");
    assert!(body.contains("Content-Type: application/json\r\n"), "{body}");
    assert!(!body.contains("Accept-Encoding"), "{body}");
    assert!(!body.contains("Expect"), "{body}");
    assert!(body.ends_with("\r\n\r\n{\"a\":1}"), "{body}");
    let headers = rec.headers.lock().unwrap().clone();
    assert_eq!(headers.first().map(String::as_str), Some("HTTP/1.1 200 OK"));
    assert_eq!(headers.last().map(String::as_str), Some(""));
    assert!(rec.handles.lock().unwrap().iter().all(|c| c == "CurlHandle"));
    let info = call("curl_getinfo", vec![h.clone()]);
    assert_eq!(info.index(Value::from("http_code")).to_int(), 200);
    assert!(info.index(Value::from("total_time")).to_float() >= 0.0);
    assert_eq!(info.index(Value::from("url")).to_php_string(), format!("{base}/echo"));
    call("curl_reset", vec![h.clone()]);

    let gz = Recorder::new();
    let opts = guzzle_options(&format!("{base}/gzip"), &gz, vec![("CURLOPT_HTTPHEADER", Value::from(vec![Value::from("Accept-Encoding:")]))]);
    call("curl_setopt_array", vec![h.clone(), opts]);
    assert!(matches!(call("curl_exec", vec![h.clone()]), Value::Bool(true)));
    assert_eq!(gz.body.lock().unwrap().as_slice(), b"hello gzip world");

    let bin = Recorder::new();
    call("curl_reset", vec![h.clone()]);
    call("curl_setopt_array", vec![h.clone(), guzzle_options(&format!("{base}/binary"), &bin, vec![])]);
    call("curl_exec", vec![h.clone()]);
    assert_eq!(bin.body.lock().unwrap().clone(), (0..=255u8).collect::<Vec<u8>>());

    let ret = call("curl_init", vec![Value::from(format!("{base}/binary"))]);
    call("curl_setopt", vec![ret.clone(), constant("CURLOPT_RETURNTRANSFER"), Value::Bool(true)]);
    let raw = call("curl_exec", vec![ret.clone()]);
    assert_eq!(php_rt::bytes::to_bytes(&raw.to_php_string()).into_owned(), (0..=255u8).collect::<Vec<u8>>());

    let tls = call("curl_init", vec![Value::from(base.replace("http://", "https://") + "/ok")]);
    call("curl_setopt", vec![tls.clone(), constant("CURLOPT_RETURNTRANSFER"), Value::Bool(true)]);
    assert!(matches!(call("curl_exec", vec![tls.clone()]), Value::Bool(false)));
    assert_eq!(call("curl_errno", vec![tls.clone()]).to_int(), 35);

    let failing = Value::closure(|_| async { Err(php_rt::Error::of("RuntimeException", "stop")) });
    let thrower = call("curl_init", vec![Value::from(format!("{base}/ok"))]);
    call("curl_setopt", vec![thrower.clone(), constant("CURLOPT_WRITEFUNCTION"), failing]);
    let error = block(dispatch("curl_exec", vec![thrower.clone()])).unwrap_err();
    assert_eq!((error.class(), error.message()), ("RuntimeException", "stop"));
}

fn multi_requests(base: &str) {
    let mh = call("curl_multi_init", vec![]);
    let recs: Vec<Recorder> = (0..3).map(|_| Recorder::new()).collect();
    let mut handles = Vec::new();
    for (i, rec) in recs.iter().enumerate() {
        let h = call("curl_init", vec![]);
        let url = match i {
            0 => format!("{base}/ok"),
            1 => format!("{base}/chunked"),
            _ => "http://127.0.0.1:1/".to_owned(),
        };
        call("curl_setopt_array", vec![h.clone(), guzzle_options(&url, rec, vec![])]);
        assert_eq!(call("curl_multi_add_handle", vec![mh.clone(), h.clone()]).to_int(), 0);
        handles.push(h);
    }
    let ids: Vec<i64> = handles.iter().map(Value::to_int).collect();
    assert!(ids[0] != ids[1] && ids[1] != ids[2], "{ids:?}");
    let mut outs = vec![Value::Int(1)];
    let mut rounds = 0;
    while outs[0].to_int() > 0 && rounds < 10 {
        call("curl_multi_select", vec![mh.clone(), Value::Float(1.0)]);
        dispatch_outs("curl_multi_exec", &[mh.clone(), Value::Null], &mut outs).unwrap();
        rounds += 1;
    }
    assert_eq!(outs[0].to_int(), 0);
    let mut done = Vec::new();
    loop {
        let mut queued = vec![Value::Null];
        let message = dispatch_outs("curl_multi_info_read", &[mh.clone(), Value::Null], &mut queued).unwrap();
        if matches!(message, Value::Bool(false)) {
            break;
        }
        assert_eq!(message.index(Value::from("msg")).to_int(), 1);
        let handle = message.index(Value::from("handle"));
        done.push((handle.to_int(), message.index(Value::from("result")).to_int()));
        call("curl_multi_remove_handle", vec![mh.clone(), handle]);
    }
    done.sort();
    let mut expected = vec![(ids[0], 0), (ids[1], 0), (ids[2], 7)];
    expected.sort();
    assert_eq!(done, expected);
    assert_eq!(recs[0].body.lock().unwrap().as_slice(), b"hello");
    assert_eq!(recs[1].body.lock().unwrap().as_slice(), b"hello chunks");
    call("curl_multi_close", vec![mh]);
}

pub fn run(base: &str) {
    let _guard = crate::harness::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    crate::prepare_environment();
    sync_requests(base);
    multi_requests(base);
}
