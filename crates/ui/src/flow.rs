//! # Flow Module
//!
//! Rich text laid out at a width, as replies are set in the session design:
//! each block below the one before, a heading nearer to what it is over than to
//! what it is under, each paragraph broken into lines word by word, a word that
//! would pass the width starting the next line. Words are shaped one by one in
//! Literata; emphasis is italic, strong text heavier, code in JetBrains Mono.
//! Headings are bold, and larger the higher they rank. A formula sits on the
//! line, as far below the baseline as its depth, and is sized with the text:
//! its figure is measured for text at 12 points; one set apart is centred, and
//! if one is too wide for its room, all of them are set smaller, so that they
//! stay of one size. List items hang from their markers, as far as the widest
//! needs; quotes are indented, with a bar beside them; a table's cells share
//! its width equally, the first lines of each row's on one baseline. Positions
//! are in pixels, from the flow's top left. Each word knows its characters in
//! the text's plain text, as highlights count them, and the band of its line.

use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::richtext::Inline;
use stepanova_draw::drawing::Drawing;
use tiny_skia::Path;
use tiny_skia::Rect;

use std::iter;
use std::mem;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::bubble::laid::Frame;
use crate::case::Word;
use crate::geom::Area;
use crate::scene::Look;
use crate::scene::Plate;
use crate::text::Face;
use crate::text::Line;
use crate::token::LINE_SUBTLE;

/* CONSTANTS */

/// Scaled points in the 12 points a figure is measured for.
const MEASURE: f32 = 12.0 * 65_536.0;
/// The gap between blocks, in ems.
const GAP: f32 = 1.1;
/// The gap above a heading and the one below it, in ems: it belongs to what
/// it is over.
pub(crate) const HEADED: (f32, f32) = (2.0, 0.7);
/// What a figure has above it besides, in ems: a line of text has as much
/// above its letters, so that the gaps look even.
const BARE: f32 = 0.3;
/// The distance between baselines, in ems.
const LEADING: f32 = 1.5;
/// How far quotes are indented, in ems.
pub const INDENT: f32 = 1.4;
/// How far list items hang from their markers at the least, in ems.
const HANG: f32 = 0.9;
/// The gap between a number and its list item, in ems.
const NUMBER: f32 = 0.35;
/// The least that formulas set apart are of their size for the sake of a
/// wider one, which alone is set smaller still.
const LEAST: f32 = 0.75;
/// The size of code to that of the text around it, its letters being tall.
const CODE: f32 = 0.86;
/// The gap between list items, in ems.
const ITEMS: f32 = 0.6;
/// The weight of strong text.
const HEAVY: f32 = 650.0;
/// The weight of headings.
pub(crate) const HEADING: f32 = 700.0;
/// The weight of the rest.
const REGULAR: f32 = 400.0;
/// How many spaces wide a tab's gap is.
const TAB: f32 = 4.0;
/// What parts words in a line.
const GAPS: [char; 2] = [' ', '\t'];

/* ENUMERATIONS */

/// Something a flow shows.
#[derive(Debug)]
pub enum Mark {
    /// A shaped word, its outline's top left corner at `at`, from which
    /// its path is drawn; its characters in the plain text, if it is part
    /// of it (a list's marker is not), the top and foot of its line, and
    /// the document it leads to, if it does.
    Text {
        /// The characters it is of.
        chars: Option<(u32, u32)>,
        /// The document it leads to, if it does.
        leads: Option<DocID>,
        /// The word as it is set.
        word: Arc<Word>,
        /// Its outline.
        path: Arc<Path>,
        /// The band of its line.
        line: (f32, f32),
        /// Where its baseline begins.
        at: (f32, f32),
        /// Its grey.
        tone: u8,
    },
    /// A formula or an image, over `area`.
    Figure {
        /// Where it is.
        area: Rect,
        /// The stored picture.
        object: Hash,
    },
    /// A bar, such as a quote's or a table's rule.
    Bar {
        /// Where it is.
        area: Rect,
        /// Its grey.
        tone: u8,
    },
}

/// A piece of a paragraph, before it is placed.
enum Piece {
    /// A word, shaped, its characters in the plain text, and the document
    /// it leads to, if it does.
    Word {
        leads: Option<DocID>,
        chars: (u32, u32),
        line: Arc<Word>,
        tone: u8,
    },
    /// A figure, its size and depth in pixels.
    Figure {
        figure: Figure,
        size: (f32, f32),
        depth: f32,
    },
    /// A gap this wide, dropped where a row starts or ends.
    Space(f32),
    /// The gap starting a line of code, this wide, which a row keeps.
    Indent(f32),
    /// The end of a line.
    Break,
}

/* API STRUCTURES */

/// A run of words on one line that leads to a document: how far it goes
/// from left to right, its characters in the plain text, and the top and
/// foot of its line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lead {
    /// The characters it is of.
    pub chars: (u32, u32),
    /// The band of its line.
    pub line: (f32, f32),
    /// From where to where it goes.
    pub span: (f32, f32),
    /// The document it leads to.
    pub doc: DocID,
}

/// Rich text laid out: what it shows, and how tall it is.
#[derive(Debug, Default)]
pub struct Flow {
    /// What it shows.
    pub marks: Vec<Mark>,
    /// How tall it is.
    pub height: f32,
}

/// How many pixels an em is of the text, and of the formulas set apart in
/// it.
#[derive(Clone, Copy)]
struct Ems {
    formulas: f32,
    text: f32,
}

/// How runs are set: their face, size, weight and tone, and the document
/// they lead to, if they do.
#[derive(Clone, Copy)]
struct Style {
    leads: Option<DocID>,
    weight: f32,
    face: Face,
    size: f32,
    tone: u8,
}

/* IMPLEMENTATIONS */

impl Flow {
    /// Has its words no darker than `grey`.
    pub fn pale(&mut self, grey: u8) {
        self.marks
            .iter_mut()
            .for_each(|mark| match mark {
                Mark::Text { tone, .. } => *tone = (*tone).max(grey),
                Mark::Bar { .. } | Mark::Figure { .. } => {},
            });
    }

