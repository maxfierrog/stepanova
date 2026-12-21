//! # Flow Module
//!
//! Rich text laid out at a width, as replies are set in the session design:
//! each block below the one before, each paragraph broken into lines word
//! by word, a word that would pass the width starting the next line. Words
//! are shaped one by one in Literata; emphasis is italic, strong text
//! heavier, code grey. Headings are in Inter, as in the interface. A
//! formula sits on the line, as far below the baseline as its depth, and is
//! sized with the text: its figure is measured for text at 12 points; one
//! set apart is centred. List items hang from their markers; quotes are
//! indented, with a bar beside them; a table's cells share its width
//! equally. Positions are in pixels, from the flow's top left.

use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::richtext::Inline;
use tiny_skia::Path;
use tiny_skia::Rect;
use tiny_skia::Transform;

use std::sync::Arc;

use crate::ui::text::Face;
use crate::ui::text::Line;

/* CONSTANTS */

/// Scaled points in the 12 points a figure is measured for.
const MEASURE: f32 = 12.0 * 65_536.0;
/// The gap between blocks, in ems.
const GAP: f32 = 0.8;
/// The distance between baselines, in ems.
const LEADING: f32 = 1.5;
/// How far quotes are indented, in ems.
const INDENT: f32 = 1.4;
/// How far list items hang from their markers, in ems.
const HANG: f32 = 0.9;
/// The gap between list items, in ems.
const ITEMS: f32 = 0.4;
/// The weight of strong text.
const HEAVY: f32 = 650.0;
/// The weight of headings.
const HEADING: f32 = 500.0;
/// The weight of the rest.
const REGULAR: f32 = 400.0;
/// The tone of code: 0 is black, 255 white.
const GREY: u8 = 96;

/* ENUMERATIONS */

/// Something a flow shows.
#[derive(Debug)]
pub(crate) enum Mark {
    /// A shaped word, its outline's top left corner at `at`, from which
    /// its path is drawn.
    Text {
        path: Arc<Path>,
        at: (f32, f32),
        tone: u8,
    },
    /// A formula or an image, over `area`.
    Figure { area: Rect, object: Hash },
    /// A bar, such as a quote's or a table's rule.
    Bar { area: Rect, tone: u8 },
}

/// A piece of a paragraph, before it is placed.
enum Piece {
    /// A word, shaped.
    Word { line: Line, tone: u8 },
    /// A figure, its size and depth in pixels.
    Figure {
        figure: Figure,
        size: (f32, f32),
        depth: f32,
    },
    /// A space this wide.
    Space(f32),
    /// The end of a line.
    Break,
}

/* API STRUCTURES */

/// Rich text laid out: what it shows, and how tall it is.
#[derive(Debug)]
pub(crate) struct Flow {
    pub(crate) marks: Vec<Mark>,
    pub(crate) height: f32,
}

/// How runs are set: their face, size, weight and tone.
#[derive(Clone, Copy)]
struct Style {
    weight: f32,
    face: Face,
    size: f32,
    tone: u8,
}

/* IMPLEMENTATIONS */

/// `blocks` laid out `width` pixels wide, the text `size` pixels to the
/// em.
pub(crate) fn flow(blocks: &[Block], width: f32, size: f32) -> Flow {
    let mut marks = Vec::new();
    let height = stack(blocks, (0.0, width), size, &mut marks);
    Flow { marks, height }
}

/// Lays `blocks` out between `left` and `right`, from the top, adding
/// their marks to `marks`. Returns their height.
fn stack(
    blocks: &[Block],
    (left, right): (f32, f32),
    size: f32,
    marks: &mut Vec<Mark>,
) -> f32 {
    blocks
        .iter()
        .enumerate()
        .fold(0.0, |top, (n, block)| {
            let gap = if n == 0 { 0.0 } else { GAP * size };
            let mut placed = Vec::new();
            let tall = one(block, (left, right), size, &mut placed);
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top + gap)),
            );
            top + gap + tall
        })
}

