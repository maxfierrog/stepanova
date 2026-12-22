//! # Map Module
//!
//! Read-only memory maps of files that never change, such as stored
//! objects. The kernel reads a mapped file's pages as they are touched and
//! may drop them again under memory pressure, so a large PDF never sits
//! whole in memory. A mapped file must not shrink while mapped: reading
//! past its new end would kill the process. Stored objects are never
//! rewritten, and deleting a mapped file leaves the map intact.

use memmap2::Mmap;

use std::fs::File;
use std::io;

/* IMPLEMENTATIONS */

/// Maps all of `file`, which must never shrink while mapped.
pub(crate) fn map(file: &File) -> io::Result<Mmap> {
    unsafe { Mmap::map(file) }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::fs;
    use std::process;

    #[test]
    fn maps_read_what_the_file_holds() {
        let dir = env::temp_dir().join(format!("map-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (full, empty) = (dir.join("full"), dir.join("empty"));
        fs::write(&full, b"%PDF-1.4 bytes").unwrap();
        fs::write(&empty, b"").unwrap();
        let held = map(&File::open(&full).unwrap()).unwrap();
        fs::remove_file(&full).unwrap();
        assert_eq!(held.as_ref(), b"%PDF-1.4 bytes");
        let none = map(&File::open(&empty).unwrap()).unwrap();
        assert!(none.as_ref().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
