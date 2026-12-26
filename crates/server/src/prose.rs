//! # Prose Module
//!
//! A document in words, as Markdown, for notes and for search: what is
//! highlighted and quoted in it, by page or by chapter, and in a session
//! what was asked and answered. What is written by hand has no words, so the
//! page or the question it is on goes along as a picture, as an interactive
//! bubble does. Words from the document never read as Markdown, but for an
//! answer's own.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::iter;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Part;
use stepanova_core::geom::Point;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::path::Heading;
use stepanova_core::portal::Origin;
use stepanova_core::richtext::Block;
use stepanova_core::session::Reply;
use stepanova_ui::column::Bubble;
use stepanova_ui::column::Inside;
use stepanova_ui::column::answer;
use stepanova_ui::leaf::Leaves;
use stepanova_ui::print::Bounds;
use stepanova_ui::print::Space;

use crate::agent::highlighted;
use crate::agent::snapped;
use crate::reply::SCHEME;
use crate::reply::coded;
use crate::reply::lowered;
use crate::reply::shown;
use crate::work::credit;
use crate::work::flat;

/* CONSTANTS */

/// What Markdown reads as more than itself, wherever it stands.
const SPECIAL: [char; 13] = [
    '\\', '`', '*', '_', '[', ']', '<', '>', '#', '|', '~', '$', '&',
];
/// What it does only where a line starts.
const LEADING: [char; 3] = ['-', '+', '='];
/// What stands for itself in an address, but letters and digits.
const PLAIN: [char; 5] = ['/', '.', '-', '_', '~'];
/// The level of the highest heading of an answer: under its turn's.
const UNDER: usize = 3;
/// What stands for a picture among words, and what is told of one there.
const OBJECT: char = '\u{fffc}';
const UNTOLD: &str = "[a picture]";
/// How far the picture of a box reaches past it, for its line, in points.
const RIM: f32 = 1.0;

/* TYPE ALIASES */

/// Says what the drawing stored under a name was drawn from, if it does.
pub(crate) type Sources<'a> = &'a dyn Fn(&Hash) -> Option<String>;

/* API STRUCTURES */

/// What there is to know of a document to put it in words.
pub(crate) struct Source<'a> {
    /// Where documents leaving with it are.
    pub(crate) beside: &'a BTreeMap<DocID, String>,
    /// What it shows, page by page.
    pub(crate) leaves: &'a Leaves,
    /// The headings of its text, if it is an EPUB.
    pub(crate) heads: &'a [Heading],
    pub(crate) card: &'a Card,
    pub(crate) doc: &'a Doc,
}

/// A document in words.
#[derive(Default)]
pub(crate) struct Prose {
    /// The pictures they name: the name of the file, and the part of the
    /// document it shows.
    pub(crate) pictures: Vec<(String, Bounds)>,
    /// The drawings they name: the name of the file, and the stored object.
    pub(crate) drawings: Vec<(String, Hash)>,
    /// They, in Markdown.
    pub(crate) text: String,
}

/* IMPLEMENTATIONS */

