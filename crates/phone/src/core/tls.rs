//! TLS with certificate pinning by SHA-256 fingerprint (no CA validation, no
//! hostname check: the pinned fingerprint is the only trust anchor).

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio_rustls::TlsConnector;

/// The ring crypto provider (never aws-lc, never openssl).
#[allow(deprecated)] // the replacement only adds post-quantum groups we do not need
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Lower-case hex SHA-256 of a DER certificate.
pub fn fingerprint_hex(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Normalise user/QR supplied fingerprints: strip separators, lower-case.
pub fn normalize_fingerprint(fp: &str) -> String {
    fp.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Accepts exactly one certificate: the one whose fingerprint matches.
/// With `expected == None` it trusts on first use and records what it saw
/// (used only for the pairing handshake, where the user compares the check string).
#[derive(Debug)]
pub struct PinnedVerifier {
    expected: Option<String>,
    seen: Mutex<Option<String>>,
    algs: WebPkiSupportedAlgorithms,
}

impl PinnedVerifier {
    pub fn new(expected: Option<&str>) -> Self {
        PinnedVerifier {
            expected: expected.map(normalize_fingerprint),
            seen: Mutex::new(None),
            algs: provider().signature_verification_algorithms,
        }
    }

    /// Fingerprint of the last certificate presented by a server.
    pub fn seen(&self) -> Option<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, Error> {
        let fp = fingerprint_hex(end_entity.as_ref());
        *self.seen.lock().unwrap() = Some(fp.clone());
        match &self.expected {
            Some(want) if *want != fp => Err(Error::General(
                "certificate fingerprint does not match the pinned one".into(),
            )),
            _ => Ok(rustls::client::danger::ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// A connector that pins `expected` (or trusts on first use when `None`).
pub fn pinned_connector(expected: Option<&str>) -> (TlsConnector, Arc<PinnedVerifier>) {
    let verifier = Arc::new(PinnedVerifier::new(expected));
    let provider = provider();
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    (TlsConnector::from(Arc::new(config)), verifier)
}

/// Server name for the handshake (IP literal or DNS name); ignored by the verifier.
pub fn server_name(host: &str) -> ServerName<'static> {
    ServerName::try_from(host.to_string()).unwrap_or_else(|_| {
        ServerName::try_from("rustbox.local".to_string()).expect("static name is valid")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_known_vector() {
        // SHA-256 of the empty input.
        assert_eq!(
            fingerprint_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn normalize_strips_separators() {
        assert_eq!(normalize_fingerprint("AB:cd-12 ef"), "abcd12ef");
    }

    #[test]
    fn server_name_never_fails() {
        let _ = server_name("192.168.1.2");
        let _ = server_name("pc.local");
        let _ = server_name("not a host!");
    }
}
