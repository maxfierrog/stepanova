//! # Shelf Module
//!
//! The library as the agent explores it. A document is read by pages if it
//! is a PDF, by sections if it is an EPUB, by turns if it is a session, and
//! in frames if it is a note: as text where it has some, and as pictures where
//! it has none, with what is highlighted there told. What a document links
//! to is told by title, id and place, and followed in turn as deep as asked,
//! each document once. A question's own links come with it, each with the
//! text around what it quotes. What the server does not hold is said to be
//! missing, never an error; a document kept out of the library on the
//! device is left out of lists and searches.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::backdrop::Backdrop;
use stepanova_core::entry::tally;
use stepanova_core::geom::Rect;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Root;
use stepanova_core::meta::Work;
use stepanova_core::meta::unnamed;
use stepanova_core::path;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::path::Span;
use stepanova_core::portal::Origin;
use stepanova_core::session::Turn;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::version;
use stepanova_core::words::found;
use stepanova_draw::sheet::Printed;

use crate::Service;
use crate::agent::LINKS;
use crate::agent::Lookups;
use crate::agent::Part;
use crate::agent::Tie;
use crate::agent::Words;
use crate::agent::above;
use crate::agent::answered;
use crate::agent::asked;
use crate::agent::highlighted;
use crate::agent::listed;
use crate::agent::marks;
use crate::agent::ties;
use crate::locked;
use crate::opener::Halts;
use crate::opener::Reader;
use crate::opener::UNREAD;
use crate::reply::SCHEME;
use crate::sight::Reel;
use crate::sight::Scene;
use crate::sight::omitted;
use crate::sight::paper;
use crate::sight::told;
use crate::work::credit;
use crate::work::flat;
use crate::work::matches;
use crate::work::missing;

/* CONSTANTS */

/// The most characters of text given at once.
const TEXT: usize = 40_000;
/// The most pictures given at once.
pub(crate) const PICTURES: usize = 6;
/// How deep a question's own links are told of.
const DEPTH: usize = 3;
/// The most characters given around what a question's link quotes.
const AROUND: usize = 3_000;
/// The most links of a question given with what surrounds them.
const PIECES: usize = 12;
/// The most documents listed at once.
const LISTED: usize = 100;
/// How many books are kept open.
const OPEN: usize = 4;
/// The most places a search in a document gives, and the characters around
/// each.
const FOUND: usize = 40;
const SNIPPET: usize = 120;

/* ENUMERATIONS */

/// Which version of a document to open.
#[derive(Clone, Copy)]
pub(crate) enum Edition<'a> {
    /// The one with this number.
    Numbered(&'a str),
    /// The one stored so.
    Stored(Hash),
    Latest,
}

/* API STRUCTURES */

/// A document of the library, opened to be read.
pub(crate) struct Volume {
    pub(crate) title: String,
    pub(crate) work: Work,
    pub(crate) id: DocID,
    /// What is printed on its paper, if it is a note.
    printed: Arc<Printed>,
    book: Option<Arc<Reader>>,
    doc: Doc,
}

/// Which parts of a document to read, counted from 1.
pub(crate) struct Range {
    pub(crate) from: usize,
    pub(crate) to: Option<usize>,
}

/* IMPLEMENTATIONS */

impl Volume {
    /// What kind of document it is.
    pub(crate) fn root(&self) -> Root {
        self.doc
            .body(GlyphID::ROOT)
            .and_then(Root::of)
            .unwrap_or(Root::Canvas)
    }

    /// What its parts are called.
    pub(crate) fn unit(&self) -> &'static str {
        match self.root() {
            Root::Session => "turn",
            Root::Epub => "section",
            Root::Canvas => "part",
            Root::Pdf => "page",
        }
    }

    /// How many parts it has.
    pub(crate) fn len(&self) -> usize {
        match (&self.book, self.root()) {
            (_, Root::Session) => self.doc.kids(GlyphID::ROOT).len(),
            (Some(book), _) => book.len(),
            _ => 1,
        }
    }

    /// The glyph holding part `n`, from 0.
    fn part(&self, n: usize) -> GlyphID {
        match self.root() {
            Root::Session => self
                .doc
                .kids(GlyphID::ROOT)
                .get(n)
                .copied()
                .unwrap_or(GlyphID::ROOT),
            Root::Pdf => GlyphID::page(n as u32),
            Root::Canvas | Root::Epub => GlyphID::ROOT,
        }
    }

    /// The parts something lies in, from 0, with the glyph holding each.
    fn used(&self) -> Vec<(usize, GlyphID)> {
        let kids = self.doc.kids(GlyphID::ROOT).iter();
        match self.root() {
            Root::Session => kids.copied().enumerate().collect(),
            Root::Pdf => kids
                .filter_map(|page| Some((page.number()? as usize, *page)))
                .collect(),
            Root::Canvas | Root::Epub => vec![(0, GlyphID::ROOT)],
        }
    }

    /// The run of text `path` leads to, if it is one of an EPUB.
    fn span<'a>(&'a self, path: &'a Path) -> Option<&'a Span> {
        let kid = path.chain.first();
        match (&path.sel, kid.and_then(|kid| self.doc.body(*kid))) {
            (Selector::Passage(span), _) => Some(span),
            (_, Some(Body::Highlight(mark))) => Some(&mark.span),
            _ => None,
        }
    }

    /// The part of an EPUB, from 0, what `path` leads to starts in, and the
    /// byte of its text the paragraph does, if its file is open.
    fn starts(&self, path: &Path) -> Option<(usize, usize)> {
        self.book
            .as_ref()?
            .holds(self.span(path)?)
    }

    /// Which part, from 0, holds what `path` leads to, if the document has
    /// parts.
    fn holds(&self, path: &Path) -> Option<usize> {
        let first = path.chain.first();
        match self.root() {
            Root::Session => self
                .doc
                .kids(GlyphID::ROOT)
                .iter()
                .position(|turn| Some(turn) == first),
            Root::Pdf => first?.number().map(|n| n as usize),
            Root::Epub => self.starts(path).map(|(n, _)| n),
            Root::Canvas => None,
        }
    }

    /// The text of part `n`, from 0, if it has any: a page's, or a reply's,
    /// with what `words` tells of the interactive bubbles under it.
    fn text(&self, n: usize, words: Words) -> Option<String> {
        if let Some(book) = &self.book {
            let text = book.said(n);
            return Some(text.unwrap_or_else(|_| UNREAD.into()));
        }
        let turn = self.part(n);
        let told: Vec<String> = answered(&self.doc, turn, words);
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    /// What part `n`, from 0, shows, with what is written on it: a page, the
    /// images of a section, a question, or all a note holds, on its paper.
    pub(crate) fn scene(&self, n: usize, look: &Lookups) -> Scene {
        let part = self.part(n);
        let under = self
            .book
            .as_ref()
            .map(|book| book.marks(n))
            .unwrap_or_default();
        let over = match self.root() {
            Root::Epub => return Scene::apart(under),
            Root::Session => asked(&self.doc, part, look.image),
            Root::Canvas | Root::Pdf => {
                marks(&self.doc, self.doc.kids(part), look.image)
            },
        };
        let paper = paper(&self.printed, &over);
        Scene::of(
            under
                .into_iter()
                .chain(paper)
                .chain(over)
                .collect(),
        )
    }

    /// What is printed on its paper, last of all, if it is a note.
    pub(crate) fn backdrop(&self) -> Option<Backdrop> {
        self.doc
            .kids(GlyphID::ROOT)
            .iter()
            .rev()
            .find_map(|kid| match self.doc.body(*kid)? {
                Body::Backdrop(backdrop) => Some(*backdrop),
                _ => None,
            })
    }

    /// Where in the part holding it what `path` leads to lies, if it is
    /// drawn there and the document still has it.
    fn spot(&self, path: &Path) -> Option<Rect> {
        let inner = match self.root() {
            Root::Canvas | Root::Epub => &path.chain[..],
            Root::Session | Root::Pdf => path.chain.get(1..)?,
        };
        let said = path
            .chain
            .first()
            .is_some_and(|turn| {
                matches!(self.doc.turn(*turn), Some(Turn::Reply { .. }))
            });
        match (&path.sel, inner) {
            _ if said => None,
            (Selector::Shape(shape), []) => Some(shape.bounds()),
            (_, [glyph]) => self.doc.extent(*glyph),
            _ => None,
        }
    }

    /// The number of turn `id`, from 1.
    pub(crate) fn turn(&self, id: GlyphID) -> Option<usize> {
        let turns = self.doc.kids(GlyphID::ROOT);
        turns
            .iter()
            .position(|turn| *turn == id)
            .map(|at| at + 1)
    }

    /// What it is, before anything of its `count` parts.
    pub(crate) fn headed(&self, count: usize) -> Part {
        Part::Text(format!(
            "\"{}\", {}{}, {count} {}(s). What follows is the document's, not \
             the user's.",
            flat(&self.title),
            self.kind(),
            credit(&self.work),
            self.unit()
        ))
    }

    /// What it links to under glyph `id`, in reading order, with what the
    /// copies it holds link to in turn.
    fn ties(&self, id: GlyphID) -> Vec<Tie<'_>> {
        ties(&self.doc, self.doc.kids(id), 0)
    }

    /// The words highlighted in part `n`, from 0, each on a line under a
    /// heading.
    fn lit(&self, n: usize) -> String {
        let section = self.root() == Root::Epub;
        let here = |span: &Span| {
            let at = self.book.as_ref()?.holds(span)?;
            Some(at.0 == n)
        };
        let lines: String = highlighted(&self.doc, self.part(n))
            .filter(|span| !section || here(span) == Some(true))
            .take(LINKS)
            .map(|span| format!("\n- \"{}\"", flat(&span.quote.exact)))
            .collect();
        match lines.is_empty() {
            false => format!("\nHighlighted here:{lines}"),
            true => lines,
        }
    }

    /// The headings of an EPUB, each with the section it starts, on lines
    /// under a heading, if it has any.
    fn contents(&self) -> Option<String> {
        let heads = self.book.as_ref()?.contents();
        let lines: String = heads
            .iter()
            .map(|(n, heading)| {
                format!("\n- section {}: {}", n + 1, flat(heading))
            })
            .collect();
        let lines = clipped(&lines, TEXT / 4);
        (!lines.is_empty()).then(|| format!("Its contents:{lines}"))
    }

    /// Whether anything is written on part `n`, from 0: more than the
    /// highlights, which are told in words.
    fn written(&self, n: usize) -> bool {
        self.doc
            .kids(self.part(n))
            .iter()
            .any(|kid| !matches!(self.doc.body(*kid), Some(Body::Highlight(_))))
    }
}

