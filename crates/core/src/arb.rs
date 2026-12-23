//! # Arb Module
//!
//! Property tests over the format: random values of its types, and the
//! properties every decoder and every edit must keep. Decoders never panic,
//! values round trip, bytes a decoder accepts are the ones the encoder
//! writes for what it read, an edit's inverse restores the tree, and every
//! edit a document accepts leaves a tree that loads back as it is.

use proptest::collection::btree_map;
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

use std::sync::Arc;

use crate::applet::Applet;
use crate::applet::Control;
use crate::applet::Look;
use crate::applet::Part;
use crate::applet::State;
use crate::applet::Value;
use crate::backdrop::Again;
use crate::backdrop::Backdrop;
use crate::codec::Ext;
use crate::codec::Object;
use crate::codec::open;
use crate::codec::seal;
use crate::config::Part as Of;
use crate::digest::Print;
use crate::edit::Edit;
use crate::entry::Fact;
use crate::epub::Epub;
use crate::epub::Setting;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Rect;
use crate::geom::Shape;
use crate::geom::Sp;
use crate::glyph::Arrange;
use crate::glyph::Body;
use crate::glyph::Brush;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Highlight;
use crate::glyph::Named;
use crate::glyph::Opaque;
use crate::glyph::Paint;
use crate::glyph::Pdf;
use crate::glyph::Raster;
use crate::glyph::Spot;
use crate::glyph::Stroke;
use crate::glyph::Tree;
use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;
use crate::meta::Home;
use crate::meta::Last;
use crate::meta::Meta;
use crate::meta::Root;
use crate::meta::Sent;
use crate::meta::Synced;
use crate::meta::Work;
use crate::path::Extractor;
use crate::path::Path;
use crate::path::Quote;
use crate::path::Selector;
use crate::path::Span;
use crate::portal::Form;
use crate::portal::Origin;
use crate::portal::Portal;
use crate::portal::Stamped;
use crate::profile::Clock;
use crate::profile::Docked;
use crate::profile::Hand;
use crate::profile::Lamp;
use crate::profile::Layout;
use crate::profile::Open;
use crate::profile::Preset;
use crate::profile::Profile;
use crate::profile::STEPS;
use crate::profile::Settings;
use crate::profile::Size;
use crate::richtext::Block;
use crate::richtext::Inline;
use crate::routine::DAILY;
use crate::routine::Routine;
use crate::session::Cut;
use crate::session::Effort;
use crate::session::Params;
use crate::session::Reply;
use crate::session::Session;
use crate::session::Stage;
use crate::session::Tier;
use crate::session::Turn;
use crate::shelves::Filter;
use crate::shelves::Page;
use crate::shelves::Shelves;
use crate::version::Head;
use crate::version::Mint;
use crate::version::Refs;
use crate::version::Semver;
use crate::version::Stamp;
use crate::wire::Message;
use crate::wire::Request;

/* CONSTANTS */

const FAR: i64 = 1 << 40;

/* STRATEGIES */

fn sp() -> impl Strategy<Value = Sp> {
    (-FAR..FAR).prop_map(Sp)
}

fn point() -> impl Strategy<Value = Point> {
    (sp(), sp()).prop_map(|(x, y)| Point::new(x, y))
}

fn place() -> impl Strategy<Value = Place> {
    let scaled = (1..9u32, 1..9u32, point())
        .prop_filter_map("a place", |(num, den, by)| {
            Place::new(num, den, by)
        });
    prop_oneof![3 => Just(Place::IDENTITY), 1 => scaled]
}

fn paint() -> impl Strategy<Value = Paint> {
    (0..3u8, 0..3u8).prop_map(|(tone, color)| Paint { tone, color })
}

fn stroke() -> impl Strategy<Value = Stroke> {
    let spots = vec((point(), any::<u16>()), 1..12);
    (spots, paint(), 0..(1i64 << 20)).prop_map(|(spots, paint, radius)| {
        let spots: Vec<Spot> = spots
            .into_iter()
            .map(|(at, pressure)| Spot { at, pressure })
            .collect();
        let brush = Brush {
            min: Sp(radius / 2),
            max: Sp(radius),
            version: 1,
        };
        Stroke::new(brush, paint, &spots).unwrap()
    })
}

