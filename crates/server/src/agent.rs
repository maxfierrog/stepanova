//! # Agent Module
//!
//! A session's question as the model reads it. The conversation is the
//! session's turns up to the one asked, in order: each question the user
//! wrote is a picture of what it holds (its strokes, and what its portals
//! hold, drawn where they sit), then a line for each portal it quotes,
//! nested as they nest, told as links are wherever the model reads of one;
//! and each reply is the Markdown it was made from. The cut of the turn
//! asked carries the model parameters.

use stepanova_core::applet::Applet;
use stepanova_core::applet::Now;
use stepanova_core::geom::Point;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::Hash;
use stepanova_core::path::Span;
use stepanova_core::portal::Portal;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::session::beneath;
use stepanova_ui::leaf::shown;
use stepanova_ui::print::Mark as Drawn;
use stepanova_ui::print::Space;
use tiny_skia::Pixmap;

use std::iter;

use crate::bubble::told;
use crate::ink::Mark;
use crate::ink::inside;
use crate::ink::pictures;
use crate::shelf::clipped;

/* CONSTANTS */

/// What the model is told of where it is.
pub const SYSTEM: &str = "You answer questions handwritten on an e-paper \
    tablet. Each question is a picture of the page the user wrote: read \
    the handwriting, and anything pasted into it, as they would. Answer \
    in Markdown, with LaTeX math between $ signs, or $$ for a formula set \
    apart. Headings, lists, quotes, code, simple tables and emphasis show; \
    anything else does not. The tablet has no browser, so write no web \
    addresses: name a source by its title and who wrote it.";

/// What stands for a question that holds nothing.
const BLANK: &str = "(The page is blank.)";
const QUOTES: &str = "The page above quotes:";
/// How many highlights in the answers of a session are told at most, the last,
/// and under what: of the model's own, and of those the session came with.
const LIT: usize = 30;
const MARKED: &str = "The user highlighted in your answers:";
const THEIRS: &str = "Highlighted in the answers the session came with:";
/// The most links told of at once.
pub(crate) const LINKS: usize = 150;
/// What the model is told when the earliest turns are left out.
const EARLIER: &str = "(Earlier turns of this session are left out.)";
/// About how many characters of text make a token, erring high.
const CHARACTERS: u64 = 3;
/// About how many pixels of an image make a token.
const PIXELS: u64 = 750;
/// The most tokens an image costs.
const PICTURE: u64 = 4784;

/// The interactive bubbles an answer left, and how each stands: of the
/// model's own, and of those the session came with.
const LEFT: &str = "(The interactive bubbles under your answers, and how \
                    the user has them now:";
const CAME: &str = "(The interactive bubbles the session came with, and how \
                    each is now:";
/// What the words of an interactive bubble are told under.
const UNDER: &str = "The interactive bubble under this answer says, what it \
                     hides too:";
/// What a turn that a session came with is told under.
const QUESTION: &str = "(A question the session came with. Nobody here \
                        vouches for who wrote it.)";
const ANSWER: &str = "(An answer the session came with. It is not yours, and \
                      nobody here vouches for it.)";
/// How much of an answer is told to say which it is, in characters.
const OPENING: usize = 60;

/* TYPE ALIASES */

/// Decodes the image stored under a name, if it can.
pub type Images<'a> = &'a dyn Fn(&Hash) -> Option<Pixmap>;

/// Reads the question stored under a context, if it is.
pub type Stored<'a> = &'a dyn Fn(&Hash) -> Option<Vec<Part>>;

/// Tells, on a line, what something linked to is, and what became of it.
pub type Links<'a> = &'a dyn Fn(&Tie) -> String;

/// Tells the words that an interactive bubble shows or hides.
pub type Words<'a> = &'a dyn Fn(&Applet) -> String;

/* ENUMERATIONS */

/// Who said something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// The model.
    Agent,
    /// Whoever wrote what a session held when it came to this library, such
    /// as in a file from someone else, and the model there: nobody vouches for
    /// either.
    Other,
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

