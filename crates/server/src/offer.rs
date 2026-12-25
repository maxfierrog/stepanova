//! # Offer Module
//!
//! Parts of how a tablet is set that leave in a file for another library, and
//! come in one: a preset, the panels of a kind of document, the pages of the
//! library, a scheduled job. None that comes takes hold by itself, as a job
//! spends money and speaks to the agent: they are offered as the agent offers
//! things, each in an interactive bubble
//! that a tap puts to use and another takes back, on the tablet that was set
//! last, and only what the agent could offer is. The bubbles stand in a
//! session of their own, under all that the jobs among them ask, letter by
//! letter as the bubbles have it.

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Look;
use stepanova_core::applet::Part;
use stepanova_core::applet::State;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::config;
use stepanova_core::config::Piece;
use stepanova_core::glyph::Doc;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::objects::Objects;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Profile;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Routine;
use stepanova_core::session::Answer;
use stepanova_core::session::Reply;
use stepanova_core::session::deliver;
use stepanova_ui::bubble::applet::Things;
use stepanova_ui::bubble::applet::unshown;
use stepanova_ui::column::blank;

use crate::agenda;
use crate::bubble::given;
use crate::catalog::last;
use crate::db::Db;
use crate::eye::things;
use crate::form::formed;
use crate::layout;

/* CONSTANTS */

/// What the session is called that they are offered in.
pub(crate) const TITLE: &str = "From a file";
/// The most of them that a file has.
const MOST: usize = 12;

/* API STRUCTURES */

/// A part of how a tablet is set that can leave in a file.
pub(crate) struct Named {
    /// How it is.
    pub(crate) piece: Piece,
    /// What it is called.
    pub(crate) name: String,
    /// What kind of part it is, in a word.
    pub(crate) kind: &'static str,
    /// What the command line knows it by.
    pub(crate) id: String,
}

/// What came, offered.
pub(crate) struct Offer {
    /// What each of them is called.
    pub(crate) names: Vec<String>,
    /// The session that offers them.
    pub(crate) doc: Doc,
}

/* IMPLEMENTATIONS */

impl Offer {
    /// `pieces`, offered in the session `id` to the tablet that `db` and
    /// `objects` say was set last.
    pub(crate) fn of(
        (db, objects): (&Db, &Objects),
        id: DocID,
        pieces: &[Piece],
    ) -> Result<Self> {
        ensure!(
            pieces.len() <= MOST,
            "It has more than {MOST} parts."
        );
        let (tablet, profile) =
            last(db, objects)?.context("Pair a tablet first.")?;
        let made = loop {
            let spent = db.spent(tablet)?;
            let mut profile = profile.clone();
            profile.spent = profile.spent.max(spent);
            let made = pieces
                .iter()
                .map(|piece| {
                    let piece = taken(&profile, piece, (tablet, id))?;
                    let applet = bubble(&profile, &piece)?;
                    profile.spent = profile.spent.max(given(&applet));
                    Ok((piece, applet))
                })
                .collect::<Result<Vec<(Piece, Applet)>>>()?;
            if db.spend(tablet, (spent, profile.spent))? {
                break made;
            }
        };
        let reply = told(&made);
        let (pieces, applets): (Vec<Piece>, Vec<Applet>) =
            made.into_iter().unzip();
        let answer = Answer {
            context: Hash::of(id.bytes()),
            label: TITLE.into(),
            applets,
            reply,
        };
        let mut doc = blank();
        let edit = deliver(&doc, answer).context("It cannot be offered.")?;
        doc.apply(&edit)?;
        Ok(Self {
            names: pieces.iter().map(named).collect(),
            doc,
        })
    }
}

impl Named {
    /// All that `profile` has of its own.
    pub(crate) fn all(profile: &Profile) -> Vec<Self> {
        let presets = profile
            .presets
            .iter()
            .map(|preset| config::Part::Preset(preset.id));
        let panels = profile
            .layouts
            .iter()
            .map(|layout| config::Part::Layout(layout.root));
        let pages = (!profile.pages.is_empty()).then_some(config::Part::Pages);
        let jobs = profile
            .routines
            .iter()
            .map(|routine| config::Part::Routine(routine.id));
        presets
            .chain(panels)
            .chain(pages)
            .chain(jobs)
            .filter_map(|part| Self::of(profile.piece(part)))
            .collect()
    }

