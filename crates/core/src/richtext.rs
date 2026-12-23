//! # Richtext Module
//!
//! Rich text, as the agent's replies carry it: blocks of inline runs, in a
//! deliberate subset (headings, paragraphs, lists, quotes, code, simple
//! tables, formulas and images). A formula or an image is a stored object,
//! named by its hash, with its size; an inline formula also has the depth
//! it reaches below the baseline. The device lays the text out itself, so
//! nothing here says where a line breaks. Nesting is bounded, as trees are.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::record;
use crate::codec::whole;
use crate::geom::Sp;
use crate::hash::DocID;
use crate::hash::Hash;

use std::num::NonZeroU32;

/* CONSTANTS */

const DEPTH: u8 = 16;
/// The kind of run that leads to a document of the library, in the frame
/// kept for later kinds: its plain text is the title it shows, and it
/// holds the document's id.
const LINK: u64 = 1;

/* ENUMERATIONS */

/// A block of rich text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A heading.
    Heading {
        /// Its text.
        text: Vec<Inline>,
        /// Its level, 1 to 6.
        level: u8,
    },
    /// A list.
    List {
        /// Its items, each its own blocks.
        items: Vec<Vec<Block>>,
        /// The number of the first, if they are numbered.
        first: Option<NonZeroU32>,
    },
    /// Code, as written.
    Code {
        /// Its language, if named.
        lang: String,
        /// The code.
        text: String,
    },
    /// A formula set apart from the text.
    Math(Figure),
    /// A picture.
    Image(Figure),
    /// Rows of cells, the first row the head.
    Table(Vec<Vec<Vec<Inline>>>),
    /// Blocks quoted.
    Quote(Vec<Block>),
    /// A paragraph.
    Para(Vec<Inline>),
    /// A block of a kind a newer build writes.
    Unknown(Unknown),
}

/// A run of rich text within a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    /// A formula within the line.
    Math {
        /// The formula.
        figure: Figure,
        /// How far it reaches below the baseline.
        depth: Sp,
    },
    /// Runs set strongly.
    Strong(Vec<Inline>),
    /// Runs emphasized.
    Emph(Vec<Inline>),
    /// Code within the line.
    Code(String),
    /// Plain text.
    Text(String),
    /// A run of a kind a newer build writes.
    Unknown(Unknown),
}

/* API STRUCTURES */

/// Rich text of a kind this build does not know, as a newer build wrote it
/// in the frame kept for kinds added after the format froze: its plain
/// text, which highlights index into and which shows in its place, the
/// stored objects it names, kept with it, and what it holds, kept as it
/// came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unknown {
    /// The stored objects it names.
    pub figures: Vec<Hash>,
    /// What it holds, as the build that knows its kind writes it.
    pub bytes: Vec<u8>,
    /// Its plain text, as that build reads it.
    pub plain: String,
    /// Its kind, as that build numbers it.
    pub kind: u64,
}

/// A stored picture, a formula's or an image's, and the size it is drawn
/// at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figure {
    /// The stored object: SVG for a formula, PNG for an image.
    pub object: Hash,
    /// Its height.
    pub height: Sp,
    /// Its width.
    pub width: Sp,
}

/* IMPLEMENTATIONS */

impl Inline {
    /// A run leading to `doc`, showing `title`.
    pub fn link(doc: DocID, title: String) -> Inline {
        Inline::Unknown(Unknown {
            bytes: doc.bytes().to_vec(),
            figures: Vec::new(),
            plain: title,
            kind: LINK,
        })
    }

    /// The document it leads to, if it is a run [`Inline::link`] makes.
    pub fn leads(&self) -> Option<DocID> {
        match self {
            Inline::Unknown(Unknown {
                kind: LINK, bytes, ..
            }) => whole(bytes).ok(),
            _ => None,
        }
    }
}

impl Block {
    /// Every stored object the block and what it holds name.
    pub fn figures(&self) -> Vec<Hash> {
        match self {
            Block::List { items, .. } => items
                .iter()
                .flatten()
                .flat_map(Block::figures)
                .collect(),
            Block::Table(rows) => rows
                .iter()
                .flatten()
                .flatten()
                .flat_map(Inline::figures)
                .collect(),
            Block::Heading { text, .. } | Block::Para(text) => text
                .iter()
                .flat_map(Inline::figures)
                .collect(),
            Block::Math(figure) | Block::Image(figure) => vec![figure.object],
            Block::Quote(blocks) => blocks
                .iter()
                .flat_map(Block::figures)
                .collect(),
            Block::Unknown(unknown) => unknown.figures.clone(),
            Block::Code { .. } => Vec::new(),
        }
    }

    /// The block's text, in reading order: what selections and highlights
    /// index into. Formulas and images are one object replacement
    /// character each; blocks and cells end with a newline.
    pub fn plain(&self) -> String {
        match self {
            Block::List { items, .. } => items
                .iter()
                .flatten()
                .map(Block::plain)
                .collect(),
            Block::Table(rows) => rows
                .iter()
                .flatten()
                .map(|cell| line(cell))
                .collect(),
            Block::Heading { text, .. } | Block::Para(text) => line(text),
            Block::Math(_) | Block::Image(_) => "\u{fffc}\n".to_owned(),
            Block::Quote(blocks) => blocks
                .iter()
                .map(Block::plain)
                .collect(),
            Block::Code { text, .. } => format!("{text}\n"),
            Block::Unknown(unknown) => unknown.plain.clone(),
        }
    }
}

