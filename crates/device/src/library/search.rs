//! # Search Module
//!
//! The search screen, library screen 0: a query box over facet chips that
//! start tokens, and the content box, greyed, since searching content needs
//! the server. While the query is empty it lists the recent searches;
//! otherwise the documents that match, live as the query is typed, their
//! matching words underlined. The keyboard is up while typing. Its Search
//! key, a tap on a result, or a tap on a recent search keeps the query as
//! the most recent one.

use std::hash::Hash;
use std::ops::Range;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;

use crate::library::about;
use crate::library::query::Field;
use crate::library::query::Hit;
use crate::library::query::Query;
use crate::library::query::Token;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Look;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::text::Line;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::HEADING;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::SMALL_STRONG;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_DISABLED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

/// The size of a result's preview.
pub(crate) const MINI: (i32, i32) = (72, 96);

const RECENT: usize = 5;
const FLOOR: i32 = 140;
const BELOW: i32 = 61;
/// The height of a result's row.
pub(crate) const RESULT: i32 = 144;

const FACETS: i32 = TOP + QUERY + GAP + 2;
const QUERY: i32 = 112;
const HEADER: i32 = 123;
const RECALL: i32 = 91;
const CHIP: i32 = 54;
const SIDE: i32 = 58;
const TOP: i32 = 58;
const GAP: i32 = 16;

/* ENUMERATIONS */

/// The widgets of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The facet chip that starts a token of this field.
    Facet(Field),
    /// The document found in this row.
    Result(DocID),
    /// The recent search in this row, from the most recent.
    Recent(usize),
    Key(Key),
    /// The box holding the query; a tap starts typing.
    Query,
    /// The button that empties the query.
    Clear,
    /// The box that would search content too.
    Content,
    /// The heading over the list, which answers no taps.
    Heading,
}

/* API STRUCTURES */

/// The search screen's state.
#[derive(Clone, Debug, Default)]
pub(crate) struct Search {
    recent: Vec<Query>,
    query: Query,
    typing: Typing,
    skip: usize,
}

/* IMPLEMENTATIONS */

impl Search {
    /// Starts typing, as on coming to the screen.
    pub(crate) fn focus(&mut self) {
        self.typing.focus();
    }

    /// Puts the keyboard away, as on leaving the screen.
    pub(crate) fn rest(&mut self) {
        self.typing.rest();
    }

    /// Whether the keyboard is up.
    pub(crate) fn typing(&self) -> bool {
        self.typing.up()
    }

    /// Applies a tap on `id`. Returns the document to open, if any.
    pub(crate) fn tap(&mut self, id: Id) -> Option<DocID> {
        let still = matches!(
            id,
            Id::Result(_) | Id::Query | Id::Content | Id::Heading
        );
        if !still {
            self.skip = 0;
        }
        match id {
            Id::Key(key) => self.press(key),
            Id::Facet(field) => {
                self.query.start(field);
                self.typing.focus();
            },
            Id::Recent(n) => {
                self.query = self.recent.get(n)?.clone();
                self.keep();
                self.typing.rest();
            },
            Id::Result(doc) => {
                self.keep();
                return Some(doc);
            },
            Id::Clear => {
                self.query = Query::default();
                self.typing.focus();
            },
            Id::Query => self.typing.focus(),
            Id::Content | Id::Heading => {},
        }
        None
    }

    /// Scrolls the results by `rows`, down if positive, as far as the last
    /// document of `catalog` the query finds on a `size` screen. Returns
    /// whether they moved.
    pub(crate) fn scroll(
        &mut self,
        rows: i32,
        catalog: &[(DocID, Meta)],
        size: (i32, i32),
    ) -> bool {
        let (count, list) = (self.found(catalog).len(), self.list(size));
        let before = self.first(count, list);
        self.skip = before.saturating_add_signed(rows as isize);
        self.skip = self.first(count, list);
        self.skip != before
    }

