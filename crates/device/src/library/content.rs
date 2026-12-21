//! # Content Module
//!
//! What a search of content finds, as the server answers it (the design's
//! "Search: content results"): its matches grouped by document, in the
//! order the server ranked them, under a line saying how many matches in
//! how many documents. Each document shows its title and how many matches
//! it holds, then at most two of them, each a snippet of the text, its
//! page first if it is on one, its matched words underlined; a line says
//! how many more it holds. A tap on a match opens the document there.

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

/// A search of content: the query asked, and what the server found, once
/// it has answered.
#[derive(Clone, Debug, Default)]
pub(crate) struct Content {
    pub(crate) hits: Option<Hits>,
    pub(crate) query: String,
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
        let groups = groups(hits);
        say(scene, &counted(hits.len(), groups.len()));
        let title = |doc: &DocID| {
            catalog
                .iter()
                .find(|(of, _)| of == doc)
                .map_or("Untitled", |(_, meta)| meta.title.as_str())
        };
        groups
            .iter()
            .fold(y + 61, |top, (doc, found)| {
                if top + HEAD > bottom {
                    return top;
                }
                let group = (title(doc), found.as_slice());
                self.group(scene, (top, x, right), group, hits)
            });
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

/// The documents `hits` are in, in the order of their best match, each
/// with the numbers of its matches.
fn groups(hits: &[Hit]) -> Vec<(DocID, Vec<usize>)> {
    hits.iter().enumerate().fold(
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
    widget::text(scene, id, text, &hit.snippet, BODY, TEXT_PRIMARY);
    let marks: Vec<Range<usize>> = hit
        .marks
        .iter()
        .map(|(from, to)| *from as usize..*to as usize)
        .collect();
    underline(scene, id, text, (&hit.snippet, &marks), BODY);
    scene.target(id, area);
}

/// Underlines the `marks`, ranges of the characters of `text`, set in
/// `kind` from the left of `area`.
pub(crate) fn underline<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (text, marks): (&str, &[Range<usize>]),
    kind: Type,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (_, h) = area.size();
    let chars: Vec<char> = text.chars().collect();
    let width = |range: Range<usize>| {
        let part: String = chars[range].iter().collect();
        widget::measure(&part, kind)
    };
    let line = Line::new(text, kind.size, kind.weight);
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

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;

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
        let hits = [hit(2), hit(1), hit(2)];
        let groups = groups(&hits);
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
