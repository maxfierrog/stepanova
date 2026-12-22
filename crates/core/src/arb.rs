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

use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::open;
use crate::codec::seal;
use crate::digest::Print;
use crate::edit::Edit;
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
use crate::meta::Last;
use crate::meta::Meta;
use crate::meta::Root;
use crate::meta::Synced;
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
use crate::richtext::Block;
use crate::richtext::Inline;
use crate::session::Cut;
use crate::session::Effort;
use crate::session::Params;
use crate::session::Reply;
use crate::session::Session;
use crate::session::Stage;
use crate::session::Tier;
use crate::session::Turn;
use crate::shelves::Shelves;
use crate::version::Bump;
use crate::version::Head;
use crate::version::Mint;
use crate::version::Refs;
use crate::version::Semver;
use crate::version::Stamp;
use crate::wire::Again;
use crate::wire::Hello;
use crate::wire::Item;
use crate::wire::Message;
use crate::wire::Request;
use crate::wire::Response;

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

fn portal() -> impl Strategy<Value = Portal> {
    let path = (
        any::<[u8; 16]>(),
        vec(0..40u64, 0..3),
        proptest::option::of(shape()),
    )
        .prop_map(|(doc, chain, shape)| Path {
            chain: chain
                .into_iter()
                .map(GlyphID)
                .collect(),
            sel: shape.map_or(Selector::Whole, Selector::Shape),
            doc: DocID::new(doc),
        });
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

fn meta() -> impl Strategy<Value = Meta> {
    let last = (
        point(),
        proptest::option::of(0..999u32),
        1..800u32,
    )
        .prop_map(|(origin, page, zoom)| Last { origin, page, zoom });
    let flags = (any::<bool>(), any::<bool>());
    let tags = vec((12..40u16, vec(any::<u8>(), 0..4)), 0..3);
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
        tags,
    )
        .prop_map(
            |(title, a, b, (hidden, locked), (last, pages, mints), tags)| {
                let ext = tags
                    .into_iter()
                    .filter(|(tag, _)| tag % 2 == 0 && ![14, 16].contains(tag))
                    .fold(Ext::default(), |ext, (tag, value)| {
                        ext.with(tag, value)
                    });
                let synced = pages.map(|mints| Synced {
                    card: Card {
                        title: title.chars().rev().collect(),
                        created: Stamp(b),
                        hidden: !hidden,
                        locked,
                        last,
                    },
                    mints,
                });
                let roots = [Root::Canvas, Root::Pdf, Root::Session];
                Meta {
                    root: roots[a.rem_euclid(3) as usize],
                    created: Stamp(a),
                    opened: Stamp(b),
                    synced,
                    hidden,
                    locked,
                    pages,
                    title,
                    last,
                    ext,
                    links: Vec::new(),
                    mints,
                }
            },
        )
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
        let docked = (any::<u8>(), items)
            .prop_map(|(edge, items)| Docked { items, edge });
        vec(docked, 0..4)
    };
    let preset = (any::<u16>(), ".{0,12}", panels())
        .prop_map(|(id, name, panels)| Preset { panels, name, id });
    let layout = (0..3usize, panels()).prop_map(|(root, panels)| Layout {
        root: [Root::Canvas, Root::Pdf, Root::Session][root],
        panels,
    });
    let uses = btree_map(
        any::<[u8; 16]>().prop_map(DocID::new),
        any::<u16>(),
        0..4,
    );
    let made = (vec(preset, 0..4), vec(layout, 0..4), uses);
    let lamp = (any::<bool>(), 1..=STEPS, any::<bool>())
        .prop_map(|(boost, step, on)| Lamp { boost, step, on });
    let cut = (1..40u32, any::<bool>(), 0..1000u16);
    let zone = (
        ".{0,12}",
        any::<bool>(),
        option::of(0..4u8),
        lamp,
        vec(cut, 0..6),
        any::<u16>(),
    );
    (open(), open(), clock, asks, hand, made, zone).prop_map(
        |(thumbs, open, clock, asks, hand, made, zone)| Profile {
            settings: Settings {
                thumbs,
                open,
                locked: zone.2,
                idle: zone.5,
                roams: zone.1,
                lamp: zone.3,
                clock,
                asks,
                hand,
            },
            ext: Ext::default(),
            zone: zone.0,
            shelves: shelves(&zone.4),
            presets: made.0,
            layouts: made.1,
            uses: made.2,
        },
    )
}

