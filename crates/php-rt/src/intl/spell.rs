const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
    "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const TENTH_STEMS: [&str; 10] = ["", "", "twen", "thir", "for", "fif", "six", "seven", "eigh", "nine"];
const ORDINAL_SMALL: [&str; 13] = [
    "zeroth", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh",
    "twelfth",
];
const SCALES: [(u64, &str); 5] = [
    (1_000_000_000_000_000, "quadrillion"),
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

pub const LIMIT: u64 = 1_000_000_000_000_000_000;

pub fn cardinal(n: u64) -> String {
    if n < 20 {
        return ONES[n as usize].to_owned();
    }
    if n < 100 {
        let tens = TENS[(n / 10) as usize];
        return if n % 10 == 0 { tens.to_owned() } else { format!("{tens}-{}", ONES[(n % 10) as usize]) };
    }
    if n < 1000 {
        let head = format!("{} hundred", cardinal(n / 100));
        return if n % 100 == 0 { head } else { format!("{head} {}", cardinal(n % 100)) };
    }
    for (scale, name) in SCALES {
        if n >= scale {
            let head = format!("{} {name}", cardinal(n / scale));
            return if n % scale == 0 { head } else { format!("{head} {}", cardinal(n % scale)) };
        }
    }
    n.to_string()
}

pub fn ordinal(n: u64) -> String {
    if n <= 12 {
        return ORDINAL_SMALL[n as usize].to_owned();
    }
    if n < 20 {
        return format!("{}th", cardinal(n));
    }
    if n < 100 {
        let stem = TENTH_STEMS[(n / 10) as usize];
        return if n % 10 == 0 { format!("{stem}tieth") } else { format!("{}-{}", TENS[(n / 10) as usize], ordinal(n % 10)) };
    }
    let (unit, name) = if n < 1000 {
        (100, "hundred".to_owned())
    } else {
        let (scale, name) = SCALES.iter().find(|(scale, _)| n >= *scale).copied().unwrap_or((1000, "thousand"));
        (scale, name.to_owned())
    };
    let head = format!("{} {name}", cardinal(n / unit));
    if n % unit == 0 { format!("{head}th") } else { format!("{head} {}", ordinal(n % unit)) }
}

pub fn digit_suffix(n: u64) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

pub fn digit_words(digits: &str) -> String {
    digits.chars().filter_map(|c| c.to_digit(10)).map(|d| ONES[d as usize]).collect::<Vec<_>>().join(" ")
}
