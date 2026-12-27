//! # Objects Module
//!
//! Content-addressed storage: every object is a read-only file named by the
//! BLAKE3 hash of its bytes, under `objects/<first byte>/<hash>`. Writes are
//! atomic and durable (write a temporary file, sync it, rename it into place,
//! sync the directory), and writing an object twice is harmless. An object too
//! large to hold in memory is staged instead: streamed into a temporary file,
//! hashed as it is written, in one go or several, and adopted into place later
//! by whoever owns the objects. Beside them, the files the device and the
//! server each keep whole, their identities among them. This is the only file
//! I/O in `core`.

use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::fs::Permissions;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use crate::hash::DeviceID;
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

/// A file staged ([`Objects::stage`]), which goes when this does unless it
/// was adopted.
#[derive(Debug)]
pub struct Staged(PathBuf);

/// A file that is being staged: as much of it as has come, which goes when
/// this does.
#[derive(Debug)]
pub struct Stage {
    hasher: blake3::Hasher,
    staged: Staged,
    file: File,
    held: u64,
    hash: Hash,
}

/* STRUCTURES */

/// Writes go to a file and a hasher both, and are counted.
struct Tee<'a>(&'a mut File, &'a mut blake3::Hasher, &'a mut u64);

/* IMPLEMENTATIONS */

