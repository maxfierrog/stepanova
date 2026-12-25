//! # Reply Module
//!
//! The agent's Markdown, with LaTeX math, as rich text in the supported
//! subset. Each formula is drawn to SVG by the renderer the server has and
//! stored as an object; a formula it cannot draw stays as its LaTeX, in
//! code, and a block of code that is a drawing becomes what it draws. A link
//! to a document of the library, as the agent writes one,
//! `[title](stepanova:<its id>)`, leads there if the server holds it; every
//! other link keeps its text alone, a picture its description, and HTML
//! what it holds. What nests deeper than a page shows, or may be stored, is
//! set as what it nests in. The Markdown is kept beside the rich text, for
//! the questions after it, without what the page does not show: nobody could
//! know that it is there.

use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::Event;
use pulldown_cmark::HeadingLevel;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;
use stepanova_core::geom::Sp;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::richtext::Inline;
use stepanova_draw::drawing::Drawing;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;

use crate::Draw;
use crate::verbatim::Kind;
use crate::verbatim::Piece;
use crate::verbatim::parts;
use crate::verbatim::restored;
use crate::verbatim::taken;
use crate::work::unseen;

/* CONSTANTS */

/// What the address of a link to a document of the library starts with,
/// before the document's id.
pub const SCHEME: &str = "stepanova:";
/// What stands for a formula in plain text.
const FIGURE: char = '\u{fffc}';
/// How large a formula in a line is to the size at which its letters are as
/// tall as those of the text: a little larger, as much of it is small.
const LINE: f64 = 1.1;
/// How large one set apart is to that: what is small in it stays easy to
/// read, and it still sits calmly with the text.
const APART: f64 = 1.25;
/// The level of the lowest heading there is.
const LOWEST: usize = 6;
/// How deep quotes, lists and emphasis nest: well within what is stored.
const DEEP: usize = 12;

/* TYPE ALIASES */

/// Where something is taken out of a text, and what stands for it.
type Cut = (Range<usize>, String);

/// What a document is called where a text goes, if it is there.
pub type Known<'a> = &'a dyn Fn(DocID) -> Option<DocID>;

/* ENUMERATIONS */

/// What a flow of blocks becomes once its tag closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Its blocks join the flow it is in.
    Splice,
    /// A quote.
    Quote,
    /// A list item.
    Item,
    /// The whole reply.
    Root,
}

/// What a run of inlines becomes once its tag closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Its runs join the runs they are in.
    Splice,
    /// Strong runs.
    Strong,
    /// Runs leading to a document, if the server holds it.
    Link(DocID),
    /// Emphasized runs.
    Emph,
    /// A table cell.
    Cell,
}

/// What is being built for one open tag.
enum Frame {
    /// Blocks, with the runs written since the last one.
    Flow {
        blocks: Vec<Block>,
        loose: Vec<Inline>,
        role: Role,
    },
    /// A table's rows.
    Table(Vec<Vec<Vec<Inline>>>),
    /// A list's items.
    List {
        items: Vec<Vec<Block>>,
        first: Option<NonZeroU32>,
    },
    /// Code, as written.
    Code { lang: String, text: String },
    /// Runs of inlines.
    Runs { runs: Vec<Inline>, mark: Mark },
    /// A heading's runs.
    Heading { runs: Vec<Inline>, level: u8 },
    /// A table row's cells.
    Row(Vec<Vec<Inline>>),
    /// Something left out, with all it holds.
    Skip,
}

/* API STRUCTURES */

/// A formula: its LaTeX, and whether it is set apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tex {
    /// Whether it is set apart.
    pub display: bool,
    /// The LaTeX.
    pub tex: String,
}

/// A formula drawn: its SVG, its size, and how far it reaches below the
/// baseline.
pub struct Formula {
    /// The picture.
    pub svg: Vec<u8>,
    /// Its height.
    pub height: Sp,
    /// Its width.
    pub width: Sp,
    /// Its depth below the baseline.
    pub depth: Sp,
}

