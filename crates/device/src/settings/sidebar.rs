//! # Sidebar Module
//!
//! The left column of Settings: the title, a row of small grey readouts that
//! each open their group, the groups in four unlabelled bands with the chosen
//! one marked by a bar, and Exit to reMarkable at the bottom. Settings is all
//! chrome: the pen taps it and never inks.

use std::hash::Hash;

use crate::overlay::quick::Facts;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

/// The width of the column, up to the divider.
pub(crate) const WIDTH: i32 = 440;

const GROUPS: [Group; 10] = [
    Group::Display,
    Group::Input,
    Group::Library,
    Group::Server,
    Group::Agent,
    Group::Network,
    Group::Power,
    Group::Storage,
    Group::Security,
    Group::About,
];
const READOUT: i32 = 129;
const MARGIN: i32 = 60;
const FIRST: i32 = 200;
const BAND: i32 = 30;
const ROW: i32 = 76;

/* ENUMERATIONS */

/// A group of settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    Security,
    #[default]
    Display,
    Library,
    Network,
    Storage,
    Server,
    Input,
    Agent,
    Power,
    About,
}

/// The widgets of the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A group, or a readout that opens it.
    Group(Group),
    /// The title.
    Title,
    Exit,
}

/* IMPLEMENTATIONS */

impl Group {
    /// The group's one-word name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Group::Security => "Security",
            Group::Display => "Display",
            Group::Library => "Library",
            Group::Network => "Network",
            Group::Storage => "Storage",
            Group::Server => "Server",
            Group::Input => "Input",
            Group::Agent => "Agent",
            Group::Power => "Power",
            Group::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Group::Security => Icon::Lock,
            Group::Display => Icon::Display,
            Group::Library => Icon::Library,
            Group::Network => Icon::Network,
            Group::Storage => Icon::Storage,
            Group::Server => Icon::Server,
            Group::Input => Icon::Input,
            Group::Agent => Icon::Agent,
            Group::Power => Icon::Power,
            Group::About => Icon::About,
        }
    }

    /// Whether a band gap comes before the group.
    fn opens(self) -> bool {
        matches!(self, Group::Server | Group::Power | Group::About)
    }
}

/// Adds the column on a `size` screen with `chosen` marked.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    chosen: Group,
    facts: &Facts,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    scene.hole(Area::sized(0, 0, size.0, size.1));
    let title = Id::Title.into();
    let look = Look::Label {
        text: "Settings".to_owned(),
        color: TEXT_PRIMARY,
        align: Align::Start,
        kind: TITLE,
    };
    scene.push(title, Area::sized(MARGIN, MARGIN, 300, 53), look);
    readouts(scene, facts);
    let tops = GROUPS
        .iter()
        .scan(FIRST, |y, group| {
            *y += if group.opens() { BAND } else { 0 };
            let top = *y;
            *y += ROW;
            Some(top)
        });
    GROUPS
        .iter()
        .zip(tops)
        .for_each(|(&group, y)| {
            let id = Id::Group(group).into();
            let area = Area::sized(0, y, WIDTH, ROW);
            let name = group.name();
            let on = group == chosen;
            widget::group(scene, id, area, group.icon(), name, on);
        });
    let exit = (MARGIN, size.1 - 72 - widget::EXIT.1);
    widget::exit(scene, Id::Exit.into(), exit);
    let divider = Area::sized(WIDTH, 0, 2, size.1);
    widget::divider(scene, title, divider);
}

/* Utilities for view */

/// The battery and Wi-Fi readouts: small grey icons, the battery with its
/// charge, each opening its group.
fn readouts<I>(scene: &mut Scene<I>, facts: &Facts)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let mut x = MARGIN;
    if let Some(level) = facts.battery {
        let text = format!("{level}%");
        let id = Id::Group(Group::Power).into();
        x += readout(scene, id, x, Icon::Power, &text) + 24;
    }
    if facts.wifi {
        let id = Id::Group(Group::Network).into();
        readout(scene, id, x, Icon::Network, "");
    }
}

/// One readout at `x`; returns its width.
fn readout<I>(
    scene: &mut Scene<I>,
    id: I,
    x: i32,
    icon: Icon,
    text: &str,
) -> i32
where
    I: Copy + Eq + Hash,
{
    let look = Look::Icon {
        color: TEXT_SECONDARY,
        icon,
    };
    scene.push(id, Area::sized(x, READOUT + 1, 28, 28), look);
    let width = match text.is_empty() {
        true => 28,
        false => 36 + widget::measure(text, SMALL),
    };
    if !text.is_empty() {
        let look = Look::Label {
            text: text.to_owned(),
            color: TEXT_SECONDARY,
            align: Align::Start,
            kind: SMALL,
        };
        let area = Area::sized(x + 36, READOUT, width - 36, 31);
        scene.push(id, area, look);
    }
    scene.target(
        id,
        Area::sized(x - 8, READOUT - 12, width + 16, 55),
    );
    width
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::profile::Clock;

    use crate::os::battery::Charge;
    use crate::os::clock::Now;
    use crate::overlay::quick::Lamp;
    use crate::ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            lamp: Lamp::at(Some(0.5)),
            charge: Some(Charge::Draining),
            clock: Clock::Full,
            now: Now::default(),
            battery: Some(82),
            wifi: true,
        }
    }

    #[test]
    fn groups_sit_in_bands_and_readouts_open_theirs() {
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), Group::Display, &facts());
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(hit(200, 238), Some(Id::Group(Group::Display)));
        assert_eq!(hit(200, 390), Some(Id::Group(Group::Library)));
        assert_eq!(hit(200, 496), Some(Id::Group(Group::Server)));
        assert_eq!(hit(200, 1012), Some(Id::Group(Group::About)));
        assert_eq!(hit(80, 144), Some(Id::Group(Group::Power)));
        assert_eq!(hit(200, 2048), Some(Id::Exit));
        assert_eq!(scene.holes().len(), 1);
    }
}