impl Source<'_> {
    /// The document in words.
    pub(crate) fn told(&self) -> Prose {
        let mut prose = Prose {
            text: format!("# {}\n", plain(&self.card.title)),
            ..Prose::default()
        };
        let credit = credit(&self.card.work);
        let credit = credit.trim_start_matches([',', ' ']);
        [credit, &self.card.work.about]
            .into_iter()
            .filter(|says| !says.is_empty())
            .for_each(|says| prose.add(&plain(says)));
        match self.doc.body(GlyphID::ROOT) {
            Some(Body::Session(_)) => self.session(&mut prose),
            Some(Body::Canvas) => self.note(&mut prose),
            Some(Body::Epub(_)) => self.epub(&mut prose),
            Some(Body::Pdf(_)) => self.pdf(&mut prose),
            _ => {},
        }
        prose
    }

    /// Adds each page of a note that is written on, as a picture, and what is
    /// quoted there.
    fn note(&self, prose: &mut Prose) {
        let kids = self.doc.kids(GlyphID::ROOT);
        let spots = self.leaves.spots();
        (1..)
            .zip(&self.leaves.leaves)
            .for_each(|(n, leaf)| {
                let shows = |id: &GlyphID| {
                    spots
                        .get(id)
                        .is_some_and(|spot| spot.meets(leaf))
                };
                let starts = |id: &GlyphID| {
                    spots.get(id).is_some_and(|spot| {
                        leaf.top <= spot.top && spot.top < leaf.foot
                    })
                };
                if kids.iter().any(shows) {
                    prose.picture(&format!("Page {n}"), "", *leaf);
                }
                kids.iter()
                    .filter(|id| starts(id))
                    .for_each(|id| self.quoted(*id, prose));
            });
    }

    /// Adds each page of a PDF that is written on: what is highlighted, in
    /// the order it is read, what is quoted, and the page as a picture if
    /// there is ink on it.
    fn pdf(&self, prose: &mut Prose) {
        let mut pages: Vec<(u32, GlyphID)> = self
            .doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| Some((id.number()?, *id)))
            .filter(|(_, id)| !self.doc.kids(*id).is_empty())
            .collect();
        pages.sort_unstable();
        pages
            .into_iter()
            .for_each(|(n, id)| {
                prose.add(&format!("## Page {}", n + 1));
                self.lit(id, prose);
                self.inked(id, &format!("Page {}", n + 1), prose);
            });
    }

    /// Adds what is highlighted in an EPUB, each under the heading it is
    /// below.
    fn epub(&self, prose: &mut Prose) {
        let mut marks: Vec<&Highlight> = self
            .doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| match self.doc.body(*id)? {
                Body::Highlight(mark) => Some(mark),
                _ => None,
            })
            .collect();
        marks.sort_by_key(|mark| mark.span.from);
        let over = |mark: &Highlight| {
            self.heads
                .iter()
                .rev()
                .find(|head| {
                    head.at
                        .is_some_and(|at| at <= mark.span.from)
                })
        };
        marks
            .chunk_by(|a, b| over(a) == over(b))
            .for_each(|marks| {
                if let Some(head) = over(marks[0]) {
                    prose.add(&format!("## {}", plain(&head.title)));
                }
                marks
                    .iter()
                    .for_each(|mark| prose.quote(&mark.span.quote.exact, None));
            });
    }

    /// Adds the turns of a session: each question as a picture, each answer
    /// as the agent wrote it, and each bubble as it stands.
    fn session(&self, prose: &mut Prose) {
        let spots = self.leaves.spots();
        let around = |bubble| self.around(bubble, &spots);
        let (mut asked, mut said, mut left) = (0, 0, 0);
        self.leaves
            .bubbles
            .iter()
            .for_each(|bubble| match &bubble.inside {
                Inside::Question => {
                    asked += 1;
                    let name = format!("Question {asked}");
                    prose.add(&format!("## {name}"));
                    let id = bubble
                        .turn
                        .unwrap_or(GlyphID::ROOT);
                    prose.picture(&name, "", around(bubble));
                    self.doc
                        .kids(id)
                        .iter()
                        .for_each(|kid| self.quoted(*kid, prose));
                },
                Inside::Answer { label, id, .. } => {
                    said += 1;
                    let name = format!("Answer {said}");
                    prose.add(&format!("## {name}"));
                    if let Some(reply) = answer(self.doc, *id) {
                        prose.reply(reply, &self.said(reply));
                    }
                    prose.add(&format!("*{}*", plain(label)));
                    self.lit(*id, prose);
                    if self
                        .doc
                        .kids(*id)
                        .iter()
                        .any(|kid| self.ink(*kid))
                    {
                        prose.picture(&name, "", around(bubble));
                    }
                },
                Inside::Applet(posed) => {
                    left += 1;
                    let says = says(&posed.applet);
                    let name = format!("Bubble {left}");
                    prose.picture(&name, &says, around(bubble));
                },
                Inside::Waiting { .. } | Inside::Failed { .. } => {},
            });
    }

    /// Adds what is highlighted on glyph `id`, in the order it is read.
    fn lit(&self, id: GlyphID, prose: &mut Prose) {
        let mut spans: Vec<_> = highlighted(self.doc, id).collect();
        spans.sort_by_key(|span| span.from);
        spans
            .iter()
            .for_each(|span| prose.quote(&span.quote.exact, None));
    }

    /// Adds what is quoted on page `id`, and it as a picture called `name`, if
    /// anything but highlights is on it.
    fn inked(&self, id: GlyphID, name: &str, prose: &mut Prose) {
        let kids = self.doc.kids(id);
        kids.iter()
            .for_each(|kid| self.quoted(*kid, prose));
        let leaf = id
            .number()
            .and_then(|n| self.leaves.leaves.get(n as usize));
        if let Some(leaf) = leaf.filter(|_| kids.iter().any(|id| self.ink(*id)))
        {
            prose.picture(name, "", *leaf);
        }
    }

    /// Whether glyph `id` is something written or pasted.
    fn ink(&self, id: GlyphID) -> bool {
        matches!(
            self.doc.body(id),
            Some(Body::Portal(_) | Body::Stroke(_))
        )
    }

    /// Adds the words that glyph `id`, if it was pasted, holds from another
    /// document, and those of what is pasted in it.
    fn quoted(&self, id: GlyphID, prose: &mut Prose) {
        let Some(Body::Portal(portal)) = self.doc.body(id) else {
            return;
        };
        snapped(self.doc, id)
            .iter()
            .for_each(|kid| match self.doc.body(*kid) {
                Some(Body::Highlight(mark)) => {
                    let words = &mark.span.quote.exact;
                    prose.quote(words, Some(&self.cited(&portal.origin)));
                },
                _ => self.quoted(*kid, prose),
            });
    }

    /// `origin`, where something was pasted from, in Markdown: a link, if that
    /// leaves with it.
    fn cited(&self, origin: &Origin) -> String {
        let page = origin
            .path
            .chain
            .first()
            .and_then(|id| id.number())
            .map(|n| format!(", page {}", n + 1))
            .unwrap_or_default();
        let title = format!("*{}*", plain(&origin.cite));
        match self.beside.get(&origin.path.doc) {
            Some(path) => format!("[{title}]({}){page}", way(path)),
            None => format!("{title}{page}"),
        }
    }

    /// What `reply` says, in Markdown, its links leading to the documents that
    /// leave with it.
    fn said(&self, reply: &Reply) -> String {
        let known = |doc| {
            self.beside
                .contains_key(&doc)
                .then_some(doc)
        };
        let text = shown(&reply.source, &known);
        self.beside
            .iter()
            .fold(lowered(&text, UNDER), |text, (doc, path)| {
                let link = format!("]({SCHEME}{doc})");
                text.replace(&link, &format!("]({})", way(path)))
            })
    }

    /// Where `bubble` is, with all that is written in it, past its edges too,
    /// where `spots` say that is.
    fn around(
        &self,
        bubble: &Bubble,
        spots: &HashMap<GlyphID, Bounds>,
    ) -> Bounds {
        let area = Space::of(Point::default()).rect(bubble.rect);
        let kids = bubble
            .turn
            .filter(|_| !matches!(bubble.inside, Inside::Applet(_)))
            .map_or(&[][..], |id| self.doc.kids(id));
        kids.iter()
            .filter_map(|id| spots.get(id).copied())
            .fold(area.grown(RIM), Bounds::join)
    }
}