    fn of(piece: Piece) -> Option<Self> {
        let (kind, id) = match &piece {
            Piece::Layout(root, _) => (
                "Panels",
                format!("panels-{}", root.name().to_lowercase()),
            ),
            Piece::Preset(id, _) => ("Preset", format!("preset-{id}")),
            Piece::Routine(id, _) => ("Job", format!("job-{id}")),
            Piece::Pages(_) => ("Pages", "pages".into()),
            _ => return None,
        };
        Some(Self {
            name: named(&piece),
            piece,
            kind,
            id,
        })
    }

    /// It with nothing of the library and the tablet it is from: the id it
    /// has there, and, if it is a job, the session it answers in.
    pub(crate) fn loose(&self) -> Piece {
        match self.piece.clone() {
            Piece::Routine(_, Some(routine)) => {
                let routine = Routine {
                    session: DocID::new([0; 16]),
                    on: None,
                    id: 0,
                    ..routine
                };
                Piece::Routine(0, Some(routine))
            },
            Piece::Preset(_, Some(preset)) => {
                Piece::Preset(0, Some(Preset { id: 0, ..preset }))
            },
            piece => piece,
        }
    }
}

/// `piece` as `profile` can have it beside all it has, for the tablet and the
/// session of `asker`.
fn taken(
    profile: &Profile,
    piece: &Piece,
    asker: (DeviceID, DocID),
) -> Result<Piece> {
    let piece = match piece {
        Piece::Routine(_, Some(routine)) => {
            let routine = agenda::taken(profile, routine, asker)?;
            Piece::Routine(routine.id, Some(routine))
        },
        piece => layout::taken(profile, piece)?,
    };
    ensure!(
        !profile.says(&piece),
        "{}: it is so already.",
        piece.name()
    );
    Ok(piece)
}

/// The bubble that has a tablet set as `profile` says be set as `piece` does.
fn bubble(profile: &Profile, piece: &Piece) -> Result<Applet> {
    let state = |label: &str, piece: Piece| State {
        says: vec![Value::Config(piece)],
        label: label.into(),
    };
    let word = match piece {
        Piece::Layout(..) => "Use",
        _ => "Add",
    };
    let control = Control {
        states: vec![
            state(UNDO, profile.piece(piece.part())),
            state(word, piece.clone()),
        ],
        label: named(piece),
        look: Look::Button,
    };
    let applet = Applet {
        parts: vec![Part::Control(control.clone())],
        own: Vec::new(),
    };
    let now =
        |value: &Value| value.now(|_| None, |part| Some(profile.piece(part)));
    let things = Things {
        alone: true,
        ..things(&[&applet], (&now, &|_| None))
    };
    let applet = Applet {
        parts: formed(control, None, &things),
        ..applet
    };
    let whole = unshown(&applet, &things).is_empty();
    ensure!(whole, "It cannot be shown whole.");
    Ok(applet)
}

/// What `piece` is called: by whoever named it, or else in Settings.
fn named(piece: &Piece) -> String {
    match piece.called() {
        Some(called) => called.into(),
        None => piece.name(),
    }
}

/// What the bubbles of `made` do not say: all that a job asks, as it is
/// written, and what it is that one shows by sight alone.
fn told(made: &[(Piece, Applet)]) -> Reply {
    let seen = |applet: &Applet| {
        applet
            .controls()
            .iter()
            .any(|control| control.look == Look::Choice)
    };
    let (source, blocks) = made
        .iter()
        .filter_map(|(piece, applet)| match piece {
            Piece::Routine(_, Some(Routine { words, .. })) => {
                let block = Block::Code {
                    text: words.clone(),
                    lang: String::new(),
                };
                Some((fenced(words), block))
            },
            piece if seen(applet) => {
                let name = named(piece);
                let block = Block::Para(vec![Inline::Text(name.clone())]);
                Some((format!("{name}\n\n"), block))
            },
            _ => None,
        })
        .unzip();
    Reply { blocks, source }
}

