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
//! is chosen again.

use std::hash::Hash;
use std::mem;

use stepanova_core::version::Bump;
use stepanova_core::version::Mint;
use stepanova_core::version::Semver;

use crate::os::clock::brief;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Keyboard;
use crate::ui::keyboard::Typed;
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
use crate::ui::token::RADIUS_M;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::STROKE_THIN;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::token::Type;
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

/// The overlay's own state: the message being typed for the next version.
#[derive(Clone, Debug, Default)]
pub(crate) struct Versions {
    keyboard: Keyboard,
    message: String,
    typing: bool,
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
    pub(crate) fn tap(&mut self, id: Id, timeline: &Timeline) -> Ask {
        match id {
            Id::Key(key) => self.press(key),
            Id::Bump(bump) => {
                self.typing = false;
                Ask::Mint(bump, mem::take(&mut self.message))
            },
            Id::Version(n)
                if !timeline.changed && n + 1 == timeline.mints.len() =>
            {
                Ask::Working
            },
            Id::Version(n) => Ask::View(n),
            Id::Message => {
                self.typing = true;
                Ask::Nothing
            },
            Id::Outside | Id::Close => Ask::Close,
            Id::Working => Ask::Working,
            Id::Fork => Ask::Fork,
            Id::Card => {
                self.typing = false;
                Ask::Nothing
            },
        }
    }

    /// Adds the overlay for `timeline` on a `size` screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        timeline: &Timeline,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let screen = Area::sized(0, 0, size.0, size.1);
        scene.hole(screen);
        scene.target(Id::Outside.into(), screen);
        let acts = timeline.changed && timeline.past.is_none();
        let actions = if acts { ACTIONS } else { 0 };
        let bottom = match self.typing {
            true => size.1 - keyboard::HEIGHT - MARGIN / 2,
            false => size.1 - MARGIN,
        };
        let room = (bottom - MARGIN - HEADER - actions - 2 * TOP).max(ROW);
        let rows: Vec<Row> = rows(timeline)
            .into_iter()
            .take((room / ROW) as usize)
            .collect();
        let height = 2 * TOP + HEADER + actions + ROW * rows.len() as i32;
        let x = (size.0 - WIDTH) / 2;
        let y = ((size.1 - height) / 2).min(bottom - height);
        widget::card(
            scene,
            Id::Card.into(),
            Area::sized(x, y, WIDTH, height),
        );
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
                let below = if acts && n > 0 { actions } else { 0 };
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
        if self.typing {
            let wrap = |key| Id::Key(key).into();
            self.keyboard
                .view(scene, size, "Done", wrap);
        }
    }
}

/* Utilities for Versions */

impl Versions {
    fn press(&mut self, key: Key) -> Ask {
        if self
            .keyboard
            .press(key, &mut self.message)
            == Typed::Done
        {
            self.typing = false;
        }
        Ask::Nothing
    }

    /// The message field and the bump buttons, from `at`, for versions
    /// after `last`.
    fn actions<I>(
        &self,
        scene: &mut Scene<I>,
        at: (i32, i32),
        last: Option<Semver>,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (x, y) = at;
        let left = x + LEFT + NODE + GAP;
        let width = x + WIDTH - RIGHT - left;
        let field = Area::sized(left, y + 8, width, FIELD);
        let id = Id::Message.into();
        let color = if self.typing { LINE_STRONG } else { LINE_DEFAULT };
        outline(scene, id, field, color);
        let (words, ink) = match self.message.is_empty() {
            true => ("Message (optional)", TEXT_SECONDARY),
            false => (self.message.as_str(), TEXT_PRIMARY),
        };
        let inside = Area::sized(left + 24, y + 8 + 16, width - 48, 36);
        text(scene, id, inside, words, BODY, ink);
        scene.target(id, field);
        let top = y + 8 + FIELD + 20;
        let wide = (width - 2 * 16) / 3;
        BUMPS
            .into_iter()
            .enumerate()
            .for_each(|(n, (bump, name))| {
                let id = Id::Bump(bump).into();
                let area = Area::sized(
                    left + n as i32 * (wide + 16),
                    top,
                    wide,
                    BUTTON,
                );
                outline(scene, id, area, LINE_STRONG);
                let (ax, ay, _, _) = area.bounds().unwrap_or_default();
                let label = Area::sized(ax + 20, ay + 16, wide - 40, 31);
                text(scene, id, label, name, SMALL, TEXT_SECONDARY);
                let next = Semver::next(last, bump).to_string();
                let number = Area::sized(ax + 20, ay + 51, wide - 40, 41);
                text(scene, id, number, &next, HEADING, TEXT_PRIMARY);
                scene.target(id, area);
            });
    }
}

