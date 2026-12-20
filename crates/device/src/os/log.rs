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

/// Writes `line` and a newline to standard error, if it can.
pub(crate) fn say(line: fmt::Arguments<'_>) {
    let mut err = io::stderr().lock();
    let _ = err.write_fmt(line);
    let _ = err.write_all(b"\n");
}
