//! # Versions Module
//!
//! The Versions overlay: a card centred over the document, opened from the
//! version item, showing its linear history newest first on a timeline.
//! While the working copy has changes since the latest version, it heads
//! the timeline with a message field and the three numbers the next
//! version could take: tapping one mints it. Tapping a version shows it
//! read-only in place of the working copy, filled on the timeline and
//! tagged "Read-only"; tapping the working copy, or the latest version
//! when nothing changed since, returns to it. The fork button makes a new
//! document of the version on view. The close button or a tap outside
//! closes the card; a past version stays on view until the working copy
//! is chosen again. A tap on anything but the field or the keyboard puts
//! the keyboard away; one between its keys does nothing.

use std::hash::Hash;
use std::mem;

use stepanova_core::version::Bump;
use stepanova_core::version::Mint;
use stepanova_core::version::Semver;

use crate::os::clock::brief;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typing;
use crate::ui::list::Scroll;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::CAPTION_STRONG;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::HEADING;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::LINE_SUBTLE;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_THIN;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

const BUMPS: [(Bump, &str); 3] = [
    (Bump::Patch, "Patch"),
    (Bump::Minor, "Minor"),
    (Bump::Major, "Major"),
];
const HEADER: i32 = 124;
const ACTIONS: i32 = 228;
const NUMBER: i32 = 250;
const MARGIN: i32 = 120;
const WIDTH: i32 = 1100;
const BUTTON: i32 = 108;
const FIELD: i32 = 68;
const RIGHT: i32 = 32;
const LEFT: i32 = 40;
const NODE: i32 = 24;
const ROW: i32 = 72;
const GAP: i32 = 24;
const TOP: i32 = 32;

/* ENUMERATIONS */

/// The widgets of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The button that mints the next version this way.
    Bump(Bump),
    /// The version at this place in the history, from the oldest.
    Version(usize),
    Key(Key),
    /// The working copy's row.
    Working,
    /// The message field; a tap raises the keyboard.
    Message,
    /// Everything outside the card.
    Outside,
    Close,
    Fork,
    /// The card itself.
    Card,
}

/// What a tap on the overlay asks of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Mint the next version this way, with this message.
    Mint(Bump, String),
    /// Show the version at this place in the history, read-only.
    View(usize),
    /// Show the working copy again.
    Working,
    /// Fork the version on view into a new document.
    Fork,
    /// Close the overlay.
    Close,
    Nothing,
}

/* API STRUCTURES */

/// The overlay's own state: the message being typed for the next version,
/// how many versions the timeline is scrolled past, and where the card was
/// when a version was minted, which it keeps until it closes so that a
/// second tap lands where the first did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Versions {
    held: Option<Area>,
    message: String,
    scroll: Scroll,
    typing: Typing,
}

/// A document's history as the overlay shows it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timeline<'a> {
    /// The versions, oldest first.
    pub(crate) mints: &'a [Mint],
    /// The document's title.
    pub(crate) title: &'a str,
    /// The version on view, read-only, if any.
    pub(crate) past: Option<usize>,
    /// Whether the working copy changed since the latest version.
    pub(crate) changed: bool,
    /// Whether the document is gone, with no working copy to return to.
    pub(crate) gone: bool,
}

/* STRUCTURES */

/// One row of the timeline.
#[derive(Clone, Debug)]
struct Row {
    badge: Option<&'static str>,
    number: String,
    message: String,
    when: String,
    id: Id,
    on: bool,
}

/* IMPLEMENTATIONS */