fn span() -> impl Strategy<Value = Span> {
    let quads = vec((0..9u32, point(), point()), 0..4);
    let words = ("[a-z ]{0,8}", "[a-z ]{0,8}", "[a-z ]{0,8}");
    (quads, words, 0..100u32, 0..100u32, any::<u8>()).prop_map(
        |(quads, (before, exact, after), a, b, engine)| {
            let quads = quads
                .into_iter()
                .map(|(page, p, q)| {
                    let min = Point::new(p.x.min(q.x), p.y.min(q.y));
                    let max = Point::new(p.x.max(q.x), p.y.max(q.y));
                    (page, Rect { min, max })
                })
                .collect();
            Span {
                extractor: Extractor { version: 1, engine },
                quote: Quote {
                    before,
                    after,
                    exact,
                },
                from: a.min(b),
                to: a.max(b),
                quads,
            }
        },
    )
}

fn body() -> impl Strategy<Value = Body> {
    prop_oneof![
        6 => stroke().prop_map(Body::Stroke),
        2 => (span(), paint()).prop_map(|(span, paint)| {
            Body::Highlight(Highlight { span, paint })
        }),
        1 => Just(Body::Page),
        1 => Just(Body::Canvas),
        1 => Just(Body::Snap),
        1 => portal().prop_map(|portal| Body::Portal(Box::new(portal))),
        1 => Just(Body::Turn(Box::new(Turn::open()))),
        1 => Just(Body::Reply(Arc::new(reply()))),
        1 => (vec(control(), 0..3), any::<u16>()).prop_map(
            |(controls, own)| {
                let shown = vec![Value::Own(0, own)];
                let text = Part::Text(reply().blocks);
                let parts = controls
                    .into_iter()
                    .map(Part::Control)
                    .chain([Part::While(shown, vec![text])])
                    .collect();
                Body::Applet(Box::new(Applet {
                    parts: vec![Part::Row(parts)],
                    own: vec![own],
                }))
            }
        ),
        1 => (any::<[u8; 32]>(), any::<[u8; 32]>()).prop_map(
            |(drawing, source)| {
                Body::Backdrop(Backdrop {
                    drawing: Hash::new(drawing),
                    source: Hash::new(source),
                    again: Again::Below,
                })
            }
        ),
        1 => (any::<u64>(), vec(any::<u8>(), 0..8), any::<[u8; 32]>())
            .prop_map(|(kind, bytes, named)| {
                let named = vec![Named::File(Hash::new(named))];
                Body::Opaque(Box::new(Opaque { named, bytes, kind }))
            }),
        1 => (any::<[u8; 32]>(), point(), any::<(u32, u32)>()).prop_map(
            |(png, size, px)| {
                Body::Raster(Raster {
                    png: Hash::new(png),
                    height: size.y,
                    width: size.x,
                    px,
                })
            }
        ),
    ]
}

/// The parts of a device's configuration the controls below are of.
const PARTS: [Of; 5] = [
    Of::Answers,
    Of::Layout(Root::Pdf),
    Of::Pages,
    Of::Clock,
    Of::Uses,
];

/// All that `profile`, `card` and `own` say of what the controls below are
/// of.
fn said(profile: &Profile, card: &Card, own: u16) -> Vec<Value> {
    let doc = DocID::new([1; 16]);
    let asked = [
        Fact::Tag("Rivers".into(), true),
        Fact::Title(String::new()),
        Fact::Hidden(false),
    ];
    let facts = asked
        .iter()
        .map(|fact| Value::Entry(doc, card.fact(fact)));
    PARTS
        .into_iter()
        .map(|part| Value::Config(profile.piece(part)))
        .chain(facts)
        .chain([Value::Own(0, own)])
        .collect()
}