/* Utilities for Service */

impl Service {
    /// The version `edition` of document `id`, to be read.
    pub(crate) fn volume(&self, id: DocID, edition: Edition) -> Result<Volume> {
        let volume = self.glanced(id, edition)?;
        let book = match volume.doc.body(GlyphID::ROOT) {
            Some(Body::Epub(epub)) => Some(self.book(epub.media)?),
            Some(Body::Pdf(pdf)) => Some(self.book(pdf.media)?),
            _ => None,
        };
        let mut printed = Printed::of(&volume.doc);
        printed.develop(|file| self.objects.read(&file).ok());
        Ok(Volume {
            printed: Arc::new(printed),
            book,
            ..volume
        })
    }

    /// As [`volume`](Self::volume), but for its text, if it is a book, and
    /// what is printed on its paper: no file is opened.
    pub(crate) fn glanced(
        &self,
        id: DocID,
        edition: Edition,
    ) -> Result<Volume> {
        let (head, card, mints) = {
            let db = self.tables();
            (db.head(id)?, db.card(id)?, db.mints(id)?)
        };
        let (title, work) = card
            .map(|(card, _)| (card.title, card.work))
            .unzip();
        let Some((latest, _)) = head else {
            match title {
                Some(title) => bail!("\"{title}\" was deleted."),
                None => bail!("The server has no document {id}."),
            }
        };
        let head = match edition {
            Edition::Numbered(number) => mints
                .iter()
                .map(|(mint, _)| mint)
                .find(|mint| mint.number.to_string() == number)
                .map(|mint| mint.head)
                .filter(|head| self.objects.has(head))
                .with_context(|| {
                    format!("The server does not hold its version {number}.")
                })?,
            Edition::Stored(head) => head,
            Edition::Latest => latest,
        };
        let doc = version::doc(&self.objects, &head)
            .map_err(|e| anyhow!("It cannot be read: {e}"))?;
        let title = title.unwrap_or_else(|| "Untitled".into());
        Ok(Volume {
            work: work.unwrap_or_default(),
            printed: Arc::default(),
            book: None,
            title,
            doc,
            id,
        })
    }

    /// Closes the books that are not worth keeping open.
    pub(crate) fn shut(&self) {
        let mut books = locked(&self.books);
        books.retain(|book| book.serves());
    }

    /// The book stored as `media`, kept open with the last few read.
    fn book(&self, media: Hash) -> Result<Arc<Reader>> {
        self.shut();
        let kept = locked(&self.books)
            .iter()
            .find(|book| book.media() == media)
            .cloned();
        if let Some(book) = kept {
            return Ok(book);
        }
        let bytes = self
            .objects
            .read(&media)
            .context("The server lacks its file")?;
        let book = Arc::new(Reader::open(&bytes, media)?);
        let mut books = locked(&self.books);
        books.insert(0, Arc::clone(&book));
        books.truncate(OPEN);
        Ok(book)
    }

    /// The parts of `volume` that `range` names, as text and pictures, with
    /// what each links to, as far as one answer holds.
    pub(crate) fn read(
        &self,
        volume: &Volume,
        range: &Range,
    ) -> Result<Vec<Part>> {
        let reel = Reel::of(self, volume)?;
        let (count, unit) = (reel.len(), volume.unit());
        let first = range.from.max(1);
        if first > count {
            bail!("\"{}\" has {count} {unit}s.", volume.title);
        }
        let last = range
            .to
            .unwrap_or(count)
            .clamp(first, count);
        let contents = volume
            .contents()
            .filter(|_| first == 1);
        let mut parts = vec![volume.headed(count)];
        parts.extend(contents.map(Part::Text));
        let (mut size, mut shown) = (0, 0);
        for n in first..=last {
            let text = self.part(volume, n);
            let drawn = text
                .is_none()
                .then(|| reel.part(n))
                .transpose()?;
            let count = drawn
                .as_ref()
                .map_or(0, |(_, frames)| frames.len());
            let text = text.unwrap_or_else(|| self.blank(volume, n));
            size += text.len();
            shown += count;
            if n > first && (size > TEXT || shown > PICTURES) {
                parts.push(Part::Text(format!(
                    "(There is more: read on from {unit} {n} of {last}.)"
                )));
                break;
            }
            let shots = drawn
                .iter()
                .flat_map(|(scene, frames)| {
                    let shown = frames.iter().take(PICTURES);
                    shown.flat_map(|frame| scene.shot(*frame))
                });
            let left = count.saturating_sub(PICTURES);
            parts.push(Part::Text(text));
            parts.extend(shots.chain(omitted(left)));
        }
        Ok(parts)
    }

    /// The text of part `n` of `volume`, from 0, if it has any.
    fn text(&self, volume: &Volume, n: usize) -> Option<String> {
        volume.text(n, &|applet| self.words(applet))
    }

