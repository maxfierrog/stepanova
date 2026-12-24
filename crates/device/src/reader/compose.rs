//! # Compose Module
//!
//! Sets a book's text on pages as large as the screen: a column of lines
//! between the margins, clear of the panels, or, on a screen wide enough,
//! two. Paragraphs are broken into lines, words hyphenated where the book is
//! in English, and justified, unless the book has them otherwise; several
//! threads share them. Then they fill the columns in order: a heading stays
//! with what it heads, no line of a paragraph is left alone at the top or
//! the foot of a column, and what starts a page in the book starts one here.

use std::collections::HashMap;
use std::ops::Range;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::thread;

use hypher::Lang;
use hypher::hyphenate;
use stepanova_epub::text::Align;
use stepanova_epub::text::Case;
use stepanova_epub::text::Kind;
use stepanova_epub::text::Para;
use stepanova_epub::text::Style;
use stepanova_epub::text::Text;
use stepanova_ui::text::Face;
use stepanova_ui::text::Sort;

use crate::reader::breaks::Bit;
use crate::reader::breaks::breaks;
use crate::reader::edition::Held;
use crate::reader::edition::Leaf;
use crate::reader::edition::Look;
use crate::reader::edition::Row;
use crate::reader::edition::Spec;
use crate::reader::edition::Word;
use crate::reader::setting::Measure;

/* CONSTANTS */

/// What stands in for a paragraph that cannot be set.
const LOST: &str = "A paragraph that cannot be shown.";
/// The room above the text and below it, clear of a panel at the top.
const HEAD: f32 = 118.0;
const FOOT: f32 = 96.0;
/// The room between two columns, in ems, and the least a column holds.
const GUTTER: f32 = 2.6;
const NARROW: f32 = 18.0;
/// The weights of text, and of bold text.
const REGULAR: f32 = 400.0;
const HEAVY: f32 = 680.0;
/// The size of small capitals to that of the capitals beside them, and of
/// typed text to that of the text around it, its letters being wide.
const SMALL: f32 = 0.8;
const TYPED: f32 = 0.88;
/// The distance between lines larger than the book's type, in ems.
const LARGE: f32 = 1.24;
/// Where the baseline of a line is below its middle, in ems.
const BASE: f32 = 0.33;
/// The fewest letters of a word that may be parted with a hyphen.
const PARTED: usize = 6;
/// How wide a tab's gap is, in ems.
const TAB: f32 = 2.0;
/// The room between an item and what hangs before it, in ems.
const HANG: f32 = 0.5;
/// The most an image is enlarged: a pixel of a book's is a 96th of an inch.
const ENLARGED: f32 = 229.0 / 96.0;
/// The widest a gap between words is made to fill a line, to what it is: a
/// line that would need more ends short.
const WIDEST: f32 = 3.0;
/// How much of the room across a line between two parts takes.
const RULE: f32 = 0.3;
/// The room around an image, in ems.
const AROUND: f32 = 0.6;
/// The fewest lines of a paragraph a column starts or ends with.
const KEPT: usize = 2;
/// The most characters of what an image is said to be that are shown.
const NOTED: usize = 160;
/// How many threads set paragraphs.
const HANDS: usize = 4;

/* API STRUCTURES */

/// A book, read.
#[derive(Default)]
pub(crate) struct Read {
    /// The size of each of its images that can be shown.
    pub(crate) plates: HashMap<String, (u32, u32)>,
    /// Whether it is in English.
    pub(crate) english: bool,
    /// Its text.
    pub(crate) text: Text,
}

/* STRUCTURES */

/// The columns of a page: how many, how wide and tall, how far apart, and
/// where the first starts.
#[derive(Clone, Copy)]
struct Room {
    corner: (f32, f32),
    size: (f32, f32),
    columns: usize,
    apart: f32,
}

/// A paragraph set, its lines from its own top left corner.
#[derive(Default)]
struct Block {
    rows: Vec<Row>,
    above: f32,
    fresh: bool,
    head: bool,
}

/// What sets paragraphs: the book and its looks, the room across, and what
/// it has measured so far.
struct Setter<'a> {
    widths: Vec<HashMap<String, f32>>,
    sorts: Vec<Option<Sort>>,
    looks: &'a [Look],
    measure: Measure,
    read: &'a Read,
    size: (f32, f32),
}

/// What fills pages with paragraphs.
struct Filler {
    leaves: Vec<Leaf>,
    column: usize,
    room: Room,
    y: f32,
}

/// A paragraph being broken into lines: what it is made of, and which
/// characters, in which look, each of that shows.
#[derive(Default)]
struct Line {
    held: Vec<(Range<u32>, u16)>,
    bits: Vec<Bit>,
}

/* IMPLEMENTATIONS */

