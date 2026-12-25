//! # Leaf Module
//!
//! A document as it shows: what is on it, in the order it is painted.

use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Paint;

use crate::geom::Area;

/* STRUCTURES */

/// A piece, or none, in the order a note is painted, and the loose ink laid
/// over it: highlights, then the rest.
#[derive(Debug, Default)]
struct Tier {
    under: Vec<GlyphID>,
    piece: Vec<GlyphID>,
    over: Vec<GlyphID>,
    area: Area,
}

/* IMPLEMENTATIONS */

/// What portal `id` of `doc` holds, in layer order: its snap's glyphs, then
/// its annotations.
pub fn held(doc: &Doc, id: GlyphID) -> Vec<GlyphID> {
    doc.kids(id)
        .iter()
        .flat_map(|kid| match doc.body(*kid) {
            Some(Body::Snap) => doc.kids(*kid).to_vec(),
            _ => vec![*kid],
        })
        .collect()
}

/// Glyphs `ids` of `doc` and what they hold, in the order they are painted,
/// each covering `area` of the panel. What is pasted is whole: its images,
/// highlights and ink cover what was laid before it, and what is laid on it
/// covers them. A highlight lies under loose ink, whichever was laid first,
/// but over the pieces it was laid on.
pub fn stacked(
    doc: &Doc,
    ids: &[GlyphID],
    area: &dyn Fn(GlyphID) -> Option<Area>,
) -> Vec<GlyphID> {
    let cover = |piece: Vec<GlyphID>| Tier {
        area: piece
            .iter()
            .filter_map(|id| area(*id))
            .fold(Area::default(), Area::join),
        piece,
        ..Tier::default()
    };
    let ground = vec![Tier::default()];
    let tiers = ids
        .iter()
        .fold(ground, |mut tiers, id| {
            let paint = match doc.body(*id) {
                Some(Body::Highlight(highlight)) => Some(highlight.paint),
                Some(Body::Stroke(stroke)) => Some(stroke.paint),
                Some(Body::Portal(_)) => {
                    let mut piece = stacked(doc, &held(doc, *id), area);
                    piece.push(*id);
                    tiers.push(cover(piece));
                    None
                },
                Some(Body::Raster(_)) => {
                    tiers.push(cover(vec![*id]));
                    None
                },
                _ => None,
            };
            let last = tiers.len() - 1;
            match paint.map(Paint::under) {
                Some(true) => {
                    let laid = area(*id).unwrap_or_default();
                    let on = tiers
                        .iter()
                        .rposition(|tier| tier.area.meets(laid));
                    tiers[on.unwrap_or(0)]
                        .under
                        .push(*id);
                },
                Some(false) => tiers[last].over.push(*id),
                None => {},
            }
            tiers
        });
    tiers
        .into_iter()
        .flat_map(|tier| [tier.piece, tier.under, tier.over])
        .flatten()
        .collect()
}
