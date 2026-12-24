//! # Pick Module
//!
//! What a tap with the lasso or the rectangle picks: the whole of what is
//! under it, the smallest thing first. A tap again where the last one was
//! picks what holds that, and so on, and after the largest, the smallest
//! again: a stroke, the drawing it is part of, the note; something pasted,
//! the page, the book; a highlight, the answer, the session; in an EPUB, a
//! highlight, the paragraph, the book. A tap where there is nothing but paper
//! lets go of what is chosen, or, with nothing chosen, picks the paper.

use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_ui::geom::Point;

use std::iter;

use crate::canvas::selection::Kind;
use crate::canvas::selection::Selection;
use crate::canvas::selection::Whole;
use crate::canvas::sheet::Sheet;

/* CONSTANTS */

/// How near a stroke a tap picks it, in pixels.
const REACH: i32 = 18;
/// How near the last tap one climbs from what that picked, in pixels.
const AGAIN: f64 = 45.0;

/* IMPLEMENTATIONS */

/// What a tap at `at` chooses on `sheet`, with what is chosen now; nothing
/// if it lets go.
pub(super) fn tapped(sheet: &Sheet, at: Point) -> Option<Selection> {
    let mut rungs = ladder(sheet, at);
    let chosen = sheet.chosen.as_ref();
    let last = chosen
        .and_then(|chosen| chosen.whole.as_ref())
        .filter(|last| {
            sheet
                .note
                .view()
                .px(last.at)
                .gap(at)
                <= AGAIN
        });
    let n = match (last, chosen) {
        (Some(last), _) => rungs
            .iter()
            .filter_map(|rung| rung.whole.as_ref())
            .position(|rung| (rung.kind, rung.id) == (last.kind, last.id))
            .map_or(0, |n| (n + 1) % rungs.len()),
        (None, Some(_)) => {
            let paper = rungs
                .first()
                .and_then(|rung| rung.whole.as_ref())
                .is_none_or(|rung| rung.kind.paper());
            if paper {
                return None;
            }
            0
        },
        (None, None) => 0,
    };
    (n < rungs.len()).then(|| rungs.swap_remove(n))
}

/// All a tap at `at` on `sheet` may pick, each held by the next.
fn ladder(sheet: &Sheet, at: Point) -> Vec<Selection> {
    let note = sheet.shown();
    let doc = note.doc();
    let hit = note
        .hit(at, REACH)
        .or_else(|| sheet.marked(at));
    let spot = sheet.note.view().sp(at);
    let page = note
        .layout()
        .and_then(|layout| layout.under(spot))
        .map(|(id, _)| id)
        .filter(|_| !sheet.flows());
    let drawing = |id: GlyphID| {
        let cluster = match doc.body(id) {
            Some(Body::Stroke(_)) => note.cluster(id),
            _ => Vec::new(),
        };
        (cluster.len() > 1).then_some((Kind::Drawing, id, cluster))
    };
    let small = hit
        .into_iter()
        .filter_map(|id| Some((kind(doc, id)?, id, vec![id])))
        .chain(hit.and_then(drawing));
    let paper = page
        .into_iter()
        .map(|id| (Kind::Page, id))
        .chain(iter::once((Kind::Document, GlyphID::ROOT)))
        .map(|(kind, id)| (kind, id, taken(doc, id)));
    let mut rungs: Vec<Selection> = small
        .chain(paper)
        .filter_map(|(kind, id, glyphs)| {
            let rect = match kind.paper() {
                true => sheet.outline(id),
                false => glyphs
                    .iter()
                    .filter_map(|id| sheet.outline(*id))
                    .reduce(Rect::join),
            }?;
            let owner = match kind {
                Kind::Page | Kind::Document => id,
                _ => doc.up(id)?,
            };
            Some(Selection {
                whole: Some(Whole { at: spot, kind, id }),
                shape: Shape::Rect(rect),
                passage: None,
                glyphs,
                owner,
            })
        })
        .collect();
    if let Some(paragraph) = sheet.paragraph(spot) {
        rungs.insert(rungs.len().saturating_sub(1), paragraph);
    }
    rungs
}

/// What glyph `id` of `doc` is, if a tap picks its like.
fn kind(doc: &Doc, id: GlyphID) -> Option<Kind> {
    match doc.body(id)? {
        Body::Highlight(_) => Some(Kind::Highlight),
        Body::Portal(_) => Some(Kind::Pasted),
        Body::Stroke(_) => Some(Kind::Stroke),
        _ => None,
    }
}

/// The ink and the pasted things glyph `id` of `doc` holds: what a copy of
/// all of it takes.
fn taken(doc: &Doc, id: GlyphID) -> Vec<GlyphID> {
    doc.kids(id)
        .iter()
        .filter(|kid| {
            let body = doc.body(**kid);
            matches!(body, Some(Body::Stroke(_) | Body::Portal(_)))
        })
        .copied()
        .collect()
}