    /// The documents of `catalog` the query finds, closest first and
    /// otherwise in catalog order, with how each matched.
    pub(crate) fn found<'a>(
        &self,
        catalog: &'a [(DocID, Meta)],
    ) -> Vec<(DocID, &'a Meta, Hit)> {
        if self.query.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(DocID, &Meta, Hit)> = catalog
            .iter()
            .filter_map(|(doc, meta)| {
                let hit = self.query.matches(meta)?;
                Some((*doc, meta, hit))
            })
            .collect();
        found.sort_by_key(|(_, _, hit)| hit.cost);
        found
    }

    /// Adds the screen for the documents of `catalog` on a `size` screen,
    /// each result with its preview from `minis`.
    pub(crate) fn view<I, M>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        catalog: &[(DocID, Meta)],
        minis: M,
    ) where
        I: Copy + Eq + Hash + From<Id>,
        M: Fn(DocID) -> Option<Picture>,
    {
        let width = size.0 - 2 * SIDE - 4;
        self.query_box(scene, Area::sized(SIDE, TOP, width, QUERY));
        facets_row(scene, (SIDE, FACETS), width);
        let list = self.list(size);
        match self.query.is_empty() {
            true => self.recents(scene, list),
            false => self.results(scene, list, catalog, minis),
        }
        let wrap = |key| Id::Key(key).into();
        self.typing
            .view(scene, size, "Search", wrap);
    }
}

/* Utilities for Search */

impl Search {
    /// Where the list goes on a `size` screen: under the facets, above
    /// the keyboard or the indicator.
    fn list(&self, size: (i32, i32)) -> Area {
        let bottom = self
            .typing
            .bottom(size, size.1 - FLOOR);
        let right = size.0 - SIDE - 4;
        Area::new(SIDE, FACETS + HEADER, right, bottom)
    }

    /// The first of `count` results shown in `list`, as far as the last
    /// screenful.
    fn first(&self, count: usize, list: Area) -> usize {
        let (_, height) = list.size();
        let fit = ((height - BELOW) / RESULT).max(0) as usize;
        self.skip
            .min(count.saturating_sub(fit))
    }

    fn press(&mut self, key: Key) {
        if key == Key::Back {
            self.query.back();
            return;
        }
        match self
            .typing
            .press(key, self.query.line())
        {
            Typed::Done => {
                self.query.close();
                self.keep();
            },
            Typed::Changed => self.query.settle(),
            Typed::Nothing => {},
        }
    }

    /// Keeps the query as the most recent search.
    fn keep(&mut self) {
        if self.query.is_empty() {
            return;
        }
        let mut kept = self.query.clone();
        kept.close();
        self.recent.retain(|q| *q != kept);
        self.recent.insert(0, kept);
        self.recent.truncate(RECENT);
    }