impl Inline {
    /// Every stored object the run and what it holds name.
    pub fn figures(&self) -> Vec<Hash> {
        match self {
            Inline::Strong(runs) | Inline::Emph(runs) => runs
                .iter()
                .flat_map(Inline::figures)
                .collect(),
            Inline::Math { figure, .. } => vec![figure.object],
            Inline::Unknown(unknown) => unknown.figures.clone(),
            Inline::Code(_) | Inline::Text(_) => Vec::new(),
        }
    }

    /// The run's text: a formula is one object replacement character.
    pub fn plain(&self) -> String {
        match self {
            Inline::Strong(runs) | Inline::Emph(runs) => runs
                .iter()
                .map(Inline::plain)
                .collect(),
            Inline::Code(text) | Inline::Text(text) => text.clone(),
            Inline::Unknown(unknown) => unknown.plain.clone(),
            Inline::Math { .. } => "\u{fffc}".to_owned(),
        }
    }
}

impl Encode for Block {
    fn encode(&self, w: &mut Writer) {
        match self {
            Block::Heading { text, level } => {
                w.uint(0);
                w.uint(u64::from(*level));
                w.put(text);
            },
            Block::Para(text) => tag(w, 1, text),
            Block::List { items, first } => {
                w.uint(2);
                w.uint(first.map_or(0, |first| u64::from(first.get())));
                w.put(items);
            },
            Block::Quote(blocks) => tag(w, 3, blocks),
            Block::Code { lang, text } => {
                w.uint(4);
                w.str(lang);
                w.str(text);
            },
            Block::Table(rows) => tag(w, 5, rows),
            Block::Math(figure) => tag(w, 6, figure),
            Block::Image(figure) => tag(w, 7, figure),
            Block::Unknown(unknown) => tag(w, 8, unknown),
        }
    }
}

impl Decode for Block {
    /// Refuses blocks nested `DEPTH` deep.
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        block(r, 0)
    }
}

impl Encode for Inline {
    fn encode(&self, w: &mut Writer) {
        match self {
            Inline::Text(text) => tag(w, 0, text),
            Inline::Emph(runs) => tag(w, 1, runs),
            Inline::Strong(runs) => tag(w, 2, runs),
            Inline::Code(text) => tag(w, 3, text),
            Inline::Math { figure, depth } => {
                tag(w, 4, figure);
                w.put(depth);
            },
            Inline::Unknown(unknown) => tag(w, 5, unknown),
        }
    }
}

record!(Unknown {
    kind,
    plain,
    figures,
    bytes
});

record!(Figure {
    object,
    width,
    height
});

/// Writes `tag`, then `value`.
fn tag<T: Encode>(w: &mut Writer, tag: u64, value: &T) {
    w.uint(tag);
    w.put(value);
}

fn blocks(r: &mut Reader<'_>, depth: u8) -> Result<Vec<Block>> {
    match depth < DEPTH {
        true => r.list(|r| block(r, depth)),
        false => Err(Error::Range),
    }
}

fn block(r: &mut Reader<'_>, depth: u8) -> Result<Block> {
    Ok(match r.uint()? {
        0 => {
            let level = r.small()?;
            if !(1..=6).contains(&level) {
                return Err(Error::Range);
            }
            Block::Heading {
                text: runs(r, depth + 1)?,
                level,
            }
        },
        1 => Block::Para(runs(r, depth + 1)?),
        2 => Block::List {
            first: NonZeroU32::new(r.small()?),
            items: r.list(|r| blocks(r, depth + 1))?,
        },
        3 => Block::Quote(blocks(r, depth + 1)?),
        4 => Block::Code {
            lang: r.str()?,
            text: r.str()?,
        },
        5 => Block::Table(r.list(|r| r.list(|r| runs(r, depth + 1)))?),
        6 => Block::Math(r.get()?),
        7 => Block::Image(r.get()?),
        8 => Block::Unknown(r.get()?),
        _ => return Err(Error::Range),
    })
}

fn runs(r: &mut Reader<'_>, depth: u8) -> Result<Vec<Inline>> {
    match depth < DEPTH {
        true => r.list(|r| run(r, depth)),
        false => Err(Error::Range),
    }
}

fn run(r: &mut Reader<'_>, depth: u8) -> Result<Inline> {
    Ok(match r.uint()? {
        0 => Inline::Text(r.str()?),
        1 => Inline::Emph(runs(r, depth + 1)?),
        2 => Inline::Strong(runs(r, depth + 1)?),
        3 => Inline::Code(r.str()?),
        4 => Inline::Math {
            figure: r.get()?,
            depth: r.get()?,
        },
        5 => Inline::Unknown(r.get()?),
        _ => return Err(Error::Range),
    })
}