/// How things may be: a device's configuration, and a card, tagged or not.
fn world() -> impl Strategy<Value = (Profile, Card, u16)> {
    let card = ("[a-z]{1,3}", any::<(bool, bool)>()).prop_map(
        |(title, (hidden, tagged))| {
            let mut card = Card {
                hidden,
                title,
                ..Meta::new(String::new(), Stamp(0)).card()
            };
            card.put(Fact::Tag("Rivers".into(), tagged));
            card
        },
    );
    (profile(), card, 0..3u16)
}

/// A control of some of all that [`said`] tells of.
fn control() -> impl Strategy<Value = Control> {
    let looks = [
        Look::Button,
        Look::Choice,
        Look::Slider,
        Look::Switch,
        Look::Check,
    ];
    let which = vec(any::<bool>(), 9);
    (vec(world(), 2..4), which, 0..looks.len()).prop_map(
        move |(worlds, which, look)| {
            let states = worlds
                .iter()
                .map(|(profile, card, own)| State {
                    says: said(profile, card, *own)
                        .into_iter()
                        .zip(&which)
                        .filter(|(_, of)| **of)
                        .map(|(value, _)| value)
                        .collect(),
                    label: card.title.clone(),
                })
                .collect();
            Control {
                label: String::new(),
                look: looks[look],
                states,
            }
        },
    )
}

/// `world` once `values` are so.
fn after(
    (profile, card, own): &(Profile, Card, u16),
    values: &[Value],
) -> (Profile, Card, u16) {
    let mut world = (profile.clone(), card.clone(), *own);
    values
        .iter()
        .for_each(|value| match value {
            Value::Entry(_, fact) => world.1.put(fact.clone()),
            Value::Config(piece) => world.0.put(piece.clone()),
            Value::Own(_, is) => world.2 = *is,
        });
    world
}

fn shape() -> impl Strategy<Value = Shape> {
    prop_oneof![
        (point(), point()).prop_map(|(a, b)| {
            let (min, max) = (
                Point::new(a.x.min(b.x), a.y.min(b.y)),
                Point::new(a.x.max(b.x), a.y.max(b.y)),
            );
            Shape::Rect(Rect { min, max })
        }),
        vec(point(), 3..6).prop_map(Shape::Lasso),
    ]
}

fn selector() -> impl Strategy<Value = Selector> {
    let passage = span().prop_map(|span| {
        let quads = Vec::new();
        Selector::Passage(Span { quads, ..span })
    });
    prop_oneof![
        Just(Selector::Whole),
        shape().prop_map(Selector::Shape),
        passage,
    ]
}

fn portal() -> impl Strategy<Value = Portal> {
    let path = (any::<[u8; 16]>(), vec(0..40u64, 0..3), selector()).prop_map(
        |(doc, chain, sel)| Path {
            chain: chain
                .into_iter()
                .map(GlyphID)
                .collect(),
            sel,
            doc: DocID::new(doc),
        },
    );
    let origin = (
        path,
        "[A-Za-z ]{0,12}",
        any::<[u32; 3]>(),
        any::<[u8; 4]>(),
        any::<i64>(),
    )
        .prop_map(
            |(path, cite, [major, minor, patch], head, when)| Origin {
                version: Stamped {
                    number: Semver {
                        major,
                        minor,
                        patch,
                    },
                    head: Hash::of(&head),
                },
                when: Stamp(when),
                cite,
                path,
            },
        );
    (
        origin,
        vec(shape(), 0..3),
        any::<[u8; 32]>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(origin, mask, taken, passage, linked)| Portal {
            form: if passage { Form::Passage } else { Form::Region },
            taken: Print::new(taken),
            origin,
            linked,
            mask,
        })
}

