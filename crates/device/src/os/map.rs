//! # Map Module
//!
//! Read-only memory maps of files that never change, such as stored
//! objects. The kernel reads a mapped file's pages as they are touched and
//! may drop them again under memory pressure, so a large PDF never sits
//! whole in memory. A mapped file must not shrink while mapped: reading
//! past its new end would kill the process. Stored objects are never
//! rewritten, and deleting a mapped file leaves the map intact.

use libc::MAP_FAILED;
use libc::MAP_PRIVATE;
use libc::PROT_READ;
use libc::c_void;
use libc::mmap;
use libc::munmap;

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::ptr;
use std::slice;

/* API STRUCTURES */

/// A file's bytes, mapped into memory.
pub(crate) struct Map {
    start: *mut c_void,
    len: usize,
}

/* IMPLEMENTATIONS */

impl Map {
    /// Maps all of `file`, which must never shrink while mapped.
    pub(crate) fn new(file: &File) -> io::Result<Self> {
        let len = usize::try_from(file.metadata()?.len())
            .map_err(|_| io::Error::from(io::ErrorKind::FileTooLarge))?;
        if len == 0 {
            let start = ptr::null_mut();
            return Ok(Self { start, len });
        }
        let fd = file.as_raw_fd();
        let null = ptr::null_mut();
        let start = unsafe { mmap(null, len, PROT_READ, MAP_PRIVATE, fd, 0) };
        if start == MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { start, len })
    }
}

impl AsRef<[u8]> for Map {
    fn as_ref(&self) -> &[u8] {
        match self.len {
            0 => &[],
            len => unsafe { slice::from_raw_parts(self.start.cast(), len) },
        }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        if self.len > 0 {
            unsafe { munmap(self.start, self.len) };
        }
    }
}

// The map is read-only and owned: sharing it between threads is sharing a
// byte slice.
unsafe impl Send for Map {}
unsafe impl Sync for Map {}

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
        let map = Map::new(&File::open(&full).unwrap()).unwrap();
        fs::remove_file(&full).unwrap();
        assert_eq!(map.as_ref(), b"%PDF-1.4 bytes");
        let none = Map::new(&File::open(&empty).unwrap()).unwrap();
        assert!(none.as_ref().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