/// `read` set for `spec`: the looks its text is in, and its pages, one at
/// least; nothing once it is not `wanted` any more.
pub(crate) fn compose(
    read: &Read,
    spec: &Spec,
    wanted: impl Fn() -> bool + Sync,
) -> Option<(Vec<Look>, Vec<Leaf>)> {
    let measure = Measure::of(&spec.setting);
    let room = Room::of(spec.size, &measure);
    let looks = looks(&read.text, &measure);
    let blocks: Vec<Block> = thread::scope(|scope| {
        let hands: Vec<_> = shares(&read.text.paras)
            .into_iter()
            .map(|paras| {
                let mut setter = Setter {
                    widths: vec![HashMap::new(); looks.len()],
                    sorts: looks
                        .iter()
                        .map(|_| None)
                        .collect(),
                    looks: &looks,
                    size: room.size,
                    measure,
                    read,
                };
                let wanted = &wanted;
                scope.spawn(move || {
                    paras
                        .iter()
                        .take_while(|_| wanted())
                        .map(|para| setter.sure(para))
                        .collect::<Vec<Block>>()
                })
            })
            .collect();
        hands
            .into_iter()
            .flat_map(|hand| hand.join().unwrap_or_default())
            .collect()
    });
    let whole = blocks.len() == read.text.paras.len();
    (whole && wanted()).then(|| (looks, filled(blocks, room)))
}

/* Utilities for compose */

/// `paras` in as many parts as there are threads, about as long.
fn shares(paras: &[Para]) -> Vec<&[Para]> {
    let end = paras
        .last()
        .map_or(0, |para| para.chars.end);
    let part = end / HANDS as u32 + 1;
    paras
        .chunk_by(|a, b| a.chars.start / part == b.chars.start / part)
        .collect()
}

/// The looks of `text`, the plain one first.
fn looks(text: &Text, measure: &Measure) -> Vec<Look> {
    let start = vec![Look::of(&Style::default(), false, measure)];
    text.paras
        .iter()
        .flat_map(|para| &para.runs)
        .flat_map(|run| {
            [false, true]
                .into_iter()
                .filter(|small| run.style.caps || !small)
                .map(|small| Look::of(&run.style, small, measure))
        })
        .fold(start, |mut looks, look| {
            if !looks.contains(&look) {
                looks.push(look);
            }
            looks
        })
}

/// Where a line aligned as `align` says starts, `slack` being the room left
/// over, and what its gaps, `gaps` in all, are stretched by: only a line
/// justified that is not the `last` is filled, or one too full drawn in.
fn aligned(align: Align, slack: f32, (gaps, last): (f32, bool)) -> (f32, f32) {
    match align {
        Align::Justify if gaps > 0.0 && (!last || slack < 0.0) => {
            let stretch = 1.0 + slack / gaps;
            (0.0, if stretch > WIDEST { 1.0 } else { stretch })
        },
        Align::Justify | Align::Left => (0.0, 1.0),
        Align::Center => (slack / 2.0, 1.0),
        Align::Right => (slack, 1.0),
    }
}

/// `blocks` on pages of `room`, an image that is alone on one in its middle.
fn filled(blocks: Vec<Block>, room: Room) -> Vec<Leaf> {
    let after = after(&blocks);
    let mut filler = Filler {
        leaves: vec![Leaf::default()],
        column: 0,
        y: 0.0,
        room,
    };
    blocks
        .into_iter()
        .zip(after)
        .for_each(|(block, after)| filler.take(block, after));
    let half = (room.size.0 + room.apart) / 2.0;
    let aside = half * (room.columns - 1) as f32;
    let alone = |leaf: &Leaf| {
        let mut held = leaf
            .rows
            .iter()
            .filter(|row| !row.blank());
        matches!(
            held.next().map(|row| &row.held),
            Some(Held::Plate(_))
        ) && held.next().is_none()
    };
    filler
        .leaves
        .into_iter()
        .map(|leaf| match alone(&leaf) {
            true => leaf.aside(aside),
            false => leaf,
        })
        .collect()
}

/// The room what must stay with each of `blocks`, if it is a heading, takes
/// after it: the first lines of the next, and all of the next if that is a
/// heading too, with what must stay with it.
fn after(blocks: &[Block]) -> Vec<f32> {
    let mut after: Vec<f32> = blocks
        .iter()
        .rev()
        .scan(0.0, |ahead, block| {
            let here = *ahead;
            let first = block.rows.iter().take(KEPT);
            let kept = match block.head {
                false => first.map(|row| row.area.3).sum(),
                true => block.tall() + here,
            };
            *ahead = if block.fresh { 0.0 } else { block.above + kept };
            Some(here)
        })
        .collect();
    after.reverse();
    after
}

