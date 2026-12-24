//! # Search Module
//!
//! The search screen, library screen 0: a query box over facet chips that
//! start tokens, and the box choosing whether to search content too, which
//! needs the server, and so is greyed while it is out of reach. While the
//! query is empty it lists the recent searches; otherwise the documents
//! whose titles match, live as the query is typed, their matching words
//! underlined. With content chosen, the Search key asks the server for the
//! text of every document that matches, and its matches show in their
//! place (see the content module). The keyboard is up while typing. Its
//! Search key, a tap on a result, or a tap on a recent search keeps the
//! query as the most recent one.

use std::hash::Hash;
use std::ops::Range;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::path::Path;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::list::Scroll;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::SMALL_STRONG;
use stepanova_ui::token::STROKE_CHOSEN;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_DISABLED;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::library::about;
use crate::library::content::Content;
use crate::library::content::Hits;
use crate::library::content::underlined;
use crate::library::query::Field;
use crate::library::query::Hit;
use crate::library::query::Query;
use crate::library::query::Token;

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

/// What a tap on the screen chooses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// The document to open.
    Doc(DocID),
    /// Where to open a document: a match of a search of content.
    Place(Path),
    /// The query to search the content of every document for.
    Content(String),
}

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
    /// The box choosing whether to search content too.
    Content,
    /// The match of a search of content numbered so, best first.
    Hit(usize),
    /// The heading over the list, which answers no taps.
    Heading,
}

/* API STRUCTURES */

/// The search screen's state.
#[derive(Clone, Debug, Default)]
pub(crate) struct Search {
    content: Option<Content>,
    recent: Vec<Query>,
    query: Query,
    typing: Typing,
    scroll: Scroll,
    online: bool,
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

    /// Takes the server as in reach, or not: content is searched only
    /// while it is.
    pub(crate) fn link(&mut self, online: bool) {
        self.online = online;
    }

    /// Takes what a search of content for `query` found, if it is the one
    /// asked last.
    pub(crate) fn found(&mut self, query: &str, hits: Hits) -> bool {
        let Some(content) = self
            .content
            .as_mut()
            .filter(|content| content.query == query)
        else {
            return false;
        };
        content.scroll = Scroll::default();
        content.hits = Some(hits);
        true
    }