    /// How far from the left it begins: where the first of its figures is, or
    /// at the left if it has words.
    pub fn start(&self) -> f32 {
        self.marks
            .iter()
            .map(|mark| match mark {
                Mark::Figure { area, .. } => area.x(),
                Mark::Text { .. } | Mark::Bar { .. } => 0.0,
            })
            .reduce(f32::min)
            .unwrap_or_default()
    }

    /// How far to the right its marks go.
    pub fn reach(&self) -> f32 {
        self.marks
            .iter()
            .map(|mark| match mark {
                Mark::Text { path, at, .. } => at.0 + path.bounds().width(),
                Mark::Figure { area, .. } | Mark::Bar { area, .. } => {
                    area.right()
                },
            })
            .fold(0.0, f32::max)
    }

    /// What it shows `scale` times as large, and where: each mark's corner
    /// where `at` puts that of the flow, its drawing being what `figure` has
    /// of it.
    pub fn looks(
        &self,
        scale: f32,
        at: impl Fn((f32, f32)) -> (i32, i32),
        figure: impl Fn(Hash) -> Option<Arc<Drawing>>,
    ) -> impl Iterator<Item = (Area, Look)> {
        let long = move |long: f32| (long * scale).ceil() as i32 + 1;
        self.marks
            .iter()
            .filter_map(move |mark| mark.look(scale, &figure))
            .map(move |(look, (x, y, wide, tall))| {
                let (x, y) = at((x, y));
                (Area::sized(x, y, long(wide), long(tall)), look)
            })
    }

    /// The runs of words that lead to documents, line by line.
    pub fn leads(&self) -> Vec<Lead> {
        self.marks
            .iter()
            .filter_map(Mark::lead)
            .fold(Vec::new(), |mut runs: Vec<Lead>, word| {
                match runs
                    .last_mut()
                    .filter(|run| run.joins(&word))
                {
                    Some(run) => {
                        run.chars.1 = word.chars.1;
                        run.span.1 = word.span.1;
                    },
                    None => runs.push(word),
                }
                runs
            })
    }
}

impl Lead {
    /// Whether `next` goes on with the run on its line, a gap at the most
    /// between them.
    fn joins(&self, next: &Lead) -> bool {
        let beside = next.chars.0 <= self.chars.1 + 1;
        beside && self.doc == next.doc && self.line == next.line
    }
}

impl Mark {
    /// How it is drawn `scale` times as large, its drawing being what
    /// `figure` has of it, and where that stands in the flow: nothing if there
    /// is no drawing.
    pub(crate) fn look(
        &self,
        scale: f32,
        figure: impl Fn(Hash) -> Option<Arc<Drawing>>,
    ) -> Option<(Look, Frame)> {
        let (look, area) = match self {
            Mark::Text { path, at, tone, .. } => {
                let bounds = path.bounds();
                let look = Look::Path {
                    path: Arc::clone(path),
                    color: *tone,
                    scale,
                };
                let frame = (at.0, at.1, bounds.width(), bounds.height());
                return Some((look, frame));
            },
            Mark::Figure { area, object } => {
                let drawing = figure(*object)?;
                let (wide, tall) = drawing.size;
                let fits = (area.width() / wide.max(1.0))
                    .min(area.height() / tall.max(1.0));
                let look = Look::Plate {
                    plate: Plate(drawing),
                    scale: scale * fits,
                };
                (look, area)
            },
            Mark::Bar { area, tone } => (Look::fill(*tone, 0.0), area),
        };
        let frame = (area.x(), area.y(), area.width(), area.height());
        Some((look, frame))
    }

    /// The word as a run of its own, if it leads to a document.
    fn lead(&self) -> Option<Lead> {
        let Mark::Text {
            leads,
            chars,
            path,
            line,
            at,
            ..
        } = self
        else {
            return None;
        };
        Some(Lead {
            span: (at.0, at.0 + path.bounds().width()),
            chars: (*chars)?,
            doc: (*leads)?,
            line: *line,
        })
    }
}

/// The size of an answer's text, in pixels to the em: at medium, on the
/// tablet, about that of a printed page's.
pub fn em(size: Size) -> f32 {
    match size {
        Size::Medium => 21.5,
        Size::Small => 18.0,
        Size::Large => 26.0,
    }
}

/// `blocks` laid out `width` pixels wide, the text `size` pixels to the
/// em.
pub fn flow(blocks: &[Block], width: f32, size: f32) -> Flow {
    let mut marks = Vec::new();
    let formulas = size * fit(blocks, width, size).max(LEAST);
    let ems = Ems {
        text: size,
        formulas,
    };
    let height = stack(blocks, (0.0, width), (ems, 0), &mut marks);
    Flow { marks, height }
}

/// The part of their size at which every formula set apart in `blocks` fits
/// the room there is for it, `room` pixels wide, with text `size` pixels to
/// the em: at most all of it.
fn fit(blocks: &[Block], room: f32, size: f32) -> f32 {
    blocks
        .iter()
        .map(|block| match block {
            Block::List { items, first } => {
                let room = room - hang(&markers(items, *first, size), size).1;
                items
                    .iter()
                    .map(|item| fit(item, room, size))
                    .fold(1.0, f32::min)
            },
            Block::Quote(blocks) => fit(blocks, room - INDENT * size, size),
            Block::Math(figure) => scale(figure, size, room) * MEASURE / size,
            Block::Heading { .. }
            | Block::Code { .. }
            | Block::Unknown(_)
            | Block::Image(_)
            | Block::Table(_)
            | Block::Para(_) => 1.0,
        })
        .fold(1.0, f32::min)
}