/// Lays `block` out between `left` and `right`, from the top. Returns its
/// height.
fn one(
    block: &Block,
    span: (f32, f32),
    size: f32,
    marks: &mut Vec<Mark>,
) -> f32 {
    let body = Style {
        weight: REGULAR,
        face: Face::Serif,
        tone: 0,
        size,
    };
    match block {
        Block::Heading { text, level } => {
            let scale = match level {
                1 | 2 => 34.0 / 30.0,
                _ => 1.0,
            };
            let style = Style {
                size: size * scale,
                face: Face::Inter,
                weight: HEADING,
                ..body
            };
            lines(&pieces(text, style), span, style, marks)
        },
        Block::List { items, ordered } => {
            list(items, *ordered, span, size, marks)
        },
        Block::Code { text, .. } => {
            let style = Style { tone: GREY, ..body };
            let words = vec![Inline::Text(text.trim_end().to_owned())];
            lines(&pieces(&words, style), span, style, marks)
        },
        Block::Math(figure) => {
            let (wide, tall) = scaled(figure, size, span.1 - span.0);
            let x = span.0 + (span.1 - span.0 - wide).max(0.0) / 2.0;
            push_figure(marks, figure.object, (x, 0.0, wide, tall));
            tall
        },
        Block::Image(figure) => {
            let (wide, tall) = scaled(figure, size, span.1 - span.0);
            push_figure(marks, figure.object, (span.0, 0.0, wide, tall));
            tall
        },
        Block::Table(rows) => table(rows, span, body, marks),
        Block::Quote(blocks) => {
            let inner = (span.0 + INDENT * size, span.1);
            let tall = stack(blocks, inner, size, marks);
            let bar =
                Rect::from_xywh(span.0 + 0.3 * size, 0.0, 0.15 * size, tall);
            marks.extend(bar.map(|area| Mark::Bar { area, tone: 160 }));
            tall
        },
        Block::Para(text) => lines(&pieces(text, body), span, body, marks),
    }
}

/// Lays out list `items`, numbered if `ordered`, between `left` and
/// `right`. Returns its height.
fn list(
    items: &[Vec<Block>],
    ordered: bool,
    (left, right): (f32, f32),
    size: f32,
    marks: &mut Vec<Mark>,
) -> f32 {
    let inner = (left + HANG * size, right);
    items
        .iter()
        .enumerate()
        .fold(0.0, |top, (n, item)| {
            let gap = if n == 0 { 0.0 } else { ITEMS * size };
            let mut placed = Vec::new();
            let tall = stack(item, inner, size, &mut placed);
            let marker = match ordered {
                true => format!("{}.", n + 1),
                false => "•".to_owned(),
            };
            let line = Line::set(Face::Serif, &marker, size, REGULAR);
            if let Some(path) = line.path {
                placed.extend(word(path, (left, line.ascent), 0));
            }
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top + gap)),
            );
            top + gap + tall
        })
}

/// Lays out table `rows` between `left` and `right`, its cells sharing
/// the width, a rule under each row. Returns its height.
fn table(
    rows: &[Vec<Vec<Inline>>],
    (left, right): (f32, f32),
    style: Style,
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
    rows.iter()
        .enumerate()
        .fold(0.0, |top, (n, row)| {
            let head = Style {
                weight: if n == 0 { HEAVY } else { style.weight },
                ..style
            };
            let mut placed = Vec::new();
            let tall =
                row.iter()
                    .enumerate()
                    .fold(0.0f32, |tall, (c, cell)| {
                        let x = left + c as f32 * (wide + gap);
                        tall.max(lines(
                            &pieces(cell, head),
                            (x, x + wide),
                            head,
                            &mut placed,
                        ))
                    });
            let below = top + tall + 0.3 * style.size;
            marks.extend(
                placed
                    .into_iter()
                    .map(|mark| moved(mark, top)),
            );
            let rule = Rect::from_xywh(left, below, right - left, 1.0);
            marks.extend(rule.map(|area| Mark::Bar { area, tone: 160 }));
            below + 0.4 * style.size
        })
}

/// `runs` as pieces, set in `style`, emphasis and strength nested.
fn pieces(runs: &[Inline], style: Style) -> Vec<Piece> {
    runs.iter()
        .flat_map(|run| match run {
            Inline::Math { figure, depth } => {
                let size = scaled(figure, style.size, f32::MAX);
                let depth = depth.0 as f32 / MEASURE * style.size;
                vec![Piece::Figure {
                    figure: *figure,
                    depth,
                    size,
                }]
            },
            Inline::Strong(runs) => pieces(
                runs,
                Style {
                    weight: HEAVY,
                    ..style
                },
            ),
            Inline::Emph(runs) => pieces(
                runs,
                Style {
                    face: match style.face {
                        Face::Serif | Face::Italic => Face::Italic,
                        Face::Inter => Face::Inter,
                    },
                    ..style
                },
            ),
            Inline::Code(text) => words(
                text,
                Style {
                    tone: GREY,
                    ..style
                },
            ),
            Inline::Text(text) => words(text, style),
        })
        .collect()
}

/// `text` as words and the spaces and breaks between them.
fn words(text: &str, style: Style) -> Vec<Piece> {
    let set =
        |text: &str| Line::set(style.face, text, style.size, style.weight);
    let space = set(" ").width;
    text.split('\n')
        .enumerate()
        .flat_map(|(n, line)| {
            let broken = (n > 0).then_some(Piece::Break);
            let parts = line
                .split(' ')
                .enumerate()
                .flat_map(move |(k, word)| {
                    let gap = (k > 0).then_some(Piece::Space(space));
                    let shaped = (!word.is_empty()).then(|| Piece::Word {
                        line: set(word),
                        tone: style.tone,
                    });
                    gap.into_iter().chain(shaped)
                });
            broken
                .into_iter()
                .chain(parts)
                .collect::<Vec<Piece>>()
        })
        .collect()
}