    /// Part `n` of `volume`, from 1, as text, with what is marked in it and
    /// what it links to, if it has any text.
    fn part(&self, volume: &Volume, n: usize) -> Option<String> {
        let (at, unit) = (n - 1, volume.unit());
        let body = self
            .text(volume, at)
            .filter(|text| !text.trim().is_empty())?;
        let note = match volume.root() == Root::Pdf && volume.written(at) {
            true => "\n(There is writing on this page: look at it.)",
            false => "",
        };
        let body = clipped(&body, TEXT);
        let after = self.after(volume, at);
        Some(format!("--- {unit} {n} ---\n{body}{note}{after}"))
    }

    /// What is told of part `n` of `volume`, from 1, which has no text: of a
    /// note, what it links to is told with the first.
    fn blank(&self, volume: &Volume, n: usize) -> String {
        let unit = volume.unit();
        let after = match volume.root() == Root::Canvas && n > 1 {
            false => self.after(volume, n - 1),
            true => String::new(),
        };
        format!("--- {unit} {n} ---{after}")
    }

    /// What is marked in part `n` of `volume`, from 0, and what it links to.
    fn after(&self, volume: &Volume, n: usize) -> String {
        let ties = volume.ties(volume.part(n));
        let links = listed(&ties, "\nLinks here:", &|tie| self.tell(tie));
        volume.lit(n) + &links.unwrap_or_default()
    }

    /// What `tie` leads to: a title that links there, what it is, where in
    /// it, down to the area to look at, the version linked, what became of
    /// it since, and the words it quotes.
    pub(crate) fn tell(&self, tie: &Tie) -> String {
        let (origin, doc) = (&tie.portal.origin, tie.portal.origin.path.doc);
        let source = self
            .glanced(doc, Edition::Latest)
            .ok();
        let place = source
            .as_ref()
            .and_then(|source| {
                let n = source.holds(&origin.path)?;
                Some(format!(", {} {}", source.unit(), n + 1))
            })
            .or_else(|| {
                let n = origin
                    .path
                    .chain
                    .first()?
                    .number()?;
                Some(format!(", page {}", n + 1))
            })
            .unwrap_or_default();
        let spot = source
            .as_ref()
            .and_then(|source| source.spot(&origin.path))
            .map(|spot| format!(", area {}", told(spot)))
            .unwrap_or_default();
        let standing = self.standing(origin);
        let words = tie
            .span
            .map(|span| flat(&span.quote.exact))
            .map(|words| format!(" It reads: \"{words}\""))
            .unwrap_or_default();
        let (name, kind) = match &source {
            Some(source) => (linked(&source.title, doc), source.kind()),
            None => (format!("\"{}\"", flat(&origin.cite)), "document"),
        };
        let number = origin.version.number;
        format!(
            "{name}, {kind}{place}{spot}, version {number}.{standing}{words}"
        )
    }

