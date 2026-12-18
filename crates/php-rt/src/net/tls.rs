use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};

use super::{Kind, NetError, NetResult};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TlsSettings {
    pub verify_peer: bool,
    pub verify_host: bool,
    pub ca_file: Option<String>,
    pub ca_path: Option<String>,
    pub cert: Option<String>,
    pub key: Option<String>,
}

impl TlsSettings {
    pub fn secure() -> Self {
        Self { verify_peer: true, verify_host: true, ..Self::default() }
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[derive(Debug)]
struct IgnoreName(Arc<WebPkiServerVerifier>);

impl ServerCertVerifier for IgnoreName {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.0.verify_server_cert(end_entity, intermediates, server_name, ocsp, now) {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

fn ca_error(path: &str, kind: &str) -> NetError {
    NetError::new(Kind::Tls, 77, format!("error setting certificate verify locations:  {kind}: {path}"))
}

fn load_pem_certs(path: &str, store: &mut RootCertStore) -> usize {
    let Ok(iter) = CertificateDer::pem_file_iter(path) else { return 0 };
    let mut added = 0;
    for cert in iter.flatten() {
        if store.add(cert).is_ok() {
            added += 1;
        }
    }
    added
}

fn roots(settings: &TlsSettings) -> NetResult<RootCertStore> {
    let mut store = RootCertStore::empty();
    if settings.ca_file.is_none() && settings.ca_path.is_none() {
        store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        return Ok(store);
    }
    if let Some(file) = &settings.ca_file
        && load_pem_certs(file, &mut store) == 0
    {
        return Err(ca_error(file, "CAfile"));
    }
    if let Some(dir) = &settings.ca_path {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    load_pem_certs(&entry.path().to_string_lossy(), &mut store);
                }
            }
        }
        if store.is_empty() {
            return Err(ca_error(dir, "CApath"));
        }
    }
    Ok(store)
}

fn client_auth(settings: &TlsSettings) -> NetResult<Option<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)>> {
    let Some(cert_path) = &settings.cert else { return Ok(None) };
    let fail = || NetError::new(Kind::Tls, 58, format!("could not load PEM client certificate from {cert_path}"));
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_file_iter(cert_path).map_err(|_| fail())?.flatten().collect();
    if certs.is_empty() {
        return Err(fail());
    }
    let key_path = settings.key.as_deref().unwrap_or(cert_path);
    let key = PrivateKeyDer::from_pem_file(key_path)
        .map_err(|_| NetError::new(Kind::Tls, 58, format!("unable to set private key file: '{key_path}' type PEM")))?;
    Ok(Some((certs, key)))
}

static CONFIGS: LazyLock<Mutex<HashMap<TlsSettings, Arc<ClientConfig>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn config(settings: &TlsSettings) -> NetResult<Arc<ClientConfig>> {
    if let Some(found) = CONFIGS.lock().ok().and_then(|c| c.get(settings).cloned()) {
        return Ok(found);
    }
    let provider = provider();
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| NetError::new(Kind::Tls, 35, format!("TLS connect error: {e}")))?;
    let builder = if !settings.verify_peer {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
    } else {
        let store = Arc::new(roots(settings)?);
        if settings.verify_host {
            builder.with_root_certificates(store)
        } else {
            let inner = WebPkiServerVerifier::builder_with_provider(store, provider)
                .build()
                .map_err(|e| NetError::new(Kind::Tls, 77, format!("error setting certificate verify locations: {e}")))?;
            builder.dangerous().with_custom_certificate_verifier(Arc::new(IgnoreName(inner)))
        }
    };
    let config = match client_auth(settings)? {
        Some((certs, key)) => builder
            .with_client_auth_cert(certs, key)
            .map_err(|e| NetError::new(Kind::Tls, 58, format!("unable to use client certificate: {e}")))?,
        None => builder.with_no_client_auth(),
    };
    let config = Arc::new(config);
    if let Ok(mut cache) = CONFIGS.lock() {
        cache.insert(settings.clone(), config.clone());
    }
    Ok(config)
}

pub fn server_name(host: &str) -> NetResult<ServerName<'static>> {
    ServerName::try_from(host.to_owned())
        .map_err(|_| NetError::new(Kind::Tls, 35, format!("TLS connect error: invalid server name {host}")))
}

pub fn handshake_error(error: &std::io::Error, host: &str) -> NetError {
    let inner = error.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    match inner {
        Some(rustls::Error::InvalidCertificate(cert)) => {
            let reason = match cert {
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                    let target = match host.parse::<std::net::IpAddr>() {
                        Ok(std::net::IpAddr::V4(_)) => "ipv4 address",
                        Ok(std::net::IpAddr::V6(_)) => "ipv6 address",
                        Err(_) => "hostname",
                    };
                    return NetError::new(
                        Kind::Tls,
                        60,
                        format!("SSL: no alternative certificate subject name matches target {target} '{host}'"),
                    )
                    .with_detail("name");
                }
                CertificateError::Expired | CertificateError::ExpiredContext { .. } => "certificate has expired",
                CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                    "certificate is not yet valid"
                }
                CertificateError::UnknownIssuer => "unable to get local issuer certificate",
                CertificateError::Revoked => "certificate revoked",
                CertificateError::BadSignature => "certificate signature failure",
                _ => "unable to verify the first certificate",
            };
            NetError::new(Kind::Tls, 60, format!("SSL certificate problem: {reason}"))
        }
        Some(other) => NetError::new(Kind::Tls, 35, format!("TLS connect error: {other}")),
        None => NetError::new(Kind::Tls, 35, format!("TLS connect error: {}", super::io_reason(error))),
    }
}
