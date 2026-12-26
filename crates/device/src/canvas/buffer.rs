//! # Buffer Module
//!
//! What Copy and Link put aside: the six newest entries, newest first, kept
//! across documents. Taking the same selection again, in the same mode,
//! moves its entry to the front instead of adding another, and links to a
//! document that is deleted drop out, while copies, which hold what they
//! show, stay. Each entry keeps a miniature for the paste tool's parameters.
//! The store keeps the buffer across restarts.

use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::portal;
use stepanova_core::portal::Portal;
use stepanova_ui::scene::Picture;
use stepanova_ui::widget::MINI;

use crate::canvas::preview;
use crate::canvas::preview::Images;

/* CONSTANTS */

const SIZE: usize = 6;

/* API STRUCTURES */

/// The buffer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Buffer {
    entries: Vec<Entry>,
    chosen: usize,
}

/// An entry: a portal, ready to paste.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// What it holds, drawn small.
    pub(crate) mini: Option<Picture>,
    /// The portal.
    pub(crate) tree: Tree,
}

/* IMPLEMENTATIONS */

impl Buffer {
    /// Puts `tree`, a portal, first; `images` are what its rasters show, for
    /// its miniature.
    pub(crate) fn take(&mut self, tree: Tree, images: &Images) {
        let new = portal(&tree).map(|p| (p.origin.path.clone(), p.linked));
        self.entries.retain(|entry| {
            let old = entry
                .portal()
                .map(|p| (p.origin.path.clone(), p.linked));
            old.is_none() || old != new
        });
        let mini = preview::miniature(&tree, MINI, images);
        self.entries
            .insert(0, Entry { mini, tree });
        self.entries.truncate(SIZE);
        self.chosen = 0;
    }

    /// Chooses the `n`th entry, newest first, for the next paste.
    pub(crate) fn choose(&mut self, n: usize) {
        if n < self.entries.len() {
            self.chosen = n;
        }
    }

    /// The entry the next paste places, and its place, newest first.
    pub(crate) fn chosen(&self) -> Option<(usize, &Entry)> {
        let entry = self.entries.get(self.chosen)?;
        Some((self.chosen, entry))
    }

    /// Lets go of the links to `docs`. Returns whether there were any.
    pub(crate) fn forget(&mut self, docs: &[DocID]) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| {
            let to = entry
                .portal()
                .filter(|portal| portal.linked)
                .map(|portal| portal.origin.path.doc);
            !to.is_some_and(|doc| docs.contains(&doc))
        });
        let changed = self.entries.len() != before;
        if changed {
            self.chosen = 0;
        }
        changed
    }

    /// The entries, as the store keeps them.
    pub(crate) fn kept(&self) -> portal::Buffer {
        portal::Buffer {
            entries: self
                .entries
                .iter()
                .map(|entry| entry.tree.clone())
                .collect(),
        }
    }

    /// The entries, newest first.
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

impl Entry {
    /// The portal it holds.
    pub(crate) fn portal(&self) -> Option<&Portal> {
        portal(&self.tree)
    }

    /// Whether it is a link.
    pub(crate) fn linked(&self) -> bool {
        self.portal()
            .is_some_and(|portal| portal.linked)
    }
}

/* Utilities for Buffer */

fn portal(tree: &Tree) -> Option<&Portal> {
    tree.body.portal()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use stepanova_core::glyph::Body;

    use stepanova_core::capture;
    use stepanova_core::capture::Source;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Point;
    use stepanova_core::geom::Rect;
    use stepanova_core::geom::Shape;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_core::portal::Stamped;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;

    /// A portal of a short stroke at `x`, linked if `linked`.
    pub(crate) fn taken(x: i64, linked: bool) -> Tree {
        let spot = |x: i64| Spot {
            at: Point::new(Sp(x), Sp(100)),
            pressure: 100,
        };
        let brush = Brush {
            version: 1,
            min: Sp(10_000),
            max: Sp(40_000),
        };
        let paint = Paint { tone: 0, color: 0 };
        let stroke = Stroke::new(brush, paint, &[spot(x), spot(x + 9_000)]);
        let mut doc = Doc::new(Body::Canvas);
        let tree = Tree::leaf(GlyphID(1), Body::Stroke(stroke.unwrap()));
        let insert = Edit::insert(GlyphID::ROOT, 0, tree);
        doc.apply(&insert).unwrap();
        let shape = Shape::Rect(Rect {
            min: Point::new(Sp(x - 100), Sp(0)),
            max: Point::new(Sp(x + 10_000), Sp(200)),
        });
        let source = Source {
            version: Stamped {
                number: Semver::default(),
                head: Hash::of(b"head"),
            },
            doc: DocID::new([1; 16]),
            cite: "Note".into(),
            when: Stamp(0),
        };
        let kids = capture::covers(&doc, GlyphID::ROOT, &shape);
        let owner = (GlyphID::ROOT, None);
        capture::capture(&doc, owner, (&shape, &kids), &source, linked).unwrap()
    }

    #[test]
    fn the_same_selection_again_moves_to_the_front() {
        let mut buffer = Buffer::default();
        buffer.take(taken(0, true), &Images::new());
        buffer.take(taken(50_000, true), &Images::new());
        buffer.take(taken(0, false), &Images::new());
        assert_eq!(
            buffer.entries().len(),
            3,
            "a copy is not the link"
        );
        buffer.take(taken(0, true), &Images::new());
        assert_eq!(buffer.entries().len(), 3);
        assert!(buffer.entries()[0].linked(), "moved to the front");
        assert!(buffer.entries()[0].mini.is_some(), "drawn small");
        (1..=10).for_each(|n| {
            buffer.take(taken(100_000 * n, false), &Images::new())
        });
        assert_eq!(buffer.entries().len(), SIZE, "the newest six");
        buffer.choose(2);
        assert_eq!(buffer.chosen().map(|(n, _)| n), Some(2), "chosen");
        buffer.choose(SIZE);
        assert_eq!(
            buffer.chosen().map(|(n, _)| n),
            Some(2),
            "none past the end"
        );
        buffer.take(taken(9_000_000, false), &Images::new());
        assert_eq!(
            buffer.chosen().map(|(n, _)| n),
            Some(0),
            "the newest"
        );
        buffer.take(taken(1_000_000, true), &Images::new());
        assert!(
            !buffer.forget(&[DocID::new([2; 16])]),
            "elsewhere"
        );
        assert_eq!(buffer.entries().len(), SIZE);
        assert!(buffer.forget(&[DocID::new([1; 16])]));
        let left = buffer.entries();
        assert_eq!(left.len(), SIZE - 1, "copies hold what they show");
        assert!(!left.iter().any(Entry::linked), "a link does not");
    }
}