impl Versions {
    /// Applies a tap on `id`, with `timeline` on view.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        size: (i32, i32),
        timeline: &Timeline,
    ) -> Ask {
        let card = self.card(size, timeline);
        if !matches!(id, Id::Key(_) | Id::Message) {
            self.typing.rest();
        }
        match id {
            Id::Key(key) => {
                self.typing
                    .press(key, &mut self.message);
                Ask::Nothing
            },
            Id::Bump(bump) => {
                self.held = Some(card);
                Ask::Mint(bump, mem::take(&mut self.message))
            },
            Id::Version(n)
                if !timeline.changed && n + 1 == timeline.mints.len() =>
            {
                Ask::Working
            },
            Id::Version(n) => Ask::View(n),
            Id::Message => {
                self.typing.focus();
                Ask::Nothing
            },
            Id::Outside | Id::Close => Ask::Close,
            Id::Working => Ask::Working,
            Id::Fork => Ask::Fork,
            Id::Card => Ask::Nothing,
        }
    }

    /// Adds the overlay for `timeline` on a `size` screen.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        timeline: &Timeline,
    ) {
        let acts = timeline.changed && timeline.past.is_none();
        let actions = self.room(timeline);
        let rows = self.shown(size, timeline);
        let card = self.card(size, timeline);
        let (x, y, _, _) = card.bounds().unwrap_or_default();
        widget::modal(scene, size, (Id::Outside, Id::Card), card);
        header(scene, (x, y), timeline.title);
        let top = y + TOP + HEADER;
        let gaps = if rows.len() > 1 { actions } else { 0 };
        line(
            scene,
            (x, top),
            ROW * (rows.len() as i32 - 1) + gaps,
        );
        rows.iter()
            .enumerate()
            .for_each(|(n, row)| {
                let below = if n > 0 { actions } else { 0 };
                let at = (x, top + n as i32 * ROW + below);
                draw(scene, row, at);
            });
        if acts {
            let last = timeline
                .mints
                .last()
                .map(|m| m.number);
            self.actions(scene, (x, top + ROW), last);
        }
        self.typing
            .view(scene, size, "Done", Id::Key);
    }

    /// Scrolls the timeline after a drag of `dy` pixels down, on a `size`
    /// screen. Returns whether it moved.
    pub(crate) fn drag(
        &mut self,
        dy: i32,
        size: (i32, i32),
        timeline: &Timeline,
    ) -> bool {
        let last = self.last(size, timeline);
        self.scroll.drag((dy, ROW), last)
    }
}

/* Utilities for Versions */

impl Versions {
    /// The rows on the card: the working copy, pinned while it can be
    /// minted, then as many of the rest as fit, past those scrolled.
    fn shown(&self, size: (i32, i32), timeline: &Timeline) -> Vec<Row> {
        let (fit, pinned) = self.fit(size, timeline);
        let skip = self
            .scroll
            .first(self.last(size, timeline));
        let all = rows(timeline);
        let rest = all.iter().skip(pinned + skip);
        all.iter()
            .take(pinned)
            .chain(rest)
            .take(fit)
            .cloned()
            .collect()
    }

    /// The room under the first row for the actions: there while they show,
    /// and kept, blank, while the card is held after a mint.
    fn room(&self, timeline: &Timeline) -> i32 {
        let acts = timeline.changed && timeline.past.is_none();
        match acts || self.held.is_some() {
            true => ACTIONS,
            false => 0,
        }
    }

    /// How far down a `size` screen the card may reach: a margin above the
    /// keyboard while it is up, else above the screen's foot.
    fn bottom(&self, size: (i32, i32)) -> i32 {
        self.typing
            .bottom(size, size.1 - MARGIN / 2)
            - MARGIN / 2
    }

    /// Where it is held, while a `size` screen has it whole.
    fn kept(&self, size: (i32, i32)) -> Option<Area> {
        self.held.filter(|card| {
            card.bounds()
                .is_some_and(|(_, _, x, y)| x <= size.0 && y <= size.1)
        })
    }

    /// Where the card sits on a `size` screen: where it was held, or
    /// centred, above the keyboard if it is up, as tall as its rows.
    fn card(&self, size: (i32, i32), timeline: &Timeline) -> Area {
        if let Some(card) = self.kept(size) {
            return card;
        }
        let actions = self.room(timeline);
        let bottom = self.bottom(size);
        let rows = self.shown(size, timeline).len() as i32;
        let height = 2 * TOP + HEADER + actions + ROW * rows;
        let x = (size.0 - WIDTH) / 2;
        let y = ((size.1 - height) / 2).min(bottom - height);
        Area::sized(x, y, WIDTH, height)
    }

    /// The most rows the timeline can be scrolled past.
    fn last(&self, size: (i32, i32), timeline: &Timeline) -> usize {
        let (fit, pinned) = self.fit(size, timeline);
        let count = rows(timeline).len();
        count.saturating_sub(fit.max(pinned))
    }