/// Lays `blocks` out between `left` and `right`, from the top, adding
/// their marks to `marks`, sized by `ems` and starting at character `at` of
/// the plain text. Returns their height.
fn stack(
    blocks: &[Block],
    (left, right): (f32, f32),
    (ems, at): (Ems, u32),
    marks: &mut Vec<Mark>,
) -> f32 {
    blocks
        .iter()
        .enumerate()
        .fold((0.0, at), |(top, at), (n, block)| {
            let above = n
                .checked_sub(1)
                .and_then(|n| blocks.get(n));
            let gap = above.map_or(0.0, |above| gap(above, block) * ems.text);
            let mut placed = Vec::new();
            let tall = one(block, (left, right), (ems, at), &mut placed);
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top + gap)),
            );
            (top + gap + tall, at + chars(&block.plain()))
        })
        .0
}

/// The gap between block `above` and `below`, the one after it, in ems.
fn gap(above: &Block, below: &Block) -> f32 {
    let bare = match below {
        Block::Image(_) | Block::Math(_) => BARE,
        _ => 0.0,
    };
    let gap = match (above, below) {
        (Block::Heading { .. }, _) => HEADED.1,
        (_, Block::Heading { .. }) => HEADED.0,
        _ => GAP,
    };
    gap + bare
}

/// Lays `block` out between `left` and `right`, from the top. Returns its
/// height.
fn one(
    block: &Block,
    span: (f32, f32),
    (ems, at): (Ems, u32),
    marks: &mut Vec<Mark>,
) -> f32 {
    let size = ems.text;
    let body = Style {
        weight: REGULAR,
        face: Face::Serif,
        leads: None,
        tone: 0,
        size,
    };
    match block {
        Block::Heading { text, level } => {
            let scale = match level {
                1 => 1.6,
                2 => 1.35,
                _ => 1.12,
            };
            let style = Style {
                size: size * scale,
                weight: HEADING,
                ..body
            };
            let room = span.1 - span.0;
            lines(&pieces(text, style, at, room), span, style, marks)
        },
        Block::List { items, first } => {
            list(items, *first, span, (ems, at), marks)
        },
        Block::Code { text, .. } => {
            let style = code(body);
            let room = span.1 - span.0;
            let laid = indented(words(text.trim_end(), style, (at, room)));
            lines(&laid, span, style, marks)
        },
        Block::Unknown(unknown) => {
            let room = span.1 - span.0;
            let text = unknown.plain.trim_end();
            lines(&words(text, body, (at, room)), span, body, marks)
        },
        Block::Image(figure) => centred(figure, size, span, marks),
        Block::Math(figure) => centred(figure, ems.formulas, span, marks),
        Block::Table(rows) => table(rows, span, (body, at), marks),
        Block::Quote(blocks) => {
            let inner = (span.0 + INDENT * size, span.1);
            let tall = stack(blocks, inner, (ems, at), marks);
            let bar =
                Rect::from_xywh(span.0 + 0.3 * size, 0.0, 0.15 * size, tall);
            marks.extend(bar.map(|area| Mark::Bar {
                area,
                tone: LINE_SUBTLE,
            }));
            tall
        },
        Block::Para(text) => {
            let room = span.1 - span.0;
            lines(&pieces(text, body, at, room), span, body, marks)
        },
    }
}

/// Adds `figure`, with text `size` pixels to the em, to `marks`, midway
/// between `left` and `right`. Returns its height.
fn centred(
    figure: &Figure,
    size: f32,
    (left, right): (f32, f32),
    marks: &mut Vec<Mark>,
) -> f32 {
    let (wide, tall) = scaled(figure, size, right - left);
    let x = left + (right - left - wide).max(0.0) / 2.0;
    push_figure(marks, figure.object, (x, 0.0, wide, tall));
    tall
}

/// The markers of list `items`, numbered from `first` if it has one, set
/// `size` pixels to the em.
fn markers(
    items: &[Vec<Block>],
    first: Option<NonZeroU32>,
    size: f32,
) -> Vec<Arc<Word>> {
    (0..items.len() as u64)
        .map(|n| match first {
            Some(first) => format!("{}.", u64::from(first.get()) + n),
            None => "•".to_owned(),
        })
        .map(|marker| Word::set(Face::Serif, &marker, size, REGULAR))
        .collect()
}

/// How wide the widest of `markers` is, and how far items hang from them,
/// with text `size` pixels to the em.
fn hang(markers: &[Arc<Word>], size: f32) -> (f32, f32) {
    let widest = markers
        .iter()
        .map(|marker| marker.width)
        .fold(0.0, f32::max);
    (widest, (widest + NUMBER * size).max(HANG * size))
}

/// Lays out list `items`, numbered from `first` if it has one, between
/// `left` and `right`, starting at character `at` of the plain text.
/// Returns its height.
fn list(
    items: &[Vec<Block>],
    first: Option<NonZeroU32>,
    (left, right): (f32, f32),
    (ems, at): (Ems, u32),
    marks: &mut Vec<Mark>,
) -> f32 {
    let markers = markers(items, first, ems.text);
    let (widest, hang) = hang(&markers, ems.text);
    let inner = (left + hang, right);
    items
        .iter()
        .zip(markers)
        .enumerate()
        .fold((0.0, at), |(top, at), (n, (item, marker))| {
            let gap = if n == 0 { 0.0 } else { ITEMS * ems.text };
            let mut placed = Vec::new();
            let tall = stack(item, inner, (ems, at), &mut placed);
            let x = left + widest - marker.width;
            let band = (0.0, marker.ascent - marker.descent);
            let set = ((x, marker.ascent), band);
            placed.extend(word(&marker, set, (0, None, None)));
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top + gap)),
            );
            let item: u32 = item
                .iter()
                .map(|block| chars(&block.plain()))
                .sum();
            (top + gap + tall, at + item)
        })
        .0
}