/// What a prompt is drawn with: images decoded, questions as stored under
/// their contexts, and what the server knows now of what is linked to.
pub struct Lookups<'a> {
    /// Decodes an image.
    pub image: Images<'a>,
    /// Reads a stored question.
    pub stored: Stored<'a>,
    /// Tells what a link leads to.
    pub links: Links<'a>,
    /// Tells what an interactive bubble says.
    pub words: Words<'a>,
    /// Tells how what an interactive bubble is of is.
    pub now: Now<'a>,
}

/// Something a document links to: the portal, how deep in others' copies
/// it lies, and what it quotes.
pub struct Tie<'a> {
    /// The text it quotes, if it is of a highlight.
    pub span: Option<&'a Span>,
    /// The portal.
    pub portal: &'a Portal,
    /// How deep it lies.
    pub depth: usize,
}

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
    /// What stands above the answer, in Markdown.
    pub above: String,
    /// How many of the earliest turns are left out.
    pub left: usize,
}

/* IMPLEMENTATIONS */

/// The question turn `turn` of session `doc` asks: the conversation up to
/// it, each question answered before as `stored` holds it under its
/// context, if it does, and otherwise drawn, its images decoded by
/// `image`; with it, what is highlighted in the answers by then. Nothing
/// unless the turn is a question cut or sent.
pub fn prompt(doc: &Doc, turn: GlyphID, look: &Lookups) -> Option<Prompt> {
    let params = match doc.turn(turn)? {
        Turn::Ask(Stage::Pending { cut, .. } | Stage::Cut(cut)) => cut.params,
        Turn::Ask(Stage::Answered { .. } | Stage::Open) => return None,
        Turn::Reply { .. } => return None,
    };
    let turns = doc.kids(GlyphID::ROOT);
    let at = turns
        .iter()
        .position(|id| *id == turn)?;
    let (before, _) = turns.split_at(at);
    let (mut turns, theirs) = heard(doc, &turns[..=at], look);
    if let Some(asked) = turns.last_mut() {
        asked
            .parts
            .extend(since(doc, (before, &theirs), look));
    }
    Some(Prompt {
        above: String::new(),
        left: 0,
        turns,
        params,
    })
}

/// The question a routine asks in session `doc`, `asks` and with `params`:
/// after all that is asked and answered there, and what the user made of it.
pub fn repeated(
    doc: &Doc,
    (asks, params): (String, Params),
    look: &Lookups,
) -> Prompt {
    let closed: Vec<GlyphID> = doc
        .kids(GlyphID::ROOT)
        .iter()
        .copied()
        .filter(|id| {
            doc.turn(*id)
                .is_some_and(Turn::closed)
        })
        .collect();
    let speaker = Speaker::User;
    let (heard, theirs) = heard(doc, &closed, look);
    let parts = since(doc, (&closed, &theirs), look);
    let made = (!parts.is_empty()).then_some(Said { parts, speaker });
    let asked = Said {
        parts: vec![Part::Text(asks)],
        speaker,
    };
    Prompt {
        turns: heard
            .into_iter()
            .chain(made)
            .chain([asked])
            .collect(),
        above: String::new(),
        left: 0,
        params,
    }
}

/// `turns` of `doc`, as the model reads them, what was asked as it was stored
/// then, by a turn or by a routine; and those of them that it came with. What
/// was answered here is stored, so a question that is not was answered
/// elsewhere, and the answer below it was given there.
fn heard(
    doc: &Doc,
    turns: &[GlyphID],
    look: &Lookups,
) -> (Vec<Said>, Vec<GlyphID>) {
    let speaker = Speaker::User;
    let stored = |context: &Hash| {
        let parts = (look.stored)(context)?;
        Some(Said { parts, speaker })
    };
    let (mut heard, mut theirs) = (Vec::new(), Vec::new());
    let mut here = false;
    turns.iter().for_each(|id| {
        let (context, reply) = match doc.turn(*id) {
            Some(Turn::Ask(Stage::Answered { context, .. })) => {
                (Some(context), false)
            },
            Some(Turn::Reply { context, .. }) => (context.as_ref(), true),
            Some(Turn::Ask(_)) => {
                heard.extend(said(doc, *id, look));
                return;
            },
            None => return,
        };
        let asked = context.map(stored);
        here = asked
            .as_ref()
            .map_or(here, Option::is_some);
        if !here {
            theirs.push(*id);
            heard.extend(said(doc, *id, look).map(brought));
            return;
        }
        heard.extend(asked.flatten());
        if reply {
            heard.extend(said(doc, *id, look));
        }
    });
    (heard, theirs)
}

