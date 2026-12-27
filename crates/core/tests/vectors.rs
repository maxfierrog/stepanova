//! Pinned encodings: one sample of every object kind, body, edit, request
//! and response, with the bytes and the BLAKE3 hash this revision writes for
//! it. A change to any encoder changes a sample, and must also bump `REVISION`
//! (with a converter, or a store reads list entry, for stores written before
//! it). So must a new reference to stored objects that an older build would
//! not keep, even when the bytes are unchanged. Samples are only ever added,
//! never re-blessed in place; one goes only with its encoder.
//!
//! What each says, as `Debug` tells it, is in `said.txt`, which is written
//! anew as names in the code change. A new sample is an old one with something
//! changed, listed in `added`; the test that misses it gives the lines to add.

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::iter;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Group;
use stepanova_core::applet::Label;
use stepanova_core::applet::Part;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::bundle::Bundle;
use stepanova_core::bundle::Packed;
use stepanova_core::codec::Decode;
use stepanova_core::codec::Encode;
use stepanova_core::codec::Object;
use stepanova_core::codec::REVISION;
use stepanova_core::codec::Reader;
use stepanova_core::codec::bytes;
use stepanova_core::codec::knows;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::config::Piece;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::portal::Buffer;
use stepanova_core::profile::Profile;
use stepanova_core::routine::Days;
use stepanova_core::routine::Hours;
use stepanova_core::routine::LAST;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Erased;
use stepanova_core::wire::Held;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Holdings;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Message;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

/* CONSTANTS */

/// The revision these samples were written at.
const PINNED: u32 = 33;

/// Each sample's name, encoding in hex and BLAKE3 hash, one per line.
const VECTORS: &str = include_str!("vectors.txt");
/// Each sample's name and what it says, one per line.
const SAID: &str = include_str!("said.txt");

/* IMPLEMENTATIONS */

/// The lines that pin the sample called `name` with these `bytes`: in
/// `vectors.txt`, and in `said.txt`.
fn pinned((name, bytes): &(&str, Vec<u8>)) -> [String; 2] {
    let hex: String = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let (says, _) = read(bytes).expect(name);
    [
        format!("{name} | {hex} | {}", Hash::of(bytes)),
        format!("{name} | {says}"),
    ]
}

/// What `bytes` say, whichever object they are, and what is written of that.
fn read(bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let read = match bytes.first()? {
        1 => said::<Tree>,
        2 => said::<Head>,
        3 => said::<Edit>,
        4 => said::<Meta>,
        5 => said::<Refs>,
        6 => said::<Profile>,
        7 => said::<Buffer>,
        8 => said::<Message>,
        9 => said::<Card>,
        10 => said::<Bundle>,
        _ => return None,
    };
    read(bytes)
}

fn said<T: Object + Debug>(bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let value = open::<T>(bytes).ok()?;
    Some((format!("{value:?}"), seal(&value)))
}

fn unhexed(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap())
        .collect()
}

/// The pinned samples' names and bytes.
fn samples() -> Vec<(&'static str, Vec<u8>)> {
    VECTORS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split(" | ");
            Some((fields.next()?, unhexed(fields.next()?)))
        })
        .collect()
}

/// What each glyph of `tree` is.
fn bodies(tree: Tree) -> Vec<Body> {
    let kids = tree
        .kids
        .into_iter()
        .flat_map(bodies);
    iter::once(tree.body)
        .chain(kids)
        .collect()
}

/// The pinned sample `of`, once `change` has changed it.
fn changed<T: Object>(of: &str, change: impl FnOnce(&mut T)) -> Vec<u8> {
    let samples = samples();
    let (_, bytes) = samples
        .iter()
        .find(|(name, _)| *name == of)
        .expect(of);
    let mut value = open(bytes).unwrap();
    change(&mut value);
    seal(&value)
}

/// Parts of every kind a bubble is composed of.
fn composed() -> [Part; 2] {
    let view = |facet: Option<Facet>, sight: Sight| {
        Part::Shows(View {
            which: vec![0],
            words: false,
            lines: 4,
            facet,
            sight,
        })
    };
    let label = Part::Label(Label {
        words: "Until now".into(),
        strong: false,
        quiet: true,
        size: 90,
    });
    let group = Group {
        parts: vec![
            view(Some(Facet::Time), Sight::Both),
            Part::Space(250),
            Part::Line,
            view(None, Sight::State(1)),
        ],
        place: Some(Place::Middle),
        along: Some(Place::End),
        widths: vec![0, 1, 1, 2],
        of: Some(1),
        across: true,
        boxed: true,
        size: 120,
        gap: 300,
        pad: 100,
    };
    [
        Part::Each(vec![Vec::new(), vec![label]]),
        Part::Group(group),
    ]
}