fn edit() -> impl Strategy<Value = Edit> {
    let one = prop_oneof![
        3 => (1..40u64, body(), place(), 0..4u32, 0..4u64).prop_map(
            |(id, body, place, at, parent)| Edit::Insert {
                tree: Tree {
                    place,
                    ..Tree::leaf(GlyphID(id), body)
                },
                parent: GlyphID(parent),
                at,
            }
        ),
        1 => (0..40u64).prop_map(|id| Edit::Remove { id: GlyphID(id) }),
        1 => (0..40u64, body()).prop_map(|(id, body)| Edit::Set {
            id: GlyphID(id),
            body,
        }),
    ];
    prop_oneof![
        4 => one.clone(),
        1 => vec(one, 0..4).prop_map(Edit::Batch),
    ]
}

/// A reply of one paragraph.
fn reply() -> Reply {
    Reply {
        blocks: vec![Block::Para(vec![Inline::Text("Yes.".into())])],
        source: "Yes.".into(),
    }
}

/// Edits of a PDF: marks inserted on its first pages, and removals of
/// marks or pages.
fn page_edit() -> impl Strategy<Value = Edit> {
    let mark = prop_oneof![
        stroke().prop_map(Body::Stroke),
        (span(), paint()).prop_map(|(span, paint)| {
            Body::Highlight(Highlight { span, paint })
        }),
    ];
    let one = prop_oneof![
        3 => (1..40u64, mark, 0..3u32, 0..3u32).prop_map(
            |(id, body, at, page)| Edit::Insert {
                tree: Tree::leaf(GlyphID(id), body),
                parent: GlyphID::page(page),
                at,
            }
        ),
        1 => (1..40u64).prop_map(|id| Edit::Remove { id: GlyphID(id) }),
        1 => (0..3u32).prop_map(|n| Edit::Remove { id: GlyphID::page(n) }),
    ];
    prop_oneof![
        4 => one.clone(),
        1 => vec(one, 0..4).prop_map(Edit::Batch),
    ]
}

/// Tags from newer builds, none of them this one's.
fn ext() -> impl Strategy<Value = Ext> {
    vec((100..120u16, vec(any::<u8>(), 0..4)), 0..3).prop_map(|tags| {
        tags.into_iter()
            .fold(Ext::default(), |ext, (tag, value)| {
                ext.with(2 * tag, value)
            })
    })
}

fn meta() -> impl Strategy<Value = Meta> {
    let last = (
        point(),
        proptest::option::of(0..999u32),
        1..800u32,
    )
        .prop_map(|(origin, page, zoom)| Last { origin, page, zoom });
    let flags = (any::<bool>(), any::<bool>());
    let mint = (
        any::<[u32; 3]>(),
        "[a-z ]{0,8}",
        any::<i64>(),
        any::<[u8; 4]>(),
        proptest::option::of(any::<[u8; 32]>()),
    )
        .prop_map(
            |([major, minor, patch], message, time, head, print)| Mint {
                number: Semver {
                    major,
                    minor,
                    patch,
                },
                print: print.map(Print::new),
                head: Hash::of(&head),
                time: Stamp(time),
                message,
            },
        );
    let fields = (
        proptest::option::of(last),
        proptest::option::of(0..9u32),
        vec(mint, 0..3),
    );
    (
        "[A-Za-z ·]{0,20}",
        any::<i64>(),
        any::<i64>(),
        flags,
        fields,
        ext(),
    )
        .prop_map(
            |(title, a, b, (hidden, locked), (last, count, mints), ext)| {
                let synced = count.map(|mints| Synced {
                    card: Card {
                        title: title.chars().rev().collect(),
                        created: Stamp(b),
                        hidden: !hidden,
                        locked,
                        last,
                        work: known(b),
                    },
                    head: (mints % 2 == 0).then(|| Hash::of(b"entry")),
                    mints,
                });
                let sent = synced
                    .as_ref()
                    .filter(|synced| synced.mints % 3 == 0)
                    .map(|synced| Sent {
                        card: synced.card.clone(),
                        time: Stamp(a),
                    });
                let roots =
                    [Root::Canvas, Root::Pdf, Root::Epub, Root::Session];
                let homes = [Home::Device, Home::Wanted, Home::Server];
                Meta {
                    root: roots[a.rem_euclid(4) as usize],
                    home: homes[b.rem_euclid(3) as usize],
                    work: known(a),
                    created: Stamp(a),
                    opened: Stamp(b),
                    synced,
                    sent,
                    hidden,
                    locked,
                    news: b % 5 == 0,
                    author: count.map(|count| format!("Author {count}")),
                    count,
                    title,
                    last,
                    ext,
                    links: Vec::new(),
                    mints,
                }
            },
        )
}