    fn query_box<I>(&self, scene: &mut Scene<I>, area: Area)
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = Id::Query.into();
        let (x, y, _, _) = area.bounds().unwrap_or_default();
        let (w, h) = area.size();
        scene.push(id, area, Look::fill(PAPER, RADIUS_L));
        scene.push(
            id,
            area,
            Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L),
        );
        scene.target(id, area);
        let middle = y + h / 2;
        let icon = Area::sized(x + 28, middle - 19, 38, 38);
        scene.push(
            id,
            icon,
            Look::Icon {
                icon: Icon::Search,
                color: ICON_DEFAULT,
            },
        );
        let mut at = x + 28 + 38 + GAP;
        self.query
            .tokens
            .iter()
            .for_each(|token| {
                at += chip(scene, id, (at, middle - CHIP / 2), token) + GAP;
            });
        let empty = self.query.is_empty();
        let hint = if empty { "Search" } else { "" };
        let line = Area::sized(at, middle - 21, x + w - 80 - at, 42);
        let words = (self.query.text.as_str(), hint);
        widget::line(scene, id, line, words, HEADING, self.typing.up());
        if !empty {
            let clear = Area::sized(x + w - 20 - 40, middle - 20, 40, 40);
            let clear_id = Id::Clear.into();
            scene.push(
                clear_id,
                clear,
                Look::Icon {
                    icon: Icon::Close,
                    color: ICON_DEFAULT,
                },
            );
            scene.target(clear_id, clear.grow(12));
        }
    }

    /// The recent searches, under their heading, in `list`.
    fn recents<I>(&self, scene: &mut Scene<I>, list: Area)
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (x, y, _, bottom) = list.bounds().unwrap_or_default();
        let id = Id::Heading.into();
        let heading = Area::sized(x, y, 400, 42);
        widget::text(
            scene,
            id,
            heading,
            "Recent",
            HEADING,
            TEXT_PRIMARY,
        );
        let first = y + BELOW;
        self.recent
            .iter()
            .enumerate()
            .take_while(|(n, _)| first + (*n as i32 + 1) * RECALL <= bottom)
            .for_each(|(n, query)| {
                let id = Id::Recent(n).into();
                let top = first + n as i32 * RECALL;
                let middle = top + RECALL / 2;
                let icon = Area::sized(x, middle - 17, 34, 34);
                scene.push(
                    id,
                    icon,
                    Look::Icon {
                        icon: Icon::Recent,
                        color: ICON_DEFAULT,
                    },
                );
                let mut left = x + 34 + GAP;
                query
                    .tokens
                    .iter()
                    .for_each(|token| {
                        left +=
                            chip(scene, id, (left, middle - CHIP / 2), token)
                                + GAP;
                    });
                let text = Area::sized(left, middle - 18, 900, 36);
                widget::text(scene, id, text, &query.text, BODY, TEXT_PRIMARY);
                scene.target(id, Area::sized(x, top, 1000, RECALL));
            });
    }

    /// The documents of `catalog` found, under a heading counting them, in
    /// `list`.
    fn results<I, M>(
        &self,
        scene: &mut Scene<I>,
        list: Area,
        catalog: &[(DocID, Meta)],
        minis: M,
    ) where
        I: Copy + Eq + Hash + From<Id>,
        M: Fn(DocID) -> Option<Picture>,
    {
        let (x, y, right, bottom) = list.bounds().unwrap_or_default();
        let width = right - x;
        let found = self.found(catalog);
        let count = match found.len() {
            1 => "1 result".to_owned(),
            n => format!("{n} results"),
        };
        let header = Id::Heading.into();
        widget::text(
            scene,
            header,
            Area::sized(x, y, 600, 42),
            &count,
            HEADING,
            TEXT_PRIMARY,
        );
        let icons = [
            (Icon::Section, x + width - 94, 34),
            (Icon::Parameters, x + width - 32, 32),
        ];
        icons
            .into_iter()
            .for_each(|(icon, left, side)| {
                let area = Area::sized(left, y + 4, side, side);
                scene.push(
                    header,
                    area,
                    Look::Icon {
                        color: ICON_DEFAULT,
                        icon,
                    },
                );
            });
        let first = y + BELOW;
        found
            .iter()
            .skip(self.first(found.len(), list))
            .enumerate()
            .take_while(|(n, _)| first + (*n as i32 + 1) * RESULT <= bottom)
            .for_each(|(n, (doc, meta, hit))| {
                let area =
                    Area::sized(x, first + n as i32 * RESULT, width, RESULT);
                let id = Id::Result(*doc).into();
                row(scene, id, area, meta, &hit.marks, minis(*doc));
            });
    }
}

/// The chips that start tokens, then the content box, from `at`.
fn facets_row<I>(scene: &mut Scene<I>, at: (i32, i32), width: i32)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    let mut left = x;
    Field::ALL
        .into_iter()
        .for_each(|field| {
            let id = Id::Facet(field).into();
            let wide = widget::measure(field.label(), SMALL) + 40 + 4;
            let area = Area::sized(left, y, wide, CHIP);
            widget::boxed(scene, id, area, LINE_DEFAULT);
            let words = Area::sized(left + 22, y, wide - 44, CHIP);
            widget::text(
                scene,
                id,
                words,
                field.label(),
                SMALL,
                TEXT_PRIMARY,
            );
            scene.target(id, area);
            left += wide + 12;
        });
    let id = Id::Content.into();
    let words = "Include content";
    let wide = widget::measure(words, BODY);
    let right = x + width;
    let box_area = Area::sized(right - wide - GAP - 40, y + 7, 40, 40);
    scene.push(
        id,
        box_area,
        Look::ring(LINE_DEFAULT, STROKE_CHOSEN, RADIUS_S),
    );
    let text = Area::sized(right - wide, y + 9, wide, 36);
    widget::text(scene, id, text, words, BODY, TEXT_DISABLED);
}

