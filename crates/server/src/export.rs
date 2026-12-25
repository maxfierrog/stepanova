//! # Export Module
//!
//! Documents taken out of the library, for other programs to open, by a
//! command on the server's own computer: into the folder it is run in, or
//! another, or through a pipe, as from a container. A document leaves as one
//! file or as a folder of its own, by what it leaves as; several leave in one
//! folder, and through a pipe a folder leaves as a tar. Nothing there is
//! written over, unless it is one file, named to be.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fmt;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Cursor;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::iter;
use std::mem;
use std::path::Path;
use std::path::PathBuf;
use std::process;

use anyhow::Context;
use anyhow::Error;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use anyhow::ensure;
use clap::ValueEnum;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Root;
use tar::Builder;
use tar::Header;

use crate::catalog::Catalog;
use crate::catalog::Found;
use crate::catalog::Held;
use crate::copier::Drawn;
use crate::copier::Order;
use crate::copier::applets;
use crate::parcel::Parcel;
use crate::shelf::before;
use crate::work::flat;
use crate::work::free;
use crate::work::several;
use crate::work::some;

/* CONSTANTS */

/// What is given in place of a file's name for it to go through the pipe.
const PIPE: &str = "-";
/// What a folder of several documents is called, if nothing says.
const FOLDER: &str = "Stepanova";
/// Why nothing is exported, if nothing there may leave so.
const NOTHING: &str = "There is nothing to export so.";
/// The most bytes of a title in the name of a file.
const LONG: usize = 120;
/// What parts the names of folders, on one system or another.
const APART: [char; 3] = ['/', '\\', ':'];

/* TYPE ALIASES */

/// Where documents leaving together are, each to the others.
type Beside = BTreeMap<DocID, String>;
/// The files of a folder, each with its name, as they are made.
type Files = Box<dyn Iterator<Item = Result<(String, Data)>>>;

/* ENUMERATIONS */

/// What a document can leave as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Target {
    /// Any document, for another Stepanova to go on with.
    Stepanova,
    /// A PDF or an EPUB as its file came, with nothing written on it.
    Original,
    /// Any document, as it looks.
    Pdf,
    /// Any document, as a picture of each page.
    Png,
    /// Any document, in words: Markdown, with pictures of what is written by
    /// hand.
    Md,
}

/// What a document leaves as.
enum Shape {
    /// A folder of files.
    Folder(Files),
    /// A file whose name ends so.
    File(&'static str, Data),
}

/// Where what is exported goes.
enum Place<'a> {
    /// Through the pipe, with others, as a tar.
    Tar(Box<Builder<&'a mut dyn Write>>),
    /// Through the pipe, alone: a folder as a tar.
    Pipe(&'a mut dyn Write),
    /// Into this folder.
    Folder(PathBuf),
    /// To this file, in place of what is there.
    File(PathBuf),
}

/* API STRUCTURES */

/// What to export, as what, and where to.
#[derive(Debug)]
pub struct Wanted {
    /// Where to: the folder it is run in, if this does not say.
    pub out: Option<PathBuf>,
    /// What it leaves as.
    pub target: Target,
    /// The document, as [`list`](crate::catalog::list) finds it.
    pub words: String,
    /// Whether what it links to goes along in the same file.
    pub linked: bool,
    /// Whether those kept out of the library are meant too.
    pub hidden: bool,
    /// Whether every document the words mean is, or all there are.
    pub all: bool,
}

/// What an export came to, a line for each thing.
#[derive(Debug, Default)]
pub struct Told {
    /// What was not exported, and why.
    pub missed: Vec<String>,
    /// What was.
    pub done: Vec<String>,
}

/* STRUCTURES */

/// What the page or the file of a document is called that could not be made.
#[derive(Debug)]
struct Unmade(String);

/// A document as it leaves.
struct Leaf {
    /// What is said of it after its name.
    about: String,
    /// How many others are in it.
    along: usize,
    /// What could not go along, in words.
    less: Option<String>,
    shape: Shape,
}

/// What a file holds, and how many bytes that is.
struct Data {
    from: Box<dyn Read>,
    len: u64,
}

/// Where files go, and the names that are taken there.
struct Outlet<'a> {
    taken: HashSet<String>,
    place: Place<'a>,
}

/* IMPLEMENTATIONS */

impl Wanted {
    /// Whether it goes through the pipe.
    pub fn piped(&self) -> bool {
        self.out.as_deref() == Some(Path::new(PIPE))
    }

