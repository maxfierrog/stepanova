//! # Agent Module
//!
//! A session's question as the model reads it. The conversation is the
//! session's turns up to the one asked, in order: each question the user
//! wrote is a picture of what it holds (its strokes, and what its portals
//! hold, drawn where they sit), and each reply is the Markdown it was made
//! from. The cut of the turn asked carries the model parameters.

use stepanova_core::geom::Place;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::Hash;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::session::beneath;
use tiny_skia::Pixmap;

use crate::ink::Dab;
use crate::ink::Mark;
use crate::ink::pictures;

/* CONSTANTS */

/// What the model is told of where it is.
pub const SYSTEM: &str = "You answer questions handwritten on an e-paper \
    tablet. Each question is a picture of the page the user wrote: read \
    the handwriting, and anything pasted into it, as they would. Answer \
    in Markdown, with LaTeX math between $ signs, or $$ for a formula set \
    apart. Headings, lists, quotes, code, simple tables and emphasis show; \
    anything else does not.";

/// What stands for a question that holds nothing.
const BLANK: &str = "(The page is blank.)";

/* TYPE ALIASES */

/// Decodes the image stored under a name, if it can.
pub type Images<'a> = &'a dyn Fn(&Hash) -> Option<Pixmap>;

/// Reads the question stored under a context, if it is.
pub type Stored<'a> = &'a dyn Fn(&Hash) -> Option<Vec<Part>>;

/* ENUMERATIONS */

/// Who said something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// The model.
    Agent,
    /// The user.
    User,
}

/// A part of what was said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// A PNG picture.
    Image(Vec<u8>),
    /// Text.
    Text(String),
}

/* API STRUCTURES */

/// One turn of the conversation, as the model reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// What was said.
    pub parts: Vec<Part>,
    /// Who said it.
    pub speaker: Speaker,
}

/// A question for the model: the conversation up to it, and how to ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The conversation, oldest first, the question last.
    pub turns: Vec<Said>,
    /// The model parameters.
    pub params: Params,
}

/* IMPLEMENTATIONS */

/// The question turn `turn` of session `doc` asks: the conversation up to
/// it, each question answered before as `stored` holds it under its
/// context, if it does, and otherwise drawn, its images decoded by
/// `image`; nothing unless the turn is a question cut or sent.
pub fn prompt(
    doc: &Doc,
    turn: GlyphID,
    (image, stored): (Images, Stored),
) -> Option<Prompt> {
    let params = match doc.turn(turn)? {
        Turn::Ask(Stage::Pending { cut, .. } | Stage::Cut(cut)) => cut.params,
        Turn::Ask(Stage::Answered { .. } | Stage::Open) => return None,
        Turn::Reply { .. } => return None,
    };
    let turns = doc.kids(GlyphID::ROOT);
    let at = turns
        .iter()
        .position(|id| *id == turn)?;
    let turns = turns[..=at]
        .iter()
        .filter_map(|id| {
            let kept = match doc.turn(*id)? {
                Turn::Ask(Stage::Answered { context, .. }) => stored(context),
                Turn::Ask(_) | Turn::Reply { .. } => None,
            };
            let speaker = Speaker::User;
            match kept {
                Some(parts) => Some(Said { parts, speaker }),
                None => said(doc, *id, image),
            }
        })
        .collect();
    Some(Prompt { turns, params })
}

/// Turn `id` of `doc`, as the model reads it.
fn said(doc: &Doc, id: GlyphID, image: Images) -> Option<Said> {
    let reply = |kid: &GlyphID| match doc.body(*kid) {
        Some(Body::Reply(reply)) => Some(reply.source.clone()),
        _ => None,
    };
    let (speaker, parts) = match doc.turn(id)? {
        Turn::Reply { .. } => {
            let source = doc
                .kids(id)
                .iter()
                .find_map(reply)
                .filter(|source| !source.trim().is_empty())?;
            (Speaker::Agent, vec![Part::Text(source)])
        },
        Turn::Ask(stage) => {
            let marks = asked(doc, (id, stage), image);
            let drawn: Vec<Part> = pictures(&marks)
                .into_iter()
                .map(Part::Image)
                .collect();
            let parts = match drawn.is_empty() {
                true => vec![Part::Text(BLANK.into())],
                false => drawn,
            };
            (Speaker::User, parts)
        },
    };
    Some(Said { parts, speaker })
}