/// A hello that says all one can.
fn greeting() -> Hello {
    Hello {
        heard: Some(NewsID::new([6; 16])),
        source: "https://example.org/source".into(),
        device: DeviceID::new([7; 16]),
        version: "0123abc".into(),
        protocol: (10, 11),
        vaulted: Some(9),
        bare: true,
    }
}

/// The bubble there is, with a part of every kind.
fn bubble() -> Applet {
    let samples = samples();
    let bubble = samples
        .iter()
        .filter_map(|(_, bytes)| open(bytes).ok())
        .flat_map(bodies)
        .find_map(|body| match body {
            Body::Applet(applet) => Some(*applet),
            _ => None,
        });
    let mut bubble = bubble.unwrap();
    bubble.parts.extend(composed());
    bubble
}

/// Water, with Still in it, which holds one document and has two pages; and a
/// space that is gone.
fn housed() -> Spaces {
    let mut profile = Profile::default();
    let spaces = &mut profile.spaces;
    spaces.seat(1, "Water", HOME);
    spaces.seat(2, "Still", 1);
    spaces.seat(3, "Old", 2);
    spaces.file(DocID::new([5; 16]), 2);
    spaces.file(DocID::new([6; 16]), 3);
    spaces.remove(3);
    spaces.seat(HOME, "Everything", HOME);
    profile.divide(2, vec![Page::default(), Page::default()]);
    profile.spaces
}

/// A file of one note, called as the card there is, and the configuration of
/// a tablet's zone.
fn bundled() -> Bundle {
    let (_, card) = samples()
        .into_iter()
        .find(|(_, bytes)| bytes[0] == 9)
        .unwrap();
    let tree = Hash::new([4; 32]);
    let zone = Some("Europe/Rome".into());
    Bundle {
        docs: vec![Packed {
            card: open(&card).unwrap(),
            next: 300,
            tree,
        }],
        files: vec![(Hash::new([6; 32]), 1 << 20), (tree, 77)],
        pieces: vec![Piece::Zone(zone)],
    }
}

/// The samples made of older ones, by name.
fn added() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("bundle", seal(&bundled())),
        (
            "placed card",
            changed("entry card", |card: &mut Card| {
                card.place = "Math/algebra".into();
            }),
        ),
        (
            "news meta",
            changed("meta", |meta| {
                *meta = Meta::new("AIS".into(), Stamp(7));
                meta.news = true;
            }),
        ),
        (
            "request hello",
            seal(&Message::Request(Request::Hello(greeting()))),
        ),
        (
            "response hello",
            changed("response job 3", |message| {
                *message = Message::Response(Response::Hello(greeting()), None);
            }),
        ),
        (
            "response job 6",
            changed("response job 3", |message| {
                if let Message::Response(
                    Response::Job(JobState::Done(answer)),
                    _,
                ) = message
                {
                    answer.applets = vec![bubble()];
                }
            }),
        ),
        (
            "request holdings",
            seal(&Message::Request(Request::Holdings)),
        ),
        (
            "request erase",
            seal(&Message::Request(Request::Erase(Erased {
                doc: DocID::new([3; 16]),
                head: Hash::of(b"head"),
                whole: true,
            }))),
        ),
        (
            "response holdings",
            changed("response job 3", |message| {
                let held = Response::Holdings(holdings());
                *message = Message::Response(held, None);
            }),
        ),
        (
            "spaces profile",
            changed("routine profile", |profile: &mut Profile| {
                profile.spaces = housed();
            }),
        ),
        (
            "spaces shelved",
            changed("spaces profile", |profile: &mut Profile| {
                profile.pages =
                    vec![Page::upright(Shelves::Section(Section {
                        title: "Spaces".into(),
                        filter: Filter::Spaces,
                        ..Section::default()
                    }))];
            }),
        ),
        (
            "named profile",
            changed("spaces shelved", |profile: &mut Profile| {
                let [page] = &mut profile.pages[..] else {
                    panic!("one page");
                };
                page.name = "Places".into();
            }),
        ),
        (
            "spaces tree",
            changed("configuring tree", |tree: &mut Tree| {
                if let Body::Applet(applet) = &mut tree.body {
                    let spaces = Piece::Spaces(housed());
                    let values = vec![Value::Config(spaces)];
                    applet
                        .parts
                        .push(Part::While(values, Vec::new()));
                }
            }),
        ),
        (
            "routine profile 2",
            changed("routine profile", |profile: &mut Profile| {
                let routine = &mut profile.routines[0];
                routine.zone = "America/New_York".into();
                routine.hours = Hours::Every(45, 585, 1_020);
                routine.days = Days::Month(LAST | 1);
            }),
        ),
        (
            "composed tree",
            changed("configuring tree", |tree: &mut Tree| {
                if let Body::Applet(applet) = &mut tree.body {
                    applet.parts.extend(composed());
                }
            }),
        ),
    ]
}