/// The timeline's rows, newest first: the working copy if it changed, then
/// every version.
fn rows(timeline: &Timeline) -> Vec<Row> {
    let latest = timeline.mints.len().checked_sub(1);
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
    working
        .into_iter()
        .chain(minted)
        .collect()
}

fn header<I>(scene: &mut Scene<I>, at: (i32, i32), title: &str)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    let id = Id::Card.into();
    let heading = Area::sized(x + LEFT, y + TOP, WIDTH - 300, 53);
    text(
        scene,
        id,
        heading,
        "Versions",
        TITLE,
        TEXT_PRIMARY,
    );
    let name = Area::sized(x + LEFT, y + TOP + 61, WIDTH - 300, 31);
    text(scene, id, name, title, SMALL, TEXT_SECONDARY);
    let close = (x + WIDTH - RIGHT - widget::CLOSE, y + TOP);
    widget::close(scene, Id::Close.into(), close);
    let fork = Area::sized(
        close.0 - 8 - widget::CLOSE,
        y + TOP,
        widget::CLOSE,
        widget::CLOSE,
    );
    let id = Id::Fork.into();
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
fn line<I>(scene: &mut Scene<I>, at: (i32, i32), span: i32)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    if span <= 0 {
        return;
    }
    let rule = Area::sized(x + LEFT + NODE / 2 - 1, y + ROW / 2, 3, span);
    scene.push(
        Id::Card.into(),
        rule,
        Look::Fill {
            color: LINE_SUBTLE,
            radius: 0.0,
        },
    );
}

fn draw<I>(scene: &mut Scene<I>, row: &Row, at: (i32, i32))
where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    let id = row.id.into();
    let middle = y + ROW / 2;
    let node = Area::sized(x + LEFT, middle - NODE / 2, NODE, NODE);
    let fill = if row.on { FILL_INVERSE } else { PAPER };
    scene.push(
        id,
        node,
        Look::Fill {
            radius: NODE as f32 / 2.0,
            color: fill,
        },
    );
    scene.push(
        id,
        node,
        Look::Ring {
            radius: NODE as f32 / 2.0,
            width: STROKE_CHOSEN,
            color: LINE_STRONG,
        },
    );
    let working = row.id == Id::Working;
    let strong = |on| if on { BODY_STRONG } else { BODY };
    let left = x + LEFT + NODE + GAP;
    let number = Area::sized(left, middle - 18, NUMBER, 36);
    text(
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
    text(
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
        Look::Label {
            text: row.when.clone(),
            color: TEXT_SECONDARY,
            align: Align::End,
            kind: SMALL,
        },
    );
    scene.target(id, Area::sized(x, y, WIDTH, ROW));
}

/// A small tag, such as "Latest", starting at `at`'s x, centred on its y.
fn tag<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), words: &str)
where
    I: Copy + Eq + Hash,
{
    let (x, middle) = at;
    let wide = widget::measure(words, CAPTION_STRONG) + 24;
    let area = Area::sized(x, middle - 17, wide, 34);
    scene.push(
        id,
        area,
        Look::Ring {
            width: STROKE_THIN,
            color: LINE_DEFAULT,
            radius: RADIUS_S,
        },
    );
    let inside = Area::sized(x + 12, middle - 14, wide - 24, 28);
    text(
        scene,
        id,
        inside,
        words,
        CAPTION_STRONG,
        TEXT_SECONDARY,
    );
}