/// What question `id` of `doc`, at `stage`, shows above its cut: what lies
/// wholly below the line is not part of the question.
fn asked(
    doc: &Doc,
    (id, stage): (GlyphID, &Stage),
    image: Images,
) -> Vec<Mark> {
    let line = match stage {
        Stage::Answered { cut, .. } | Stage::Pending { cut, .. } => {
            Some(&cut.line)
        },
        Stage::Cut(cut) => Some(&cut.line),
        Stage::Open => None,
    };
    doc.kids(id)
        .iter()
        .filter(|kid| line.is_none_or(|line| !beneath(doc, **kid, line)))
        .flat_map(|kid| mark(doc, *kid, (&[], None), image))
        .collect()
}

/// What the kids of glyph `id` of `doc` show, in the space `chain` takes
/// them to (the places of the portals they are in, innermost first), their
/// images cut to `mask`, the mask of the portal holding them, if any.
fn marks(
    doc: &Doc,
    id: GlyphID,
    (chain, mask): (&[Place], Option<&Shape>),
    image: Images,
) -> Vec<Mark> {
    doc.kids(id)
        .iter()
        .flat_map(|kid| mark(doc, *kid, (chain, mask), image))
        .collect()
}

/// What glyph `id` of `doc` shows, taken out through `chain`, an image cut
/// to `mask`, the mask of the portal holding it, as the device shows it:
/// a portal's mask cuts its images, never its ink.
fn mark(
    doc: &Doc,
    id: GlyphID,
    (chain, mask): (&[Place], Option<&Shape>),
    image: Images,
) -> Vec<Mark> {
    let place = doc
        .place(id)
        .unwrap_or(Place::IDENTITY);
    let outer: Vec<Place> = [place]
        .into_iter()
        .chain(chain.iter().copied())
        .collect();
    match doc.body(id) {
        Some(Body::Stroke(stroke)) => vec![Mark::Ink(dabs(stroke, &outer))],
        Some(Body::Raster(raster)) => {
            let corner = Point::new(raster.width, raster.height);
            let area = Rect {
                min: through(Point::new(Sp(0), Sp(0)), &outer),
                max: through(corner, &outer),
            };
            let mask = mask.map(|shape| {
                corners(shape)
                    .into_iter()
                    .map(|point| through(point, chain))
                    .collect()
            });
            let pixels = image(&raster.png);
            pixels
                .map(|pixels| Mark::Image { pixels, area, mask })
                .into_iter()
                .collect()
        },
        Some(Body::Portal(portal)) => {
            marks(doc, id, (&outer, portal.mask.first()), image)
        },
        Some(Body::Snap) => marks(doc, id, (&outer, mask), image),
        _ => Vec::new(),
    }
}

/// The outline of `shape`: a lasso's points, or a rectangle's corners.
fn corners(shape: &Shape) -> Vec<Point> {
    match shape {
        Shape::Rect(rect) => vec![
            rect.min,
            Point::new(rect.max.x, rect.min.y),
            rect.max,
            Point::new(rect.min.x, rect.max.y),
        ],
        Shape::Lasso(points) => points.clone(),
    }
}

/// The spots of `stroke`, taken out through `chain`, each with the width
/// its pressure gives it there: twice the radius the brush gives it.
fn dabs(stroke: &Stroke, chain: &[Place]) -> Vec<Dab> {
    let (num, den) = chain
        .iter()
        .map(Place::scale)
        .fold((1i128, 1i128), |(n, d), (num, den)| {
            (n * i128::from(num), d * i128::from(den))
        });
    let (min, max) = (stroke.brush.min.0, stroke.brush.max.0);
    stroke
        .spots()
        .map(|spot| {
            let radius = min + (max - min) * i64::from(spot.pressure) / 65_535;
            let pressed = 2 * radius;
            let width = (i128::from(pressed) * num / den.max(1)) as i64;
            (through(spot.at, chain), Sp(width))
        })
        .collect()
}

