mod args;
pub mod tokenizer;
pub mod signatures;
mod process;
mod classes_info;
pub mod mt;
mod finfo;
pub(crate) mod diag;
pub mod crypto;
mod array;
mod array_ref;
mod objects;
pub mod runtime;
mod callback;
mod encoding;
mod format;
mod html;
mod html_table;
pub mod random;
mod json;
mod math;
mod misc;
mod preg;
mod range;
mod regex_translate;
mod replace;
pub(crate) mod serial;
mod set;
mod sort;
mod string;
mod types;
mod util;
mod binary;
mod php84;
mod ctype;
pub(crate) mod mbstring;
mod mbstring_data;
mod iconv;
mod iconv_data;
mod preg2;
mod filter;
mod url;
mod inspect;
mod array2;
mod scan;
mod string2;
mod support;
mod math2;
mod curl;
mod curl_consts;
mod curl_multi;
mod hashing;
mod password;
mod pointer;
mod dump;
mod callfn;
mod streamfn;
mod imagesize;
mod sysfn;
mod textfn;
mod mathfn;
mod openssl_der;
mod openssl_key;
pub(crate) mod openssl_pkey;
mod openssl_x509;
pub(crate) mod sodium;
mod request;
mod streamio;
mod introspect;
mod uucode;
mod bcmath;

pub use json::StdClass;
pub use ctype::{ctype_alnum, ctype_alpha, ctype_cntrl, ctype_digit, ctype_graph, ctype_lower, ctype_print, ctype_punct, ctype_space, ctype_upper, ctype_xdigit, fpow, ini_parse_quantity};
pub use process::stream_context_set_option as stream_context_set_options;
pub use php84::{array_all, array_any, array_find, array_find_key, json_validate, str_decrement, str_increment};
pub use binary::{pack, unpack};
pub use mbstring::{mb_check_encoding, mb_chr, mb_convert_case, mb_convert_encoding, mb_detect_encoding, mb_detect_order, mb_encoding_aliases, mb_internal_encoding, mb_language, mb_lcfirst, mb_list_encodings, mb_ltrim, mb_ord, mb_rtrim, mb_scrub, mb_str_pad, mb_str_split, mb_strlen, mb_stripos, mb_stristr, mb_strpos, mb_strrchr, mb_strrichr, mb_strripos, mb_strrpos, mb_strstr, mb_strtolower, mb_strtoupper, mb_strwidth, mb_substitute_character, mb_substr, mb_substr_count, mb_trim, mb_ucfirst};
pub use crate::dom::{libxml_clear_errors, libxml_disable_entity_loader, libxml_get_errors, libxml_get_last_error, libxml_set_streams_context, libxml_use_internal_errors};
pub use crate::intl::{intl_error_name, intl_get_error_code, intl_get_error_message, intl_is_failure, locale_accept_from_http, locale_canonicalize, locale_compose, locale_get_default, locale_get_primary_language, locale_get_region, locale_get_script, locale_lookup, locale_parse, locale_set_default, numfmt_create, numfmt_format, numfmt_format_currency, numfmt_get_attribute, numfmt_get_error_code, numfmt_get_error_message, numfmt_get_locale, numfmt_get_pattern, numfmt_get_symbol, numfmt_get_text_attribute, numfmt_parse, numfmt_parse_currency, numfmt_set_attribute, numfmt_set_pattern, numfmt_set_symbol, numfmt_set_text_attribute};
pub use iconv::{iconv, iconv_strlen, iconv_strpos, iconv_strrpos, iconv_substr};
pub use crate::datetime::{checkdate, date, date_default_timezone_get, date_default_timezone_set, date_parse, date_parse_from_format, gmdate, gmmktime, mktime, strtotime, timezone_identifiers_list, timezone_name_from_abbr};

use crate::{BoxFuture, Error, Result, Value};

pub fn shortest_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{f:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if exp < -4 || exp >= 17 {
        let (head, tail) = digits.split_at(1);
        let tail = if tail.is_empty() { "0" } else { tail };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{head}.{tail}E{esign}{}", exp.abs())
    } else if exp < 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
    } else {
        let point = exp as usize + 1;
        if digits.len() <= point {
            format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
        } else {
            format!("{sign}{}.{}", &digits[..point], &digits[point..])
        }
    }
}