/// A token's chip at `at`, its field then its value. Returns its width.
fn chip<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), token: &Token) -> i32
where
    I: Copy + Eq + Hash,
{
    let field = token.field.label();
    let (a, b) = (
        widget::measure(field, SMALL),
        widget::measure(&token.value, SMALL_STRONG),
    );
    let wide = 16 + a + 8 + b + 16 + 4;
    let area = Area::sized(at.0, at.1, wide, CHIP);
    widget::boxed(scene, id, area, LINE_DEFAULT);
    let words = Area::sized(at.0 + 18, at.1 + 9, a, 36);
    widget::text(scene, id, words, field, SMALL, TEXT_SECONDARY);
    let value = Area::sized(at.0 + 18 + a + 8, at.1 + 9, b + 2, 36);
    widget::text(
        scene,
        id,
        value,
        &token.value,
        SMALL_STRONG,
        TEXT_PRIMARY,
    );
    wide
}

/// A document's row from `at`: its preview's frame, its title with the
/// `marks` underlined, and its summary.
fn row<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    meta: &Meta,
    marks: &[Range<usize>],
    mini: Option<Picture>,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (width, _) = area.size();
    let frame = Area::sized(x, y + 20, MINI.0, MINI.1);
    let face = match mini {
        Some(mini) => Look::Image(mini),
        None => Look::fill(PAPER, RADIUS_S),
    };
    let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_S);
    scene.push(id, frame, face);
    scene.push(id, frame, ring);
    let summary = about::summary(meta);
    let side = widget::measure(&summary, SMALL);
    let title_x = x + MINI.0 + 32;
    let title_w = width - MINI.0 - 32 - side - 32;
    let middle = y + 20 + MINI.1 / 2;
    let title = Area::sized(title_x, middle - 18, title_w, 36);
    widget::text(
        scene,
        id,
        title,
        &meta.title,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    underline(scene, id, title, &meta.title, marks);
    let facts = Area::sized(x + width - side, middle - 16, side, 32);
    widget::text(scene, id, facts, &summary, SMALL, TEXT_SECONDARY);
    scene.target(id, Area::sized(x, y, width, RESULT - 8));
}

