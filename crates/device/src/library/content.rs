//! # Content Module
//!
//! What a search of content finds, as the server answers it (the design's
//! "Search: content results"): its matches grouped by document, in the
//! order the server ranked them, under a line saying how many matches in
//! how many documents. Each document shows its title and how many matches
//! it holds, then at most two of them, each a snippet of the text, its
//! page first if it is on one, its matched words underlined; a line says
//! how many more it holds. A tap on a match opens the document there. A
//! document the device does not hold is left out. The results scroll by
//! documents, and one is shown only whole.

use std::ops::Range;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::wire::HITS;
use stepanova_core::wire::Hit;
use stepanova_ui::geom::Area;
use stepanova_ui::list;
use stepanova_ui::list::Scroll;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::snippet::underlined;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::library::query::Query;
use crate::library::search::Id;

/* CONSTANTS */

/// How many matches a document shows.
const SHOWN: usize = 2;
/// The height of a document's heading.
const HEAD: i32 = 92;
/// The height of a match's row.
const ROW: i32 = 64;
/// The height of the line saying how many more a document holds.
const MORE: i32 = 52;
/// How far a match's snippet is set in.
const SNIPPET: i32 = 208;
/// How far a match's page is set in.
const PAGE: i32 = 104;

/* TYPE ALIASES */

/// What a search of content found, best first, or why it found nothing.
pub(crate) type Hits = Result<Vec<Hit>, String>;

/* API STRUCTURES */

/// What the server is asked to find: words, in the documents named, or in
/// any if none are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sought {
    pub(crate) docs: Option<Vec<DocID>>,
    pub(crate) words: String,
}

/// A search of content: the query it is for, what was asked of the server,
/// what that found, once it has answered, and how many of its documents are
/// scrolled past.
#[derive(Clone, Debug, Default)]
pub(crate) struct Content {
    pub(crate) sought: Sought,
    pub(crate) hits: Option<Hits>,
    pub(crate) scroll: Scroll,
    pub(crate) query: Query,
}

/* IMPLEMENTATIONS */

impl Content {
    /// The match numbered `n`, if there is one.
    pub(crate) fn hit(&self, n: usize) -> Option<&Hit> {
        self.hits
            .as_ref()?
            .as_ref()
            .ok()?
            .get(n)
    }

    /// Adds the results in `list`, each document titled as `catalog` has
    /// it, each match a widget of its own.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        list: Area,
        catalog: &[(DocID, &Meta)],
    ) {
        let (x, y, right, bottom) = list.bounds().unwrap_or_default();
        let header = Id::Heading;
        let say = |scene: &mut Scene<Id>, text: &str| {
            let area = Area::sized(x, y, right - x, 42);
            widget::text(scene, header, area, text, HEADING, TEXT_PRIMARY);
        };
        let hits = match &self.hits {
            None => return say(scene, "Searching…"),
            Some(Err(why)) => return say(scene, why),
            Some(Ok(hits)) => hits,
        };
        let groups = groups(hits, catalog);
        let matches = groups
            .iter()
            .map(|(_, found)| found.len())
            .sum();
        let more = hits.len() >= HITS;
        say(scene, &counted((matches, more), groups.len()));
        let title = |doc: &DocID| {
            catalog
                .iter()
                .find(|(of, _)| of == doc)
                .map_or("Untitled", |(_, meta)| meta.title.as_str())
        };
        groups
            .iter()
            .skip(
                self.scroll
                    .first(last(&groups, list)),
            )
            .scan(y + 61, |top, (doc, found)| {
                let at = *top;
                *top += height(found.len());
                (*top <= bottom).then_some((at, doc, found))
            })
            .for_each(|(top, doc, found)| {
                let group = (title(doc), found.as_slice());
                self.group(scene, (top, x, right), group, hits);
            });
    }

    /// Scrolls the results by a drag of so many pixels down over documents
    /// as tall as `drag` says, of those `catalog` holds, no further than
    /// shows the last whole in `list`: whether they moved.
    pub(crate) fn drag(
        &mut self,
        drag: (i32, i32),
        catalog: &[(DocID, &Meta)],
        list: Area,
    ) -> bool {
        let Some(Ok(hits)) = &self.hits else {
            return false;
        };
        let last = last(&groups(hits, catalog), list);
        self.scroll.drag(drag, last)
    }
}

