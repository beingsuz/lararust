#[path = "datetime_differential/cases.rs"]
mod cases;
#[path = "datetime_differential/eval.rs"]
mod eval;
#[path = "datetime_differential/harness.rs"]
mod harness;

#[test]
fn datetime_matches_php() {
    if std::env::var("LARARUST_PHP").is_err() {
        eprintln!("LARARUST_PHP not set; skipping datetime differential");
        return;
    }
    let batches: Vec<(&str, Vec<String>)> = vec![
        ("Europe/Paris", cases::formats()),
        ("Europe/Paris", cases::parsing()),
        ("America/New_York", cases::parsing()),
        ("Europe/Paris", cases::modify()),
        ("Europe/Paris", cases::diffs()),
        ("UTC", cases::diffs()),
        ("Europe/Paris", cases::intervals()),
        ("Europe/Paris", cases::mutability()),
        ("Europe/Paris", cases::from_format()),
        ("UTC", cases::zones()),
        ("Europe/Paris", cases::periods()),
        ("Europe/Paris", cases::functions()),
        ("America/New_York", cases::functions()),
        ("UTC", cases::functions()),
        ("Europe/Paris", cases::fuzz()),
        ("Asia/Kolkata", cases::fuzz()),
        ("Europe/Paris", cases::extras()),
    ];
    let mut batches = batches;
    batches.extend(cases::grid());
    let mut total = 0;
    let mut failures = Vec::new();
    for (zone, cases) in batches {
        let (count, mut failed) = harness::compare(zone, cases);
        total += count;
        failures.append(&mut failed);
    }
    eprintln!("datetime: {total} cases, {} differ", failures.len());
    assert!(failures.is_empty(), "{} of {total} datetime cases differ:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn frozen_clock_drives_now() {
    php_rt::clock::set_test_now(Some((1_700_000_000, 250_000)));
    let now = futures::executor::block_on(php_rt::class::instantiate("DateTimeImmutable", vec![])).unwrap();
    let text = futures::executor::block_on(now.call("format", vec![php_rt::Value::from("U.u")])).unwrap();
    assert_eq!(text.to_php_string(), "1700000000.250000");
    assert_eq!(php_rt::builtins::time(&[]).unwrap().to_int(), 1_700_000_000);
    assert_eq!(php_rt::datetime::strtotime(&[php_rt::Value::from("+1 day")]).unwrap().to_int(), 1_700_086_400);
    php_rt::clock::set_test_now(None);
    let real = php_rt::builtins::time(&[]).unwrap().to_int();
    assert!(real > 1_700_000_000);
}