impl Prose {
    /// Adds `block`, a blank line between it and what is above.
    fn add(&mut self, block: &str) {
        self.text
            .extend(["\n", block, "\n"]);
    }

    /// Adds `words` as a quotation, `cited`, if it is of something else.
    fn quote(&mut self, words: &str, cited: Option<&str>) {
        let cited = cited
            .map(|cited| format!("\n>\n> \u{2014} {cited}"))
            .unwrap_or_default();
        self.add(&format!("> {}{cited}", plain(words)));
    }

    /// Adds the picture called `name` of `area`, `says` being the words in it.
    fn picture(&mut self, name: &str, says: &str, area: Bounds) {
        let told = match says.is_empty() {
            false => format!("{name}: {}", plain(says)),
            true => name.to_owned(),
        };
        let file = format!("{name}.png");
        self.add(&named(&told, &file));
        self.pictures.push((file, area));
    }

    /// Adds `text`, what `reply` says, its drawings as files.
    fn reply(&mut self, reply: &Reply, text: &str) {
        let from = self.drawings.len();
        let mut drawings = Vec::new();
        let code: Vec<Option<String>> = drawn(&reply.blocks)
            .into_iter()
            .map(|drawing| {
                let n = from + drawings.len() + 1;
                let file = format!("Drawing {n}.svg");
                let shown = named(&format!("Drawing {n}"), &file);
                drawings.push((file, drawing?));
                Some(shown)
            })
            .collect();
        match coded(text, &code) {
            Some(text) => {
                self.add(text.trim());
                self.drawings.extend(drawings);
            },
            None => self.add(text.trim()),
        }
    }
}