    /// How many rows fit on the card, and how many of them stay put.
    fn fit(&self, size: (i32, i32), timeline: &Timeline) -> (usize, usize) {
        let acts = timeline.changed && timeline.past.is_none();
        let actions = self.room(timeline);
        let bottom = self.bottom(size);
        let room = match self.kept(size) {
            Some(card) => card.size().1 - HEADER - actions - 2 * TOP,
            None => bottom - MARGIN - HEADER - actions - 2 * TOP,
        };
        ((room.max(ROW) / ROW) as usize, usize::from(acts))
    }

    /// The message field and the bump buttons, from `at`, for versions
    /// after `last`.
    fn actions(
        &self,
        scene: &mut Scene<Id>,
        at: (i32, i32),
        last: Option<Semver>,
    ) {
        let (x, y) = at;
        let left = x + LEFT + NODE + GAP;
        let width = x + WIDTH - RIGHT - left;
        let field = Area::sized(left, y + 8, width, FIELD);
        let id = Id::Message;
        let color = if self.typing.up() { LINE_STRONG } else { LINE_DEFAULT };
        widget::boxed(scene, id, field, color);
        let inside = Area::sized(left + 24, y + 8 + 16, width - 48, 36);
        let words = (self.message.as_str(), "Message (optional)");
        widget::line(scene, id, inside, words, BODY, self.typing.up());
        scene.target(id, field);
        let top = y + 8 + FIELD + 20;
        let wide = (width - 2 * 16) / 3;
        BUMPS
            .into_iter()
            .enumerate()
            .for_each(|(n, (bump, name))| {
                let id = Id::Bump(bump);
                let area = Area::sized(
                    left + n as i32 * (wide + 16),
                    top,
                    wide,
                    BUTTON,
                );
                widget::boxed(scene, id, area, LINE_STRONG);
                let (ax, ay, _, _) = area.bounds().unwrap_or_default();
                let label = Area::sized(ax + 20, ay + 16, wide - 40, 31);
                widget::text(scene, id, label, name, SMALL, TEXT_SECONDARY);
                let next = Semver::next(last, bump).to_string();
                let number = Area::sized(ax + 20, ay + 51, wide - 40, 41);
                widget::text(scene, id, number, &next, HEADING, TEXT_PRIMARY);
                scene.target(id, area);
            });
    }
}

/// The timeline's rows, newest first: the working copy if it changed, or
/// word that there is none if the document is gone, then every version.
fn rows(timeline: &Timeline) -> Vec<Row> {
    let latest = timeline.mints.len().checked_sub(1);
    let gone = timeline.gone.then(|| Row {
        number: "No current version".to_owned(),
        message: "Deleted".to_owned(),
        when: String::new(),
        id: Id::Card,
        badge: None,
        on: false,
    });
    let working = timeline.changed.then(|| {
        let since = timeline.mints.last().map_or_else(
            || "Not yet versioned".to_owned(),
            |m| format!("Changes since {}", m.number),
        );
        Row {
            on: timeline.past.is_none(),
            number: "Working copy".to_owned(),
            when: "Now".to_owned(),
            message: since,
            id: Id::Working,
            badge: None,
        }
    });
    let minted = timeline
        .mints
        .iter()
        .enumerate()
        .rev()
        .map(|(n, mint)| {
            let on = timeline.past == Some(n);
            let badge = match (on, Some(n) == latest) {
                (true, _) => Some("Read-only"),
                (false, true) => Some("Latest"),
                (false, false) => None,
            };
            Row {
                on: on
                    || (!timeline.changed
                        && timeline.past.is_none()
                        && badge.is_some()),
                number: mint.number.to_string(),
                message: mint.message.clone(),
                when: brief(mint.time),
                id: Id::Version(n),
                badge,
            }
        });
    gone.into_iter()
        .chain(working)
        .chain(minted)
        .collect()
}