/// Lays out table `rows` between `left` and `right`, its cells sharing
/// the width, a rule under each row, starting at character `at` of the
/// plain text. Returns its height.
fn table(
    rows: &[Vec<Vec<Inline>>],
    (left, right): (f32, f32),
    (style, at): (Style, u32),
    marks: &mut Vec<Mark>,
) -> f32 {
    let columns = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(1)
        .max(1);
    let gap = 0.8 * style.size;
    let wide = (right - left - gap * (columns - 1) as f32) / columns as f32;
    let starts: Vec<u32> = rows
        .iter()
        .flatten()
        .scan(at, |at, cell| {
            let start = *at;
            *at += cell
                .iter()
                .map(|run| chars(&run.plain()))
                .sum::<u32>()
                + 1;
            Some(start)
        })
        .collect();
    let mut start = starts.into_iter();
    rows.iter()
        .enumerate()
        .fold(0.0, |top, (n, row)| {
            let head = Style {
                weight: if n == 0 { HEAVY } else { style.weight },
                ..style
            };
            let cells: Vec<Vec<Piece>> = row
                .iter()
                .map(|cell| {
                    let at = start.next().unwrap_or(at);
                    pieces(cell, head, at, wide)
                })
                .collect();
            let cells: Vec<Vec<Vec<&Piece>>> = cells
                .iter()
                .map(|cell| broken(cell, wide))
                .collect();
            let first = cells
                .iter()
                .map(|cell| first(cell, head.size))
                .fold(0.0, f32::max);
            let mut placed = Vec::new();
            let tall =
                cells
                    .iter()
                    .enumerate()
                    .fold(0.0f32, |tall, (c, cell)| {
                        let x = left + c as f32 * (wide + gap);
                        tall.max(set(cell, (x, first), head, &mut placed))
                    });
            let below = top + tall + 0.3 * style.size;
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top)),
            );
            let rule = Rect::from_xywh(left, below, right - left, 1.0);
            marks.extend(rule.map(|area| Mark::Bar {
                area,
                tone: LINE_SUBTLE,
            }));
            below + 0.4 * style.size
        })
}

/// `runs` as pieces, set in `style`, emphasis and strength nested, their
/// characters counted in the plain text from `at`, for lines `room` wide:
/// a word or a formula wider than that is cut or scaled to fit.
fn pieces(runs: &[Inline], style: Style, at: u32, room: f32) -> Vec<Piece> {
    runs.iter()
        .scan(at, |at, run| {
            let start = *at;
            *at += chars(&run.plain());
            Some((start, run))
        })
        .flat_map(|(at, run)| match run {
            Inline::Math { figure, depth } => {
                let size = scaled(figure, style.size, room);
                let depth = depth.0 as f32 * scale(figure, style.size, room);
                vec![Piece::Figure {
                    figure: *figure,
                    depth,
                    size,
                }]
            },
            Inline::Strong(runs) => {
                let heavy = Style {
                    weight: style.weight.max(HEAVY),
                    ..style
                };
                pieces(runs, heavy, at, room)
            },
            Inline::Emph(runs) => {
                let face = match style.face {
                    Face::Serif | Face::Italic => Face::Italic,
                    face @ (Face::Inter
                    | Face::Exact
                    | Face::Math
                    | Face::Mono) => face,
                };
                pieces(runs, Style { face, ..style }, at, room)
            },
            Inline::Code(text) => words(text, code(style), (at, room)),
            Inline::Unknown(unknown) => {
                let leads = run.leads().or(style.leads);
                words(
                    &unknown.plain,
                    Style { leads, ..style },
                    (at, room),
                )
            },
            Inline::Text(text) => words(text, style, (at, room)),
        })
        .collect()
}

/// `text` as words and the gaps and breaks between them, its characters
/// counted in the plain text from `at`, a word wider than `room` cut. A
/// space's gap is as wide as a space, and a tab's as [`TAB`] spaces.
fn words(text: &str, style: Style, (at, room): (u32, f32)) -> Vec<Piece> {
    let set =
        |text: &str| Word::set(style.face, text, style.size, style.weight);
    let measure =
        |text: &str| Line::measure(style.face, text, style.size, style.weight);
    let space = set(" ").width;
    let shaped = |(at, part): (u32, &str)| {
        let word = part.trim_end_matches(GAPS);
        let gap = part[word.len()..]
            .chars()
            .next()
            .map(|gap| match gap {
                '\t' => Piece::Space(TAB * space),
                _ => Piece::Space(space),
            });
        cut(word, room, (&set, &measure))
            .into_iter()
            .scan(at, |at, (part, line)| {
                let start = *at;
                *at += chars(part);
                Some(Piece::Word {
                    leads: style.leads,
                    chars: (start, *at),
                    tone: style.tone,
                    line,
                })
            })
            .chain(gap)
            .collect::<Vec<Piece>>()
    };
    text.split('\n')
        .scan(at, counted)
        .enumerate()
        .flat_map(|(n, (at, line))| {
            let broken = (n > 0).then_some(Piece::Break);
            let parts = line
                .split_inclusive(GAPS)
                .scan(at, |at, part| {
                    let start = *at;
                    *at += chars(part);
                    Some((start, part))
                })
                .flat_map(shaped);
            broken
                .into_iter()
                .chain(parts)
                .collect::<Vec<Piece>>()
        })
        .collect()
}

/// `pieces` with the gaps starting each line made one indent.
fn indented(pieces: Vec<Piece>) -> Vec<Piece> {
    pieces
        .into_iter()
        .fold(Vec::new(), |mut kept, piece| {
            let start = matches!(
                kept.last(),
                None | Some(Piece::Break | Piece::Indent(_))
            );
            match (piece, kept.last_mut()) {
                (Piece::Space(wide), Some(Piece::Indent(at))) => *at += wide,
                (Piece::Space(wide), _) if start => {
                    kept.push(Piece::Indent(wide))
                },
                (piece, _) => kept.push(piece),
            }
            kept
        })
}