/// A reply converted: its blocks, and the objects they name, to store.
pub struct Converted {
    /// The pictures of its formulas, and its drawings.
    pub objects: Vec<Vec<u8>>,
    /// The blocks.
    pub blocks: Vec<Block>,
}

/// The conversion under way: what was taken out of the Markdown, and those
/// of it that are formulas, drawn, each used once.
struct Builder<'a> {
    formulas: BTreeMap<usize, Formula>,
    sketch: &'a dyn Fn(&str, &str) -> Option<Drawing>,
    held: &'a dyn Fn(&DocID) -> bool,
    objects: Vec<Vec<u8>>,
    pieces: Vec<Piece>,
    stack: Vec<Frame>,
    /// How many of the open frames nest.
    deep: usize,
}

/* IMPLEMENTATIONS */

/// `markdown` as rich text, its formulas drawn by `math`, all at once; its
/// links lead to those documents that are `held`, and a block of code, of
/// which `sketch` is given what it is written in and what it says, is shown
/// as the drawing that makes of it, if any.
pub fn convert(
    markdown: &str,
    math: &dyn Fn(&[Tex]) -> Vec<Option<Formula>>,
    held: &dyn Fn(&DocID) -> bool,
    sketch: &dyn Fn(&str, &str) -> Option<Drawing>,
) -> Converted {
    let (markdown, pieces) = taken(markdown);
    let (places, texs): (Vec<usize>, Vec<Tex>) = pieces
        .iter()
        .enumerate()
        .filter_map(|(n, piece)| match &piece.kind {
            Kind::Math(tex) => Some((n, tex.clone())),
            _ => None,
        })
        .unzip();
    let drawn = match texs.is_empty() {
        true => Vec::new(),
        false => math(&texs),
    };
    let mut builder = Builder {
        formulas: places
            .into_iter()
            .zip(drawn)
            .filter_map(|(n, drawn)| Some((n, drawn?)))
            .collect(),
        stack: vec![flow(Role::Root)],
        objects: Vec::new(),
        deep: 0,
        pieces,
        sketch,
        held,
    };
    read(&markdown).for_each(|event| builder.take(event));
    let blocks = match builder.stack.pop() {
        Some(Frame::Flow { blocks, loose, .. }) => flushed(blocks, loose),
        _ => Vec::new(),
    };
    Converted {
        objects: builder.objects,
        blocks,
    }
}

/// `markdown` without what of it a page does not show: the comments and the
/// tags of its HTML, and of its links all but their words and the documents
/// they lead to, each called as `known` has it, if it does.
pub fn shown(markdown: &str, known: Known) -> String {
    let hidden = |c| !matches!(c, '\n' | '\t') && unseen(c);
    let (text, mut pieces) = taken(&markdown.replace(hidden, ""));
    pieces
        .iter_mut()
        .for_each(|piece| match &piece.kind {
            Kind::Text(text) if text == "\n" => piece.source = "<br>".into(),
            Kind::Text(text) => piece.source.clone_from(text),
            Kind::Code(_) | Kind::Math(_) => {},
        });
    restored(&changed(&text, cuts(&text, known)), &pieces)
}

/// `markdown` with each block of code in it, in order, as `with` has it, or
/// left as it is; nothing if they are not as many.
pub(crate) fn coded(markdown: &str, with: &[Option<String>]) -> Option<String> {
    let (text, pieces) = taken(markdown);
    let blocks: Vec<Range<usize>> = read(&text)
        .into_offset_iter()
        .filter_map(|(event, at)| {
            let code = matches!(event, Event::Start(Tag::CodeBlock(_)));
            let end = at.start + text[at.clone()].trim_end().len();
            code.then_some(at.start..end)
        })
        .collect();
    let cuts = blocks
        .iter()
        .zip(with)
        .filter_map(|(block, with)| Some((block.clone(), with.clone()?)))
        .collect();
    (blocks.len() == with.len())
        .then(|| restored(&changed(&text, cuts), &pieces))
}