    /// Takes what it asks for out of the library kept in `dir`, through `pipe`
    /// if that is where it goes.
    pub fn export(&self, dir: &Path, pipe: &mut dyn Write) -> Result<Told> {
        ensure!(
            !self.linked || self.target == Target::Stepanova,
            "Only --to stepanova takes along what is linked."
        );
        let catalog = Catalog::of(dir)?;
        let found = self.among(&catalog)?;
        let beside = match self.all {
            true => beside(&found.held),
            false => Beside::new(),
        };
        let parts = found.parts.iter().map(|part| {
            let leaf = Parcel::part(&catalog, part).map(Leaf::from);
            (part.name.clone(), leaf)
        });
        let mut made = found
            .held
            .iter()
            .map(|held| (held.title(), self.made((&catalog, &beside), held)))
            .chain(parts);
        if self.all {
            return self.outlet(pipe)?.fill(made);
        }
        let (title, leaf) = made.next().context(NOTHING)?;
        let leaf = leaf?;
        let mut outlet = self.outlet(pipe)?;
        let about = leaf.about.clone();
        let less = leaf
            .less
            .as_ref()
            .map(|less| format!(" {less}"))
            .unwrap_or_default();
        let name = outlet.put(&title, leaf)?;
        outlet.end()?;
        Ok(Told {
            done: vec![format!("{name}{about}{less}")],
            missed: Vec::new(),
        })
    }

    /// What `held` of `catalog` leaves as, `beside` the others.
    fn made(
        &self,
        (catalog, beside): (&Catalog, &Beside),
        held: &Held,
    ) -> Result<Leaf> {
        match self.target {
            Target::Stepanova => {
                let along = |held: &Held| {
                    self.linked && (self.hidden || held.card.told())
                };
                Ok(Parcel::of(catalog, held, &along)?.into())
            },
            Target::Original => original(catalog, held),
            Target::Pdf => printed(catalog, held),
            Target::Png => pictured(catalog, held),
            Target::Md => worded((catalog, beside), held),
        }
    }

    /// What of `catalog` it asks for: one thing, or, if it is all that its
    /// words mean, the documents that may leave as it says.
    fn among<'a>(&self, catalog: &'a Catalog) -> Result<Found<'a>> {
        let mut found = catalog.find(&self.words, self.hidden);
        let words = &self.words;
        ensure!(found.count() > 0, "Nothing matches {words:?}.");
        if self.all {
            found.parts.clear();
            found
                .held
                .retain(|held| self.target.takes(catalog, held));
            ensure!(!found.held.is_empty(), NOTHING);
            return Ok(found);
        }
        if self.target != Target::Stepanova && !found.held.is_empty() {
            found.parts.clear();
        }
        match (found.count(), &found.parts[..]) {
            (1, [part]) if self.target != Target::Stepanova => {
                bail!("{:?} leaves only with --to stepanova.", part.name)
            },
            (1, _) => Ok(found),
            (count, _) => bail!(
                "{count} match {words:?}:\n{}",
                catalog.lines(&found).join("\n")
            ),
        }
    }

    /// Where it goes: a folder of several that is named must be empty, and one
    /// that is not gets a name that is free.
    fn outlet<'a>(&self, pipe: &'a mut dyn Write) -> Result<Outlet<'a>> {
        let place = match (&self.out, self.all) {
            _ if self.piped() && self.all => {
                Place::Tar(Box::new(Builder::new(pipe)))
            },
            _ if self.piped() => Place::Pipe(pipe),
            (Some(path), true) => Place::Folder(emptied(path)?),
            (None, true) => {
                Place::Folder(emptied(Path::new(&free(FOLDER, "", |name| {
                    !Path::new(name).exists()
                })))?)
            },
            (Some(path), false) if path.is_dir() => Place::Folder(path.clone()),
            (Some(path), false) => Place::File(path.clone()),
            (None, false) => Place::Folder(PathBuf::new()),
        };
        Ok(Outlet {
            taken: HashSet::new(),
            place,
        })
    }
}

impl Target {
    /// Whether `held` of `catalog` may leave as it.
    fn takes(self, catalog: &Catalog, held: &Held) -> bool {
        match self {
            Target::Original => catalog
                .root(held)
                .is_none_or(|root| matches!(root, Root::Epub | Root::Pdf)),
            Target::Stepanova | Target::Pdf | Target::Png | Target::Md => true,
        }
    }
}