/// `word` shaped by `set`, in parts no wider than `room` where it must be
/// cut: as many characters to each part as fit, one at the least, found
/// by widths `measure` gives, without drawing them. None if it is empty.
fn cut<'a, S, M>(
    word: &'a str,
    room: f32,
    (set, measure): (&S, &M),
) -> Vec<(&'a str, Arc<Word>)>
where
    S: Fn(&str) -> Arc<Word>,
    M: Fn(&str) -> f32,
{
    let mut rest = word;
    iter::from_fn(|| {
        if rest.is_empty() {
            return None;
        }
        let whole = set(rest);
        if whole.width <= room {
            return Some((mem::take(&mut rest), whole));
        }
        let ends: Vec<usize> = rest
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .collect();
        let fits = ends
            .partition_point(|end| measure(&rest[..*end]) <= room)
            .max(1);
        let (part, tail) = rest.split_at(ends[fits - 1]);
        rest = tail;
        Some((part, set(part)))
    })
    .collect()
}

/// `style` for code in text set so.
fn code(style: Style) -> Style {
    Style {
        size: style.size * CODE,
        face: Face::Mono,
        ..style
    }
}

/// Places `pieces` in lines between `left` and `right`, from the top,
/// `style` setting the leading. Returns their height.
fn lines(
    pieces: &[Piece],
    (left, right): (f32, f32),
    style: Style,
    marks: &mut Vec<Mark>,
) -> f32 {
    let rows = broken(pieces, right - left);
    let first = first(&rows, style.size);
    set(&rows, (left, first), style, marks)
}

/// `pieces` in rows no wider than `room`.
fn broken(pieces: &[Piece], room: f32) -> Vec<Vec<&Piece>> {
    let mut rows: Vec<Vec<&Piece>> = vec![Vec::new()];
    let mut x = 0.0;
    pieces
        .chunk_by(|a, b| joined(a) && joined(b))
        .for_each(|unit| x = add(&mut rows, unit, x, room));
    rows
}

/// How far down the first of `rows` has its baseline, the text `size`
/// pixels to the em.
fn first(rows: &[Vec<&Piece>], size: f32) -> f32 {
    rows.first()
        .map_or(0.0, |row| extent(row, size).0)
}

/// Places `rows` from `left`, the first on a baseline `first` down and
/// each after it below the one before, `style` setting the leading.
/// Returns their height.
fn set(
    rows: &[Vec<&Piece>],
    (left, first): (f32, f32),
    style: Style,
    marks: &mut Vec<Mark>,
) -> f32 {
    let leading = LEADING * style.size;
    rows.iter()
        .enumerate()
        .fold(0.0, |top, (n, row)| {
            let (rise, fall) = extent(row, style.size);
            let baseline = match n {
                0 => first,
                _ => top + rise.max(leading - fall),
            };
            let band = (baseline - rise, baseline + fall);
            place(row, (left, baseline), band, marks);
            baseline + fall.max(0.3 * style.size)
        })
}

/// Adds `unit`, pieces with no break between them, to the last of `rows`, which
/// reaches `x`, or to a new row if it is a break or would pass `room`; a unit
/// wider than the room on its own is added a piece at a time. A gap that would
/// start a row, or pass the room, is dropped, and so is an indent left alone on
/// its row. Returns how far the last row reaches.
fn add<'a>(
    rows: &mut Vec<Vec<&'a Piece>>,
    unit: &'a [Piece],
    x: f32,
    room: f32,
) -> f32 {
    let wide: f32 = unit.iter().map(width).sum();
    if wide > room && unit.len() > 1 {
        return unit
            .chunks(1)
            .fold(x, |x, piece| add(rows, piece, x, room));
    }
    if matches!(unit, [Piece::Break]) {
        rows.push(Vec::new());
        return 0.0;
    }
    let start = rows
        .last()
        .is_none_or(Vec::is_empty);
    let full = x + wide > room && !start;
    if matches!(unit, [Piece::Space(_)]) && (full || start) {
        return x;
    }
    let lone = rows
        .last()
        .is_some_and(|row| matches!(row[..], [Piece::Indent(_)]));
    if full && lone {
        rows.pop();
    }
    if full {
        rows.push(Vec::new());
    }
    if let Some(row) = rows.last_mut() {
        row.extend(unit);
    }
    if full { wide } else { x + wide }
}

/// Whether `piece` joins the pieces beside it with no break between them:
/// words and figures, as runs of differing style touch.
fn joined(piece: &Piece) -> bool {
    matches!(piece, Piece::Word { .. } | Piece::Figure { .. })
}

/// Places the pieces of `row` from `left` along `baseline`, the line
/// spanning `band` from its top to its foot.
fn place(
    row: &[&Piece],
    (left, baseline): (f32, f32),
    band: (f32, f32),
    marks: &mut Vec<Mark>,
) {
    row.iter().fold(left, |x, piece| {
        match piece {
            Piece::Word {
                leads,
                chars,
                line,
                tone,
            } => {
                let set = ((x, baseline), band);
                marks.extend(word(line, set, (*tone, Some(*chars), *leads)));
            },
            Piece::Figure {
                figure,
                size,
                depth,
            } => {
                let y = baseline + depth - size.1;
                push_figure(marks, figure.object, (x, y, size.0, size.1));
            },
            Piece::Space(_) | Piece::Indent(_) | Piece::Break => {},
        }
        x + width(piece)
    });
}

/// How far the pieces of `row` rise above the baseline and fall below it.
fn extent(row: &[&Piece], size: f32) -> (f32, f32) {
    row.iter().fold(
        (0.8 * size, 0.25 * size),
        |(rise, fall), piece| match piece {
            Piece::Figure { size, depth, .. } => {
                (rise.max(size.1 - depth), fall.max(*depth))
            },
            Piece::Word { line, .. } => {
                (rise.max(line.ascent), fall.max(-line.descent))
            },
            Piece::Space(_) | Piece::Indent(_) | Piece::Break => (rise, fall),
        },
    )
}

/// How wide `piece` is.
fn width(piece: &Piece) -> f32 {
    match piece {
        Piece::Figure { size, .. } => size.0,
        Piece::Word { line, .. } => line.width,
        Piece::Space(wide) | Piece::Indent(wide) => *wide,
        Piece::Break => 0.0,
    }
}