/// `words` as code in Markdown, whatever is in them.
fn fenced(words: &str) -> String {
    let longest = words
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{words}\n{fence}\n\n")
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;
    use std::path::Path;

    use stepanova_core::bundle::Bundle;
    use stepanova_core::bundle::Front;
    use stepanova_core::codec::seal;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::meta::Root;
    use stepanova_core::panels::standard;
    use stepanova_core::profile::Layout;
    use stepanova_core::routine::DAILY;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;
    use stepanova_core::session::Params;
    use stepanova_core::shelves::Filter;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::version;
    use tempfile::tempdir;

    use crate::Service;
    use crate::bubble::test::DEVICE;
    use crate::bubble::test::served;
    use crate::bubble::test::set_so;
    use crate::catalog::list;
    use crate::export::Target;
    use crate::export::Wanted;
    use crate::folder::OBJECTS;
    use crate::import::Filed;
    use crate::import::import;

    /// The session that the job of [`set`] answers in, and the tablet it is
    /// for.
    const SESSION: DocID = DocID::new([7; 16]);
    const AFAR: DeviceID = DeviceID::new([8; 16]);

    /// How a tablet is set that has one of each part that a file may have.
    pub(crate) fn set() -> Profile {
        let page = Page::Upright(Shelves::Section(Section {
            filter: Filter::Tag("rivers".into()),
            title: "Rivers".into(),
            ..Section::default()
        }));
        let preset = Preset {
            panels: standard(Root::Canvas),
            name: "Field sketching".into(),
            id: 3,
        };
        let job = Routine {
            words: "What is new?\n````\nNot a fence.".into(),
            hours: Hours::Every(60, 540, 1_020),
            zone: "Europe/Paris".into(),
            title: "The news".into(),
            days: Days::Week(DAILY),
            params: Params::default(),
            on: Some(AFAR),
            session: SESSION,
            id: 5,
        };
        let layout = Layout {
            panels: vec![standard(Root::Canvas).remove(0)],
            root: Root::Pdf,
        };
        Profile {
            layouts: vec![layout],
            presets: vec![preset],
            routines: vec![job],
            pages: vec![page],
            ..Profile::default()
        }
    }

    /// Each of those parts.
    fn pieces() -> Vec<Piece> {
        let mut set = set();
        let layout = set.layouts.remove(0);
        vec![
            Piece::Layout(layout.root, Some(layout.panels)),
            Piece::Routine(5, set.routines.pop()),
            Piece::Preset(3, set.presets.pop()),
            Piece::Pages(set.pages),
        ]
    }

    /// Takes a file of `pieces` into the library in `dir`.
    fn taken_in(dir: &Path, pieces: Vec<Piece>) -> Result<Vec<Filed>> {
        let bundle = seal(&Bundle {
            files: Vec::new(),
            docs: Vec::new(),
            pieces,
        });
        let file = dir.join("it.stepanova");
        let front = Front::of(&bundle).written();
        fs::write(&file, [front, bundle].concat()).unwrap();
        import(dir, &file, "")
    }

    /// The first turn of the session `doc` in the library in `dir`.
    fn turn(dir: &Path, doc: DocID) -> Vec<Body> {
        let db = Db::held(dir).unwrap();
        let objects = Objects::beside(&dir.join(OBJECTS));
        let (head, _) = db.head(doc).unwrap().unwrap();
        let doc = version::doc(&objects, &head).unwrap();
        doc.kids(doc.kids(GlyphID::ROOT)[0])
            .iter()
            .filter_map(|id| doc.body(*id).cloned())
            .collect()
    }

    #[test]
    fn what_a_file_brings_waits_for_a_tap_beside_what_is_there() {
        let (dir, service, _) = served();
        let mut now = Profile {
            presets: set().presets,
            ..Profile::default()
        };
        set_so(&service, &now);
        let came = taken_in(dir.path(), pieces()).unwrap();
        let [filed] = &came[..] else {
            panic!("one session");
        };
        let names = [
            "PDF panels",
            "The news",
            "Field sketching (2)",
            "Library pages",
        ];
        assert_eq!(
            (&*filed.title, &filed.offers[..]),
            (TITLE, &names.map(String::from)[..])
        );
        let turn = turn(dir.path(), filed.doc);
        turn.iter()
            .filter_map(|body| match body {
                Body::Applet(applet) => Some(applet.controls()),
                _ => None,
            })
            .for_each(|controls| {
                let [was, is] = &controls[0].states[..] else {
                    panic!("two ways");
                };
                let [Value::Config(was), Value::Config(is)] =
                    [&was.says[0], &is.says[0]]
                else {
                    panic!("of how it is set");
                };
                assert!(now.says(was), "until it is tapped");
                now.put(is.clone());
            });
        let job = &now.routines[0];
        assert_eq!((job.on, job.session), (Some(DEVICE), filed.doc));
        assert_eq!(job.zone, "Europe/Paris");
        let Body::Reply(reply) = &turn[0] else {
            panic!("no words");
        };
        let told = format!("PDF panels\n{}", job.words);
        assert_eq!(reply.plain().trim_end(), told);
        assert_eq!(now.presets[0], set().presets[0], "still there");
        let ids = [now.presets[1].id, job.id];
        assert!(ids[0] != ids[1] && ids.iter().all(|id| id % 2 == 0));
        assert_eq!(now.layouts, set().layouts);
        assert!(now.pages.len() > 1 && now.pages.ends_with(&set().pages));
        set_so(&service, &now);
        let again = taken_in(dir.path(), vec![pieces().remove(3)]);
        assert!(again.is_err(), "it has these pages");
    }

    #[test]
    fn each_part_has_a_file_that_another_library_can_take() {
        let (from, service, _) = served();
        set_so(&service, &set());
        let lines = list(from.path(), "", false).unwrap();
        let told = [
            (
                "preset-3    Preset  Field sketching",
                "field sketching",
            ),
            ("panels-pdf  Panels  PDF panels", "panels-pdf"),
            (
                "pages       Pages   Library pages",
                "library pages",
            ),
            ("job-5       Job     The news", "job-5"),
        ];
        let last = &lines[lines.len() - told.len()..];
        assert_eq!(last, told.map(|(line, _)| line));
        let out = from.path().join("out.stepanova");
        let wanted = |words: &str, target| Wanted {
            out: Some(out.clone()),
            words: words.into(),
            hidden: false,
            linked: false,
            all: false,
            target,
        };
        let refused = wanted("field sketching", Target::Pdf)
            .export(from.path(), &mut Vec::new())
            .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("--to stepanova")
        );
        told.map(|(_, words)| words)
            .into_iter()
            .for_each(|words| {
                wanted(words, Target::Stepanova)
                    .export(from.path(), &mut Vec::new())
                    .unwrap();
                let bytes = fs::read(&out).unwrap();
                let holds = |id: &[u8]| {
                    bytes
                        .windows(id.len())
                        .any(|held| held == id)
                };
                assert!(!holds(SESSION.bytes()) && !holds(AFAR.bytes()));
                let (to, ..) = served();
                let came = import(to.path(), &out, "").unwrap();
                assert_eq!((came.len(), came[0].offers.len()), (1, 1));
            });
    }

    #[test]
    fn what_has_no_tablet_or_could_not_be_is_not_offered() {
        let bare = tempdir().unwrap();
        drop(Service::open(bare.path()).unwrap());
        let why = taken_in(bare.path(), pieces()).unwrap_err();
        assert!(
            format!("{why:#}").contains("Pair a tablet"),
            "{why:#}"
        );
        let job = |change: &dyn Fn(&mut Routine)| {
            let mut job = set().routines.remove(0);
            change(&mut job);
            Piece::Routine(5, Some(job))
        };
        let mut strange = set().presets.remove(0);
        strange.panels[0].items.push(9_999);
        let (dir, ..) = served();
        [
            job(&|job| job.words = " \u{200b}".into()),
            job(&|job| job.zone = "../../etc".into()),
            job(&|job| job.hours = Hours::Every(1, 0, 1_439)),
            job(&|job| job.hours = Hours::At(vec![1_440])),
            job(&|job| job.days = Days::Month(0)),
            Piece::Preset(3, Some(strange)),
            Piece::Layout(Root::Session, Some(standard(Root::Canvas))),
            Piece::Pages(Vec::new()),
            Piece::Idle(0),
        ]
        .into_iter()
        .for_each(|piece| {
            let pieces = vec![pieces().remove(0), piece];
            let came = taken_in(dir.path(), pieces);
            assert!(came.is_err(), "{came:?}");
        });
        let db = Db::held(dir.path()).unwrap();
        assert_eq!(db.docs().unwrap().len(), 2, "nothing came");
    }
}
