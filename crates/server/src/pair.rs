//! # Pair Module
//!
//! Which devices the server answers, and how one comes to be answered. A
//! device is paired with a code the server gives only to its own computer
//! (`stepanova-server pair`): six letters, good for ten minutes and five
//! tries, after which it is spent. A device that sends it gets a token,
//! which it carries in every request after; the server keeps only the
//! token's hash, under the device. Another code replaces the last. A server
//! started open answers every device, paired or not.

use std::fs::File;
use std::io::Read;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::wire::Again;
use stepanova_core::wire::Response;

use crate::Service;
use crate::db::Db;

/* CONSTANTS */

/// How long a code holds.
const HOLDS: Duration = Duration::from_secs(10 * 60);
/// How many wrong codes spend the one given.
const WRONG: u32 = 5;
/// What a code is made of: letters that cannot be misread, which the
/// device's keyboard types without its digits.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ";
/// How long a code is.
const LENGTH: usize = 6;

/* API STRUCTURES */

/// A code given to pair a device with: when it stops holding, and how many
/// wrong codes were sent against it.
pub(crate) struct Code {
    until: Instant,
    code: String,
    wrong: u32,
}

/* Utilities for Service */

impl Service {
    /// A fresh code to pair a device with, replacing any given before.
    pub(crate) fn code(&self) -> Result<Response> {
        let code: String = random(LENGTH)?
            .into_iter()
            .map(|byte| LETTERS[usize::from(byte) % LETTERS.len()] as char)
            .collect();
        *self.pairing() = Some(Code {
            until: Instant::now() + HOLDS,
            code: code.clone(),
            wrong: 0,
        });
        let holds = HOLDS.as_secs();
        Ok(Response::Code { code, holds })
    }

    /// Pairs `device` by `code`, as the person typed it: a token for it,
    /// if the code is the one given and still holds, which spends it.
    pub(crate) fn pair(
        &self,
        db: &mut Db,
        code: &str,
        device: DeviceID,
    ) -> Result<Response> {
        let typed: String = code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        let mut pairing = self.pairing();
        let Some(given) = pairing.as_mut() else {
            return Ok(refused("No code was given."));
        };
        if Instant::now() > given.until {
            *pairing = None;
            return Ok(refused("The code has expired."));
        }
        if typed != given.code {
            given.wrong += 1;
            if given.wrong >= WRONG {
                *pairing = None;
            }
            return Ok(refused("That is not the code."));
        }
        *pairing = None;
        let token: String = random(32)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        db.pair(device, Hash::of(token.as_bytes()))?;
        Ok(Response::Grant(token))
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
    use std::process;
    use std::sync::Arc;

    use stepanova_core::wire::Request;

    #[test]
    fn a_device_revoked_is_refused_at_once() {
        let dir = env::temp_dir().join(format!("revoke-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let service = Arc::new(Service::open(&dir).unwrap());
        let near = service.caller(None, true);
        let Response::Code { code, .. } =
            service.serve(Request::Pairing, &near)
        else {
            panic!("a code");
        };
        let device = DeviceID::new([0xab; 16]);
        let pair = Request::Pair { code, device };
        let Response::Grant(token) = service.serve(pair, &near) else {
            panic!("a token");
        };
        let listed = devices(&dir).unwrap();
        assert_eq!(listed, ["ab".repeat(16)]);
        assert!(revoke(&dir, "ff").is_err(), "none starts so");
        assert_eq!(revoke(&dir, "ABAB").unwrap(), "ab".repeat(16));
        let feed = Request::Feed {
            since: 0,
            wait: false,
        };
        let paired = service.caller(Some(&token), false);
        let refused = service.serve(feed, &paired);
        assert!(
            matches!(
                refused,
                Response::Refused {
                    again: Again::Allowed,
                    ..
                }
            ),
            "{refused:?}"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_device_is_answered_once_paired_by_a_code_from_the_server() {
        let dir = env::temp_dir().join(format!("pair-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let service = Arc::new(Service::open(&dir).unwrap());
        let device = DeviceID::new([4; 16]);
        let [far, near] =
            [false, true].map(|local| service.caller(None, local));
        let feed = || Request::Feed {
            since: 0,
            wait: false,
        };
        let again = |response: &Response| match response {
            Response::Refused { again, .. } => Some(*again),
            _ => None,
        };
        let given = service.serve(Request::Pairing, &far);
        assert_eq!(
            again(&given),
            Some(Again::Never),
            "only on its computer"
        );
        assert_eq!(
            again(&service.serve(feed(), &far)),
            Some(Again::Allowed)
        );
        let pair = |code: &str| Request::Pair {
            code: code.into(),
            device,
        };
        let refused = service.serve(pair("AAAAAA"), &far);
        assert_eq!(
            again(&refused),
            Some(Again::Never),
            "no code given"
        );
        let Response::Code { code, holds } =
            service.serve(Request::Pairing, &near)
        else {
            panic!("a code");
        };
        assert_eq!((code.len(), holds), (6, 600));
        (0..WRONG).for_each(|_| drop(service.serve(pair("WRONG1"), &far)));
        let spent = service.serve(pair(&code), &far);
        assert_eq!(
            again(&spent),
            Some(Again::Never),
            "five wrong spend it"
        );
        let Response::Code { code, .. } =
            service.serve(Request::Pairing, &near)
        else {
            panic!("another code");
        };
        let typed = format!("{} {}", &code[..3], code[3..].to_lowercase());
        let Response::Grant(token) = service.serve(pair(&typed), &far) else {
            panic!("a token for the code as typed");
        };
        let paired = service.caller(Some(&token), false);
        let answered = service.serve(feed(), &paired);
        assert!(
            matches!(answered, Response::Feed { .. }),
            "{answered:?}"
        );
        let reused = service.serve(pair(&code), &far);
        assert_eq!(
            again(&reused),
            Some(Again::Never),
            "a code serves once"
        );
        let stranger = service.caller(Some("guess"), false);
        assert_eq!(
            again(&service.serve(feed(), &stranger)),
            Some(Again::Allowed)
        );
        drop(service);
        let open = Arc::new(
            Service::open(&dir)
                .unwrap()
                .opened(),
        );
        let answered = open.serve(feed(), &open.caller(None, false));
        assert!(
            matches!(answered, Response::Feed { .. }),
            "open to all"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