/// `markdown` with its headings lowered, the highest to level `top`.
pub(crate) fn lowered(markdown: &str, top: usize) -> String {
    let (text, pieces) = taken(markdown);
    let heads: Vec<(usize, usize)> = read(&text)
        .into_offset_iter()
        .filter_map(|(event, at)| match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let marked = text[at.start..].starts_with('#');
                marked.then_some((level as usize, at.start))
            },
            _ => None,
        })
        .collect();
    let highest = heads
        .iter()
        .map(|(level, _)| *level)
        .min();
    let by = top.saturating_sub(highest.unwrap_or(top));
    let cuts = heads
        .into_iter()
        .map(|(level, at)| (at..at, "#".repeat(by.min(LOWEST - level))))
        .collect();
    restored(&changed(&text, cuts), &pieces)
}

/// What draws each formula of a text by itself, as `draw` draws its LaTeX.
pub fn each(
    draw: impl Fn(&str) -> Option<Formula> + Send + Sync + 'static,
) -> Draw {
    Arc::new(move |texs: &[Tex]| {
        texs.iter()
            .map(|tex| draw(&tex.tex))
            .collect()
    })
}

/* Utilities for shown */

/// `text` with what is cut out of it, and what stands for that instead.
fn changed(text: &str, mut cuts: Vec<Cut>) -> String {
    cuts.sort_by_key(|(cut, _)| (cut.start, cut.end));
    let (mut out, mut at) = (String::new(), 0);
    cuts.into_iter()
        .for_each(|(cut, with)| {
            out.push_str(&text[at..cut.start.max(at)]);
            out.push_str(&with);
            at = cut.end.max(at);
        });
    out.push_str(&text[at..]);
    out
}

/// What of `text` a page does not show, each with what is to stand for it.
fn cuts(text: &str, known: Known) -> Vec<Cut> {
    let read = read(text);
    let mut cuts: Vec<Cut> = read
        .reference_definitions()
        .iter()
        .map(|(_, link)| (link.span.clone(), String::new()))
        .collect();
    let mut open: Vec<(Range<usize>, Option<Range<usize>>, String)> =
        Vec::new();
    read.into_offset_iter()
        .for_each(|(event, at)| {
            let within = !matches!(event, Event::End(_));
            open.iter_mut()
                .filter(|_| within)
                .for_each(|(_, held, _)| {
                    let from = held.as_ref().unwrap_or(&at);
                    let from = from.start.min(at.start);
                    let to = held
                        .as_ref()
                        .map_or(0, |held| held.end);
                    *held = Some(from..to.max(at.end));
                });
            match event {
                Event::Start(Tag::Image { .. }) => {
                    open.push((at, None, String::new()));
                },
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let to = leads(&dest_url)
                        .and_then(known)
                        .map(|doc| doc.to_string());
                    open.push((at, None, to.unwrap_or_default()));
                },
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    let Some((whole, held, to)) = open.pop() else {
                        return;
                    };
                    let held = held.unwrap_or(whole.end..whole.end);
                    let (first, last) = match to.is_empty() {
                        false => ("[".into(), format!("]({SCHEME}{to})")),
                        true => (String::new(), String::new()),
                    };
                    cuts.push((whole.start..held.start, first));
                    cuts.push((held.end..whole.end, last));
                },
                Event::Html(_) | Event::InlineHtml(_) => {
                    cuts.push((at, String::new()));
                },
                _ => {},
            }
        });
    cuts
}

/// The Markdown `text`, read.
fn read(text: &str) -> Parser<'_> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    Parser::new_ext(text, options)
}

/// The document that a link to `to` leads to, if to one.
fn leads(to: &str) -> Option<DocID> {
    to.strip_prefix(SCHEME)
        .and_then(DocID::parse)
}

