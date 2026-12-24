//! # Upgrade Module
//!
//! What older builds left, opened by this one: the stores of two tablets,
//! and of their server, each as the build that wrote a revision left it, in
//! `older`, a file named by its revision. In each the first tablet has
//! things to tell, the second and the server have changed since, and
//! nothing of it may be lost or undone. A revision that goes onto a tablet
//! gets such a file before the next one is begun: `PUT_AWAY=1 cargo test
//! this_build` writes it.
//!
//! A file holds the files of the folders one after another, each after a
//! line with its path and its length.

use super::*;

use std::cell::Cell;
use std::sync::LazyLock;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Look;
use stepanova_core::applet::Part;
use stepanova_core::applet::State;
use stepanova_core::applet::Value;
use stepanova_core::backdrop::Again;
use stepanova_core::backdrop::Backdrop;
use stepanova_core::codec::REVISION;
use stepanova_core::config::Piece;
use stepanova_core::geom::Sp;
use stepanova_core::meta::Home;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::routine::DAILY;
use stepanova_core::routine::Days;
use stepanova_core::routine::Hours;
use stepanova_core::routine::Routine;
use stepanova_core::session;
use stepanova_core::session::Answer;
use stepanova_core::session::Params;
use stepanova_core::session::Reply;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::wire::JobState;

use crate::store::docs::READS;
use crate::sync::test::agent;
use crate::sync::test::answering;
use crate::sync::test::asking;
use crate::sync::test::until;

/// What is not kept of a folder: what a build makes again by itself, and the
/// server's key.
const LEAVES: [&str; 5] = [
    "LOCK",
    "reserve",
    "server.db-shm",
    "tls.der",
    "tls.key",
];
/// The documents both tablets have in the end.
const LEFT: [&str; 8] = [
    "Asked",
    "Edited since",
    "Hidden",
    "Named",
    "Never sent",
    "New title",
    "Plain",
    "Unloaded",
];
/// The documents that hold what came with revision 30, which older stores
/// do not have.
const NOVEL: [&str; 2] = ["Briefed", "Weekly"];
/// A drawing, in a note and in an answer.
const DRAWN: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                     viewBox=\"0 0 60 10\"><path d=\"M0 4H60V6H0Z\" \
                     fill=\"#808080\"/></svg>";

/// Where the files are.
fn shelf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/sync/older")
}

/// The revisions there is a file of, and what each holds.
fn older() -> Vec<(u32, Vec<u8>)> {
    fs::read_dir(shelf())
        .unwrap()
        .map(Result::unwrap)
        .map(|file| {
            let name = file.file_name();
            let revision = name
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            (revision, fs::read(file.path()).unwrap())
        })
        .collect()
}

/// Writes the files `bundle` holds under `root`.
fn unpacked(bundle: &[u8], root: &Path) {
    let mut rest = bundle;
    while let Some(end) = rest
        .iter()
        .position(|byte| *byte == b'\n')
    {
        let line = str::from_utf8(&rest[..end]).unwrap();
        let (path, length) = line.rsplit_once(' ').unwrap();
        let path = root.join(path);
        let (file, after) = rest[end + 1..].split_at(length.parse().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
        rest = after;
    }
}

/// The files under `folder`, which is in `root`, as a file of `older` has
/// them.
fn packed(folder: &Path, root: &Path) -> Vec<u8> {
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            !LEAVES
                .iter()
                .any(|leaf| path.ends_with(leaf))
        })
        .collect();
    entries.sort();
    entries
        .into_iter()
        .flat_map(|path| {
            if path.is_dir() {
                return packed(&path, root);
            }
            let held = fs::read(&path).unwrap();
            let named = path
                .strip_prefix(root)
                .unwrap()
                .display();
            let line = format!("{named} {}\n", held.len());
            [line.into_bytes(), held].concat()
        })
        .collect()
}

