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

use std::hash::Hash;
use std::ops::Range;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::wire::Hit;

use crate::library::search::Id;
use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::text::Line;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::HEADING;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

/// How many matches a document shows.
const SHOWN: usize = 2;
/// How many words before its first match a snippet too long to fit is
/// begun.
const LEAD: usize = 3;
/// What stands for text left out.
const ELLIPSIS: &str = "…";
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

/// A search of content: the query asked, what the server found, once it
/// has answered, and how many of its documents are scrolled past.
#[derive(Clone, Debug, Default)]
pub(crate) struct Content {
    pub(crate) hits: Option<Hits>,
    pub(crate) query: String,
    pub(crate) skip: usize,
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
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        list: Area,
        catalog: &[(DocID, Meta)],
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (x, y, right, bottom) = list.bounds().unwrap_or_default();
        let header = Id::Heading.into();
        let say = |scene: &mut Scene<I>, text: &str| {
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
        say(scene, &counted(matches, groups.len()));
        let title = |doc: &DocID| {
            catalog
                .iter()
                .find(|(of, _)| of == doc)
                .map_or("Untitled", |(_, meta)| meta.title.as_str())
        };
        groups
            .iter()
            .skip(self.skip)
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

    /// Scrolls the results by `rows` documents, of those `catalog` holds,
    /// no further than shows the last whole in `list`: whether they moved.
    pub(crate) fn scroll(
        &mut self,
        rows: i32,
        catalog: &[(DocID, Meta)],
        list: Area,
    ) -> bool {
        let Some(Ok(hits)) = &self.hits else {
            return false;
        };
        let heights: Vec<i32> = groups(hits, catalog)
            .iter()
            .map(|(_, found)| height(found.len()))
            .collect();
        let (_, top, _, bottom) = list.bounds().unwrap_or_default();
        let room = bottom - top - 61;
        let last = (0..heights.len())
            .find(|&n| heights[n..].iter().sum::<i32>() <= room)
            .unwrap_or(heights.len().saturating_sub(1));
        let before = self.skip;
        self.skip = before
            .saturating_add_signed(rows as isize)
            .min(last);
        self.skip != before
    }
}

/* Utilities for Content */

impl Content {
    /// Adds the document titled `title`, holding matches `found` of
    /// `hits`, from `top` down between `x` and `right`; where the next
    /// starts.
    fn group<I>(
        &self,
        scene: &mut Scene<I>,
        (top, x, right): (i32, i32, i32),
        (title, found): (&str, &[usize]),
        hits: &[Hit],
    ) -> i32
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let head = Id::Heading.into();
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
                matched(scene, Id::Hit(*n).into(), area, &hits[*n]);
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
        end + 38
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
fn groups(hits: &[Hit], catalog: &[(DocID, Meta)]) -> Vec<(DocID, Vec<usize>)> {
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

/// "N matches in M documents".
fn counted(matches: usize, docs: usize) -> String {
    let plural = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let matches = plural(matches, "match", "matches");
    let docs = plural(docs, "document", "documents");
    format!("{matches} in {docs}")
}

/// Adds match `hit` in `area`, as widget `id`: its page, if it is on one,
/// and its snippet, its matched words underlined.
fn matched<I>(scene: &mut Scene<I>, id: I, area: Area, hit: &Hit)
where
    I: Copy + Eq + Hash,
{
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

/// Sets `text` in `kind` and `color` from the left of `area`, its `marks`
/// (ranges of its characters) underlined: as much of it as fits, begun a
/// few words before the first mark, after an ellipsis, if that would not
/// otherwise show, and cut at the end with one; only the marks shown are
/// underlined.
pub(crate) fn underlined<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (text, marks): (&str, &[Range<usize>]),
    (kind, color): (Type, u8),
) where
    I: Copy + Eq + Hash,
{
    let (room, h) = area.size();
    let (text, marks) = window((text, marks), room, kind);
    widget::text(scene, id, area, &text, kind, color);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let chars: Vec<char> = text.chars().collect();
    let width = |range: Range<usize>| {
        let part: String = chars[range].iter().collect();
        widget::measure(&part, kind)
    };
    let line = Line::new(&text, kind.size, kind.weight);
    let height = line.ascent - line.descent;
    let baseline = y as f32 + (h as f32 - height) / 2.0 + line.ascent;
    marks
        .iter()
        .filter(|mark| mark.end <= chars.len())
        .for_each(|mark| {
            let left = x + width(0..mark.start);
            let wide = width(mark.clone());
            let rule = Area::sized(left, baseline as i32 + 4, wide, 2);
            scene.push(id, rule, Look::fill(TEXT_PRIMARY, 0.0));
        });
}

/// `text` and its `marks`, ranges of its characters, as shown in `room`
/// pixels of `kind`: whole if it fits; else begun [`LEAD`] words before
/// its first mark after an ellipsis, if the mark lies further in, and cut
/// at the end with an ellipsis as the painter cuts a label; with the marks
/// that end inside what shows, in its characters.
fn window(
    (text, marks): (&str, &[Range<usize>]),
    room: i32,
    kind: Type,
) -> (String, Vec<Range<usize>>) {
    if widget::measure(text, kind) <= room {
        return (text.to_owned(), marks.to_vec());
    }
    let chars: Vec<char> = text.chars().collect();
    let first = marks
        .first()
        .map_or(0, |mark| mark.start);
    let starts: Vec<usize> = (1..first.min(chars.len()))
        .filter(|&n| chars[n - 1].is_whitespace() && !chars[n].is_whitespace())
        .collect();
    let start = starts
        .iter()
        .rev()
        .nth(LEAD.saturating_sub(1))
        .copied()
        .unwrap_or(0);
    let lead = if start > 0 { ELLIPSIS } else { "" };
    let shift = |n: usize| n + lead.chars().count() - start;
    let begun: Vec<char> = lead
        .chars()
        .chain(chars[start..].iter().copied())
        .collect();
    let kept = |n: usize| {
        let kept: String = begun[..n].iter().collect();
        kept.trim_end().to_owned()
    };
    let cut = |n: usize| format!("{}{ELLIPSIS}", kept(n));
    let whole: String = begun.iter().collect();
    let (shown, visible) = match widget::measure(&whole, kind) <= room {
        true => (whole, begun.len()),
        false => {
            let lengths: Vec<usize> = (0..begun.len()).collect();
            let fits = lengths
                .partition_point(|&n| widget::measure(&cut(n), kind) <= room)
                .saturating_sub(1);
            (cut(fits), kept(fits).chars().count())
        },
    };
    let marks = marks
        .iter()
        .filter(|mark| mark.start >= start)
        .map(|mark| shift(mark.start)..shift(mark.end))
        .filter(|mark| mark.end <= visible)
        .collect();
    (shown, marks)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::version::Stamp;

    #[test]
    fn a_snippet_too_long_shows_its_match_and_underlines_only_what_shows() {
        let short = "the outer measure";
        let outer = [Range { start: 4, end: 9 }];
        let (shown, marks) = window((short, &outer), 1000, BODY);
        assert_eq!(
            (shown.as_str(), marks),
            (short, outer.to_vec()),
            "whole"
        );
        let long = "Cover the set with countably many intervals and add up \
                    their lengths, and the outer measure is the least total";
        let at = long.find("outer").unwrap();
        let mark = at..at + 5;
        let (shown, marks) = window((long, &[mark]), 600, BODY);
        assert!(shown.starts_with('…'), "{shown}");
        assert!(widget::measure(&shown, BODY) <= 600, "{shown}");
        let words: String = shown
            .chars()
            .skip(marks[0].start)
            .take(5)
            .collect();
        assert_eq!(words, "outer", "the mark moved with the text");
        let late = long.len() - 5..long.len();
        let (_, marks) = window((long, &[0..5, late]), 600, BODY);
        let first = [Range { start: 0, end: 5 }];
        assert_eq!(marks, first, "a mark past the cut not underlined");
    }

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
        let catalog: Vec<(DocID, Meta)> = docs
            .map(|doc| {
                let meta = Meta::new(format!("Document {doc}"), Stamp(0));
                (DocID::new([doc; 16]), meta)
            })
            .collect();
        let mut content = Content {
            hits: Some(Ok(hits)),
            query: "outer".into(),
            skip: 0,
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
        assert!(content.scroll(100, &catalog, list), "scrolled");
        assert!(
            drawn(&content)
                .find(Id::Hit(33))
                .is_some(),
            "the last"
        );
        assert!(!content.scroll(1, &catalog, list), "no further");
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
        let held = |doc: u8| {
            (
                DocID::new([doc; 16]),
                Meta::new("Held".into(), Stamp(0)),
            )
        };
        let catalog = [held(1), held(2)];
        let groups = groups(&hits, &catalog);
        let docs: Vec<DocID> = groups
            .iter()
            .map(|(doc, _)| *doc)
            .collect();
        assert_eq!(docs, [DocID::new([2; 16]), DocID::new([1; 16])]);
        assert_eq!(groups[0].1, [0, 2]);
        assert_eq!(counted(3, 2), "3 matches in 2 documents");
        assert_eq!(counted(1, 1), "1 match in 1 document");
    }
}