impl Look {
    /// What `style` comes to in a book set as `measure` says, of its small
    /// capitals if `small`.
    fn of(style: &Style, small: bool, measure: &Measure) -> Self {
        let (upright, italic) = measure.faces;
        let face = match (style.typed, style.italic) {
            (true, _) => Face::Mono,
            (false, true) => italic.unwrap_or(upright),
            (false, false) => upright,
        };
        let part = if small { SMALL } else { 1.0 };
        let part = if style.typed { part * TYPED } else { part };
        Self {
            case: if small { Case::Upper } else { style.case },
            weight: if style.bold { HEAVY } else { REGULAR },
            size: style.size * measure.size * part,
            slant: style.italic && face != Face::Italic,
            rise: style.rise * measure.size,
            face,
        }
    }
}

impl Room {
    /// The columns of a `size` screen for text set as `measure` says.
    fn of(size: (i32, i32), measure: &Measure) -> Self {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let wide = (w - 2.0 * measure.margin).max(1.0);
        let apart = GUTTER * measure.size;
        let half = (wide - apart) / 2.0;
        let two = w > h && half >= NARROW * measure.size;
        Self {
            size: (if two { half } else { wide }, h - HEAD - FOOT),
            corner: (measure.margin, HEAD),
            columns: if two { 2 } else { 1 },
            apart,
        }
    }
}

impl Block {
    /// How tall its lines are together.
    fn tall(&self) -> f32 {
        self.rows
            .iter()
            .map(|row| row.area.3)
            .sum()
    }
}

/* Utilities for Setter */

