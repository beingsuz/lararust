pub mod arr_cases;
pub mod carbon_cases;
pub mod carbon_extra_cases;
pub mod carbon_math_cases;
pub mod collection_basic_cases;
pub mod collection_callback_cases;
pub mod collection_extra_cases;
pub mod collection_query_cases;
pub mod expr;
pub mod helper_cases;
pub mod misc_extra_cases;
pub mod number_cases;
pub mod php_script;
pub mod random_checks;
pub mod rust_eval;
pub mod str_cases;
pub mod str_extra_cases;
pub mod stringable_cases;

use expr::Case;

pub const FROZEN_NOW: i64 = 1_710_498_645;

pub struct Failure {
    pub name: String,
    pub php: String,
    pub rust: String,
}

pub struct Report {
    pub group: String,
    pub total: usize,
    pub failures: Vec<Failure>,
    pub skipped: bool,
}

impl Report {
    pub fn print(&self) {
        if self.skipped {
            println!("[{}] skipped: LARARUST_PHP is not set", self.group);
            return;
        }
        println!("[{}] {} cases, {} passed, {} failed", self.group, self.total, self.total - self.failures.len(), self.failures.len());
        for failure in &self.failures {
            println!("  FAIL {}\n    php:  {}\n    rust: {}", failure.name, failure.php, failure.rust);
        }
    }
}

pub fn run_cases(group: &str, cases: Vec<Case>) -> Report {
    let total = cases.len();
    let Ok(php) = std::env::var("LARARUST_PHP") else {
        return Report { group: group.into(), total, failures: Vec::new(), skipped: true };
    };
    laravel_rt::set_test_now(Some(FROZEN_NOW));
    let expected = php_script::run(&php, group, &cases);
    let mut failures = Vec::new();
    for (case, php_result) in cases.iter().zip(expected) {
        let rust_result = rust_eval::evaluate(&case.expr).to_string();
        let php_text = php_result.to_string();
        if rust_result != php_text {
            failures.push(Failure { name: case.name.clone(), php: php_text, rust: rust_result });
        }
    }
    Report { group: group.into(), total, failures, skipped: false }
}