impl Display for Unmade {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{} cannot be drawn", self.0)
    }
}

impl From<Parcel> for Leaf {
    fn from(parcel: Parcel) -> Self {
        let less = parcel.less();
        let data = Data {
            len: parcel.len,
            from: Box::new(parcel.from),
        };
        Self {
            about: format!(": {}.", parcel.titles.join(", ")),
            along: parcel.titles.len() - 1,
            shape: Shape::File("stepanova", data),
            less,
        }
    }
}

impl From<Vec<u8>> for Data {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            len: bytes.len() as u64,
            from: Box::new(Cursor::new(bytes)),
        }
    }
}

impl Data {
    /// All of `file`.
    fn of(file: File) -> io::Result<Self> {
        Ok(Self {
            len: file.metadata()?.len(),
            from: Box::new(file),
        })
    }
}

impl Outlet<'_> {
    /// Puts there all that is `made`, each of a document, and ends it. What
    /// could not be made is told of, and left out.
    fn fill(
        mut self,
        made: impl Iterator<Item = (String, Result<Leaf>)>,
    ) -> Result<Told> {
        let (mut missed, mut done) = (Vec::new(), Vec::new());
        let mut count = 0;
        for (title, leaf) in made {
            match leaf {
                Err(why) => {
                    named((&title, ""), &mut self.taken, |_| false);
                    missed.push(format!("{title}: {why:#}"));
                },
                Ok(leaf) => {
                    let said = [
                        (leaf.along > 0).then(|| leaf.about.clone()),
                        leaf.less
                            .as_ref()
                            .map(|less| format!(": {less}")),
                    ];
                    let said = said
                        .into_iter()
                        .flatten()
                        .map(|said| format!("{title}{said}"));
                    let said: Vec<String> = said.collect();
                    match self.put(&title, leaf) {
                        Err(why) if why.is::<Unmade>() => {
                            missed.push(format!("{title}: {why:#}"));
                            continue;
                        },
                        put => drop(put?),
                    }
                    done.extend(said);
                    count += 1;
                },
            }
        }
        let named = self.end()?;
        let count = some(count, "document", "documents");
        done.push(format!("{named}, {count}"));
        Ok(Told { missed, done })
    }

    /// Puts `leaf`, of a document titled `title`, there. Returns where.
    fn put(&mut self, title: &str, leaf: Leaf) -> Result<String> {
        let end = match &leaf.shape {
            Shape::File(end, _) => format!(".{end}"),
            Shape::Folder(_) => String::new(),
        };
        let name = match &self.place {
            Place::Pipe(_) | Place::File(_) => {
                format!("{}{end}", called(title))
            },
            Place::Folder(folder) => {
                let there = |name: &str| folder.join(name).exists();
                named((title, &end), &mut self.taken, there)
            },
            Place::Tar(..) => named((title, &end), &mut self.taken, |_| false),
        };
        match leaf.shape {
            Shape::Folder(files) => self.folder(name, files),
            Shape::File(_, data) => self.file(name, data),
        }
    }

    /// Puts all of `files` there, in a folder called `name`. Returns where.
    fn folder(&mut self, name: String, files: Files) -> Result<String> {
        let path = match &mut self.place {
            Place::Folder(folder) => folder.join(&name),
            Place::File(path) => path.clone(),
            Place::Pipe(pipe) => {
                let mut tar = Builder::new(pipe);
                packed(&mut tar, Path::new(&name), files)?;
                tar.finish()?;
                return Ok(name);
            },
            Place::Tar(tar) => {
                packed(tar, &Path::new(FOLDER).join(&name), files)?;
                return Ok(name);
            },
        };
        filled(&path, files)?;
        Ok(path.display().to_string())
    }

    /// Puts `data` there, in a file called `name`. Returns where.
    fn file(&mut self, name: String, mut data: Data) -> Result<String> {
        match &mut self.place {
            Place::Pipe(pipe) => {
                io::copy(&mut data.from, pipe)?;
            },
            Place::File(path) => {
                written(path, data)?;
                return Ok(path.display().to_string());
            },
            Place::Folder(folder) => {
                let path = folder.join(name);
                written(&path, data)?;
                return Ok(path.display().to_string());
            },
            Place::Tar(tar) => {
                append(tar, &Path::new(FOLDER).join(&name), data)?;
            },
        }
        Ok(name)
    }

    /// Ends what goes through the pipe. Returns where all of it is.
    fn end(self) -> Result<String> {
        match self.place {
            Place::Tar(mut tar) => {
                tar.finish()?;
                tar.into_inner()?.flush()?;
                Ok(FOLDER.into())
            },
            Place::Pipe(pipe) => {
                pipe.flush()?;
                Ok(String::new())
            },
            Place::Folder(path) | Place::File(path) => {
                Ok(path.display().to_string())
            },
        }
    }
}

