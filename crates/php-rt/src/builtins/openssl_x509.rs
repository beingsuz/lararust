use super::args::Args;
use super::diag::warning;
use super::openssl_der::{self as der, Tlv};
use super::openssl_key::{self as keys, Key, push_error, push_errors};
use super::openssl_pkey::{Md, resolve, verify_with};
use super::util::str_value;
use crate::{Array, Error, Object, ObjectRef, Result, Value};

pub struct OpenSslCert {
    pub der: Vec<u8>,
}

impl Object for OpenSslCert {
    fn class(&self) -> &str {
        "OpenSSLCertificate"
    }

    fn to_array(&self) -> Option<Value> {
        Some(Value::from(Array::new()))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

fn cert_value(der: Vec<u8>) -> Value {
    Value::Object(ObjectRef::new(OpenSslCert { der }))
}

pub fn cert_der_of(value: &Value) -> Option<Vec<u8>> {
    match value {
        Value::Object(o) => o.0.as_any()?.downcast_ref::<OpenSslCert>().map(|c| c.der.clone()),
        _ => None,
    }
}

pub fn pem_certificate(input: &[u8]) -> Option<Vec<u8>> {
    der::pem_blocks(input)
        .into_iter()
        .find(|b| matches!(b.label.as_str(), "CERTIFICATE" | "X509 CERTIFICATE" | "TRUSTED CERTIFICATE") && Cert::parse(&b.der).is_some())
        .map(|b| b.der)
}

pub fn public_key_of(der: &[u8]) -> Option<Key> {
    keys::parse_spki(Cert::parse(der)?.spki.raw)
}

pub struct Extension<'a> {
    pub oid: String,
    pub critical: bool,
    pub value: &'a [u8],
}

pub struct Cert<'a> {
    pub tbs: Tlv<'a>,
    pub version: i64,
    pub serial: &'a [u8],
    pub issuer: Tlv<'a>,
    pub subject: Tlv<'a>,
    pub not_before: Tlv<'a>,
    pub not_after: Tlv<'a>,
    pub spki: Tlv<'a>,
    pub extensions: Vec<Extension<'a>>,
    pub signature_oid: String,
    pub signature: Vec<u8>,
}