/// `point` taken out through each place of `chain` in turn.
fn through(point: Point, chain: &[Place]) -> Point {
    chain
        .iter()
        .fold(point, |at, place| place.apply(at))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Arc;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Tree;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Session;
    use stepanova_core::session::Tier;
    use stepanova_core::session::Turn;

    fn ink(from: (i64, i64), to: (i64, i64)) -> Body {
        let spots = [from, to].map(|(x, y)| Spot {
            at: Point::new(Sp(x << 16), Sp(y << 16)),
            pressure: 30_000,
        });
        let brush = Brush {
            version: 1,
            min: Sp(1 << 16),
            max: Sp(3 << 16),
        };
        let paint = Paint { tone: 0, color: 0 };
        Body::Stroke(Stroke::new(brush, paint, &spots).unwrap())
    }

    fn turn(turn: Turn) -> Body {
        Body::Turn(Box::new(turn))
    }

    #[test]
    fn the_model_reads_each_question_as_a_picture_and_each_reply_as_text() {
        let session = Session {
            width: Sp(500 << 16),
        };
        let mut doc = Doc::new(Body::Session(session));
        let params = Params {
            effort: Effort::Low,
            tier: Tier::Fast,
        };
        let cut = Cut {
            line: vec![
                Point::new(Sp(0), Sp(900 << 16)),
                Point::new(Sp(500 << 16), Sp(900 << 16)),
            ],
            params,
        };
        let answered = Stage::Answered {
            context: Hash::of(b"context"),
            cut: cut.clone(),
        };
        let reply = Body::Reply(Arc::new(Reply {
            blocks: Vec::new(),
            source: "Four.".into(),
        }));
        let leaf = |id, body| Tree::leaf(GlyphID(id), body);
        let turns = [
            Tree {
                kids: vec![leaf(2, ink((10, 10), (90, 40)))],
                ..leaf(1, turn(Turn::Ask(answered.clone())))
            },
            Tree {
                kids: vec![leaf(4, reply)],
                ..leaf(
                    3,
                    turn(Turn::Reply {
                        label: "Fast".into(),
                    }),
                )
            },
            Tree {
                kids: vec![leaf(6, ink((10, 10), (200, 300)))],
                ..leaf(5, turn(Turn::Ask(Stage::Cut(cut))))
            },
        ];
        turns
            .into_iter()
            .enumerate()
            .for_each(|(at, tree)| {
                let parent = GlyphID::ROOT;
                let at = at as u32;
                doc.apply(&Edit::Insert { parent, tree, at })
                    .unwrap();
            });
        let none = |_: &Hash| None;
        let nothing = |_: &Hash| None;
        let asked = prompt(&doc, GlyphID(5), (&none, &nothing)).unwrap();
        assert_eq!(asked.params, params);
        let speakers: Vec<Speaker> = asked
            .turns
            .iter()
            .map(|said| said.speaker)
            .collect();
        assert_eq!(
            speakers,
            [Speaker::User, Speaker::Agent, Speaker::User]
        );
        assert_eq!(asked.turns[1].parts, [Part::Text("Four.".into())]);
        let Part::Image(png) = &asked.turns[2].parts[0] else {
            panic!("a picture");
        };
        let drawn = Pixmap::decode_png(png).unwrap();
        assert!(
            drawn.height() > drawn.width(),
            "as tall as the stroke"
        );
        assert!(
            prompt(&doc, GlyphID(1), (&none, &nothing)).is_none(),
            "answered"
        );
        let kept = |context: &Hash| {
            let named = *context == Hash::of(b"context");
            named.then(|| vec![Part::Text("As it was read.".into())])
        };
        let replayed = prompt(&doc, GlyphID(5), (&none, &kept)).unwrap();
        assert_eq!(
            replayed.turns[0].parts,
            [Part::Text("As it was read.".into())],
            "an answered question as stored, not drawn again"
        );
    }
}