/// The file `held` of `catalog` came as.
fn original(catalog: &Catalog, held: &Held) -> Result<Leaf> {
    let doc = catalog.opened(held)?;
    let (end, media) = match doc.body(GlyphID::ROOT) {
        Some(Body::Epub(epub)) => ("epub", epub.media),
        Some(Body::Pdf(pdf)) => ("pdf", pdf.media),
        _ => bail!(
            "{:?} has no original: it was written here.",
            held.title()
        ),
    };
    let file = catalog
        .file(&media)
        .context("The server lacks its file")?;
    Ok(Leaf {
        shape: Shape::File(end, Data::of(file)?),
        about: String::new(),
        less: None,
        along: 0,
    })
}

/// The file `held` of `catalog` is drawn as, page by page: a PDF nobody wrote
/// on as it came.
fn printed(catalog: &Catalog, held: &Held) -> Result<Leaf> {
    let doc = catalog.opened(held)?;
    let bare = doc.kids(GlyphID::ROOT).is_empty();
    if bare && matches!(doc.body(GlyphID::ROOT), Some(Body::Pdf(_))) {
        return original(catalog, held);
    }
    drawn((catalog, held), (doc, None), |drawn| {
        let pages = some(drawn.pages, "page", "pages");
        let data = Data {
            len: drawn.len,
            from: Box::new(drawn),
        };
        Ok((Some(pages), Shape::File("pdf", data)))
    })
}

/// A picture of each page of `held` of `catalog`.
fn pictured(catalog: &Catalog, held: &Held) -> Result<Leaf> {
    let doc = catalog.opened(held)?;
    drawn((catalog, held), (doc, None), |mut drawn| {
        let pages = some(drawn.pages, "page", "pages");
        let wide = drawn.pages.to_string().len();
        let files = (0..drawn.pages).map(move |n| {
            let page = n + 1;
            let picture = drawn
                .picture(n)
                .context(Unmade(format!("Page {page}")))?;
            Ok((format!("Page {page:0wide$}.png"), picture.into()))
        });
        Ok((Some(pages), Shape::Folder(Box::new(files))))
    })
}

/// `held` of `catalog` in words, with the pictures and the drawings they name.
fn worded((catalog, beside): (&Catalog, &Beside), held: &Held) -> Result<Leaf> {
    let doc = catalog.opened(held)?;
    let beside = Some(beside.clone());
    drawn((catalog, held), (doc, beside), |mut drawn| {
        let mut text = Vec::new();
        drawn.read_to_end(&mut text)?;
        let names = mem::take(&mut drawn.names);
        let of = (!names.is_empty())
            .then(|| some(names.len(), "picture", "pictures"));
        let first = format!("{}.md", called(&held.title()));
        let pictures = names
            .into_iter()
            .enumerate()
            .map(move |(n, name)| {
                let picture = drawn
                    .picture(n)
                    .with_context(|| Unmade(name.clone()))?;
                Ok((name, picture.into()))
            });
        let files = iter::once(Ok((first, text.into()))).chain(pictures);
        Ok((of, Shape::Folder(Box::new(files))))
    })
}

/// `held` of `catalog`, open as `doc`, in the shape that `shaped` gives it
/// once it is drawn, saying what that is of, if of anything. In words, it
/// knows where those `beside` it are. After its name goes what it is of, of
/// when that is, and that its interactive bubbles are of now.
fn drawn(
    (catalog, held): (&Catalog, &Held),
    (doc, beside): (Doc, Option<Beside>),
    shaped: impl FnOnce(Drawn) -> Result<(Option<String>, Shape)>,
) -> Result<Leaf> {
    let bubbles = several(
        applets(&doc).len(),
        "bubble shows your library as it is now",
        "bubbles show your library as it is now",
    );
    let drawn = Drawn::of(&Order::of(catalog, held, (doc, beside)))?;
    let (of, shape) = shaped(drawn)?;
    let when = catalog
        .when(held)
        .map(|when| format!("as of {when}"));
    let about = of
        .into_iter()
        .chain(when)
        .map(|said| format!(", {said}"))
        .chain([".".into()])
        .chain(bubbles.map(|now| format!(" {now}")))
        .collect();
    Ok(Leaf {
        less: None,
        along: 0,
        about,
        shape,
    })
}