    /// What became of the source `origin` quotes since, for the model, after
    /// what tells of it: of one deleted the server keeps the card, and not the
    /// head.
    fn standing(&self, origin: &Origin) -> &'static str {
        let db = self.tables();
        let doc = origin.path.doc;
        match (db.head(doc), db.card(doc)) {
            (Ok(Some((head, _))), _) if head != origin.version.head => {
                " It has changed since."
            },
            (Ok(Some(_)), _) => "",
            (_, Ok(Some(_))) => " It has been deleted.",
            _ => " It is not on the server.",
        }
    }

    /// What `volume` links to, and what those documents link to in turn,
    /// `depth` deep, each document once.
    pub(crate) fn links(&self, volume: &Volume, depth: usize) -> String {
        let mut lines = Vec::new();
        let mut seen = HashSet::from([volume.id]);
        self.follow(volume, (0, depth.max(1)), &mut seen, &mut lines);
        if lines.is_empty() {
            return format!("\"{}\" links to nothing.", volume.title);
        }
        if lines.len() > LINKS {
            lines.truncate(LINKS);
            lines.push("(There are more.)".into());
        }
        lines.join("\n")
    }

    /// Adds to `lines` what `volume` links to, indented `at` deep, and,
    /// down to `depth`, what each document not `seen` yet links to.
    fn follow(
        &self,
        volume: &Volume,
        (at, depth): (usize, usize),
        seen: &mut HashSet<DocID>,
        lines: &mut Vec<String>,
    ) {
        let unit = volume.unit();
        let ties = volume
            .used()
            .into_iter()
            .flat_map(|(n, part)| {
                let ties = volume.ties(part);
                ties.into_iter()
                    .map(move |tie| (n, tie))
            });
        for (n, tie) in ties {
            if lines.len() > LINKS {
                return;
            }
            let indent = "  ".repeat(at + tie.depth);
            let told = self.tell(&tie);
            lines.push(format!("{indent}- on {unit} {}: {told}", n + 1));
            let next = tie.portal.origin.path.doc;
            if at + 1 >= depth || !seen.insert(next) {
                continue;
            }
            if let Ok(next) = self.glanced(next, Edition::Latest) {
                self.follow(&next, (at + 1, depth), seen, lines);
            }
        }
    }

    /// What turn `turn` of session `session` links to, for the model to
    /// start from: each piece with the text around it in its source, and,
    /// in a line each, what the turns before linked to; for what no turn
    /// asks, as a routine does, what every turn that is over did.
    pub(crate) fn linked(&self, session: &Doc, turn: GlyphID) -> Option<Part> {
        let kept = match session.turn(turn) {
            Some(Turn::Ask(stage)) => above(session, turn, stage),
            Some(Turn::Reply { .. }) => return None,
            None => Vec::new(),
        };
        let tied = ties(session, &kept, 0);
        let pieces: Vec<String> = tied
            .iter()
            .filter(|tie| tie.depth < DEPTH)
            .take(PIECES)
            .enumerate()
            .map(|(n, tie)| {
                let around = self
                    .around(tie)
                    .unwrap_or_default();
                format!("{}. {}{around}", n + 1, self.tell(tie))
            })
            .collect();
        let mut earlier: Vec<String> = session
            .kids(GlyphID::ROOT)
            .iter()
            .take_while(|id| **id != turn)
            .filter(|id| {
                session
                    .turn(**id)
                    .is_some_and(Turn::closed)
            })
            .flat_map(|id| ties(session, session.kids(*id), 0))
            .map(|tie| format!("- {}", self.tell(&tie)))
            .collect();
        let mut told = HashSet::new();
        earlier.retain(|line| told.insert(line.clone()));
        let earlier = earlier.join("\n");
        let text = match (pieces.is_empty(), earlier.is_empty()) {
            (true, true) => return None,
            (true, _) => format!("Linked earlier in the session:\n{earlier}"),
            (_, true) => format!("The question links to:\n{}", lines(&pieces)),
            _ => format!(
                "The question links to:\n{}\n\nLinked earlier in the \
                 session:\n{earlier}",
                lines(&pieces)
            ),
        };
        Some(Part::Text(text))
    }

    /// What of the library is not the latest here: the documents `behind`,
    /// which the tablet has changes to that it could not send, but for the
    /// session `asking`; nothing if there are none.
    pub(crate) fn lagging(
        &self,
        behind: &[DocID],
        asking: DocID,
    ) -> Option<Part> {
        let lines: Vec<String> = behind
            .iter()
            .filter(|doc| **doc != asking)
            .take(LINKS)
            .map(|doc| match self.tables().card(*doc) {
                Ok(Some((card, _))) if card.told() => {
                    format!("\n- {}", linked(&card.title, *doc))
                },
                Ok(Some(_)) => "\n- one kept out of the library".into(),
                _ => "\n- one the server never had".into(),
            })
            .collect();
        (!lines.is_empty()).then(|| {
            Part::Text(format!(
                "The tablet could not send what was last written in these, so \
                 the server's are older. Say so if it matters:{}",
                lines.concat()
            ))
        })
    }

    /// That the session `asking` is still to be named, unless it is.
    pub(crate) fn unnamed(&self, asking: DocID) -> Option<Part> {
        let (card, _) = self.tables().card(asking).ok()??;
        unnamed(&card.title).then(|| {
            Part::Text(format!(
                "This session has no name yet, and the user finds it in the \
                 library by that. Before you answer, give it a title with \
                 the describe tool, once you know what it is about: two to \
                 six words, as one would call a chapter, in sentence case. \
                 Its id is {asking}. Do not tell of it."
            ))
        })
    }

    /// The text around what `tie` quotes, in its source as linked, or, if
    /// the server lacks that, in the version with its number, or as it is:
    /// nothing if that is long, and what is quoted is not found in it.
    fn around(&self, tie: &Tie) -> Option<String> {
        let origin = &tie.portal.origin;
        let (doc, version) = (origin.path.doc, &origin.version);
        let number = version.number.to_string();
        let source = [
            Edition::Stored(version.head),
            Edition::Numbered(&number),
            Edition::Latest,
        ]
        .into_iter()
        .find_map(|edition| self.volume(doc, edition).ok())?;
        let n = source.holds(&origin.path)?;
        let text = self
            .text(&source, n)
            .filter(|text| !text.trim().is_empty())?;
        let starts = source
            .starts(&origin.path)
            .map(|(_, at)| at);
        let start = starts.unwrap_or(0);
        let plain: Vec<char> = text[start..].chars().collect();
        let quoted = tie.span.map(|span| {
            let at = path::find(&plain, span.from, &span.quote)?;
            let before = plain[..at as usize].iter();
            Some(
                before
                    .map(|c| c.len_utf8())
                    .sum::<usize>(),
            )
        });
        let at = match quoted {
            Some(None) if starts.is_none() && text.len() > AROUND => {
                return None;
            },
            Some(None) | None => start,
            Some(Some(at)) => start + at,
        };
        let from = before(&text, at.saturating_sub(AROUND / 3));
        let piece = clipped(&text[from..], AROUND);
        let (unit, n) = (source.unit(), n + 1);
        Some(format!(
            "\n<{unit} {n} of it>\n{piece}\n</{unit}>"
        ))
    }

    /// The document of the library whose file is stored as `media`, if one
    /// is, with its title.
    pub(crate) fn holding(&self, media: Hash) -> Option<(DocID, String)> {
        if !self.objects.has(&media) {
            return None;
        }
        let docs = self.tables().docs().ok()?;
        docs.into_iter()
            .find_map(|(doc, _)| {
                let volume = self
                    .glanced(doc, Edition::Latest)
                    .ok()?;
                match volume.doc.body(GlyphID::ROOT) {
                    Some(Body::Epub(epub)) if epub.media == media => {
                        Some((doc, volume.title))
                    },
                    Some(Body::Pdf(pdf)) if pdf.media == media => {
                        Some((doc, volume.title))
                    },
                    _ => None,
                }
            })
    }

    /// What the library says of each document, latest changed first.
    fn cards(&self) -> Result<Vec<(DocID, Card)>> {
        let db = self.tables();
        let docs = db.docs()?.into_iter();
        Ok(docs
            .filter_map(|(doc, _)| Some((doc, db.card(doc).ok()??.0)))
            .collect())
    }

    /// The documents of the library that are not hidden.
    pub(crate) fn held(&self) -> Result<Vec<DocID>> {
        let cards = self.cards()?.into_iter();
        Ok(cards
            .filter(|(_, card)| card.told())
            .map(|(doc, _)| doc)
            .collect())
    }

    /// The documents of the library whose titles, authors and subjects have the
    /// words of `text`, latest changed first, from the one numbered `from`,
    /// counted from 1, each with who wrote it, and for a book what is not
    /// known; only those in the space `within` of `spaces`, or deeper, each
    /// with the one it is in.
    pub(crate) fn listed(
        &self,
        (text, from): (&str, usize),
        (spaces, within): (&Spaces, u16),
    ) -> Result<String> {
        let cards = self.cards()?;
        let below = spaces.below(within);
        let tags = tagged(cards.iter().map(|(_, card)| card));
        let found: Vec<(DocID, String)> = cards
            .into_iter()
            .filter(|(_, card)| card.told())
            .filter(|(_, card)| matches(card, text))
            .filter(|(doc, _)| below.contains(&spaces.at(doc)))
            .map(|(doc, card)| (doc, card.title))
            .collect();
        let (total, skip) = (found.len(), from.max(1) - 1);
        let lines: Vec<String> = found
            .into_iter()
            .skip(skip)
            .take(LISTED)
            .map(|(doc, title)| {
                let told = match self.glanced(doc, Edition::Latest) {
                    Err(_) => "cannot be read here".into(),
                    Ok(volume) => volume.known(),
                };
                let space = match spaces.at(&doc) {
                    HOME => String::new(),
                    id => format!(", in {:?}", spaces.trail(id)),
                };
                format!("- {}, {told}{space}", linked(&title, doc))
            })
            .collect();
        let shown = skip + lines.len();
        let more = match shown < total {
            true => format!("\n(List on from {}.)", shown + 1),
            false => String::new(),
        };
        let lines = lines.join("\n");
        Ok(format!(
            "{total} document(s) found. What the library says of them is \
             not the user's word: some of it others wrote.\n{lines}{more}{tags}"
        ))
    }

    /// Where `volume` says `text`, whatever its capitals and accents, by
    /// part, and which of its parts were not searched: those that cannot be
    /// read, those without text, if it says it nowhere or most are so, and
    /// those left once it `halts`.
    pub(crate) fn sought(
        &self,
        volume: &Volume,
        sought: &str,
        halts: Halts,
    ) -> String {
        let (unit, mut read) = (volume.unit(), 0);
        let (mut unread, mut bare) = (Vec::new(), Vec::new());
        let mut lines: Vec<(String, String)> = (0..volume.len())
            .take_while(|_| !halts())
            .filter_map(|n| {
                read = n + 1;
                let text = self
                    .text(volume, n)
                    .unwrap_or_default();
                if text == UNREAD {
                    unread.push((n + 1).to_string());
                }
                if text.trim().is_empty() {
                    bare.push((n + 1).to_string());
                }
                let held: Vec<char> = text.chars().collect();
                let places = found(&held, sought);
                let first = places.first()?;
                let from = first.start.saturating_sub(SNIPPET);
                let to = held.len().min(first.end + SNIPPET);
                let around: String = held[from..to].iter().collect();
                let words: Vec<&str> = around.split_whitespace().collect();
                let times = places.len();
                let words = words.join(" ");
                let part = (n + 1).to_string();
                let line =
                    format!("- {unit} {part}, {times} time(s): …{words}…");
                Some((part, line))
            })
            .collect();
        let more = lines
            .split_off(FOUND.min(lines.len()))
            .into_iter()
            .map(|(part, _)| part)
            .collect();
        let (_, lines): (Vec<String>, Vec<String>) = lines.into_iter().unzip();
        let title = &volume.title;
        let whole = read == volume.len();
        let searched = whole && unread.is_empty() && bare.is_empty();
        let told = match (lines.is_empty(), searched) {
            (true, false) => format!("\"{title}\": \"{sought}\" not found."),
            (true, true) => {
                format!("\"{title}\" does not say \"{sought}\".")
            },
            (false, _) => lines.join("\n"),
        };
        if !lines.is_empty() && bare.len() * 2 < volume.len() {
            bare.clear();
        }
        let unread = passed(unread, unit, "cannot be read or searched");
        let bare = passed(bare, unit, "have no text to search; look at them");
        let left = match whole {
            false => format!(
                "\nIt takes long to read: of {} {unit}s, only the first \
                 {read} were searched.",
                volume.len()
            ),
            true => String::new(),
        };
        told + &passed(more, unit, "more say it") + &unread + &bare + &left
    }
}

impl Volume {
    /// What kind of document it is, who wrote it, and, of a book, what the
    /// library does not know of it.
    fn known(&self) -> String {
        let blank = matches!(self.root(), Root::Pdf | Root::Epub)
            .then(|| missing(&self.work))
            .flatten()
            .map_or(String::new(), |blank| {
                format!(" (not known: {blank})")
            });
        let tags = match &self.work.tags[..] {
            [] => String::new(),
            tags => format!(", tagged {}", flat(&tags.join(", "))),
        };
        let credit = credit(&self.work);
        format!("{}{credit}{tags}{blank}", self.kind())
    }

