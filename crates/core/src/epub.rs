//! # Epub Module
//!
//! The root of an EPUB: its file, as it came, and how its text is set. An
//! EPUB has no pages of its own: a reader sets its text in the type and the
//! room it is given, so a page there is only what fits on a screen, and
//! nothing is written on one. What the root holds is marked by the text it
//! covers: characters, numbered from the first of the book, with their
//! words, which find them again should another reader number them otherwise.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::whole;
use crate::glyph::Named;
use crate::glyph::Opaque;
use crate::hash::Hash;

/* CONSTANTS */

/// The engine whose characters a span of an EPUB's text counts.
pub const BOOK: u8 = 3;
/// The kind an EPUB's root is written as.
pub(crate) const KIND: u64 = 12;

/* API STRUCTURES */

/// An EPUB root: the file, by the hash of its bytes, and how it is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Epub {
    /// How its text is set.
    pub setting: Setting,
    /// The EPUB file.
    pub media: Hash,
}

/// How a book's text is set, each part of it a step on a scale of the
/// reader's own; one past the end of a scale is its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Setting {
    /// How far apart its lines are.
    pub leading: u8,
    /// How wide the margins around it are.
    pub margin: u8,
    /// How large its type is.
    pub size: u8,
    /// Which typeface it is in.
    pub face: u8,
}

/* IMPLEMENTATIONS */

impl Default for Setting {
    /// How a book is set until the person says otherwise: in the middle of
    /// each scale, and in the first typeface.
    fn default() -> Self {
        Self {
            leading: 1,
            margin: 1,
            size: 3,
            face: 0,
        }
    }
}

impl Epub {
    /// It in the frame of kinds added after the format froze.
    pub(crate) fn framed(&self) -> Opaque {
        Opaque {
            named: vec![Named::File(self.media)],
            bytes: bytes(&self.setting),
            kind: KIND,
        }
    }

    /// The EPUB root `frame`, of its kind, holds.
    pub(crate) fn read(frame: &Opaque) -> Result<Self> {
        let [Named::File(media)] = frame.named[..] else {
            return Err(Error::Range);
        };
        Ok(Self {
            setting: whole(&frame.bytes)?,
            media,
        })
    }
}

impl Encode for Setting {
    fn encode(&self, w: &mut Writer) {
        [self.size, self.margin, self.leading, self.face]
            .into_iter()
            .for_each(|step| w.uint(u64::from(step)));
        w.ext();
    }
}

impl Decode for Setting {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let setting = Setting {
            size: r.small()?,
            margin: r.small()?,
            leading: r.small()?,
            face: r.small()?,
        };
        r.ext()?;
        Ok(setting)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::Reader;
    use crate::edit::Edit;
    use crate::glyph::Body;
    use crate::glyph::Doc;
    use crate::glyph::GlyphID;
    use crate::glyph::Highlight;
    use crate::glyph::Tree;
    use crate::glyph::test::marked;
    use crate::glyph::test::stroke;
    use crate::path::Extractor;
    use crate::path::Selector;
    use crate::path::Span;

    fn epub(size: u8, file: &[u8]) -> Body {
        let setting = Setting {
            size,
            ..Setting::default()
        };
        Body::Epub(Epub {
            media: Hash::of(file),
            setting,
        })
    }

    /// A highlight of characters 2 to 8 as `engine` counts them.
    fn mark(engine: u8) -> Highlight {
        let marked = marked();
        let Some(Body::Highlight(highlight)) = marked.body(GlyphID(1)) else {
            unreachable!()
        };
        let extractor = Extractor { version: 1, engine };
        Highlight {
            span: Span {
                quads: Vec::new(),
                extractor,
                ..highlight.span.clone()
            },
            paint: highlight.paint,
        }
    }

    fn put(doc: &mut Doc, body: Body) -> bool {
        let edit = Edit::Insert {
            tree: Tree::leaf(GlyphID(doc.next()), body),
            parent: GlyphID::ROOT,
            at: 0,
        };
        doc.apply(&edit).is_ok()
    }

    #[test]
    fn an_older_build_keeps_a_book_as_a_kind_it_does_not_know() {
        let bytes = bytes(&epub(5, b"epub"));
        assert_eq!(whole::<Body>(&bytes), Ok(epub(5, b"epub")));
        let mut r = Reader::new(&bytes);
        assert_eq!(r.uint(), Ok(11), "the frame's tag");
        let frame: Opaque = r.get().unwrap();
        assert_eq!(frame.named, [Named::File(Hash::of(b"epub"))]);
        assert_eq!(epub(5, b"epub").named(), frame.named);
        let strange = Opaque {
            named: Vec::new(),
            ..frame
        };
        let strange = crate::codec::bytes(&Body::Opaque(Box::new(strange)));
        assert!(
            whole::<Body>(&strange).is_err(),
            "no book without its file"
        );
    }

    #[test]
    fn how_a_book_is_set_changes_and_the_book_does_not() {
        let mut doc = Doc::new(epub(3, b"epub"));
        let set = |body| Edit::Set {
            id: GlyphID::ROOT,
            body,
        };
        let undo = doc
            .apply(&set(epub(4, b"epub")))
            .unwrap();
        assert_eq!(doc.body(GlyphID::ROOT), Some(&epub(4, b"epub")));
        assert!(
            doc.apply(&set(epub(4, b"other")))
                .is_err()
        );
        assert!(
            doc.apply(&set(Body::Canvas))
                .is_err()
        );
        doc.apply(&undo).unwrap();
        assert_eq!(doc.body(GlyphID::ROOT), Some(&epub(3, b"epub")));
        let mut note = Doc::new(Body::Canvas);
        assert!(
            note.apply(&set(Body::Canvas))
                .is_err()
        );
    }

    #[test]
    fn a_book_holds_highlights_of_its_text_and_nothing_else() {
        let mut doc = Doc::new(epub(3, b"epub"));
        assert!(put(&mut doc, Body::Highlight(mark(BOOK))));
        assert!(
            !put(&mut doc, Body::Highlight(mark(1))),
            "a PDF's"
        );
        let ink = Body::Stroke(stroke(&[(0, 0, 0)]));
        assert!(!put(&mut doc, ink), "no ink");
        let again = Doc::from(doc.tree(), doc.next()).unwrap();
        assert_eq!(again.tree(), doc.tree());
    }

    #[test]
    fn a_passage_is_written_in_the_frame_of_newer_selectors() {
        let sel = Selector::Passage(mark(BOOK).span);
        let bytes = bytes(&sel);
        assert_eq!(whole::<Selector>(&bytes), Ok(sel));
        assert_eq!(
            Reader::new(&bytes).uint(),
            Ok(2),
            "the frame's tag"
        );
    }
}