/// What a file holding a document titled `title` is called, on any system: on
/// one line, with nothing that parts folders, seen by whoever lists it, and
/// not too long.
fn called(title: &str) -> String {
    let title = flat(&title.replace(APART, " "));
    let title = title.trim_start_matches(['.', ' ']);
    let title = &title[..before(title, LONG)];
    match title.trim_end_matches(['.', ' ']) {
        "" => "Untitled".into(),
        title => title.to_owned(),
    }
}

/// Where each of `found`, in words, is to each other, all being in one folder.
fn beside(found: &[&Held]) -> Beside {
    let mut taken = HashSet::new();
    found
        .iter()
        .map(|held| {
            let title = held.title();
            let folder = named((&title, ""), &mut taken, |_| false);
            (
                held.id,
                format!("../{folder}/{}.md", called(&title)),
            )
        })
        .collect()
}

/// What a document titled `title` is called, with `end` after that, where the
/// names in `taken` are, however large their letters, and those that are
/// `there`: one of those taken, now.
fn named(
    (title, end): (&str, &str),
    taken: &mut HashSet<String>,
    there: impl Fn(&str) -> bool,
) -> String {
    let name = free(&called(title), end, |name| {
        !taken.contains(&name.to_lowercase()) && !there(name)
    });
    taken.insert(name.to_lowercase());
    name
}

/// The folder `path`, made if it is not there; an error if it holds something.
fn emptied(path: &Path) -> Result<PathBuf> {
    if path.is_file()
        || path.is_dir()
            && fs::read_dir(path)?
                .next()
                .is_some()
    {
        bail!("{} holds something already.", path.display());
    }
    fs::create_dir_all(path).map_err(|e| unwritten(path, e))?;
    Ok(path.to_owned())
}

/// Writes `data` to `path`, all of it or nothing, in place of any file there.
fn written(path: &Path, mut data: Data) -> Result<()> {
    let name = path
        .file_name()
        .context("That is no name for a file.")?;
    let part = path.with_file_name(format!(".{}.part", name.display()));
    let done = File::create(&part)
        .and_then(|mut file| io::copy(&mut data.from, &mut file))
        .and_then(|_| fs::rename(&part, path));
    done.map_err(|e| {
        let _ = fs::remove_file(&part);
        unwritten(path, e)
    })
}

/// Writes `files` to a new folder `path`, all of them or nothing.
fn filled(path: &Path, mut files: Files) -> Result<()> {
    let name = path
        .file_name()
        .context("That is no name for a folder.")?;
    let part = format!(".{}.{}.part", name.display(), process::id());
    let part = path.with_file_name(part);
    fs::create_dir(&part).map_err(|e| unwritten(path, e))?;
    let done = files
        .try_for_each(|file| {
            let (name, data) = file?;
            written(&part.join(name), data)
        })
        .and_then(|()| fs::rename(&part, path).map_err(|e| unwritten(path, e)));
    done.inspect_err(|_| drop(fs::remove_dir_all(&part)))
}

/// Adds `files` to `tar`, in the folder at `path` in it.
fn packed(
    tar: &mut Builder<impl Write>,
    path: &Path,
    mut files: Files,
) -> Result<()> {
    files.try_for_each(|file| {
        let (name, data) = file?;
        append(tar, &path.join(name), data)
    })
}

/// Adds a file of `data` to `tar`, at `path` in it.
fn append(
    tar: &mut Builder<impl Write>,
    path: &Path,
    data: Data,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(data.len);
    header.set_mode(0o644);
    Ok(tar.append_data(&mut header, path, data.from)?)
}