/// Rules under the `marks` of `text`, drawn in `area` as a strong body
/// label from its start.
fn underline<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    marks: &[Range<usize>],
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (_, h) = area.size();
    let line = Line::new(text, BODY_STRONG.size, BODY_STRONG.weight);
    let height = line.ascent - line.descent;
    let baseline = y as f32 + (h as f32 - height) / 2.0 + line.ascent;
    let chars: Vec<char> = text.chars().collect();
    let width = |range: Range<usize>| {
        let part: String = chars[range].iter().collect();
        widget::measure(&part, BODY_STRONG)
    };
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

    use stepanova_core::meta::Root;

    use stepanova_core::codec::Ext;
    use stepanova_core::version::Stamp;

    use crate::ui::geom::Point;

    fn catalog() -> Vec<(DocID, Meta)> {
        let meta = |title: &str, pages| Meta {
            title: title.into(),
            ext: Ext::default(),
            synced: None,
            root: match pages {
                Some(_) => Root::Pdf,
                None => Root::Canvas,
            },
            links: Vec::new(),
            mints: Vec::new(),
            created: Stamp(0),
            opened: Stamp(0),
            hidden: false,
            locked: false,
            last: None,
            pages,
        };
        vec![
            (
                DocID::new([1; 16]),
                meta("Probability and Measure", Some(608)),
            ),
            (DocID::new([2; 16]), meta("Reading notes", None)),
        ]
    }

    fn typed(search: &mut Search, text: &str) {
        text.chars().for_each(|c| {
            let key = match c {
                ' ' => Key::Space,
                c => Key::Char(c),
            };
            search.tap(Id::Key(key));
        });
    }

    #[test]
    fn typing_finds_documents_live_and_search_keeps_the_query() {
        let catalog = catalog();
        let mut search = Search::default();
        search.focus();
        typed(&mut search, "measure");
        let found = search.found(&catalog);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2.marks, vec![16..23]);
        search.tap(Id::Key(Key::Action));
        assert!(!search.typing());
        search.tap(Id::Clear);
        assert!(search.found(&catalog).is_empty());
        assert_eq!(search.recent.len(), 1);
        search.tap(Id::Recent(0));
        assert_eq!(
            search.found(&catalog).len(),
            1,
            "a recent search runs again"
        );
    }

    #[test]
    fn a_facet_starts_a_token_that_typing_fills() {
        let catalog = catalog();
        let mut search = Search::default();
        search.tap(Id::Facet(Field::Type));
        typed(&mut search, "note");
        assert_eq!(search.found(&catalog).len(), 1);
        search.tap(Id::Key(Key::Back));
        search.tap(Id::Key(Key::Back));
        search.tap(Id::Key(Key::Back));
        search.tap(Id::Key(Key::Back));
        search.tap(Id::Key(Key::Back));
        assert!(
            search.query.is_empty(),
            "backing over the value drops the token"
        );
    }

    #[test]
    fn results_scroll_as_far_as_the_last_screenful() {
        let catalog: Vec<(DocID, Meta)> = (0..30u8)
            .map(|n| {
                let (_, meta) = catalog().remove(0);
                let title = format!("Measure {n}");
                (DocID::new([n; 16]), Meta { title, ..meta })
            })
            .collect();
        let size = (1620, 2160);
        let mut search = Search::default();
        typed(&mut search, "measure");
        assert!(
            !search.scroll(-1, &catalog, size),
            "already at the top"
        );
        assert!(search.scroll(100, &catalog, size));
        assert!(!search.scroll(1, &catalog, size), "no further");
        let mut scene: Scene<Id> = Scene::new();
        search.view(&mut scene, size, &catalog, |_| None);
        let last = Id::Result(DocID::new([29; 16]));
        let shown = (0..2160)
            .step_by(8)
            .any(|y| scene.hit(Point::new(400, y)) == Some(last));
        assert!(shown, "the last result is on screen");
        search.tap(Id::Key(Key::Back));
        assert!(
            search.scroll(1, &catalog, size),
            "typing starts at the top"
        );
    }

    #[test]
    fn the_caret_stays_inside_the_query_box() {
        let catalog = catalog();
        let mut search = Search::default();
        search.focus();
        let long = "probability and measure theory for the working \
                    mathematician second edition revised";
        typed(&mut search, long);
        let mut scene: Scene<Id> = Scene::new();
        search.view(&mut scene, (1620, 2160), &catalog, |_| None);
        let right = SIDE + (1620 - 2 * SIDE - 4) - 1;
        let caret = scene
            .nodes()
            .iter()
            .filter(|n| n.id == Id::Query)
            .filter(|n| n.area.size().0 == 3)
            .map(|n| n.area.bounds().unwrap().0)
            .next()
            .unwrap();
        assert!(
            caret < right - 60,
            "caret at x {caret}, box ends at {right}"
        );
    }

    #[test]
    fn rows_answer_taps_with_their_documents() {
        let catalog = catalog();
        let mut search = Search::default();
        typed(&mut search, "measure");
        let mut scene: Scene<Id> = Scene::new();
        search.view(&mut scene, (1620, 2160), &catalog, |_| None);
        let row = TOP + QUERY + GAP + 2 + HEADER + 61 + 40;
        let doc = DocID::new([1; 16]);
        assert_eq!(
            scene.hit(Point::new(400, row)),
            Some(Id::Result(doc))
        );
        assert_eq!(
            scene.hit(Point::new(400, TOP + 40)),
            Some(Id::Query)
        );
    }
}