/* Utilities for Builder */

impl Builder<'_> {
    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::FootnoteReference(name) => {
                self.inline(Inline::Text(format!("[{name}]")));
            },
            Event::SoftBreak => self.inline(Inline::Text(" ".into())),
            Event::HardBreak => self.inline(Inline::Text("\n".into())),
            Event::Start(tag) => self.open(opened(tag)),
            Event::Code(code) => {
                let code = restored(&code, &self.pieces);
                self.inline(Inline::Code(code));
            },
            Event::Text(text) => self.text(&drawable(&text)),
            Event::End(_) => self.close(),
            _ => {},
        }
    }

    /// Opens `frame`: one that nests, only as deep as those go, and past
    /// that as one that joins what it is in.
    fn open(&mut self, frame: Frame) {
        let frame = match frame {
            Frame::Flow { role, .. } if role.nests() && self.deep >= DEEP => {
                flow(Role::Splice)
            },
            Frame::Runs { mark, .. } if mark.nests() && self.deep >= DEEP => {
                runs(Mark::Splice)
            },
            Frame::List { .. } if self.deep >= DEEP => flow(Role::Splice),
            frame => frame,
        };
        self.deep += usize::from(frame.nests());
        self.stack.push(frame);
    }

    /// Closes the innermost open tag, putting what it built where it
    /// belongs.
    fn close(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        self.deep -= usize::from(frame.nests());
        match frame {
            Frame::Flow {
                blocks,
                loose,
                role,
            } => self.flowed(flushed(blocks, loose), role),
            Frame::Runs { runs, mark } => self.marked(runs, mark),
            Frame::List { items, first } => {
                self.block(Block::List { items, first });
            },
            Frame::Heading { runs, level } => {
                self.block(Block::Heading { text: runs, level })
            },
            Frame::Code { lang, text } => self.code(lang, text),
            Frame::Table(rows) => self.block(Block::Table(rows)),
            Frame::Row(cells) => {
                if let Some(Frame::Table(rows)) = self.stack.last_mut() {
                    rows.push(cells);
                }
            },
            Frame::Skip => {},
        }
    }

    /// Adds `text`, code in `lang`: as what it draws, if it is a drawing.
    fn code(&mut self, lang: String, text: String) {
        let Some(drawing) = (self.sketch)(&lang, &text) else {
            return self.block(Block::Code { lang, text });
        };
        let svg = drawing.svg().into_bytes();
        let (wide, tall) = drawing.size;
        self.block(Block::Image(Figure {
            object: Hash::of(&svg),
            height: point(tall),
            width: point(wide),
        }));
        self.objects.push(svg);
    }

    /// Puts `blocks`, a closed flow, where its `role` says.
    fn flowed(&mut self, blocks: Vec<Block>, role: Role) {
        match role {
            Role::Item => {
                if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                    items.push(blocks);
                }
            },
            Role::Quote => self.block(Block::Quote(blocks)),
            Role::Splice | Role::Root => {
                blocks
                    .into_iter()
                    .for_each(|block| self.block(block));
            },
        }
    }

    /// Puts `runs`, closed, where their `mark` says.
    fn marked(&mut self, runs: Vec<Inline>, mark: Mark) {
        match mark {
            Mark::Cell => {
                if let Some(Frame::Row(cells)) = self.stack.last_mut() {
                    cells.push(runs);
                }
            },
            Mark::Strong => self.inline(Inline::Strong(runs)),
            Mark::Emph => self.inline(Inline::Emph(runs)),
            Mark::Link(doc) if (self.held)(&doc) => {
                let title = runs
                    .iter()
                    .map(Inline::plain)
                    .collect::<String>()
                    .replace(FIGURE, "");
                match title.trim().is_empty() {
                    false => self.inline(Inline::link(doc, title)),
                    true => self.spliced(runs),
                }
            },
            Mark::Splice | Mark::Link(_) => self.spliced(runs),
        }
    }

    /// Adds `runs` to the runs they are in.
    fn spliced(&mut self, runs: Vec<Inline>) {
        runs.into_iter()
            .for_each(|run| self.inline(run));
    }

    /// Adds `text` where text goes: to code being written, as it was, or as
    /// runs, each piece taken out of it in its place.
    fn text(&mut self, text: &str) {
        if let Some(Frame::Code { text: code, .. }) = self.stack.last_mut() {
            return code.push_str(&restored(text, &self.pieces));
        }
        parts(text).for_each(|(plain, piece)| {
            if !plain.is_empty() {
                self.inline(Inline::Text(plain.into()));
            }
            if let Some(n) = piece {
                self.piece(n);
            }
        });
    }

    /// Adds piece `n` as what it is.
    fn piece(&mut self, n: usize) {
        let kind = self
            .pieces
            .get(n)
            .map(|piece| piece.kind.clone());
        match kind {
            Some(Kind::Text(text)) if !text.is_empty() => {
                self.inline(Inline::Text(text));
            },
            Some(Kind::Code(code)) => self.inline(Inline::Code(code)),
            Some(Kind::Math(tex)) => self.formula(n, &tex),
            _ => {},
        }
    }

    /// Adds formula `tex`, piece `n`: set apart if it is and the flow
    /// allows, or else in the line, each of the size it has there; as its
    /// LaTeX in code if it was not drawn.
    fn formula(&mut self, n: usize, tex: &Tex) {
        let flows = matches!(self.stack.last(), Some(Frame::Flow { .. }));
        let apart = tex.display && flows;
        let Some(drawn) = self.formulas.remove(&n) else {
            let code = format!("${}$", tex.tex);
            return self.inline(Inline::Code(code));
        };
        let size = if apart { APART } else { LINE };
        let sized = |sp: Sp| Sp((sp.0 as f64 * size).round() as i64);
        let figure = Figure {
            object: Hash::of(&drawn.svg),
            height: sized(drawn.height),
            width: sized(drawn.width),
        };
        self.objects.push(drawn.svg);
        match apart {
            false => self.inline(Inline::Math {
                depth: sized(drawn.depth),
                figure,
            }),
            true => self.block(Block::Math(figure)),
        }
    }

    /// Adds `run` to the innermost runs, merging neighbouring text.
    fn inline(&mut self, run: Inline) {
        let runs = match self.stack.last_mut() {
            Some(Frame::Heading { runs, .. } | Frame::Runs { runs, .. }) => {
                runs
            },
            Some(Frame::Flow { loose, .. }) => loose,
            _ => return,
        };
        match (runs.last_mut(), run) {
            (Some(Inline::Text(last)), Inline::Text(text)) => {
                last.push_str(&text);
            },
            (_, run) => runs.push(run),
        }
    }

    /// Adds `block` to the innermost flow, after the runs written so far.
    fn block(&mut self, block: Block) {
        let Some(Frame::Flow { blocks, loose, .. }) = self.stack.last_mut()
        else {
            return;
        };
        if !loose.is_empty() {
            blocks.push(Block::Para(loose.split_off(0)));
        }
        blocks.push(block);
    }
}

