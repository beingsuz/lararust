mod support;

use support::run_cases;

macro_rules! differential {
    ($name:ident, $cases:path) => {
        #[test]
        fn $name() {
            let report = run_cases(stringify!($name), $cases());
            report.print();
            assert!(report.failures.is_empty(), "{} mismatches", report.failures.len());
        }
    };
}

differential!(collection_basics, support::collection_basic_cases::cases);
differential!(collection_queries, support::collection_query_cases::cases);
differential!(collection_callbacks, support::collection_callback_cases::cases);
differential!(str_functions, support::str_cases::cases);
differential!(str_fluent, support::stringable_cases::cases);
differential!(arr_functions, support::arr_cases::cases);
differential!(helper_functions, support::helper_cases::cases);
differential!(carbon_basics, support::carbon_cases::cases);
differential!(carbon_arithmetic, support::carbon_math_cases::cases);
differential!(collection_extra, support::collection_extra_cases::cases);
differential!(str_extra, support::str_extra_cases::cases);
differential!(carbon_extra, support::carbon_extra_cases::cases);
differential!(misc_extra, support::misc_extra_cases::cases);
differential!(number_functions, support::number_cases::cases);

#[test]
fn random_generators_have_laravel_shape() {
    support::random_checks::run();
}
