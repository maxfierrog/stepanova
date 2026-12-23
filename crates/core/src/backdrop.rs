//! # Backdrop Module
//!
//! What is printed on a note's paper, such as the lines, boxes and labels of
//! a template: a drawing of plain shapes, stored as a file, in points from
//! the note's origin, once or again and again without end. It lies under all
//! that is written, takes no pen and no eraser, and is copied with the note.
//! The drawing it was made from, as its author wrote it, is kept with it,
//! for another to be made of that.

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

/// The kind it is written as.
pub(crate) const KIND: u64 = 14;

/* ENUMERATIONS */

/// Where else on the paper a drawing is than at the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Again {
    /// Nowhere.
    #[default]
    Never,
    /// Below itself, without end, as lines or a page's parts are.
    Below,
    /// On every side, without end, as a grid is.
    Everywhere,
}

/* API STRUCTURES */

/// What is printed on a note's paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Backdrop {
    /// The drawing, an SVG document of plain paths.
    pub drawing: Hash,
    /// What it was made from, as its author wrote it.
    pub source: Hash,
    /// Where it is again.
    pub again: Again,
}

/* STRUCTURES */

/// How it is laid on the paper.
struct Laid(Again);

/* IMPLEMENTATIONS */

impl Backdrop {
    /// It in the frame of kinds added after the format froze.
    pub(crate) fn framed(&self) -> Opaque {
        Opaque {
            named: vec![
                Named::File(self.drawing),
                Named::File(self.source),
            ],
            bytes: bytes(&Laid(self.again)),
            kind: KIND,
        }
    }

    /// The backdrop `frame`, of its kind, holds, if this build knows all of
    /// it.
    pub(crate) fn read(frame: &Opaque) -> Option<Self> {
        let [Named::File(drawing), Named::File(source)] = frame.named[..]
        else {
            return None;
        };
        let Laid(again) = whole(&frame.bytes).ok()?;
        let backdrop = Self {
            drawing,
            source,
            again,
        };
        (backdrop.framed() == *frame).then_some(backdrop)
    }
}

impl Encode for Laid {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.0 as u64);
        w.ext();
    }
}

impl Decode for Laid {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let again = match r.uint()? {
            0 => Again::Never,
            1 => Again::Below,
            2 => Again::Everywhere,
            _ => return Err(Error::Range),
        };
        r.ext()?;
        Ok(Laid(again))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::Ext;
    use crate::edit::Edit;
    use crate::glyph::Body;
    use crate::glyph::Doc;
    use crate::glyph::GlyphID;
    use crate::glyph::Tree;
    use crate::glyph::test::stroke;

    fn backdrop(again: Again) -> Backdrop {
        Backdrop {
            drawing: Hash::of(b"<svg/>"),
            source: Hash::of(b"<svg />"),
            again,
        }
    }

    fn put(doc: &mut Doc, body: Body) -> bool {
        let edit = Edit::insert(
            GlyphID::ROOT,
            0,
            Tree::leaf(GlyphID(doc.next()), body),
        );
        doc.apply(&edit).is_ok()
    }

    #[test]
    fn an_older_build_keeps_it_as_a_kind_it_does_not_know() {
        [Again::Never, Again::Below, Again::Everywhere]
            .into_iter()
            .for_each(|again| {
                let body = Body::Backdrop(backdrop(again));
                let bytes = bytes(&body);
                assert_eq!(whole::<Body>(&bytes), Ok(body.clone()));
                let mut r = Reader::new(&bytes);
                assert_eq!(r.uint(), Ok(11), "the frame's tag");
                let frame: Opaque = r.get().unwrap();
                assert_eq!(frame.named, body.named(), "both files are kept");
            });
    }

    #[test]
    fn one_a_later_build_made_is_kept_as_it_came() {
        let frame = backdrop(Again::Below).framed();
        let without = Opaque {
            named: vec![Named::File(Hash::of(b"<svg/>"))],
            ..frame.clone()
        };
        let another = Opaque {
            bytes: vec![9, 0],
            ..frame.clone()
        };
        let more = Opaque {
            bytes: bytes(&(1_u32, Ext::default().with(2, vec![7]))),
            ..frame
        };
        [without, another, more]
            .into_iter()
            .for_each(|strange| {
                let body = Body::Opaque(Box::new(strange));
                assert_eq!(whole::<Body>(&bytes(&body)), Ok(body));
            });
    }

    #[test]
    fn a_note_s_paper_has_it_and_no_other_does() {
        let mut note = Doc::new(Body::Canvas);
        assert!(put(
            &mut note,
            Body::Backdrop(backdrop(Again::Never))
        ));
        assert!(
            put(&mut note, Body::Stroke(stroke(&[(0, 0, 9)]))),
            "under it even so"
        );
        let id = GlyphID(1);
        assert_eq!(
            note.extent(id),
            None,
            "nothing to hold or to choose"
        );
        let tree = note.tree();
        assert_eq!(tree.files().len(), 2);
        assert!(Doc::from(tree, note.next()).is_ok());
        let mut page = Doc::new(Body::Snap);
        assert!(!put(
            &mut page,
            Body::Backdrop(backdrop(Again::Never))
        ));
    }
}