/// The size `figure` is drawn at with text `size` pixels to the em, no
/// wider than `room`.
fn scaled(figure: &Figure, size: f32, room: f32) -> (f32, f32) {
    let k = scale(figure, size, room);
    (
        figure.width.0 as f32 * k,
        figure.height.0 as f32 * k,
    )
}

/// How many pixels a scaled point of `figure` is drawn as, with text
/// `size` pixels to the em, the figure no wider than `room`.
fn scale(figure: &Figure, size: f32, room: f32) -> f32 {
    let k = size / MEASURE;
    let wide = figure.width.0 as f32 * k;
    k * (room / wide.max(1.0)).min(1.0)
}

/// `set`, its baseline's left end at `at` on a line spanning `line`, in
/// `tone`, being `chars` of the plain text and leading to `leads`: nothing
/// if it shows nothing.
fn word(
    set: &Arc<Word>,
    (at, line): ((f32, f32), (f32, f32)),
    (tone, chars, leads): (u8, Option<(u32, u32)>, Option<DocID>),
) -> Option<Mark> {
    let (path, (left, top)) = set.path.as_ref()?;
    let path = Arc::clone(path);
    let at = (at.0 + left, at.1 + top);
    Some(Mark::Text {
        word: Arc::clone(set),
        chars,
        leads,
        path,
        line,
        at,
        tone,
    })
}

/// `part`, which the plain text has from character `at`, with where it
/// starts; `at` moved past it and the one character that ends it.
fn counted<'a>(at: &mut u32, part: &'a str) -> Option<(u32, &'a str)> {
    let start = *at;
    *at += chars(part) + 1;
    Some((start, part))
}

/// How many characters `text` has, as the plain text counts them.
fn chars(text: &str) -> u32 {
    text.chars().count() as u32
}

fn push_figure(
    marks: &mut Vec<Mark>,
    object: Hash,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    if let Some(area) = Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) {
        marks.push(Mark::Figure { area, object });
    }
}

/// `mark` moved `dy` pixels down.
fn moved(mut mark: Mark, dy: f32) -> Mark {
    match &mut mark {
        Mark::Figure { area, .. } | Mark::Bar { area, .. } => {
            let (x, y) = (area.x(), area.y() + dy);
            let down = Rect::from_xywh(x, y, area.width(), area.height());
            *area = down.unwrap_or(*area);
        },
        Mark::Text { line, at, .. } => {
            *line = (line.0 + dy, line.1 + dy);
            at.1 += dy;
        },
    }
    mark
}

#[cfg(test)]
mod test {
    use super::*;

    use std::slice;

    use stepanova_core::geom::Sp;

    fn text(words: &str) -> Inline {
        Inline::Text(words.into())
    }