/// Has two tablets and a server in `root` live through what every file of
/// `older` holds.
fn filled(root: &Path) {
    let (_service, base) = agent(root, answering("It is **so**."));
    let [one, two] =
        ["one", "two"].map(|name| Tablet::new(&root.join(name), &base));
    [
        "Deleted on one",
        "Deleted on two",
        "Hidden",
        "Named",
        "Old title",
        "Plain",
        "Unloaded",
    ]
    .into_iter()
    .for_each(|title| {
        one.note(title, title.as_bytes());
    });
    let had = titled(&one);
    let doc = |title: &str| had[title].0;
    one.mint(doc("Named"), "Version 1");
    [
        Change::Fact(Fact::Authors(vec!["Ann Writer".into()])),
        Change::Fact(Fact::Hidden(true)),
        Change::Fact(Fact::Locked(true)),
    ]
    .into_iter()
    .for_each(|change| one.change(doc("Hidden"), change));
    let mut note = Doc::new(Body::Canvas);
    let edited = fresh();
    let begun = Task::Create {
        meta: Meta::new("Edited since".into(), Stamp(1)),
        written: Written::of(&note, 0),
        doc: edited,
    };
    one.tasks.send(begun).unwrap();
    inked(&one, (edited, 1), &mut note);
    let written = Task::Checkpoint {
        written: Written::of(&note, 1),
        doc: edited,
    };
    one.tasks.send(written).unwrap();
    let briefed = novel(&one);
    let (asked, _) = asking(&one.tasks);
    one.title(asked.doc, "Asked");
    until(|| answered(&one).then_some(()));
    one.unload(doc("Unloaded"));
    assert!(one.synced());
    two.sync();
    two.delete(doc("Deleted on two"));
    two.title(doc("Old title"), "New title");
    assert!(two.synced());
    one.delete(doc("Deleted on one"));
    inked(&one, (edited, 2), &mut note);
    one.note("Never sent", b"never");
    let mut set = Profile::default();
    set.settings.answers = Size::Large;
    set.zone = "Europe/Oslo".into();
    set.uses.insert(edited, 1);
    set.presets.push(Preset {
        panels: vec![Docked {
            items: vec![1, 2],
            place: Some(500),
            edge: 3,
        }],
        name: "Mine".into(),
        id: 1,
    });
    set.routines.push(Routine {
        on: Some(one.mirror.device),
        params: Params::default(),
        hours: Hours::At(vec![7 * 60]),
        zone: String::new(),
        title: "News".into(),
        words: "What is new?".into(),
        session: briefed,
        days: Days::Week(DAILY),
        id: 2,
    });
    set.spent = 2;
    one.tasks
        .send(Task::Profile(set))
        .unwrap();
    [one, two]
        .into_iter()
        .for_each(|tablet| drop(tablet.settled()));
}

/// Has `tablet` hold a template on printed paper, "Weekly", and a session a
/// scheduled job answered in, "Briefed", with a drawing and an interactive
/// bubble, a tap on which is in its journal alone: the session.
fn novel(tablet: &Tablet) -> DocID {
    let bytes = DRAWN.as_bytes().to_vec();
    let drawing = ask(&tablet.tasks, |reply| Task::Put { reply, bytes });
    let drawing = drawing.unwrap().unwrap();
    let create = |doc, title: &str, held: &Doc| {
        let mut meta = Meta::new(title.into(), Stamp(1));
        meta.hidden = held.tree().body == Body::Canvas;
        if meta.hidden {
            meta.work.tags = vec!["Template".into()];
        }
        let written = Written::of(held, 0);
        let task = Task::Create { written, meta, doc };
        tablet.tasks.send(task).unwrap();
    };
    let paper = Backdrop {
        again: Again::Below,
        source: drawing,
        drawing,
    };
    let mut weekly = Doc::new(Body::Canvas);
    let printed = Tree::leaf(GlyphID(1), Body::Backdrop(paper));
    let printed = Edit::insert(GlyphID::ROOT, 0, printed);
    weekly.apply(&printed).unwrap();
    create(fresh(), "Weekly", &weekly);
    let state = |label: &str, own, size| State {
        says: vec![
            Value::Own(0, own),
            Value::Config(Piece::Answers(size)),
        ],
        label: label.into(),
    };
    let control = Control {
        states: vec![
            state("Small", 0, Size::Small),
            state("Large", 1, Size::Large),
        ],
        label: "Answers".into(),
        look: Look::Choice,
    };
    let applet = Applet {
        parts: vec![Part::Control(control)],
        own: vec![0],
    };
    let figure = Figure {
        object: drawing,
        height: Sp(100),
        width: Sp(600),
    };
    let answer = Answer {
        reply: Reply {
            blocks: vec![Block::Image(figure)],
            source: "A drawing.".into(),
        },
        applets: vec![applet.clone()],
        label: "model".into(),
        context: drawing,
    };
    let mut briefed = session::new(Sp(1 << 24));
    let given = session::deliver(&briefed, answer).unwrap();
    briefed.apply(&given).unwrap();
    let doc = fresh();
    create(doc, "Briefed", &briefed);
    let tapped = Edit::Set {
        body: Body::Applet(Box::new(applet.put(&[Value::Own(0, 1)]))),
        id: bubble(&briefed),
    };
    briefed.apply(&tapped).unwrap();
    let tapped = Task::Journal {
        edit: tapped,
        seq: 1,
        doc,
    };
    tablet.tasks.send(tapped).unwrap();
    doc
}

