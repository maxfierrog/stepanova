//! # Catalog Module
//!
//! What a library holds, for a command run on the server's own computer,
//! whether a server is running on it or not. Nothing in the library is written
//! to. A document is found by its title, by the start of its id, or by words
//! of its title, its authors and its tags, as the agent finds them. One kept
//! out of the library on the tablet is found by its id, or if it is asked for.

use std::fs::File;
use std::io;
use std::iter;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use anyhow::bail;
use stepanova_core::applet::Value;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::objects::Objects;
use stepanova_core::profile::Profile;
use stepanova_core::routine::dated;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Read;
use stepanova_core::version::Stamp;
use stepanova_core::words::alike;

use crate::db::Db;
use crate::folder::OBJECTS;
use crate::log;
use crate::offer::Named;
use crate::routines::local;
use crate::work::flat;
use crate::work::matches;
use crate::work::within;

/* CONSTANTS */

/// How much of an id is told, and at least given, in hexadecimal digits.
const SHORT: usize = 8;
/// How long the word is for what a document is, at most.
const KIND: usize = 4;
/// What one without a title is called.
const UNTITLED: &str = "Untitled";
/// The most characters of a title that others are set in line with.
const WIDE: usize = 48;

/* TYPE ALIASES */

/// A way that words can mean a document, or a part of how the tablet is set.
type Way<'a> = (
    &'a dyn Fn(&&Held) -> bool,
    &'a dyn Fn(&&Named) -> bool,
);

/* API STRUCTURES */

/// All that a library holds, as it was when this was read.
pub(crate) struct Catalog {
    /// The parts that can leave of how that tablet is set.
    parts: Vec<Named>,
    /// Its documents, the last changed first.
    held: Vec<Held>,
    objects: Objects,
    /// How the tablet that was set last is.
    profile: Profile,
}

/// What some words mean.
pub(crate) struct Found<'a> {
    pub(crate) parts: Vec<&'a Named>,
    pub(crate) held: Vec<&'a Held>,
}

/// A document of the library.
#[derive(Clone)]
pub(crate) struct Held {
    pub(crate) card: Card,
    pub(crate) head: Hash,
    pub(crate) id: DocID,
}

/* IMPLEMENTATIONS */

impl Catalog {
    /// What the library kept in `dir` holds. A document whose entry does not
    /// read is told of, and passed over: it may be one that is kept out.
    pub(crate) fn of(dir: &Path) -> Result<Self> {
        let db = Db::seen(dir)?;
        let objects = Objects::beside(&dir.join(OBJECTS));
        let held = db
            .docs()?
            .into_iter()
            .filter_map(|(id, head)| {
                let card = db
                    .card(id)
                    .inspect_err(|e| log(format_args!("{id}'s entry: {e:#}")))
                    .ok()?
                    .map(|(card, _)| card);
                let card = card.unwrap_or_else(blank);
                Some(Held { card, head, id })
            })
            .collect();
        let profile = last(&db, &objects)?
            .map(|(_, profile)| profile)
            .unwrap_or_default();
        Ok(Self {
            parts: Named::all(&profile),
            profile,
            objects,
            held,
        })
    }