impl Setter<'_> {
    /// `para`, set, or said to be lost: one that cannot be costs the book no
    /// other.
    fn sure(&mut self, para: &Para) -> Block {
        let set = catch_unwind(AssertUnwindSafe(|| self.block(para)));
        set.unwrap_or_else(|_| Block {
            rows: self.note(LOST.to_owned(), para.chars.clone()),
            ..Block::default()
        })
    }

    /// `para`, set.
    fn block(&mut self, para: &Para) -> Block {
        let em = self.measure.size;
        let rows = match &para.kind {
            Kind::Image(path, said) => self.plate(para, path, said),
            Kind::Text => self.rows(para),
            Kind::Rule => {
                let wide = RULE * self.size.0;
                let left = (self.size.0 - wide) / 2.0;
                let tall = self.measure.leading * em;
                vec![Row {
                    area: (left, 0.0, wide, tall),
                    chars: para.chars.clone(),
                    base: tall / 2.0,
                    held: Held::Rule,
                }]
            },
        };
        Block {
            above: para.above * em,
            fresh: para.fresh,
            head: para.head,
            rows,
        }
    }

    /// The image `path`, as large as it is meant to be, or as there is room
    /// for, or, if it cannot be shown, what it is `said` to show.
    fn plate(&mut self, para: &Para, path: &str, said: &str) -> Vec<Row> {
        let around = AROUND * self.measure.size;
        let (room, tall) = (self.size.0, self.size.1 - 2.0 * around);
        let chars = para.chars.clone();
        let Some((w, h)) = self.read.plates.get(path) else {
            let note = match said.trim() {
                "" => "A picture that cannot be shown.".to_owned(),
                said => format!("A picture that cannot be shown: {said}"),
            };
            return self.note(note, chars);
        };
        let (w, h) = (*w as f32, *h as f32);
        let scale = ENLARGED
            .min(room / w)
            .min(tall / h);
        let left = (room - w * scale) / 2.0;
        let held = Held::Plate(path.to_owned());
        let blank = |height: f32| Row {
            area: (left, 0.0, w * scale, height),
            held: Held::Words(Vec::new(), None),
            chars: chars.clone(),
            base: 0.0,
        };
        let image = Row {
            held,
            ..blank(h * scale)
        };
        vec![blank(around), image, blank(around)]
    }

    /// A line of the page's own, in the middle, saying as much of `said` as
    /// there is room for.
    fn note(&mut self, said: String, chars: Range<u32>) -> Vec<Row> {
        let room = self.size.0;
        let mut said: String = said.chars().take(NOTED).collect();
        while self.width(0, &said) > room {
            said.pop();
        }
        let wide = self.width(0, &said);
        let x = (room - wide) / 2.0;
        let word = Word {
            chars: chars.clone(),
            hyphen: false,
            look: 0,
            wide,
            x,
        };
        let (tall, base) = self.pitch(self.measure.size);
        vec![Row {
            held: Held::Words(Vec::new(), Some((said, word))),
            area: (0.0, 0.0, room, tall),
            chars,
            base,
        }]
    }

    /// The lines of `para`.
    fn rows(&mut self, para: &Para) -> Vec<Row> {
        let (em, room) = (self.measure.size, self.size.0);
        let left = para
            .left
            .of(em, room)
            .clamp(0.0, 0.5 * room);
        let right = para
            .right
            .of(em, room)
            .clamp(0.0, 0.4 * room);
        let across = room - left - right;
        let indent = match para.align {
            Align::Justify | Align::Left => para.indent.of(em, room),
            Align::Center | Align::Right => 0.0,
        };
        let indent = indent.clamp(-left, 0.5 * across);
        let line = self.line(para, across);
        let ragged = para.align != Align::Justify;
        let ends = breaks(&line.bits, (across - indent, across), ragged);
        let starts = [0]
            .into_iter()
            .chain(ends.iter().map(|end| end + 1));
        let mut rows: Vec<Row> = starts
            .zip(&ends)
            .enumerate()
            .map(|(n, (from, to))| {
                let indent = if n == 0 { indent } else { 0.0 };
                let room = (left + indent, across - indent);
                self.empty(&line, from..*to, room)
                    .unwrap_or_else(|| {
                        self.row(&line, from..*to, room, para.align)
                    })
            })
            .filter(|row| !row.chars.is_empty())
            .collect();
        if let (Some(row), Some(said)) = (rows.first_mut(), &para.marker) {
            let wide = self.width(0, said);
            let word = Word {
                x: (left + indent - wide - HANG * em).max(0.0),
                chars: row.chars.clone(),
                hyphen: false,
                look: 0,
                wide,
            };
            if let Held::Words(_, marker) = &mut row.held {
                *marker = Some((said.clone(), word));
            }
        }
        rows
    }

    /// What `para` is made of, no part of it wider than `room`.
    fn line(&mut self, para: &Para, room: f32) -> Line {
        let mut line = Line::default();
        let read = self.read;
        let english = read.english && !para.head;
        para.runs.iter().for_each(|run| {
            let parts = english && !run.style.typed;
            let look = |small| {
                let look = Look::of(&run.style, small, &self.measure);
                self.looks
                    .iter()
                    .position(|other| *other == look)
                    .unwrap_or(0) as u16
            };
            let looks = (look(false), look(run.style.caps));
            let chars = read.text.slice(run.chars.clone());
            let mut at = run.chars.start;
            chars
                .chunk_by(|a, b| !gap(*a) && !gap(*b))
                .for_each(|word| {
                    let end = at + word.len() as u32;
                    match word {
                        [' '] => line.push(
                            Bit::Space(self.width(looks.0, " ")),
                            (at..end, looks.0),
                        ),
                        ['\t'] => line.push(
                            Bit::Space(TAB * self.measure.size),
                            (at..end, looks.0),
                        ),
                        ['\n'] => line.push(Bit::End, (at..end, looks.0)),
                        _ => {
                            let word = (word, at);
                            self.word(&mut line, word, looks, (parts, room));
                        },
                    }
                    at = end;
                });
        });
        line
    }

    /// Adds `word`, from character `at`, to `line`, in the first of `looks`,
    /// or, its small letters, the second: with every place it may be parted
    /// at, by a hyphen if it `parts`, and any, if it is wider than `room`.
    fn word(
        &mut self,
        line: &mut Line,
        (word, at): (&[char], u32),
        looks: (u16, u16),
        (parts, room): (bool, f32),
    ) {
        let small = |c: &char| looks.0 != looks.1 && c.is_lowercase();
        let mut at = at;
        word.chunk_by(|a, b| small(a) == small(b))
            .for_each(|piece| {
                let look = if small(&piece[0]) { looks.1 } else { looks.0 };
                let hyphen = self.width(look, "-");
                syllables(piece, parts)
                    .into_iter()
                    .for_each(|(part, end)| {
                        let to = at + part.len() as u32;
                        self.solid(line, (part, at), (look, room));
                        let end = end.map(|own| if own { 0.0 } else { hyphen });
                        if let Some(wide) = end {
                            line.push(Bit::Cut(wide), (to..to, look));
                        }
                        at = to;
                    });
            });
    }

    /// Adds `part` of a word, from character `at`, to `line` whole, or, if
    /// it is wider than `room`, letter by letter.
    fn solid(
        &mut self,
        line: &mut Line,
        (part, at): (&[char], u32),
        (look, room): (u16, f32),
    ) {
        let wide = self.said(look, part);
        if wide <= room {
            let chars = at..at + part.len() as u32;
            line.push(Bit::Solid(wide), (chars, look));
            return;
        }
        part.iter()
            .zip(at..)
            .for_each(|(c, at)| {
                let wide = self.said(look, &[*c]);
                line.push(Bit::Solid(wide), (at..at + 1, look));
                line.push(Bit::Cut(0.0), (at + 1..at + 1, look));
            });
    }

    /// The line of what `bits` of `line` are, from `left` across the
    /// `room` there is, aligned as `align` says: justified, unless it is the
    /// last or ends where it must.
    fn row(
        &mut self,
        line: &Line,
        bits: Range<usize>,
        (left, room): (f32, f32),
        align: Align,
    ) -> Row {
        let end = line.bits.get(bits.end);
        let hyphen = matches!(end, Some(Bit::Cut(wide)) if *wide > 0.0);
        let mut words = self.joined(line, bits.clone());
        if let (Some(word), true) = (words.last_mut(), hyphen) {
            self.hyphenate(word);
        }
        let gaps: f32 = line.bits[bits.clone()]
            .iter()
            .map(|bit| if let Bit::Space(wide) = bit { *wide } else { 0.0 })
            .sum();
        let wide: f32 = words
            .iter()
            .map(|word| word.wide)
            .sum();
        let slack = room - wide - gaps;
        let last = matches!(end, None | Some(Bit::End));
        let (start, stretch) = aligned(align, slack, (gaps, last));
        let mut x = left + start;
        let mut set = words.iter_mut();
        self.gaps(line, bits.clone())
            .into_iter()
            .for_each(|gap| {
                x += gap * stretch;
                if let Some(word) = set.next() {
                    word.x = x;
                    x += word.wide;
                }
            });
        let size = words
            .iter()
            .map(|word| self.looks[usize::from(word.look)].size)
            .fold(0.0, f32::max);
        let (tall, base) = self.pitch(size);
        let chars = match (words.first(), words.last()) {
            (Some(first), Some(last)) => first.chars.start..last.chars.end,
            _ => 0..0,
        };
        Row {
            held: Held::Words(words, None),
            area: (left, 0.0, room, tall),
            chars,
            base,
        }
    }

    /// The line with nothing on it that `bits` of `line` are, if they stand
    /// between two breaks and are spaces at most: as [`Setter::row`] has it.
    fn empty(
        &self,
        line: &Line,
        bits: Range<usize>,
        (left, room): (f32, f32),
    ) -> Option<Row> {
        let ends = |at: usize| matches!(line.bits.get(at), Some(Bit::End));
        let blank = line
            .bits
            .get(bits.clone())?
            .iter()
            .all(|bit| matches!(bit, Bit::Space(_)));
        if !blank || !ends(bits.start.checked_sub(1)?) || !ends(bits.end) {
            return None;
        }
        let (chars, look) = line.held.get(bits.end)?.clone();
        let look = &self.looks[usize::from(look)];
        let (tall, base) = self.pitch(look.size);
        Some(Row {
            held: Held::Words(Vec::new(), None),
            area: (left, 0.0, room, tall),
            chars,
            base,
        })
    }

    /// Ends `word` with a hyphen, and makes it as wide as that is.
    fn hyphenate(&mut self, word: &mut Word) {
        let chars = self
            .read
            .text
            .slice(word.chars.clone());
        let look = &self.looks[usize::from(word.look)];
        let said = format!("{}-", look.spell(chars));
        word.wide = self.width(word.look, &said);
        word.hyphen = true;
    }

    /// The words of what `bits` of `line` are: characters of a look with
    /// nothing between them are set together.
    fn joined(&mut self, line: &Line, bits: Range<usize>) -> Vec<Word> {
        let solid: Vec<&(Range<u32>, u16)> = line.bits[bits.clone()]
            .iter()
            .zip(&line.held[bits])
            .filter(|(bit, _)| matches!(bit, Bit::Solid(_)))
            .map(|(_, held)| held)
            .collect();
        solid
            .chunk_by(|a, b| a.0.end == b.0.start && a.1 == b.1)
            .map(|parts| {
                let (first, last) = (parts[0], parts[parts.len() - 1]);
                let chars = first.0.start..last.0.end;
                let held = self.read.text.slice(chars.clone());
                Word {
                    wide: self.said(first.1, held),
                    hyphen: false,
                    look: first.1,
                    x: 0.0,
                    chars,
                }
            })
            .collect()
    }

    /// The gap before each word that [`Setter::joined`] makes of what
    /// `bits` of `line` are.
    fn gaps(&self, line: &Line, bits: Range<usize>) -> Vec<f32> {
        let mut gaps: Vec<f32> = Vec::new();
        let start: (f32, Option<&(Range<u32>, u16)>) = (0.0, None);
        line.bits[bits.clone()]
            .iter()
            .zip(&line.held[bits])
            .fold(start, |(gap, last), (bit, held)| match bit {
                Bit::Space(wide) => (gap + wide, last),
                Bit::Solid(_) => {
                    let joins = last.is_some_and(|last| {
                        last.0.end == held.0.start && last.1 == held.1
                    });
                    if !joins {
                        gaps.push(gap);
                    }
                    (0.0, Some(held))
                },
                Bit::Cut(_) | Bit::End => (gap, last),
            });
        gaps
    }

    /// How tall a line of type of `size` pixels to the em is, and where its
    /// baseline is.
    fn pitch(&self, size: f32) -> (f32, f32) {
        let em = self.measure.size;
        let tall = match size > 1.01 * em {
            true => (size * LARGE).max(em * self.measure.leading),
            false => size * self.measure.leading,
        };
        (tall, tall / 2.0 + BASE * size)
    }

    /// How wide `chars` are, in the letters look `look` has them in.
    fn said(&mut self, look: u16, chars: &[char]) -> f32 {
        let said = self.looks[usize::from(look)].spell(chars);
        self.width(look, &said)
    }

    /// How wide `said` is in look `look`, measured once.
    fn width(&mut self, look: u16, said: &str) -> f32 {
        let n = usize::from(look);
        if let Some(wide) = self.widths[n].get(said) {
            return *wide;
        }
        let sort = self.sorts[n].get_or_insert_with(|| self.looks[n].sort());
        let wide = sort.width(said);
        self.widths[n].insert(said.to_owned(), wide);
        wide
    }
}