/// The interactive bubble in session `doc`.
fn bubble(doc: &Doc) -> GlyphID {
    doc.kids(GlyphID::ROOT)
        .iter()
        .flat_map(|turn| doc.kids(*turn))
        .copied()
        .find(|id| matches!(doc.body(*id), Some(Body::Applet(_))))
        .unwrap()
}

/// What [`filled`] leaves, as a file of `older` holds it.
fn left() -> Vec<u8> {
    static LEFT: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let dir = tempdir().unwrap();
        filled(dir.path());
        packed(dir.path(), dir.path())
    });
    LEFT.clone()
}

/// Writes a stroke in note `doc` of `tablet`, which holds `note`, as record
/// `seq` of its journal.
fn inked(tablet: &Tablet, (doc, seq): (DocID, u64), note: &mut Doc) {
    let at = note.kids(GlyphID::ROOT).len() as u32;
    let ink = Body::Stroke(stroke(100 * seq as i32));
    let edit = Edit::insert(
        GlyphID::ROOT,
        at,
        Tree::leaf(GlyphID(note.next()), ink),
    );
    note.apply(&edit).unwrap();
    tablet
        .tasks
        .send(Task::Journal { edit, doc, seq })
        .unwrap();
}

/// Whether a pass of `tablet` brings the answer to a question.
fn answered(tablet: &Tablet) -> bool {
    let passed = tablet
        .mirror
        .pass(Command::Sync, &mut Pace::default());
    passed.unwrap();
    tablet
        .heard
        .try_iter()
        .any(|told| {
            matches!(
                told,
                Report::News(News::Answered(_, JobState::Done(_)))
            )
        })
}

/// Does `work` on the server and the two tablets of every older revision,
/// and of this one, as this build opens them.
fn upgraded(work: impl Fn(&Far, [&Tablet; 2])) {
    older()
        .into_iter()
        .chain([(REVISION, left())])
        .for_each(|(revision, bundle)| {
            println!("revision {revision}");
            let dir = tempdir().unwrap();
            unpacked(&bundle, dir.path());
            let far = Far::new(&dir.path().join("server"));
            let [one, two] = ["one", "two"]
                .map(|name| Tablet::new(&dir.path().join(name), &far.address));
            [&one, &two]
                .into_iter()
                .for_each(|tablet| {
                    tablet
                        .tasks
                        .send(Task::Snapshot)
                        .unwrap()
                });
            work(&far, [&one, &two]);
        });
}

/// What `tablet` has, by title.
fn titled(tablet: &Tablet) -> BTreeMap<String, (DocID, Meta)> {
    tablet
        .docs()
        .into_iter()
        .map(|(doc, meta)| (meta.title.clone(), (doc, meta)))
        .collect()
}

/// The titles of what `tablet` has, but for [`NOVEL`].
fn titles(tablet: &Tablet) -> Vec<String> {
    titled(tablet)
        .into_keys()
        .filter(|title| !NOVEL.contains(&title.as_str()))
        .collect()
}

/// What the document titled `title` on `tablet` holds.
fn content(tablet: &Tablet, title: &str) -> Doc {
    let (doc, _) = titled(tablet)[title];
    let held = load(&tablet.tasks, doc).doc;
    tablet.shut(doc);
    held
}

fn profile(tablet: &Tablet) -> Profile {
    ask(&tablet.tasks, Task::Footprint).unwrap();
    open(&fs::read(tablet.root.join("profile")).unwrap()).unwrap()
}

#[test]
fn this_build_leaves_what_the_kept_ones_hold() {
    let left = left();
    assert!(left.len() > 10_000);
    if env::var_os("PUT_AWAY").is_some() {
        fs::write(shelf().join(REVISION.to_string()), left).unwrap();
    }
}