/// The header, with the fork button beside the close button.
fn header(scene: &mut Scene<Id>, at: (i32, i32), title: &str) {
    let (x, y) = at;
    let right = x + WIDTH - RIGHT;
    let words = ("Versions", title);
    let ids = (Id::Card, Id::Close);
    widget::header(scene, ids, (x + LEFT, y + TOP), right, words);
    let side = widget::CLOSE;
    let fork = Area::sized(right - 2 * side - 8, y + TOP, side, side);
    let id = Id::Fork;
    scene.push(
        id,
        fork.grow(-11),
        Look::Icon {
            color: ICON_DEFAULT,
            icon: Icon::Fork,
        },
    );
    scene.target(id, fork);
}

/// The timeline's line, from the first row's node at `at` down `span`
/// pixels to the last's.
fn line(scene: &mut Scene<Id>, at: (i32, i32), span: i32) {
    let (x, y) = at;
    if span <= 0 {
        return;
    }
    let rule = Area::sized(x + LEFT + NODE / 2 - 1, y + ROW / 2, 3, span);
    scene.push(Id::Card, rule, Look::fill(LINE_SUBTLE, 0.0));
}

fn draw(scene: &mut Scene<Id>, row: &Row, at: (i32, i32)) {
    let (x, y) = at;
    let id = row.id;
    let middle = y + ROW / 2;
    let node = Area::sized(x + LEFT, middle - NODE / 2, NODE, NODE);
    let fill = if row.on { FILL_INVERSE } else { PAPER };
    scene.push(id, node, Look::fill(fill, NODE as f32 / 2.0));
    scene.push(
        id,
        node,
        Look::ring(LINE_STRONG, STROKE_CHOSEN, NODE as f32 / 2.0),
    );
    let working = row.id == Id::Working;
    let strong = |on| if on { BODY_STRONG } else { BODY };
    let left = x + LEFT + NODE + GAP;
    let number = Area::sized(left, middle - 18, NUMBER, 36);
    widget::text(
        scene,
        id,
        number,
        &row.number,
        strong(row.on || working),
        TEXT_PRIMARY,
    );
    if let Some(badge) = row.badge {
        let wide = widget::measure(&row.number, strong(row.on)) + 12;
        tag(scene, id, (left + wide, middle), badge);
    }
    let date = widget::measure(&row.when, SMALL);
    let right = x + WIDTH - RIGHT;
    let message = left + NUMBER + GAP;
    let words = Area::sized(
        message,
        middle - 18,
        right - date - GAP - message,
        36,
    );
    let ink = if working { TEXT_SECONDARY } else { TEXT_PRIMARY };
    widget::text(
        scene,
        id,
        words,
        &row.message,
        strong(row.on || working),
        ink,
    );
    scene.push(
        id,
        Area::sized(right - date, middle - 16, date, 32),
        Look::label(
            &row.when.clone(),
            SMALL,
            TEXT_SECONDARY,
            Align::End,
        ),
    );
    scene.target(id, Area::sized(x, y, WIDTH, ROW));
}

/// A small tag, such as "Latest", starting at `at`'s x, centred on its y.
fn tag(scene: &mut Scene<Id>, id: Id, at: (i32, i32), words: &str) {
    let (x, middle) = at;
    let wide = widget::measure(words, CAPTION_STRONG) + 24;
    let area = Area::sized(x, middle - 17, wide, 34);
    scene.push(
        id,
        area,
        Look::ring(LINE_DEFAULT, STROKE_THIN, RADIUS_S),
    );
    let inside = Area::sized(x + 12, middle - 14, wide - 24, 28);
    widget::text(
        scene,
        id,
        inside,
        words,
        CAPTION_STRONG,
        TEXT_SECONDARY,
    );
}

#[cfg(test)]
mod test {
    use super::*;

    use std::collections::HashSet;

    use stepanova_core::hash::Hash as Digest;
    use stepanova_core::version::Stamp;

    fn mints(count: u32) -> Vec<Mint> {
        (0..count)
            .scan(None, |last, n| {
                let number = Semver::next(*last, Bump::Minor);
                *last = Some(number);
                Some(Mint {
                    message: format!("Version {n}"),
                    print: None,
                    head: Digest::of(&n.to_le_bytes()),
                    time: Stamp(0),
                    number,
                })
            })
            .collect()
    }