/// A library divided at each spot of `cuts` that is a section, below or
/// beside, its first part given a share.
fn shelves(cuts: &[(u32, bool, u16)]) -> Shelves {
    let mut shelves = Shelves::default();
    cuts.iter()
        .for_each(|(spot, below, share)| {
            shelves.divide(*spot, *below);
            shelves.share(*spot, *share);
        });
    shelves
}

/// Messages either way, of every kind, carrying entries' cards and versions.
fn message() -> impl Strategy<Value = Message> {
    let hashes = vec(any::<[u8; 4]>().prop_map(|b| Hash::of(&b)), 0..4);
    let numbers = (any::<u64>(), any::<u16>(), 0..12u8);
    (
        meta(),
        hashes,
        any::<[u8; 16]>(),
        numbers,
        "[a-z ]{0,12}",
    )
        .prop_map(|(meta, hashes, id, (n, fields, pick), text)| {
            let doc = DocID::new(id);
            let first = hashes.first().copied();
            let head = first.unwrap_or(Hash::of(b"head"));
            let card = meta.card();
            let mint = Mint {
                number: Semver::next(None, Bump::Minor),
                message: text.clone(),
                time: Stamp(n as i64),
                print: None,
                head,
            };
            let hello = Hello {
                schemas: vec![(Kind::Tree, pick), (Kind::Head, 1)],
                protocol: (fields, fields.saturating_add(1)),
                device: DeviceID::new(id),
                version: text.clone(),
                source: text.clone(),
                tail: Some(n),
            };
            let items = vec![
                Item::Mints {
                    mints: meta.mints.clone(),
                    doc,
                },
                Item::Card {
                    card: card.clone(),
                    doc,
                },
                Item::Head { doc, head },
                Item::Deleted(doc),
            ];
            match pick {
                0 => Message::Request(Request::Commit {
                    base: first,
                    head,
                    doc,
                }),
                1 => Message::Request(Request::Feed {
                    wait: n % 2 == 0,
                    since: n,
                }),
                2 => Message::Request(Request::Card { fields, card, doc }),
                3 => Message::Response(Response::Feed { items, next: n }),
                4 => Message::Response(Response::Conflict { head: first }),
                5 => Message::Request(Request::Mint { mint, doc }),
                6 => Message::Response(Response::Missing(hashes)),
                7 => Message::Request(Request::Hello(hello)),
                8 => Message::Response(Response::Hello(hello)),
                9 => {
                    let again = [Again::Later, Again::Never, Again::Allowed];
                    let again = again[n as usize % 3];
                    Message::Response(Response::refused(again, text))
                },
                10 => Message::Response(Response::Ack { seq: n }),
                11 => Message::Request(Request::Delete(doc)),
                _ => Message::Request(Request::Have(hashes)),
            }
        })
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
        Just(Turn::Reply { label: "l".into() }),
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

/// Applies `edits` to `doc`, checking after each it accepts that its tree
/// loads back as it is.
fn reloads(mut doc: Doc, edits: &[Edit]) -> Result<(), TestCaseError> {
    edits.iter().try_for_each(|edit| {
        if doc.apply(edit).is_err() {
            return Ok(());
        }
        let tree = doc.tree();
        let rebuilt = Doc::from(tree.clone(), doc.next());
        prop_assert_eq!(rebuilt.map(|doc| doc.tree()), Ok(tree));
        Ok(())
    })
}

/// Arbitrary bytes after a valid header for objects of `T`'s kind, so the
/// decoder gets past the header and into the body.
fn bodies<T: Object + 'static>(sample: T) -> impl Strategy<Value = Vec<u8>> {
    let header = seal(&sample)[..2].to_vec();
    vec(any::<u8>(), 0..256)
        .prop_map(move |body| [header.clone(), body].concat())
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
    fn accepted_messages_are_what_the_encoder_writes(
        bytes in bodies(Message::Request(Request::Have(Vec::new())))
    ) {
        if let Ok(message) = open::<Message>(&bytes) {
            prop_assert_eq!(seal(&message), bytes);
        }
    }

    #[test]
    fn messages_round_trip(message in message()) {
        prop_assert_eq!(open::<Message>(&seal(&message)), Ok(message));
    }

    #[test]
    fn accepted_edits_are_what_the_encoder_writes(
        bytes in bodies(Edit::Remove { id: GlyphID(0) })
    ) {
        if let Ok(edit) = open::<Edit>(&bytes) {
            prop_assert_eq!(seal(&edit), bytes);
        }
    }

    #[test]
    fn accepted_trees_are_what_the_encoder_writes(
        bytes in bodies(Tree::leaf(GlyphID(0), Body::Canvas))
    ) {
        if let Ok(tree) = open::<Tree>(&bytes) {
            prop_assert_eq!(seal(&tree), bytes);
        }
    }

    #[test]
    fn values_round_trip(edit in edit(), meta in meta(), profile in profile()) {
        prop_assert_eq!(open::<Edit>(&seal(&edit)), Ok(edit));
        prop_assert_eq!(open::<Meta>(&seal(&meta)), Ok(meta));
        prop_assert_eq!(open::<Profile>(&seal(&profile)), Ok(profile));
    }

    #[test]
    fn pdf_edits_keep_the_page_arena_whole(edits in vec(page_edit(), 1..24)) {
        let media = Hash::of(b"pdf");
        let arrange = Arrange::Column;
        let mut doc = Doc::new(Body::Pdf(Pdf { media, arrange }));
        edits.iter().try_for_each(|edit| {
            let before = doc.tree();
            let Ok(inverse) = doc.apply(edit) else {
                let unchanged = doc.tree() == before;
                prop_assert!(unchanged, "a refusal changes nothing");
                return Ok(());
            };
            let after = doc.tree();
            let pages: Vec<GlyphID> =
                after.kids.iter().map(|kid| kid.id).collect();
            let mut sorted = pages.clone();
            sorted.sort();
            prop_assert_eq!(&pages, &sorted, "pages in ascending order");
            prop_assert!(after.kids.iter().all(|page| !page.kids.is_empty()));
            prop_assert!(doc.next() < 1 << 63);
            doc.apply(&inverse).unwrap();
            prop_assert_eq!(doc.tree(), before);
            doc.apply(edit).unwrap();
            Ok(())
        })?;
    }

    #[test]
    fn a_session_keeps_its_rules_whatever_it_is_sent(
        edits in vec(session_edit(), 1..32),
    ) {
        let width = Sp(1 << 20);
        let mut doc = Doc::new(Body::Session(Session { width }));
        edits.iter().for_each(|edit| drop(doc.apply(edit)));
        prop_assert!(lawful(&doc));
    }

    #[test]
    fn every_accepted_edit_leaves_a_tree_that_loads(
        edits in vec(edit(), 1..24),
        pages in vec(page_edit(), 1..24),
        turns in vec(session_edit(), 1..32),
    ) {
        reloads(Doc::new(Body::Canvas), &edits)?;
        let pdf = Pdf {
            media: Hash::of(b"pdf"),
            arrange: Arrange::Column,
        };
        reloads(Doc::new(Body::Pdf(pdf)), &pages)?;
        let width = Sp(1 << 20);
        reloads(Doc::new(Body::Session(Session { width })), &turns)?;
    }

    #[test]
    fn inverses_restore_the_tree(edits in vec(edit(), 1..24)) {
        let mut doc = Doc::new(Body::Canvas);
        edits.iter().try_for_each(|edit| {
            let before = doc.tree();
            let Ok(inverse) = doc.apply(edit) else {
                let unchanged = doc.tree() == before;
                prop_assert!(unchanged, "a refusal changes nothing");
                return Ok(());
            };
            doc.apply(&inverse).unwrap();
            prop_assert_eq!(doc.tree(), before);
            doc.apply(edit).unwrap();
            Ok(())
        })?;
    }
}