#[test]
fn a_store_of_the_last_revision_before_this_is_kept() {
    let kept: Vec<u32> = older()
        .into_iter()
        .map(|(revision, _)| revision)
        .collect();
    assert!(kept.contains(READS.end()), "{kept:?}");
}

#[test]
fn an_older_store_opens_with_all_that_was_written_in_it() {
    upgraded(|_, [one, two]| {
        let had = titled(one);
        let first = [
            "Asked",
            "Deleted on two",
            "Edited since",
            "Hidden",
            "Named",
            "Never sent",
            "Old title",
            "Plain",
            "Unloaded",
        ];
        assert_eq!(titles(one), first, "before either has synced");
        assert!(titles(two).contains(&"Deleted on one".to_owned()));
        let edited = content(one, "Edited since");
        let strokes = edited.kids(GlyphID::ROOT);
        assert_eq!(strokes.len(), 2, "one is in its journal alone");
        assert_eq!(had["Named"].1.mints[0].message, "Version 1");
        let hidden = &had["Hidden"].1;
        assert!(hidden.hidden && hidden.locked);
        assert_eq!(hidden.by(), ["Ann Writer"]);
        assert_eq!(had["Unloaded"].1.home, Home::Server);
        let profile = profile(one);
        assert_eq!(profile.zone, "Europe/Oslo");
        assert_eq!(profile.settings.answers, Size::Large);
        let asked = content(one, "Asked");
        let last = asked.kids(GlyphID::ROOT)[0];
        assert!(matches!(
            asked.turn(last),
            Some(Turn::Ask(Stage::Pending { .. }))
        ));
    });
}

#[test]
fn what_came_with_the_last_revisions_is_read_in_this_one() {
    let read = Cell::new(0);
    upgraded(|_, [one, _]| {
        if !titled(one).contains_key("Briefed") {
            return;
        }
        read.set(read.get() + 1);
        let profile = profile(one);
        assert_eq!(profile.presets[0].name, "Mine");
        assert_eq!(profile.uses.len(), 1);
        let job = &profile.routines[0];
        assert_eq!(
            (&*job.title, job.on),
            ("News", Some(one.mirror.device))
        );
        let briefed = content(one, "Briefed");
        assert_eq!(titled(one)["Briefed"].0, job.session);
        let Some(Body::Applet(applet)) = briefed.body(bubble(&briefed)) else {
            panic!("a bubble");
        };
        assert_eq!(
            applet.own,
            [1],
            "tapped, which is in the journal alone"
        );
        let weekly = content(one, "Weekly");
        let paper = weekly.body(weekly.kids(GlyphID::ROOT)[0]);
        let Some(Body::Backdrop(paper)) = paper else {
            panic!("printed paper");
        };
        assert_eq!(paper.again, Again::Below);
    });
    assert!(
        read.get() > 1,
        "in the last one kept, and in this"
    );
}

#[test]
fn a_question_an_older_build_asked_is_answered_in_this_one() {
    upgraded(|_, [one, _]| assert!(answered(one)));
}

#[test]
fn older_tablets_come_to_agree_whichever_syncs_first() {
    [false, true]
        .into_iter()
        .for_each(|turned| {
            upgraded(|far, [one, two]| {
                let mut order = [one, two, one, two];
                order.rotate_left(usize::from(turned));
                order
                    .into_iter()
                    .for_each(|tablet| drop(tablet.sync()));
                [one, two]
                    .into_iter()
                    .for_each(|tablet| {
                        assert_eq!(titles(tablet), LEFT);
                        assert!(tablet.synced(), "nothing is stuck");
                        assert_eq!(tablet.owes(), []);
                        same(tablet, far);
                    });
                one.want(titled(one)["Unloaded"].0);
                assert!(one.synced());
                titled(one)
                    .into_keys()
                    .for_each(|title| {
                        let [here, there] = [one, two]
                            .map(|tablet| content(tablet, &title).tree());
                        assert_eq!(here, there, "{title}");
                    });
                let line = Line::Config(one.mirror.device);
                let (_, latest) = far
                    .latest(line)
                    .expect("a version");
                let kept = fs::read(object(&far.root, latest.tree)).unwrap();
                let kept: Profile = open(&kept).unwrap();
                assert_eq!(kept, profile(one), "how it is set is there");
                assert_eq!(kept.zone, "Europe/Oslo");
            });
        });
}
