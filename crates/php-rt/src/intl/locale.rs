use super::locale_data::{LOCALES, LocaleData};
use crate::class::{ClassDef, MethodInfo, Visibility, insert_class};
use crate::object::BoxFuture;
use crate::{Array, Result, Value, arg};
use std::sync::Mutex;

const LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu fil haw ceb chr ckb gsw nds yue ast bem ewo fur kab lkt mfe mgh mua nmg rof saq sbp seh ses shi sn teo twq tzm vai vun wae xog yav zgh";

const REGIONS: &str = "AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS YE YT ZA ZM ZW 001 419";

const POSIX: &str = "en_US_POSIX";

static DEFAULT: Mutex<Option<String>> = Mutex::new(None);

pub struct Parts {
    pub language: String,
    pub script: String,
    pub region: String,
    pub variant: String,
}

pub fn is_language(code: &str) -> bool {
    LANGUAGES.split(' ').any(|known| known == code)
}

fn title_case(part: &str) -> String {
    let mut chars = part.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase())
}

pub fn parts(locale: &str) -> Parts {
    let base = locale.split(['.', '@']).next().unwrap_or("").replace('-', "_");
    let mut pieces = base.split('_').filter(|p| !p.is_empty());
    let mut out = Parts { language: String::new(), script: String::new(), region: String::new(), variant: String::new() };
    let Some(first) = pieces.next() else { return out };
    if !base.starts_with('_') {
        out.language = first.to_ascii_lowercase();
    }
    let mut variants = Vec::new();
    for piece in pieces {
        let alpha = piece.chars().all(|c| c.is_ascii_alphabetic());
        let digits = piece.chars().all(|c| c.is_ascii_digit());
        if out.script.is_empty() && out.region.is_empty() && variants.is_empty() && alpha && piece.len() == 4 {
            out.script = title_case(piece);
        } else if out.region.is_empty() && variants.is_empty() && ((alpha && piece.len() == 2) || (digits && piece.len() == 3)) {
            out.region = piece.to_ascii_uppercase();
        } else if out.region.is_empty() && variants.is_empty() && alpha && piece.len() == 3 {
            out.region = piece[..2].to_ascii_uppercase();
        } else {
            variants.push(piece.to_ascii_uppercase());
        }
    }
    out.variant = variants.join("_");
    out
}

pub fn compose(parts: &Parts) -> String {
    [&parts.language, &parts.script, &parts.region, &parts.variant].iter().filter(|p| !p.is_empty()).map(|p| p.as_str()).collect::<Vec<_>>().join("_")
}

pub fn canonicalize(locale: &str) -> String {
    if locale.is_empty() {
        return default_locale();
    }
    compose(&parts(locale))
}

pub fn environment_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key)
            && !value.is_empty()
        {
            if value == "C" || value == "POSIX" {
                return POSIX.to_owned();
            }
            return canonicalize_plain(&value);
        }
    }
    POSIX.to_owned()
}

fn canonicalize_plain(locale: &str) -> String {
    compose(&parts(locale))
}

pub fn default_locale() -> String {
    DEFAULT.lock().expect("default locale").clone().unwrap_or_else(environment_locale)
}

pub fn set_default(locale: &str) {
    *DEFAULT.lock().expect("default locale") = Some(canonicalize_plain(locale));
}

pub fn resolve(locale: &str) -> Option<(String, &'static LocaleData)> {
    let canonical = if locale.is_empty() { default_locale() } else { canonicalize_plain(locale) };
    if canonical == POSIX {
        return Some((canonical, find("en_US")));
    }
    let pieces = parts(&canonical);
    if !is_language(&pieces.language) {
        return None;
    }
    let mut candidates = Vec::new();
    if !pieces.script.is_empty() && !pieces.region.is_empty() {
        candidates.push(format!("{}_{}_{}", pieces.language, pieces.script, pieces.region));
    }
    if !pieces.region.is_empty() {
        candidates.push(format!("{}_{}", pieces.language, pieces.region));
    }
    candidates.push(pieces.language.clone());
    let actual = candidates.iter().find(|candidate| LOCALES.iter().any(|l| l.id == candidate.as_str())).cloned();
    let region_known = REGIONS.split(' ').any(|known| known == pieces.region);
    let region = if region_known { pieces.region.as_str() } else { "" };
    let shown = [pieces.language.as_str(), pieces.script.as_str(), region].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    let data = actual.map_or_else(|| find("en"), |id| find(&id));
    Some((shown, data))
}

fn find(id: &str) -> &'static LocaleData {
    LOCALES.iter().find(|l| l.id == id).unwrap_or(&LOCALES[0])
}

fn text(args: &[Value], index: usize) -> String {
    arg(args, index).to_php_string()
}

fn part_getter(args: &[Value], pick: fn(&Parts) -> String) -> Value {
    let locale = text(args, 0);
    let locale = if locale.is_empty() { default_locale() } else { locale };
    let value = pick(&parts(&locale));
    Value::Str(value)
}

fn parse_locale(args: &[Value]) -> Value {
    let given = text(args, 0);
    let pieces = parts(&if given.is_empty() { default_locale() } else { given });
    let mut out = Array::new();
    for (key, value) in [("language", &pieces.language), ("script", &pieces.script), ("region", &pieces.region)] {
        if !value.is_empty() {
            out.insert(Value::from(key), Value::from(value.as_str()));
        }
    }
    for (index, variant) in pieces.variant.split('_').filter(|v| !v.is_empty()).enumerate() {
        out.insert(Value::from(format!("variant{index}")), Value::from(variant));
    }
    Value::from(out)
}