impl Line {
    fn push(&mut self, bit: Bit, held: (Range<u32>, u16)) {
        self.held.push(held);
        self.bits.push(bit);
    }
}

/// Whether `c` parts words.
fn gap(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

/// `word` in the parts it may be broken into, each with what the line would
/// end with after it: a dash of the word's own (true), or a hyphen (false),
/// where it `parts`; nothing after the last.
fn syllables(word: &[char], parts: bool) -> Vec<(&[char], Option<bool>)> {
    let dash = |c: char| matches!(c, '-' | '–' | '—' | '/');
    let mut left = word;
    let mut found = Vec::new();
    word.chunk_by(|a, b| !dash(*a) || dash(*b))
        .for_each(|piece| {
            let start = piece
                .iter()
                .position(|c| c.is_alphabetic())
                .unwrap_or(0);
            let core: String = piece[start..]
                .iter()
                .take_while(|c| c.is_alphabetic())
                .collect();
            let count = core.chars().count();
            let lengths: Vec<usize> = match parts && count >= PARTED {
                true => hyphenate(&core, Lang::English)
                    .map(|part| part.chars().count())
                    .collect(),
                false => Vec::new(),
            };
            let inner = lengths.len().saturating_sub(1);
            let mut lead = start;
            lengths
                .iter()
                .take(inner)
                .for_each(|length| {
                    let (part, rest) = left.split_at(lead + length);
                    found.push((part, Some(false)));
                    (left, lead) = (rest, 0);
                });
            let done: usize = lengths.iter().take(inner).sum();
            let rest = match inner {
                0 => piece.len(),
                _ => piece.len() - start - done,
            };
            let (part, rest) = left.split_at(rest);
            let ends = part
                .last()
                .is_some_and(|c| dash(*c));
            found.push((part, ends.then_some(true)));
            left = rest;
        });
    if let Some((_, end)) = found.last_mut() {
        *end = None;
    }
    found
}

/* Utilities for Filler */

impl Filler {
    /// Puts `block` after what is there, `after` being the room what must
    /// stay with it takes.
    fn take(&mut self, block: Block, after: f32) {
        let empty = self.column == 0 && self.y == 0.0;
        if block.fresh && !empty {
            self.turn();
        }
        let tall = self.room.size.1;
        let need = match block.head {
            true => block.above + block.tall() + after,
            false => 0.0,
        };
        if self.y > 0.0 && self.y + need > tall {
            self.next();
        }
        if self.y > 0.0 {
            self.y += block.above;
        }
        let mut rows = block.rows;
        while !rows.is_empty() {
            let rest = rows.split_off(self.fit(&rows));
            rows.into_iter()
                .for_each(|row| self.put(row));
            if !rest.is_empty() {
                self.next();
            }
            rows = rest;
        }
    }

    /// How many of `rows` go in what is left of the column: all, or as many
    /// as leave none alone, there or after it; one at least in an empty
    /// one.
    fn fit(&self, rows: &[Row]) -> usize {
        let count = rows.len();
        let fits = rows
            .iter()
            .scan(self.y, |y, row| {
                *y += row.area.3;
                Some(*y)
            })
            .take_while(|y| *y <= self.room.size.1 + 0.5)
            .count();
        let fits = match count - fits {
            0 => return count,
            left => fits.saturating_sub(KEPT.saturating_sub(left)),
        };
        match (fits < KEPT, self.y == 0.0) {
            (true, true) => fits.max(1),
            (true, false) => 0,
            (false, _) => fits,
        }
    }

    /// Puts `row` next in the column.
    fn put(&mut self, row: Row) {
        let (left, top) = self.room.corner;
        let across = self.room.size.0 + self.room.apart;
        let (dx, dy) = (left + across * self.column as f32, top + self.y);
        self.y += row.area.3;
        let empty = self.column == 0
            && self
                .leaves
                .last()
                .is_none_or(|leaf| leaf.rows.is_empty());
        if let Some(leaf) = self.leaves.last_mut() {
            if empty {
                leaf.from = row.chars.start;
            }
            leaf.rows.push(row.moved(dx, dy));
        }
    }

    /// Goes to the next column.
    fn next(&mut self) {
        self.column += 1;
        self.y = 0.0;
        if self.column == self.room.columns {
            self.turn();
        }
    }

    /// Goes to the next page.
    fn turn(&mut self) {
        self.leaves.push(Leaf::default());
        self.column = 0;
        self.y = 0.0;
    }
}

impl Leaf {
    /// It, all it shows `dx` further right.
    fn aside(self, dx: f32) -> Self {
        let rows = self
            .rows
            .into_iter()
            .map(|row| row.moved(dx, 0.0))
            .collect();
        Self { rows, ..self }
    }
}

impl Row {
    /// Whether it is only room, with nothing in it.
    pub(super) fn blank(&self) -> bool {
        matches!(&self.held, Held::Words(words, None) if words.is_empty())
    }

    /// It, `dx` further right and `dy` further down.
    fn moved(mut self, dx: f32, dy: f32) -> Self {
        let (x, y, w, h) = self.area;
        self.area = (x + dx, y + dy, w, h);
        self.base += dy;
        if let Held::Words(words, marker) = &mut self.held {
            words
                .iter_mut()
                .chain(
                    marker
                        .iter_mut()
                        .map(|(_, word)| word),
                )
                .for_each(|word| word.x += dx);
        }
        self
    }
}

#[cfg(test)]
mod test {
    use std::iter;
    use std::sync::Arc;

    use super::*;

    use stepanova_core::epub::Setting;
    use stepanova_core::hash::Hash;
    use stepanova_epub::pack;
    use stepanova_pdf::book::Bytes;
    use tiny_skia::Color;

    use crate::reader::edition::Edition;
    use crate::reader::tome::Tome;

    const UPRIGHT: (i32, i32) = (1620, 2160);
    const SIDEWAYS: (i32, i32) = (2160, 1620);

    fn set(pages: &[&str], size: (i32, i32)) -> Edition {
        let plate = pack::png((400, 200), Color::BLACK);
        let css = b".r { text-align: right } h2 { page-break-before: always }";
        let extra: [(&str, &[u8]); 2] = [("a.css", css), ("i.png", &plate)];
        let bytes = pack::book(("T", "A"), pages, &extra);
        let tome = Tome::open(Bytes::new(bytes), Hash::of(b"t")).unwrap();
        let setting = Setting::default();
        let spec = Spec { setting, size };
        tome.want(spec);
        tome.set(spec).unwrap()
    }

    fn prose(words: usize) -> String {
        let said = [
            "the",
            "philosopher",
            "was",
            "unquestionably",
            "of",
            "it",
        ];
        said.into_iter()
            .cycle()
            .take(words)
            .collect::<Vec<&str>>()
            .join(" ")
    }

    /// The rows of all the pages of `edition` that hold words, with the
    /// words.
    fn lines(edition: &Edition) -> Vec<(usize, &Row, &[Word])> {
        edition
            .leaves()
            .iter()
            .enumerate()
            .flat_map(|(n, leaf)| iter::repeat(n).zip(&leaf.rows))
            .filter_map(|(n, row)| match &row.held {
                Held::Words(words, _) => Some((n, row, &words[..])),
                Held::Plate(_) | Held::Rule => None,
            })
            .filter(|(_, _, words)| !words.is_empty())
            .collect()
    }

    #[test]
    fn every_character_is_set_once_in_order_and_inside_the_margins() {
        let long = prose(2_000);
        let page = format!("<h1>One</h1><p>{long}</p><p>{long}</p>");
        [UPRIGHT, SIDEWAYS]
            .into_iter()
            .for_each(|size| {
                let edition = set(&[&page], size);
                assert!(edition.len() > 2, "{} pages", edition.len());
                let lines = lines(&edition);
                let words = lines
                    .iter()
                    .flat_map(|(_, _, words)| *words);
                let text = edition.tome().text();
                let seen: Vec<u32> = words
                    .clone()
                    .flat_map(|word| word.chars.clone())
                    .collect();
                assert!(seen.is_sorted_by(|a, b| a < b), "in order, once");
                let shown = text
                    .plain
                    .iter()
                    .filter(|c| !c.is_whitespace())
                    .count();
                assert_eq!(seen.len(), shown);
                let far = size.0 as f32 - 168.0 + 1.0;
                words.for_each(|word| {
                    assert!(word.x >= 167.0 && word.x + word.wide <= far);
                });
                lines
                    .iter()
                    .for_each(|(_, row, _)| {
                        let (_, y, _, h) = row.area;
                        assert!(y >= HEAD - 1.0, "{y}");
                        assert!(y + h <= size.1 as f32 - FOOT + 1.0, "{y} {h}");
                    });
            });
    }

    #[test]
    fn lines_end_at_the_same_place_but_for_the_last() {
        let page = format!("<p>{}</p>", prose(400));
        let edition = set(&[&page], UPRIGHT);
        let lines = lines(&edition);
        let ends = lines
            .iter()
            .map(|(_, _, words)| words.last().unwrap());
        let (last, rest): (Vec<_>, Vec<_>) =
            ends.partition(|word| word.chars.end + 1 >= 2_400);
        rest.iter()
            .take(rest.len().saturating_sub(1))
            .for_each(|word| {
                let end = word.x + word.wide;
                assert!(end > 1620.0 - 168.0 - 20.0, "{end} {word:?}");
            });
        drop(last);
        assert!(
            rest.iter().any(|word| word.hyphen),
            "words are parted"
        );
    }

    #[test]
    fn a_line_too_short_of_words_to_fill_keeps_its_gaps() {
        let long = "W".repeat(32);
        let edition = set(&[&format!("<p>aaa bbb {long} d</p>")], UPRIGHT);
        let lines = lines(&edition);
        let first = lines[0].2;
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(first[1].x < 260.0, "{first:?}");
    }

    #[test]
    fn a_heading_stays_with_what_it_is_of_and_no_line_is_left_alone() {
        (20..60).for_each(|words| {
            let part = format!("<h3>Head</h3><p>{}</p>", prose(words));
            let edition = set(&[&part.repeat(24)], UPRIGHT);
            let lines = lines(&edition);
            let text = edition.tome().text();
            lines.windows(2).for_each(|pair| {
                let [(on, a, _), (next, b, _)] = pair else { unreachable!() };
                let (of, then) =
                    (text.para(a.chars.start), text.para(b.chars.start));
                let head = text.paras[of].head;
                assert!(on == next || !head, "a heading ends no page");
                assert!(
                    on == next || of != then || {
                        let alike =
                            |row: &Row| text.para(row.chars.start) == of;
                        let kept = |n: usize| {
                            lines
                                .iter()
                                .filter(|(page, row, _)| {
                                    *page == n && alike(row)
                                })
                                .count()
                        };
                        kept(*on) >= KEPT && kept(*next) >= KEPT
                    }
                );
            });
        });
    }

    #[test]
    fn a_chapter_starts_a_page_and_an_image_fits_its_own() {
        let page = "<p>a</p><h2>Two</h2><p>b</p><p><img src='i.png'/></p>\
            <p class='r'>c</p>";
        let edition = set(&[page, "<p>d</p>"], UPRIGHT);
        let starts: Vec<usize> = lines(&edition)
            .iter()
            .map(|(n, _, _)| *n)
            .collect();
        assert_eq!(starts, [0, 1, 1, 1, 2]);
        let plate = edition.leaves()[1]
            .rows
            .iter()
            .find(|row| matches!(row.held, Held::Plate(_)))
            .unwrap();
        let (x, _, w, h) = plate.area;
        assert!(
            (w / h - 2.0).abs() < 0.01,
            "its own shape: {w} by {h}"
        );
        assert!(
            (x + w / 2.0 - 810.0).abs() < 1.0,
            "in the middle: {x}"
        );
        assert!(w <= 1284.0);
    }

    #[test]
    fn an_image_alone_is_in_the_middle_of_its_page() {
        let pages = ["<p><img src='i.png'/></p>", "<h2>One</h2>"];
        [UPRIGHT, SIDEWAYS]
            .into_iter()
            .for_each(|size| {
                let edition = set(&pages, size);
                let (x, _, w, _) = edition.leaves()[0].rows[1].area;
                let off = x + w / 2.0 - size.0 as f32 / 2.0;
                assert!(off.abs() < 1.0, "{off} off on {size:?}");
            });
    }

    #[test]
    fn a_line_left_empty_stays_empty() {
        let heights = |page: &str| -> Vec<f32> {
            let edition = set(&[page], UPRIGHT);
            lines(&edition)
                .iter()
                .map(|(_, row, _)| row.area.1)
                .collect()
        };
        let down = |page: &str| {
            let heights = heights(page);
            assert_eq!(heights.len(), 2, "{page}");
            heights[1] - heights[0]
        };
        let line = down("<p>One<br/>Two</p>");
        let apart = down("<p>One<br/><br/>Two</p>");
        assert!(
            (apart - 2.0 * line).abs() < 0.1,
            "{apart} by {line}"
        );
        let line = down("<pre>a\nb</pre>");
        let apart = down("<pre>a \n\n  \n\nb\n\n</pre>");
        assert!(
            (apart - 4.0 * line).abs() < 0.1,
            "{apart} by {line}"
        );
    }

    #[test]
    fn a_book_no_longer_wanted_is_left_unset() {
        let bytes = pack::book(("T", "A"), &["<p>a</p>"], &[]);
        let tome = Tome::open(Bytes::new(bytes), Hash::of(b"t")).unwrap();
        let setting = Setting::default();
        let size = UPRIGHT;
        tome.want(Spec { setting, size });
        let size = SIDEWAYS;
        assert!(
            tome.set(Spec { setting, size })
                .is_none()
        );
    }

    #[test]
    fn a_book_with_nothing_in_it_has_a_page() {
        let edition = set(&[""], UPRIGHT);
        assert_eq!(edition.len(), 1);
        assert!(Arc::strong_count(edition.tome()) > 0);
    }
}
