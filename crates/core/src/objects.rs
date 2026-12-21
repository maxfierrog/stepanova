//! # Objects Module
//!
//! Content-addressed storage: every object is a read-only file named by the
//! BLAKE3 hash of its bytes, under `objects/<first byte>/<hash>`. Writes are
//! atomic and durable (write a temporary file, sync it, rename it into
//! place, sync the directory), and writing an object twice is harmless.
//! This is the only file I/O in `core`.

use std::fs;
use std::fs::File;
use std::fs::Permissions;
use std::io;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use crate::hash::Hash;

/* CONSTANTS */

const READONLY: u32 = 0o444;
/// How many writes the process has begun: each names its temporary file.
static WRITES: AtomicU64 = AtomicU64::new(0);

/* API STRUCTURES */

/// A directory of objects.
#[derive(Clone, Debug)]
pub struct Objects {
    root: PathBuf,
}

/* IMPLEMENTATIONS */

impl Objects {
    /// The objects under `root`, which is created if missing. Temporary
    /// files that failed or interrupted writes left are removed, so only one
    /// process may write the objects at a time.
    pub fn open(root: &Path) -> io::Result<Self> {
        let tmp = root.join("tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    /// Stores `bytes` durably and returns their name. Bytes already stored
    /// are made durable too, in case the write that stored them was cut
    /// short before it was. Threads may store at once, even the same bytes:
    /// each writes its own temporary file.
    pub fn put(&self, bytes: &[u8]) -> io::Result<Hash> {
        let hash = Hash::of(bytes);
        let path = self.path(&hash);
        let shard = path.parent().unwrap_or(&self.root);
        if path.exists() {
            File::open(shard)?.sync_all()?;
            return Ok(hash);
        }
        if !shard.exists() {
            fs::create_dir_all(shard)?;
            File::open(&self.root)?.sync_all()?;
        }
        let n = WRITES.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .root
            .join("tmp")
            .join(format!("{hash}.{n}"));
        let written = write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &path));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written?;
        File::open(shard)?.sync_all()?;
        Ok(hash)
    }

    /// Object `hash`, opened for reading.
    pub fn file(&self, hash: &Hash) -> io::Result<File> {
        File::open(self.path(hash))
    }

    /// The bytes of object `hash`.
    pub fn read(&self, hash: &Hash) -> io::Result<Vec<u8>> {
        fs::read(self.path(hash))
    }

    /// Every stored object.
    pub fn list(&self) -> io::Result<Vec<Hash>> {
        let shards = fs::read_dir(&self.root)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<Vec<PathBuf>>>()?;
        let names = shards
            .iter()
            .filter(|dir| {
                dir.file_name()
                    .is_some_and(|n| n.len() == 2)
            })
            .map(fs::read_dir)
            .collect::<io::Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        Ok(names
            .iter()
            .filter_map(|name| Hash::parse(name.to_str()?))
            .collect())
    }

    /// Deletes object `hash`.
    pub fn remove(&self, hash: &Hash) -> io::Result<()> {
        fs::remove_file(self.path(hash))
    }

    /// Whether object `hash` is stored.
    pub fn has(&self, hash: &Hash) -> bool {
        self.path(hash).exists()
    }

    /// Where object `hash` is stored.
    pub fn path(&self, hash: &Hash) -> PathBuf {
        let name = hash.to_string();
        self.root
            .join(&name[..2])
            .join(name)
    }
}

/// Writes `bytes` to a new read-only file at `path`, durably.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.set_permissions(Permissions::from_mode(READONLY))?;
    file.sync_all()
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::process;

    #[test]
    fn objects_are_named_by_content_and_written_once() {
        let dir = env::temp_dir().join(format!("objects-{}", process::id()));
        let objects = Objects::open(&dir).unwrap();
        let hash = objects.put(b"hello").unwrap();
        assert_eq!(hash, Hash::of(b"hello"));
        assert_eq!(objects.put(b"hello").unwrap(), hash);
        assert_eq!(objects.read(&hash).unwrap(), b"hello");
        assert!(objects.has(&hash));
        assert!(!objects.has(&Hash::of(b"other")));
        let other = objects.put(b"other").unwrap();
        let mut all = objects.list().unwrap();
        all.sort();
        let mut expected = vec![hash, other];
        expected.sort();
        assert_eq!(all, expected);
        objects.remove(&other).unwrap();
        assert_eq!(objects.list().unwrap(), vec![hash]);
        let mode = fs::metadata(objects.path(&hash))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, READONLY);
        fs::remove_dir_all(dir).unwrap();
    }
}