    /// What `words` mean, with the documents kept out of the library if they
    /// are `hidden` ones too: what has an id that starts so, or else that
    /// title, or else all of the words. A part of how the tablet is set has a
    /// short id, which is told whole.
    pub(crate) fn find(&self, words: &str, hidden: bool) -> Found<'_> {
        let words = &flat(words);
        let short = words.to_ascii_lowercase();
        let shown = |held: &&Held| hidden || held.card.told();
        let ways: [Way; 3] = [
            (
                &|held| {
                    short.len() >= SHORT
                        && held
                            .id
                            .to_string()
                            .starts_with(&short)
                },
                &|part| part.id == short,
            ),
            (
                &|held| shown(held) && alike(&held.title(), words),
                &|part| alike(&part.name, words),
            ),
            (
                &|held| shown(held) && matches(&held.card, words),
                &|part| within(iter::once(&part.name), words),
            ),
        ];
        ways.into_iter()
            .map(|(held, part)| Found {
                parts: self
                    .parts
                    .iter()
                    .filter(part)
                    .collect(),
                held: self
                    .held
                    .iter()
                    .filter(held)
                    .collect(),
            })
            .find(|found| found.count() > 0)
            .unwrap_or(Found {
                parts: Vec::new(),
                held: Vec::new(),
            })
    }

    /// The document `held` as it was last synced.
    pub(crate) fn opened(&self, held: &Held) -> Read<Doc> {
        version::doc(&self.objects, &held.head)
    }

    /// The document with this id, if it holds one.
    pub(crate) fn holds(&self, doc: DocID) -> Option<&Held> {
        self.held
            .iter()
            .find(|held| held.id == doc)
    }

    /// How the thing `value` is of is in the library, and on the tablet that
    /// was set last.
    pub(crate) fn now(&self, value: &Value) -> Option<Value> {
        let card = |doc| Some(self.holds(doc)?.card.clone());
        value.now(card, |part| Some(self.profile.piece(part)))
    }

    /// How that tablet is set.
    pub(crate) fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The bytes of object `name`.
    pub(crate) fn read(&self, name: &Hash) -> io::Result<Vec<u8>> {
        self.objects.read(name)
    }

    /// Where object `name` is stored, if it is.
    pub(crate) fn path(&self, name: &Hash) -> PathBuf {
        self.objects.path(name)
    }

    /// The file stored as `media`, to be read.
    pub(crate) fn file(&self, media: &Hash) -> io::Result<File> {
        self.objects.file(media)
    }

    /// `found`, a line each: the start of its id, what it is, its title, the
    /// day it was made, and its tags; and then the parts of how the tablet is
    /// set, each with its id and what it is.
    pub(crate) fn lines(&self, Found { parts, held }: &Found) -> Vec<String> {
        let wide = held
            .iter()
            .map(|held| held.title().chars().count())
            .max()
            .unwrap_or_default()
            .min(WIDE);
        let most = |long: &dyn Fn(&Named) -> usize, least| {
            parts
                .iter()
                .map(|part| long(part))
                .fold(least, usize::max)
        };
        let ids = most(&|part| part.id.len(), SHORT);
        let kinds = most(&|part| part.kind.len(), KIND);
        let parts = parts
            .iter()
            .map(|Named { name, kind, id, .. }| {
                format!("{id:<ids$}  {kind:<kinds$}  {}", flat(name))
            });
        held.iter()
            .map(|held| {
                let id = held.id.to_string();
                let kind = self
                    .root(held)
                    .map_or("?", Root::name);
                let day = self.day(held.card.created);
                let tags: String = held
                    .card
                    .work
                    .tags
                    .iter()
                    .map(|tag| format!("  #{}", flat(tag)))
                    .collect();
                let (title, id) = (held.title(), &id[..SHORT]);
                format!(
                    "{id:<ids$}  {kind:<kinds$}  {title:<wide$}  {day}{tags}"
                )
            })
            .chain(parts)
            .collect()
    }

    /// What kind of document `held` is, if it reads.
    pub(crate) fn root(&self, held: &Held) -> Option<Root> {
        let doc = self.opened(held).ok()?;
        doc.body(GlyphID::ROOT)
            .and_then(Root::of)
    }

    /// When `held` last synced, where the tablet is, as "2026-12-20 14:32".
    pub(crate) fn when(&self, held: &Held) -> Option<String> {
        let head: Head = open(&self.read(&held.head).ok()?).ok()?;
        let at = head.time.0.div_euclid(1000);
        let (_, minute) = local(&self.profile.zone, at);
        let (hour, minute) = (minute / 60, minute % 60);
        let day = self.day(head.time);
        Some(format!("{day} {hour:02}:{minute:02}"))
    }

    /// The day of `at` where the tablet is, as "2026-12-20".
    fn day(&self, at: Stamp) -> String {
        let (day, _) = local(&self.profile.zone, at.0.div_euclid(1000));
        let (year, month, date) = dated(day);
        format!("{year}-{month:02}-{date:02}")
    }
}

impl Found<'_> {
    /// How many things they are.
    pub(crate) fn count(&self) -> usize {
        self.parts.len() + self.held.len()
    }
}

impl Held {
    /// Its title, on one line.
    pub(crate) fn title(&self) -> String {
        match flat(&self.card.title) {
            title if title.is_empty() => UNTITLED.into(),
            title => title,
        }
    }
}

