//! Blocking client streams (plain TCP or rustls) for IMAP and MQTT.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};

use super::net;

/// How a TLS server certificate is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tls {
    /// Plain TCP (only for loopback; callers refuse it elsewhere).
    None,
    /// Normal verification against the web roots.
    Verify,
    /// Accept any certificate (printers on the LAN use self-signed ones).
    AnyCert,
    /// Exact SHA-256 fingerprint of the server certificate, for a self-signed NAS.
    Pinned([u8; 32]),
}

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    pub fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Tls(s) => &s.sock,
        }
    }
    pub fn set_read_timeout(&self, d: Option<Duration>) {
        let _ = self.tcp().set_read_timeout(d);
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(buf),
            Stream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(buf),
            Stream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

#[derive(Debug)]
struct AcceptAny(Arc<rustls::crypto::CryptoProvider>, Option<[u8; 32]>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if let Some(pin) = self.1 {
            use sha2::{Digest, Sha256};
            let actual: [u8; 32] = Sha256::digest(cert.as_ref()).into();
            if actual != pin {
                return Err(rustls::Error::General("server certificate fingerprint changed".into()));
            }
        }
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[allow(deprecated)] // ring provider without post-quantum groups is all we need
fn config(mode: Tls) -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|_| anyhow!("TLS setup failed"))?;
    let cfg = if matches!(mode, Tls::AnyCert | Tls::Pinned(_)) {
        let pin = match mode { Tls::Pinned(pin) => Some(pin), _ => None };
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAny(provider, pin)))
            .with_no_client_auth()
    } else {
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    Ok(Arc::new(cfg))
}

/// Connect (guarded: no metadata/link-local targets) and optionally wrap in TLS.
pub fn connect(host: &str, port: u16, mode: Tls, timeout: Duration) -> Result<Stream> {
    let addr = net::resolve_checked(host, port)?;
    connect_addr(host, addr, mode, timeout)
}

pub fn connect_addr(host: &str, addr: std::net::SocketAddr, mode: Tls, timeout: Duration) -> Result<Stream> {
    let port = addr.port();
    let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|_| anyhow!("cannot connect to {host}:{port}"))?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let _ = tcp.set_nodelay(true);
    if mode == Tls::None {
        return Ok(Stream::Plain(tcp));
    }
    let name = ServerName::try_from(host.to_string()).map_err(|_| anyhow!("bad host name"))?;
    let conn = ClientConnection::new(config(mode)?, name).context("TLS setup failed")?;
    Ok(Stream::Tls(Box::new(StreamOwned::new(conn, tcp))))
}