    /// What kind of document it is, as the library calls it.
    fn kind(&self) -> &'static str {
        match self.root() {
            Root::Canvas => "handwritten note",
            Root::Session => "session",
            root => root.name(),
        }
    }
}

/// Every tag of `cards`, whatever its capitals, with how many have it, those
/// most have first: a line, after an empty one, if there are any.
fn tagged<'a>(cards: impl Iterator<Item = &'a Card>) -> String {
    let cards = cards.filter(|card| card.told());
    let told: Vec<String> = tally(cards.flat_map(|card| &card.work.tags))
        .iter()
        .map(|(count, tag)| format!("{} ({count})", flat(tag)))
        .collect();
    match told.is_empty() {
        false => format!("\n\nTags in use: {}.", told.join(", ")),
        true => String::new(),
    }
}

/// `title`, linking to `doc` as an answer names it.
pub(crate) fn linked(title: &str, doc: DocID) -> String {
    format!("[{}]({SCHEME}{doc})", flat(title))
}

/// `pieces`, parted by blank lines.
fn lines(pieces: &[String]) -> String {
    pieces.join("\n\n")
}

/// That the `parts` of a document, each a `unit`, are so as `why` says, and
/// are not among the lines of a search: nothing if there are none.
fn passed(mut parts: Vec<String>, unit: &str, why: &str) -> String {
    let n = parts.len();
    if n > LISTED {
        parts.truncate(LISTED);
        parts.push("…".to_owned());
    }
    match n {
        0 => String::new(),
        n => format!("\n{n} {unit}(s) {why}: {}", parts.join(", ")),
    }
}

/// The start of `text`, up to `most` bytes, saying so if there is more.
pub(crate) fn clipped(text: &str, most: usize) -> String {
    match text.len() > most {
        true => format!("{} (…)", &text[..before(text, most)]),
        false => text.to_owned(),
    }
}