/* Utilities for Content */

impl Content {
    /// Adds the document titled `title`, holding matches `found` of
    /// `hits`, from `top` down between `x` and `right`.
    fn group(
        &self,
        scene: &mut Scene<Id>,
        (top, x, right): (i32, i32, i32),
        (title, found): (&str, &[usize]),
        hits: &[Hit],
    ) {
        let head = Id::Heading;
        let at = Area::sized(x + PAGE, top + 28, right - x - 400, 36);
        widget::text(scene, head, at, title, BODY_STRONG, TEXT_PRIMARY);
        let count = match found.len() {
            1 => "1 match".to_owned(),
            n => format!("{n} matches"),
        };
        let look = Look::label(&count, BODY, TEXT_SECONDARY, Align::End);
        scene.push(
            head,
            Area::sized(right - 300, top + 28, 300, 36),
            look,
        );
        let rows = top + HEAD;
        found
            .iter()
            .take(SHOWN)
            .zip(0..)
            .for_each(|(n, row)| {
                let area = Area::sized(x, rows + row * ROW, right - x, ROW);
                matched(scene, Id::Hit(*n), area, &hits[*n]);
            });
        let shown = found.len().min(SHOWN) as i32;
        let more = found.len().saturating_sub(SHOWN);
        let mut end = rows + shown * ROW;
        if more > 0 {
            let line = format!("{more} more");
            let area = Area::sized(x + SNIPPET, end, 400, 36);
            widget::text(scene, head, area, &line, BODY, TEXT_SECONDARY);
            end += MORE;
        }
        let rule = Area::sized(x, end + 12, right - x, 2);
        scene.push(head, rule, Look::fill(LINE_DEFAULT, 0.0));
    }
}

/// How tall a document's results are, holding `found` matches: its
/// heading, the matches shown, the line saying how many more, and its rule.
fn height(found: usize) -> i32 {
    let shown = found.min(SHOWN) as i32;
    let more = if found > SHOWN { MORE } else { 0 };
    HEAD + shown * ROW + more + 38
}

/// The documents `hits` are in, of those `catalog` holds, in the order of
/// their best match, each with the numbers of its matches.
fn groups(
    hits: &[Hit],
    catalog: &[(DocID, &Meta)],
) -> Vec<(DocID, Vec<usize>)> {
    let held = |doc: &DocID| {
        catalog
            .iter()
            .any(|(of, _)| of == doc)
    };
    hits.iter()
        .enumerate()
        .filter(|(_, hit)| held(&hit.path.doc))
        .fold(
            Vec::new(),
            |mut groups: Vec<(DocID, Vec<usize>)>, (n, hit)| {
                let doc = hit.path.doc;
                match groups
                    .iter_mut()
                    .find(|(of, _)| *of == doc)
                {
                    Some((_, found)) => found.push(n),
                    None => groups.push((doc, vec![n])),
                }
                groups
            },
        )
}

/// The first of the last screenful of `groups` in `list`.
fn last(groups: &[(DocID, Vec<usize>)], list: Area) -> usize {
    let heights: Vec<i32> = groups
        .iter()
        .map(|(_, found)| height(found.len()))
        .collect();
    let (_, top, _, bottom) = list.bounds().unwrap_or_default();
    list::last(&heights, bottom - top - 61)
}

/// "N matches in M documents", or "N+" if there may be `more`.
fn counted((matches, more): (usize, bool), docs: usize) -> String {
    let plural = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let matches = match more {
        true => format!("{matches}+ matches"),
        false => plural(matches, "match", "matches"),
    };
    let docs = plural(docs, "document", "documents");
    format!("{matches} in {docs}")
}

