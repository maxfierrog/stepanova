//! # Pair Module
//!
//! Which devices the server answers, and how one comes to be answered. A
//! device is paired with a code made by whoever holds the server's folder
//! (`stepanova-server pair`), never over the network: it serves once, and
//! holds ten minutes. The device proves it knows the code, and gets a
//! token with the server's own proof (see the core's pairing module),
//! which it carries in every request after. The server keeps only the
//! token's hash, under the device. Another code replaces the last. Wrong
//! ones do not spend it, or a stranger could keep anyone from pairing:
//! there are too many to try in the time. A server started open answers
//! every device, paired or not.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Result;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::pairing::LENGTH;
use stepanova_core::pairing::LETTERS;
use stepanova_core::pairing::Secret;
use stepanova_core::pairing::proves;
use stepanova_core::wire::Again;
use stepanova_core::wire::Response;

use crate::Service;
use crate::db::Db;
use crate::tls::fingerprint;

/* CONSTANTS */

/// How long a code holds.
pub const HOLDS: Duration = Duration::from_secs(10 * 60);

/* IMPLEMENTATIONS */

/// A fresh code to pair a device with, replacing any made before, for the
/// server keeping its library in `dir`, running or not.
pub fn code(dir: &Path) -> Result<String> {
    let mut db = Db::held(dir)?;
    let code: String = random(LENGTH)?
        .into_iter()
        .map(|byte| LETTERS[usize::from(byte) % LETTERS.len()] as char)
        .collect();
    let secret = Secret::new(&code, fingerprint(dir)?);
    db.offer(secret.raw(), now() + HOLDS.as_secs())?;
    Ok(code)
}

/* Utilities for Service */

impl Service {
    /// Pairs `device`, if `proof` shows it knows the code offered: a token
    /// for it, and the server's own proof. The code is spent.
    pub(crate) fn pair(
        &self,
        db: &mut Db,
        proof: Hash,
        device: DeviceID,
    ) -> Result<Response> {
        let Some(offered) = db.offered(now())? else {
            return Ok(refused(
                "No code holds. Make another on the server.",
            ));
        };
        let secret = Secret::kept(offered);
        if !proves(proof, secret.asks(device)) {
            return Ok(refused("That is not the code."));
        }
        let token: String = random(32)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        db.pair(device, Hash::of(token.as_bytes()))?;
        Ok(Response::Grant {
            proof: secret.grants(device, &token),
            token,
        })
    }

    /// Whether the server answers a device carrying `token`: if it is
    /// open, or the token is one it gave.
    pub(crate) fn allows(&self, token: Option<&str>) -> Result<bool> {
        if self.open {
            return Ok(true);
        }
        let Some(token) = token else {
            return Ok(false);
        };
        self.tables()
            .paired(Hash::of(token.as_bytes()))
    }
}

/// A refusal of a pairing, to be tried again with another code.
fn refused(why: &str) -> Response {
    Response::refused(Again::Never, why)
}

/// Seconds since 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// `count` random bytes.
pub(crate) fn random(count: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; count];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::devices;
    use crate::revoke;

    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;
    use std::sync::Arc;

    use stepanova_core::wire::Request;

    const DEVICE: DeviceID = DeviceID::new([0xab; 16]);
    const FEED: Request = Request::Feed {
        since: 0,
        wait: false,
    };

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Pairs [`DEVICE`] with `service` by `code`, as a stranger does.
    fn paired(service: &Arc<Service>, code: &str) -> Response {
        let proof = Secret::new(code, service.key()).asks(DEVICE);
        let pair = Request::Pair {
            device: DEVICE,
            proof,
        };
        service.serve(pair, false)
    }

    fn again(response: &Response) -> Option<Again> {
        match response {
            Response::Refused { again, .. } => Some(*again),
            _ => None,
        }
    }

    #[test]
    fn a_device_is_answered_once_paired_by_a_code_from_the_servers_folder() {
        let dir = scratch("pair");
        assert!(code(&dir).is_err(), "no library there");
        assert!(!dir.exists(), "and none made");
        let service = Arc::new(Service::open(&dir).unwrap());
        let refused = service.serve(FEED, false);
        assert_eq!(again(&refused), Some(Again::Allowed));
        let none = paired(&service, "AAAAAAAA");
        assert_eq!(again(&none), Some(Again::Never), "no code made");
        let replaced = code(&dir).unwrap();
        let made = code(&dir).unwrap();
        assert_eq!(made.len(), LENGTH);
        let old = paired(&service, &replaced);
        assert_eq!(
            again(&old),
            Some(Again::Never),
            "another replaced it"
        );
        (0..20).for_each(|_| drop(paired(&service, "AAAAAAAA")));
        let Response::Grant { token, proof } = paired(&service, &made) else {
            panic!("a token, however many wrong codes came before");
        };
        let due = Secret::new(&made, service.key()).grants(DEVICE, &token);
        assert!(
            proves(proof, due),
            "the server knows the code too"
        );
        assert!(
            service
                .allows(Some(&token))
                .unwrap()
        );
        assert!(
            !service
                .allows(Some("guess"))
                .unwrap()
        );
        let spent = paired(&service, &made);
        assert_eq!(
            again(&spent),
            Some(Again::Never),
            "a code serves once"
        );
        let late = Secret::new("LATELATE", service.key());
        service
            .tables()
            .offer(late.raw(), now() - 1)
            .unwrap();
        let late = paired(&service, "LATELATE");
        assert_eq!(
            again(&late),
            Some(Again::Never),
            "it holds no longer"
        );
        drop(service);
        let open = Service::open(&dir)
            .unwrap()
            .opened();
        assert!(
            open.allows(None).unwrap(),
            "an open server answers all"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_device_revoked_is_refused_at_once() {
        let dir = scratch("revoke");
        assert!(
            devices(&dir).is_err(),
            "no library, not no devices"
        );
        let service = Arc::new(Service::open(&dir).unwrap());
        let made = code(&dir).unwrap();
        let Response::Grant { token, .. } = paired(&service, &made) else {
            panic!("a token");
        };
        let listed = devices(&dir).unwrap();
        assert_eq!(listed, ["ab".repeat(16)]);
        assert!(revoke(&dir, "ff").is_err(), "none starts so");
        assert_eq!(revoke(&dir, "ABAB").unwrap(), "ab".repeat(16));
        assert!(
            !service
                .allows(Some(&token))
                .unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
