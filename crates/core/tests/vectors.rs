//! Pinned encodings: one sample of every object kind, body, and edit, with
//! the bytes and the BLAKE3 hash this revision writes for it. A change to
//! any encoder changes a vector, and must also bump `REVISION` (with a
//! converter, or a store reads list entry, for stores written before it).
//! So must a new reference to stored objects that an older build would
//! not keep, even when the bytes are unchanged. Vectors are only ever
//! added, never re-blessed in place; one goes only with its encoder.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::Arc;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Look;
use stepanova_core::applet::Part;
use stepanova_core::applet::State;
use stepanova_core::applet::Value;
use stepanova_core::backdrop::Again;
use stepanova_core::backdrop::Backdrop;
use stepanova_core::codec::Ext;
use stepanova_core::codec::Object;
use stepanova_core::codec::REVISION;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::config::Piece;
use stepanova_core::digest::Print;
use stepanova_core::edit::Edit;
use stepanova_core::entry::Fact;
use stepanova_core::epub::BOOK;
use stepanova_core::epub::Epub;
use stepanova_core::epub::Setting;
use stepanova_core::geom::Place;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Arrange;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Brush;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Opaque;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Pdf;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Card;
use stepanova_core::meta::Home;
use stepanova_core::meta::Last;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::meta::Sent;
use stepanova_core::meta::Synced;
use stepanova_core::meta::Work;
use stepanova_core::path::Extractor;
use stepanova_core::path::Path;
use stepanova_core::path::Quote;
use stepanova_core::path::Selector;
use stepanova_core::path::Span;
use stepanova_core::portal::Buffer;
use stepanova_core::portal::Form;
use stepanova_core::portal::Origin;
use stepanova_core::portal::Portal;
use stepanova_core::portal::Stamped;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Hand;
use stepanova_core::profile::Lamp;
use stepanova_core::profile::Layout;
use stepanova_core::profile::Open;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Profile;
use stepanova_core::profile::Settings;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Figure;
use stepanova_core::richtext::Inline;
use stepanova_core::richtext::Unknown;
use stepanova_core::routine::Routine;
use stepanova_core::session::Cut;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Reply;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Tier;
use stepanova_core::session::Turn;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Refs;
use stepanova_core::version::Semver;
use stepanova_core::version::Stamp;

fn point(x: i64, y: i64) -> Point {
    Point::new(Sp(x), Sp(y))
}

fn stroke() -> Stroke {
    let brush = Brush {
        min: Sp(65_536),
        max: Sp(131_072),
        version: 1,
    };
    let spots = [
        Spot {
            at: point(0, 0),
            pressure: 100,
        },
        Spot {
            at: point(655_360, -327_680),
            pressure: 200,
        },
    ];
    Stroke::new(brush, Paint { tone: 0, color: 0 }, &spots).unwrap()
}

fn highlight() -> Highlight {
    let span = Span {
        quads: vec![(
            0,
            Rect {
                min: point(65_536, 131_072),
                max: point(655_360, 262_144),
            },
        )],
        extractor: Extractor {
            version: 1,
            engine: 1,
        },
        quote: Quote {
            before: "the ".into(),
            after: " of".into(),
            exact: "measure".into(),
        },
        from: 4,
        to: 11,
    };
    Highlight {
        paint: Paint { tone: 1, color: 0 },
        span,
    }
}

/// The sample reply: a heading, then a paragraph with a formula and
/// emphasis.
fn reply() -> Reply {
    let figure = Figure {
        object: Hash::of(b"svg"),
        height: Sp(40),
        width: Sp(90),
    };
    Reply {
        blocks: vec![
            Block::Heading {
                text: vec![Inline::Text("Answer".into())],
                level: 2,
            },
            Block::Para(vec![
                Inline::Text("It is ".into()),
                Inline::Math {
                    depth: Sp(8),
                    figure,
                },
                Inline::Emph(vec![Inline::Text(", roughly.".into())]),
            ]),
        ],
        source: "## Answer\n\nIt is $x$*, roughly.*".into(),
    }
}

/// A sample's name, its encoding, and what its kind's decoder and encoder
/// make of bytes.
type Sample = (
    &'static str,
    Vec<u8>,
    fn(&[u8]) -> Option<Vec<u8>>,
);

