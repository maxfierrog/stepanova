//! # Search Module
//!
//! What documents say, as the server indexes it for content search: the
//! text of their glyphs, never their ink: each reply's plain text, and the
//! text each highlight quotes. Whoever changes a document need not know of
//! the index: it is brought up to the latest heads when the server starts,
//! and before each search. A search finds the glyphs whose text holds every
//! word asked, as a word begins, whatever its case and accents, best first:
//! each a hit with the path to its glyph, a snippet of its text, and the
//! snippet's matched words.

use anyhow::Result;
use stepanova_core::codec::REVISION;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::version;
use stepanova_core::wire::HITS;
use stepanova_core::wire::Hit;
use stepanova_core::wire::Response;

use crate::Service;
use crate::log;

/* CONSTANTS */

/// The indexer's version: its own, bumped whenever what it takes from a
/// version changes, and that of what it reads. With either, every document
/// is indexed again, as are those that an older build could not read.
const SCHEME: i64 = 2 << 32 | REVISION as i64;
/// What starts a matched word in a snippet the tables give.
pub(crate) const OPEN: char = '\u{2}';
/// What ends it.
pub(crate) const CLOSE: char = '\u{3}';

/* Utilities for Service */

impl Service {
    /// Brings the index up to every document's latest head, as made by this
    /// build.
    pub(crate) fn reindex(&self) -> Result<()> {
        let stale = {
            let mut db = self.tables();
            db.scheme(SCHEME)?;
            db.stale()?
        };
        stale
            .into_iter()
            .for_each(|(doc, head)| self.index(doc, head));
        Ok(())
    }

    /// Indexes `head`, the latest of `doc`, as saying nothing if its version
    /// cannot be read. That is read without the tables, which other requests
    /// go on using meanwhile.
    fn index(&self, doc: DocID, head: Hash) {
        let said = version::doc(&self.objects, &head)
            .map(|version| said(&version))
            .inspect_err(|e| log(format_args!("index {doc}: {e:#}")))
            .unwrap_or_default();
        let indexed = self
            .tables()
            .index(doc, head, &said);
        if let Err(e) = indexed {
            log(format_args!("index {doc}: {e:#}"));
        }
    }

    /// What a search for `text` finds, of `docs` alone if any are given: the
    /// glyphs whose text holds each of its words as a word begins, best first.
    pub(crate) fn search(
        &self,
        text: &str,
        docs: Option<&[DocID]>,
    ) -> Result<Response> {
        let Some(query) = query(text) else {
            return Ok(Response::Hits(Vec::new()));
        };
        self.reindex()?;
        let hits = self
            .tables()
            .search(&query, docs, HITS)?
            .into_iter()
            .map(|(doc, chain, snippet)| {
                let (snippet, marks) = marked(&snippet);
                let path = Path {
                    sel: Selector::Whole,
                    chain,
                    doc,
                };
                Hit {
                    snippet,
                    marks,
                    path,
                }
            })
            .collect();
        Ok(Response::Hits(hits))
    }
}

/// What the glyphs of `doc` say, never its ink, each with the chain from
/// the root's kid down to it.
fn said(doc: &Doc) -> Vec<(Vec<GlyphID>, String)> {
    within(doc, GlyphID::ROOT, &[])
}

/// What the glyphs under `id` of `doc` say, `chain` leading to `id`.
fn within(
    doc: &Doc,
    id: GlyphID,
    chain: &[GlyphID],
) -> Vec<(Vec<GlyphID>, String)> {
    doc.kids(id)
        .iter()
        .flat_map(|kid| {
            let chain = [chain, &[*kid]].concat();
            let own = doc
                .body(*kid)
                .and_then(text)
                .map(|text| (chain.clone(), text));
            own.into_iter()
                .chain(within(doc, *kid, &chain))
        })
        .collect()
}

/// What `body` says, if it says anything: a reply's plain text, or the
/// text a highlight quotes.
fn text(body: &Body) -> Option<String> {
    match body {
        Body::Highlight(highlight) => Some(highlight.span.quote.exact.clone()),
        Body::Reply(reply) => Some(reply.plain()),
        Body::Session(_)
        | Body::Portal(_)
        | Body::Raster(_)
        | Body::Stroke(_)
        | Body::Applet(_)
        | Body::Backdrop(_)
        | Body::Turn(_)
        | Body::Canvas
        | Body::Epub(_)
        | Body::Pdf(_)
        | Body::Page
        | Body::Opaque(_)
        | Body::Snap => None,
    }
}

/// `text` as a query of the index: every word, quoted, matched as a word
/// begins; none if it has no words.
fn query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|word| word.replace('"', ""))
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// `snippet`, its matched words between [`OPEN`] and [`CLOSE`], as the
/// snippet without them, on one line (each break in it a space), and the
/// ranges of its characters they marked.
fn marked(snippet: &str) -> (String, Vec<(u32, u32)>) {
    let text: String = snippet
        .chars()
        .filter(|ch| ![OPEN, CLOSE].contains(ch))
        .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
        .collect();
    let mut start = None;
    let marks = snippet
        .chars()
        .scan(0u32, |at, ch| {
            let here = *at;
            *at += u32::from(![OPEN, CLOSE].contains(&ch));
            Some((here, ch))
        })
        .filter_map(|(at, ch)| match ch {
            OPEN => {
                start = Some(at);
                None
            },
            CLOSE => start.take().map(|from| (from, at)),
            _ => None,
        })
        .collect();
    (text, marks)
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn a_version_that_cannot_be_read_is_tried_once() {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        let (doc, head) = (DocID::new([1; 16]), Hash::of(b"nowhere"));
        service
            .tables()
            .set(doc, head)
            .unwrap();
        let found = service
            .search("words", None)
            .unwrap();
        assert_eq!(found, Response::Hits(Vec::new()));
        assert_eq!(service.tables().stale().unwrap(), []);
    }

    #[test]
    fn a_text_is_found_as_it_reads_and_as_it_is_printed() {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        let (doc, head) = (DocID::new([1; 16]), Hash::of(b"head"));
        let text = "A \u{fb01}nite con- dition of well- known use";
        let said = [(vec![GlyphID(1)], text.to_owned())];
        service.reindex().unwrap();
        let mut tables = service.tables();
        tables.set(doc, head).unwrap();
        tables
            .index(doc, head, &said)
            .unwrap();
        drop(tables);
        let found = |words: &str| match service
            .search(words, None)
            .unwrap()
        {
            Response::Hits(hits) => hits
                .first()
                .map(|hit| (hit.snippet.clone(), hit.marks.clone())),
            other => panic!("{other:?}"),
        };
        let reads = "A finite condition of wellknown use".to_owned();
        assert_eq!(found("condition"), Some((reads, vec![(9, 18)])));
        assert!(found("finite con").is_some());
        let known = found("known").unwrap();
        assert_eq!(known.0, text, "as it is printed");
    }

    #[test]
    fn snippets_give_their_matches_as_character_ranges() {
        let (text, marks) = marked("an \u{2}outer\u{3}\nmésure \u{2}x\u{3}");
        assert_eq!(text, "an outer mésure x", "on one line");
        assert_eq!(marks, [(3, 8), (16, 17)]);
        assert_eq!(
            query("  outer \"measure "),
            Some("\"outer\"* \"measure\"*".into())
        );
        assert_eq!(query(" \" "), None);
    }
}
