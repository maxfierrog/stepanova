//! # TLS Module
//!
//! The server speaks only TLS. Its certificate is self-signed, made the
//! first time it opens its directory and kept there (`tls.der`, and its key
//! in `tls.key`, readable by its owner alone), and no authority signs it:
//! a device trusts it by pinning it the first time it reaches the server.
//! Its fingerprint is that of the certificate's bytes. Handshakes run each
//! on a task of its own, bounded in time, so a slow one holds up no other
//! connection. A client that accepts any certificate and tells which it was
//! shown serves the `pair` command, which prints the same fingerprint the
//! device shows, and tests.

use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::future;
use std::io;
use std::io::Write;
use std::net::SocketAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use axum::serve::Listener;
use rcgen::generate_simple_self_signed;
use rustls::ClientConfig;
use rustls::DigitallySignedStruct;
use rustls::Error;
use rustls::ServerConfig;
use rustls::SignatureScheme;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::client::danger::ServerCertVerified;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::crypto::ring;
use rustls::crypto::verify_tls12_signature;
use rustls::crypto::verify_tls13_signature;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::pki_types::ServerName;
use rustls::pki_types::UnixTime;
use stepanova_core::hash::Hash;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::sync::mpsc::Receiver;
use tokio::time;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use ureq::Agent;
use ureq::AgentBuilder;

/* CONSTANTS */

/// The file holding the server's certificate.
const CERTIFICATE: &str = "tls.der";
/// The file holding its private key.
const KEY: &str = "tls.key";
/// How long a handshake may take before the connection is dropped.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long to wait after the system fails to accept a connection.
const PAUSE: Duration = Duration::from_millis(50);

/* TYPE ALIASES */

/// The certificate a server showed, once it has shown one.
pub type Shown = Arc<Mutex<Option<Hash>>>;

/* API STRUCTURES */

/// Connections through a TLS handshake, handed to the routes as they come,
/// with where each came from.
pub struct Secured {
    handshaken: Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

/* STRUCTURES */

/// A check of a server's certificate that takes any, and records which,
/// while still checking that the server holds its key.
#[derive(Debug)]
struct Any {
    provider: Arc<CryptoProvider>,
    shown: Shown,
}

/* IMPLEMENTATIONS */

impl Secured {
    /// The connections `listener` accepts, each through a handshake as the
    /// server `tls` describes.
    pub fn new(listener: TcpListener, tls: Arc<ServerConfig>) -> Result<Self> {
        let local = listener.local_addr()?;
        let (sender, handshaken) = mpsc::channel(64);
        let acceptor = TlsAcceptor::from(tls);
        tokio::spawn(async move {
            loop {
                let Ok((tcp, peer)) = listener.accept().await else {
                    time::sleep(PAUSE).await;
                    continue;
                };
                let (acceptor, sender) = (acceptor.clone(), sender.clone());
                tokio::spawn(async move {
                    let shaken = time::timeout(HANDSHAKE, acceptor.accept(tcp));
                    if let Ok(Ok(stream)) = shaken.await {
                        let _ = sender.send((stream, peer)).await;
                    }
                });
            }
        });
        Ok(Self { handshaken, local })
    }
}

impl Listener for Secured {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.handshaken.recv().await {
            Some(connection) => connection,
            None => future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local)
    }
}

impl ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let mut shown = self
            .shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *shown = Some(Hash::of(end_entity.as_ref()));
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self
            .provider
            .signature_verification_algorithms;
        verify_tls12_signature(message, cert, signed, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self
            .provider
            .signature_verification_algorithms;
        verify_tls13_signature(message, cert, signed, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// The server's TLS, from the certificate and key kept in `dir`, made the
/// first time; and the certificate's fingerprint.
pub(crate) fn kept(dir: &Path) -> Result<(Arc<ServerConfig>, Hash)> {
    let (certificate, key) = match (
        fs::read(dir.join(CERTIFICATE)),
        fs::read(dir.join(KEY)),
    ) {
        (Ok(certificate), Ok(key)) => (certificate, key),
        _ => made(dir)?,
    };
    let fingerprint = Hash::of(&certificate);
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
    let tls = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(certificate)], key)
        .context("The server's certificate cannot be used.")?;
    Ok((Arc::new(tls), fingerprint))
}

/// A client that takes any server's certificate, and what it was shown:
/// for a server on the same computer, or a test.
pub fn client() -> Result<(Agent, Shown)> {
    let shown = Shown::default();
    let any = Any {
        provider: provider(),
        shown: Arc::clone(&shown),
    };
    let tls = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(any))
        .with_no_client_auth();
    let agent = AgentBuilder::new()
        .tls_config(Arc::new(tls))
        .build();
    Ok((agent, shown))
}

/// Makes a certificate and key for the server and keeps them in `dir`,
/// the key readable by its owner alone; their bytes.
fn made(dir: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let made = generate_simple_self_signed(vec!["stepanova".into()])?;
    let key = made.key_pair.serialize_der();
    let certificate = made.cert.der().to_vec();
    kept_as(&dir.join(KEY), &key)?;
    kept_as(&dir.join(CERTIFICATE), &certificate)?;
    Ok((certificate, key))
}

/// Writes `bytes` to `path` whole or not at all, readable by its owner
/// alone.
fn kept_as(path: &Path, bytes: &[u8]) -> Result<()> {
    let written = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&written)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&written, path)?;
    let dir = path
        .parent()
        .unwrap_or(Path::new("."));
    File::open(dir)?.sync_all()?;
    Ok(())
}

/// The cryptography every TLS of the server's uses.
fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}
