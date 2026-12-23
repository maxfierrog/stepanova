//! # Tome Module
//!
//! An EPUB file open to be read: its text, read once, by whoever first
//! needs it, and set as often as its setting or the screen changes. Both
//! take a while in a long book, so a thread of their own does them, and
//! gives up once something else is wanted of the book.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use stepanova_core::hash::Hash;
use stepanova_epub::book::Epub;
use stepanova_epub::plate;
use stepanova_epub::text::Kind;
use stepanova_epub::text::Text;
use tiny_skia::Pixmap;

use crate::reader::compose::Read;
use crate::reader::compose::compose;
use crate::reader::edition::Edition;
use crate::reader::edition::Spec;
use crate::reader::pdf::Bytes;
use crate::ui::scene::Picture;

/* API STRUCTURES */

/// An EPUB file.
pub(crate) struct Tome {
    jacket: OnceLock<Option<Picture>>,
    wanted: Mutex<Option<Spec>>,
    read: OnceLock<Read>,
    bytes: Arc<Bytes>,
    media: Hash,
}

/* IMPLEMENTATIONS */

impl Tome {
    /// The EPUB in `bytes`, stored as `media`, unless it cannot be read.
    pub(crate) fn open(bytes: Arc<Bytes>, media: Hash) -> Option<Arc<Self>> {
        Epub::open(&bytes).ok()?;
        Some(Arc::new(Self {
            jacket: OnceLock::new(),
            wanted: Mutex::new(None),
            read: OnceLock::new(),
            bytes,
            media,
        }))
    }

    /// The hash the store keeps the file under.
    pub(crate) fn media(&self) -> Hash {
        self.media
    }

    /// Its text, read now if it is not yet.
    pub(crate) fn text(&self) -> &Text {
        &self.read().text
    }

    /// The file `path` in it.
    pub(crate) fn file(&self, path: &str) -> Option<Vec<u8>> {
        Epub::open(&self.bytes)
            .ok()?
            .file(path)
    }

    /// The image on its cover, if it has one that can be shown.
    pub(crate) fn cover(&self) -> Option<Pixmap> {
        plate::decode(
            &Epub::open(&self.bytes)
                .ok()?
                .cover()?,
        )
    }

    /// Its preview, as `draw` draws it the first time it is asked for.
    pub(crate) fn jacket(
        &self,
        draw: impl FnOnce(&Self) -> Option<Picture>,
    ) -> Option<Picture> {
        self.jacket
            .get_or_init(|| draw(self))
            .clone()
    }

    /// Its title and its author, each empty if it does not say.
    pub(crate) fn named(&self) -> (String, String) {
        Epub::open(&self.bytes)
            .map(|epub| {
                let said =
                    |name: Option<&str>| name.unwrap_or_default().to_owned();
                (said(epub.title()), said(epub.author()))
            })
            .unwrap_or_default()
    }

    /// Takes that it is wanted set for `spec`, and for nothing else.
    pub(crate) fn want(&self, spec: Spec) {
        *self
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(spec);
    }

    /// It set for `spec`, unless it is not wanted so, or ceases to be.
    pub(crate) fn set(self: &Arc<Self>, spec: Spec) -> Option<Edition> {
        let wanted = || {
            let wanted = self
                .wanted
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *wanted == Some(spec)
        };
        let pages = compose(self.read(), &spec, wanted)?;
        Some(Edition::new(Arc::clone(self), spec, pages))
    }
}

/* Utilities for Tome */

impl Tome {
    fn read(&self) -> &Read {
        self.read.get_or_init(|| {
            let Ok(mut epub) = Epub::open(&self.bytes) else {
                return Read::default();
            };
            let text = epub.text();
            let paths: HashSet<&str> = text
                .paras
                .iter()
                .filter_map(|para| match &para.kind {
                    Kind::Image(path, _) => Some(path.as_str()),
                    Kind::Text | Kind::Rule => None,
                })
                .collect();
            let plates: HashMap<String, (u32, u32)> = paths
                .into_iter()
                .filter_map(|path| {
                    let size = plate::size(&epub.file(path)?)?;
                    Some((path.to_owned(), size))
                })
                .collect();
            Read {
                english: epub.speaks("en"),
                plates,
                text,
            }
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::epub::Setting;
    use stepanova_epub::pack;

    fn spec(size: u8) -> Spec {
        Spec {
            setting: Setting {
                size,
                ..Setting::default()
            },
            size: (1620, 2160),
        }
    }

    #[test]
    fn a_book_is_set_only_as_it_is_last_wanted() {
        let bytes = pack::book(("A Book", "Ann"), &["<p>a</p>"], &[]);
        let media = Hash::of(&bytes);
        let tome = Tome::open(Bytes::new(bytes), media).unwrap();
        assert!(tome.set(spec(3)).is_none(), "nobody asked");
        tome.want(spec(3));
        tome.want(spec(4));
        assert!(
            tome.set(spec(3)).is_none(),
            "asked otherwise since"
        );
        assert!(tome.set(spec(4)).is_some());
        assert_eq!(tome.named(), ("A Book".into(), "Ann".into()));
    }

    #[test]
    fn a_file_that_is_no_epub_is_not_opened() {
        let open =
            |bytes: Vec<u8>| Tome::open(Bytes::new(bytes), Hash::of(b""));
        assert!(open(b"%PDF-1.7".to_vec()).is_none());
        assert!(open(Vec::new()).is_none());
        let whole = pack::book(("A Book", "Ann"), &["<p>a</p>"], &[]);
        let half = whole[..whole.len() / 2].to_vec();
        assert!(open(half).is_none());
    }
}