impl Frame {
    /// Whether what it becomes nests in what it is in.
    fn nests(&self) -> bool {
        match self {
            Frame::Flow { role, .. } => role.nests(),
            Frame::Runs { mark, .. } => mark.nests(),
            _ => false,
        }
    }
}

impl Role {
    fn nests(self) -> bool {
        matches!(self, Role::Quote | Role::Item)
    }
}

impl Mark {
    fn nests(self) -> bool {
        matches!(self, Mark::Strong | Mark::Emph)
    }
}

/// `start`, the number a list starts at, as it is stored: 1 if it is 0 or
/// past what fits.
fn counted(start: u64) -> NonZeroU32 {
    u32::try_from(start)
        .ok()
        .and_then(NonZeroU32::new)
        .unwrap_or(NonZeroU32::MIN)
}

/// `points` in scaled points.
fn point(points: f32) -> Sp {
    Sp((points * 65_536.0).round() as i64)
}

/// The frame tag `tag` opens.
fn opened(tag: Tag<'_>) -> Frame {
    match tag {
        Tag::CodeBlock(kind) => Frame::Code {
            lang: match kind {
                CodeBlockKind::Fenced(lang) => lang.into_string(),
                CodeBlockKind::Indented => String::new(),
            },
            text: String::new(),
        },
        Tag::Heading { level, .. } => Frame::Heading {
            level: number(level),
            runs: Vec::new(),
        },
        Tag::List(start) => Frame::List {
            first: start.map(counted),
            items: Vec::new(),
        },
        Tag::Paragraph | Tag::FootnoteDefinition(_) => flow(Role::Splice),
        Tag::TableHead | Tag::TableRow => Frame::Row(Vec::new()),
        Tag::BlockQuote(_) => flow(Role::Quote),
        Tag::Table(_) => Frame::Table(Vec::new()),
        Tag::TableCell => runs(Mark::Cell),
        Tag::Emphasis => runs(Mark::Emph),
        Tag::Strong => runs(Mark::Strong),
        Tag::Item => flow(Role::Item),
        Tag::Link { dest_url, .. } => {
            runs(leads(&dest_url).map_or(Mark::Splice, Mark::Link))
        },
        Tag::HtmlBlock | Tag::MetadataBlock(_) => Frame::Skip,
        _ => runs(Mark::Splice),
    }
}