fn outline<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8)
where
    I: Copy + Eq + Hash,
{
    scene.push(
        id,
        area,
        Look::Fill {
            radius: RADIUS_M,
            color: PAPER,
        },
    );
    scene.push(
        id,
        area,
        Look::Ring {
            width: STROKE_DEFAULT,
            radius: RADIUS_M,
            color,
        },
    );
}

fn text<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    kind: Type,
    color: u8,
) where
    I: Copy + Eq + Hash,
{
    scene.push(
        id,
        area,
        Look::Label {
            text: text.to_owned(),
            align: Align::Start,
            color,
            kind,
        },
    );
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::Hash as Digest;
    use stepanova_core::version::Stamp;

    use crate::ui::geom::Point;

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

    fn spot(scene: &Scene<Id>, id: Id) -> Option<Point> {
        (0..2160)
            .step_by(8)
            .flat_map(|y| {
                (0..1620)
                    .step_by(8)
                    .map(move |x| Point::new(x, y))
            })
            .find(|p| scene.hit(*p) == Some(id))
    }

    #[test]
    fn a_changed_working_copy_offers_the_next_numbers_and_mints() {
        let mints = mints(2);
        let timeline = Timeline {
            title: "Lecture notes",
            mints: &mints,
            changed: true,
            past: None,
        };
        let mut versions = Versions::default();
        let mut scene: Scene<Id> = Scene::new();
        versions.view(&mut scene, (1620, 2160), &timeline);
        assert!(spot(&scene, Id::Bump(Bump::Patch)).is_some());
        assert!(spot(&scene, Id::Working).is_some());
        versions.tap(Id::Message, &timeline);
        "draft".chars().for_each(|c| {
            versions.tap(Id::Key(Key::Char(c)), &timeline);
        });
        let ask = versions.tap(Id::Bump(Bump::Minor), &timeline);
        assert_eq!(ask, Ask::Mint(Bump::Minor, "draft".to_owned()));
        assert!(versions.message.is_empty());
    }

    #[test]
    fn versions_open_read_only_and_the_latest_unchanged_is_the_working_copy() {
        let mints = mints(3);
        let mut timeline = Timeline {
            title: "Lecture notes",
            mints: &mints,
            changed: false,
            past: None,
        };
        let mut versions = Versions::default();
        let mut scene: Scene<Id> = Scene::new();
        versions.view(&mut scene, (1620, 2160), &timeline);
        assert!(
            spot(&scene, Id::Bump(Bump::Patch)).is_none(),
            "nothing to mint"
        );
        assert!(spot(&scene, Id::Working).is_none());
        assert_eq!(
            versions.tap(Id::Version(0), &timeline),
            Ask::View(0)
        );
        assert_eq!(
            versions.tap(Id::Version(2), &timeline),
            Ask::Working
        );
        timeline.changed = true;
        assert_eq!(
            versions.tap(Id::Version(2), &timeline),
            Ask::View(2)
        );
        assert_eq!(versions.tap(Id::Outside, &timeline), Ask::Close);
    }

    #[test]
    fn the_newest_version_comes_first() {
        let mints = mints(3);
        let timeline = Timeline {
            title: "Lecture notes",
            mints: &mints,
            changed: false,
            past: Some(1),
        };
        let mut scene: Scene<Id> = Scene::new();
        Versions::default().view(&mut scene, (1620, 2160), &timeline);
        let y = |n| spot(&scene, Id::Version(n)).map(|p| p.y);
        assert!(y(2) < y(1) && y(1) < y(0));
    }
}