/// Something known of a work, or nothing, as `n` has it.
fn known(n: i64) -> Work {
    let some = |of: i64| (n.rem_euclid(of) != 0).then(|| format!("{n}"));
    Work {
        publisher: some(2).unwrap_or_default(),
        language: some(3).unwrap_or_default(),
        about: some(5).unwrap_or_default(),
        authors: some(2).into_iter().collect(),
        date: some(3).unwrap_or_default(),
        tags: some(5).into_iter().collect(),
        ..Work::default()
    }
}

fn profile() -> impl Strategy<Value = Profile> {
    let open = || prop_oneof![Just(Open::First), Just(Open::Last)];
    let clock = prop_oneof![Just(Clock::Full), Just(Clock::Half)];
    let asks = (0..3usize, 0..3usize).prop_map(|(tier, effort)| Params {
        effort: Effort::ALL[effort],
        tier: Tier::ALL[tier],
    });
    let hand = prop_oneof![Just(Hand::Right), Just(Hand::Left)];
    let panels = || {
        let items = vec(any::<u16>(), 0..6);
        let docked = (0..4u8, any::<Option<u16>>(), items)
            .prop_map(|(edge, place, items)| Docked { items, place, edge });
        vec(docked, 0..4)
    };
    let preset = (any::<u16>(), ".{0,12}", panels())
        .prop_map(|(id, name, panels)| Preset { panels, name, id });
    let layout = (0..4usize, panels()).prop_map(|(root, panels)| Layout {
        root: [Root::Canvas, Root::Pdf, Root::Epub, Root::Session][root],
        panels,
    });
    let uses = btree_map(
        any::<[u8; 16]>().prop_map(DocID::new),
        any::<u16>(),
        0..4,
    );
    let agreed = (
        any::<u16>(),
        ".{0,12}",
        vec(any::<u16>(), 0..4),
        any::<bool>(),
    )
        .prop_map(|(id, words, times, on)| Routine {
            on: on.then(|| DeviceID::new([7; 16])),
            session: DocID::new([id as u8; 16]),
            params: Params::default(),
            title: words.clone(),
            days: id & DAILY,
            words,
            times,
            id,
        });
    let made = (
        vec(preset, 0..4),
        vec(layout, 0..4),
        uses,
        vec(agreed, 0..3),
    );
    let lamp = (any::<bool>(), 1..=STEPS, any::<bool>())
        .prop_map(|(boost, step, on)| Lamp { boost, step, on });
    let cut = (1..40u32, any::<bool>(), 0..1000u16);
    let sizes = [Size::Medium, Size::Small, Size::Large];
    let read = (0..3usize, any::<u16>(), any::<u16>())
        .prop_map(move |(n, known, spent)| (sizes[n], known, spent));
    let zone = (
        ".{0,12}",
        any::<bool>(),
        option::of(0..4u8),
        lamp,
        vec(cut, 0..6),
        any::<u16>(),
        read,
    );
    (
        open(),
        open(),
        clock,
        asks,
        hand,
        made,
        zone,
        ext(),
    )
        .prop_map(
            |(thumbs, open, clock, asks, hand, made, zone, ext)| Profile {
                settings: Settings {
                    thumbs,
                    open,
                    locked: zone.2,
                    answers: zone.6.0,
                    idle: zone.5,
                    roams: zone.1,
                    lamp: zone.3,
                    clock,
                    asks,
                    hand,
                },
                pages: pages(&zone.4),
                knows: zone.6.1,
                spent: zone.6.2,
                zone: zone.0,
                presets: made.0,
                layouts: made.1,
                uses: made.2,
                routines: made.3,
                ext,
            },
        )
}

