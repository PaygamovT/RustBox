//! Self-signed LAN certificate: generated once, persisted as `cert.pem` / `key.pem`
//! in the data directory, pinned by the phone through its SHA-256 fingerprint.

use std::io;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use tokio_rustls::TlsAcceptor;

const CERT_FILE: &str = "cert.pem";
const KEY_FILE: &str = "key.pem";

/// The LAN identity: certificate chain, private key, and fingerprint.
pub struct TlsIdentity {
    pub cert_der: Vec<u8>,
    pub cert_pem: String,
    key_pem: String,
    /// SHA-256 of the DER certificate as lowercase hex.
    pub fingerprint: String,
}

impl TlsIdentity {
    /// Load `cert.pem`/`key.pem` from `dir`, generating and persisting them if absent or unreadable.
    pub fn load_or_create(dir: &Path, pc_name: &str) -> Result<TlsIdentity> {
        if let (Ok(c), Ok(k)) = (
            std::fs::read_to_string(dir.join(CERT_FILE)),
            std::fs::read_to_string(dir.join(KEY_FILE)),
        ) {
            if let Ok(id) = Self::from_pem(c, k) {
                return Ok(id);
            }
        }
        let mut names = vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ];
        if !pc_name.is_empty() && !names.iter().any(|n| n == pc_name) {
            names.push(pc_name.to_string());
        }
        let mut params = rcgen::CertificateParams::new(names).context("certificate params")?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "RustBox Agent");
        let key = rcgen::KeyPair::generate().context("generate key")?;
        let cert = params.self_signed(&key).context("self-sign certificate")?;
        let cert_pem = cert.pem();
        let key_pem = key.serialize_pem();
        std::fs::create_dir_all(dir)?;
        crate::store::write_atomic(&dir.join(CERT_FILE), cert_pem.as_bytes())?;
        crate::store::write_atomic(&dir.join(KEY_FILE), key_pem.as_bytes())?;
        restrict_permissions(&dir.join(KEY_FILE))?;
        Self::from_pem(cert_pem, key_pem)
    }

    fn from_pem(cert_pem: String, key_pem: String) -> Result<TlsIdentity> {
        let der = CertificateDer::from_pem_slice(cert_pem.as_bytes()).context("parse cert.pem")?;
        PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).context("parse key.pem")?;
        Ok(TlsIdentity {
            fingerprint: hex::encode(Sha256::digest(der.as_ref())),
            cert_der: der.as_ref().to_vec(),
            cert_pem,
            key_pem,
        })
    }

    /// Build a TLS acceptor (ring provider, HTTP/1.1 only).
    // The ring provider has no post-quantum groups (hence the deprecation); classic suites suffice
    // for a pinned LAN link and keep the build free of cmake/NASM.
    #[allow(deprecated)]
    pub fn acceptor(&self) -> Result<TlsAcceptor> {
        let cert = CertificateDer::from_pem_slice(self.cert_pem.as_bytes())?;
        let key = PrivateKeyDer::from_pem_slice(self.key_pem.as_bytes())?;
        let mut cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)?;
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(TlsAcceptor::from(Arc::new(cfg)))
    }
}

#[cfg(unix)]
fn restrict_permissions(p: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict_permissions(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_once_and_reloaded() {
        let d = tempfile::tempdir().unwrap();
        let a = TlsIdentity::load_or_create(d.path(), "PC").unwrap();
        assert_eq!(a.fingerprint.len(), 64);
        let b = TlsIdentity::load_or_create(d.path(), "PC").unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        a.acceptor().unwrap();
    }
}
