#[allow(dead_code)]
#[path = "fs_differential/harness.rs"]
mod harness;
#[path = "curl_differential/server.rs"]
mod server;
#[path = "curl_differential/cases.rs"]
mod cases;
#[path = "curl_differential/guzzle.rs"]
mod guzzle;

use std::collections::VecDeque;
use std::sync::Mutex;

use php_rt::{BoxFuture, Result, Value};

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static READS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

fn log(entry: String) {
    LOG.lock().unwrap().push(entry);
}

fn take_log() -> Value {
    let mut out: Vec<String> = Vec::new();
    for entry in LOG.lock().unwrap().drain(..) {
        match (entry.strip_prefix("B:"), out.last_mut()) {
            (Some(rest), Some(last)) if last.starts_with("B:") => last.push_str(rest),
            _ => out.push(entry),
        }
    }
    Value::from(out)
}

fn resolve(name: String, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        let text = |i: usize| args.get(i).map(Value::to_php_string).unwrap_or_default();
        let len = |i: usize| Value::Int(php_rt::bytes::byte_len(&text(i)) as i64);
        Ok(match name.as_str() {
            "hdr" => {
                log(format!("H:{}", text(1)));
                len(1)
            }
            "body" => {
                log(format!("B:{}", text(1)));
                len(1)
            }
            "zero" => Value::Int(0),
            "abort_progress" => Value::Int(1),
            "kind" => {
                let class = match args.first() {
                    Some(Value::Object(o)) => o.class().to_owned(),
                    _ => "none".into(),
                };
                log(class);
                len(1)
            }
            "prereq" => {
                let port = args.get(3).map(Value::to_int).unwrap_or(0);
                log(format!("PRE:{}:{}", text(1), if port > 0 { "p" } else { "x" }));
                Value::Int(0)
            }
            "reader" => Value::Str(READS.lock().unwrap().pop_front().unwrap_or_default()),
            "set_reads" => {
                let mut reads = READS.lock().unwrap();
                reads.clear();
                if let Some(Value::Array(items)) = args.first() {
                    reads.extend(items.values().map(Value::to_php_string));
                }
                Value::Int(reads.len() as i64)
            }
            "take_log" => take_log(),
            "run_multi" => {
                let handle = args.first().cloned().unwrap_or_default();
                let mut outs = vec![Value::Int(1)];
                let mut status = Value::Int(0);
                for _ in 0..1000 {
                    status = php_rt::builtins::dispatch_outs("curl_multi_exec", &[handle.clone(), Value::Null], &mut outs)?;
                    if outs[0].to_int() <= 0 {
                        break;
                    }
                }
                status
            }
            other => return Err(php_rt::Error::of("Error", format!("Call to undefined function {other}()"))),
        })
    })
}

fn exists(name: &str) -> bool {
    matches!(name, "hdr" | "body" | "zero" | "abort_progress" | "kind" | "prereq" | "reader" | "set_reads" | "take_log" | "run_multi")
}

pub fn prepare_environment() {
    php_rt::set_resolver(resolve);
    php_rt::set_function_exists(exists);
}

const PHP_CALLBACKS: &str = r#"
$LOG = []; $READS = [];
function hdr($ch, $l) { $GLOBALS['LOG'][] = 'H:'.$l; return strlen($l); }
function body($ch, $d) { $GLOBALS['LOG'][] = 'B:'.$d; return strlen($d); }
function zero($ch, $d) { return 0; }
function abort_progress($ch, $a, $b, $c, $d) { return 1; }
function kind($ch, $l) { $GLOBALS['LOG'][] = is_object($ch) ? get_class($ch) : 'none'; return strlen($l); }
function prereq($ch, $ip, $lip, $port, $lport) { $GLOBALS['LOG'][] = "PRE:$ip:".($port > 0 ? 'p' : 'x'); return 0; }
function reader($ch, $fd, $len) { return array_shift($GLOBALS['READS']) ?? ''; }
function set_reads($list) { $GLOBALS['READS'] = $list; return count($list); }
function run_multi($mh) { $n = 0; do { $s = curl_multi_exec($mh, $r); if ($r) { curl_multi_select($mh, 1.0); } } while ($r > 0 && ++$n < 100000); return $s; }
function take_log() { $out = []; foreach ($GLOBALS['LOG'] as $e) { if ($out && str_starts_with($e, 'B:') && str_starts_with($out[count($out) - 1], 'B:')) { $out[count($out) - 1] .= substr($e, 2); } else { $out[] = $e; } } $GLOBALS['LOG'] = []; return $out; }
"#;

#[test]
fn curl_matches_php() {
    harness::compare("curl", cases::curl(server::base()), PHP_CALLBACKS);
}

#[test]
fn http_wrapper_matches_php() {
    harness::compare("http-wrapper", cases::wrapper(server::base()), PHP_CALLBACKS);
}

#[test]
fn tls_matches_php() {
    harness::compare("tls", cases::tls(server::tls_port(), server::ca_file()), PHP_CALLBACKS);
}

#[test]
fn guzzle_like_sequences_run_through_dispatch() {
    guzzle::run(server::base());
}