/// Places `pieces` in lines between `left` and `right`, from the top,
/// `style` setting the leading. Returns their height.
fn lines(
    pieces: &[Piece],
    (left, right): (f32, f32),
    style: Style,
    marks: &mut Vec<Mark>,
) -> f32 {
    let leading = LEADING * style.size;
    let mut rows: Vec<Vec<&Piece>> = vec![Vec::new()];
    let mut x = 0.0;
    pieces
        .iter()
        .for_each(|piece| x = add(&mut rows, piece, x, right - left));
    rows.iter()
        .enumerate()
        .fold(0.0, |top, (n, row)| {
            let (rise, fall) = extent(row, style.size);
            let baseline = top
                + rise.max(if n == 0 {
                    0.8 * style.size
                } else {
                    leading - fall
                });
            place(row, left, baseline, marks);
            baseline + fall.max(0.3 * style.size)
        })
}

/// Adds `piece` to the last of `rows`, which reaches `x`, or to a new row
/// if it is a break or would pass `room`; a space that would start a row,
/// or pass the room, is dropped. Returns how far the last row reaches.
fn add<'a>(
    rows: &mut Vec<Vec<&'a Piece>>,
    piece: &'a Piece,
    x: f32,
    room: f32,
) -> f32 {
    if matches!(piece, Piece::Break) {
        rows.push(Vec::new());
        return 0.0;
    }
    let wide = width(piece);
    let start = rows
        .last()
        .is_none_or(Vec::is_empty);
    let full = x + wide > room && !start;
    if matches!(piece, Piece::Space(_)) && (full || start) {
        return x;
    }
    if full {
        rows.push(Vec::new());
    }
    if let Some(row) = rows.last_mut() {
        row.push(piece);
    }
    if full { wide } else { x + wide }
}

/// Places the pieces of `row` from `left` along `baseline`.
fn place(row: &[&Piece], left: f32, baseline: f32, marks: &mut Vec<Mark>) {
    row.iter().fold(left, |x, piece| {
        match piece {
            Piece::Word { line, tone } => {
                if let Some(path) = line.path.clone() {
                    marks.extend(word(path, (x, baseline), *tone));
                }
            },
            Piece::Figure {
                figure,
                size,
                depth,
            } => {
                let y = baseline + depth - size.1;
                push_figure(marks, figure.object, (x, y, size.0, size.1));
            },
            Piece::Space(_) | Piece::Break => {},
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
            Piece::Space(_) | Piece::Break => (rise, fall),
        },
    )
}

/// How wide `piece` is.
fn width(piece: &Piece) -> f32 {
    match piece {
        Piece::Figure { size, .. } => size.0,
        Piece::Word { line, .. } => line.width,
        Piece::Space(wide) => *wide,
        Piece::Break => 0.0,
    }
}

/// The size `figure` is drawn at with text `size` pixels to the em, no
/// wider than `room`.
fn scaled(figure: &Figure, size: f32, room: f32) -> (f32, f32) {
    let px = |sp: Sp| sp.0 as f32 / MEASURE * size;
    let (wide, tall) = (px(figure.width), px(figure.height));
    let fit = (room / wide.max(1.0)).min(1.0);
    (wide * fit, tall * fit)
}

/// The word whose outline is `path`, from its baseline's left end, set
/// there at `at`, in `tone`: its path moved to start at its top left.
fn word(path: Path, at: (f32, f32), tone: u8) -> Option<Mark> {
    let bounds = path.bounds();
    let back = Transform::from_translate(-bounds.left(), -bounds.top());
    let path = Arc::new(path.transform(back)?);
    let at = (at.0 + bounds.left(), at.1 + bounds.top());
    Some(Mark::Text { path, at, tone })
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
fn moved(mark: Mark, dy: f32) -> Mark {
    let shift = |area: Rect| {
        Rect::from_xywh(
            area.x(),
            area.y() + dy,
            area.width(),
            area.height(),
        )
        .unwrap_or(area)
    };
    match mark {
        Mark::Text { at, path, tone } => Mark::Text {
            at: (at.0, at.1 + dy),
            path,
            tone,
        },
        Mark::Figure { area, object } => Mark::Figure {
            area: shift(area),
            object,
        },
        Mark::Bar { area, tone } => Mark::Bar {
            area: shift(area),
            tone,
        },
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::slice;

    fn text(words: &str) -> Inline {
        Inline::Text(words.into())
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
                ordered: true,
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