/// No page, or pages divided as `cuts` says: one upright, one sideways, and
/// one each way.
fn pages(cuts: &[(u32, bool, u16)]) -> Vec<Page> {
    let shelves = shelves(cuts);
    let each = Page::Each(shelves.clone(), Shelves::default());
    let all = [
        Page::Upright(shelves.clone()),
        Page::Sideways(shelves),
        each,
    ];
    all.into_iter()
        .take(cuts.len())
        .collect()
}

/// A page divided at each spot of `cuts` that is a section, below or
/// beside, its first part given a share.
fn shelves(cuts: &[(u32, bool, u16)]) -> Shelves {
    let mut shelves = Shelves::default();
    cuts.iter()
        .for_each(|(spot, below, share)| {
            shelves.divide(*spot, *below);
            shelves.share(*spot, *share);
            if let Some(section) = shelves.section(2 * spot + 1) {
                section.filter = Filter::Tag(format!("Tag {share}"));
            }
        });
    shelves
}

/// Edits a session might be sent: turns at any stage put anywhere, ink
/// put in any turn, stages set and glyphs removed, alone or in batches.
fn session_edit() -> impl Strategy<Value = Edit> {
    let cut = Cut {
        line: vec![
            Point::new(Sp(0), Sp(100)),
            Point::new(Sp(1000), Sp(100)),
        ],
        params: Params {
            effort: Effort::Low,
            tier: Tier::Fast,
        },
    };
    let stage = prop_oneof![
        Just(Turn::open()),
        Just(Turn::Ask(Stage::Cut(cut.clone()))),
        Just(Turn::Ask(Stage::Pending {
            version: Hash::of(b"v"),
            ticket: Hash::of(b"t"),
            cut: cut.clone(),
        })),
        Just(Turn::Ask(Stage::Answered {
            context: Hash::of(b"c"),
            cut,
        })),
        option::of(Just(Hash::of(b"c"))).prop_map(|context| Turn::Reply {
            label: "l".into(),
            context,
        }),
    ];
    let turn = || {
        stage
            .clone()
            .prop_map(|turn| Body::Turn(Box::new(turn)))
    };
    let one = prop_oneof![
        (1..60u64, turn(), 0..5u32).prop_map(|(id, body, at)| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), body),
            parent: GlyphID::ROOT,
            at,
        }),
        (1..60u64, stroke(), 0..60u64, 0..4u32).prop_map(
            |(id, ink, parent, at)| {
                Edit::Insert {
                    tree: Tree::leaf(GlyphID(id), Body::Stroke(ink)),
                    parent: GlyphID(parent),
                    at,
                }
            }
        ),
        (0..60u64, turn()).prop_map(|(id, body)| Edit::Set {
            id: GlyphID(id),
            body
        }),
        (0..60u64).prop_map(|id| Edit::Remove { id: GlyphID(id) }),
        (1..60u64, 0..60u64, 0..3u32).prop_map(|(id, parent, at)| {
            Edit::Insert {
                tree: Tree::leaf(GlyphID(id), Body::Reply(Arc::new(reply()))),
                parent: GlyphID(parent),
                at,
            }
        }),
        (1..60u64, span(), paint(), 0..60u64, 0..3u32).prop_map(
            |(id, span, paint, parent, at)| Edit::Insert {
                tree: Tree::leaf(
                    GlyphID(id),
                    Body::Highlight(Highlight { span, paint }),
                ),
                parent: GlyphID(parent),
                at,
            }
        ),
    ];
    prop_oneof![
        4 => one.clone(),
        1 => vec(one, 1..4).prop_map(Edit::Batch),
    ]
}

/// Whether `doc`, a session, keeps the rule loading does not check: every
/// turn but the last is closed. What each turn holds, loading checks.
fn lawful(doc: &Doc) -> bool {
    doc.kids(GlyphID::ROOT)
        .iter()
        .rev()
        .skip(1)
        .all(|id| {
            doc.turn(*id)
                .is_some_and(Turn::closed)
        })
}