fn compose_locale(args: &[Value]) -> Value {
    let input = arg(args, 0);
    let get = |key: &str| input.as_array().and_then(|a| a.get(&Value::from(key)).map(Value::to_php_string)).unwrap_or_default();
    let language = get("language");
    if language.is_empty() {
        return Value::Bool(false);
    }
    let mut pieces = vec![language];
    for key in ["script", "region"] {
        let value = get(key);
        if !value.is_empty() {
            pieces.push(if key == "script" { title_case(&value) } else { value.to_ascii_uppercase() });
        }
    }
    let mut index = 0;
    if input.as_array().is_some_and(|a| a.get(&Value::from("variant0")).is_some()) {
        loop {
            let variant = get(&format!("variant{index}"));
            if variant.is_empty() {
                break;
            }
            pieces.push(variant);
            index += 1;
        }
    }
    Value::Str(pieces.join("_"))
}

fn accept_from_http(args: &[Value]) -> Value {
    let header = text(args, 0);
    let mut ranked: Vec<(f64, usize, String)> = Vec::new();
    for (position, entry) in header.split(',').enumerate() {
        let mut pieces = entry.split(';');
        let tag = pieces.next().unwrap_or("").trim();
        if tag.is_empty() || tag == "*" {
            continue;
        }
        let quality = pieces.find_map(|p| p.trim().strip_prefix("q=").and_then(|q| q.parse::<f64>().ok())).unwrap_or(1.0);
        ranked.push((quality, position, canonicalize_plain(tag)));
    }
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    ranked.into_iter().next().map_or(Value::Bool(false), |(_, _, tag)| Value::Str(tag))
}

fn lookup(args: &[Value]) -> Value {
    let wanted = canonicalize_plain(&text(args, 1));
    let fallback = arg(args, 3);
    let mut current = wanted;
    let tags: Vec<String> = arg(args, 0).as_array().map(|a| a.iter().map(|(_, v)| canonicalize_plain(&v.to_php_string())).collect()).unwrap_or_default();
    loop {
        if tags.iter().any(|t| *t == current) {
            return Value::Str(current);
        }
        match current.rfind('_') {
            Some(index) => current.truncate(index),
            None => break,
        }
    }
    if fallback.is_null() { Value::Str(String::new()) } else { fallback }
}

pub fn constant(name: &str) -> Option<Value> {
    Some(match name {
        "ACTUAL_LOCALE" => Value::Int(0),
        "VALID_LOCALE" => Value::Int(1),
        "DEFAULT_LOCALE" => Value::Null,
        "LANG_TAG" => Value::from("language"),
        "EXTLANG_TAG" => Value::from("extlang"),
        "SCRIPT_TAG" => Value::from("script"),
        "REGION_TAG" => Value::from("region"),
        "VARIANT_TAG" => Value::from("variant"),
        "GRANDFATHERED_LANG_TAG" => Value::from("grandfathered"),
        "PRIVATE_TAG" => Value::from("private"),
        _ => return None,
    })
}

pub const CONSTANT_NAMES: &[&str] = &[
    "ACTUAL_LOCALE", "VALID_LOCALE", "DEFAULT_LOCALE", "LANG_TAG", "EXTLANG_TAG", "SCRIPT_TAG", "REGION_TAG",
    "VARIANT_TAG", "GRANDFATHERED_LANG_TAG", "PRIVATE_TAG",
];

pub fn call(name: &str, args: &[Value]) -> Option<Value> {
    Some(match name {
        "getdefault" => Value::Str(default_locale()),
        "setdefault" => {
            set_default(&text(args, 0));
            Value::Bool(true)
        }
        "canonicalize" => Value::Str(canonicalize(&text(args, 0))),
        "getprimarylanguage" => part_getter(args, |p| p.language.clone()),
        "getregion" => part_getter(args, |p| p.region.clone()),
        "getscript" => part_getter(args, |p| p.script.clone()),
        "parselocale" => parse_locale(args),
        "composelocale" => compose_locale(args),
        "acceptfromhttp" => accept_from_http(args),
        "lookup" => lookup(args),
        _ => return None,
    })
}

fn locale_method(name: &str) -> Option<MethodInfo> {
    macro_rules! entry {
        ($key:literal) => {
            |_, args| -> BoxFuture<'static, Result<Value>> { Box::pin(async move { Ok(call($key, &args).unwrap_or_default()) }) }
        };
    }
    let func: crate::class::MethodFn = match name {
        "getdefault" => entry!("getdefault"),
        "setdefault" => entry!("setdefault"),
        "canonicalize" => entry!("canonicalize"),
        "getprimarylanguage" => entry!("getprimarylanguage"),
        "getregion" => entry!("getregion"),
        "getscript" => entry!("getscript"),
        "parselocale" => entry!("parselocale"),
        "composelocale" => entry!("composelocale"),
        "acceptfromhttp" => entry!("acceptfromhttp"),
        "lookup" => entry!("lookup"),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: true, visibility: Visibility::Public, class: "Locale" })
}

fn locale_constant(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move { Ok(constant(&name)) })
}

static LOCALE: ClassDef = ClassDef {
    methods: locale_method,
    constants: locale_constant,
    constant_names: CONSTANT_NAMES,
    method_names: &[
        "getDefault", "setDefault", "canonicalize", "getPrimaryLanguage", "getRegion", "getScript", "parseLocale",
        "composeLocale", "acceptFromHttp", "lookup",
    ],
    ..ClassDef::new("Locale")
};

static INTL_EXCEPTION: ClassDef = ClassDef { parent: Some("Exception"), ..ClassDef::new("IntlException") };

pub fn register() {
    insert_class(&INTL_EXCEPTION);
    insert_class(&LOCALE);
}