/// The sample `value`, called `name`, which must read back as it is.
fn sample<T>(name: &'static str, value: &T) -> Sample
where
    T: Object + PartialEq + Debug,
{
    let bytes = seal(value);
    assert_eq!(open::<T>(&bytes).as_ref(), Ok(value), "{name}");
    (name, bytes, |bytes| {
        Some(seal(&open::<T>(bytes).ok()?))
    })
}

fn samples() -> Vec<Sample> {
    let note = Tree {
        place: Place::IDENTITY,
        kids: vec![Tree::leaf(GlyphID(1), Body::Stroke(stroke()))],
        id: GlyphID::ROOT,
        body: Body::Canvas,
    };
    let page = Tree {
        place: Place::IDENTITY,
        kids: vec![Tree::leaf(
            GlyphID(2),
            Body::Highlight(highlight()),
        )],
        id: GlyphID::page(0),
        body: Body::Page,
    };
    let pdf = Tree {
        place: Place::IDENTITY,
        kids: vec![page],
        id: GlyphID::ROOT,
        body: Body::Pdf(Pdf {
            media: Hash::of(b"pdf"),
            arrange: Arrange::Column,
        }),
    };
    let arranged = |arrange| Tree {
        body: Body::Pdf(Pdf {
            media: Hash::of(b"pdf"),
            arrange,
        }),
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let placed = Tree {
        place: Place::new(2, 3, point(-40, 1 << 20)).unwrap(),
        ..Tree::leaf(GlyphID(1), Body::Stroke(stroke()))
    };
    let placed = Tree {
        kids: vec![placed],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let rect = Rect {
        min: point(0, 0),
        max: point(1 << 20, 1 << 19),
    };
    let snapped = Tree {
        kids: vec![Tree::leaf(GlyphID(3), Body::Stroke(stroke()))],
        ..Tree::leaf(GlyphID(2), Body::Snap)
    };
    let linked = Portal {
        origin: Origin {
            version: Stamped {
                number: Semver {
                    major: 0,
                    minor: 1,
                    patch: 0,
                },
                head: Hash::of(b"source head"),
            },
            cite: "Lecture notes".into(),
            path: Path {
                sel: Selector::Shape(Shape::Rect(rect)),
                chain: Vec::new(),
                doc: DocID::new([5; 16]),
            },
            when: Stamp(6),
        },
        mask: vec![Shape::Rect(rect)],
        taken: Print::new([7; 32]),
        form: Form::Region,
        linked: true,
    };
    let portal = Tree {
        place: Place::new(1, 2, point(100, 200)).unwrap(),
        kids: vec![
            snapped,
            Tree::leaf(GlyphID(4), Body::Stroke(stroke())),
        ],
        ..Tree::leaf(GlyphID(1), Body::Portal(Box::new(linked.clone())))
    };
    let portal = Tree {
        kids: vec![portal],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let raster = Raster {
        png: Hash::of(b"png"),
        height: Sp(200 * 65_536),
        width: Sp(300 * 65_536),
        px: (600, 400),
    };
    let rastered = Tree {
        kids: vec![Tree {
            kids: vec![Tree::leaf(GlyphID(3), Body::Raster(raster))],
            ..Tree::leaf(GlyphID(2), Body::Snap)
        }],
        ..Tree::leaf(GlyphID(1), Body::Portal(Box::new(linked)))
    };
    let words = Highlight {
        span: Span {
            quads: Vec::new(),
            ..highlight().span
        },
        ..highlight()
    };
    let mut quoted = rastered.clone();
    if let Body::Portal(portal) = &mut quoted.body {
        portal.origin.path = Path {
            chain: vec![GlyphID::page(0), GlyphID(2)],
            sel: Selector::Whole,
            ..portal.origin.path.clone()
        };
        portal.form = Form::Passage;
    }
    quoted.kids[0]
        .kids
        .push(Tree::leaf(GlyphID(4), Body::Highlight(words)));
    let quoted = Tree {
        kids: vec![quoted],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let buffer = Buffer {
        entries: vec![rastered.clone()],
    };
    let rastered = Tree {
        kids: vec![rastered],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let said = Span {
        extractor: Extractor {
            engine: BOOK,
            version: 1,
        },
        quads: Vec::new(),
        ..highlight().span
    };
    let epub = Tree {
        kids: vec![Tree::leaf(
            GlyphID(1),
            Body::Highlight(Highlight {
                span: said.clone(),
                ..highlight()
            }),
        )],
        ..Tree::leaf(
            GlyphID::ROOT,
            Body::Epub(Epub {
                media: Hash::of(b"epub"),
                setting: Setting {
                    leading: 2,
                    margin: 0,
                    size: 5,
                    face: 1,
                },
            }),
        )
    };
    let sizes = [Size::Small, Size::Large].map(|size| {
        let tag = Fact::Tag("Large".into(), size == Size::Large);
        State {
            says: vec![
                Value::Config(Piece::Answers(size)),
                Value::Entry(DocID::new([7; 16]), tag),
            ],
            label: format!("{size:?}"),
        }
    });
    let hints = [0, 1].map(|is| State {
        says: vec![Value::Own(0, is)],
        label: is.to_string(),
    });
    let sized = Part::Control(Control {
        states: sizes.into(),
        look: Look::Choice,
        label: "Size".into(),
    });
    let hinted = Part::Control(Control {
        states: hints.into(),
        look: Look::Switch,
        label: "Hint".into(),
    });
    let bubble = Tree::leaf(
        GlyphID(9),
        Body::Applet(Box::new(Applet {
            parts: vec![
                Part::Row(vec![sized, hinted]),
                Part::While(
                    vec![Value::Own(0, 1)],
                    vec![Part::Text(reply().blocks)],
                ),
            ],
            own: vec![1],
        })),
    );
    let docked = Docked {
        items: vec![1, 14],
        place: None,
        edge: 1,
    };
    let named = Preset {
        panels: vec![docked.clone()],
        name: "Reading".into(),
        id: 1,
    };
    let daily = Routine {
        session: DocID::new([7; 16]),
        words: "What is new?".into(),
        title: "Rivers".into(),
        params: Params::default(),
        times: vec![420],
        days: 1,
        on: None,
        id: 2,
    };
    let pieces = [
        Piece::Layout(Root::Pdf, Some(vec![docked])),
        Piece::Preset(1, Some(named)),
        Piece::Uses(BTreeMap::from([(DocID::new([7; 16]), 1)])),
        Piece::Locked(Some(3)),
        Piece::Zone(Some("Europe/Rome".into())),
        Piece::Pages(vec![Page::Upright(Shelves::default())]),
        Piece::Answers(Size::Large),
        Piece::Thumbs(Open::Last),
        Piece::Clock(Clock::Half),
        Piece::Open(Open::First),
        Piece::Hand(Hand::Left),
        Piece::Idle(60),
        Piece::Routine(2, Some(daily)),
        Piece::Effort(Effort::High),
        Piece::Tier(Tier::Fast),
    ];
    let everything = Tree::leaf(
        GlyphID(9),
        Body::Applet(Box::new(Applet {
            parts: vec![Part::Control(Control {
                states: vec![State {
                    says: pieces.map(Value::Config).into(),
                    label: "All".into(),
                }],
                look: Look::Button,
                label: "All".into(),
            })],
            own: Vec::new(),
        })),
    );
    let paper = Tree {
        kids: vec![Tree::leaf(
            GlyphID(1),
            Body::Backdrop(Backdrop {
                drawing: Hash::of(b"drawing"),
                source: Hash::of(b"source"),
                again: Again::Below,
            }),
        )],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let delivered = Tree {
        kids: vec![Tree {
            kids: vec![Tree::leaf(
                GlyphID(2),
                Body::Reply(Arc::new(reply())),
            )],
            ..Tree::leaf(
                GlyphID(1),
                Body::Turn(Box::new(Turn::Reply {
                    context: Some(Hash::of(b"context")),
                    label: "Strongest · medium".into(),
                })),
            )
        }],
        ..Tree::leaf(
            GlyphID::ROOT,
            Body::Session(Session { width: Sp(1_000) }),
        )
    };
    let mut passage = quoted.clone();
    if let Body::Portal(portal) = &mut passage.kids[0].body {
        portal.origin.path = Path {
            sel: Selector::Passage(said),
            chain: Vec::new(),
            ..portal.origin.path.clone()
        };
    }
    let foreign = Opaque {
        named: vec![Named::File(Hash::of(b"named"))],
        bytes: vec![1, 2, 3],
        kind: 99,
    };
    let mut pointed = buffer.entries[0].clone();
    if let Body::Portal(portal) = &mut pointed.body {
        portal.origin.path.sel = Selector::Unknown {
            bytes: vec![4, 5],
            kind: 7,
        };
    }
    let unknown = Tree {
        kids: vec![
            pointed,
            Tree::leaf(GlyphID(5), Body::Opaque(Box::new(foreign))),
        ],
        ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
    };
    let insert = Edit::Insert {
        tree: Tree::leaf(GlyphID(1), Body::Stroke(stroke())),
        parent: GlyphID::ROOT,
        at: 0,
    };
    let remove = Edit::Remove { id: GlyphID(1) };
    let batch = Edit::Batch(vec![remove.clone(), insert.clone()]);
    let cut = Cut {
        line: vec![point(0, 900), point(1000, 1200)],
        params: Params {
            effort: Effort::Medium,
            tier: Tier::Strongest,
        },
    };
    let asked = Turn::Ask(Stage::Answered {
        context: Hash::of(b"context"),
        cut: cut.clone(),
    });
    let reply = reply();
    let answered = Turn::Reply {
        context: None,
        label: "Strongest · medium".into(),
    };
    let callout = Unknown {
        figures: vec![Hash::of(b"figure")],
        plain: "A callout.\n".into(),
        bytes: vec![6],
        kind: 12,
    };
    let aside = Unknown {
        plain: "this".into(),
        figures: Vec::new(),
        bytes: Vec::new(),
        kind: 13,
    };
    let unread = Reply {
        blocks: vec![
            Block::Unknown(callout),
            Block::Para(vec![
                Inline::Text("See ".into()),
                Inline::Unknown(aside),
            ]),
        ],
        source: "> A callout.\n\nSee this".into(),
    };
    let unread = Tree {
        kids: vec![Tree {
            kids: vec![Tree::leaf(
                GlyphID(2),
                Body::Reply(Arc::new(unread)),
            )],
            ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(answered.clone())))
        }],
        ..Tree::leaf(
            GlyphID::ROOT,
            Body::Session(Session {
                width: Sp(80_000_000),
            }),
        )
    };
    let session = Tree {
        kids: vec![
            Tree {
                kids: vec![Tree::leaf(GlyphID(2), Body::Stroke(stroke()))],
                ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(asked)))
            },
            Tree {
                kids: vec![Tree::leaf(
                    GlyphID(4),
                    Body::Reply(Arc::new(reply)),
                )],
                ..Tree::leaf(GlyphID(3), Body::Turn(Box::new(answered)))
            },
        ],
        ..Tree::leaf(
            GlyphID::ROOT,
            Body::Session(Session {
                width: Sp(80_000_000),
            }),
        )
    };
    let pending = Stage::Pending {
        version: Hash::of(b"version"),
        ticket: Hash::of(b"ticket"),
        cut: cut.clone(),
    };
    let sending = Edit::Set {
        body: Body::Turn(Box::new(Turn::Ask(pending))),
        id: GlyphID(1),
    };
    let cutting = Edit::Set {
        body: Body::Turn(Box::new(Turn::Ask(Stage::Cut(cut)))),
        id: GlyphID(1),
    };
    let ext = Ext::default()
        .with(256, vec![4])
        .with(127 * 2, vec![3])
        .with(128, vec![2])
        .with(126, vec![1]);
    let meta = Meta {
        title: "Note · ✎".into(),
        created: Stamp(1),
        opened: Stamp(2),
        hidden: true,
        locked: false,
        news: false,
        count: Some(3),
        last: Some(Last {
            origin: point(-5, 1 << 40),
            page: Some(2),
            zoom: 70,
        }),
        ext,
        links: Vec::new(),
        mints: Vec::new(),
        home: Home::Device,
        work: Work::default(),
        author: None,
        root: Root::Pdf,
        synced: None,
        sent: None,
    };
    let authored = Meta {
        author: Some("Friedrich Nietzsche".into()),
        count: Some(114_280),
        root: Root::Epub,
        ..meta.clone()
    };
    let known = Meta {
        work: Work {
            authors: vec!["Friedrich Nietzsche".into(), "Another".into()],
            about: "What Christianity did, by one who was against it.".into(),
            edition: "Translated by H. L. Mencken, 1920".into(),
            source: "https://www.gutenberg.org/ebooks/19322".into(),
            tags: vec!["Philosophy".into(), "Religion".into()],
            publisher: "Alfred A. Knopf".into(),
            id: "Project Gutenberg 19322".into(),
            language: "English".into(),
            date: "1895".into(),
        },
        ..authored.clone()
    };
    let shared = Meta {
        synced: Some(Synced {
            head: None,
            card: known.card(),
            mints: 0,
        }),
        ..known.clone()
    };
    let away = Meta {
        home: Home::Server,
        ..meta.clone()
    };
    let wanted = Meta {
        home: Home::Wanted,
        ..meta.clone()
    };
    let versioned = Meta {
        mints: vec![
            Mint {
                message: "First draft".into(),
                number: Semver {
                    major: 0,
                    minor: 1,
                    patch: 0,
                },
                head: Hash::of(b"first"),
                time: Stamp(3),
                print: None,
            },
            Mint {
                message: String::new(),
                number: Semver {
                    major: 1,
                    minor: 0,
                    patch: 0,
                },
                head: Hash::of(b"second"),
                time: Stamp(4),
                print: None,
            },
        ],
        last: None,
        ..meta.clone()
    };
    let printed = Meta {
        mints: vec![Mint {
            print: Some(Print::new([
                182, 219, 51, 132, 13, 8, 204, 121, 152, 234, 24, 13, 101, 13,
                227, 214, 183, 46, 220, 165, 64, 25, 204, 61, 44, 36, 175, 110,
                220, 43, 158, 131,
            ])),
            message: "Printed".into(),
            number: Semver {
                major: 0,
                minor: 2,
                patch: 0,
            },
            head: Hash::of(b"third"),
            time: Stamp(5),
        }],
        ..versioned.clone()
    };
    let linked = Meta {
        links: vec![Link {
            path: Path {
                sel: Selector::Shape(Shape::Rect(rect)),
                chain: Vec::new(),
                doc: DocID::new([5; 16]),
            },
            owner: GlyphID::ROOT,
            frame: rect,
            when: Stamp(6),
        }],
        ..printed.clone()
    };
    let placed_link = Meta {
        links: vec![Link {
            owner: GlyphID(9),
            ..linked.links[0].clone()
        }],
        ..printed.clone()
    };
    let kinded = Meta {
        root: Root::Session,
        count: None,
        ..meta.clone()
    };
    let synced = Meta {
        synced: Some(Synced {
            head: None,
            card: Card {
                title: "Synced".into(),
                ..linked.card()
            },
            mints: 1,
        }),
        ..linked.clone()
    };
    let profile = Profile {
        settings: Settings {
            answers: Size::Medium,
            asks: Params::default(),
            thumbs: Open::Last,
            open: Open::First,
            clock: Clock::Half,
            hand: Hand::Right,
            lamp: Lamp::default(),
            roams: true,
            locked: None,
            idle: 20,
        },
        ext: Ext::default(),
        ..Profile::default()
    };
    let left = Profile {
        settings: Settings {
            hand: Hand::Left,
            ..profile.settings
        },
        ext: Ext::default(),
        ..Profile::default()
    };
    let preset = Profile {
        presets: vec![Preset {
            panels: vec![
                Docked {
                    items: vec![1, 2, 3, 4],
                    place: None,
                    edge: 0,
                },
                Docked {
                    items: vec![8, 9, 5, 6, 10],
                    place: None,
                    edge: 2,
                },
            ],
            name: "Writing".into(),
            id: 1,
        }],
        uses: BTreeMap::from([(DocID::new([7; 16]), 1)]),
        ..profile.clone()
    };
    let laid = Profile {
        layouts: vec![
            Layout {
                panels: vec![Docked {
                    items: vec![1, 2, 3, 4, 8, 9],
                    place: None,
                    edge: 1,
                }],
                root: Root::Canvas,
            },
            Layout {
                panels: Vec::new(),
                root: Root::Session,
            },
        ],
        ..profile.clone()
    };
    let rearranged = Profile {
        layouts: [Root::Pdf, Root::Canvas]
            .map(|root| Layout {
                panels: Vec::new(),
                root,
            })
            .into(),
        ..profile.clone()
    };
    let slid = Profile {
        layouts: vec![Layout {
            panels: vec![Docked {
                items: vec![1, 2, 3, 4],
                place: Some(250),
                edge: 0,
            }],
            root: Root::Canvas,
        }],
        ..profile.clone()
    };
    let routine = Profile {
        routines: vec![Routine {
            on: Some(DeviceID::new([2; 16])),
            session: DocID::new([7; 16]),
            words: "What is new in rivers?".into(),
            title: "Rivers".into(),
            params: Params::default(),
            times: vec![420, 1110],
            days: 0b1_1111,
            id: 2,
        }],
        spent: 2,
        ..profile.clone()
    };
    let zoned = Profile {
        settings: Settings {
            roams: false,
            ..profile.settings
        },
        zone: "America/New_York".into(),
        ..profile.clone()
    };
    let lit = Profile {
        settings: Settings {
            locked: Some(1),
            lamp: Lamp {
                boost: true,
                step: 7,
                on: true,
            },
            ..profile.settings
        },
        ..profile.clone()
    };
    let mut shelves = Shelves::default();
    shelves.divide(1, true);
    shelves.share(1, 640);
    if let Some(section) = shelves.section(3) {
        *section = Section {
            title: "Reading".into(),
            filter: Filter::Kind(Root::Pdf),
            order: Order::Title,
            rows: true,
        };
    }
    let hidden = Shelves::Section(Section {
        filter: Filter::Hidden,
        ..Section::default()
    });
    let tagged = Shelves::Section(Section {
        filter: Filter::Tag("Rivers".into()),
        title: "On rivers".into(),
        ..Section::default()
    });
    let tagging = Profile {
        pages: vec![Page::Upright(tagged)],
        ..profile.clone()
    };
    let paged = Profile {
        pages: vec![
            Page::Each(shelves.clone(), Shelves::default()),
            Page::Sideways(hidden.clone()),
        ],
        ..profile.clone()
    };
    let shelved = Profile {
        pages: vec![Page::Upright(shelves)],
        ..profile.clone()
    };
    let hiding = Profile {
        pages: vec![Page::Upright(hidden)],
        ..profile.clone()
    };
    let sleeping = Profile {
        settings: Settings {
            idle: 60,
            ..profile.settings
        },
        ..profile.clone()
    };
    let numbered = Profile {
        spent: 7,
        ..profile.clone()
    };
    let knowing = Profile {
        settings: Settings {
            answers: Size::Large,
            ..profile.settings
        },
        knows: 20,
        ..profile.clone()
    };
    let asking = Profile {
        settings: Settings {
            asks: Params {
                effort: Effort::High,
                tier: Tier::Fast,
            },
            ..profile.settings
        },
        ext: Ext::default(),
        ..Profile::default()
    };
    let head = Head {
        parent: Some(Hash::of(b"parent")),
        device: DeviceID::new([7; 16]),
        tree: Hash::of(b"tree"),
        time: Stamp(1_766_000_000_000),
        next: 3,
    };
    let set = Head {
        tree: Hash::of(b"profile"),
        next: 0,
        ..head
    };
    let refs = Refs {
        head: Hash::of(b"head"),
        past: Vec::new(),
        base: None,
        seq: 42,
    };
    let based = refs
        .clone()
        .based(Some(Hash::of(b"base")));
    let doubted = based.clone().based(None);
    let sent = Meta {
        synced: shared
            .synced
            .clone()
            .map(|synced| Synced {
                head: Some(Hash::of(b"entry")),
                ..synced
            }),
        sent: Some(Sent {
            time: Stamp(1_760_000_000_300),
            card: known.card(),
        }),
        ..shared.clone()
    };
    let news = Meta {
        news: true,
        ..Meta::new("AIS".into(), Stamp(7))
    };
    vec![
        sample("note tree", &note),
        sample("pdf tree", &pdf),
        sample("insert", &insert),
        sample("remove", &remove),
        sample("batch", &batch),
        sample("meta", &meta),
        sample("profile", &profile),
        sample("head", &head),
        sample("refs", &refs),
        sample("versioned meta", &versioned),
        sample("away meta", &away),
        sample("wanted meta", &wanted),
        sample("printed meta", &printed),
        sample("placed tree", &placed),
        sample("portal tree", &portal),
        sample("linked meta", &linked),
        sample("raster tree", &rastered),
        sample("buffer", &buffer),
        sample("based refs", &based),
        sample("synced meta", &synced),
        sample("session tree", &session),
        sample("set", &cutting),
        sample("session meta", &kinded),
        sample("asking profile", &asking),
        sample("send", &sending),
        sample("unknown tree", &unknown),
        sample("unread reply tree", &unread),
        sample("left-handed profile", &left),
        sample("preset profile", &preset),
        sample("arranged profile", &laid),
        sample("zoned profile", &zoned),
        sample("lit profile", &lit),
        sample("shelved profile", &shelved),
        sample("sleeping profile", &sleeping),
        sample("knowing profile", &knowing),
        sample("pdf row tree", &arranged(Arrange::Row)),
        sample("pdf spreads tree", &arranged(Arrange::Spreads)),
        sample("hiding profile", &hiding),
        sample("paged profile", &paged),
        sample("slid profile", &slid),
        sample("quoted tree", &quoted),
        sample("paged link meta", &placed_link),
        sample("epub tree", &epub),
        sample("passage tree", &passage),
        sample("authored meta", &authored),
        sample("known meta", &known),
        sample("shared meta", &shared),
        sample("configuration head", &set),
        sample("sent meta", &sent),
        sample("entry card", &sent.card()),
        sample("doubted refs", &doubted),
        sample("bubble tree", &bubble),
        sample("tagged profile", &tagging),
        sample("numbered profile", &numbered),
        sample("printed tree", &paper),
        sample("routine profile", &routine),
        sample("delivered tree", &delivered),
        sample("configuring tree", &everything),
        sample("rearranged profile", &rearranged),
        sample("news meta", &news),
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The revision these vectors were written at.
const PINNED: u32 = 31;

/// Each sample's name, encoding in hex, and BLAKE3 hash, one per line.
const VECTORS: &str = include_str!("vectors.txt");

fn vectors() -> Vec<(&'static str, &'static str, &'static str)> {
    VECTORS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split(" | ");
            Some((fields.next()?, fields.next()?, fields.next()?))
        })
        .collect()
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap())
        .collect()
}

#[test]
fn a_library_divided_before_it_had_pages_is_its_first_page() {
    let before = "060101030201010401001a2301018005000d416c6c20646f63756d656e74\
                  73000000000752656164696e6701020201";
    let (_, now, _) = vectors()
        .into_iter()
        .find(|(name, ..)| *name == "shelved profile")
        .unwrap();
    let read = |hex: &str| open::<Profile>(&bytes(hex)).unwrap();
    assert_eq!(read(before), read(now));
    assert_eq!(read(before).pages.len(), 1);
}

#[test]
fn the_revision_is_the_one_the_vectors_pin() {
    assert_eq!(
        REVISION, PINNED,
        "a revision bump adds vectors for it, and READS in the device store"
    );
}

#[test]
fn every_sample_encodes_as_pinned_and_decodes_back_the_same() {
    let samples = samples();
    let vectors = vectors();
    assert_eq!(samples.len(), vectors.len());
    samples
        .iter()
        .zip(vectors)
        .for_each(
            |((name, encoded, again), (pinned, wanted, hash))| {
                assert_eq!(*name, pinned);
                assert_eq!(
                    hex(encoded),
                    wanted,
                    "{name}: the encoding changed"
                );
                assert_eq!(Hash::of(encoded).to_string(), hash, "{name}");
                let wanted = bytes(wanted);
                assert_eq!(again(&wanted), Some(wanted), "{name}");
            },
        );
}

#[test]
fn the_sample_reply_reads_as_pinned_for_highlights() {
    assert_eq!(
        reply().plain(),
        "Answer\nIt is \u{fffc}, roughly.\n"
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