pub fn var_export_float(f: f64) -> String {
    let s = shortest_float(f);
    if s.contains(['.', 'E', 'N', 'I']) { s } else { format!("{s}.0") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Async,
    RefFirst,
    AsyncRefFirst,
    Matches,
    OutSecond,
    Outs(&'static [usize]),
}

macro_rules! builtins {
    (
        plain { $($pn:literal => $pf:path),* $(,)? }
        asynchronous { $($an:literal => $af:path),* $(,)? }
        ref_first { $($rn:literal => $rf:path),* $(,)? }
        async_ref_first { $($arn:literal => $arf:path),* $(,)? }
        out_second { $($on:literal => $of:path),* $(,)? }
        matches { $($mn:literal => $mf:path),* $(,)? }
        outs { $($tn:literal => $tf:path [$($tp:literal),*]),* $(,)? }
    ) => {
        pub const REGISTRY: &[(&str, Kind)] = &[
            $(($pn, Kind::Plain),)*
            $(($an, Kind::Async),)*
            $(($rn, Kind::RefFirst),)*
            $(($arn, Kind::AsyncRefFirst),)*
            $(($on, Kind::OutSecond),)*
            $(($mn, Kind::Matches),)*
            $(($tn, Kind::Outs(&[$($tp),*])),)*
        ];

        pub fn dispatch(name: &str, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
            let name = normalized(name);
            Box::pin(async move {
                match name.as_str() {
                    $($pn => $pf(&args),)*
                    $($an => $af(&args).await,)*
                    $($tn => $tf(&args, &mut vec![Value::Null; [$($tp),*].len()]),)*
                    other => Err(undefined_function(other)),
                }
            })
        }

        pub async fn dispatch_ref(name: &str, target: &mut Value, args: &[Value]) -> Result<Value> {
            match normalized(name).as_str() {
                $($rn => $rf(target, args),)*
                $($arn => $arf(target, args).await,)*
                other => Err(undefined_function(other)),
            }
        }

        pub fn dispatch_out_second(name: &str, args: &[Value], out: &mut Value) -> Result<Value> {
            match normalized(name).as_str() {
                $($on => $of(args, out),)*
                other => Err(undefined_function(other)),
            }
        }

        pub fn dispatch_outs(name: &str, args: &[Value], outs: &mut [Value]) -> Result<Value> {
            match normalized(name).as_str() {
                $($tn => $tf(args, outs),)*
                other => Err(undefined_function(other)),
            }
        }

        pub fn dispatch_matches(name: &str, args: &[Value], matches: Option<&mut Value>) -> Result<Value> {
            match normalized(name).as_str() {
                $($mn => $mf(args, matches),)*
                other => Err(undefined_function(other)),
            }
        }
    };
}

fn normalized(name: &str) -> String {
    name.trim_start_matches('\\').to_ascii_lowercase()
}

fn undefined_function(name: &str) -> Error {
    Error::of("Error", format!("Call to undefined function {name}()"))
}

pub fn kind_of(name: &str) -> Option<Kind> {
    let name = normalized(name);
    REGISTRY.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
}

pub fn is_known_function(name: &str) -> bool {
    kind_of(name).is_some()
}

builtins! {
    plain {
        "numfmt_format" => crate::intl::numfmt_format,
        "numfmt_format_currency" => crate::intl::numfmt_format_currency,
        "numfmt_set_attribute" => crate::intl::numfmt_set_attribute,
        "numfmt_get_attribute" => crate::intl::numfmt_get_attribute,
        "numfmt_set_text_attribute" => crate::intl::numfmt_set_text_attribute,
        "numfmt_get_text_attribute" => crate::intl::numfmt_get_text_attribute,
        "numfmt_set_symbol" => crate::intl::numfmt_set_symbol,
        "numfmt_get_symbol" => crate::intl::numfmt_get_symbol,
        "numfmt_set_pattern" => crate::intl::numfmt_set_pattern,
        "numfmt_get_pattern" => crate::intl::numfmt_get_pattern,
        "numfmt_get_locale" => crate::intl::numfmt_get_locale,
        "numfmt_get_error_code" => crate::intl::numfmt_get_error_code,
        "numfmt_get_error_message" => crate::intl::numfmt_get_error_message,
        "locale_get_default" => crate::intl::locale_get_default,
        "locale_set_default" => crate::intl::locale_set_default,
        "locale_canonicalize" => crate::intl::locale_canonicalize,
        "locale_get_primary_language" => crate::intl::locale_get_primary_language,
        "locale_get_region" => crate::intl::locale_get_region,
        "locale_get_script" => crate::intl::locale_get_script,
        "locale_parse" => crate::intl::locale_parse,
        "locale_compose" => crate::intl::locale_compose,
        "locale_accept_from_http" => crate::intl::locale_accept_from_http,
        "locale_lookup" => crate::intl::locale_lookup,
        "intl_get_error_code" => crate::intl::intl_get_error_code,
        "intl_get_error_message" => crate::intl::intl_get_error_message,
        "intl_is_failure" => crate::intl::intl_is_failure,
        "intl_error_name" => crate::intl::intl_error_name,
        "token_get_all" => tokenizer::token_get_all,
        "token_name" => tokenizer::token_name,
        "count" => array::count,
        "libxml_use_internal_errors" => libxml_use_internal_errors,
        "libxml_get_errors" => libxml_get_errors,
        "libxml_clear_errors" => libxml_clear_errors,
        "libxml_get_last_error" => libxml_get_last_error,
        "libxml_disable_entity_loader" => libxml_disable_entity_loader,
        "libxml_set_streams_context" => libxml_set_streams_context,
        "preg_grep" => preg2::preg_grep,
        "preg_last_error" => preg2::preg_last_error,
        "preg_last_error_msg" => preg2::preg_last_error_msg,
        "filter_var" => filter::filter_var,
        "parse_url" => url::parse_url,
        "print_r" => inspect::print_r,
        "var_export" => inspect::var_export,
        "array_change_key_case" => array2::array_change_key_case,
        "array_diff_assoc" => array2::array_diff_assoc,
        "array_intersect_assoc" => array2::array_intersect_assoc,
        "array_replace_recursive" => array2::array_replace_recursive,
        "sscanf" => scan::sscanf,
        "request_parse_body" => request::request_parse_body,
        "apache_request_headers" => request::apache_request_headers,
        "getallheaders" => request::getallheaders,
        "get_headers" => request::get_headers,
        "dir" => crate::fs::directory::dir,
        "hash_update_stream" => hashing::hash_update_stream,
        "stream_get_filters" => streamio::stream_get_filters,
        "stream_get_transports" => streamio::stream_get_transports,
        "fscanf" => streamio::fscanf,
        "get_defined_constants" => introspect::get_defined_constants,
        "get_defined_functions" => introspect::get_defined_functions,
        "get_include_path" => introspect::get_include_path,
        "set_include_path" => introspect::set_include_path,
        "localeconv" => introspect::localeconv,
        "phpinfo" => introspect::phpinfo,
        "convert_uuencode" => uucode::convert_uuencode,
        "convert_uudecode" => uucode::convert_uudecode,
        "addcslashes" => string2::addcslashes,
        "count_chars" => string2::count_chars,
        "htmlentities" => string2::htmlentities,
        "ip2long" => string2::ip2long,
        "long2ip" => string2::long2ip,
        "levenshtein" => string2::levenshtein,
        "mb_strcut" => string2::mb_strcut,
        "mb_strimwidth" => string2::mb_strimwidth,
        "str_word_count" => string2::str_word_count,
        "strcoll" => string2::strcoll,
        "strcspn" => string2::strcspn,
        "strspn" => string2::strspn,
        "strnatcmp" => string2::strnatcmp,
        "strnatcasecmp" => string2::strnatcasecmp,
        "strncmp" => string2::strncmp,
        "strncasecmp" => string2::strncasecmp,
        "strpbrk" => string2::strpbrk,
        "strrchr" => string2::strrchr,
        "strstr" => string2::strstr,
        "strtok" => string2::strtok,
        "strtr" => string2::strtr,
        "substr_compare" => string2::substr_compare,
        "substr_count" => string2::substr_count,
        "substr_replace" => string2::substr_replace,
        "sin" => math2::sin,
        "cos" => math2::cos,
        "sqrt" => math2::sqrt,
        "deg2rad" => math2::deg2rad,
        "rad2deg" => math2::rad2deg,
        "atan2" => math2::atan2,
        "fmod" => math2::fmod,
        "pow" => math2::pow,
        "is_finite" => math2::is_finite,
        "is_infinite" => math2::is_infinite,
        "is_nan" => math2::is_nan,
        "dechex" => math2::dechex,
        "hexdec" => math2::hexdec,
        "chr" => math2::chr,
        "ord" => math2::ord,
        "pack" => binary::pack,
        "unpack" => binary::unpack,
        "mb_strlen" => mbstring::mb_strlen,
        "mb_substr" => mbstring::mb_substr,
        "mb_check_encoding" => mbstring::mb_check_encoding,
        "mb_strtolower" => mbstring::mb_strtolower,
        "mb_strtoupper" => mbstring::mb_strtoupper,
        "mb_convert_case" => mbstring::mb_convert_case,
        "mb_ucfirst" => mbstring::mb_ucfirst,
        "mb_lcfirst" => mbstring::mb_lcfirst,
        "mb_trim" => mbstring::mb_trim,
        "mb_ltrim" => mbstring::mb_ltrim,
        "mb_rtrim" => mbstring::mb_rtrim,
        "mb_internal_encoding" => mbstring::mb_internal_encoding,
        "mb_str_split" => mbstring::mb_str_split,
        "mb_strpos" => mbstring::mb_strpos,
        "mb_stripos" => mbstring::mb_stripos,
        "mb_strrpos" => mbstring::mb_strrpos,
        "mb_strripos" => mbstring::mb_strripos,
        "mb_strstr" => mbstring::mb_strstr,
        "mb_stristr" => mbstring::mb_stristr,
        "mb_strrchr" => mbstring::mb_strrchr,
        "mb_strrichr" => mbstring::mb_strrichr,
        "mb_substr_count" => mbstring::mb_substr_count,
        "mb_strwidth" => mbstring::mb_strwidth,
        "mb_str_pad" => mbstring::mb_str_pad,
        "mb_convert_encoding" => mbstring::mb_convert_encoding,
        "mb_detect_encoding" => mbstring::mb_detect_encoding,
        "mb_detect_order" => mbstring::mb_detect_order,
        "mb_ord" => mbstring::mb_ord,
        "mb_chr" => mbstring::mb_chr,
        "mb_scrub" => mbstring::mb_scrub,
        "mb_list_encodings" => mbstring::mb_list_encodings,
        "mb_encoding_aliases" => mbstring::mb_encoding_aliases,
        "mb_substitute_character" => mbstring::mb_substitute_character,
        "mb_language" => mbstring::mb_language,
        "iconv" => iconv::iconv,
        "iconv_strlen" => iconv::iconv_strlen,
        "iconv_substr" => iconv::iconv_substr,
        "iconv_strpos" => iconv::iconv_strpos,
        "iconv_strrpos" => iconv::iconv_strrpos,
        "is_countable" => math2::is_countable,
        "is_iterable" => math2::is_iterable,
        "sizeof" => array::sizeof,
        "strlen" => string::strlen,
        "strtolower" => string::strtolower,
        "strtoupper" => string::strtoupper,
        "ucfirst" => string::ucfirst,
        "lcfirst" => string::lcfirst,
        "ucwords" => string::ucwords,
        "trim" => string::trim,
        "ltrim" => string::ltrim,
        "rtrim" => string::rtrim,
        "chop" => string::chop,
        "substr" => string::substr,
        "str_repeat" => string::str_repeat,
        "str_replace" => replace::str_replace,
        "str_ireplace" => replace::str_ireplace,
        "str_contains" => string::str_contains,
        "str_starts_with" => string::str_starts_with,
        "str_ends_with" => string::str_ends_with,
        "strpos" => string::strpos,
        "stripos" => string::stripos,
        "strrpos" => string::strrpos,
        "strripos" => string::strripos,
        "str_pad" => string::str_pad,
        "str_split" => string::str_split,
        "implode" => string::implode,
        "join" => string::join,
        "explode" => string::explode,
        "sprintf" => format::sprintf,
        "vsprintf" => format::vsprintf,
        "number_format" => format::number_format,
        "nl2br" => string::nl2br,
        "htmlspecialchars" => html::htmlspecialchars,
        "strip_tags" => html::strip_tags,
        "addslashes" => string::addslashes,
        "wordwrap" => string::wordwrap,
        "strrev" => string::strrev,
        "strcmp" => string::strcmp,
        "strcasecmp" => string::strcasecmp,
        "md5" => encoding::md5,
        "sha1" => encoding::sha1,
        "crc32" => encoding::crc32,
        "hash" => encoding::hash,
        "hash_hmac" => encoding::hash_hmac,
        "hash_equals" => encoding::hash_equals,
        "base64_encode" => encoding::base64_encode,
        "base64_decode" => encoding::base64_decode,
        "bin2hex" => encoding::bin2hex,
        "hex2bin" => encoding::hex2bin,
        "urlencode" => encoding::urlencode,
        "rawurlencode" => encoding::rawurlencode,
        "urldecode" => encoding::urldecode,
        "rawurldecode" => encoding::rawurldecode,
        "http_build_query" => encoding::http_build_query,
        "json_encode" => json::json_encode,
        "json_decode" => json::json_decode,
        "json_last_error" => json::json_last_error,
        "json_last_error_msg" => json::json_last_error_msg,
        "intval" => math::intval,
        "floatval" => math::floatval,
        "doubleval" => math::doubleval,
        "strval" => math::strval,
        "boolval" => math::boolval,
        "is_array" => types::is_array,
        "is_string" => types::is_string,
        "is_int" => types::is_int,
        "is_integer" => types::is_integer,
        "is_long" => types::is_long,
        "is_float" => types::is_float,
        "is_double" => types::is_double,
        "is_bool" => types::is_bool,
        "is_null" => types::is_null,
        "is_object" => types::is_object,
        "is_scalar" => types::is_scalar,
        "is_numeric" => types::is_numeric,
        "is_callable" => types::is_callable,
        "gettype" => types::gettype,
        "get_debug_type" => types::get_debug_type,
        "round" => math::round,
        "ceil" => math::ceil,
        "floor" => math::floor,
        "abs" => math::abs,
        "min" => math::min,
        "max" => math::max,
        "intdiv" => math::intdiv,
        "bcadd" => bcmath::bcadd,
        "bcceil" => bcmath::bcceil,
        "bccomp" => bcmath::bccomp,
        "bcdiv" => bcmath::bcdiv,
        "bcdivmod" => bcmath::bcdivmod,
        "bcfloor" => bcmath::bcfloor,
        "bcmod" => bcmath::bcmod,
        "bcmul" => bcmath::bcmul,
        "bcpow" => bcmath::bcpow,
        "bcpowmod" => bcmath::bcpowmod,
        "bcround" => bcmath::bcround,
        "bcscale" => bcmath::bcscale,
        "bcsqrt" => bcmath::bcsqrt,
        "bcsub" => bcmath::bcsub,
        "array_keys" => array::array_keys,
        "array_values" => array::array_values,
        "array_merge" => array::array_merge,
        "array_merge_recursive" => array::array_merge_recursive,
        "array_replace" => array::array_replace,
        "array_combine" => array::array_combine,
        "array_flip" => array::array_flip,
        "array_fill" => array::array_fill,
        "array_fill_keys" => array::array_fill_keys,
        "array_key_exists" => array::array_key_exists,
        "key_exists" => array::key_exists,
        "array_key_first" => array::array_key_first,
        "key" => pointer::key,
        "ini_get" => runtime::ini_get,
        "ini_set" => runtime::ini_set,
        "getenv" => runtime::getenv,
        "putenv" => runtime::putenv,
        "set_error_handler" => runtime::set_error_handler,
        "set_exception_handler" => runtime::set_exception_handler,
        "restore_error_handler" => runtime::restore_error_handler,
        "restore_exception_handler" => runtime::restore_exception_handler,
        "register_shutdown_function" => runtime::register_shutdown_function,
        "error_reporting" => runtime::error_reporting,
        "define" => runtime::define,
        "header" => runtime::header,
        "header_remove" => runtime::header_remove,
        "headers_sent" => runtime::headers_sent,
        "headers_list" => runtime::headers_list,
        "http_response_code" => runtime::http_response_code,
        "php_sapi_name" => runtime::php_sapi_name,
        "phpversion" => runtime::phpversion,
        "extension_loaded" => runtime::extension_loaded,
        "function_exists" => runtime::function_exists,
        "spl_autoload_register" => runtime::spl_autoload_register,
        "memory_get_usage" => runtime::memory_get_usage,
        "gc_collect_cycles" => runtime::gc_collect_cycles,
        "set_time_limit" => runtime::set_time_limit,
        "version_compare" => runtime::version_compare,
        "memory_get_peak_usage" => runtime::memory_get_usage,
        "get_class" => objects::get_class,
        "get_parent_class" => objects::get_parent_class,
        "method_exists" => objects::method_exists,
        "property_exists" => objects::property_exists,
        "class_exists" => objects::class_exists,
        "interface_exists" => objects::interface_exists,
        "enum_exists" => objects::enum_exists,
        "is_a" => objects::is_a,
        "is_subclass_of" => objects::is_subclass_of,
        "get_object_vars" => objects::get_object_vars,
        "spl_object_id" => objects::spl_object_id,
        "spl_object_hash" => objects::spl_object_hash,
        "class_implements" => objects::class_implements,
        "current" => pointer::current,
        "pos" => pointer::current,
        "array_key_last" => array::array_key_last,
        "in_array" => array::in_array,
        "array_search" => array::array_search,
        "array_slice" => array::array_slice,
        "array_unique" => array::array_unique,
        "array_reverse" => array::array_reverse,
        "array_sum" => array::array_sum,
        "array_product" => array::array_product,
        "array_column" => array::array_column,
        "array_chunk" => array::array_chunk,
        "array_pad" => array::array_pad,
        "array_diff" => set::array_diff,
        "array_diff_key" => set::array_diff_key,
        "array_intersect" => set::array_intersect,
        "array_intersect_key" => set::array_intersect_key,
        "array_count_values" => array::array_count_values,
        "array_is_list" => array::array_is_list,
        "ctype_alnum" => ctype::ctype_alnum,
        "ctype_alpha" => ctype::ctype_alpha,
        "ctype_cntrl" => ctype::ctype_cntrl,
        "ctype_digit" => ctype::ctype_digit,
        "ctype_graph" => ctype::ctype_graph,
        "ctype_lower" => ctype::ctype_lower,
        "ctype_print" => ctype::ctype_print,
        "ctype_punct" => ctype::ctype_punct,
        "ctype_space" => ctype::ctype_space,
        "ctype_upper" => ctype::ctype_upper,
        "ctype_xdigit" => ctype::ctype_xdigit,
        "fpow" => ctype::fpow,
        "ini_parse_quantity" => ctype::ini_parse_quantity,
        "stream_context_set_options" => process::stream_context_set_option,
        "json_validate" => php84::json_validate,
        "str_increment" => php84::str_increment,
        "str_decrement" => php84::str_decrement,
        "range" => range::range,
        "preg_replace" => preg::preg_replace,
        "preg_split" => preg::preg_split,
        "preg_quote" => preg::preg_quote,
        "uniqid" => misc::uniqid,
        "random_int" => misc::random_int,
        "mt_rand" => misc::mt_rand,
        "rand" => misc::rand,
        "time" => misc::time,
        "microtime" => misc::microtime,
        "date" => crate::datetime::date,
        "gmdate" => crate::datetime::gmdate,
        "mktime" => crate::datetime::mktime,
        "gmmktime" => crate::datetime::gmmktime,
        "strtotime" => crate::datetime::strtotime,
        "checkdate" => crate::datetime::checkdate,
        "date_default_timezone_get" => crate::datetime::date_default_timezone_get,
        "date_default_timezone_set" => crate::datetime::date_default_timezone_set,
        "date_parse" => crate::datetime::date_parse,
        "date_parse_from_format" => crate::datetime::date_parse_from_format,
        "timezone_name_from_abbr" => crate::datetime::timezone_name_from_abbr,
        "timezone_identifiers_list" => crate::datetime::timezone_identifiers_list,
        "str_shuffle" => misc::str_shuffle,
        "html_entity_decode" => html::html_entity_decode,
        "htmlspecialchars_decode" => html::htmlspecialchars_decode,
        "fopen" => crate::fs::funcs::fopen,
        "fclose" => crate::fs::funcs::fclose,
        "fread" => crate::fs::funcs::fread,
        "fwrite" => crate::fs::funcs::fwrite,
        "fputs" => crate::fs::funcs::fputs,
        "fgets" => crate::fs::funcs::fgets,
        "fgetc" => crate::fs::funcs::fgetc,
        "feof" => crate::fs::funcs::feof,
        "fflush" => crate::fs::funcs::fflush,
        "ftell" => crate::fs::funcs::ftell,
        "fseek" => crate::fs::funcs::fseek,
        "rewind" => crate::fs::funcs::rewind,
        "ftruncate" => crate::fs::funcs::ftruncate,
        "flock" => crate::fs::funcs::flock,
        "fstat" => crate::fs::funcs::fstat,
        "stream_get_contents" => crate::fs::funcs::stream_get_contents,
        "stream_get_meta_data" => crate::fs::funcs::stream_get_meta_data,
        "stream_copy_to_stream" => crate::fs::funcs::stream_copy_to_stream,
        "fpassthru" => crate::fs::funcs::fpassthru,
        "file_get_contents" => crate::fs::funcs::file_get_contents,
        "file_put_contents" => crate::fs::funcs::file_put_contents,
        "readfile" => crate::fs::funcs::readfile,
        "file" => crate::fs::funcs::file,
        "file_exists" => crate::fs::funcs::file_exists,
        "is_file" => crate::fs::funcs::is_file,
        "is_dir" => crate::fs::funcs::is_dir,
        "is_link" => crate::fs::funcs::is_link,
        "is_readable" => crate::fs::funcs::is_readable,
        "is_writable" => crate::fs::funcs::is_writable,
        "is_executable" => crate::fs::funcs::is_executable,
        "filesize" => crate::fs::funcs::filesize,
        "filemtime" => crate::fs::funcs::filemtime,
        "fileatime" => crate::fs::funcs::fileatime,
        "filectime" => crate::fs::funcs::filectime,
        "fileperms" => crate::fs::funcs::fileperms,
        "fileowner" => crate::fs::funcs::fileowner,
        "filegroup" => crate::fs::funcs::filegroup,
        "fileinode" => crate::fs::funcs::fileinode,
        "stat" => crate::fs::funcs::stat,
        "lstat" => crate::fs::funcs::lstat,
        "filetype" => crate::fs::funcs::filetype,
        "touch" => crate::fs::funcs::touch,
        "unlink" => crate::fs::funcs::unlink,
        "mkdir" => crate::fs::funcs::mkdir,
        "rmdir" => crate::fs::funcs::rmdir,
        "rename" => crate::fs::funcs::rename,
        "copy" => crate::fs::funcs::copy,
        "realpath" => crate::fs::funcs::realpath,
        "sys_get_temp_dir" => crate::fs::funcs::sys_get_temp_dir,
        "tempnam" => crate::fs::funcs::tempnam,
        "tmpfile" => crate::fs::funcs::tmpfile,
        "scandir" => crate::fs::funcs::scandir,
        "glob" => crate::fs::funcs::glob,
        "opendir" => crate::fs::funcs::opendir,
        "readdir" => crate::fs::funcs::readdir,
        "rewinddir" => crate::fs::funcs::rewinddir,
        "closedir" => crate::fs::funcs::closedir,
        "chmod" => crate::fs::funcs::chmod,
        "chown" => crate::fs::funcs::chown,
        "chgrp" => crate::fs::funcs::chgrp,
        "clearstatcache" => crate::fs::funcs::clearstatcache,
        "disk_free_space" => crate::fs::funcs::disk_free_space,
        "diskfreespace" => crate::fs::funcs::diskfreespace,
        "disk_total_space" => crate::fs::funcs::disk_total_space,
        "dirname" => crate::fs::funcs::dirname,
        "basename" => crate::fs::funcs::basename,
        "pathinfo" => crate::fs::funcs::pathinfo,
        "fnmatch" => crate::fs::funcs::fnmatch,
        "umask" => crate::fs::funcs::umask,
        "getcwd" => crate::fs::funcs::getcwd,
        "chdir" => crate::fs::funcs::chdir,
        "readlink" => crate::fs::funcs::readlink,
        "symlink" => crate::fs::funcs::symlink,
        "link" => crate::fs::funcs::link,
        "is_resource" => crate::fs::funcs::is_resource,
        "get_resource_type" => crate::fs::funcs::get_resource_type,
        "get_resource_id" => crate::fs::funcs::get_resource_id,
        "stream_context_create" => crate::fs::funcs::stream_context_create,
        "stream_get_wrappers" => crate::fs::funcs::stream_get_wrappers,
        "fprintf" => crate::fs::funcs::fprintf,
        "vfprintf" => crate::fs::funcs::vfprintf,
        "fgetcsv" => crate::fs::funcs::fgetcsv,
        "str_getcsv" => crate::fs::funcs::str_getcsv,
        "fputcsv" => crate::fs::funcs::fputcsv,
        "is_writeable" => crate::fs::funcs::is_writable,
        "debug_backtrace" => process::debug_backtrace,
        "error_get_last" => process::error_get_last,
        "spl_autoload_unregister" => process::spl_autoload_unregister,
        "gc_enable" => process::gc_enable,
        "gc_disable" => process::gc_disable,
        "gc_enabled" => process::gc_enabled,
        "setlocale" => process::setlocale,
        "php_uname" => process::php_uname,
        "posix_getpwuid" => process::posix_getpwuid,
        "posix_getgrgid" => process::posix_getgrgid,
        "usleep" => process::usleep,
        "flush" => process::flush,
        "ignore_user_abort" => process::ignore_user_abort,
        "connection_aborted" => process::connection_aborted,
        "escapeshellarg" => process::escapeshellarg,
        "proc_close" => process::proc_close,
        "session_create_id" => process::session_create_id,
        "stream_isatty" => process::stream_isatty,
        "stream_resolve_include_path" => process::stream_resolve_include_path,
        "stream_context_set_option" => process::stream_context_set_option,
        "opcache_invalidate" => process::opcache_invalidate,
        "memory_reset_peak_usage" => process::memory_reset_peak_usage,
        "get_cfg_var" => process::get_cfg_var,
        "curl_version" => process::curl_version,
        "curl_init" => curl::curl_init,
        "curl_copy_handle" => curl::curl_copy_handle,
        "curl_setopt" => curl::curl_setopt,
        "curl_setopt_array" => curl::curl_setopt_array,
        "curl_getinfo" => curl::curl_getinfo,
        "curl_error" => curl::curl_error,
        "curl_errno" => curl::curl_errno,
        "curl_strerror" => curl::curl_strerror,
        "curl_close" => curl::curl_close,
        "curl_reset" => curl::curl_reset,
        "curl_pause" => curl::curl_pause,
        "curl_upkeep" => curl::curl_upkeep,
        "curl_escape" => curl::curl_escape,
        "curl_unescape" => curl::curl_unescape,
        "curl_multi_init" => curl_multi::curl_multi_init,
        "curl_multi_add_handle" => curl_multi::curl_multi_add_handle,
        "curl_multi_remove_handle" => curl_multi::curl_multi_remove_handle,
        "curl_multi_select" => curl_multi::curl_multi_select,
        "curl_multi_getcontent" => curl_multi::curl_multi_getcontent,
        "curl_multi_close" => curl_multi::curl_multi_close,
        "curl_multi_setopt" => curl_multi::curl_multi_setopt,
        "curl_multi_errno" => curl_multi::curl_multi_errno,
        "curl_multi_strerror" => curl_multi::curl_multi_strerror,
        "curl_share_init" => curl_multi::curl_share_init,
        "curl_share_setopt" => curl_multi::curl_share_setopt,
        "curl_share_close" => curl_multi::curl_share_close,
        "curl_share_errno" => curl_multi::curl_share_errno,
        "curl_share_strerror" => curl_multi::curl_share_strerror,
        "stream_context_get_options" => crate::fs::http::stream_context_get_options,
        "stream_context_get_params" => crate::fs::http::stream_context_get_params,
        "stream_context_set_params" => crate::fs::http::stream_context_set_params,
        "stream_context_get_default" => crate::fs::http::stream_context_get_default,
        "stream_context_set_default" => crate::fs::http::stream_context_set_default,
        "http_get_last_response_headers" => crate::fs::http::http_get_last_response_headers,
        "http_clear_last_response_headers" => crate::fs::http::http_clear_last_response_headers,
        "class_alias" => classes_info::class_alias,
        "class_parents" => classes_info::class_parents,
        "class_uses" => classes_info::class_uses,
        "trait_exists" => classes_info::trait_exists,
        "get_class_methods" => classes_info::get_class_methods,
        "get_class_vars" => classes_info::get_class_vars,
        "mt_srand" => mt::mt_srand,
        "srand" => mt::mt_srand,
        "mt_getrandmax" => mt::mt_getrandmax,
        "getrandmax" => mt::mt_getrandmax,
        "finfo_open" => finfo::finfo_open,
        "finfo_file" => finfo::finfo_file,
        "finfo_close" => finfo::finfo_close,
        "openssl_decrypt" => crypto::openssl_decrypt,
        "openssl_pkey_new" => openssl_pkey::openssl_pkey_new,
        "openssl_pkey_get_private" => openssl_pkey::openssl_pkey_get_private,
        "openssl_pkey_get_public" => openssl_pkey::openssl_pkey_get_public,
        "openssl_get_privatekey" => openssl_pkey::openssl_get_privatekey,
        "openssl_get_publickey" => openssl_pkey::openssl_get_publickey,
        "openssl_pkey_get_details" => openssl_pkey::openssl_pkey_get_details,
        "openssl_pkey_free" => openssl_pkey::openssl_pkey_free,
        "openssl_free_key" => openssl_pkey::openssl_free_key,
        "openssl_pkey_export_to_file" => openssl_pkey::openssl_pkey_export_to_file,
        "openssl_pkey_derive" => openssl_pkey::openssl_pkey_derive,
        "openssl_verify" => openssl_pkey::openssl_verify,
        "openssl_error_string" => openssl_pkey::openssl_error_string,
        "openssl_digest" => openssl_pkey::openssl_digest,
        "openssl_get_md_methods" => openssl_pkey::openssl_get_md_methods,
        "openssl_get_cipher_methods" => openssl_pkey::openssl_get_cipher_methods,
        "openssl_get_curve_names" => openssl_pkey::openssl_get_curve_names,
        "openssl_x509_read" => openssl_x509::openssl_x509_read,
        "openssl_x509_free" => openssl_x509::openssl_x509_free,
        "openssl_x509_parse" => openssl_x509::openssl_x509_parse,
        "openssl_x509_fingerprint" => openssl_x509::openssl_x509_fingerprint,
        "openssl_x509_export_to_file" => openssl_x509::openssl_x509_export_to_file,
        "openssl_x509_checkpurpose" => openssl_x509::openssl_x509_checkpurpose,
        "openssl_x509_check_private_key" => openssl_x509::openssl_x509_check_private_key,
        "openssl_x509_verify" => openssl_x509::openssl_x509_verify,
        "sodium_crypto_generichash" => sodium::sodium_crypto_generichash,
        "sodium_crypto_generichash_keygen" => sodium::sodium_crypto_generichash_keygen,
        "sodium_crypto_kdf_keygen" => sodium::sodium_crypto_kdf_keygen,
        "sodium_crypto_kdf_derive_from_key" => sodium::sodium_crypto_kdf_derive_from_key,
        "sodium_crypto_sign_keypair" => sodium::sodium_crypto_sign_keypair,
        "sodium_crypto_sign_seed_keypair" => sodium::sodium_crypto_sign_seed_keypair,
        "sodium_crypto_sign_secretkey" => sodium::sodium_crypto_sign_secretkey,
        "sodium_crypto_sign_publickey" => sodium::sodium_crypto_sign_publickey,
        "sodium_crypto_sign_publickey_from_secretkey" => sodium::sodium_crypto_sign_publickey_from_secretkey,
        "sodium_crypto_sign_keypair_from_secretkey_and_publickey" => sodium::sodium_crypto_sign_keypair_from_secretkey_and_publickey,
        "sodium_crypto_sign_detached" => sodium::sodium_crypto_sign_detached,
        "sodium_crypto_sign_verify_detached" => sodium::sodium_crypto_sign_verify_detached,
        "sodium_crypto_sign" => sodium::sodium_crypto_sign,
        "sodium_crypto_sign_open" => sodium::sodium_crypto_sign_open,
        "sodium_crypto_sign_ed25519_pk_to_curve25519" => sodium::sodium_crypto_sign_ed25519_pk_to_curve25519,
        "sodium_crypto_sign_ed25519_sk_to_curve25519" => sodium::sodium_crypto_sign_ed25519_sk_to_curve25519,
        "sodium_crypto_box_keypair" => sodium::sodium_crypto_box_keypair,
        "sodium_crypto_box_seed_keypair" => sodium::sodium_crypto_box_seed_keypair,
        "sodium_crypto_box_secretkey" => sodium::sodium_crypto_box_secretkey,
        "sodium_crypto_box_publickey" => sodium::sodium_crypto_box_publickey,
        "sodium_crypto_box_publickey_from_secretkey" => sodium::sodium_crypto_box_publickey_from_secretkey,
        "sodium_crypto_box_keypair_from_secretkey_and_publickey" => sodium::sodium_crypto_box_keypair_from_secretkey_and_publickey,
        "sodium_crypto_scalarmult" => sodium::sodium_crypto_scalarmult,
        "sodium_crypto_scalarmult_base" => sodium::sodium_crypto_scalarmult_base,
        "sodium_crypto_secretbox" => sodium::sodium_crypto_secretbox,
        "sodium_crypto_secretbox_open" => sodium::sodium_crypto_secretbox_open,
        "sodium_crypto_secretbox_keygen" => sodium::sodium_crypto_secretbox_keygen,
        "sodium_crypto_box" => sodium::sodium_crypto_box,
        "sodium_crypto_box_open" => sodium::sodium_crypto_box_open,
        "sodium_crypto_box_seal" => sodium::sodium_crypto_box_seal,
        "sodium_crypto_box_seal_open" => sodium::sodium_crypto_box_seal_open,
        "sodium_crypto_aead_aes256gcm_is_available" => sodium::sodium_crypto_aead_aes256gcm_is_available,
        "sodium_crypto_aead_aes256gcm_encrypt" => sodium::sodium_crypto_aead_aes256gcm_encrypt,
        "sodium_crypto_aead_aes256gcm_decrypt" => sodium::sodium_crypto_aead_aes256gcm_decrypt,
        "sodium_crypto_aead_chacha20poly1305_encrypt" => sodium::sodium_crypto_aead_chacha20poly1305_encrypt,
        "sodium_crypto_aead_chacha20poly1305_decrypt" => sodium::sodium_crypto_aead_chacha20poly1305_decrypt,
        "sodium_crypto_aead_chacha20poly1305_ietf_encrypt" => sodium::sodium_crypto_aead_chacha20poly1305_ietf_encrypt,
        "sodium_crypto_aead_chacha20poly1305_ietf_decrypt" => sodium::sodium_crypto_aead_chacha20poly1305_ietf_decrypt,
        "sodium_crypto_aead_xchacha20poly1305_ietf_encrypt" => sodium::sodium_crypto_aead_xchacha20poly1305_ietf_encrypt,
        "sodium_crypto_aead_xchacha20poly1305_ietf_decrypt" => sodium::sodium_crypto_aead_xchacha20poly1305_ietf_decrypt,
        "sodium_crypto_aead_aes256gcm_keygen" => sodium::sodium_crypto_aead_aes256gcm_keygen,
        "sodium_crypto_aead_chacha20poly1305_keygen" => sodium::sodium_crypto_aead_chacha20poly1305_keygen,
        "sodium_crypto_aead_chacha20poly1305_ietf_keygen" => sodium::sodium_crypto_aead_chacha20poly1305_ietf_keygen,
        "sodium_crypto_aead_xchacha20poly1305_ietf_keygen" => sodium::sodium_crypto_aead_xchacha20poly1305_ietf_keygen,
        "sodium_crypto_auth" => sodium::sodium_crypto_auth,
        "sodium_crypto_auth_verify" => sodium::sodium_crypto_auth_verify,
        "sodium_crypto_auth_keygen" => sodium::sodium_crypto_auth_keygen,
        "sodium_bin2hex" => sodium::sodium_bin2hex,
        "sodium_hex2bin" => sodium::sodium_hex2bin,
        "sodium_bin2base64" => sodium::sodium_bin2base64,
        "sodium_base642bin" => sodium::sodium_base642bin,
        "sodium_compare" => sodium::sodium_compare,
        "sodium_memcmp" => sodium::sodium_memcmp,
        "sodium_pad" => sodium::sodium_pad,
        "sodium_unpad" => sodium::sodium_unpad,
        "sodium_crypto_pwhash" => sodium::sodium_crypto_pwhash,
        "sodium_crypto_pwhash_str" => sodium::sodium_crypto_pwhash_str,
        "sodium_crypto_pwhash_str_verify" => sodium::sodium_crypto_pwhash_str_verify,
        "sodium_crypto_stream_xchacha20" => sodium::sodium_crypto_stream_xchacha20,
        "sodium_crypto_stream_xchacha20_xor" => sodium::sodium_crypto_stream_xchacha20_xor,
        "openssl_cipher_iv_length" => crypto::openssl_cipher_iv_length,
        "random_bytes" => crypto::random_bytes,
        "md5_file" => crypto::md5_file,
        "hash_file" => crypto::hash_file,
        "password_hash" => password::password_hash,
        "password_verify" => password::password_verify,
        "password_needs_rehash" => password::password_needs_rehash,
        "password_get_info" => password::password_get_info,
        "password_algos" => password::password_algos,
        "hash_init" => hashing::hash_init,
        "hash_update" => hashing::hash_update,
        "hash_update_file" => hashing::hash_update_file,
        "hash_final" => hashing::hash_final,
        "hash_copy" => hashing::hash_copy,
        "hash_pbkdf2" => hashing::hash_pbkdf2,
        "hash_hkdf" => hashing::hash_hkdf,
        "hash_algos" => hashing::hash_algos,
        "hash_hmac_algos" => hashing::hash_hmac_algos,
        "hash_hmac_file" => hashing::hash_hmac_file,
        "var_dump" => dump::var_dump,
        "printf" => dump::printf,
        "vprintf" => dump::vprintf,
        "preg_filter" => callfn::preg_filter,
        "stream_get_line" => streamfn::stream_get_line,
        "stream_set_blocking" => streamfn::stream_set_blocking,
        "stream_set_timeout" => streamfn::stream_set_timeout,
        "stream_set_write_buffer" => streamfn::stream_set_write_buffer,
        "stream_set_read_buffer" => streamfn::stream_set_read_buffer,
        "stream_set_chunk_size" => streamfn::stream_set_chunk_size,
        "get_required_files" => sysfn::get_included_files,
        "hrtime" => sysfn::hrtime,
        "gettimeofday" => sysfn::gettimeofday,
        "getmypid" => sysfn::getmypid,
        "gethostname" => sysfn::gethostname,
        "sleep" => sysfn::sleep,
        "time_nanosleep" => sysfn::time_nanosleep,
        "error_log" => sysfn::error_log,
        "error_clear_last" => sysfn::error_clear_last,
        "spl_autoload_functions" => sysfn::spl_autoload_functions,
        "get_included_files" => sysfn::get_included_files,
        "get_declared_classes" => sysfn::get_declared_classes,
        "get_declared_interfaces" => sysfn::get_declared_interfaces,
        "get_declared_traits" => sysfn::get_declared_traits,
        "get_mangled_object_vars" => sysfn::get_mangled_object_vars,
        "openlog" => sysfn::openlog,
        "syslog" => sysfn::syslog,
        "closelog" => sysfn::closelog,
        "escapeshellcmd" => sysfn::escapeshellcmd,
        "shell_exec" => sysfn::shell_exec,
        "inet_pton" => sysfn::inet_pton,
        "inet_ntop" => sysfn::inet_ntop,
        "is_uploaded_file" => sysfn::is_uploaded_file,
        "move_uploaded_file" => sysfn::move_uploaded_file,
        "mime_content_type" => sysfn::mime_content_type,
        "stripslashes" => textfn::stripslashes,
        "stripcslashes" => textfn::stripcslashes,
        "chunk_split" => textfn::chunk_split,
        "quoted_printable_encode" => textfn::quoted_printable_encode,
        "quoted_printable_decode" => textfn::quoted_printable_decode,
        "utf8_encode" => textfn::utf8_encode,
        "utf8_decode" => textfn::utf8_decode,
        "base_convert" => mathfn::base_convert,
        "bindec" => mathfn::bindec,
        "decbin" => mathfn::decbin,
        "decoct" => mathfn::decoct,
        "octdec" => mathfn::octdec,
        "log" => mathfn::log,
        "log10" => mathfn::log10,
        "log1p" => mathfn::log1p,
        "exp" => mathfn::exp,
        "expm1" => mathfn::expm1,
        "asin" => mathfn::asin,
        "acos" => mathfn::acos,
        "atan" => mathfn::atan,
        "tan" => mathfn::tan,
        "sinh" => mathfn::sinh,
        "cosh" => mathfn::cosh,
        "tanh" => mathfn::tanh,
        "asinh" => mathfn::asinh,
        "acosh" => mathfn::acosh,
        "atanh" => mathfn::atanh,
        "hypot" => mathfn::hypot,
        "fdiv" => mathfn::fdiv,
        "pi" => mathfn::pi,
    }
    asynchronous {
        "numfmt_create" => crate::intl::numfmt_create,
        "defined" => runtime::defined,
        "constant" => runtime::constant_fn,
        "array_find" => php84::array_find,
        "array_find_key" => php84::array_find_key,
        "array_any" => php84::array_any,
        "array_all" => php84::array_all,
        "trigger_error" => process::trigger_error,
        "user_error" => process::user_error,
        "iterator_to_array" => callback::iterator_to_array,
        "iterator_count" => callback::iterator_count,
        "array_map" => callback::array_map,
        "array_filter" => callback::array_filter,
        "array_reduce" => callback::array_reduce,
        "preg_replace_callback" => preg::preg_replace_callback,
        "call_user_func" => callback::call_user_func,
        "call_user_func_array" => callback::call_user_func_array,
        "array_udiff" => array2::array_udiff,
        "array_uintersect" => array2::array_uintersect,
        "array_diff_ukey" => array2::array_diff_ukey,
        "array_diff_uassoc" => array2::array_diff_uassoc,
        "array_intersect_uassoc" => array2::array_intersect_uassoc,
        "serialize" => serial::serialize,
        "unserialize" => serial::unserialize,
        "curl_exec" => curl::curl_exec,
        "preg_replace_callback_array" => callfn::preg_replace_callback_array,
        "array_intersect_ukey" => array2::array_intersect_ukey,
    }
    ref_first {
        "sort" => array_ref::sort,
        "rsort" => array_ref::rsort,
        "ksort" => array_ref::ksort,
        "krsort" => array_ref::krsort,
        "asort" => array_ref::asort,
        "arsort" => array_ref::arsort,
        "array_push" => array_ref::array_push,
        "array_pop" => array_ref::array_pop,
        "array_shift" => array_ref::array_shift,
        "array_unshift" => array_ref::array_unshift,
        "array_splice" => array_ref::array_splice,
        "end" => pointer::end,
        "reset" => pointer::reset,
        "next" => pointer::next,
        "prev" => pointer::prev,
        "natsort" => pointer::natsort,
        "natcasesort" => pointer::natcasesort,
        "settype" => scan::settype,
        "sodium_increment" => sodium::sodium_increment,
        "sodium_add" => sodium::sodium_add,
        "sodium_memzero" => sodium::sodium_memzero,
    }
    async_ref_first {
        "usort" => callback::usort,
        "uasort" => callback::uasort,
        "uksort" => callback::uksort,
        "array_walk" => callback::array_walk,
        "array_walk_recursive" => array2::array_walk_recursive,
    }
    out_second {
        "parse_str" => encoding::parse_str,
    }
    matches {
        "preg_match" => preg::preg_match,
        "preg_match_all" => preg::preg_match_all,
    }
    outs {
        "numfmt_parse" => crate::intl::numfmt_parse [3],
        "numfmt_parse_currency" => crate::intl::numfmt_parse_currency [2, 3],
        "exec" => process::exec [1, 2],
        "proc_open" => process::proc_open [2],
        "openssl_encrypt" => crypto::openssl_encrypt [5],
        "openssl_sign" => openssl_pkey::openssl_sign [1],
        "openssl_public_encrypt" => openssl_pkey::openssl_public_encrypt [1],
        "openssl_private_decrypt" => openssl_pkey::openssl_private_decrypt [1],
        "openssl_private_encrypt" => openssl_pkey::openssl_private_encrypt [1],
        "openssl_public_decrypt" => openssl_pkey::openssl_public_decrypt [1],
        "openssl_pkey_export" => openssl_pkey::openssl_pkey_export [1],
        "openssl_random_pseudo_bytes" => openssl_pkey::openssl_random_pseudo_bytes [1],
        "openssl_x509_export" => openssl_x509::openssl_x509_export [1],
        "openssl_pkcs12_read" => openssl_x509::openssl_pkcs12_read [1],
        "curl_multi_exec" => curl_multi::curl_multi_exec [1],
        "curl_multi_info_read" => curl_multi::curl_multi_info_read [1],
        "getimagesize" => imagesize::getimagesize [1],
        "getimagesizefromstring" => imagesize::getimagesizefromstring [1],
        "passthru" => sysfn::passthru [1],
        "similar_text" => textfn::similar_text [2],
        "stream_select" => streamio::stream_select [0, 1, 2],
    }
}

pub use math2::{sin, cos, sqrt, deg2rad, rad2deg, atan2, fmod, pow, is_finite, is_infinite, is_nan, dechex, hexdec, chr, ord, is_countable, is_iterable};
pub use string2::{addcslashes, count_chars, htmlentities, ip2long, long2ip, levenshtein, mb_strcut, mb_strimwidth, str_word_count, strcoll, strcspn, strspn, strnatcmp, strnatcasecmp, strncmp, strncasecmp, strpbrk, strrchr, strstr, strtok, strtr, substr_compare, substr_count, substr_replace};
pub use scan::{settype, sscanf};
pub use array2::{array_change_key_case, array_diff_assoc, array_intersect_assoc, array_replace_recursive, array_udiff, array_uintersect, array_diff_ukey, array_diff_uassoc, array_intersect_uassoc, array_walk_recursive};
pub use inspect::{print_r, var_export};
pub use url::parse_url;
pub use filter::{filter_constants, filter_var};
pub use preg2::{preg_grep, preg_last_error, preg_last_error_msg};
pub use array::array_chunk;
pub use array::array_column;
pub use array::array_combine;
pub use array::array_count_values;
pub use array::array_fill;
pub use array::array_fill_keys;
pub use array::array_flip;
pub use array::array_is_list;
pub use array::array_key_exists;
pub use array::array_key_first;
pub use callback::{iterator_count, iterator_to_array};
pub use serial::{serialize, unserialize};
pub use runtime::{ini_get, ini_set, getenv, putenv, set_error_handler, set_exception_handler, restore_error_handler, restore_exception_handler, register_shutdown_function, error_reporting, define, defined, header, header_remove, headers_sent, headers_list, http_response_code, php_sapi_name, phpversion, extension_loaded, function_exists, spl_autoload_register, memory_get_usage, gc_collect_cycles, set_time_limit, version_compare, memory_get_usage as memory_get_peak_usage, constant_fn as constant};
pub use objects::{get_class, get_parent_class, method_exists, property_exists, class_exists, interface_exists, enum_exists, is_a, is_subclass_of, get_object_vars, spl_object_id, spl_object_hash, class_implements};
pub use pointer::{current, current as pos, key, next, prev, natsort, natcasesort};
pub use dump::{var_dump, printf, vprintf};
pub use callfn::preg_replace_callback_array;
pub use array2::array_intersect_ukey;
pub use callfn::{preg_filter};
pub use streamfn::{stream_get_line, stream_set_blocking, stream_set_timeout, stream_set_write_buffer, stream_set_read_buffer, stream_set_chunk_size};
pub use imagesize::{getimagesize, getimagesizefromstring};
pub use sysfn::get_included_files as get_required_files;
pub use sysfn::passthru;
pub fn extra_constant(name: &str) -> Option<i64> {
    password::constant(name).or_else(|| sysfn::constant(name)).or_else(|| openssl_pkey::constant(name))
}
pub use sysfn::{hrtime, gettimeofday, getmypid, gethostname, sleep, time_nanosleep, error_log, error_clear_last, spl_autoload_functions, get_included_files, get_declared_classes, get_declared_interfaces, get_declared_traits, get_mangled_object_vars, openlog, syslog, closelog, escapeshellcmd, shell_exec, inet_pton, inet_ntop, is_uploaded_file, move_uploaded_file, mime_content_type};
pub use textfn::similar_text;
pub use openssl_pkey::{openssl_pkey_new, openssl_pkey_get_private, openssl_pkey_get_public, openssl_get_privatekey, openssl_get_publickey, openssl_pkey_get_details, openssl_pkey_free, openssl_free_key, openssl_pkey_export_to_file, openssl_pkey_derive, openssl_verify, openssl_error_string, openssl_digest, openssl_get_md_methods, openssl_get_cipher_methods, openssl_get_curve_names, openssl_sign, openssl_public_encrypt, openssl_private_decrypt, openssl_private_encrypt, openssl_public_decrypt, openssl_pkey_export, openssl_random_pseudo_bytes, constant as openssl_constant, string_constant as crypto_string_constant};
pub use openssl_x509::{openssl_x509_read, openssl_x509_free, openssl_x509_parse, openssl_x509_fingerprint, openssl_x509_export_to_file, openssl_x509_checkpurpose, openssl_x509_check_private_key, openssl_x509_verify, openssl_x509_export, openssl_pkcs12_read};
pub use sodium::{sodium_crypto_generichash, sodium_crypto_generichash_keygen, sodium_crypto_kdf_keygen, sodium_crypto_kdf_derive_from_key, sodium_crypto_sign_keypair, sodium_crypto_sign_seed_keypair, sodium_crypto_sign_secretkey, sodium_crypto_sign_publickey, sodium_crypto_sign_publickey_from_secretkey, sodium_crypto_sign_keypair_from_secretkey_and_publickey, sodium_crypto_sign_detached, sodium_crypto_sign_verify_detached, sodium_crypto_sign, sodium_crypto_sign_open, sodium_crypto_sign_ed25519_pk_to_curve25519, sodium_crypto_sign_ed25519_sk_to_curve25519, sodium_crypto_box_keypair, sodium_crypto_box_seed_keypair, sodium_crypto_box_secretkey, sodium_crypto_box_publickey, sodium_crypto_box_publickey_from_secretkey, sodium_crypto_box_keypair_from_secretkey_and_publickey, sodium_crypto_scalarmult, sodium_crypto_scalarmult_base, sodium_crypto_secretbox, sodium_crypto_secretbox_open, sodium_crypto_secretbox_keygen, sodium_crypto_box, sodium_crypto_box_open, sodium_crypto_box_seal, sodium_crypto_box_seal_open, sodium_crypto_aead_aes256gcm_is_available, sodium_crypto_aead_aes256gcm_encrypt, sodium_crypto_aead_aes256gcm_decrypt, sodium_crypto_aead_chacha20poly1305_encrypt, sodium_crypto_aead_chacha20poly1305_decrypt, sodium_crypto_aead_chacha20poly1305_ietf_encrypt, sodium_crypto_aead_chacha20poly1305_ietf_decrypt, sodium_crypto_aead_xchacha20poly1305_ietf_encrypt, sodium_crypto_aead_xchacha20poly1305_ietf_decrypt, sodium_crypto_aead_aes256gcm_keygen, sodium_crypto_aead_chacha20poly1305_keygen, sodium_crypto_aead_chacha20poly1305_ietf_keygen, sodium_crypto_aead_xchacha20poly1305_ietf_keygen, sodium_crypto_auth, sodium_crypto_auth_verify, sodium_crypto_auth_keygen, sodium_bin2hex, sodium_hex2bin, sodium_bin2base64, sodium_base642bin, sodium_compare, sodium_memcmp, sodium_pad, sodium_unpad, sodium_crypto_pwhash, sodium_crypto_pwhash_str, sodium_crypto_pwhash_str_verify, sodium_crypto_stream_xchacha20, sodium_crypto_stream_xchacha20_xor, sodium_increment, sodium_add, sodium_memzero};
pub use request::{apache_request_headers, get_headers, getallheaders, request_parse_body};
pub use crate::fs::directory::dir;
pub use hashing::hash_update_stream;
pub use streamio::{fscanf, stream_get_filters, stream_get_transports, stream_select};
pub use introspect::{get_defined_constants, get_defined_functions, get_include_path, localeconv, phpinfo, set_include_path};
pub use uucode::{convert_uudecode, convert_uuencode};
pub use textfn::{stripslashes, stripcslashes, chunk_split, quoted_printable_encode, quoted_printable_decode, utf8_encode, utf8_decode};
pub use mathfn::{base_convert, bindec, decbin, decoct, octdec, log, log10, log1p, exp, expm1, asin, acos, atan, tan, sinh, cosh, tanh, asinh, acosh, atanh, hypot, fdiv, pi};
pub use array::array_key_last;
pub use array::array_keys;
pub use array::array_merge;
pub use array::array_merge_recursive;
pub use array::array_pad;
pub use array::array_product;
pub use array::array_replace;
pub use array::array_reverse;
pub use array::array_search;
pub use array::array_slice;
pub use array::array_sum;
pub use array::array_unique;
pub use array::array_values;
pub use array::count;
pub use array::in_array;
pub use array::key_exists;
pub use array::sizeof;
pub use array_ref::array_pop;
pub use array_ref::array_push;
pub use array_ref::array_shift;
pub use array_ref::array_splice;
pub use array_ref::array_unshift;
pub use array_ref::arsort;
pub use array_ref::asort;
pub use pointer::end;
pub use array_ref::krsort;
pub use array_ref::ksort;
pub use pointer::reset;
pub use array_ref::rsort;
pub use array_ref::sort;
pub use callback::array_filter;
pub use callback::array_map;
pub use callback::array_reduce;
pub use callback::array_walk;
pub use callback::call_user_func;
pub use tokenizer::{token_get_all, token_name};
pub use callback::call_user_func_array;
pub use callback::uasort;
pub use callback::uksort;
pub use callback::usort;
pub use encoding::base64_decode;
pub use encoding::base64_encode;
pub use encoding::bin2hex;
pub use encoding::crc32;
pub use encoding::hash;
pub use encoding::hash_hmac;
pub use encoding::hash_equals;
pub use encoding::hex2bin;
pub use encoding::http_build_query;
pub use encoding::md5;
pub use encoding::rawurldecode;
pub use encoding::rawurlencode;
pub use encoding::sha1;
pub use encoding::urldecode;
pub use encoding::urlencode;
pub use format::number_format;
pub use format::sprintf;
pub use format::vsprintf;
pub use html::htmlspecialchars;
pub use html::strip_tags;
pub use json::json_decode;
pub use json::json_encode;
pub use json::json_last_error;
pub use json::json_last_error_msg;
pub use math::abs;
pub use math::boolval;
pub use math::ceil;
pub use math::doubleval;
pub use math::floatval;
pub use math::floor;
pub use math::intdiv;
pub use bcmath::{bcadd, bcceil, bccomp, bcdiv, bcdivmod, bcfloor, bcmod, bcmul, bcpow, bcpowmod, bcround, bcscale, bcsqrt, bcsub};
pub use math::intval;
pub use math::max;
pub use math::min;
pub use math::round;
pub use math::strval;
pub use misc::microtime;
pub use misc::mt_rand;
pub use misc::rand;
pub use misc::random_int;
pub use misc::time;
pub use misc::uniqid;
pub use misc::str_shuffle;
pub use html::html_entity_decode;
pub use html::htmlspecialchars_decode;
pub use encoding::parse_str;
pub use preg::preg_match;
pub use preg::preg_match_all;
pub use preg::preg_quote;
pub use preg::preg_replace;
pub use preg::preg_replace_callback;
pub use preg::preg_split;
pub use range::range;
pub use replace::str_ireplace;
pub use replace::str_replace;
pub use set::array_diff;
pub use set::array_diff_key;
pub use set::array_intersect;
pub use set::array_intersect_key;
pub use string::addslashes;
pub use string::chop;
pub use string::explode;
pub use string::implode;
pub use string::join;
pub use string::lcfirst;
pub use string::ltrim;
pub use string::nl2br;
pub use string::rtrim;
pub use string::str_contains;
pub use string::str_ends_with;
pub use string::str_pad;
pub use string::str_repeat;
pub use string::str_split;
pub use string::str_starts_with;
pub use string::strcasecmp;
pub use string::strcmp;
pub use string::stripos;
pub use string::strlen;
pub use string::strpos;
pub use string::strrev;
pub use string::strripos;
pub use string::strrpos;
pub use string::strtolower;
pub use string::strtoupper;
pub use string::substr;
pub use string::trim;
pub use string::ucfirst;
pub use string::ucwords;
pub use string::wordwrap;
pub use types::get_debug_type;
pub use types::gettype;
pub use types::is_array;
pub use types::is_bool;
pub use types::is_callable;
pub use types::is_double;
pub use types::is_float;
pub use types::is_int;
pub use types::is_integer;
pub use types::is_long;
pub use types::is_null;
pub use types::is_numeric;
pub use types::is_object;
pub use types::is_scalar;
pub use types::is_string;
pub use crate::fs::funcs::{fopen, fclose, fread, fwrite, fputs, fgets, fgetc, feof, fflush, ftell, fseek, rewind, ftruncate, flock, fstat, stream_get_contents, stream_get_meta_data, stream_copy_to_stream, fpassthru, file_get_contents, file_put_contents, readfile, file, file_exists, is_file, is_dir, is_link, is_readable, is_writable, is_executable, filesize, filemtime, fileatime, filectime, fileperms, fileowner, filegroup, fileinode, stat, lstat, filetype, touch, unlink, mkdir, rmdir, rename, copy, realpath, sys_get_temp_dir, tempnam, tmpfile, scandir, glob, opendir, readdir, rewinddir, closedir, chmod, chown, chgrp, clearstatcache, disk_free_space, diskfreespace, disk_total_space, dirname, basename, pathinfo, fnmatch, umask, getcwd, chdir, readlink, symlink, link, is_resource, get_resource_type, get_resource_id, stream_context_create, stream_get_wrappers, fprintf, vfprintf, fgetcsv, str_getcsv, fputcsv, is_writable as is_writeable};
pub use crypto::{openssl_encrypt, openssl_decrypt, openssl_cipher_iv_length, random_bytes, md5_file, hash_file};
pub use password::{constant as password_constant, string_constant as password_string_constant};
pub use password::{password_hash, password_verify, password_needs_rehash, password_get_info, password_algos};
pub use hashing::{hash_init, hash_update, hash_update_file, hash_final, hash_copy, hash_pbkdf2, hash_hkdf, hash_algos, hash_hmac_algos, hash_hmac_file};
pub use finfo::{finfo_open, finfo_file, finfo_close};
pub use mt::{mt_srand, mt_srand as srand, mt_getrandmax, mt_getrandmax as getrandmax};
pub use classes_info::{class_alias, class_parents, class_uses, trait_exists, get_class_methods, get_class_vars};
pub use process::{debug_backtrace, error_get_last, spl_autoload_unregister, gc_enable, gc_disable, gc_enabled, setlocale, php_uname, posix_getpwuid, posix_getgrgid, usleep, flush, ignore_user_abort, connection_aborted, escapeshellarg, proc_close, session_create_id, stream_isatty, stream_resolve_include_path, stream_context_set_option, opcache_invalidate, memory_reset_peak_usage, get_cfg_var, curl_version, exec, proc_open, trigger_error, user_error};
pub use curl::{curl_init, curl_copy_handle, curl_setopt, curl_setopt_array, curl_exec, curl_getinfo, curl_error, curl_errno, curl_strerror, curl_close, curl_reset, curl_pause, curl_upkeep, curl_escape, curl_unescape};
pub use curl_multi::{curl_multi_init, curl_multi_add_handle, curl_multi_remove_handle, curl_multi_exec, curl_multi_select, curl_multi_info_read, curl_multi_getcontent, curl_multi_close, curl_multi_setopt, curl_multi_errno, curl_multi_strerror, curl_share_init, curl_share_setopt, curl_share_close, curl_share_errno, curl_share_strerror};
pub use curl_consts::curl_constant;
pub use crate::fs::http::{stream_context_get_options, stream_context_get_params, stream_context_set_params, stream_context_get_default, stream_context_set_default, http_get_last_response_headers, http_clear_last_response_headers};
