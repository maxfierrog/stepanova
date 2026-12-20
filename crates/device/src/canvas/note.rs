//! # Note Module
//!
//! A handwritten note: a document whose canvas root holds strokes, and the
//! undo history of the session as inverse edits. Every change returns the
//! area of the panel it touched, for repainting, and logs the edit it
//! applied, for the journal.

use std::collections::BTreeMap;
use std::mem;

use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;

use crate::canvas::ink;
use crate::canvas::ink::Shape;
use crate::canvas::viewport::Viewport;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::pixels::Pixels;

/* CONSTANTS */

const REACH: i32 = 22;

/* API STRUCTURES */

/// The open note.
#[derive(Debug)]
pub(crate) struct Note {
    shapes: BTreeMap<GlyphID, Shape>,
    undone: Vec<Edit>,
    done: Vec<Edit>,
    view: Viewport,
    log: Vec<Edit>,
    doc: Doc,
}

/* IMPLEMENTATIONS */

impl Default for Note {
    fn default() -> Self {
        Self::open(Doc::new(Body::Canvas))
    }
}

impl Note {
    /// The note held by `doc`, seen from its origin, with an empty history.
    pub(crate) fn open(doc: Doc) -> Self {
        let view = Viewport::default();
        Self {
            shapes: decode(&doc, &view),
            undone: Vec::new(),
            done: Vec::new(),
            log: Vec::new(),
            view,
            doc,
        }
    }

    /// Looks at the note from `view`.
    pub(crate) fn look(&mut self, view: Viewport) {
        self.shapes = decode(&self.doc, &view);
        self.view = view;
    }

    /// Where the note is seen from.
    pub(crate) fn view(&self) -> Viewport {
        self.view
    }

    /// Appends a finished stroke. Returns the area to repaint, which is
    /// empty unless the stroke must settle from its wet look.
    pub(crate) fn add(&mut self, stroke: Stroke) -> Area {
        let settles = ink::settles(stroke.paint);
        let id = GlyphID(self.doc.next());
        let edit = Edit::Insert {
            at: self.doc.kids(GlyphID::ROOT).len() as u32,
            tree: Tree::leaf(id, Body::Stroke(stroke)),
            parent: GlyphID::ROOT,
        };
        let area = self.record(edit);
        match settles {
            true => area,
            false => Area::default(),
        }
    }

    /// Erases every stroke near `at`. Returns the area to repaint.
    pub(crate) fn erase(&mut self, at: Point) -> Area {
        let gone: Vec<Edit> = self
            .shapes
            .iter()
            .filter(|(_, shape)| shape.near(at, REACH))
            .map(|(id, _)| Edit::Remove { id: *id })
            .collect();
        if gone.is_empty() {
            return Area::default();
        }
        self.record(Edit::Batch(gone))
    }

    /// Reverts the latest edit. Returns the area to repaint.
    pub(crate) fn undo(&mut self) -> Area {
        let Some(inverse) = self.done.pop() else {
            return Area::default();
        };
        let Some((area, again)) = self.run(&inverse) else {
            return Area::default();
        };
        self.undone.push(again);
        area
    }

    /// Reapplies the latest undone edit. Returns the area to repaint.
    pub(crate) fn redo(&mut self) -> Area {
        let Some(edit) = self.undone.pop() else {
            return Area::default();
        };
        let Some((area, inverse)) = self.run(&edit) else {
            return Area::default();
        };
        self.done.push(inverse);
        area
    }

    /// Stamps every stroke that meets the pixels' frame, in layer order.
    pub(crate) fn paint(&self, px: &mut Pixels) {
        let frame = px.frame();
        self.shapes()
            .filter(|shape| shape.bounds.meets(frame))
            .for_each(|shape| shape.paint(px));
    }

    /// The strokes, decoded, in layer order.
    pub(crate) fn shapes(&self) -> impl Iterator<Item = &Shape> + Clone + '_ {
        self.doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| self.shapes.get(id))
    }

    /// Takes the edits applied since the last call, in order.
    pub(crate) fn drain(&mut self) -> Vec<Edit> {
        mem::take(&mut self.log)
    }

    /// The document.
    pub(crate) fn doc(&self) -> &Doc {
        &self.doc
    }

    /// How many strokes the note holds.
    pub(crate) fn len(&self) -> usize {
        self.shapes.len()
    }
}