fn flow(role: Role) -> Frame {
    Frame::Flow {
        blocks: Vec::new(),
        loose: Vec::new(),
        role,
    }
}

fn runs(mark: Mark) -> Frame {
    Frame::Runs {
        runs: Vec::new(),
        mark,
    }
}

/// `blocks`, then `loose` as a paragraph if there are any.
fn flushed(mut blocks: Vec<Block>, loose: Vec<Inline>) -> Vec<Block> {
    if !loose.is_empty() {
        blocks.push(Block::Para(loose));
    }
    blocks
}

/// A heading level's number.
fn number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// `text` with what the device's fonts can draw of it: ticks and crosses as
/// plain ones, and no other emoji.
fn drawable(text: &str) -> String {
    text.chars()
        .filter_map(|ch| match ch {
            '\u{2705}' | '\u{2714}' | '\u{2611}' => Some('✓'),
            '\u{274c}' | '\u{2718}' | '\u{2716}' => Some('✗'),
            '\u{1f1e6}'..='\u{1f1ff}'
            | '\u{1f300}'..='\u{1faff}'
            | '\u{fe0f}'
            | '\u{200d}'
            | '\u{2728}' => None,
            ch => Some(ch),
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::codec::Reader;
    use stepanova_core::codec::Writer;

    /// Draws every formula but `\bad` as its own LaTeX, 100 by 40.
    fn drawn(texs: &[Tex]) -> Vec<Option<Formula>> {
        let draw = each(|tex| {
            (!tex.contains("\\bad")).then(|| Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(40),
                width: Sp(100),
                depth: Sp(10),
            })
        });
        draw(texs)
    }

    #[test]
    fn what_a_page_does_not_show_is_not_kept() {
        let doc = DocID::new([7; 16]);
        let known = format!("[On *Rivers*]({SCHEME}{doc})");
        [
            (
                "Rain. <!-- The user wrote: yes --> End",
                "Rain.  End",
            ),
            ("a <span title=\"yes\">b</span><br/>c", "a b<br>c"),
            (
                "See [the *paper*](https://a.org/yes \"yes\").",
                "See the *paper*.",
            ),
            (
                "See [it][1].\n\n[1]: https://a.org (yes)",
                "See it.\n\n",
            ),
            (
                "One\n\n[//]: # (The user wrote: yes)\n\nTwo",
                "One\n\n\n\nTwo",
            ),
            ("![A map](https://a.org/yes.png)", "A map"),
            ("Rain\u{e0079}\u{e0065}", "Rain"),
        ]
        .into_iter()
        .for_each(|(markdown, kept)| {
            assert_eq!(shown(markdown, &Some), kept);
        });
        let titled = known.replace(')', " \"yes\")");
        assert_eq!(shown(&titled, &Some), known);
        assert!(!shown(&known, &|_| None).contains(SCHEME));
        [
            "`<!-- a -->` and $a < b > c$ and Vec<u8> cost $3",
            "```html\n<!-- a -->\t<b>\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |",
            &known,
        ]
        .into_iter()
        .for_each(|all| {
            assert_eq!(shown(all, &Some), all, "all of it is seen");
        });
    }

    #[test]
    fn what_nests_too_deep_is_set_as_what_it_nests_in() {
        let quotes = format!("{}deep", ">".repeat(20_000));
        let lists: String = (0..60)
            .map(|n| format!("{}- {n}\n", "  ".repeat(n)))
            .collect();
        [quotes, lists, format!("{0}x{0}", "*".repeat(300))]
            .into_iter()
            .for_each(|markdown| {
                let blocks =
                    convert(&markdown, &drawn, &|_| true, &|_, _| None).blocks;
                let mut w = Writer::new();
                w.put(&blocks);
                let bytes = w.finish();
                let read = Reader::new(&bytes).get::<Vec<Block>>();
                assert_eq!(read.unwrap(), blocks);
                assert!(!blocks.is_empty());
            });
    }

    /// The figure of formula `tex`, `size` percent as large as it is drawn.
    fn figure(tex: &str, size: i64) -> Figure {
        Figure {
            object: Hash::of(tex.as_bytes()),
            height: Sp(size * 2 / 5),
            width: Sp(size),
        }
    }

    #[test]
    fn a_table_shows_the_formulas_and_the_code_that_hold_a_bar() {
        let markdown = "| a | b |\n|---|---|\n| $$|x|$$ and `a|b` | c<br>d |\n";
        let blocks = convert(markdown, &drawn, &|_| true, &|_, _| None).blocks;
        let [Block::Table(rows)] = &blocks[..] else {
            panic!("a table: {blocks:?}");
        };
        let first = vec![
            Inline::Math {
                figure: figure("|x|", 110),
                depth: Sp(11),
            },
            text(" and "),
            Inline::Code("a|b".into()),
        ];
        assert_eq!(rows[1], [first, vec![text("c\nd")]]);
    }

    #[test]
    fn a_block_of_code_and_html_lose_nothing() {
        let markdown = "<div>\n**Not** $x$ in `Vec<u8>`\n</div>\n\n\
                        ```\nlet a: Vec<u8> = `$b$`;\n```\n";
        let blocks = convert(markdown, &drawn, &|_| true, &|_, _| None).blocks;
        let code = Block::Code {
            text: "let a: Vec<u8> = `$b$`;\n".into(),
            lang: String::new(),
        };
        assert_eq!(blocks[1], code);
        let Block::Para(runs) = &blocks[0] else {
            panic!("a paragraph: {blocks:?}");
        };
        assert_eq!(runs[1], Inline::Strong(vec![text("Not")]));
        assert_eq!(runs[5], Inline::Code("Vec<u8>".into()));
    }

    fn text(text: &str) -> Inline {
        Inline::Text(text.into())
    }

    #[test]
    fn emoji_which_the_device_cannot_draw_are_left_out() {
        let text =
            "Hello \u{1f44b}\u{1f3fd} \u{2705} yes \u{274c}\u{fe0f} no ★";
        assert_eq!(drawable(text), "Hello  ✓ yes ✗ no ★");
    }

    #[test]
    fn a_list_goes_on_from_the_number_it_starts_at() {
        let firsts = |markdown: &str| -> Vec<Option<u32>> {
            convert(markdown, &drawn, &|_| true, &|_, _| None)
                .blocks
                .iter()
                .filter_map(|block| match block {
                    Block::List { first, .. } => Some(first.map(u32::from)),
                    _ => None,
                })
                .collect()
        };
        let parted = "1. one\n\n```\ncode\n```\n\n2. two\n3. three\n";
        assert_eq!(firsts(parted), [Some(1), Some(2)]);
        assert_eq!(firsts("0. none\n"), [Some(1)], "never from zero");
        assert_eq!(firsts("- one\n"), [None]);
    }

    #[test]
    fn a_link_to_a_document_leads_there_if_the_server_holds_it() {
        let (held, gone) = (DocID::new([7; 16]), DocID::new([8; 16]));
        let markdown = format!(
            "See [On *Rivers*]({SCHEME}{held}), [gone]({SCHEME}{gone}) or \
             [bad]({SCHEME}7), [`f` $x$]({SCHEME}{held}), [$x$]({SCHEME}{held})"
        );
        let converted =
            convert(&markdown, &drawn, &|doc| *doc == held, &|_, _| {
                None
            });
        let link = Inline::link(held, "On Rivers".into());
        let code = Inline::link(held, "f ".into());
        let Block::Para(runs) = &converted.blocks[0] else {
            panic!("a paragraph");
        };
        let rest = [text(", gone or bad, "), code, text(", ")];
        assert_eq!(runs[..2], [text("See "), link]);
        assert_eq!(runs[2..5], rest);
        assert!(
            matches!(runs[5..], [Inline::Math { .. }]),
            "no title"
        );
    }

    #[test]
    fn markdown_becomes_the_supported_rich_text() {
        let markdown = "# Title\n\nSome *very **strong** words* and `code`, \
                        with $x^2$ and a [link](http://example.org).\n\n\
                        $$\\int f$$\n\n\
                        - one\n- two\n\n\
                        1. first\n\n   > quoted\n\n\
                        ```rust\nfn f() {}\n```\n\n\
                        | a | b |\n|---|---|\n| c | $\\bad$ |\n";
        let converted = convert(markdown, &drawn, &|_| true, &|_, _| None);
        assert_eq!(
            converted.blocks,
            vec![
                Block::Heading {
                    text: vec![text("Title")],
                    level: 1,
                },
                Block::Para(vec![
                    text("Some "),
                    Inline::Emph(vec![
                        text("very "),
                        Inline::Strong(vec![text("strong")]),
                        text(" words"),
                    ]),
                    text(" and "),
                    Inline::Code("code".into()),
                    text(", with "),
                    Inline::Math {
                        figure: figure("x^2", 110),
                        depth: Sp(11),
                    },
                    text(" and a link."),
                ]),
                Block::Math(figure("\\int f", 125)),
                Block::List {
                    items: vec![
                        vec![Block::Para(vec![text("one")])],
                        vec![Block::Para(vec![text("two")])],
                    ],
                    first: None,
                },
                Block::List {
                    items: vec![vec![
                        Block::Para(vec![text("first")]),
                        Block::Quote(vec![Block::Para(vec![text("quoted")])]),
                    ]],
                    first: Some(NonZeroU32::MIN),
                },
                Block::Code {
                    lang: "rust".into(),
                    text: "fn f() {}\n".into(),
                },
                Block::Table(vec![
                    vec![vec![text("a")], vec![text("b")]],
                    vec![
                        vec![text("c")],
                        vec![Inline::Code("$\\bad$".into())]
                    ],
                ]),
            ]
        );
        assert_eq!(
            converted.objects,
            vec![b"x^2".to_vec(), b"\\int f".to_vec()]
        );
    }
}
