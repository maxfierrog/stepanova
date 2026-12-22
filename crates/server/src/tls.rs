//! # TLS Module
//!
//! The server speaks only TLS. Its certificate is self-signed, made the
//! first time it opens its directory and kept there (`tls.der`, and its key
//! in `tls.key`, readable by its owner alone), and no authority signs it:
//! a device trusts it by pinning it when paired, once the server proved it
//! knows the code (see the core's pairing module). Its fingerprint is that
//! of the certificate's bytes.

use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use rcgen::generate_simple_self_signed;
use rustls::ServerConfig;
use rustls::crypto::ring;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::PrivatePkcs8KeyDer;
use stepanova_core::hash::Hash;

/* CONSTANTS */

/// The file holding the server's certificate.
const CERTIFICATE: &str = "tls.der";
/// The file holding its private key.
const KEY: &str = "tls.key";

/* IMPLEMENTATIONS */

/// The server's TLS, from the certificate and key kept in `dir`, made the
/// first time; and the certificate's fingerprint. They are made only when
/// no certificate was ever written, which no device can have pinned; one
/// that cannot be read fails, rather than unpair every device.
pub(crate) fn kept(dir: &Path) -> Result<(Arc<ServerConfig>, Hash)> {
    let path = dir.join(CERTIFICATE);
    let (certificate, key) = match fs::read(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => made(dir)?,
        Err(e) => bail!("{} cannot be read: {e}", path.display()),
        Ok(certificate) => {
            let path = dir.join(KEY);
            let key = fs::read(&path).with_context(|| {
                format!("{} cannot be read", path.display())
            })?;
            (certificate, key)
        },
    };
    let fingerprint = Hash::of(&certificate);
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
    let tls =
        ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(certificate)], key)
            .context("The server's certificate cannot be used.")?;
    Ok((Arc::new(tls), fingerprint))
}

/// The fingerprint of the certificate kept in `dir`, once the server made
/// one there.
pub(crate) fn fingerprint(dir: &Path) -> Result<Hash> {
    let path = dir.join(CERTIFICATE);
    let certificate = fs::read(&path)
        .with_context(|| format!("{} cannot be read", path.display()))?;
    Ok(Hash::of(&certificate))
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

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::process;

    #[test]
    fn the_certificate_is_made_once_and_never_anew_for_a_read_that_fails() {
        let dir = env::temp_dir().join(format!("tls-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (_, first) = kept(&dir).unwrap();
        assert_eq!(kept(&dir).unwrap().1, first, "kept");
        let path = dir.join(CERTIFICATE);
        let mode = |m| fs::set_permissions(&path, Permissions::from_mode(m));
        mode(0o000).unwrap();
        let unread = kept(&dir);
        mode(0o600).unwrap();
        assert!(unread.is_err(), "not made anew");
        assert_eq!(kept(&dir).unwrap().1, first, "still the same");
        fs::remove_file(&path).unwrap();
        assert_ne!(
            kept(&dir).unwrap().1,
            first,
            "made anew when missing"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