fn pdf() -> Doc {
    Doc::new(Body::Pdf(Pdf {
        media: Hash::of(b"pdf"),
        arrange: Arrange::Column,
    }))
}

fn epub(setting: Setting) -> Body {
    let media = Hash::of(b"epub");
    Body::Epub(Epub { media, setting })
}

/// Edits an EPUB might be sent: highlights, of its text or another's, how it
/// is set, and what it takes no part of.
fn epub_edit() -> impl Strategy<Value = Edit> {
    let mark = (1..20u64, span(), paint(), 1..4u8, 0..4u32).prop_map(
        |(id, span, paint, engine, at)| {
            let quads = Vec::new();
            let extractor = Extractor { version: 1, engine };
            let span = Span {
                extractor,
                quads,
                ..span
            };
            let body = Body::Highlight(Highlight { span, paint });
            Edit::Insert {
                tree: Tree::leaf(GlyphID(id), body),
                parent: GlyphID::ROOT,
                at,
            }
        },
    );
    let set = any::<[u8; 4]>().prop_map(|[size, margin, leading, face]| {
        let setting = Setting {
            leading,
            margin,
            size,
            face,
        };
        Edit::Set {
            body: epub(setting),
            id: GlyphID::ROOT,
        }
    });
    let one = prop_oneof![
        3 => mark,
        2 => set,
        1 => (0..20u64).prop_map(|id| Edit::Remove { id: GlyphID(id) }),
        1 => page_edit(),
    ];
    prop_oneof![
        4 => one.clone(),
        1 => vec(one, 1..4).prop_map(Edit::Batch),
    ]
}

/// Applies `edits` to `doc`, checking that each it refuses changes nothing,
/// and that the inverse of each it accepts undoes it, `whole` holding.
fn undone(
    mut doc: Doc,
    edits: &[Edit],
    whole: fn(&Doc) -> bool,
) -> Result<(), TestCaseError> {
    edits.iter().try_for_each(|edit| {
        let before = doc.tree();
        if let Ok(inverse) = doc.apply(edit) {
            prop_assert!(whole(&doc));
            doc.apply(&inverse).unwrap();
            prop_assert_eq!(doc.tree(), before);
            doc.apply(edit).unwrap();
        } else {
            prop_assert_eq!(doc.tree(), before, "a refusal changes nothing");
        }
        Ok(())
    })
}

/// Applies `edits` to `doc`, checking after each it accepts that its tree
/// loads back as it is; the document they leave.
fn reloads(mut doc: Doc, edits: &[Edit]) -> Result<Doc, TestCaseError> {
    edits.iter().try_for_each(|edit| {
        if doc.apply(edit).is_err() {
            return Ok(());
        }
        let tree = doc.tree();
        let rebuilt = Doc::from(tree.clone(), doc.next());
        prop_assert_eq!(rebuilt.map(|doc| doc.tree()), Ok(tree));
        Ok(())
    })?;
    Ok(doc)
}

/// Arbitrary bytes after a valid header for objects of `T`'s kind, so the
/// decoder gets past the header and into the body.
fn bodies<T: Object + 'static>(sample: T) -> impl Strategy<Value = Vec<u8>> {
    let header = seal(&sample)[..2].to_vec();
    vec(any::<u8>(), 0..256)
        .prop_map(move |body| [header.clone(), body].concat())
}

/// Checks that `bytes`, if they read as a `T`, are what it is written as.
fn written<T: Object>(bytes: Vec<u8>) -> Result<(), TestCaseError> {
    if let Ok(value) = open::<T>(&bytes) {
        prop_assert_eq!(seal(&value), bytes);
    }
    Ok(())
}

/* PROPERTIES */

