//! # Passcode Module
//!
//! The passcode the tablet asks for when it wakes, if the person set one,
//! and how many times it may be got wrong. What is kept is a secret made
//! of it, slow to make, and the random salt it was made with: neither
//! tells it. It guards the screen, against whoever picks the tablet up;
//! whoever can read the store can read the notes too.

use std::time::Duration;
use std::time::Instant;

use stepanova_core::hash::Hash;
use stepanova_core::pairing::Secret;
use stepanova_core::pairing::proves;

use crate::os::random::bytes;

/* CONSTANTS */

/// How many digits a passcode has.
pub(crate) const LENGTH: usize = 4;
/// How many wrong ones in a row are free.
const FREE: u32 = 5;
/// How long the first wrong one past those has to be waited out; each
/// after it, twice as long as the last.
const WAIT: Duration = Duration::from_secs(30);
/// The longest wait.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/* API STRUCTURES */

/// A passcode as it is kept: the secret made of it, and its salt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Passcode {
    secret: Hash,
    salt: Hash,
}

/// What stands between the person and the notes: the passcode, if there is
/// one, how many wrong ones came in a row, and until when no other is
/// looked at.
#[derive(Default)]
pub(crate) struct Guard {
    pub(crate) code: Option<Passcode>,
    until: Option<Instant>,
    wrong: u32,
}

/* IMPLEMENTATIONS */

impl Passcode {
    /// The passcode `digits`, under a salt of its own.
    pub(crate) fn new(digits: &str) -> Self {
        let salt = Hash::new(bytes());
        Self {
            secret: Secret::new(digits, salt).raw(),
            salt,
        }
    }

    /// Whether it is `digits`.
    pub(crate) fn is(&self, digits: &str) -> bool {
        proves(Secret::new(digits, self.salt).raw(), self.secret)
    }

    /// The passcode `text` holds, as [`Passcode::text`] writes it.
    pub(super) fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(Hash::parse);
        let (salt, secret) = (lines.next()??, lines.next()??);
        Some(Self { secret, salt })
    }

    /// The passcode as text: its salt and its secret, a line each.
    pub(super) fn text(&self) -> String {
        format!("{}\n{}\n", self.salt, self.secret)
    }
}

impl Guard {
    /// Whether `digits` are the passcode, or how long to wait before trying
    /// again, if it is not to be told yet.
    pub(crate) fn check(&mut self, digits: &str) -> Result<bool, Duration> {
        let left = self
            .until
            .map(|until| until.saturating_duration_since(Instant::now()))
            .filter(|left| !left.is_zero());
        if let Some(left) = left {
            return Err(left);
        }
        if self
            .code
            .is_none_or(|code| code.is(digits))
        {
            (self.wrong, self.until) = (0, None);
            return Ok(true);
        }
        self.wrong += 1;
        let Some(over) = self.wrong.checked_sub(FREE) else {
            return Ok(false);
        };
        let wait = WAIT
            .saturating_mul(1 << over.min(16))
            .min(LONGEST);
        self.until = Some(Instant::now() + wait);
        Err(wait)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_passcode_is_kept_as_what_does_not_tell_it() {
        let code = Passcode::new("0417");
        assert!(code.is("0417"));
        assert!(!code.is("0418"));
        let text = code.text();
        let bare = Hash::of(b"0417").to_string();
        assert!(
            text.lines()
                .all(|line| line != bare)
        );
        assert_eq!(Passcode::read(&text), Some(code));
        assert_ne!(Passcode::new("0417"), code, "salted");
        assert_eq!(Passcode::read("junk"), None);
    }

    #[test]
    fn guessing_takes_longer_and_longer() {
        let mut guard = Guard {
            code: Some(Passcode::new("0417")),
            ..Guard::default()
        };
        (1..FREE).for_each(|_| {
            assert_eq!(guard.check("0000"), Ok(false));
        });
        assert_eq!(guard.check("0000"), Err(WAIT));
        assert!(
            guard.check("0417").is_err(),
            "not even the right one"
        );
        guard.until = Some(Instant::now());
        assert_eq!(
            guard.check("0000"),
            Err(2 * WAIT),
            "twice as long"
        );
        guard.until = None;
        assert_eq!(guard.check("0417"), Ok(true));
        assert_eq!(guard.check("0000"), Ok(false), "forgiven");
        assert_eq!(Guard::default().check(""), Ok(true), "none set");
    }
}
