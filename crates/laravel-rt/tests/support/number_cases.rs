use super::expr::*;

fn nc<const N: usize>(name: &str, method: &'static str, args: [Expr; N]) -> Case {
    case(name, st("Number", method, args))
}

pub fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    for (label, num) in [
        ("int", "1234567"), ("negative", "-1234567"), ("float", "1234.5678"), ("small", "0.12345"), ("zero", "0"), ("half", "0.5"),
        ("one half", "1.5"), ("two half", "2.5"), ("tie", "1.005"), ("rounding up", "1.0005"), ("large", "98765432.1"), ("neg float", "-0.001"),
    ] {
        v.push(nc(&format!("format {label}"), "format", [j(num)]));
        v.push(nc(&format!("format {label} p2"), "format", [j(num), n(2)]));
        v.push(nc(&format!("format {label} p0"), "format", [j(num), n(0)]));
        v.push(nc(&format!("format {label} max2"), "format", [j(num), null(), n(2)]));
    }
    v.push(nc("currency default", "currency", [f(1234.5)]));
    v.push(nc("currency negative", "currency", [f(-1234.5)]));
    v.push(nc("currency eur", "currency", [n(5), s("EUR")]));
    v.push(nc("currency gbp", "currency", [f(99.999), s("GBP")]));
    v.push(nc("currency jpy", "currency", [n(1500), s("JPY")]));
    v.push(nc("currency precision", "currency", [f(5.5), s("USD"), null(), n(3)]));
    v.push(nc("currency zero", "currency", [n(0)]));
    v.push(nc("currency large", "currency", [f(1234567.891)]));
    v.push(nc("percentage", "percentage", [n(50)]));
    v.push(nc("percentage precision", "percentage", [f(12.3456), n(2)]));
    v.push(nc("percentage max", "percentage", [f(12.3456), n(0), n(1)]));
    v.push(nc("percentage zero", "percentage", [n(0)]));
    v.push(nc("fileSize bytes", "fileSize", [n(500)]));
    v.push(nc("fileSize kb", "fileSize", [n(1024)]));
    v.push(nc("fileSize mb", "fileSize", [n(5 * 1024 * 1024)]));
    v.push(nc("fileSize gb precision", "fileSize", [n(1_500_000_000), n(2)]));
    v.push(nc("fileSize zero", "fileSize", [n(0)]));
    v.push(nc("fileSize tb", "fileSize", [n(1024_i64.pow(4) * 3)]));
    v.push(nc("abbreviate k", "abbreviate", [n(1500)]));
    v.push(nc("abbreviate m", "abbreviate", [n(2_500_000)]));
    v.push(nc("abbreviate small", "abbreviate", [n(999)]));
    v.push(nc("abbreviate precision", "abbreviate", [n(1_234_567), n(2)]));
    v.push(nc("abbreviate b", "abbreviate", [n(3_000_000_000)]));
    v.push(nc("abbreviate negative", "abbreviate", [n(-1500)]));
    v.push(nc("abbreviate zero", "abbreviate", [n(0)]));
    v.push(nc("abbreviate rolls over", "abbreviate", [n(999_999)]));
    v.push(nc("forHumans", "forHumans", [n(1_500_000)]));
    v.push(nc("forHumans thousand", "forHumans", [n(25_000)]));
    v.push(nc("forHumans trillion", "forHumans", [n(5_000_000_000_000)]));
    v.push(nc("ordinal 1", "ordinal", [n(1)]));
    v.push(nc("ordinal 2", "ordinal", [n(2)]));
    v.push(nc("ordinal 3", "ordinal", [n(3)]));
    v.push(nc("ordinal 4", "ordinal", [n(4)]));
    v.push(nc("ordinal 11", "ordinal", [n(11)]));
    v.push(nc("ordinal 12", "ordinal", [n(12)]));
    v.push(nc("ordinal 21", "ordinal", [n(21)]));
    v.push(nc("ordinal 112", "ordinal", [n(112)]));
    v.push(nc("clamp low", "clamp", [n(1), n(5), n(10)]));
    v.push(nc("clamp high", "clamp", [n(50), n(5), n(10)]));
    v.push(nc("clamp mid", "clamp", [n(7), n(5), n(10)]));
    v.push(nc("trim float", "trim", [f(5.0)]));
    v.push(nc("trim fraction", "trim", [f(5.5)]));
    v
}