    /// Each run of text in `flow` that `blocks` says, where it starts, and
    /// how far right it reaches.
    fn words(blocks: &[Block], flow: &Flow) -> Vec<(f32, String, f32)> {
        let plain: String = blocks
            .iter()
            .map(Block::plain)
            .collect();
        let plain: Vec<char> = plain.chars().collect();
        flow.marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Text {
                    at, chars, path, ..
                } => {
                    let (from, to) = (*chars)?;
                    let said = &plain[from as usize..to as usize];
                    let right = at.0 + path.bounds().right();
                    Some((at.0, said.iter().collect(), right))
                },
                _ => None,
            })
            .collect()
    }

    fn texts(flow: &Flow) -> Vec<(f32, f32)> {
        flow.marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Text { at, .. } => Some(*at),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_link_leads_from_each_line_it_is_on() {
        let doc = DocID::new([7; 16]);
        let title = "On Rivers and the Seas They Fill";
        let link = Inline::link(doc, title.into());
        let runs = vec![
            text("As you read in "),
            link,
            text(", water runs."),
        ];
        let blocks = [Block::Para(runs)];
        let whole = flow(&blocks, 900.0, 20.0).leads();
        let from = "As you read in ".chars().count() as u32;
        let to = from + title.chars().count() as u32;
        assert_eq!(whole.len(), 1, "{whole:?}");
        assert_eq!((whole[0].chars, whole[0].doc), ((from, to), doc));
        let broken = flow(&blocks, 260.0, 20.0).leads();
        assert!(broken.len() > 1, "over several lines: {broken:?}");
        assert!(broken.is_sorted_by_key(|lead| lead.line.0));
        assert_eq!(broken.last().unwrap().chars.1, to);
    }

    #[test]
    fn a_comma_after_emphasis_never_starts_a_line() {
        let runs: Vec<Inline> = (0..60)
            .flat_map(|n| {
                [
                    text(&format!("word{n} ")),
                    Inline::Emph(vec![text("stressed")]),
                    text(", "),
                ]
            })
            .collect();
        let blocks = vec![Block::Para(runs)];
        let laid = flow(&blocks, 1220.0, 30.0);
        let starts: Vec<String> = words(&blocks, &laid)
            .into_iter()
            .filter(|(x, ..)| *x < 5.0)
            .map(|(_, word, _)| word)
            .collect();
        assert!(starts.len() > 3, "several lines: {starts:?}");
        assert!(
            !starts
                .iter()
                .any(|start| start == ","),
            "{starts:?}"
        );
    }

    #[test]
    fn a_formula_scaled_to_fit_sinks_by_its_scaled_depth() {
        let em = 65_536.0 * 12.0;
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp((em * 2.0) as i64),
            width: Sp((em * 200.0) as i64),
        };
        let depth = Sp(em as i64);
        let blocks = vec![Block::Para(vec![Inline::Math { depth, figure }])];
        let laid = flow(&blocks, 1220.0, 30.0);
        let area = laid
            .marks
            .iter()
            .find_map(|mark| match mark {
                Mark::Figure { area, .. } => Some(*area),
                _ => None,
            })
            .unwrap();
        let fit = area.width() / (30.0 * 200.0);
        let sunk = area.bottom() - 24.0;
        assert!(fit < 0.25, "scaled to fit: {fit}");
        assert!((sunk - 30.0 * fit).abs() < 1.0, "sinks {sunk}");
    }

    #[test]
    fn formulas_set_apart_stay_of_one_size_when_one_is_too_wide() {
        let em = 65_536.0 * 12.0;
        let apart = |wide: f64| {
            Block::Math(Figure {
                object: Hash::of(b"svg"),
                height: Sp(em as i64),
                width: Sp((em * wide) as i64),
            })
        };
        let areas = |blocks: &[Block], size: f32| -> Vec<Rect> {
            flow(blocks, 1000.0, size)
                .marks
                .into_iter()
                .filter_map(|mark| match mark {
                    Mark::Figure { area, .. } => Some(area),
                    _ => None,
                })
                .collect()
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let both = [apart(10.0), Block::Quote(vec![apart(40.0)])];
        let fits = areas(&both, 20.0);
        assert!(
            fits.iter()
                .all(|area| near(area.height(), 20.0))
        );
        let large = areas(&both, 25.0);
        assert!(near(large[1].right(), 1000.0), "{large:?}");
        assert!(
            large[0].height() < 25.0,
            "with the wide one: {large:?}"
        );
        assert!(
            near(large[0].height(), large[1].height()),
            "{large:?}"
        );
        let listed = Block::List {
            items: vec![vec![apart(40.0)], vec![apart(10.0)]],
            first: None,
        };
        let listed = areas(&[listed], 25.0);
        assert!(near(listed[0].height(), listed[1].height()));
        let vast = areas(&[apart(10.0), apart(400.0)], 20.0);
        assert!(near(vast[0].height(), 20.0 * LEAST), "{vast:?}");
        assert!(near(vast[1].width(), 1000.0), "{vast:?}");
    }

    #[test]
    fn gaps_look_even_and_a_heading_is_nearest_to_what_it_is_over() {
        let em = 65_536.0 * 12.0;
        let para = || Block::Para(vec![text("Hill")]);
        let blocks = [
            para(),
            para(),
            Block::Heading {
                text: vec![text("Hill")],
                level: 2,
            },
            para(),
            Block::Math(Figure {
                object: Hash::of(b"svg"),
                height: Sp(em as i64),
                width: Sp(em as i64),
            }),
            para(),
        ];
        let laid = flow(&blocks, 1000.0, 100.0);
        let ys: Vec<f32> = texts(&laid)
            .into_iter()
            .map(|(_, y)| y + 80.0)
            .collect();
        let step = |n: usize| ys[n + 1] - ys[n];
        assert!(step(1) > step(0) && step(0) > step(2), "{ys:?}");
        let area = laid
            .marks
            .iter()
            .find_map(|mark| match mark {
                Mark::Figure { area, .. } => Some(*area),
                _ => None,
            })
            .unwrap();
        let above = area.bottom() - area.height() - ys[3];
        let below = ys[4] - 70.0 - area.bottom();
        assert!(
            (above - below).abs() < 15.0,
            "{above} and {below}"
        );
    }

    #[test]
    fn a_heading_is_larger_the_higher_it_ranks_and_never_thinned() {
        let wide = |block: Block| {
            flow(&[block], 1000.0, 30.0)
                .marks
                .iter()
                .find_map(|mark| match mark {
                    Mark::Text { path, .. } => Some(path.bounds().width()),
                    _ => None,
                })
                .unwrap()
        };
        let heading = |level, text| Block::Heading { text, level };
        let words = || vec![text("Momentum")];
        let strong = || vec![Inline::Strong(words())];
        let ranks: Vec<f32> = [1, 2, 3]
            .into_iter()
            .map(|level| wide(heading(level, words())))
            .chain([wide(Block::Para(strong()))])
            .collect();
        assert!(
            ranks.is_sorted_by(|a, b| *a > *b * 1.1),
            "each stands out from the next: {ranks:?}"
        );
        assert_eq!(wide(heading(2, strong())), ranks[1]);
    }

    #[test]
    fn an_indent_is_dropped_rather_than_left_alone_on_a_row() {
        let code = format!("        {}", "x".repeat(74));
        let blocks = vec![Block::Code {
            lang: String::new(),
            text: code,
        }];
        let laid = flow(&blocks, 1220.0, 30.0);
        let xs = texts(&laid);
        assert_eq!(xs.len(), 1, "one word: {xs:?}");
        assert!(xs[0].0 < 5.0, "at the start of its row");
        assert!(laid.height < 50.0, "one row: {}", laid.height);
    }

    #[test]
    fn code_keeps_its_indents_and_a_tab_is_a_gap_four_spaces_wide() {
        let code = "fn f() {\n    let x;\n\tx\n}";
        let blocks = vec![Block::Code {
            lang: String::new(),
            text: code.into(),
        }];
        let laid = flow(&blocks, 1220.0, 30.0);
        let words = words(&blocks, &laid);
        let said: Vec<&str> = words
            .iter()
            .map(|(_, word, _)| word.as_str())
            .collect();
        assert_eq!(said, ["fn", "f()", "{", "let", "x;", "x", "}"]);
        let space = Line::set(Face::Mono, " ", 30.0 * CODE, REGULAR).width;
        let indent = words[3].0 - words[0].0;
        assert!(
            (indent - 4.0 * space).abs() < 1.0,
            "four spaces: {indent}"
        );
        let tab = words[5].0 - words[3].0;
        assert!(
            tab.abs() < 2.0,
            "a tab is four spaces, but for the ink"
        );
        let prose = vec![Block::Para(vec![text("a\tb")])];
        let xs = texts(&flow(&prose, 1220.0, 30.0));
        assert_eq!(xs.len(), 2, "nothing drawn for the tab");
        let space = Line::set(Face::Serif, " ", 30.0, REGULAR).width;
        assert!(xs[1].0 - xs[0].0 > 4.0 * space, "a wide gap");
    }

    #[test]
    fn list_items_hang_clear_of_the_widest_number() {
        let item = |_| vec![Block::Para(vec![text("mmm")])];
        let blocks = vec![Block::List {
            items: (0..12).map(item).collect(),
            first: Some(NonZeroU32::MIN),
        }];
        let laid = flow(&blocks, 1220.0, 30.0);
        let ink: Vec<(f32, f32)> = laid
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Text { at, path, .. } => {
                    Some((at.0, at.0 + path.bounds().right()))
                },
                _ => None,
            })
            .collect();
        ink.chunks(2).for_each(|pair| {
            let gap = (pair[1].0 - pair[0].1).max(pair[0].0 - pair[1].1);
            assert!(gap > 0.2 * 30.0, "{pair:?}");
        });
    }

    #[test]
    fn the_cells_of_a_row_share_a_baseline_words_and_formulas_alike() {
        let em = 65_536.0 * 12.0;
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp((em * 0.7) as i64),
            width: Sp(em as i64),
        };
        let depth = Sp(0);
        let math = vec![Inline::Math { depth, figure }];
        let row = vec![vec![text("x")], math];
        let laid = flow(&[Block::Table(vec![row])], 1220.0, 30.0);
        let foot = |mark: &Mark| match mark {
            Mark::Text { at, path, .. } => Some(at.1 + path.bounds().bottom()),
            Mark::Figure { area, .. } => Some(area.bottom()),
            Mark::Bar { .. } => None,
        };
        let feet: Vec<f32> = laid
            .marks
            .iter()
            .filter_map(foot)
            .collect();
        assert_eq!(feet.len(), 2);
        assert!((feet[0] - feet[1]).abs() < 1.0, "{feet:?}");
    }

    #[test]
    fn each_word_knows_its_characters_in_the_plain_text() {
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp(40),
            width: Sp(90),
        };
        let blocks = vec![
            Block::Heading {
                text: vec![text("Answer")],
                level: 2,
            },
            Block::Para(vec![
                text("It is "),
                Inline::Math {
                    depth: Sp(8),
                    figure,
                },
                Inline::Emph(vec![text(", roughly.")]),
            ]),
            Block::List {
                items: vec![
                    vec![Block::Para(vec![text("one")])],
                    vec![Block::Para(vec![text("two")])],
                ],
                first: None,
            },
        ];
        let laid = flow(&blocks, 800.0, 30.0);
        let words: Vec<String> = words(&blocks, &laid)
            .into_iter()
            .map(|(_, word, _)| word)
            .collect();
        assert_eq!(
            words,
            [
                "Answer", "It", "is", ",", "roughly.", "one", "two"
            ],
            "each word reads back from the plain text"
        );
    }

    #[test]
    fn a_paragraph_breaks_into_lines_within_its_width() {
        let para = Block::Para(vec![text(
            "one two three four five six seven eight nine ten",
        )]);
        let wide = flow(slice::from_ref(&para), 2000.0, 20.0);
        let narrow = flow(&[para], 150.0, 20.0);
        let lines = |flow: &Flow| {
            let mut ys: Vec<f32> = texts(flow)
                .iter()
                .map(|(_, y)| *y)
                .collect();
            ys.sort_by(f32::total_cmp);
            let starts = ys
                .windows(2)
                .filter(|pair| pair[1] - pair[0] > 10.0);
            1 + starts.count()
        };
        assert_eq!(lines(&wide), 1);
        assert!(lines(&narrow) >= 4, "{} lines", lines(&narrow));
        assert!(
            texts(&narrow)
                .iter()
                .all(|(x, _)| *x < 150.0)
        );
        assert!(narrow.height > wide.height);
    }

    #[test]
    fn a_word_wider_than_the_column_is_cut_to_fit() {
        let url = format!("https://example.org/{}", "segment/".repeat(30));
        let said = format!("see {url} here");
        let blocks = vec![Block::Para(vec![text(&said)])];
        let words = words(&blocks, &flow(&blocks, 300.0, 20.0));
        assert!(words.len() > 3, "the address in parts");
        assert!(
            words
                .iter()
                .all(|(_, _, right)| *right <= 300.5),
            "{words:?}"
        );
        let read: String = words
            .into_iter()
            .map(|(_, word, _)| word)
            .collect();
        assert_eq!(
            read,
            format!("see{url}here"),
            "every character, once"
        );
    }

    #[test]
    fn blocks_stack_and_figures_sit_on_the_line() {
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp(12 * 65_536),
            width: Sp(24 * 65_536),
        };
        let blocks = vec![
            Block::Heading {
                text: vec![text("Title")],
                level: 1,
            },
            Block::Para(vec![
                text("Let"),
                Inline::Math {
                    depth: Sp(3 * 65_536),
                    figure,
                },
                text("be."),
            ]),
            Block::Quote(vec![Block::Para(vec![text("quoted")])]),
            Block::List {
                items: vec![vec![Block::Para(vec![text("a")])]],
                first: Some(NonZeroU32::MIN),
            },
        ];
        let laid = flow(&blocks, 800.0, 24.0);
        let ys: Vec<f32> = texts(&laid)
            .iter()
            .map(|(_, y)| *y)
            .collect();
        assert!(
            ys.windows(2)
                .all(|pair| pair[1] >= pair[0] - 12.0),
            "words go down, block by block: {ys:?}"
        );
        let figure = laid
            .marks
            .iter()
            .find_map(|mark| match mark {
                Mark::Figure { area, .. } => Some(*area),
                _ => None,
            });
        let area = figure.unwrap();
        assert!(
            (area.width() - 48.0).abs() < 0.5,
            "twice the em, as 24 is 12"
        );
        let baseline = laid
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Text { at, path, .. } => {
                    Some(at.1 + path.bounds().height())
                },
                _ => None,
            })
            .nth(1)
            .unwrap();
        assert!(
            (area.bottom() - baseline - 6.0).abs() < 1.0,
            "its depth below the line of \"Let\", which has no descender"
        );
        let bars = laid
            .marks
            .iter()
            .filter(|mark| matches!(mark, Mark::Bar { .. }))
            .count();
        assert_eq!(bars, 1, "the quote's");
    }
}