/// Why nothing can be written to `path`, from `why`.
fn unwritten(path: &Path, why: io::Error) -> Error {
    match why.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            anyhow!("Cannot write here: add -o - and redirect it.")
        },
        _ => anyhow!("Cannot write {}: {why}", path.display()),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::DeviceID;
    use stepanova_core::meta::Meta;
    use stepanova_core::objects::Objects;
    use stepanova_core::version::Stamp;
    use stepanova_pdf::pack::printed;
    use tar::Archive;
    use tempfile::TempDir;
    use tempfile::tempdir;
    use tiny_skia::Pixmap;

    use crate::Service;
    use crate::catalog::test::file;
    use crate::db::Db;
    use crate::folder::OBJECTS;
    use crate::import;

    /// A library of a note and three books, and what each book came as. One is
    /// called as no file may be, and two alike but for their capitals.
    fn library() -> (TempDir, Vec<Vec<u8>>) {
        let dir = tempdir().unwrap();
        drop(Service::open(dir.path()).unwrap());
        file(dir.path(), ("On Ponds", "note", false));
        let objects = Objects::beside(&dir.path().join(OBJECTS));
        let by = (&objects, DeviceID::new([1; 16]));
        let mut db = Db::held(dir.path()).unwrap();
        let titles = ["../../On: Rivers", "On Lakes", "On lakes"];
        let books = titles.map(|title| {
            let bytes = printed(&[title]);
            let card = Meta::new(title.into(), Stamp(1)).card();
            import::file(&mut db, by, &bytes, card).unwrap();
            bytes
        });
        (dir, books.into())
    }

    /// The originals `words` mean, or all if there are none, to go to `out`.
    fn wanted(words: &str, out: Option<PathBuf>) -> Wanted {
        Wanted {
            target: Target::Original,
            all: words.is_empty(),
            words: words.into(),
            hidden: false,
            linked: false,
            out,
        }
    }

    #[test]
    fn a_book_leaves_as_it_came_and_writes_over_nothing() {
        let (dir, books) = library();
        let to = tempdir().unwrap();
        let rivers = |out: &Path| {
            let wanted = wanted("rivers", Some(out.to_owned()));
            let told = wanted.export(dir.path(), &mut Vec::new())?;
            Ok::<_, Error>(told.done.concat())
        };
        let within = rivers(to.path()).unwrap();
        assert_eq!(
            Path::new(&within),
            to.path().join("On Rivers.pdf")
        );
        assert_eq!(fs::read(&within).unwrap(), books[0]);
        let again = rivers(to.path()).unwrap();
        assert_eq!(
            Path::new(&again),
            to.path().join("On Rivers (2).pdf")
        );
        let named = to.path().join("mine.pdf");
        fs::write(&named, "old").unwrap();
        rivers(&named).unwrap();
        assert_eq!(
            fs::read(&named).unwrap(),
            books[0],
            "but one it is told"
        );
        let lost = rivers(&to.path().join("none/mine.pdf"));
        assert!(
            lost.is_err()
                && fs::read_dir(to.path())
                    .unwrap()
                    .count()
                    == 3
        );
    }

    #[test]
    fn what_is_not_one_book_is_told_of() {
        let (dir, _) = library();
        let why = |words| {
            let wanted = wanted(words, Some(PIPE.into()));
            let refused = wanted.export(dir.path(), &mut Vec::new());
            refused.unwrap_err().to_string()
        };
        assert!(why("ponds").contains("no original"));
        assert_eq!(why("seas"), "Nothing matches \"seas\".");
        let several = why("on lake");
        assert!(
            several.starts_with("2 match \"on lake\":\n"),
            "{several}"
        );
        assert_eq!(several.lines().count(), 3, "each on a line");
    }

    #[test]
    fn a_book_nobody_wrote_on_is_its_own_pdf_and_a_note_one_of_pages() {
        let (dir, books) = library();
        let pdf = |words: &str| {
            let wanted = Wanted {
                target: Target::Pdf,
                ..wanted(words, Some(PIPE.into()))
            };
            let mut pipe = Vec::new();
            let told = wanted.export(dir.path(), &mut pipe);
            (pipe, told.unwrap().done.concat())
        };
        assert_eq!(
            pdf("rivers"),
            (books[0].clone(), "On Rivers.pdf".into())
        );
        let (note, told) = pdf("ponds");
        assert!(note.starts_with(b"%PDF-"));
        assert!(
            told.starts_with("On Ponds.pdf, 1 page, as of 2"),
            "{told}"
        );
    }

    #[test]
    fn the_guide_tells_of_all_a_document_can_leave_as() {
        let guide = include_str!("../../../docs/hosting.md");
        assert!(
            Target::value_variants()
                .iter()
                .filter_map(ValueEnum::to_possible_value)
                .all(|to| guide.contains(&format!("\n| `{}`", to.get_name())))
        );
    }

    #[test]
    fn a_document_leaves_as_a_picture_of_each_page() {
        let (dir, _) = library();
        let to = tempdir().unwrap();
        let png = |words: &str, out: PathBuf| Wanted {
            target: Target::Png,
            ..wanted(words, Some(out))
        };
        let size = |bytes: &[u8]| {
            let picture = Pixmap::decode_png(bytes).unwrap();
            let dark = picture
                .pixels()
                .iter()
                .any(|pixel| pixel.red() < 60);
            (picture.width(), picture.height(), dark)
        };
        let out = to.path().join("rivers");
        let told = png("rivers", out.clone())
            .export(dir.path(), &mut Vec::new())
            .unwrap()
            .done
            .concat();
        assert!(told.starts_with(&format!("{}, 1 page", out.display())));
        let page = fs::read(out.join("Page 1.png")).unwrap();
        assert_eq!(
            size(&page),
            (1947, 2519, true),
            "as fine as the panel"
        );
        let left = fs::read_dir(to.path())
            .unwrap()
            .count();
        assert_eq!(left, 1, "nothing half made");
        let within = to.path().to_owned();
        let all = png("", within.join("all"));
        all.export(dir.path(), &mut Vec::new())
            .unwrap();
        let pond = within.join("all/On Ponds/Page 1.png");
        assert_eq!(
            size(&fs::read(pond).unwrap()),
            (1619, 2160, false)
        );
        let mut pipe = Vec::new();
        png("ponds", PIPE.into())
            .export(dir.path(), &mut pipe)
            .unwrap();
        let mut tar = Archive::new(&pipe[..]);
        let paths: Vec<PathBuf> = tar
            .entries()
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .path()
                    .unwrap()
                    .into()
            })
            .collect();
        assert_eq!(paths, [Path::new("On Ponds/Page 1.png")]);
    }

    #[test]
    fn documents_in_words_know_where_those_beside_them_are() {
        let (dir, _) = library();
        let to = tempdir().unwrap();
        let out = to.path().join("all");
        let all = Wanted {
            target: Target::Md,
            ..wanted("", Some(out.clone()))
        };
        all.export(dir.path(), &mut Vec::new())
            .unwrap();
        let catalog = Catalog::of(dir.path()).unwrap();
        let there = beside(&all.among(&catalog).unwrap().held);
        assert_eq!(there.len(), 4);
        there
            .iter()
            .for_each(|(id, path)| {
                let path = out.join("On Ponds").join(path);
                let title = catalog.holds(*id).unwrap().title();
                let text = fs::read_to_string(path).unwrap();
                assert!(
                    text.starts_with(&format!("# {title}\n")),
                    "{text}"
                );
            });
    }

    #[test]
    fn all_books_leave_in_one_folder_or_through_a_pipe() {
        let (dir, books) = library();
        let to = tempdir().unwrap();
        let folder = to.path().join("books");
        let all = wanted("", Some(folder.clone()));
        let told = all
            .export(dir.path(), &mut Vec::new())
            .unwrap();
        assert!(told.missed.is_empty(), "{told:?}");
        let told = told.done.concat();
        assert_eq!(told, format!("{}, 3 documents", folder.display()));
        let names = [
            "On Rivers.pdf",
            "On Lakes (2).pdf",
            "On lakes.pdf",
        ];
        let same = |name: &str, bytes: &[u8]| {
            let at = names
                .iter()
                .position(|held| *held == name)
                .unwrap();
            assert_eq!(bytes, books[at], "{name}");
        };
        names.iter().for_each(|name| {
            same(name, &fs::read(folder.join(name)).unwrap());
        });
        assert!(
            all.export(dir.path(), &mut Vec::new())
                .is_err(),
            "it is full"
        );
        let mut pipe = Vec::new();
        wanted("", Some(PIPE.into()))
            .export(dir.path(), &mut pipe)
            .unwrap();
        let mut tar = Archive::new(&pipe[..]);
        let count = tar
            .entries()
            .unwrap()
            .map(|entry| {
                let mut entry = entry.unwrap();
                let path = entry.path().unwrap().into_owned();
                let name = path.strip_prefix(FOLDER).unwrap();
                let name = name.to_str().unwrap().to_owned();
                let mut bytes = Vec::new();
                entry
                    .read_to_end(&mut bytes)
                    .unwrap();
                same(&name, &bytes);
            })
            .count();
        assert_eq!(count, 3);
    }
}