proptest! {
    #[test]
    fn decoders_never_panic(bytes in vec(any::<u8>(), 0..512)) {
        let _ = open::<Edit>(&bytes);
        let _ = open::<Tree>(&bytes);
        let _ = open::<Meta>(&bytes);
        let _ = open::<Profile>(&bytes);
        let _ = open::<Head>(&bytes);
        let _ = open::<Refs>(&bytes);
        let _ = open::<Message>(&bytes);
    }

    #[test]
    fn what_is_accepted_is_what_the_encoder_writes(
        message in bodies(Message::Request(Request::Have(Vec::new()))),
        edit in bodies(Edit::Remove { id: GlyphID(0) }),
        tree in bodies(Tree::leaf(GlyphID(0), Body::Canvas)),
    ) {
        written::<Message>(message)?;
        written::<Edit>(edit)?;
        written::<Tree>(tree)?;
    }

    #[test]
    fn values_round_trip(edit in edit(), meta in meta(), profile in profile()) {
        prop_assert_eq!(open::<Edit>(&seal(&edit)), Ok(edit));
        prop_assert_eq!(open::<Meta>(&seal(&meta)), Ok(meta));
        prop_assert_eq!(open::<Profile>(&seal(&profile)), Ok(profile));
    }

    #[test]
    fn inverses_restore_the_tree_and_keep_the_page_arena_whole(
        edits in vec(edit(), 1..24),
        marks in vec(page_edit(), 1..24),
        book in vec(epub_edit(), 1..24),
    ) {
        undone(Doc::new(epub(Setting::default())), &book, |_| true)?;
        undone(Doc::new(Body::Canvas), &edits, |_| true)?;
        undone(pdf(), &marks, |doc| {
            let pages = doc.tree().kids;
            pages.is_sorted_by_key(|page| page.id)
                && pages.iter().all(|page| !page.kids.is_empty())
                && doc.next() < 1 << 63
        })?;
    }

    #[test]
    fn every_accepted_edit_leaves_a_tree_that_loads(
        edits in vec(edit(), 1..24),
        pages in vec(page_edit(), 1..24),
        turns in vec(session_edit(), 1..32),
        book in vec(epub_edit(), 1..24),
    ) {
        reloads(Doc::new(epub(Setting::default())), &book)?;
        reloads(Doc::new(Body::Canvas), &edits)?;
        reloads(pdf(), &pages)?;
        let width = Sp(1 << 20);
        let session = Doc::new(Body::Session(Session { width }));
        prop_assert!(lawful(&reloads(session, &turns)?));
    }

    #[test]
    fn a_control_undoes_all_it_makes_and_touches_nothing_else(
        control in control(),
        first in world(),
        other in world(),
        ways in (0..4usize, 0..4usize),
        kept in vec(any::<bool>(), 9),
    ) {
        let of = |world: &(Profile, Card, u16), value: &Value| {
            said(&world.0, &world.1, world.2)
                .into_iter()
                .find(|says| says.of(value))
        };
        let states = &control.states;
        let (from, to) = (ways.0 % states.len(), ways.1 % states.len());
        let start = after(&first, &states[from].says);
        let now = |value: &Value| of(&start, value);
        let moves = control.moves(to, &now);
        let made = after(&start, &moves);
        let so = |value: &Value| of(&made, value);
        if !states[to].says.is_empty() {
            let at = control.chosen(&so).unwrap();
            prop_assert_eq!(&states[at].says, &states[to].says);
        }
        let back = after(&made, &control.moves(from, &so));
        prop_assert_eq!(&back, &start, "exactly as it was");
        let changed: Vec<Value> = said(&other.0, &other.1, other.2)
            .into_iter()
            .zip(&kept)
            .filter(|(_, kept)| !**kept)
            .map(|(value, _)| value)
            .collect();
        let since = after(&made, &changed);
        let now = |value: &Value| of(&since, value);
        let let_be = control.moves(from, &now);
        let known = |value: &Value| {
            states
                .iter()
                .any(|state| state.says.contains(value))
        };
        let_be.iter().for_each(|value| {
            let is = of(&since, value).unwrap();
            let own = matches!(is, Value::Own(..));
            assert!(own || known(&is), "changed since, and let be: {is:?}");
        });
    }
}
