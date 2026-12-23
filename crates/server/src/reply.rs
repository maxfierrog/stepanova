//! # Reply Module
//!
//! The agent's Markdown, with LaTeX math, as rich text in the supported
//! subset. Each formula is drawn to SVG by the renderer the server has and
//! stored as an object; a formula it cannot draw stays as its LaTeX, in
//! code. A link to a document of the library, as the agent writes one,
//! `[title](stepanova:<its id>)`, leads there if the server holds it; every
//! other link keeps its text alone, and a picture its description; HTML
//! and anything outside the subset is left out.

use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::Event;
use pulldown_cmark::HeadingLevel;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use stepanova_core::geom::Sp;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::richtext::Inline;

use std::num::NonZeroU32;

/* CONSTANTS */

/// What the address of a link to a document of the library starts with,
/// before the document's id.
pub const SCHEME: &str = "stepanova:";
/// What stands for a formula in plain text.
const FIGURE: char = '\u{fffc}';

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
    /// The pictures of its formulas.
    pub objects: Vec<Vec<u8>>,
    /// The blocks.
    pub blocks: Vec<Block>,
}

/// The conversion under way.
struct Builder<'a> {
    math: &'a dyn Fn(&str, bool) -> Option<Formula>,
    held: &'a dyn Fn(&DocID) -> bool,
    objects: Vec<Vec<u8>>,
    stack: Vec<Frame>,
}

/* IMPLEMENTATIONS */

/// `markdown` as rich text, its formulas drawn by `math`, which takes the
/// LaTeX and whether the formula is set apart; its links lead to those
/// documents that are `held`.
pub fn convert(
    markdown: &str,
    math: &dyn Fn(&str, bool) -> Option<Formula>,
    held: &dyn Fn(&DocID) -> bool,
) -> Converted {
    let options = Options::ENABLE_MATH
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH;
    let mut builder = Builder {
        stack: vec![flow(Role::Root)],
        objects: Vec::new(),
        held,
        math,
    };
    Parser::new_ext(markdown, options).for_each(|event| builder.take(event));
    let blocks = match builder.stack.pop() {
        Some(Frame::Flow { blocks, loose, .. }) => flushed(blocks, loose),
        _ => Vec::new(),
    };
    Converted {
        objects: builder.objects,
        blocks,
    }
}

/* Utilities for Builder */

impl Builder<'_> {
    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::DisplayMath(tex) => self.formula(&tex, true),
            Event::InlineMath(tex) => self.formula(&tex, false),
            Event::FootnoteReference(name) => {
                self.inline(Inline::Text(format!("[{name}]")));
            },
            Event::SoftBreak => self.inline(Inline::Text(" ".into())),
            Event::HardBreak => self.inline(Inline::Text("\n".into())),
            Event::Start(tag) => self.stack.push(opened(tag)),
            Event::Code(code) => self.inline(Inline::Code(code.into())),
            Event::Text(text) => self.text(&drawable(&text)),
            Event::End(_) => self.close(),
            _ => {},
        }
    }

    /// Closes the innermost open tag, putting what it built where it
    /// belongs.
    fn close(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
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
            Frame::Code { lang, text } => {
                self.block(Block::Code { lang, text });
            },
            Frame::Table(rows) => self.block(Block::Table(rows)),
            Frame::Row(cells) => {
                if let Some(Frame::Table(rows)) = self.stack.last_mut() {
                    rows.push(cells);
                }
            },
            Frame::Skip => {},
        }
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

    /// Adds `text` where text goes: to code being written, or as a run.
    fn text(&mut self, text: &str) {
        match self.stack.last_mut() {
            Some(Frame::Code { text: code, .. }) => code.push_str(text),
            _ => self.inline(Inline::Text(text.into())),
        }
    }

    /// Adds the formula `tex`, set apart if `display` and the flow allows,
    /// or else in the line; as its LaTeX in code if it cannot be drawn.
    fn formula(&mut self, tex: &str, display: bool) {
        let apart =
            display && matches!(self.stack.last(), Some(Frame::Flow { .. }));
        let Some(drawn) = (self.math)(tex, apart) else {
            let code = format!("${tex}$");
            return self.inline(Inline::Code(code));
        };
        let figure = Figure {
            object: Hash::of(&drawn.svg),
            height: drawn.height,
            width: drawn.width,
        };
        self.objects.push(drawn.svg);
        match apart {
            false => self.inline(Inline::Math {
                depth: drawn.depth,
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

/// `start`, the number a list starts at, as it is stored: 1 if it is 0 or
/// past what fits.
fn counted(start: u64) -> NonZeroU32 {
    u32::try_from(start)
        .ok()
        .and_then(NonZeroU32::new)
        .unwrap_or(NonZeroU32::MIN)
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
            let doc = dest_url
                .strip_prefix(SCHEME)
                .and_then(DocID::parse);
            runs(doc.map_or(Mark::Splice, Mark::Link))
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

    /// Draws every formula but `\bad` as its own LaTeX, 10 by 5.
    fn drawn(tex: &str, _: bool) -> Option<Formula> {
        (!tex.contains("\\bad")).then(|| Formula {
            svg: tex.as_bytes().to_vec(),
            height: Sp(5),
            width: Sp(10),
            depth: Sp(1),
        })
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
            convert(markdown, &drawn, &|_| true)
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
        let converted = convert(&markdown, &drawn, &|doc| *doc == held);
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
        let converted = convert(markdown, &drawn, &|_| true);
        let figure = |tex: &str| Figure {
            object: Hash::of(tex.as_bytes()),
            height: Sp(5),
            width: Sp(10),
        };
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
                        figure: figure("x^2"),
                        depth: Sp(1),
                    },
                    text(" and a link."),
                ]),
                Block::Math(figure("\\int f")),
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