/// For each block of code among `blocks` as they were written, what it draws,
/// if it does.
fn drawn(blocks: &[Block]) -> Vec<Option<Hash>> {
    blocks
        .iter()
        .flat_map(|block| match block {
            Block::List { items, .. } => items
                .iter()
                .flat_map(|item| drawn(item))
                .collect(),
            Block::Image(figure) => vec![Some(figure.object)],
            Block::Quote(blocks) => drawn(blocks),
            Block::Code { .. } => vec![None],
            _ => Vec::new(),
        })
        .collect()
}

/// The words `applet` shows, but those in its pictures.
fn says(applet: &Applet) -> String {
    let words: Vec<String> = applet
        .parts
        .iter()
        .flat_map(|part| worded(part, &Block::plain))
        .collect();
    flat(&words.join(" "))
}

/// The words `applet` shows or hides, each run of them on a line, `source`
/// saying what a formula was drawn from.
pub(crate) fn spelled(applet: &Applet, source: Sources) -> String {
    let lines: Vec<String> = applet
        .parts
        .iter()
        .flat_map(|part| worded(part, &|block| formed(block, source)))
        .map(|line| line.trim_end().to_owned())
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("\n")
}

/// The words of `block`, its formulas as the LaTeX they were drawn from.
fn formed(block: &Block, source: Sources) -> String {
    let mut drawn = block.figures().into_iter();
    block
        .plain()
        .chars()
        .map(|c| match c {
            OBJECT => drawn
                .next()
                .and_then(|object| source(&object))
                .map_or(UNTOLD.into(), |tex| format!("${tex}$")),
            _ => c.to_string(),
        })
        .collect()
}

/// The words `part` and what it holds show, `told` giving those of a block.
fn worded(part: &Part, told: &dyn Fn(&Block) -> String) -> Vec<String> {
    match part {
        Part::Control(control) => iter::once(&control.label)
            .chain(
                control
                    .states
                    .iter()
                    .map(|state| &state.label),
            )
            .cloned()
            .collect(),
        Part::Text(blocks) => blocks.iter().map(told).collect(),
        Part::Label(label) => vec![label.words.clone()],
        _ => part
            .parts()
            .into_iter()
            .flat_map(|part| worded(part, told))
            .collect(),
    }
}

/// The picture in `file`, described as `told`, a line of Markdown.
fn named(told: &str, file: &str) -> String {
    format!("![{told}]({})", way(file))
}

/// `path` as the address of a link.
fn way(path: &str) -> String {
    path.chars()
        .map(
            |c| match c.is_alphanumeric() || PLAIN.contains(&c) {
                false if c.is_ascii() => format!("%{:02X}", u32::from(c)),
                _ => c.to_string(),
            },
        )
        .collect()
}

/// `text` on one line, which Markdown reads as nothing but that: a formula in
/// it has no words.
fn plain(text: &str) -> String {
    let text = flat(&text.replace('\u{fffc}', "…"));
    let digits = text
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    let listed = digits > 0 && text[digits..].starts_with(['.', ')']);
    let starts = |at: usize| at == 0 || listed && at == digits;
    text.char_indices()
        .flat_map(|(at, c)| {
            let led = starts(at) && (listed && at > 0 || LEADING.contains(&c));
            let special = SPECIAL.contains(&c) || led;
            iter::repeat_n('\\', usize::from(special)).chain([c])
        })
        .collect()
}