/// Adds match `hit` in `area`, as widget `id`: its page, if it is on one,
/// and its snippet, its matched words underlined.
fn matched(scene: &mut Scene<Id>, id: Id, area: Area, hit: &Hit) {
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let page = hit
        .path
        .chain
        .first()
        .and_then(|glyph| glyph.number());
    if let Some(page) = page {
        let at = Area::sized(x + PAGE, y + 14, SNIPPET - PAGE, 36);
        let label = format!("p. {}", page + 1);
        widget::text(scene, id, at, &label, BODY, TEXT_SECONDARY);
    }
    let text = Area::sized(x + SNIPPET, y + 14, right - x - SNIPPET, 36);
    let marks: Vec<Range<usize>> = hit
        .marks
        .iter()
        .map(|(from, to)| *from as usize..*to as usize)
        .collect();
    let set = (BODY, TEXT_PRIMARY);
    underlined(scene, id, text, (&hit.snippet, &marks), set);
    scene.target(id, area);
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::version::Stamp;

    #[test]
    fn results_scroll_by_documents_and_show_each_whole() {
        let hit = |doc: u8| Hit {
            snippet: "outer".into(),
            marks: Vec::new(),
            path: Path {
                chain: vec![GlyphID(1)],
                sel: Selector::Whole,
                doc: DocID::new([doc; 16]),
            },
        };
        let docs = 1..=12u8;
        let hits: Vec<Hit> = docs
            .clone()
            .flat_map(|doc| [hit(doc), hit(doc), hit(doc)])
            .collect();
        let meta = Meta::new("Document".into(), Stamp(0));
        let catalog: Vec<(DocID, &Meta)> = docs
            .map(|doc| (DocID::new([doc; 16]), &meta))
            .collect();
        let mut content = Content {
            hits: Some(Ok(hits)),
            ..Content::default()
        };
        let list = Area::sized(24, 372, 1572, 1648);
        let drawn = |content: &Content| {
            let mut scene: Scene<Id> = Scene::new();
            content.view(&mut scene, list, &catalog);
            scene
        };
        let first = drawn(&content);
        let low = first
            .nodes()
            .iter()
            .filter_map(|node| node.area.bounds())
            .all(|(_, _, _, bottom)| bottom <= 2020);
        assert!(low, "nothing below the list");
        assert!(
            first.find(Id::Hit(33)).is_none(),
            "the last not yet"
        );
        assert!(
            content.drag((-100, 1), &catalog, list),
            "scrolled"
        );
        assert!(
            drawn(&content)
                .find(Id::Hit(33))
                .is_some(),
            "the last"
        );
        assert!(
            !content.drag((-1, 1), &catalog, list),
            "no further"
        );
    }

    #[test]
    fn matches_are_grouped_by_document_in_the_order_ranked() {
        let hit = |doc: u8| Hit {
            snippet: "outer".into(),
            marks: Vec::new(),
            path: Path {
                chain: vec![GlyphID(1)],
                sel: Selector::Whole,
                doc: DocID::new([doc; 16]),
            },
        };
        let hits = [hit(2), hit(1), hit(2), hit(3)];
        let meta = Meta::new("Held".into(), Stamp(0));
        let catalog = [1, 2].map(|doc| (DocID::new([doc; 16]), &meta));
        let groups = groups(&hits, &catalog);
        let docs: Vec<DocID> = groups
            .iter()
            .map(|(doc, _)| *doc)
            .collect();
        assert_eq!(docs, [DocID::new([2; 16]), DocID::new([1; 16])]);
        assert_eq!(groups[0].1, [0, 2]);
        assert_eq!(counted((3, false), 2), "3 matches in 2 documents");
        assert_eq!(
            counted((50, true), 2),
            "50+ matches in 2 documents"
        );
        assert_eq!(counted((1, false), 1), "1 match in 1 document");
    }
}