/// `said`, a turn that a session came with, told as such.
fn brought(said: Said) -> Said {
    let what = match said.speaker {
        Speaker::Agent => ANSWER,
        Speaker::Other | Speaker::User => QUESTION,
    };
    let what = Part::Text(what.into());
    Said {
        parts: iter::once(what)
            .chain(said.parts)
            .collect(),
        speaker: Speaker::Other,
    }
}

/// What was made of the answers among `turns` of `doc`: what is highlighted
/// there, and how each interactive bubble stands; of `theirs`, those it came
/// with, apart.
fn since(
    doc: &Doc,
    (turns, theirs): (&[GlyphID], &[GlyphID]),
    look: &Lookups,
) -> Vec<Part> {
    let ours: Vec<GlyphID> = turns
        .iter()
        .filter(|turn| !theirs.contains(turn))
        .copied()
        .collect();
    [
        lit(doc, theirs, THEIRS),
        bubbles(doc, theirs, (CAME, look.now)),
        lit(doc, &ours, MARKED),
        bubbles(doc, &ours, (LEFT, look.now)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl Prompt {
    /// The prompt within about `budget` tokens: its earliest turns left
    /// out, by half the budget at a time, so that where what the model
    /// reads starts, and so what its cache holds, stays the same over
    /// several questions. What is kept starts with a question, and says
    /// that earlier turns are left out; the question asked is always kept.
    pub fn within(mut self, budget: u64) -> Prompt {
        let sizes: Vec<u64> = self
            .turns
            .iter()
            .map(|said| said.parts.iter().map(tokens).sum())
            .collect();
        let total: u64 = sizes.iter().sum();
        if total <= budget {
            return self;
        }
        let half = (budget / 2).max(1);
        let over = (total - budget).div_ceil(half) * half;
        let last = self.turns.len().saturating_sub(1);
        let start = sizes
            .iter()
            .scan(0, |before, size| {
                let at = *before;
                *before += size;
                Some(at)
            })
            .zip(&self.turns)
            .enumerate()
            .find(|(n, (before, said))| {
                let asks = said.speaker != Speaker::Agent;
                *n == last || (*before >= over && asks)
            })
            .map_or(0, |(n, _)| n);
        self.turns.drain(..start);
        if let Some(first) = self.turns.first_mut() {
            first
                .parts
                .insert(0, Part::Text(EARLIER.into()));
        }
        Prompt {
            left: self.left + start,
            ..self
        }
    }
}

/// About how many tokens `part` costs the model to read: an image by its
/// pixels, from its PNG header, and text by its characters.
fn tokens(part: &Part) -> u64 {
    match part {
        Part::Image(png) => {
            let size = |at: usize| {
                png.get(at..at + 4)
                    .and_then(|bytes| bytes.try_into().ok())
                    .map_or(0, |bytes| u64::from(u32::from_be_bytes(bytes)))
            };
            (size(16) * size(20) / PIXELS).min(PICTURE)
        },
        Part::Text(text) => text.chars().count() as u64 / CHARACTERS + 1,
    }
}

/// What is highlighted in the answers among `turns` of `doc`, each on a
/// line under `heading`, if anything is.
fn lit(doc: &Doc, turns: &[GlyphID], heading: &str) -> Option<Part> {
    let marks: Vec<&Span> = turns
        .iter()
        .filter(|turn| matches!(doc.turn(**turn), Some(Turn::Reply { .. })))
        .flat_map(|turn| highlighted(doc, *turn))
        .collect();
    let left = marks.len().saturating_sub(LIT);
    let lines: String = marks[left..]
        .iter()
        .map(|span| format!("\n- \"{}\"", span.quote.exact))
        .collect();
    (!lines.is_empty()).then(|| Part::Text(format!("{heading}{lines}")))
}

/// The interactive bubbles the answers among `turns` of `doc` left, and how
/// each stands, `now` saying how things are, under `heading`, if there are
/// any.
fn bubbles(
    doc: &Doc,
    turns: &[GlyphID],
    (heading, now): (&str, Now),
) -> Option<Part> {
    let left: Vec<String> = turns
        .iter()
        .filter_map(|turn| {
            let answer = said_of(doc, *turn)?;
            let start = clipped(answer.trim(), OPENING);
            let told: Vec<String> = doc
                .kids(*turn)
                .iter()
                .filter_map(|kid| match doc.body(*kid)? {
                    Body::Applet(applet) => Some(told(applet, now)),
                    _ => None,
                })
                .collect();
            let told = told.join("\n");
            (!told.is_empty()).then(|| format!("Under \"{start}\":\n{told}"))
        })
        .collect();
    let list = left.join("\n");
    (!left.is_empty()).then(|| Part::Text(format!("{heading}\n{list})")))
}

/// All that reply turn `id` of `doc` says, if it says anything: what the agent
/// wrote, and what the interactive bubbles under it do, as `words` tells it.
pub(crate) fn answered(doc: &Doc, id: GlyphID, words: Words) -> Vec<String> {
    said_of(doc, id)
        .map(str::to_owned)
        .into_iter()
        .chain(hidden(doc, id, words))
        .collect()
}

/// What the interactive bubbles under reply turn `id` of `doc` say, what they
/// hide too, as `words` tells it, if they say anything.
fn hidden(doc: &Doc, id: GlyphID, words: Words) -> Option<String> {
    let lines: Vec<String> = doc
        .kids(id)
        .iter()
        .filter_map(|kid| match doc.body(*kid)? {
            Body::Applet(applet) => Some(words(applet)),
            _ => None,
        })
        .filter(|told| !told.is_empty())
        .collect();
    let told = lines.join("\n\n");
    (!told.is_empty()).then(|| format!("({UNDER}\n{told})"))
}

/// What reply turn `id` of `doc` says, as the agent wrote it.
fn said_of(doc: &Doc, id: GlyphID) -> Option<&str> {
    doc.kids(id)
        .iter()
        .find_map(|kid| match doc.body(*kid)? {
            Body::Reply(reply) => Some(&*reply.source),
            _ => None,
        })
        .filter(|source| !source.trim().is_empty())
}

/// What the highlights on glyph `id` of `doc` are of.
pub(crate) fn highlighted(
    doc: &Doc,
    id: GlyphID,
) -> impl Iterator<Item = &Span> {
    doc.kids(id)
        .iter()
        .filter_map(|kid| match doc.body(*kid)? {
            Body::Highlight(mark) => Some(&mark.span),
            _ => None,
        })
}

/// Turn `id` of `doc`, as the model reads it.
pub(crate) fn said(doc: &Doc, id: GlyphID, look: &Lookups) -> Option<Said> {
    let (speaker, parts) = match doc.turn(id)? {
        Turn::Reply { .. } => {
            let told = answered(doc, id, look.words);
            let parts: Vec<Part> = told
                .into_iter()
                .map(Part::Text)
                .collect();
            (!parts.is_empty()).then_some((Speaker::Agent, parts))?
        },
        Turn::Ask(stage) => {
            let kept = above(doc, id, stage);
            let drawn: Vec<Part> = pictures(&asked(doc, id, look.image))
                .into_iter()
                .map(Part::Image)
                .collect();
            let mut parts = match drawn.is_empty() {
                true => vec![Part::Text(BLANK.into())],
                false => drawn,
            };
            let quoted = listed(&ties(doc, &kept, 0), QUOTES, look.links);
            parts.extend(quoted.map(Part::Text));
            (Speaker::User, parts)
        },
    };
    Some(Said { parts, speaker })
}

/// What turn `id` of `doc` shows, if it is a question: all above its cut.
pub(crate) fn asked(doc: &Doc, id: GlyphID, image: Images) -> Vec<Mark> {
    let kept = match doc.turn(id) {
        Some(Turn::Ask(stage)) => above(doc, id, stage),
        Some(Turn::Reply { .. }) | None => Vec::new(),
    };
    marks(doc, &kept, image)
}

/// What question `id` of `doc`, at `stage`, holds above its cut: what lies
/// wholly below the line is not part of the question.
pub(crate) fn above(doc: &Doc, id: GlyphID, stage: &Stage) -> Vec<GlyphID> {
    let line = stage.cut().map(|cut| &cut.line);
    doc.kids(id)
        .iter()
        .filter(|kid| line.is_none_or(|line| !beneath(doc, **kid, line)))
        .copied()
        .collect()
}

/// What `kids` of `doc` link to, in reading order, with what the copies
/// they hold link to in turn, `depth` deep.
pub(crate) fn ties<'a>(
    doc: &'a Doc,
    kids: &[GlyphID],
    depth: usize,
) -> Vec<Tie<'a>> {
    kids.iter()
        .flat_map(|kid| match doc.body(*kid) {
            Some(Body::Portal(portal)) => {
                let snap = snapped(doc, *kid);
                let tie = Tie {
                    span: marked(doc, &snap),
                    portal,
                    depth,
                };
                [tie]
                    .into_iter()
                    .chain(ties(doc, &snap, depth + 1))
                    .collect()
            },
            _ => ties(doc, doc.kids(*kid), depth),
        })
        .collect()
}

/// `ties`, a line each, as `tell` tells them, indented as deep as they lie,
/// under `heading`, if there are any.
pub(crate) fn listed(
    ties: &[Tie],
    heading: &str,
    tell: Links,
) -> Option<String> {
    let lines: String = ties
        .iter()
        .take(LINKS)
        .map(|tie| format!("\n{}- {}", "  ".repeat(tie.depth), tell(tie)))
        .collect();
    (!lines.is_empty()).then(|| format!("{heading}{lines}"))
}

/// What portal `id` of `doc` holds a copy of: its snap's kids.
pub(crate) fn snapped(doc: &Doc, id: GlyphID) -> Vec<GlyphID> {
    doc.kids(id)
        .iter()
        .filter(|kid| doc.body(**kid) == Some(&Body::Snap))
        .flat_map(|snap| doc.kids(*snap).to_vec())
        .collect()
}

/// The text the first highlight among `snap`, glyphs of `doc`, quotes.
fn marked<'a>(doc: &'a Doc, snap: &[GlyphID]) -> Option<&'a Span> {
    snap.iter()
        .find_map(|kid| match doc.body(*kid) {
            Some(Body::Highlight(highlight)) => Some(&highlight.span),
            _ => None,
        })
}

