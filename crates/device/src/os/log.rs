//! # Log Module
//!
//! Lines for whoever started Stepanova, on its standard error. Writing them
//! never fails loudly: if standard error is gone (a session that started it
//! closed), the line is dropped rather than panicking, so logging can never
//! stop an exit, a restart, or the escape hatch.

use std::fmt;
use std::io;
use std::io::Write;

/* IMPLEMENTATIONS */

/// Writes a line, formatted as [`format`] does, to standard error, if it
/// can.
macro_rules! say {
    ($($line:tt)*) => {
        $crate::os::log::write(format_args!($($line)*))
    };
}

pub(crate) use say;

/// Writes `line` to standard error, after the name of who says it.
pub(crate) fn write(line: fmt::Arguments<'_>) {
    let mut err = io::stderr().lock();
    let _ = writeln!(err, "stepanova: {line}");
}