/* Utilities for Note */

impl Note {
    fn record(&mut self, edit: Edit) -> Area {
        let Some((area, inverse)) = self.run(&edit) else {
            return Area::default();
        };
        self.done.push(inverse);
        self.undone.clear();
        area
    }

    fn run(&mut self, edit: &Edit) -> Option<(Area, Edit)> {
        let inverse = self.doc.apply(edit).ok()?;
        self.log.push(edit.clone());
        Some((self.sync(edit), inverse))
    }

    fn sync(&mut self, edit: &Edit) -> Area {
        match edit {
            Edit::Insert { tree, .. } => self.show(tree),
            Edit::Remove { id } => self
                .shapes
                .remove(id)
                .map_or(Area::default(), |s| s.bounds),
            Edit::Batch(edits) => edits
                .iter()
                .map(|e| self.sync(e))
                .fold(Area::default(), Area::join),
        }
    }

    fn show(&mut self, tree: &Tree) -> Area {
        let Body::Stroke(stroke) = &tree.body else {
            return Area::default();
        };
        let shape = Shape::of(stroke, &self.view);
        let bounds = shape.bounds;
        self.shapes.insert(tree.id, shape);
        bounds
    }
}

fn decode(doc: &Doc, view: &Viewport) -> BTreeMap<GlyphID, Shape> {
    doc.kids(GlyphID::ROOT)
        .iter()
        .filter_map(|id| match doc.body(*id) {
            Some(Body::Stroke(s)) => Some((*id, Shape::of(s, view))),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::codec::seal;

    use crate::canvas::ink::Color;
    use crate::canvas::ink::Ink;
    use crate::canvas::ink::Mark;
    use crate::canvas::ink::Width;
    use crate::canvas::viewport::Viewport;

    fn black() -> Mark {
        Mark::ink(Width::Medium, Color::Black)
    }

    fn line(mark: Mark, from: (i32, i32), to: (i32, i32)) -> Stroke {
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(from.0, from.1), 0);
        ink.push(Point::new(to.0, to.1), 0);
        ink.glyph().unwrap()
    }

    #[test]
    fn erasing_removes_hit_strokes_and_reports_their_area() {
        let mut note = Note::default();
        note.add(line(black(), (0, 0), (100, 0)));
        note.add(line(black(), (0, 50), (100, 50)));
        note.add(line(black(), (0, 500), (100, 500)));
        let area = note.erase(Point::new(50, 2));
        assert_eq!(note.len(), 2);
        assert!(area.contains(Point::new(50, 0)));
        assert!(
            note.erase(Point::new(50, 400))
                .empty()
        );
    }

    #[test]
    fn undo_and_redo_restore_the_document_exactly() {
        let mut note = Note::default();
        let empty = seal(&note.doc().tree());
        note.add(line(black(), (0, 0), (100, 0)));
        note.add(line(black(), (0, 50), (100, 50)));
        let both = seal(&note.doc().tree());
        note.erase(Point::new(50, 0));
        assert_eq!(note.len(), 1);
        assert!(
            note.undo()
                .contains(Point::new(50, 0))
        );
        assert_eq!(seal(&note.doc().tree()), both);
        note.undo();
        note.undo();
        assert_eq!(seal(&note.doc().tree()), empty);
        note.redo();
        note.redo();
        note.redo();
        assert_eq!(note.len(), 1);
        assert!(note.redo().empty());
    }

    #[test]
    fn every_applied_edit_is_logged_and_replays() {
        let mut note = Note::default();
        note.add(line(black(), (0, 0), (100, 0)));
        note.erase(Point::new(50, 0));
        note.undo();
        let edits = note.drain();
        assert_eq!(edits.len(), 3);
        assert!(note.drain().is_empty());
        let mut replay = Doc::new(Body::Canvas);
        edits
            .iter()
            .for_each(|e| drop(replay.apply(e).unwrap()));
        assert_eq!(seal(&replay.tree()), seal(&note.doc().tree()));
    }

    #[test]
    fn only_highlights_settle() {
        let mut note = Note::default();
        let mark = line(Mark::highlight(), (10, 10), (20, 10));
        assert!(!note.add(mark).empty());
        assert!(
            note.add(line(black(), (0, 0), (1, 1)))
                .empty()
        );
    }
}