impl<'a> Cert<'a> {
    pub fn parse(input: &'a [u8]) -> Option<Cert<'a>> {
        let outer = der::sequence(input)?;
        if outer.len() != 3 || outer[0].tag != der::SEQUENCE {
            return None;
        }
        let tbs = outer[0];
        let signature_oid = der::oid_text(der::children(outer[1].body)?.first()?)?;
        let signature = der::bit_string_bytes(&outer[2])?;
        let fields = der::children(tbs.body)?;
        let mut at = 0;
        let mut version = 0;
        if fields.first()?.tag == 0xa0 {
            version = der::small_int(&der::read_exact(fields[0].body)?)?;
            at = 1;
        }
        let serial = fields.get(at)?;
        (serial.tag == der::INTEGER).then_some(())?;
        let issuer = *fields.get(at + 2)?;
        let validity = der::children(fields.get(at + 3)?.body)?;
        let subject = *fields.get(at + 4)?;
        let spki = *fields.get(at + 5)?;
        let mut extensions = Vec::new();
        for field in &fields[at + 6..] {
            if field.tag != 0xa3 {
                continue;
            }
            let list = der::read_exact(field.body)?;
            for item in der::children(list.body)? {
                let parts = der::children(item.body)?;
                let oid = der::oid_text(parts.first()?)?;
                let (critical, value) = match parts.len() {
                    2 => (false, parts[1]),
                    3 => (parts[1].body.first().is_some_and(|b| *b != 0), parts[2]),
                    _ => return None,
                };
                (value.tag == der::OCTET_STRING).then_some(())?;
                extensions.push(Extension { oid, critical, value: value.body });
            }
        }
        Some(Cert {
            tbs,
            version,
            serial: serial.body,
            issuer,
            subject,
            not_before: *validity.first()?,
            not_after: *validity.get(1)?,
            spki,
            extensions,
            signature_oid,
            signature,
        })
    }
}

const ATTRIBUTES: &[(&str, &str, &str)] = &[
    ("2.5.4.3", "CN", "commonName"),
    ("2.5.4.6", "C", "countryName"),
    ("2.5.4.7", "L", "localityName"),
    ("2.5.4.8", "ST", "stateOrProvinceName"),
    ("2.5.4.10", "O", "organizationName"),
    ("2.5.4.11", "OU", "organizationalUnitName"),
    ("1.2.840.113549.1.9.1", "emailAddress", "emailAddress"),
    ("2.5.4.5", "serialNumber", "serialNumber"),
    ("2.5.4.4", "SN", "surname"),
    ("2.5.4.42", "GN", "givenName"),
    ("2.5.4.12", "title", "title"),
    ("2.5.4.9", "street", "streetAddress"),
    ("2.5.4.17", "postalCode", "postalCode"),
    ("2.5.4.13", "description", "description"),
    ("2.5.4.15", "businessCategory", "businessCategory"),
    ("2.5.4.43", "initials", "initials"),
    ("2.5.4.44", "generationQualifier", "generationQualifier"),
    ("2.5.4.46", "dnQualifier", "dnQualifier"),
    ("2.5.4.65", "pseudonym", "pseudonym"),
    ("2.5.4.97", "organizationIdentifier", "organizationIdentifier"),
    ("0.9.2342.19200300.100.1.25", "DC", "domainComponent"),
    ("0.9.2342.19200300.100.1.1", "UID", "userId"),
    ("1.3.6.1.4.1.311.60.2.1.1", "jurisdictionL", "jurisdictionLocalityName"),
    ("1.3.6.1.4.1.311.60.2.1.2", "jurisdictionST", "jurisdictionStateOrProvinceName"),
    ("1.3.6.1.4.1.311.60.2.1.3", "jurisdictionC", "jurisdictionCountryName"),
];

const SIGNATURES: &[(&str, &str, &str, i64)] = &[
    ("1.2.840.113549.1.1.4", "RSA-MD5", "md5WithRSAEncryption", 8),
    ("1.2.840.113549.1.1.5", "RSA-SHA1", "sha1WithRSAEncryption", 65),
    ("1.2.840.113549.1.1.11", "RSA-SHA256", "sha256WithRSAEncryption", 668),
    ("1.2.840.113549.1.1.12", "RSA-SHA384", "sha384WithRSAEncryption", 669),
    ("1.2.840.113549.1.1.13", "RSA-SHA512", "sha512WithRSAEncryption", 670),
    ("1.2.840.113549.1.1.14", "RSA-SHA224", "sha224WithRSAEncryption", 671),
    ("1.2.840.113549.1.1.10", "RSASSA-PSS", "rsassaPss", 912),
    ("1.2.840.10045.4.1", "ecdsa-with-SHA1", "ecdsa-with-SHA1", 416),
    ("1.2.840.10045.4.3.1", "ecdsa-with-SHA224", "ecdsa-with-SHA224", 793),
    ("1.2.840.10045.4.3.2", "ecdsa-with-SHA256", "ecdsa-with-SHA256", 794),
    ("1.2.840.10045.4.3.3", "ecdsa-with-SHA384", "ecdsa-with-SHA384", 795),
    ("1.2.840.10045.4.3.4", "ecdsa-with-SHA512", "ecdsa-with-SHA512", 796),
    ("1.3.101.112", "ED25519", "ED25519", 1087),
    ("1.3.101.113", "ED448", "ED448", 1088),
];

const EXTENSIONS: &[(&str, &str)] = &[
    ("2.5.29.19", "basicConstraints"),
    ("2.5.29.15", "keyUsage"),
    ("2.5.29.37", "extendedKeyUsage"),
    ("2.5.29.17", "subjectAltName"),
    ("2.5.29.18", "issuerAltName"),
    ("2.5.29.14", "subjectKeyIdentifier"),
    ("2.5.29.35", "authorityKeyIdentifier"),
    ("2.5.29.31", "crlDistributionPoints"),
    ("2.5.29.46", "freshestCRL"),
    ("1.3.6.1.5.5.7.1.1", "authorityInfoAccess"),
    ("1.3.6.1.5.5.7.1.11", "subjectInfoAccess"),
    ("2.5.29.32", "certificatePolicies"),
    ("2.5.29.30", "nameConstraints"),
    ("2.5.29.36", "policyConstraints"),
    ("2.5.29.54", "inhibitAnyPolicy"),
    ("2.16.840.1.113730.1.1", "nsCertType"),
    ("2.16.840.1.113730.1.13", "nsComment"),
    ("1.3.6.1.4.1.11129.2.4.2", "ct_precert_scts"),
    ("1.3.6.1.4.1.11129.2.4.3", "ct_precert_poison"),
    ("1.3.6.1.5.5.7.1.24", "tlsfeature"),
];

const EKU: &[(&str, &str, u32)] = &[
    ("1.3.6.1.5.5.7.3.1", "TLS Web Server Authentication", XKU_SSL_SERVER),
    ("1.3.6.1.5.5.7.3.2", "TLS Web Client Authentication", XKU_SSL_CLIENT),
    ("1.3.6.1.5.5.7.3.3", "Code Signing", XKU_CODE_SIGN),
    ("1.3.6.1.5.5.7.3.4", "E-mail Protection", XKU_SMIME),
    ("1.3.6.1.5.5.7.3.5", "IPSec End System", 0),
    ("1.3.6.1.5.5.7.3.6", "IPSec Tunnel", 0),
    ("1.3.6.1.5.5.7.3.7", "IPSec User", 0),
    ("1.3.6.1.5.5.7.3.8", "Time Stamping", XKU_TIMESTAMP),
    ("1.3.6.1.5.5.7.3.9", "OCSP Signing", XKU_OCSP_SIGN),
    ("1.3.6.1.5.5.7.3.10", "dvcs", XKU_DVCS),
    ("2.5.29.37.0", "Any Extended Key Usage", XKU_ANYEKU),
    ("1.3.6.1.4.1.311.10.3.3", "Microsoft Server Gated Crypto", XKU_SGC),
    ("2.16.840.1.113730.4.1", "Netscape Server Gated Crypto", XKU_SGC),
    ("1.3.6.1.4.1.311.2.1.21", "Microsoft Individual Code Signing", 0),
    ("1.3.6.1.4.1.311.2.1.22", "Microsoft Commercial Code Signing", 0),
    ("1.3.6.1.4.1.311.10.3.1", "Microsoft Trust List Signing", 0),
    ("1.3.6.1.4.1.311.10.3.4", "Microsoft Encrypted File System", 0),
    ("1.3.6.1.4.1.311.20.2.2", "Microsoft Smartcard Login", 0),
];

const XKU_SSL_SERVER: u32 = 0x1;
const XKU_SSL_CLIENT: u32 = 0x2;
const XKU_SMIME: u32 = 0x4;
const XKU_CODE_SIGN: u32 = 0x8;
const XKU_SGC: u32 = 0x10;
const XKU_OCSP_SIGN: u32 = 0x20;
const XKU_TIMESTAMP: u32 = 0x40;
const XKU_DVCS: u32 = 0x80;
const XKU_ANYEKU: u32 = 0x100;

const KU_DIGITAL_SIGNATURE: u32 = 0x0080;
const KU_NON_REPUDIATION: u32 = 0x0040;
const KU_KEY_ENCIPHERMENT: u32 = 0x0020;
const KU_KEY_AGREEMENT: u32 = 0x0008;
const KU_KEY_CERT_SIGN: u32 = 0x0004;
const KU_CRL_SIGN: u32 = 0x0002;

const NS_SSL_CLIENT: u32 = 0x80;
const NS_SSL_SERVER: u32 = 0x40;
const NS_SMIME: u32 = 0x20;
const NS_SSL_CA: u32 = 0x04;
const NS_SMIME_CA: u32 = 0x02;
const NS_ANY_CA: u32 = 0x07;

fn attribute_names(oid: &str) -> Option<(&'static str, &'static str)> {
    ATTRIBUTES.iter().find(|(o, _, _)| *o == oid).map(|(_, s, l)| (*s, *l))
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn hex_colon(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn string_to_utf8(tag: u8, body: &[u8]) -> Vec<u8> {
    match tag {
        0x0c => body.to_vec(),
        0x1e => {
            let units: Vec<u16> = body.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units).into_bytes()
        }
        0x1c => body
            .chunks(4)
            .filter(|c| c.len() == 4)
            .filter_map(|c| char::from_u32(u32::from_be_bytes([c[0], c[1], c[2], c[3]])))
            .collect::<String>()
            .into_bytes(),
        _ => body.iter().map(|b| char::from(*b)).collect::<String>().into_bytes(),
    }
}

struct Entry<'a> {
    oid: String,
    value: Tlv<'a>,
}

fn name_entries<'a>(name: &Tlv<'a>) -> Vec<Vec<Entry<'a>>> {
    let mut sets = Vec::new();
    for set in der::children(name.body).unwrap_or_default() {
        let mut entries = Vec::new();
        for item in der::children(set.body).unwrap_or_default() {
            let parts = der::children(item.body).unwrap_or_default();
            if let (Some(oid), Some(value)) = (parts.first().and_then(der::oid_text), parts.get(1)) {
                entries.push(Entry { oid, value: *value });
            }
        }
        sets.push(entries);
    }
    sets
}