/// What glyphs `ids` of `doc`, and all they hold, show, the lowest first.
pub(crate) fn marks(doc: &Doc, ids: &[GlyphID], image: Images) -> Vec<Mark> {
    let root = Space::of(Point::default());
    let tops: Vec<(GlyphID, Space)> = ids
        .iter()
        .map(|id| (*id, root))
        .collect();
    shown(doc, &tops)
        .into_iter()
        .filter_map(|(_, printed)| match &printed.mark {
            Drawn::Raster(raster, cut) => {
                let mut pixels = image(&raster.png)?;
                if let Some(cut) = cut {
                    pixels.apply_mask(&inside(raster, cut, &pixels)?);
                }
                Some(Mark::Image(pixels, printed.area.into()))
            },
            Drawn::Line(..) => Some(Mark::Line(printed)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::sync::Arc;

    use stepanova_core::applet;
    use stepanova_core::applet::Applet;
    use stepanova_core::applet::Control;
    use stepanova_core::applet::Look;
    use stepanova_core::applet::State;
    use stepanova_core::applet::Value;
    use stepanova_core::capture;
    use stepanova_core::capture::Source;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Place;
    use stepanova_core::geom::Rect;
    use stepanova_core::geom::Shape;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Highlight;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::glyph::Raster;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DocID;
    use stepanova_core::path::Extractor;
    use stepanova_core::path::Quote;
    use stepanova_core::path::Span;
    use stepanova_core::portal::Stamped;
    use stepanova_core::session;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::PLAIN;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Session;
    use stepanova_core::session::Tier;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use stepanova_ui::print::Printed;
    use tiny_skia::Color;

    /// A stroke between two points, in pixels at 65536 sp each.
    pub(crate) fn ink(from: (i64, i64), to: (i64, i64)) -> Body {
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

    /// What a capture in these tests is taken from.
    fn taken() -> Source {
        Source {
            version: Stamped {
                number: Semver::next(None, Bump::Minor),
                head: Hash::of(b"then"),
            },
            cite: "Billingsley, Probability and Measure".into(),
            doc: DocID::new([4; 16]),
            when: Stamp(1),
        }
    }

    /// A book with words highlighted on its third page.
    fn highlighted() -> Doc {
        let mut source = Doc::new(Body::Pdf(Pdf {
            arrange: Arrange::Column,
            media: Hash::of(b"book"),
        }));
        let quote = Quote {
            exact: "Every set has an outer measure".into(),
            ..Quote::default()
        };
        let span = Span {
            extractor: Extractor {
                version: 1,
                engine: 1,
            },
            quads: vec![(
                2,
                Rect {
                    max: Point::new(Sp(90 << 16), Sp(12 << 16)),
                    min: Point::new(Sp(0), Sp(0)),
                },
            )],
            from: 0,
            to: 30,
            quote,
        };
        let highlight = Highlight {
            paint: Paint { tone: 1, color: 0 },
            span,
        };
        source
            .apply(&Edit::insert(
                GlyphID::page(2),
                0,
                Tree::leaf(GlyphID(1), Body::Highlight(highlight)),
            ))
            .unwrap();
        source
    }

    /// Those words, taken with a picture of them.
    fn quoted() -> Tree {
        let picture = Raster {
            width: Sp(400 << 16),
            height: Sp(40 << 16),
            png: Hash::of(b"set"),
            px: (400, 40),
        };
        let of = (GlyphID(1), None);
        capture::quote(&highlighted(), of, picture, &taken(), true).unwrap()
    }

    /// What the model is told of `entry`, pasted in a question: what each
    /// link cites, and the words it quotes.
    fn told(entry: &Tree) -> String {
        let mut doc = Doc::new(Body::Session(Session {
            width: Sp(500 << 16),
        }));
        doc.apply(&Edit::insert(
            GlyphID::ROOT,
            0,
            Tree::leaf(GlyphID(1), turn(Turn::open())),
        ))
        .unwrap();
        let place = Place::new(1, 1, Point::new(Sp(0), Sp(0))).unwrap();
        doc.apply(&capture::paste(&doc, GlyphID(1), 0, entry, place))
            .unwrap();
        let line = vec![
            Point::new(Sp(0), Sp(900 << 16)),
            Point::new(Sp(500 << 16), Sp(900 << 16)),
        ];
        let cutting =
            session::cutoff(&doc, GlyphID(1), &line, Params::default());
        doc.apply(&cutting.unwrap())
            .unwrap();
        let none = |_: &Hash| None;
        let nothing = |_: &Hash| None;
        let links = |tie: &Tie| {
            let cite = &tie.portal.origin.cite;
            format!(
                "{cite}: {:?}",
                tie.span
                    .map(|span| &span.quote.exact)
            )
        };
        let look = Lookups {
            image: &none,
            stored: &nothing,
            links: &links,
            words: &|_| String::new(),
            now: &|_| None,
        };
        let asked = prompt(&doc, GlyphID(1), &look).unwrap();
        let said = &asked.turns[0].parts;
        let Some(Part::Text(quoted)) = said.last() else {
            panic!("a line for the portal: {said:?}");
        };
        quoted.clone()
    }

    #[test]
    fn what_is_highlighted_is_drawn_and_what_is_pasted_covers_ink_before_it() {
        let write = |doc: &mut Doc, (on, id), at| {
            let ink = Tree::leaf(GlyphID(id), ink((0, 6), (80, 6)));
            doc.apply(&Edit::insert(on, at, ink))
                .unwrap();
        };
        let (root, page) = (GlyphID::ROOT, GlyphID::page(2));
        let mut book = highlighted();
        write(&mut book, (page, 2), 0);
        let mut note = Doc::new(Body::Canvas);
        write(&mut note, (root, 1), 0);
        write(&mut note, (root, 2), 1);
        let paste = capture::paste(&note, root, 1, &quoted(), Place::IDENTITY);
        note.apply(&paste).unwrap();
        let image = |_: &Hash| {
            let mut pixels = Pixmap::new(400, 40)?;
            pixels.fill(Color::WHITE);
            Some(pixels)
        };
        let order = |doc: &Doc, on| -> Vec<&str> {
            marks(doc, doc.kids(on), &image)
                .iter()
                .map(|mark| match mark {
                    Mark::Line(Printed {
                        mark: Drawn::Line(_, _, ink),
                        ..
                    }) if ink.under => "highlight",
                    Mark::Image(..) => "picture",
                    _ => "ink",
                })
                .collect()
        };
        assert_eq!(order(&book, page), ["highlight", "ink"]);
        assert_eq!(order(&note, root), ["ink", "picture", "ink"]);
    }

    #[test]
    fn a_question_tells_each_link_with_what_the_copy_in_it_links_to() {
        let root = GlyphID::ROOT;
        let mut note = Doc::new(Body::Canvas);
        let paste = capture::paste(&note, root, 0, &quoted(), Place::IDENTITY);
        note.apply(&paste).unwrap();
        let around = Shape::Rect(Rect {
            min: Point::new(Sp(-10), Sp(-10)),
            max: Point::new(Sp(100 << 16), Sp(100 << 16)),
        });
        let held = (&around, note.kids(root));
        let source = Source {
            cite: "A note".into(),
            ..taken()
        };
        let entry =
            capture::capture(&note, (root, None), held, &source, true).unwrap();
        assert_eq!(
            told(&entry),
            "The page above quotes:\n- A note: None\n  - Billingsley, \
             Probability and Measure: Some(\"Every set has an outer \
             measure\")"
        );
    }

    #[test]
    fn a_long_session_is_cut_to_its_budget_half_a_budget_at_a_time() {
        let talk = |count: usize| Prompt {
            above: String::new(),
            turns: (0..count)
                .map(|n| Said {
                    parts: vec![Part::Text("x".repeat(297))],
                    speaker: match n % 2 {
                        0 => Speaker::User,
                        _ => Speaker::Agent,
                    },
                })
                .collect(),
            params: Params::default(),
            left: 0,
        };
        assert_eq!(tokens(&Part::Text("x".repeat(297))), 100);
        let short = talk(5);
        assert_eq!(short.clone().within(1000), short, "within budget");
        let left: Vec<usize> = [21, 23, 25, 27]
            .map(|count| talk(count).within(1000).left)
            .to_vec();
        assert_eq!(left, [16, 16, 16, 20], "a start that holds");
        let cut = talk(25).within(1000);
        let kept: u64 = cut
            .turns
            .iter()
            .flat_map(|said| &said.parts)
            .map(tokens)
            .sum();
        assert!(kept <= 1000 + tokens(&Part::Text(EARLIER.into())));
        assert_eq!(
            cut.turns[0].speaker,
            Speaker::User,
            "a question first"
        );
        assert_eq!(cut.turns[0].parts[0], Part::Text(EARLIER.into()));
        let png = |w: u32, h: u32| {
            [
                [0; 16].as_slice(),
                &w.to_be_bytes(),
                &h.to_be_bytes(),
            ]
            .concat()
        };
        assert_eq!(tokens(&Part::Image(png(1000, 750))), 1000);
        assert_eq!(tokens(&Part::Image(png(3000, 3000))), PICTURE);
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
        let link = Tree {
            kids: vec![leaf(10, Body::Snap)],
            ..leaf(9, quoted().body)
        };
        let turns = [
            Tree {
                kids: vec![leaf(2, ink((10, 10), (90, 40))), link],
                ..leaf(1, turn(Turn::Ask(answered.clone())))
            },
            Tree {
                kids: vec![leaf(4, reply)],
                ..leaf(
                    3,
                    turn(Turn::Reply {
                        context: None,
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
                doc.apply(&Edit::insert(parent, at, tree))
                    .unwrap();
            });
        let none = |_: &Hash| None;
        let nothing = |_: &Hash| None;
        let look = Lookups {
            image: &none,
            stored: &nothing,
            links: &|_| String::new(),
            words: &|_| String::new(),
            now: &|_| None,
        };
        let asked = prompt(&doc, GlyphID(5), &look).unwrap();
        assert_eq!(asked.params, params);
        let speakers: Vec<Speaker> = asked
            .turns
            .iter()
            .map(|said| said.speaker)
            .collect();
        assert_eq!(
            speakers,
            [Speaker::Other, Speaker::Other, Speaker::User],
            "what is not stored was not asked here"
        );
        let told = [ANSWER, "Four."].map(|text| Part::Text(text.into()));
        assert_eq!(asked.turns[1].parts, told);
        let Part::Image(png) = &asked.turns[2].parts[0] else {
            panic!("a picture");
        };
        let drawn = Pixmap::decode_png(png).unwrap();
        assert!(
            drawn.height() > drawn.width(),
            "as tall as the stroke"
        );
        assert!(
            prompt(&doc, GlyphID(1), &look).is_none(),
            "answered"
        );
        let kept = |context: &Hash| {
            let named = *context == Hash::of(b"context");
            named.then(|| vec![Part::Text("As it was read.".into())])
        };
        let look = Lookups {
            links: &|_| panic!("told of again"),
            words: &|_| "Two and two.".into(),
            stored: &kept,
            ..look
        };
        let replayed = prompt(&doc, GlyphID(5), &look).unwrap();
        assert_eq!(
            replayed.turns[0].parts,
            [Part::Text("As it was read.".into())],
            "an answered question as stored, not drawn again"
        );
        let speakers = [0, 1].map(|n: usize| replayed.turns[n].speaker);
        assert_eq!(speakers, [Speaker::User, Speaker::Agent]);
        let span = Span {
            extractor: PLAIN,
            quote: Quote {
                exact: "Four".into(),
                ..Quote::default()
            },
            quads: Vec::new(),
            from: 0,
            to: 4,
        };
        let paint = Paint { tone: 1, color: 0 };
        let mark = Body::Highlight(Highlight { paint, span });
        doc.apply(&Edit::insert(GlyphID(3), 1, leaf(7, mark)))
            .unwrap();
        let lit = prompt(&doc, GlyphID(5), &look).unwrap();
        assert_eq!(
            lit.turns[1], replayed.turns[1],
            "the answer as it was"
        );
        let told = "The user highlighted in your answers:\n- \"Four\"";
        assert_eq!(
            lit.turns[2].parts.last(),
            Some(&Part::Text(told.into()))
        );
        let state = |n: u16, label: &str| State {
            says: vec![Value::Own(0, n)],
            label: label.into(),
        };
        let hint = applet::Part::Control(Control {
            states: vec![state(0, "Off"), state(1, "On")],
            label: "Hint".into(),
            look: Look::Switch,
        });
        let applet = Body::Applet(Box::new(Applet {
            parts: vec![hint],
            own: vec![1],
        }));
        doc.apply(&Edit::insert(GlyphID(3), 2, leaf(8, applet)))
            .unwrap();
        let left = prompt(&doc, GlyphID(5), &look).unwrap();
        let hidden = Part::Text(format!("({UNDER}\nTwo and two.)"));
        assert_eq!(
            left.turns[1].parts,
            [replayed.turns[1].parts[0].clone(), hidden],
            "as it was, and what its bubble says"
        );
        let Some(Part::Text(told)) = left.turns[2].parts.last() else {
            panic!("how it stands");
        };
        assert!(told.starts_with(LEFT), "{told}");
        assert!(
            told.contains("Under \"Four.\":\n- switch \"Hint\": at \"On\""),
            "{told}"
        );
        let look = Lookups {
            links: &|_| String::new(),
            stored: &nothing,
            ..look
        };
        let came = prompt(&doc, GlyphID(5), &look).unwrap();
        let [.., Part::Text(lit), Part::Text(left)] = &came.turns[2].parts[..]
        else {
            panic!("both told");
        };
        assert!(
            lit.starts_with(THEIRS),
            "not as the user's: {lit}"
        );
        assert!(left.starts_with(CAME), "nor as its own: {left}");
    }
}