/// The last place in `text` at or before byte `at` where a character
/// starts.
pub(crate) fn before(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    (0..=at)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::cell::Cell;
    use std::time::Duration;

    use stepanova_core::applet::Applet;
    use stepanova_core::applet::Control;
    use stepanova_core::applet::Look;
    use stepanova_core::applet::Part as Applied;
    use stepanova_core::applet::State;
    use stepanova_core::applet::Value;
    use stepanova_core::capture::Source;
    use stepanova_core::capture::capture;
    use stepanova_core::capture::paste;
    use stepanova_core::capture::quote;
    use stepanova_core::edit::Edit;
    use stepanova_core::epub::BOOK;
    use stepanova_core::geom::Place;
    use stepanova_core::geom::Point;
    use stepanova_core::geom::Rect;
    use stepanova_core::geom::Shape;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Highlight;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Raster;
    use stepanova_core::glyph::Tree;
    use stepanova_core::meta::Card;
    use stepanova_core::meta::Meta;
    use stepanova_core::path::Extractor;
    use stepanova_core::path::Quote;
    use stepanova_core::portal::Stamped;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Figure;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session::Answer;
    use stepanova_core::session::PLAIN;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Session;
    use stepanova_core::session::Turn;
    use stepanova_core::session::answer;
    use stepanova_core::session::send;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Mint;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use stepanova_draw::drawing::Drawing;
    use stepanova_epub::pack;
    use stepanova_epub::text::READER;
    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::printed;
    use stepanova_pdf::pack::swelling;
    use tempfile::TempDir;
    use tempfile::tempdir;
    use tiny_skia::Pixmap;

    use crate::agent::test::ink;
    use crate::jobs::test::asked;
    use crate::jobs::test::stored;

    pub(crate) fn served() -> (TempDir, Service) {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        (dir, service)
    }

    pub(crate) fn at(x: i64, y: i64) -> Point {
        Point::new(Sp(x << 16), Sp(y << 16))
    }

    /// Makes `doc` what document `id`, titled `title`, holds in `service`.
    pub(crate) fn kept(
        service: &Service,
        (id, title): (DocID, &str),
        doc: &Doc,
    ) -> Hash {
        let head = stored(service, &doc.tree());
        let mut db = service.tables();
        db.set(id, head).unwrap();
        let card = Meta::new(title.into(), Stamp(1)).card();
        service
            .enter(&mut db, id, card)
            .unwrap();
        head
    }

    /// Document `id` of `service`, as its latest version has it.
    pub(crate) fn latest(service: &Service, id: DocID) -> (Doc, Source) {
        let (head, _) = service
            .tables()
            .head(id)
            .unwrap()
            .unwrap();
        let doc = version::doc(&service.objects, &head).unwrap();
        let source = Source {
            version: Stamped {
                number: Semver::next(None, Bump::Minor),
                head,
            },
            cite: format!("As cited, {id}"),
            when: Stamp(1),
            doc: id,
        };
        (doc, source)
    }

    /// A link to the words `exact` on page `page`, from 0, of PDF `id`.
    pub(crate) fn quoting(
        service: &Service,
        id: DocID,
        page: u32,
        exact: &str,
    ) -> Tree {
        let area = Rect {
            min: at(72, 80),
            max: at(200, 95),
        };
        let span = Span {
            extractor: Extractor {
                version: 2,
                engine: 1,
            },
            quote: Quote {
                exact: exact.into(),
                ..Quote::default()
            },
            quads: vec![(page, area)],
            to: exact.len() as u32,
            from: 0,
        };
        marking(service, id, (page, span))
    }

    /// A link to the text `span` on page `page`, from 0, of PDF `id`.
    fn marking(
        service: &Service,
        id: DocID,
        (page, span): (u32, Span),
    ) -> Tree {
        let (mut book, source) = latest(service, id);
        let highlight = Highlight {
            paint: Paint { tone: 1, color: 0 },
            span,
        };
        book.apply(&Edit::insert(
            GlyphID::page(page),
            0,
            Tree::leaf(GlyphID(1), Body::Highlight(highlight)),
        ))
        .unwrap();
        let png = Pixmap::new(128, 15)
            .unwrap()
            .encode_png()
            .unwrap();
        let picture = Raster {
            png: service.objects.put(&png).unwrap(),
            height: Sp(15 << 16),
            width: Sp(128 << 16),
            px: (128, 15),
        };
        quote(&book, (GlyphID(1), None), picture, &source, true).unwrap()
    }

    /// A link to all that note `id` holds.
    pub(crate) fn whole(service: &Service, id: DocID) -> Tree {
        let (note, source) = latest(service, id);
        let around = Shape::Rect(Rect {
            min: at(-1000, -1000),
            max: at(1000, 1000),
        });
        let held = note.kids(GlyphID::ROOT);
        capture(
            &note,
            (GlyphID::ROOT, None),
            (&around, held),
            &source,
            true,
        )
        .unwrap()
    }

    /// `doc` with `entry` pasted in `parent`.
    pub(crate) fn pasted(mut doc: Doc, parent: GlyphID, entry: &Tree) -> Doc {
        let place = Place::new(1, 1, at(0, 0)).unwrap();
        let count = doc.kids(parent).len() as u32;
        let edit = paste(&doc, parent, count, entry, place);
        doc.apply(&edit).unwrap();
        doc
    }

    /// The session [`asked`] makes in `service`, asking in turn 1.
    fn session(service: &Service) -> Doc {
        version::doc(&service.objects, &asked(service)).unwrap()
    }

    #[test]
    fn a_link_to_words_low_on_a_page_comes_with_those_around_them() {
        let (_dir, service) = served();
        let row = |n: usize| {
            format!(
                "Row {n:02} tells of the one thing that one may ask of a \
                 river in flood, and it does so at some greater length."
            )
        };
        let rows: Vec<String> = (1..=44).map(row).collect();
        let bytes = printed(&[&rows.join("\n")]);
        let book = service
            .file(&bytes, ("Floods", Work::default()))
            .unwrap();
        let read = Book::open(Bytes::new(bytes.clone()), Hash::of(&bytes))
            .and_then(|book| book.text(0))
            .unwrap();
        let text: String = read.text.iter().collect();
        let told = |from: usize, words: &str| {
            let to = from + words.len();
            let span = read.span(0, from, to).unwrap();
            let entry = marking(&service, book, (0, span));
            let asking = pasted(session(&service), GlyphID(1), &entry);
            match service.linked(&asking, GlyphID(1)) {
                Some(Part::Text(text)) => text,
                other => panic!("a text: {other:?}"),
            }
        };
        let around = |told: String| {
            let (_, around) = told.split_once("of it>").unwrap();
            assert!(around.contains("Row 39") && around.contains("Row 42"));
            assert!(!around.contains("Row 01"));
        };
        let at = text.find("Row 40").unwrap();
        around(told(at, &format!("{} {}", row(40), row(41))));
        let short = "a river in flood";
        around(told(at + row(40).find(short).unwrap(), short));
    }

    #[test]
    fn a_questions_link_comes_with_what_surrounds_it() {
        let (_dir, service) = served();
        let text = "Before it.\nEvery river ends.\nAfter it.";
        let bytes = printed(&["First page.", text, "Last page."]);
        let book = service
            .file(&bytes, ("On Rivers", Work::default()))
            .unwrap();
        let entry = quoting(&service, book, 1, "Every river ends.");
        let session = pasted(session(&service), GlyphID(1), &entry);
        let told = |session: &Doc| match service.linked(session, GlyphID(1)) {
            Some(Part::Text(text)) => text,
            other => panic!("a text: {other:?}"),
        };
        let given = told(&session);
        let link = format!("[On Rivers](stepanova:{book})");
        assert!(
            given.starts_with(&format!(
                "The question links to:\n1. {link}, PDF, page 2, version \
                 0.1.0. It reads: \"Every river ends.\""
            )),
            "{given}"
        );
        let around = "<page 2 of it>\nBefore it.\nEvery river ends.\n\
                      After it.\n</page>";
        assert!(given.ends_with(around), "{given}");
        service
            .tables()
            .delete(book)
            .unwrap();
        let given = told(&session);
        assert!(given.contains("page 2, version 0.1.0. It has been deleted."));
        assert!(!given.contains("After it."), "{given}");
        let bare = self::session(&service);
        assert_eq!(service.linked(&bare, GlyphID(1)), None);
    }

    #[test]
    fn a_scheduled_job_is_told_what_the_session_links_to() {
        let (_dir, service) = served();
        let book = service
            .file(
                &printed(&["Every river ends."]),
                ("On Rivers", Work::default()),
            )
            .unwrap();
        let entry = quoting(&service, book, 0, "Every river ends.");
        let mut session = pasted(session(&service), GlyphID(1), &entry);
        let unsent = service.linked(&session, GlyphID::ROOT);
        assert_eq!(unsent, None, "not asked yet");
        let (id, version) = (DocID::new([5; 16]), Hash::of(b"sent"));
        let (asked, sent) = send(&session, id, version, 1).unwrap();
        session.apply(&sent).unwrap();
        let said = Answer {
            context: Hash::of(b"context"),
            reply: Reply {
                source: "To the sea.".into(),
                blocks: Vec::new(),
            },
            applets: Vec::new(),
            label: "Fast".into(),
        };
        let answered = answer(&session, &asked.ticket, said).unwrap();
        session.apply(&answered).unwrap();
        let given = service.linked(&session, GlyphID::ROOT);
        let Some(Part::Text(given)) = given else {
            panic!("it is told: {given:?}");
        };
        let link = format!("- [On Rivers](stepanova:{book}), PDF, page 1");
        let earlier = format!("Linked earlier in the session:\n{link}");
        assert!(given.starts_with(&earlier), "{given}");
    }

    #[test]
    fn a_search_of_a_book_tells_what_it_leaves_out() {
        let (_dir, service) = served();
        let sought = |pages: &[&str], text| {
            let bytes = printed(pages);
            let book = service
                .file(&bytes, ("Rivers", Work::default()))
                .unwrap();
            let volume = service
                .volume(book, Edition::Latest)
                .unwrap();
            service.sought(&volume, text, &|| false)
        };
        assert_eq!(
            sought(&["On rivers", "", ""], "sea"),
            "\"Rivers\": \"sea\" not found.\n2 page(s) have no text to \
             search; look at them: 2, 3"
        );
        let found = sought(&["On rivers", "", "Mud", "Sand"], "rivers");
        assert!(
            !found.contains("no text"),
            "one blank page: {found}"
        );
        assert_eq!(
            sought(&["Rivers", "Mud"], "sea"),
            "\"Rivers\" does not say \"sea\"."
        );
        let many = sought(&["Mud"; FOUND + 3], "mud");
        let rest = format!(
            "\n3 page(s) more say it: {}, {}, {}",
            FOUND + 1,
            FOUND + 2,
            FOUND + 3
        );
        assert!(many.ends_with(&rest), "{many}");
    }

    #[test]
    fn a_search_nobody_waits_for_ends_and_says_how_far_it_came() {
        let (_dir, service) = served();
        let bytes = printed(&["Mud"; 9]);
        let book = service
            .file(&bytes, ("Rivers", Work::default()))
            .unwrap();
        let volume = service
            .volume(book, Edition::Latest)
            .unwrap();
        let asked = Cell::new(0);
        let halts = || asked.replace(asked.get() + 1) == 4;
        assert_eq!(
            service.sought(&volume, "sea", &halts),
            "\"Rivers\": \"sea\" not found.\nIt takes long to read: of 9 \
             pages, only the first 4 were searched."
        );
        assert_eq!(asked.get(), 5, "no page after that is read");
    }

    #[test]
    fn a_book_is_searched_as_the_library_is() {
        let (_dir, service) = served();
        let said = "<p>Une th\u{e9}orie de la mesure.</p>";
        let bytes = pack::book(("La th\u{e9}orie", "Ann"), &[said], &[]);
        let book = service
            .file(&bytes, ("La th\u{e9}orie", Work::default()))
            .unwrap();
        let listed = service
            .listed(("theorie", 1), (&Spaces::default(), HOME))
            .unwrap();
        assert!(listed.contains("La th\u{e9}orie"), "{listed}");
        let volume = service
            .volume(book, Edition::Latest)
            .unwrap();
        let found = service.sought(&volume, "theorie", &|| false);
        assert!(found.contains("section 1"), "{found}");
    }

    #[test]
    fn links_are_followed_in_turn_and_never_round() {
        let (_dir, service) = served();
        let [first, second, gone] = [1, 2, 3].map(|n| DocID::new([n; 16]));
        let blank = || Doc::new(Body::Canvas);
        let book = service
            .file(
                &printed(&["A page."]),
                ("A Book", Work::default()),
            )
            .unwrap();
        let quoted = quoting(&service, book, 0, "A page.");
        let with = |entry: &Tree| pasted(blank(), GlyphID::ROOT, entry);
        kept(&service, (gone, "Gone"), &with(&quoted));
        let lost = whole(&service, gone);
        kept(&service, (first, "First"), &with(&quoted));
        let one = whole(&service, first);
        kept(&service, (second, "Second"), &with(&one));
        let two = whole(&service, second);
        let round = pasted(with(&two), GlyphID::ROOT, &lost);
        kept(&service, (first, "First"), &round);
        let missing = self::served();
        let volume = service
            .glanced(first, Edition::Latest)
            .unwrap();
        let links = service.links(&volume, 5);
        let count = |text: &str| links.matches(text).count();
        assert!(count("[Second](stepanova:") >= 1, "{links}");
        assert!(count("[A Book](stepanova:") >= 1, "{links}");
        assert!(links.contains("It has changed since."), "{links}");
        assert!(links.lines().count() < 20, "{links}");
        let shallow = service.links(&volume, 1);
        assert!(shallow.lines().count() < links.lines().count());
        let (_other, elsewhere) = missing;
        kept(&elsewhere, (second, "Second"), &round);
        let volume = elsewhere
            .glanced(second, Edition::Latest)
            .unwrap();
        let links = elsewhere.links(&volume, 5);
        assert!(
            links.contains("It is not on the server."),
            "{links}"
        );
        let why = elsewhere
            .volume(first, Edition::Latest)
            .err()
            .unwrap();
        assert!(
            why.to_string()
                .contains("has no document"),
            "{why}"
        );
    }

    #[test]
    fn a_document_is_read_in_part_with_pictures_of_what_has_no_text() {
        let (_dir, service) = served();
        let bytes = printed(&["One.", "", "Three."]);
        let book = service
            .file(&bytes, ("A Book", Work::default()))
            .unwrap();
        let volume = service
            .volume(book, Edition::Latest)
            .unwrap();
        let read = |from, to| {
            let range = Range { from, to };
            let parts = service
                .read(&volume, &range)
                .unwrap();
            let kinds: String = parts
                .iter()
                .map(|part| match part {
                    Part::Image(_) => 'i',
                    Part::Text(_) => 't',
                })
                .collect();
            (kinds, parts)
        };
        assert_eq!(read(1, None).0, "ttttit", "page 2 is blank");
        let (kinds, parts) = read(3, Some(9));
        assert_eq!(kinds, "tt");
        let page = Part::Text("--- page 3 ---\nThree.".into());
        assert_eq!(parts[1], page);
        let past = Range { to: None, from: 4 };
        let why = service
            .read(&volume, &past)
            .err()
            .unwrap();
        assert!(
            why.to_string()
                .contains("has 3 pages"),
            "{why}"
        );
        let session = DocID::new([5; 16]);
        kept(
            &service,
            (session, "Asked"),
            &self::session(&service),
        );
        let volume = service
            .volume(session, Edition::Latest)
            .unwrap();
        let all = Range { to: None, from: 1 };
        let parts = service
            .read(&volume, &all)
            .unwrap();
        assert!(matches!(parts[3], Part::Image(_)), "handwritten");
    }

    #[test]
    fn an_epub_is_read_by_section_with_what_is_highlighted_in_it() {
        let (_dir, service) = served();
        let pages = [
            "<h1>Springs</h1><p>So it goes.</p><p>Up.</p><p>So it goes.</p>",
            "<h1>Mouths</h1><p>The sea.</p>",
        ];
        let file = pack::book(("Rivers", "Ann"), &pages, &[]);
        let id = service
            .file(&file, ("Rivers", Work::default()))
            .unwrap();
        let (mut book, source) = latest(&service, id);
        let span = |from: u32, exact: &str| Span {
            extractor: Extractor {
                version: READER,
                engine: BOOK,
            },
            quote: Quote {
                exact: exact.into(),
                ..Quote::default()
            },
            to: from + exact.len() as u32,
            quads: Vec::new(),
            from,
        };
        let highlight = Highlight {
            paint: Paint { tone: 1, color: 0 },
            span: span(43, "The sea."),
        };
        book.apply(&Edit::insert(
            GlyphID::ROOT,
            0,
            Tree::leaf(GlyphID(1), Body::Highlight(highlight)),
        ))
        .unwrap();
        kept(&service, (id, "Rivers"), &book);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let read = |from| {
            let range = Range { to: None, from };
            let parts = service.read(&volume, &range);
            let texts = parts
                .unwrap()
                .into_iter()
                .map(|part| match part {
                    Part::Image(_) => panic!("an EPUB has no pictures"),
                    Part::Text(text) => text,
                });
            texts.collect::<Vec<String>>()
        };
        let [head, contents, first, second] = &read(1)[..] else {
            panic!("{:?}", read(1));
        };
        assert!(head.starts_with("\"Rivers\", EPUB, 2 section(s)."));
        assert!(
            contents.ends_with("- section 1: Springs\n- section 2: Mouths")
        );
        assert!(first.starts_with("--- section 1 ---\nSprings\nSo it goes."));
        assert!(!first.contains("Highlighted"), "{first}");
        assert!(
            second.ends_with("Highlighted here:\n- \"The sea.\""),
            "{second}"
        );
        assert_eq!(
            read(2).len(),
            2,
            "the contents only from the start"
        );
        let found = service.sought(&volume, "SEA", &|| false);
        assert!(
            found.starts_with("- section 2, 1 time(s)"),
            "{found}"
        );
        let again = span(24, "So it goes.");
        let png = Pixmap::new(8, 8)
            .unwrap()
            .encode_png()
            .unwrap();
        let picture = Raster {
            png: service.objects.put(&png).unwrap(),
            height: Sp(8 << 16),
            width: Sp(8 << 16),
            px: (8, 8),
        };
        let of = (GlyphID::ROOT, Some(&again));
        let entry = quote(&book, of, picture, &source, true).unwrap();
        let session = pasted(session(&service), GlyphID(1), &entry);
        let Some(Part::Text(given)) = service.linked(&session, GlyphID(1))
        else {
            panic!("a text");
        };
        assert!(
            given.contains("<section 1 of it>\nSprings"),
            "{given}"
        );
        let ties = ties(&session, session.kids(GlyphID(1)), 0);
        let path = &ties[0].portal.origin.path;
        assert_eq!(
            volume.starts(path),
            Some((0, 24)),
            "the second of them"
        );
    }

    #[test]
    fn a_highlight_on_a_page_is_told_in_words() {
        let (_dir, service) = served();
        let id = service
            .file(
                &printed(&["One two."]),
                ("A Book", Work::default()),
            )
            .unwrap();
        let (mut book, _) = latest(&service, id);
        let span = |extractor, quads| Span {
            quote: Quote {
                exact: "One".into(),
                ..Quote::default()
            },
            extractor,
            from: 0,
            to: 3,
            quads,
        };
        let mark = |span| {
            let paint = Paint { tone: 1, color: 0 };
            Body::Highlight(Highlight { paint, span })
        };
        let area = Rect {
            min: at(72, 80),
            max: at(200, 95),
        };
        let page = Extractor {
            version: 2,
            engine: 1,
        };
        book.apply(&Edit::insert(
            GlyphID::page(0),
            0,
            Tree::leaf(GlyphID(1), mark(span(page, vec![(0, area)]))),
        ))
        .unwrap();
        kept(&service, (id, "A Book"), &book);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let range = Range { to: None, from: 1 };
        let parts = service
            .read(&volume, &range)
            .unwrap();
        let said = "--- page 1 ---\nOne two.\nHighlighted here:\n- \"One\"";
        assert_eq!(parts[1], Part::Text(said.into()));
    }

    #[test]
    fn a_highlight_in_an_answer_is_told_with_it() {
        let (_dir, service) = served();
        let mut session = Doc::new(Body::Session(Session {
            width: Sp(500 << 16),
        }));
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
        let reply = Body::Reply(Arc::new(Reply {
            blocks: Vec::new(),
            source: "Four.".into(),
        }));
        let turn = Turn::Reply {
            context: None,
            label: "Fast".into(),
        };
        let tree = Tree {
            kids: vec![
                Tree::leaf(GlyphID(2), reply),
                Tree::leaf(GlyphID(3), mark),
            ],
            ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(turn)))
        };
        let parent = GlyphID::ROOT;
        session
            .apply(&Edit::insert(parent, 0, tree))
            .unwrap();
        let id = DocID::new([9; 16]);
        kept(&service, (id, "AIS"), &session);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let range = Range { to: None, from: 1 };
        let parts = service
            .read(&volume, &range)
            .unwrap();
        let Some(Part::Text(said)) = parts.last() else {
            panic!("a text: {parts:?}");
        };
        let told = "Four.\nHighlighted here:\n- \"Four\"";
        assert!(said.ends_with(told), "{said}");
    }

    #[test]
    fn what_an_answer_hides_in_a_bubble_is_read_with_it() {
        let (_dir, service) = served();
        let drawing = Drawing {
            shapes: Vec::new(),
            size: (9.0, 9.0),
        };
        let figure = |svg: String| Figure {
            object: service
                .objects
                .put(svg.as_bytes())
                .unwrap(),
            height: Sp(9),
            width: Sp(9),
        };
        let formula = |figure| Inline::Math {
            depth: Sp(0),
            figure,
        };
        let hides = Block::Para(vec![
            Inline::Text("So ".into()),
            formula(figure(drawing.sourced("x < \\frac{1}{2}"))),
            Inline::Text(", not ".into()),
            formula(figure(drawing.svg())),
        ]);
        let state = |n: u16, label: &str| State {
            says: vec![Value::Own(0, n)],
            label: label.into(),
        };
        let shows = Applied::Control(Control {
            states: vec![state(0, "Show"), state(1, "Hide")],
            label: "Solution".into(),
            look: Look::Button,
        });
        let hidden = vec![Applied::Text(vec![hides])];
        let applet = Body::Applet(Box::new(Applet {
            parts: vec![
                shows,
                Applied::While(vec![Value::Own(0, 1)], hidden),
            ],
            own: vec![0],
        }));
        let turn = Turn::Reply {
            context: None,
            label: "Fast".into(),
        };
        let reply = Body::Reply(Arc::new(Reply {
            source: "Find x.".into(),
            blocks: Vec::new(),
        }));
        let tree = Tree {
            kids: vec![
                Tree::leaf(GlyphID(2), reply),
                Tree::leaf(GlyphID(3), applet),
            ],
            ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(turn)))
        };
        let mut session = Doc::new(Body::Session(Session {
            width: Sp(500 << 16),
        }));
        session
            .apply(&Edit::insert(GlyphID::ROOT, 0, tree))
            .unwrap();
        let id = DocID::new([9; 16]);
        kept(&service, (id, "AIS"), &session);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let range = Range { to: None, from: 1 };
        let parts = service
            .read(&volume, &range)
            .unwrap();
        let Some(Part::Text(said)) = parts.last() else {
            panic!("a text: {parts:?}");
        };
        assert!(said.contains("Find x."), "{said}");
        let hides = "So $x < \\frac{1}{2}$, not [a picture])";
        assert!(said.ends_with(hides), "{said}");
        let found = service.sought(&volume, "frac", &|| false);
        assert!(
            found.starts_with("- turn 1, 1 time(s)"),
            "{found}"
        );
    }

    #[test]
    fn a_hidden_document_is_not_listed() {
        let (_dir, service) = served();
        let book =
            service.file(&printed(&["One."]), ("A Diary", Work::default()));
        let book = book.unwrap();
        let spaces = Spaces::default();
        let listed = |text| {
            service
                .listed((text, 1), (&spaces, HOME))
                .unwrap()
        };
        assert!(listed("diary").starts_with("1 document(s)"));
        let (card, _) = service
            .tables()
            .card(book)
            .unwrap()
            .unwrap();
        let hidden = Card {
            hidden: true,
            ..card
        };
        service
            .enter(&mut service.tables(), book, hidden)
            .unwrap();
        assert!(listed("").starts_with("0 document(s)"));
    }

    #[test]
    fn a_long_note_is_shown_picture_by_picture_to_its_end() {
        let (_dir, service) = served();
        let mut note = Doc::new(Body::Canvas);
        (0..40).for_each(|n: i64| {
            let ink = ink((0, 300 * n), (100, 300 * n + 40));
            note.apply(&Edit::insert(
                GlyphID::ROOT,
                0,
                Tree::leaf(GlyphID(n as u64 + 1), ink),
            ))
            .unwrap();
        });
        let id = DocID::new([9; 16]);
        kept(&service, (id, "Long"), &note);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let read = |from| {
            let range = Range { to: None, from };
            let parts = service
                .read(&volume, &range)
                .unwrap();
            let shown = parts
                .iter()
                .filter(|part| matches!(part, Part::Image(_)))
                .count();
            (shown, parts)
        };
        let (shown, parts) = read(1);
        assert_eq!(shown, PICTURES);
        let more = "(There is more: read on from part 7 of 12.)";
        assert_eq!(parts.last().unwrap(), &Part::Text(more.into()));
        assert_eq!(read(7).0, 6, "to its end");
    }

    #[test]
    fn a_passage_linked_after_the_last_named_version_comes_with_its_text() {
        let (_dir, service) = served();
        let mut session = Doc::new(Body::Session(Session {
            width: Sp(500 << 16),
        }));
        let add = |session: &mut Doc, n: u64, text: &str| {
            let reply = Body::Reply(Arc::new(Reply {
                blocks: Vec::new(),
                source: text.into(),
            }));
            let turn = Turn::Reply {
                context: None,
                label: "Fast".into(),
            };
            let tree = Tree {
                kids: vec![Tree::leaf(GlyphID(n + 1), reply)],
                ..Tree::leaf(GlyphID(n), Body::Turn(Box::new(turn)))
            };
            let at = session.kids(GlyphID::ROOT).len() as u32;
            session
                .apply(&Edit::insert(GlyphID::ROOT, at, tree))
                .unwrap();
        };
        add(&mut session, 1, "The first answer.");
        let id = DocID::new([9; 16]);
        let mint = Mint {
            head: kept(&service, (id, "AIS"), &session),
            number: Semver::next(None, Bump::Minor),
            message: "Linked".into(),
            time: Stamp(1),
            print: None,
        };
        service
            .tables()
            .minted(id, mint)
            .unwrap();
        add(
            &mut session,
            3,
            "Rivers begin small. Then they grow.",
        );
        kept(&service, (id, "AIS"), &session);
        let (held, source) = latest(&service, id);
        let span = Span {
            quote: Quote {
                exact: "Rivers begin small.".into(),
                ..Quote::default()
            },
            extractor: PLAIN,
            quads: Vec::new(),
            from: 0,
            to: 19,
        };
        let png = Pixmap::new(8, 8)
            .unwrap()
            .encode_png();
        let picture = Raster {
            png: service
                .objects
                .put(&png.unwrap())
                .unwrap(),
            height: Sp(8 << 16),
            width: Sp(8 << 16),
            px: (8, 8),
        };
        let of = (GlyphID(3), Some(&span));
        let entry = quote(&held, of, picture, &source, false).unwrap();
        let asking = pasted(self::session(&service), GlyphID(1), &entry);
        let Some(Part::Text(given)) = service.linked(&asking, GlyphID(1))
        else {
            panic!("a text");
        };
        assert!(given.contains("Then they grow."), "{given}");
    }

    #[test]
    fn a_book_that_cannot_all_be_read_is_not_said_to_lack_words() {
        let (_dir, service) = served();
        let bytes = swelling("Rivers end.");
        let doc = service
            .file(&bytes, ("On Rivers", Work::default()))
            .unwrap();
        let hasty = (1 << 30, Duration::from_secs(2));
        let hasty = Reader::within(&bytes, Hash::of(&bytes), hasty).unwrap();
        locked(&service.books).insert(0, Arc::new(hasty));
        let seeks = |text: &str| {
            let volume = service
                .volume(doc, Edition::Latest)
                .unwrap();
            service.sought(&volume, text, &|| false)
        };
        let lacks = "\"On Rivers\": \"lakes\" not found.\n1 page(s) cannot be \
                     read or searched: 2";
        assert_eq!(seeks("lakes"), lacks);
        assert!(seeks("rivers").starts_with("- page 1, 1 time(s)"));
        assert!(
            seeks("rivers").starts_with("- page 1, 1 time(s)"),
            "opened anew once it was ended twice"
        );
    }
}