    const SIZE: (i32, i32) = (1620, 2160);

    fn timeline(mints: &[Mint], changed: bool) -> Timeline<'_> {
        Timeline {
            title: "Lecture notes",
            gone: false,
            past: None,
            changed,
            mints,
        }
    }

    fn drawn(versions: &mut Versions, timeline: &Timeline) -> Scene<Id> {
        let mut scene = Scene::new();
        versions.view(&mut scene, SIZE, timeline);
        scene
    }

    #[test]
    fn a_changed_working_copy_offers_the_next_numbers_and_mints() {
        let mints = mints(2);
        let timeline = timeline(&mints, true);
        let mut versions = Versions::default();
        let scene = drawn(&mut versions, &timeline);
        assert!(
            scene
                .find(Id::Bump(Bump::Patch))
                .is_some()
        );
        assert!(scene.find(Id::Working).is_some());
        versions.tap(Id::Message, SIZE, &timeline);
        "draft".chars().for_each(|c| {
            versions.tap(Id::Key(Key::Char(c)), SIZE, &timeline);
        });
        let ask = versions.tap(Id::Bump(Bump::Minor), SIZE, &timeline);
        assert_eq!(ask, Ask::Mint(Bump::Minor, "draft".to_owned()));
        assert!(versions.message.is_empty());
    }

    #[test]
    fn versions_open_read_only_and_the_latest_unchanged_is_the_working_copy() {
        let mints = mints(3);
        let mut timeline = timeline(&mints, false);
        let mut versions = Versions::default();
        let scene = drawn(&mut versions, &timeline);
        assert!(
            scene
                .find(Id::Bump(Bump::Patch))
                .is_none(),
            "nothing to mint"
        );
        assert!(scene.find(Id::Working).is_none());
        assert_eq!(
            versions.tap(Id::Version(0), SIZE, &timeline),
            Ask::View(0)
        );
        assert_eq!(
            versions.tap(Id::Version(2), SIZE, &timeline),
            Ask::Working
        );
        timeline.changed = true;
        assert_eq!(
            versions.tap(Id::Version(2), SIZE, &timeline),
            Ask::View(2)
        );
        assert_eq!(
            versions.tap(Id::Outside, SIZE, &timeline),
            Ask::Close
        );
    }

    #[test]
    fn every_version_can_be_reached_by_scrolling() {
        let mints = mints(30);
        let timeline = timeline(&mints, true);
        let mut versions = Versions::default();
        let mut seen = HashSet::new();
        let mut moved = true;
        while moved {
            let scene = drawn(&mut versions, &timeline);
            (0..30)
                .filter(|n| {
                    scene
                        .find(Id::Version(*n))
                        .is_some()
                })
                .for_each(|n| {
                    seen.insert(n);
                });
            assert!(
                scene.find(Id::Working).is_some(),
                "the working copy stays"
            );
            moved = versions.drag(-ROW * 3, SIZE, &timeline);
        }
        assert_eq!(seen.len(), 30, "every version");
        assert!(
            !versions.drag(-ROW, SIZE, &timeline),
            "no further"
        );
    }

    #[test]
    fn the_newest_version_comes_first() {
        let mints = mints(3);
        let timeline = Timeline {
            past: Some(1),
            ..timeline(&mints, false)
        };
        let scene = drawn(&mut Versions::default(), &timeline);
        let y = |n| {
            scene
                .find(Id::Version(n))
                .map(|p| p.y)
        };
        assert!(y(2) < y(1) && y(1) < y(0));
    }

    #[test]
    fn scrolled_while_typing_it_scrolls_back_at_once() {
        let mints = mints(40);
        let timeline = timeline(&mints, true);
        let mut versions = Versions::default();
        versions.tap(Id::Message, SIZE, &timeline);
        while versions.drag(-ROW * 3, SIZE, &timeline) {}
        versions.tap(Id::Card, SIZE, &timeline);
        let first = |versions: &Versions| {
            let shown = versions.shown(SIZE, &timeline);
            shown.get(1).map(|row| row.id)
        };
        let before = first(&versions);
        assert!(versions.drag(ROW, SIZE, &timeline));
        assert_ne!(first(&versions), before);
    }
}