/// The text of `runs` as one line.
fn line(runs: &[Inline]) -> String {
    let text: String = runs
        .iter()
        .map(Inline::plain)
        .collect();
    format!("{text}\n")
}

/// A formula's picture as it is stored: one path, `d`, in absolute
/// commands (M, L, Q, C and Z), in a view box `size` wide and tall, as an
/// SVG document.
pub fn svg(d: &str, (wide, tall): (f32, f32)) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {wide} \
         {tall}\"><path d=\"{d}\"/></svg>"
    )
}

/// The path of a formula's picture as [`svg`] writes it, and its view
/// box's size; nothing if `bytes` are not such a picture.
pub fn outline(bytes: &[u8]) -> Option<(&str, (f32, f32))> {
    let svg = str::from_utf8(bytes).ok()?;
    let attribute = |name: &str| {
        let key = format!("{name}=\"");
        let start = svg.find(&key)? + key.len();
        let end = start + svg[start..].find('"')?;
        Some(&svg[start..end])
    };
    let mut view = attribute("viewBox")?
        .split(' ')
        .skip(2)
        .map(|n| n.parse::<f32>().ok());
    let size = (view.next()??, view.next()??);
    Some((attribute("d")?, size))
}

#[cfg(test)]
mod test {
    use super::*;

    fn sample() -> Vec<Block> {
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp(10),
            width: Sp(20),
        };
        let words = |text: &str| vec![Inline::Text(text.into())];
        vec![
            Block::Heading {
                text: words("Title"),
                level: 2,
            },
            Block::Para(vec![
                Inline::Text("Let ".into()),
                Inline::Math {
                    depth: Sp(3),
                    figure,
                },
                Inline::Emph(vec![Inline::Strong(words(" be"))]),
                Inline::Code(" x".into()),
            ]),
            Block::List {
                items: vec![words("a"), words("b")]
                    .into_iter()
                    .map(|text| vec![Block::Para(text)])
                    .collect(),
                first: NonZeroU32::new(3),
            },
            Block::Quote(vec![Block::Math(figure)]),
            Block::Code {
                lang: "rust".into(),
                text: "fn f() {}".into(),
            },
            Block::Table(vec![vec![words("h")], vec![words("c")]]),
            Block::Image(Figure {
                object: Hash::of(b"png"),
                ..figure
            }),
        ]
    }

    #[test]
    fn rich_text_round_trips_and_names_its_figures() {
        let blocks = sample();
        let mut w = Writer::new();
        w.put(&blocks);
        let bytes = w.finish();
        let mut r = Reader::new(&bytes);
        assert_eq!(r.get(), Ok(blocks.clone()));
        assert!(r.done());
        let figures: Vec<Hash> = blocks
            .iter()
            .flat_map(Block::figures)
            .collect();
        assert_eq!(
            figures,
            vec![
                Hash::of(b"svg"),
                Hash::of(b"svg"),
                Hash::of(b"png")
            ]
        );
        let plain: String = blocks
            .iter()
            .map(Block::plain)
            .collect();
        assert_eq!(
            plain,
            "Title\nLet \u{fffc} be x\na\nb\n\u{fffc}\nfn f() {}\nh\nc\n\u{fffc}\n"
        );
    }

    #[test]
    fn a_list_is_written_with_the_number_of_its_first_item() {
        let written = |first| {
            let mut w = Writer::new();
            w.put(&Block::List {
                first: NonZeroU32::new(first),
                items: Vec::new(),
            });
            w.finish()
        };
        assert_eq!(written(0), [2, 0, 0], "not numbered");
        assert_eq!(written(1), [2, 1, 0], "as numbered lists were");
        assert_eq!(written(300), [2, 0xac, 2, 0], "from any number");
    }

    #[test]
    fn a_run_leading_to_a_document_reads_as_its_title() {
        let doc = DocID::new([9; 16]);
        let link = Inline::link(doc, "On Rivers".into());
        let mut w = Writer::new();
        w.put(&vec![Block::Para(vec![link.clone()])]);
        let bytes = w.finish();
        let read: Vec<Block> = Reader::new(&bytes).get().unwrap();
        assert_eq!(read, [Block::Para(vec![link.clone()])]);
        assert_eq!(link.leads(), Some(doc));
        assert_eq!(link.plain(), "On Rivers");
        let other = Inline::Unknown(Unknown {
            bytes: doc.bytes().to_vec(),
            figures: Vec::new(),
            plain: String::new(),
            kind: LINK + 1,
        });
        assert_eq!(other.leads(), None, "a kind of a newer build");
        assert_eq!(Inline::Text("text".into()).leads(), None);
    }

    #[test]
    fn nesting_past_the_limit_is_refused() {
        let deep =
            (0..DEPTH).fold(Vec::new(), |inner, _| vec![Block::Quote(inner)]);
        let mut w = Writer::new();
        w.put(&deep);
        let bytes = w.finish();
        assert_eq!(
            Reader::new(&bytes).get::<Vec<Block>>(),
            Err(Error::Range)
        );
    }
}