    /// Applies a tap on `id`: what it chooses, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Chosen> {
        let still = matches!(
            id,
            Id::Result(_) | Id::Query | Id::Content | Id::Heading | Id::Hit(_)
        );
        if !still {
            self.scroll = Scroll::default();
        }
        match id {
            Id::Key(key) => return self.press(key),
            Id::Facet(field) => {
                self.query.start(field);
                self.typing.focus();
            },
            Id::Recent(n) => {
                self.query = self.recent.get(n)?.clone();
                self.keep();
                self.typing.rest();
                return self.ask();
            },
            Id::Result(doc) => {
                self.keep();
                return Some(Chosen::Doc(doc));
            },
            Id::Hit(n) => {
                self.keep();
                let hit = self.content.as_ref()?.hit(n)?;
                return Some(Chosen::Place(hit.path.clone()));
            },
            Id::Content if self.content.is_some() => self.content = None,
            Id::Content if self.online => {
                self.content = Some(Content::default());
                return self.ask();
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

    /// Scrolls the results after a drag of `dy` pixels down, as far as the
    /// last document of `catalog` the query finds on a `size` screen.
    /// Returns whether they moved.
    pub(crate) fn scroll(
        &mut self,
        dy: i32,
        catalog: &[(DocID, Meta)],
        size: (i32, i32),
    ) -> bool {
        let list = self.list(size);
        let query = self.query.text.trim().to_owned();
        let asked = self
            .content
            .as_mut()
            .filter(|content| !query.is_empty() && content.query == query);
        if let Some(content) = asked {
            let kept = self.query.narrowed(catalog);
            return content.drag((dy, RESULT), &kept, list);
        }
        let last = last(self.titled(catalog).len(), list);
        self.scroll
            .drag((dy, RESULT), last)
    }

    /// The documents of `catalog` the query finds, closest first and
    /// otherwise in catalog order, with how each matched.
    pub(crate) fn titled<'a>(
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
    pub(crate) fn view<M>(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        catalog: &[(DocID, Meta)],
        minis: M,
    ) where
        M: Fn(DocID) -> Option<Picture>,
    {
        let width = size.0 - 2 * SIDE - 4;
        self.query_box(scene, Area::sized(SIDE, TOP, width, QUERY));
        let content = (self.content.is_some(), self.online);
        facets_row(scene, (SIDE, FACETS), width, content);
        let list = self.list(size);
        let asked = self
            .content
            .as_ref()
            .filter(|content| {
                let query = self.query.text.trim();
                !query.is_empty() && content.query == query
            });
        match (self.query.is_empty(), asked) {
            (true, _) => self.recents(scene, list),
            (false, Some(content)) => {
                content.view(scene, list, &self.query.narrowed(catalog));
            },
            (false, None) => self.results(scene, list, catalog, minis),
        }
        self.typing
            .view(scene, size, "Search", Id::Key);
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

    /// Applies `key` to the query: the Search key keeps it, and asks the
    /// server for its words in every document's content, if content is
    /// chosen and the server is in reach.
    fn press(&mut self, key: Key) -> Option<Chosen> {
        if key == Key::Back {
            self.query.back();
            return None;
        }
        match self
            .typing
            .press(key, self.query.line())
        {
            Typed::Done => {
                self.query.close();
                self.keep();
                return self.ask();
            },
            Typed::Changed => self.query.settle(),
            Typed::Nothing => {},
        }
        None
    }

    /// Asks the server for the query's words in every document's content,
    /// if content is chosen and the server is in reach.
    fn ask(&mut self) -> Option<Chosen> {
        let words = self.query.text.trim().to_owned();
        let content = self
            .content
            .as_mut()
            .filter(|_| self.online && !words.is_empty())?;
        *content = Content {
            query: words.clone(),
            ..Content::default()
        };
        Some(Chosen::Content(words))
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

    fn query_box(&self, scene: &mut Scene<Id>, area: Area) {
        let id = Id::Query;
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
            let clear_id = Id::Clear;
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

    /// The recent searches, if there are any, under their heading, in
    /// `list`.
    fn recents(&self, scene: &mut Scene<Id>, list: Area) {
        if self.recent.is_empty() {
            return;
        }
        let (x, y, _, bottom) = list.bounds().unwrap_or_default();
        let id = Id::Heading;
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
                let id = Id::Recent(n);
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
    fn results<M>(
        &self,
        scene: &mut Scene<Id>,
        list: Area,
        catalog: &[(DocID, Meta)],
        minis: M,
    ) where
        M: Fn(DocID) -> Option<Picture>,
    {
        let (x, y, right, bottom) = list.bounds().unwrap_or_default();
        let width = right - x;
        let found = self.titled(catalog);
        let count = match found.len() {
            1 => "1 result".to_owned(),
            n => format!("{n} results"),
        };
        let header = Id::Heading;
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
            .skip(
                self.scroll
                    .first(last(found.len(), list)),
            )
            .enumerate()
            .take_while(|(n, _)| first + (*n as i32 + 1) * RESULT <= bottom)
            .for_each(|(n, (doc, meta, hit))| {
                let area =
                    Area::sized(x, first + n as i32 * RESULT, width, RESULT);
                let id = Id::Result(*doc);
                row(scene, id, area, meta, &hit.marks, minis(*doc));
            });
    }
}

/// The first of the last screenful of `count` results in `list`.
fn last(count: usize, list: Area) -> usize {
    let (_, height) = list.size();
    let fit = ((height - BELOW) / RESULT).max(0) as usize;
    count.saturating_sub(fit)
}

/// The facet chips, and the box choosing content, `on` or not and live
/// or not, from `at`, `width` wide.
fn facets_row(
    scene: &mut Scene<Id>,
    at: (i32, i32),
    width: i32,
    (on, live): (bool, bool),
) {
    let (x, y) = at;
    let mut left = x;
    Field::ALL
        .into_iter()
        .for_each(|field| {
            let id = Id::Facet(field);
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
    let id = Id::Content;
    let words = "Include content";
    let wide = widget::measure(words, BODY);
    let right = x + width;
    let box_area = Area::sized(right - wide - GAP - 40, y + 7, 40, 40);
    let color = if live { TEXT_PRIMARY } else { TEXT_DISABLED };
    match live {
        true => widget::checkbox(scene, id, box_area, on),
        false => scene.push(
            id,
            box_area,
            Look::ring(LINE_DEFAULT, STROKE_CHOSEN, RADIUS_S),
        ),
    }
    let text = Area::sized(right - wide, y + 9, wide, 36);
    widget::text(scene, id, text, words, BODY, color);
    scene.target(
        id,
        Area::sized(right - wide - GAP - 40, y, wide + 56, 54),
    );
}

/// A token's chip at `at`, its field then its value. Returns its width.
fn chip(scene: &mut Scene<Id>, id: Id, at: (i32, i32), token: &Token) -> i32 {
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

/// A document's row in `area`: its preview's frame, its title with the
/// `marks` underlined, and its summary, for which a long title is cut.
pub(crate) fn row<I>(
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
    let title_x = x + MINI.0 + 32;
    let room = width - MINI.0 - 32;
    let left = room - 32 - widget::measure(&meta.title, BODY_STRONG);
    let summary = about::summary(meta, (left, room / 2));
    let side = widget::measure(&summary, SMALL);
    let both = !summary.is_empty();
    let title_w = if both { room - side - 32 } else { room };
    let middle = y + 20 + MINI.1 / 2;
    let title = Area::sized(title_x, middle - 18, title_w, 36);
    let set = (BODY_STRONG, TEXT_PRIMARY);
    underlined(scene, id, title, (&meta.title, marks), set);
    if both {
        let facts = Area::sized(x + width - side, middle - 16, side, 32);
        widget::text(scene, id, facts, &summary, SMALL, TEXT_SECONDARY);
    }
    scene.target(id, Area::sized(x, y, width, RESULT - 8));
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::meta::Root;
    use stepanova_core::path::Selector;
    use stepanova_core::wire::Hit;

    use stepanova_core::version::Stamp;
    use stepanova_ui::geom::Point;

    fn catalog() -> Vec<(DocID, Meta)> {
        let meta = |title: &str| Meta::new(title.into(), Stamp(0));
        let book = Meta {
            root: Root::Pdf,
            count: Some(608),
            ..meta("Probability and Measure")
        };
        vec![
            (DocID::new([1; 16]), book),
            (DocID::new([2; 16]), meta("Reading notes")),
        ]
    }

    /// What `search` shows over `catalog` on a Paper Pro.
    fn drawn(search: &mut Search, catalog: &[(DocID, Meta)]) -> Scene<Id> {
        let mut scene = Scene::new();
        search.view(&mut scene, (1620, 2160), catalog, |_| None);
        scene
    }

    /// A match of "outer" on page 5 of `doc`.
    fn hit(doc: DocID) -> Hit {
        Hit {
            snippet: "the outer measure".into(),
            marks: vec![(4, 9)],
            path: Path {
                chain: vec![GlyphID::page(4), GlyphID(9)],
                sel: Selector::Whole,
                doc,
            },
        }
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
    fn content_is_searched_on_the_server_and_a_match_opens_its_place() {
        let catalog = catalog();
        let mut search = Search::default();
        search.tap(Id::Content);
        typed(&mut search, "outer");
        let offline = search.tap(Id::Key(Key::Action));
        assert_eq!(offline, None, "content needs the server");
        search.link(true);
        search.tap(Id::Content);
        search.tap(Id::Query);
        let asked = search.tap(Id::Key(Key::Action));
        assert_eq!(asked, Some(Chosen::Content("outer".into())));
        let hit = hit(catalog[0].0);
        assert!(
            !search.found("other", Ok(vec![hit.clone()])),
            "stale"
        );
        assert!(search.found("outer", Ok(vec![hit.clone()])));
        let scene = drawn(&mut search, &catalog);
        let at = scene
            .find(Id::Hit(0))
            .expect("the match shows");
        assert_eq!(scene.hit(at), Some(Id::Hit(0)));
        assert_eq!(
            search.tap(Id::Hit(0)),
            Some(Chosen::Place(hit.path))
        );
    }

    #[test]
    fn a_search_of_content_keeps_to_what_its_tokens_say() {
        let catalog = catalog();
        let mut search = Search::default();
        search.link(true);
        search.tap(Id::Content);
        typed(&mut search, "title:reading outer");
        let asked = search.tap(Id::Key(Key::Action));
        assert_eq!(asked, Some(Chosen::Content("outer".into())));
        let hits = vec![hit(catalog[0].0), hit(catalog[1].0)];
        assert!(search.found("outer", Ok(hits)));
        let scene = drawn(&mut search, &catalog);
        assert!(
            scene.find(Id::Hit(1)).is_some(),
            "in Reading notes"
        );
        assert!(
            scene.find(Id::Hit(0)).is_none(),
            "not in Probability and Measure"
        );
    }

    #[test]
    fn content_is_asked_for_by_its_box_and_by_a_recent_search_too() {
        let mut search = Search::default();
        search.link(true);
        typed(&mut search, "outer");
        search.tap(Id::Key(Key::Action));
        let asked = Some(Chosen::Content("outer".into()));
        assert_eq!(search.tap(Id::Content), asked);
        search.tap(Id::Clear);
        assert_eq!(search.tap(Id::Recent(0)), asked);
        search.link(false);
        search.tap(Id::Content);
        assert!(
            search.content.is_none(),
            "offline it can be let go of"
        );
    }

    #[test]
    fn recent_searches_have_a_heading_once_there_are_any() {
        let catalog = catalog();
        let mut search = Search::default();
        let headed = |search: &mut Search| {
            drawn(search, &catalog)
                .nodes()
                .iter()
                .any(|node| {
                    matches!(&node.look, Look::Label { text, .. }
                        if text == "Recent")
                })
        };
        assert!(!headed(&mut search));
        typed(&mut search, "outer");
        search.tap(Id::Key(Key::Action));
        search.tap(Id::Clear);
        assert!(headed(&mut search));
    }

    #[test]
    fn a_type_alone_finds_documents_whether_content_is_ticked_or_not() {
        let catalog = catalog();
        let mut search = Search::default();
        search.link(true);
        search.tap(Id::Content);
        search.tap(Id::Facet(Field::Type));
        typed(&mut search, "note");
        assert_eq!(search.tap(Id::Key(Key::Action)), None);
        let scene = drawn(&mut search, &catalog);
        assert!(
            scene
                .find(Id::Result(catalog[1].0))
                .is_some()
        );
    }

    #[test]
    fn a_new_query_offline_finds_titles_not_old_content() {
        let catalog = catalog();
        let mut search = Search::default();
        search.link(true);
        search.tap(Id::Content);
        typed(&mut search, "outer");
        search.tap(Id::Key(Key::Action));
        let hit = hit(catalog[0].0);
        search.found("outer", Ok(vec![hit]));
        search.link(false);
        search.tap(Id::Content);
        search.tap(Id::Clear);
        typed(&mut search, "reading");
        let scene = drawn(&mut search, &catalog);
        assert!(
            scene.find(Id::Hit(0)).is_none(),
            "the old content shows"
        );
        assert!(
            scene
                .find(Id::Result(catalog[1].0))
                .is_some()
        );
    }

    #[test]
    fn typing_finds_documents_live_and_search_keeps_the_query() {
        let catalog = catalog();
        let mut search = Search::default();
        search.focus();
        typed(&mut search, "measure");
        let found = search.titled(&catalog);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2.marks, vec![16..23]);
        search.tap(Id::Key(Key::Action));
        assert!(!search.typing());
        search.tap(Id::Clear);
        assert!(search.titled(&catalog).is_empty());
        assert_eq!(search.recent.len(), 1);
        search.tap(Id::Recent(0));
        assert_eq!(
            search.titled(&catalog).len(),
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
        assert_eq!(search.titled(&catalog).len(), 1);
        (0..5).for_each(|_| drop(search.tap(Id::Key(Key::Back))));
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
            !search.scroll(RESULT, &catalog, size),
            "already at the top"
        );
        assert!(search.scroll(-100 * RESULT, &catalog, size));
        assert!(
            !search.scroll(-RESULT, &catalog, size),
            "no further"
        );
        let scene = drawn(&mut search, &catalog);
        let last = Id::Result(DocID::new([29; 16]));
        let shown = (0..2160)
            .step_by(8)
            .any(|y| scene.hit(Point::new(400, y)) == Some(last));
        assert!(shown, "the last result is on screen");
        search.tap(Id::Key(Key::Back));
        assert!(
            search.scroll(-RESULT, &catalog, size),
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
        let scene = drawn(&mut search, &catalog);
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
        let scene = drawn(&mut search, &catalog);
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