pub fn name_oneline(name: &Tlv<'_>) -> String {
    let mut out = String::new();
    for entry in name_entries(name).into_iter().flatten() {
        out.push('/');
        out.push_str(attribute_names(&entry.oid).map_or(entry.oid.as_str(), |(s, _)| s));
        out.push('=');
        for b in entry.value.body {
            if (b' '..=b'~').contains(b) {
                out.push(char::from(*b));
            } else {
                out.push_str(&format!("\\x{b:02X}"));
            }
        }
    }
    out
}

fn name_print_oneline(name: &Tlv<'_>) -> String {
    name_entries(name)
        .into_iter()
        .flatten()
        .map(|entry| {
            let key = attribute_names(&entry.oid).map_or(entry.oid.clone(), |(s, _)| s.to_owned());
            let value = String::from_utf8_lossy(&string_to_utf8(entry.value.tag, entry.value.body)).into_owned();
            let quoted = if value.contains([',', '+', '=', '"', '<', '>', ';']) || value.starts_with(' ') || value.ends_with(' ') {
                format!("\"{value}\"")
            } else {
                value
            };
            format!("{key} = {quoted}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn name_array(name: &Tlv<'_>, short: bool) -> Value {
    let mut out = Array::new();
    for entry in name_entries(name).into_iter().flatten() {
        let key = match attribute_names(&entry.oid) {
            Some((s, l)) => if short { s } else { l },
            None => if short { "UNDEF" } else { "undefined" },
        };
        let value = str_value(string_to_utf8(entry.value.tag, entry.value.body));
        let key_value = Value::from(key);
        match out.get(&key_value).cloned() {
            Some(Value::Array(existing)) => {
                let mut list = (*existing).clone();
                list.push(value);
                out.insert(key_value, Value::from(list));
            }
            Some(previous) => {
                let mut list = Array::new();
                list.push(previous);
                list.push(value);
                out.insert(key_value, Value::from(list));
            }
            None => out.insert(key_value, value),
        }
    }
    Value::from(out)
}

fn canonical_string(bytes: &[u8]) -> Vec<u8> {
    let is_space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    let start = bytes.iter().position(|b| !is_space(*b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|b| !is_space(*b)).map_or(start, |e| e + 1);
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if b >= 0x80 {
            out.push(b);
            i += 1;
        } else if is_space(b) {
            out.push(b' ');
            while i < end && is_space(bytes[i]) {
                i += 1;
            }
        } else {
            out.push(b.to_ascii_lowercase());
            i += 1;
        }
    }
    out
}

pub fn name_hash(name: &Tlv<'_>) -> u32 {
    let mut canonical = Vec::new();
    for set in name_entries(name) {
        let mut items = Vec::new();
        for entry in set {
            let value = if matches!(entry.value.tag, 0x0c | 0x13 | 0x14 | 0x16 | 0x1e | 0x1c | 0x1a) {
                der::tlv(0x0c, &canonical_string(&string_to_utf8(entry.value.tag, entry.value.body)))
            } else {
                entry.value.raw.to_vec()
            };
            items.push(der::seq(&[&der::oid(&entry.oid), &value]));
        }
        canonical.extend(der::tlv(der::SET, &items.concat()));
    }
    let digest = Md::Sha1.digest(&canonical);
    u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]])
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn time_to_unix(time: &Tlv<'_>) -> Option<i64> {
    let text = std::str::from_utf8(time.body).ok()?;
    let (year, rest) = match time.tag {
        0x17 => {
            let yy: i64 = text.get(..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, text.get(2..)?)
        }
        0x18 => (text.get(..4)?.parse().ok()?, text.get(4..)?),
        _ => return None,
    };
    let field = |at: usize| -> Option<i64> { rest.get(at..at + 2)?.parse().ok() };
    let (month, day, hour, minute) = (field(0)?, field(2)?, field(4)?, field(6)?);
    let second = field(8).unwrap_or(0);
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

fn serial_decimal(bytes: &[u8]) -> String {
    let negative = bytes.first().is_some_and(|b| b & 0x80 != 0);
    let magnitude = der::strip_zeros(bytes);
    if negative {
        return format!("-0x{}", hex_upper(magnitude));
    }
    if keys::bit_length(magnitude) >= 128 {
        return format!("0x{}", hex_upper(magnitude));
    }
    magnitude.iter().fold(0u128, |acc, b| (acc << 8) | u128::from(*b)).to_string()
}

fn serial_hex(bytes: &[u8]) -> String {
    let magnitude = der::strip_zeros(bytes);
    if magnitude.is_empty() { "00".into() } else { hex_upper(magnitude) }
}

struct Flags {
    version: i64,
    self_signed: bool,
    bcons: bool,
    ca: bool,
    kusage: Option<u32>,
    xkusage: Option<u32>,
    xku_critical: bool,
    nscert: Option<u32>,
}

fn flags(cert: &Cert<'_>) -> Flags {
    let mut out = Flags {
        version: cert.version,
        self_signed: cert.issuer.raw == cert.subject.raw,
        bcons: false,
        ca: false,
        kusage: None,
        xkusage: None,
        xku_critical: false,
        nscert: None,
    };
    for ext in &cert.extensions {
        match ext.oid.as_str() {
            "2.5.29.19" => {
                out.bcons = true;
                if let Some(seq) = der::read_exact(ext.value) {
                    out.ca = der::children(seq.body).unwrap_or_default().first().is_some_and(|t| t.tag == 0x01 && t.body.first().is_some_and(|b| *b != 0));
                }
            }
            "2.5.29.15" => {
                let bits = der::read_exact(ext.value).filter(|t| t.tag == der::BIT_STRING).map(|t| t.body.get(1..).unwrap_or_default().to_vec()).unwrap_or_default();
                out.kusage = Some(u32::from(bits.first().copied().unwrap_or(0)) | (u32::from(bits.get(1).copied().unwrap_or(0)) << 8));
            }
            "2.5.29.37" => {
                let mut mask = 0;
                if let Some(seq) = der::read_exact(ext.value) {
                    for oid in der::children(seq.body).unwrap_or_default().iter().filter_map(der::oid_text) {
                        mask |= EKU.iter().find(|(o, _, _)| *o == oid).map_or(0, |(_, _, bit)| *bit);
                    }
                }
                out.xkusage = Some(mask);
                out.xku_critical = ext.critical;
            }
            "2.16.840.1.113730.1.1" => {
                let bits = der::read_exact(ext.value).filter(|t| t.tag == der::BIT_STRING).map(|t| t.body.get(1).copied().unwrap_or(0)).unwrap_or(0);
                out.nscert = Some(u32::from(bits));
            }
            _ => {}
        }
    }
    out
}

impl Flags {
    fn ku_reject(&self, usage: u32) -> bool {
        self.kusage.is_some_and(|k| k & usage == 0)
    }

    fn xku_reject(&self, usage: u32) -> bool {
        self.xkusage.is_some_and(|k| k & usage == 0)
    }

    fn ns_reject(&self, usage: u32) -> bool {
        self.nscert.is_some_and(|k| k & usage == 0)
    }

    fn check_ca(&self) -> i32 {
        if self.ku_reject(KU_KEY_CERT_SIGN) {
            return 0;
        }
        if self.bcons {
            return i32::from(self.ca);
        }
        if self.version == 0 && self.self_signed {
            3
        } else if self.kusage.is_some() {
            4
        } else if self.nscert.is_some_and(|n| n & NS_ANY_CA != 0) {
            5
        } else {
            0
        }
    }

    fn check_ssl_ca(&self) -> i32 {
        let ca = self.check_ca();
        if ca == 0 {
            return 0;
        }
        if self.nscert.is_none_or(|n| n & NS_SSL_CA != 0) { ca } else { 0 }
    }

    fn ssl_server(&self, ca: bool) -> i32 {
        if self.xku_reject(XKU_SSL_SERVER | XKU_SGC) {
            return 0;
        }
        if ca {
            return self.check_ssl_ca();
        }
        if self.ns_reject(NS_SSL_SERVER) || self.ku_reject(KU_DIGITAL_SIGNATURE | KU_KEY_ENCIPHERMENT | KU_KEY_AGREEMENT) {
            return 0;
        }
        1
    }

    fn smime(&self, ca: bool) -> i32 {
        if self.xku_reject(XKU_SMIME) {
            return 0;
        }
        if ca {
            let ca_ret = self.check_ca();
            if ca_ret == 0 {
                return 0;
            }
            if self.nscert.is_some_and(|n| n & NS_SMIME_CA != 0) || ca_ret != 2 {
                return ca_ret;
            }
            return 0;
        }
        match self.nscert {
            Some(n) if n & NS_SMIME != 0 => 1,
            Some(n) if n & NS_SSL_CLIENT != 0 => 2,
            Some(_) => 0,
            None => 1,
        }
    }

    fn purpose(&self, id: i64, ca: bool) -> i32 {
        match id {
            1 => {
                if self.xku_reject(XKU_SSL_CLIENT) {
                    0
                } else if ca {
                    self.check_ssl_ca()
                } else if self.ku_reject(KU_DIGITAL_SIGNATURE | KU_KEY_AGREEMENT) || self.ns_reject(NS_SSL_CLIENT) {
                    0
                } else {
                    1
                }
            }
            2 => self.ssl_server(ca),
            3 => {
                let ret = self.ssl_server(ca);
                if ret == 0 || ca {
                    ret
                } else if self.ku_reject(KU_KEY_ENCIPHERMENT) {
                    0
                } else {
                    ret
                }
            }
            4 | 5 => {
                let ret = self.smime(ca);
                let needed = if id == 4 { KU_DIGITAL_SIGNATURE | KU_NON_REPUDIATION } else { KU_KEY_ENCIPHERMENT };
                if ret == 0 || ca {
                    ret
                } else if self.ku_reject(needed) {
                    0
                } else {
                    ret
                }
            }
            6 => {
                if ca {
                    let ca_ret = self.check_ca();
                    if ca_ret == 2 { 0 } else { ca_ret }
                } else {
                    i32::from(!self.ku_reject(KU_CRL_SIGN))
                }
            }
            7 => 1,
            8 => {
                if ca {
                    self.check_ca()
                } else {
                    1
                }
            }
            9 => {
                if ca {
                    return self.check_ca();
                }
                if let Some(k) = self.kusage
                    && (k & !(KU_NON_REPUDIATION | KU_DIGITAL_SIGNATURE) != 0 || k & (KU_NON_REPUDIATION | KU_DIGITAL_SIGNATURE) == 0)
                {
                    return 0;
                }
                if self.xkusage != Some(XKU_TIMESTAMP) || !self.xku_critical {
                    return 0;
                }
                1
            }
            10 => {
                if ca {
                    return self.check_ca();
                }
                let Some(k) = self.kusage else { return 0 };
                if k & KU_DIGITAL_SIGNATURE == 0 || k & (KU_KEY_CERT_SIGN | KU_CRL_SIGN) != 0 {
                    return 0;
                }
                let Some(x) = self.xkusage else { return 0 };
                if x & XKU_CODE_SIGN == 0 || x & (XKU_ANYEKU | XKU_SSL_SERVER) != 0 || (self.bcons && self.ca) {
                    return 0;
                }
                1
            }
            _ => 0,
        }
    }
}

const PURPOSES: &[(i64, &str, &str)] = &[
    (1, "sslclient", "SSL client"),
    (2, "sslserver", "SSL server"),
    (3, "nssslserver", "Netscape SSL server"),
    (4, "smimesign", "S/MIME signing"),
    (5, "smimeencrypt", "S/MIME encryption"),
    (6, "crlsign", "CRL signing"),
    (7, "any", "Any Purpose"),
    (8, "ocsphelper", "OCSP helper"),
    (9, "timestampsign", "Time Stamp signing"),
    (10, "codesign", "Code signing"),
];

fn ip_text(bytes: &[u8]) -> String {
    match bytes.len() {
        4 => bytes.iter().map(u8::to_string).collect::<Vec<_>>().join("."),
        16 => bytes.chunks(2).map(|c| format!("{:X}", u16::from_be_bytes([c[0], c[1]]))).collect::<Vec<_>>().join(":"),
        _ => "<invalid>".into(),
    }
}

fn general_name(tlv: &Tlv<'_>, dir_oneline: bool) -> String {
    let text = || String::from_utf8_lossy(tlv.body).into_owned();
    match tlv.tag {
        0x81 => format!("email:{}", text()),
        0x82 => format!("DNS:{}", text()),
        0x86 => format!("URI:{}", text()),
        0x87 => format!("IP Address:{}", ip_text(tlv.body)),
        0x88 => format!("Registered ID:{}", der::oid_from_body(tlv.body).unwrap_or_default()),
        0xa4 => {
            let inner = der::read_exact(tlv.body);
            let shown = inner.map(|n| if dir_oneline { name_oneline(&n) } else { name_print_oneline(&n) }).unwrap_or_default();
            format!("DirName:{shown}")
        }
        0xa0 => "othername:<unsupported>".into(),
        0xa3 => "X400Name:<unsupported>".into(),
        0xa5 => "EdiPartyName:<unsupported>".into(),
        _ => String::new(),
    }
}

fn print_extension(ext: &Extension<'_>) -> Option<String> {
    let top = der::read_exact(ext.value)?;
    let items = || der::children(top.body).unwrap_or_default();
    Some(match ext.oid.as_str() {
        "2.5.29.19" => {
            let items = items();
            let ca = items.first().is_some_and(|t| t.tag == 0x01 && t.body.first().is_some_and(|b| *b != 0));
            let mut out = format!("CA:{}", if ca { "TRUE" } else { "FALSE" });
            if let Some(path) = items.iter().find(|t| t.tag == der::INTEGER).and_then(der::small_int) {
                out.push_str(&format!(", pathlen:{path}"));
            }
            out
        }
        "2.5.29.15" => {
            let bits = top.body.get(1..).unwrap_or_default();
            let names = [
                "Digital Signature", "Non Repudiation", "Key Encipherment", "Data Encipherment", "Key Agreement", "Certificate Sign", "CRL Sign",
                "Encipher Only", "Decipher Only",
            ];
            names
                .iter()
                .enumerate()
                .filter(|(i, _)| bits.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0))
                .map(|(_, n)| *n)
                .collect::<Vec<_>>()
                .join(", ")
        }
        "2.5.29.37" => items()
            .iter()
            .filter_map(der::oid_text)
            .map(|oid| EKU.iter().find(|(o, _, _)| *o == oid).map_or(oid.clone(), |(_, name, _)| (*name).to_owned()))
            .collect::<Vec<_>>()
            .join(", "),
        "2.5.29.17" | "2.5.29.18" => items().iter().map(|t| general_name(t, false)).collect::<Vec<_>>().join(", "),
        "2.5.29.14" => hex_colon(top.body),
        "2.5.29.35" => {
            let parts = items();
            let mut lines = Vec::new();
            let has_more = parts.iter().any(|t| t.tag != 0x80);
            for part in &parts {
                match part.tag {
                    0x80 => lines.push(if has_more { format!("keyid:{}", hex_colon(part.body)) } else { hex_colon(part.body) }),
                    0xa1 => lines.extend(der::children(part.body).unwrap_or_default().iter().map(|t| general_name(t, true))),
                    0x82 => lines.push(format!("serial:{}", hex_colon(der::strip_zeros(part.body)))),
                    _ => {}
                }
            }
            lines.join("\n")
        }
        "2.5.29.31" | "2.5.29.46" => {
            let mut out = String::new();
            for (i, point) in items().iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                for field in der::children(point.body).unwrap_or_default() {
                    if field.tag != 0xa0 {
                        continue;
                    }
                    let Some(name) = der::read_exact(field.body) else { continue };
                    if name.tag == 0xa0 {
                        out.push_str("Full Name:\n");
                        for general in der::children(name.body).unwrap_or_default() {
                            out.push_str(&format!("  {}\n", general_name(&general, true)));
                        }
                    }
                }
            }
            out
        }
        "1.3.6.1.5.5.7.1.1" | "1.3.6.1.5.5.7.1.11" => items()
            .iter()
            .filter_map(|access| {
                let parts = der::children(access.body)?;
                let method = der::oid_text(parts.first()?)?;
                let label = match method.as_str() {
                    "1.3.6.1.5.5.7.48.1" => "OCSP".to_owned(),
                    "1.3.6.1.5.5.7.48.2" => "CA Issuers".to_owned(),
                    "1.3.6.1.5.5.7.48.5" => "CA Repository".to_owned(),
                    other => other.to_owned(),
                };
                Some(format!("{label} - {}", general_name(parts.get(1)?, true)))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "2.5.29.32" => items()
            .iter()
            .filter_map(|policy| {
                let parts = der::children(policy.body)?;
                let oid = der::oid_text(parts.first()?)?;
                let shown = if oid == "2.5.29.32.0" { "X509v3 Any Policy".to_owned() } else { oid };
                let mut out = format!("Policy: {shown}");
                if let Some(qualifiers) = parts.get(1) {
                    for qualifier in der::children(qualifiers.body).unwrap_or_default() {
                        let q = der::children(qualifier.body).unwrap_or_default();
                        let kind = q.first().and_then(der::oid_text).unwrap_or_default();
                        if kind == "1.3.6.1.5.5.7.2.1"
                            && let Some(uri) = q.get(1)
                        {
                            out.push_str(&format!("\n  CPS: {}", String::from_utf8_lossy(uri.body)));
                        } else if kind == "1.3.6.1.5.5.7.2.2" {
                            out.push_str("\n  User Notice:");
                        }
                    }
                }
                Some(out)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "2.16.840.1.113730.1.13" => String::from_utf8_lossy(top.body).into_owned(),
        _ => return None,
    })
}

fn extension_name(oid: &str) -> String {
    EXTENSIONS.iter().find(|(o, _)| *o == oid).map_or_else(|| oid.to_owned(), |(_, n)| (*n).to_owned())
}

fn parse_array(cert: &Cert<'_>, short: bool) -> Value {
    let mut out = Array::new();
    let set = |out: &mut Array, key: &str, value: Value| out.insert(Value::from(key), value);
    set(&mut out, "name", Value::Str(name_oneline(&cert.subject)));
    set(&mut out, "subject", name_array(&cert.subject, short));
    set(&mut out, "hash", Value::Str(format!("{:08x}", name_hash(&cert.subject))));
    set(&mut out, "issuer", name_array(&cert.issuer, short));
    set(&mut out, "version", Value::Int(cert.version));
    set(&mut out, "serialNumber", Value::Str(serial_decimal(cert.serial)));
    set(&mut out, "serialNumberHex", Value::Str(serial_hex(cert.serial)));
    set(&mut out, "validFrom", str_value(cert.not_before.body.to_vec()));
    set(&mut out, "validTo", str_value(cert.not_after.body.to_vec()));
    set(&mut out, "validFrom_time_t", time_to_unix(&cert.not_before).map_or(Value::Bool(false), Value::Int));
    set(&mut out, "validTo_time_t", time_to_unix(&cert.not_after).map_or(Value::Bool(false), Value::Int));
    let (sn, ln, nid) = SIGNATURES.iter().find(|(o, _, _, _)| *o == cert.signature_oid).map_or(("UNDEF", "undefined", 0), |(_, s, l, n)| (*s, *l, *n));
    set(&mut out, "signatureTypeSN", Value::from(sn));
    set(&mut out, "signatureTypeLN", Value::from(ln));
    set(&mut out, "signatureTypeNID", Value::Int(nid));
    let flags = flags(cert);
    let mut purposes = Array::new();
    for (id, short_name, long_name) in PURPOSES {
        let mut entry = Array::new();
        entry.push(Value::Bool(flags.purpose(*id, false) != 0));
        entry.push(Value::Bool(flags.purpose(*id, true) != 0));
        entry.push(Value::from(if short { *short_name } else { *long_name }));
        purposes.insert(Value::Int(*id), Value::from(entry));
    }
    set(&mut out, "purposes", Value::from(purposes));
    let mut extensions = Array::new();
    for ext in &cert.extensions {
        let value = print_extension(ext).map_or_else(|| str_value(ext.value.to_vec()), Value::Str);
        extensions.insert(Value::from(extension_name(&ext.oid)), value);
    }
    set(&mut out, "extensions", Value::from(extensions));
    Value::from(out)
}

fn cert_from_value(value: &Value) -> Option<Vec<u8>> {
    if let Some(der) = cert_der_of(value) {
        return Some(der);
    }
    let text = match value {
        Value::Str(s) => s.clone(),
        Value::Object(o) => o.to_string()?,
        _ => return None,
    };
    let input = match text.strip_prefix("file://").filter(|_| text.len() > 7) {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => {
                push_errors(&["error:FFFFFFFF80000002:system library::No such file or directory", "error:10000080:BIO routines::no such file"]);
                return None;
            }
        },
        None => crate::bytes::into_bytes(text),
    };
    let found = pem_certificate(&input);
    if found.is_none() {
        push_error("error:0480006C:PEM routines::no start line");
    }
    found
}

fn cert_arg(func: &str, args: &[Value]) -> Result<Option<Vec<u8>>> {
    match args.first() {
        Some(value @ (Value::Str(_) | Value::Object(_))) => Ok(cert_from_value(value)),
        Some(value @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => Ok(cert_from_value(&Value::Str(value.to_php_string()))),
        other => Err(Error::type_error(format!(
            "{func}(): Argument #1 ($certificate) must be of type OpenSSLCertificate|string, {} given",
            other.map(super::args::given_name).unwrap_or_else(|| "null".into())
        ))),
    }
}

pub fn openssl_x509_read(args: &[Value]) -> Result<Value> {
    match cert_arg("openssl_x509_read", args)? {
        Some(der) => Ok(cert_value(der)),
        None => Err(warning("openssl_x509_read(): X.509 Certificate cannot be retrieved")),
    }
}

pub fn openssl_x509_free(args: &[Value]) -> Result<Value> {
    cert_arg("openssl_x509_free", args)?;
    Ok(Value::Null)
}

pub fn openssl_x509_parse(args: &[Value]) -> Result<Value> {
    let short = Args::new("openssl_x509_parse", args).bool_or(1, "short_names", true)?;
    let Some(der) = cert_arg("openssl_x509_parse", args)? else { return Ok(Value::Bool(false)) };
    Ok(Cert::parse(&der).map_or(Value::Bool(false), |cert| parse_array(&cert, short)))
}

pub fn openssl_x509_fingerprint(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_x509_fingerprint", args);
    let Some(der) = cert_arg("openssl_x509_fingerprint", args)? else {
        return Err(warning("openssl_x509_fingerprint(): X.509 Certificate cannot be retrieved"));
    };
    let name = a.string_or(1, "digest_algo", "sha1")?;
    let binary = a.bool_or(2, "binary", false)?;
    let Some(md) = Md::by_name(&name) else { return Err(warning("openssl_x509_fingerprint(): Unknown digest algorithm")) };
    Ok(super::encoding::digest_output(md.digest(&der), binary))
}

pub fn openssl_x509_export(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let Some(der) = cert_arg("openssl_x509_export", args)? else {
        return Err(warning("openssl_x509_export(): X.509 Certificate cannot be retrieved"));
    };
    if let Some(slot) = outs.first_mut() {
        *slot = Value::Str(der::pem_encode("CERTIFICATE", &der));
    }
    Ok(Value::Bool(true))
}

pub fn openssl_x509_export_to_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_x509_export_to_file", args);
    let Some(der) = cert_arg("openssl_x509_export_to_file", args)? else {
        return Err(warning("openssl_x509_export_to_file(): X.509 Certificate cannot be retrieved"));
    };
    let path = a.string(1, "output_filename")?;
    if std::fs::write(&path, der::pem_encode("CERTIFICATE", &der)).is_err() {
        return Err(warning(format!("openssl_x509_export_to_file(): Error opening file {path}")));
    }
    Ok(Value::Bool(true))
}

fn signature_md(oid: &str) -> Option<Option<Md>> {
    Some(match oid {
        "1.2.840.113549.1.1.4" => Some(Md::Md5),
        "1.2.840.113549.1.1.5" | "1.2.840.10045.4.1" => Some(Md::Sha1),
        "1.2.840.113549.1.1.14" | "1.2.840.10045.4.3.1" => Some(Md::Sha224),
        "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" => Some(Md::Sha256),
        "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => Some(Md::Sha384),
        "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" => Some(Md::Sha512),
        "1.3.101.112" => None,
        _ => return None,
    })
}

fn signed_by(cert: &Cert<'_>, key: &Key) -> i64 {
    let family = match key {
        Key::Rsa(_) => "1.2.840.113549.1.1.",
        Key::Ec { .. } => "1.2.840.10045.4.",
        Key::Ed25519 { .. } => "1.3.101.112",
        Key::X25519 { .. } => return -1,
    };
    if !cert.signature_oid.starts_with(family) {
        return -1;
    }
    match signature_md(&cert.signature_oid) {
        Some(md) => verify_with(key, md, cert.tbs.raw, &cert.signature).0,
        None => -1,
    }
}

pub fn openssl_x509_verify(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_x509_verify", args);
    let Some(der) = cert_arg("openssl_x509_verify", args)? else { return Ok(Value::Int(-1)) };
    let Some(key) = resolve("openssl_x509_verify", &a.value(1), true, None)? else { return Ok(Value::Int(-1)) };
    let Some(cert) = Cert::parse(&der) else { return Ok(Value::Int(-1)) };
    Ok(Value::Int(signed_by(&cert, &key)))
}

pub fn openssl_x509_check_private_key(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_x509_check_private_key", args);
    let Some(der) = cert_arg("openssl_x509_check_private_key", args)? else { return Ok(Value::Bool(false)) };
    let Some(key) = resolve("openssl_x509_check_private_key", &a.value(1), false, Some(Vec::new()))? else { return Ok(Value::Bool(false)) };
    let Some(public) = public_key_of(&der) else { return Ok(Value::Bool(false)) };
    Ok(Value::Bool(public.spki_der() == key.spki_der()))
}

fn load_ca_certs(paths: &Array) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for path in paths.values() {
        let path = std::path::PathBuf::from(path.to_php_string());
        let files: Vec<std::path::PathBuf> = if path.is_dir() {
            std::fs::read_dir(&path).map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default()
        } else {
            vec![path]
        };
        for file in files {
            if let Ok(bytes) = std::fs::read(&file) {
                out.extend(der::pem_blocks(&bytes).into_iter().filter(|b| b.label == "CERTIFICATE").map(|b| b.der));
            }
        }
    }
    out
}

pub fn openssl_x509_checkpurpose(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_x509_checkpurpose", args);
    let purpose = a.int(1, "purpose")?;
    let Some(der) = cert_arg("openssl_x509_checkpurpose", args)? else { return Ok(Value::Int(-1)) };
    let Some(cert) = Cert::parse(&der) else { return Ok(Value::Int(-1)) };
    let trusted = match a.get(2) {
        Some(Value::Array(paths)) => load_ca_certs(paths),
        _ => Vec::new(),
    };
    let mut chain_ok = false;
    for ca_der in &trusted {
        let Some(ca) = Cert::parse(ca_der) else { continue };
        if ca.subject.raw != cert.issuer.raw {
            continue;
        }
        let Some(ca_key) = keys::parse_spki(ca.spki.raw) else { continue };
        if signed_by(&cert, &ca_key) == 1 && (ca_der == &der || flags(&ca).purpose(purpose, true) != 0) {
            chain_ok = true;
            break;
        }
    }
    if !chain_ok {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(flags(&cert).purpose(purpose, false) != 0))
}

fn bmp_password(password: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(password);
    let mut out: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    out.extend_from_slice(&[0, 0]);
    out
}

fn pkcs12_kdf(md: Md, password: &[u8], salt: &[u8], id: u8, iterations: u64, length: usize) -> Vec<u8> {
    let (u, v) = match md {
        Md::Sha512 | Md::Sha384 => (if md == Md::Sha512 { 64 } else { 48 }, 128),
        Md::Sha256 => (32, 64),
        Md::Sha224 => (28, 64),
        _ => (20, 64),
    };
    let _ = u;
    let repeat = |bytes: &[u8]| -> Vec<u8> {
        if bytes.is_empty() {
            return Vec::new();
        }
        let size = v * bytes.len().div_ceil(v);
        bytes.iter().cycle().take(size).copied().collect()
    };
    let d = vec![id; v];
    let mut i: Vec<u8> = [repeat(salt), repeat(password)].concat();
    let mut out = Vec::new();
    while out.len() < length {
        let mut a = md.digest(&[d.as_slice(), &i].concat());
        for _ in 1..iterations {
            a = md.digest(&a);
        }
        out.extend_from_slice(&a);
        if out.len() >= length {
            break;
        }
        let b: Vec<u8> = a.iter().cycle().take(v).copied().collect();
        for chunk in i.chunks_mut(v) {
            let mut carry = 1u16;
            for k in (0..v).rev() {
                let sum = u16::from(chunk[k]) + u16::from(b[k]) + carry;
                chunk[k] = sum as u8;
                carry = sum >> 8;
            }
        }
    }
    out.truncate(length);
    out
}

fn decrypt_with_algorithm(algorithm: &Tlv<'_>, password: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let parts = der::children(algorithm.body)?;
    let oid = der::oid_text(parts.first()?)?;
    match oid.as_str() {
        "1.2.840.113549.1.5.13" => {
            use pkcs8::der::Decode;
            let scheme = pkcs8::pkcs5::EncryptionScheme::from_der(algorithm.raw).ok()?;
            scheme.decrypt(password, data).ok()
        }
        "1.2.840.113549.1.12.1.3" => {
            let params = der::children(parts.get(1)?.body)?;
            let salt = params.first()?.body;
            let iterations = der::small_int(params.get(1)?)? as u64;
            let bmp = bmp_password(password);
            let key = pkcs12_kdf(Md::Sha1, &bmp, salt, 1, iterations, 24);
            let iv = pkcs12_kdf(Md::Sha1, &bmp, salt, 2, iterations, 8);
            keys::cbc_decrypt::<des::TdesEde3>(&key, &iv, data)
        }
        _ => None,
    }
}

fn content_octets(tlv: &Tlv<'_>) -> Vec<u8> {
    if tlv.tag & 0x20 == 0 {
        return tlv.body.to_vec();
    }
    der::children(tlv.body).unwrap_or_default().iter().flat_map(|c| c.body.to_vec()).collect()
}

struct Bags {
    keys: Vec<Key>,
    certs: Vec<(Vec<u8>, bool)>,
}

fn has_local_key_id(attributes: Option<&Tlv<'_>>) -> bool {
    attributes.is_some_and(|set| {
        der::children(set.body)
            .unwrap_or_default()
            .iter()
            .any(|attr| der::children(attr.body).unwrap_or_default().first().and_then(der::oid_text).as_deref() == Some("1.2.840.113549.1.9.21"))
    })
}

fn read_bags(contents: &[u8], password: &[u8], bags: &mut Bags) -> Option<()> {
    for bag in der::sequence(contents)? {
        let parts = der::children(bag.body)?;
        let kind = der::oid_text(parts.first()?)?;
        let value = der::read_exact(parts.get(1)?.body)?;
        match kind.as_str() {
            "1.2.840.113549.1.12.10.1.1" => bags.keys.push(keys::parse_pkcs8(value.raw)?),
            "1.2.840.113549.1.12.10.1.2" => {
                let info = der::children(value.body)?;
                let plain = decrypt_with_algorithm(info.first()?, password, info.get(1)?.body)?;
                bags.keys.push(keys::parse_pkcs8(&plain)?);
            }
            "1.2.840.113549.1.12.10.1.3" => {
                let cert = der::children(value.body)?;
                let inner = der::read_exact(cert.get(1)?.body)?;
                bags.certs.push((inner.body.to_vec(), has_local_key_id(parts.get(2))));
            }
            _ => {}
        }
    }
    Some(())
}

fn pkcs12_parse(input: &[u8], password: &[u8]) -> std::result::Result<Bags, &'static str> {
    let bad = "error:11800071:PKCS12 routines::mac verify failure";
    let pfx = der::sequence(input).ok_or("error:0680007B:asn1 encoding routines::header too long")?;
    let auth_safe = der::children(pfx.get(1).ok_or(bad)?.body).ok_or(bad)?;
    let data = der::read_exact(auth_safe.get(1).ok_or(bad)?.body).ok_or(bad)?;
    let data = content_octets(&data);
    if let Some(mac) = pfx.get(2) {
        let parts = der::children(mac.body).ok_or(bad)?;
        let digest_info = der::children(parts.first().ok_or(bad)?.body).ok_or(bad)?;
        let md_oid = der::children(digest_info.first().ok_or(bad)?.body).and_then(|p| p.first().and_then(der::oid_text)).ok_or(bad)?;
        let md = match md_oid.as_str() {
            "1.3.14.3.2.26" => Md::Sha1,
            "2.16.840.1.101.3.4.2.1" => Md::Sha256,
            "2.16.840.1.101.3.4.2.2" => Md::Sha384,
            "2.16.840.1.101.3.4.2.3" => Md::Sha512,
            _ => return Err(bad),
        };
        let expected = digest_info.get(1).ok_or(bad)?.body;
        let salt = parts.get(1).ok_or(bad)?.body;
        let iterations = parts.get(2).and_then(der::small_int).unwrap_or(1) as u64;
        let length = md.digest(b"").len();
        let mac_key = pkcs12_kdf(md, &bmp_password(password), salt, 3, iterations, length);
        let name = match md {
            Md::Sha1 => "sha1",
            Md::Sha256 => "sha256",
            Md::Sha384 => "sha384",
            _ => "sha512",
        };
        if super::hashing::hmac(name, &mac_key, &data).as_deref() != Some(expected) {
            return Err(bad);
        }
    }
    let mut bags = Bags { keys: Vec::new(), certs: Vec::new() };
    for info in der::sequence(&data).ok_or(bad)? {
        let parts = der::children(info.body).ok_or(bad)?;
        let kind = der::oid_text(parts.first().ok_or(bad)?).ok_or(bad)?;
        let content = der::read_exact(parts.get(1).ok_or(bad)?.body).ok_or(bad)?;
        match kind.as_str() {
            "1.2.840.113549.1.7.1" => read_bags(&content_octets(&content), password, &mut bags).ok_or(bad)?,
            "1.2.840.113549.1.7.6" => {
                let encrypted = der::children(content.body).ok_or(bad)?;
                let info = der::children(encrypted.get(1).ok_or(bad)?.body).ok_or(bad)?;
                let ciphertext = content_octets(info.get(2).ok_or(bad)?);
                let plain = decrypt_with_algorithm(info.get(1).ok_or(bad)?, password, &ciphertext)
                    .ok_or("error:11800065:PKCS12 routines::pkcs12 pbe crypt error")?;
                read_bags(&plain, password, &mut bags).ok_or(bad)?;
            }
            _ => {}
        }
    }
    Ok(bags)
}

pub fn openssl_pkcs12_read(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_pkcs12_read", args);
    let input = a.bytes(0, "pkcs12")?;
    let password = a.bytes(2, "passphrase")?;
    let bags = match pkcs12_parse(&input, &password) {
        Ok(bags) => bags,
        Err(error) => {
            push_error(error);
            return Ok(Value::Bool(false));
        }
    };
    let mut out = Array::new();
    let key = bags.keys.first();
    let leaf_index = bags
        .certs
        .iter()
        .position(|(der, local)| *local || key.is_some_and(|k| public_key_of(der).is_some_and(|p| p.spki_der() == k.spki_der())));
    if let Some(index) = leaf_index {
        out.insert(Value::from("cert"), Value::Str(der::pem_encode("CERTIFICATE", &bags.certs[index].0)));
    }
    if let Some(pem) = key.and_then(Key::pkcs8_der) {
        out.insert(Value::from("pkey"), Value::Str(der::pem_encode("PRIVATE KEY", &pem)));
    }
    let extra: Vec<Value> = bags
        .certs
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != leaf_index)
        .map(|(_, (der, _))| Value::Str(der::pem_encode("CERTIFICATE", der)))
        .collect();
    if !extra.is_empty() {
        out.insert(Value::from("extracerts"), Value::from(extra));
    }
    if let Some(slot) = outs.first_mut() {
        *slot = Value::from(out);
    }
    Ok(Value::Bool(true))
}