/// What a server holds: a document deleted, and one with old versions.
fn holdings() -> Holdings {
    let held = Held {
        title: "On Rivers".into(),
        doc: DocID::new([3; 16]),
        head: Hash::of(b"head"),
        time: Some(Stamp(7)),
        root: Root::Pdf,
        bytes: 220,
        count: 3,
    };
    Holdings {
        old: vec![Held {
            time: None,
            ..held.clone()
        }],
        deleted: vec![held],
        size: 25_000,
        library: 1_000,
        used: 4_100,
        past: 220,
        gone: 220,
    }
}

/// Which kinds of `T` there are, and which of them `samples` hold, by tag.
fn kinds<T: Encode + Decode>(samples: &[T]) -> [BTreeSet<u64>; 2] {
    let tag = |value| {
        Reader::new(&bytes(value))
            .uint()
            .unwrap()
    };
    [
        (0..64)
            .filter(|tag| knows::<T>(*tag))
            .collect(),
        samples.iter().map(tag).collect(),
    ]
}

#[test]
fn every_sample_reads_and_is_written_as_pinned() {
    let files = [VECTORS, SAID].map(|file| {
        file.lines()
            .filter(|line| !line.starts_with('#'))
            .collect::<Vec<&str>>()
    });
    let samples = samples();
    assert_eq!(samples.len(), files[1].len(), "one line in each");
    let odd: Vec<String> = samples
        .iter()
        .chain(&added())
        .flat_map(|sample| {
            pinned(sample)
                .into_iter()
                .zip(&files)
        })
        .filter(|(line, file)| !file.contains(&&**line))
        .map(|(line, _)| line)
        .collect();
    assert!(
        odd.is_empty(),
        "not pinned so:\n{}",
        odd.join("\n")
    );
    samples
        .iter()
        .for_each(|(name, bytes)| {
            let (_, again) = read(bytes).unwrap();
            assert_eq!(again, *bytes, "{name} is written so");
        });
}

#[test]
fn every_request_and_response_has_a_sample() {
    let messages = samples()
        .into_iter()
        .filter_map(|(_, bytes)| open(&bytes).ok());
    let (mut requests, mut responses) = (Vec::new(), Vec::new());
    messages.for_each(|message| match message {
        Message::Response(response, _) => responses.push(response),
        Message::Request(request) => requests.push(request),
    });
    let [known, pinned] = kinds::<Request>(&requests);
    assert_eq!(known, pinned, "requests");
    let [known, pinned] = kinds::<Response>(&responses);
    assert_eq!(known, pinned, "responses");
}

#[test]
fn every_kind_of_glyph_has_a_sample() {
    let trees = samples()
        .into_iter()
        .filter_map(|(_, bytes)| open(&bytes).ok());
    let bodies: Vec<Body> = trees.flat_map(bodies).collect();
    let [known, pinned] = kinds::<Body>(&bodies);
    assert_eq!(known, pinned);
}

#[test]
fn the_sample_reply_reads_as_pinned_for_highlights() {
    let samples = samples();
    let trees = samples
        .iter()
        .filter_map(|(_, bytes)| open(bytes).ok());
    let plain: Vec<String> = trees
        .flat_map(bodies)
        .filter_map(|body| match body {
            Body::Reply(reply) => Some(reply.plain()),
            _ => None,
        })
        .collect();
    assert!(plain.contains(&"Answer\nIt is \u{fffc}, roughly.\n".into()));
}

#[test]
fn the_revision_is_the_one_the_vectors_pin() {
    assert_eq!(
        REVISION, PINNED,
        "a revision bump adds vectors for it, and READS in the device store"
    );
}

#[test]
fn the_revision_is_the_one_documented() {
    let format = include_str!("../../../docs/format.md");
    [
        format!("`codec::REVISION` is {REVISION}."),
        format!("At revision {REVISION}:"),
        format!("| {REVISION}       | "),
    ]
    .iter()
    .for_each(|said| assert!(format.contains(said), "{said}"));
}