/// What the library kept in `dir` holds that `words` mean, as
/// [`find`](Catalog::find) has it, a line each: all of it if there are none.
pub fn list(dir: &Path, words: &str, hidden: bool) -> Result<Vec<String>> {
    let catalog = Catalog::of(dir)?;
    let found = catalog.find(words, hidden);
    if found.count() == 0 && !words.is_empty() {
        bail!("Nothing matches {words:?}.");
    }
    Ok(catalog.lines(&found))
}

/// How many documents of the library kept in `dir` have this title, of those
/// not kept out of it on the tablet.
pub fn titled(dir: &Path, title: &str) -> Result<usize> {
    let held = Catalog::of(dir)?.held;
    let same = |held: &&Held| held.card.told() && alike(&held.title(), title);
    Ok(held.iter().filter(same).count())
}

/// The tablet that `db` and `objects` say was set last, and how, if one was
/// and that reads.
pub(crate) fn last(
    db: &Db,
    objects: &Objects,
) -> Result<Option<(DeviceID, Profile)>> {
    let set = |head: &Hash| {
        let head: Head = open(&objects.read(head).ok()?).ok()?;
        open(&objects.read(&head.tree).ok()?).ok()
    };
    let at = db.configured()?;
    Ok(at.and_then(|(device, head)| Some((device, set(&head)?))))
}

/// What is said of a document whose entry has not come yet.
fn blank() -> Card {
    Meta::new(UNTITLED.into(), Stamp::default()).card()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::fs;

    use stepanova_core::glyph::Body;
    use stepanova_core::meta::Work;
    use tempfile::tempdir;

    use crate::Service;
    use crate::folder::TABLES;
    use crate::import::filed;

    /// Noon on 9 March 2026, wherever this runs.
    const NOON: Stamp = Stamp(86_400_000 * 20_521 + 43_200_000);

    /// Files a note that `card` says this of: its title, a tag, and whether
    /// it is kept out.
    pub(crate) fn file(
        dir: &Path,
        (title, tag, hidden): (&str, &str, bool),
    ) -> DocID {
        let work = Work {
            tags: vec![tag.into()],
            ..Work::default()
        };
        let card = Card {
            hidden,
            work,
            ..Meta::new(title.into(), NOON).card()
        };
        let objects = Objects::beside(&dir.join(OBJECTS));
        let by = (&objects, DeviceID::new([1; 16]));
        let mut db = Db::held(dir).unwrap();
        filed(&mut db, by, &Doc::new(Body::Canvas), card).unwrap()
    }

    #[test]
    fn what_a_library_holds_is_told_beside_its_server_and_without_it() {
        let dir = tempdir().unwrap();
        let dir = dir.path();
        let service = Service::open(dir).unwrap();
        let notes = file(dir, ("Field notes", "biology", false));
        file(dir, ("More\nfield notes", "lakes", false));
        let kept = file(dir, ("Diary", "field", true));
        let titles = |words: &str, hidden| -> Vec<String> {
            let lines = list(dir, words, hidden).unwrap_or_default();
            lines
                .iter()
                .map(|line| line[16..].to_owned())
                .collect()
        };
        let told = [
            "More field notes  2026-03-09  #lakes",
            "Field notes       2026-03-09  #biology",
        ];
        assert_eq!(titles("", false), told);
        drop(service);
        ["-wal", "-shm"]
            .iter()
            .for_each(|beside| {
                let _ = fs::remove_file(dir.join(format!("{TABLES}{beside}")));
            });
        assert_eq!(titles("", false), told, "with no server running");
        assert_eq!(titles("NOTES field", false).len(), 2, "words");
        assert_eq!(
            titles("field notes", false).len(),
            1,
            "a title first"
        );
        assert_eq!(
            titles("field", true).len(),
            3,
            "one kept out, asked for"
        );
        assert!(
            list(dir, "diary", false).is_err(),
            "and not told of"
        );
        let short = |id: DocID| id.to_string()[..SHORT].to_uppercase();
        assert_eq!(
            titles(&short(kept), false).len(),
            1,
            "but by its id"
        );
        assert_eq!(titles(&short(notes), true).len(), 1);
    }
}