impl Objects {
    /// The objects under `root`, which is created if missing. Temporary
    /// files that failed or interrupted writes left are removed, so only one
    /// process keeps the objects at a time; others write [`beside`] it.
    ///
    /// [`beside`]: Objects::beside
    pub fn open(root: &Path) -> io::Result<Self> {
        let tmp = root.join("tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    /// The objects under `root`, which another process may be keeping
    /// meanwhile: nothing there is made or cleared away.
    pub fn beside(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// Stores `bytes` durably and returns their name. Bytes already stored
    /// are made durable too, in case the write that stored them was cut
    /// short before it was, and count as stored now, for whoever lets go of
    /// what nothing needs to wait for what does; a file there that holds others, damaged since,
    /// is replaced. Threads may store at once, even the same bytes: each
    /// writes its own temporary file.
    pub fn put(&self, bytes: &[u8]) -> io::Result<Hash> {
        let hash = Hash::of(bytes);
        let path = self.path(&hash);
        if fs::read(&path).is_ok_and(|held| held == bytes) {
            File::open(&path)?.set_modified(SystemTime::now())?;
            settled(&path)?;
            return Ok(hash);
        }
        let staged = self.stage(hash, &mut &bytes[..])?;
        self.adopt(&hash, &staged)?;
        Ok(hash)
    }

    /// Streams `from` into a temporary file, durably, hashing it as it
    /// goes, to [`Objects::adopt`] as object `hash`. Refused if its bytes
    /// are not that object. Threads may stage at once, even the same object.
    pub fn stage(
        &self,
        hash: Hash,
        from: &mut impl io::Read,
    ) -> io::Result<Staged> {
        let mut stage = self.begin(hash)?;
        stage.fill(from)?;
        stage.done()
    }

    /// Begins to stage what is to be object `hash`, for its bytes to come in
    /// several goes.
    pub fn begin(&self, hash: Hash) -> io::Result<Stage> {
        let n = WRITES.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .root
            .join("tmp")
            .join(format!("{hash}.{}.{n}", process::id()));
        Ok(Stage {
            hasher: blake3::Hasher::new(),
            file: File::create(&tmp)?,
            staged: Staged(tmp),
            held: 0,
            hash,
        })
    }

    /// Stores the file [`Objects::stage`] staged as `staged` as object
    /// `hash`, durably, moving it into place: that of any file there, which
    /// may be damaged where this one was just hashed.
    pub fn adopt(&self, hash: &Hash, staged: &Staged) -> io::Result<()> {
        let path = self.path(hash);
        let shard = path.parent().unwrap_or(&self.root);
        if !shard.exists() {
            fs::create_dir_all(shard)?;
            settled(shard)?;
        }
        fs::rename(&staged.0, &path)?;
        settled(&path)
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

impl Staged {
    /// Where the file is.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Stage {
    /// Streams the rest of the file, or some of it, from `from`: what came
    /// before that failed is held.
    pub fn fill(&mut self, from: &mut impl io::Read) -> io::Result<()> {
        let Self {
            hasher, file, held, ..
        } = self;
        io::copy(from, &mut Tee(file, hasher, held)).map(drop)
    }

    /// The file, whole and durable. Refused if its bytes are not the object
    /// it was to be.
    pub fn done(self) -> io::Result<Staged> {
        let Self {
            hasher,
            staged,
            file,
            hash,
            ..
        } = self;
        file.set_permissions(Permissions::from_mode(READONLY))?;
        file.sync_all()?;
        let got = Hash::new(*hasher.finalize().as_bytes());
        if got != hash {
            let why = format!("bytes of {got} sent as {hash}");
            return Err(io::Error::new(ErrorKind::InvalidData, why));
        }
        Ok(staged)
    }

    /// The object this is to be.
    pub fn hash(&self) -> Hash {
        self.hash
    }

    /// How many of its bytes have come.
    pub fn held(&self) -> u64 {
        self.held
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Write for Tee<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.0.write(bytes)?;
        self.1.update(&bytes[..n]);
        *self.2 += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// What was `read` of a file or a folder, or done with it, or nothing if
/// there is none: one that is there and cannot be read fails, and is never
/// taken for none.
pub fn present<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    }
}

/// Has the file at `path` hold `bytes`, as [`replace`] does, or be gone if
/// there are none, durably.
pub fn lay(path: &Path, bytes: Option<&[u8]>) -> io::Result<()> {
    if let Some(bytes) = bytes {
        return replace(path, bytes);
    }
    match present(fs::remove_file(path))? {
        Some(()) => settled(path),
        None => Ok(()),
    }
}

/// Replaces the file at `path` with `bytes`, whole or not at all, durably,
/// for its owner alone.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    settled(path)
}

/// Makes durable that the file or the folder at `path` was put there, or
/// removed.
pub fn settled(path: &Path) -> io::Result<()> {
    let dir = path
        .parent()
        .unwrap_or(Path::new("."));
    File::open(dir)?.sync_all()
}

/// The identity kept at `path`, made at random the first time. It is made
/// only when none was ever written: one that cannot be read fails, rather
/// than have whoever knows it by that name take it for another.
pub fn identity(path: &Path) -> io::Result<DeviceID> {
    let raw = match present(fs::read(path))? {
        Some(raw) => raw
            .try_into()
            .map_err(|_| ErrorKind::InvalidData)?,
        None => {
            let raw = random()?;
            replace(path, &raw)?;
            raw
        },
    };
    Ok(DeviceID::new(raw))
}

/// `N` bytes from the kernel's random source.
pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn an_identity_is_never_made_anew_for_a_read_that_fails() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("id");
        let first = identity(&path).unwrap();
        assert_eq!(identity(&path).unwrap(), first, "kept");
        let own = fs::metadata(&path)
            .unwrap()
            .permissions();
        assert_eq!(own.mode() & 0o777, 0o600, "its owner's alone");
        let mode = |m| fs::set_permissions(&path, Permissions::from_mode(m));
        mode(0o000).unwrap();
        let unread = identity(&path);
        mode(0o600).unwrap();
        assert!(unread.is_err(), "not made anew");
        assert_eq!(identity(&path).unwrap(), first, "still the same");
    }

    #[test]
    fn a_file_is_laid_and_taken_away_and_none_is_no_failure() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("list");
        let read = || present(fs::read(&path));
        assert_eq!(read().unwrap(), None);
        lay(&path, Some(b"one")).unwrap();
        assert_eq!(read().unwrap(), Some(b"one".to_vec()));
        lay(&path, None).unwrap();
        assert_eq!(read().unwrap(), None);
        lay(&path, None).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(read().is_err(), "it is there, and does not read");
        assert!(lay(&path, None).is_err(), "nor is it gone");
    }

    #[test]
    fn a_write_that_fails_leaves_nothing_behind() {
        let root = tempdir().unwrap();
        let objects = Objects::open(root.path()).unwrap();
        let shard = objects.path(&Hash::of(b"a"));
        fs::write(shard.parent().unwrap(), b"in the way").unwrap();
        assert!(objects.put(b"a").is_err());
        let left = fs::read_dir(root.path().join("tmp")).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn a_staged_object_is_adopted_only_if_it_is_what_it_claims() {
        let root = tempdir().unwrap();
        let objects = Objects::open(root.path()).unwrap();
        let bytes = b"a large file, in a small test";
        let hash = Hash::of(bytes);
        let wrong = objects.stage(Hash::of(b"else"), &mut &bytes[..]);
        assert!(wrong.is_err(), "refused");
        let left = fs::read_dir(root.path().join("tmp"))
            .unwrap()
            .count();
        assert_eq!(left, 0, "and removed");
        let staged = objects
            .stage(hash, &mut &bytes[..])
            .unwrap();
        assert!(!objects.has(&hash), "staged, not stored");
        objects
            .adopt(&hash, &staged)
            .unwrap();
        assert_eq!(objects.read(&hash).unwrap(), bytes);
        let again = objects
            .stage(hash, &mut &bytes[..])
            .unwrap();
        objects
            .adopt(&hash, &again)
            .unwrap();
        assert!(
            !again.path().exists(),
            "a second copy takes its place"
        );
    }

    #[test]
    fn a_damaged_object_is_mended_by_its_own_bytes() {
        let dir = tempdir().unwrap();
        let objects = Objects::open(dir.path()).unwrap();
        let bytes = b"a picture";
        let hash = objects.put(bytes).unwrap();
        let damage = |left: &[u8]| {
            fs::remove_file(objects.path(&hash)).unwrap();
            fs::write(objects.path(&hash), left).unwrap();
        };
        damage(b"");
        objects.put(bytes).unwrap();
        assert_eq!(
            objects.read(&hash).unwrap(),
            bytes,
            "written again"
        );
        damage(b"a pixture");
        let staged = objects
            .stage(hash, &mut &bytes[..])
            .unwrap();
        objects
            .adopt(&hash, &staged)
            .unwrap();
        assert_eq!(objects.read(&hash).unwrap(), bytes, "adopted");
    }

    #[test]
    fn objects_are_named_by_content_and_written_once() {
        let dir = tempdir().unwrap();
        let objects = Objects::open(dir.path()).unwrap();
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
    }
}
