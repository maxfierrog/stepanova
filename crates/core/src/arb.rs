//! # Arb Module
//!
//! Property tests over the format: random values of its types, and the
//! properties every decoder and every edit must keep. Decoders never panic,
//! what one reads is written and read the same, an edit's inverse restores
//! the tree, and every edit a document accepts leaves a tree that loads back
//! as it is. A value is a pinned one with a byte changed, and then whatever
//! its decoder takes: a type added to the format is tried as soon as one of
//! it is pinned. What a decoder refuses by a rule of its own, such values
//! never show: so what a hand makes, by the same calls the tablet makes it
//! by, is tried as well.

use proptest::collection::vec;
use proptest::prelude::*;

use std::convert::identity;
use std::fmt::Debug;
use std::iter;
use std::sync::LazyLock;

use crate::applet::Control;
use crate::applet::Look;
use crate::applet::State;
use crate::applet::Value;
use crate::bundle::Bundle;
use crate::capture::Source;
use crate::capture::capture;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Object;
use crate::codec::open;
use crate::codec::seal;
use crate::config::Part as Of;
use crate::config::Piece;
use crate::edit::Edit;
use crate::entry::Fact;
use crate::epub::Epub;
use crate::epub::Setting;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Shape;
use crate::geom::Sp;
use crate::glyph::Arrange;
use crate::glyph::Body;
use crate::glyph::Brush;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Highlight;
use crate::glyph::Paint;
use crate::glyph::Pdf;
use crate::glyph::Spot;
use crate::glyph::Stroke;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;
use crate::meta::Meta;
use crate::meta::Root;
use crate::parcel::Left;
use crate::parcel::Terms;
use crate::parcel::closed;
use crate::path::Extractor;
use crate::path::Quote;
use crate::path::Span;
use crate::portal::Buffer;
use crate::portal::Stamped;
use crate::profile::Profile;
use crate::session::Session;
use crate::session::Turn;
use crate::shelves::Page;
use crate::spaces::Spaces;
use crate::version::Head;
use crate::version::Refs;
use crate::version::Semver;
use crate::version::Stamp;
use crate::wire::Message;
use crate::wire::Response;

/* CONSTANTS */

/// How far from the corner of a page a hand writes, at most.
const FAR: i64 = 1 << 40;
/// How many bytes are tried before a value is given up.
const TRIES: usize = 60;

/// The parts of a device's configuration the controls below are of.
const PARTS: [Of; 5] = [
    Of::Answers,
    Of::Layout(Root::Pdf),
    Of::Pages,
    Of::Clock,
    Of::Uses,
];

/// Every pinned object, and every edit that makes, sets or removes a glyph
/// of a pinned tree.
static PINNED: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    let hex = |line: &str| line.split(" | ").nth(1).map(bytes);
    let pinned: Vec<Vec<u8>> = include_str!("../tests/vectors.txt")
        .lines()
        .filter_map(hex)
        .collect();
    let trees = pinned
        .iter()
        .filter_map(|bytes| open(bytes).ok());
    let edits: Vec<Vec<u8>> = trees.flat_map(edits).collect();
    [pinned, edits].concat()
});

/* STRATEGIES */

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex
        .chars()
        .filter_map(|digit| Some(digit.to_digit(16)? as u8))
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair[1])
        .collect()
}

/// The edits, sealed, that make, set and remove each glyph below `tree`.
fn edits(tree: Tree) -> Vec<Vec<u8>> {
    let parent = tree.id;
    tree.kids
        .into_iter()
        .flat_map(|kid| {
            let (id, body) = (kid.id, kid.body.clone());
            let own = [
                Edit::insert(parent, 0, kid.clone()),
                Edit::Set { id, body },
                Edit::Remove { id },
            ];
            let own = own.iter().map(seal);
            own.chain(edits(kid))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Bytes drawn from `seed`, most of them small.
fn dice(mut seed: u64) -> impl FnMut() -> usize {
    move || {
        seed = seed
            .wrapping_add(1)
            .wrapping_mul(0x5851_f42d_4c95_7f2d);
        let roll = (seed >> 40) as usize;
        roll % [6, 6, 32, 256][(seed >> 60) as usize % 4]
    }
}

/// The `T` that `seed` makes of a pinned one: a byte of it is changed, or
/// all from there on dropped, and its decoder says what may follow, asking
/// for more or refusing what it has.
fn made<T: Object>(seed: u64) -> Option<T> {
    let mut dice = dice(seed);
    let pinned: Vec<&Vec<u8>> = PINNED
        .iter()
        .filter(|bytes| bytes[0] == T::KIND as u8)
        .collect();
    let mut bytes = pinned[seed as usize % pinned.len()].clone();
    let at = 2 + (seed >> 20) as usize % (bytes.len() - 2);
    match dice() % 4 {
        0 => bytes.truncate(at),
        1 => drop(bytes.remove(at)),
        2 => bytes.insert(at, dice() as u8),
        _ => bytes[at] = dice() as u8,
    }
    iter::repeat_with(|| {
        let read = open(&bytes);
        let back = match read {
            Err(Error::Truncated) => 0,
            _ => 2 + dice() % 2,
        };
        bytes.truncate((bytes.len() - back).max(2));
        bytes.push(dice() as u8);
        read.ok()
    })
    .take(TRIES)
    .find_map(identity)
}

/// Values of `T`, unlike any pinned.
fn any_of<T: Object + Debug>() -> impl Strategy<Value = T> {
    any::<u64>().prop_filter_map("no value", made)
}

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
    let card =
        (any_of::<Card>(), any::<bool>()).prop_map(|(mut card, tagged)| {
            card.put(Fact::Tag("Rivers".into(), tagged));
            card
        });
    let profile =
        (any_of::<Profile>(), spaces()).prop_map(|(mut profile, spaces)| {
            profile.put(Piece::Spaces(spaces));
            profile
        });
    (profile, card, 0..3u16)
}

/// Spaces within one another any way they can be said to be, some removed,
/// and what is filed in them.
fn spaces() -> impl Strategy<Value = Spaces> {
    let space = (1..6u16, 0..6u16, 0..3usize, any::<bool>());
    let filed = vec((0..4u8, 0..6u16), 0..4);
    (vec(space, 0..6), filed).prop_map(|(all, filed)| {
        let mut spaces = Spaces::default();
        all.into_iter()
            .for_each(|(id, within, n, gone)| {
                spaces.seat(id, ["Rivers", "Lakes", "Seas"][n], within);
                spaces.divide(id, vec![Page::default(); 2 * n]);
                gone.then(|| spaces.remove(id));
            });
        filed
            .into_iter()
            .for_each(|(doc, id)| spaces.file(DocID::new([doc; 16]), id));
        spaces
    })
}

/// A control of some of all that [`said`] tells of.
fn control() -> impl Strategy<Value = Control> {
    let looks = [
        Look::Button,
        Look::Choice,
        Look::Steps,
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

/// What a hand that goes by `spots`, three at least, may make: ink there,
/// drawn on something at `place`; that ink, copied by a lasso; and words
/// marked from each spot to the next.
fn by_hand(spots: &[Spot], paint: Paint, place: Place) -> [Tree; 3] {
    let brush = Brush {
        version: 1,
        min: Sp(1),
        max: Sp(2),
    };
    let ink = Stroke::new(brush, paint, spots).unwrap();
    let ink = Tree {
        place,
        ..Tree::leaf(GlyphID(1), Body::Stroke(ink))
    };
    let mut doc = Doc::new(Body::Canvas);
    doc.apply(&Edit::insert(GlyphID::ROOT, 0, ink.clone()))
        .unwrap();
    let points: Vec<Point> = spots
        .iter()
        .map(|spot| spot.at)
        .collect();
    let quads = points
        .windows(2)
        .map(|ends| (0, Shape::Lasso(ends.to_vec()).bounds()))
        .collect();
    let source = Source {
        version: Stamped {
            number: Semver::default(),
            head: Hash::of(b"head"),
        },
        doc: DocID::new([1; 16]),
        cite: String::new(),
        when: Stamp(0),
    };
    let lasso = Shape::Lasso(points);
    let all = (&lasso, &[ink.id][..]);
    let copy = capture(&doc, (GlyphID::ROOT, None), all, &source, true);
    let span = Span {
        extractor: Extractor::default(),
        quote: Quote::default(),
        from: 0,
        to: 1,
        quads,
    };
    let marked = Body::Highlight(Highlight { span, paint });
    [ink, copy.unwrap(), Tree::leaf(GlyphID(2), marked)]
}

/// Checks that `value` is written the same once it is read back, and is as
/// it was, but for what `plain` drops.
fn kept<T: Object + Debug + PartialEq>(
    mut value: T,
    plain: fn(&mut T),
) -> Result<(), TestCaseError> {
    let written = seal(&value);
    let mut read = open::<T>(&written).unwrap();
    prop_assert_eq!(seal(&read), written);
    plain(&mut value);
    plain(&mut read);
    prop_assert_eq!(read, value);
    Ok(())
}

/* PROPERTIES */

proptest! {
    #[test]
    fn what_reads_is_written_and_read_the_same(
        notes in (any_of::<Tree>(), any_of::<Edit>(), any_of::<Buffer>()),
        versions in (any_of::<Head>(), any_of::<Refs>(), any_of::<Card>()),
        own in (any_of::<Meta>(), any_of::<Profile>()),
        bundle in any_of::<Bundle>(),
        message in any_of::<Message>(),
    ) {
        kept(notes.0, |_| ())?;
        kept(notes.1, |_| ())?;
        kept(notes.2, |_| ())?;
        kept(versions.0, |_| ())?;
        kept(versions.1, |_| ())?;
        kept(versions.2, |_| ())?;
        kept(own.0, |meta| meta.ext = Ext::default())?;
        kept(own.1, |profile| profile.ext = Ext::default())?;
        kept(bundle, |_| ())?;
        kept(message, |message| {
            if let Message::Response(
                Response::Feed { items, .. } | Response::News { items, .. },
                _,
            ) = message
            {
                items.unread = 0;
            }
        })?;
    }

    #[test]
    fn what_a_hand_makes_is_read_as_it_was(
        spots in vec((-FAR..FAR, -FAR..FAR, any::<u16>()), 3..40),
        (num, den) in (1..9u32, 1..9u32),
        paint in (0..3u8, 0..3u8),
    ) {
        let spots: Vec<Spot> = spots
            .into_iter()
            .map(|(x, y, pressure)| Spot {
                at: Point::new(Sp(x), Sp(y)),
                pressure,
            })
            .collect();
        let paint = Paint { tone: paint.0, color: paint.1 };
        let place = Place::new(num, den, spots[0].at).unwrap();
        by_hand(&spots, paint, place)
            .into_iter()
            .try_for_each(|tree| kept(tree, |_| ()))?;
    }

    #[test]
    fn inverses_restore_the_tree_and_keep_the_page_arena_whole(
        edits in vec(any_of::<Edit>(), 1..24),
        marks in vec(any_of::<Edit>(), 1..24),
        book in vec(any_of::<Edit>(), 1..24),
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
        edits in vec(any_of::<Edit>(), 1..24),
        pages in vec(any_of::<Edit>(), 1..24),
        turns in vec(any_of::<Edit>(), 1..32),
        book in vec(any_of::<Edit>(), 1..24),
    ) {
        reloads(Doc::new(epub(Setting::default())), &book)?;
        reloads(Doc::new(Body::Canvas), &edits)?;
        reloads(pdf(), &pages)?;
        let width = Sp(1 << 20);
        let session = Doc::new(Body::Session(Session { width }));
        prop_assert!(lawful(&reloads(session, &turns)?));
    }

    #[test]
    fn what_is_cut_loose_loads_and_stays_as_it_is(
        tree in any_of::<Tree>(),
        turns in vec(any_of::<Edit>(), 1..32),
        next in 1..u64::MAX / 4,
    ) {
        let width = Sp(1 << 20);
        let session = Doc::new(Body::Session(Session { width }));
        let session = reloads(session, &turns)?;
        let known = |doc: DocID| {
            let one = DocID::new([1; 16]);
            (doc == DocID::new([4; 16]) || doc == one).then_some(one)
        };
        let terms = Terms {
            cuts: &|raster, _, _| Some(raster),
            prose: &str::to_owned,
            known: &known,
        };
        let docs = [Doc::from(tree, next).ok(), Some(session)];
        docs.into_iter().flatten().try_for_each(|doc| {
            let strange = matches!(
                doc.body(GlyphID::ROOT),
                Some(Body::Opaque(_) | Body::Applet(_) | Body::Page)
            );
            if strange {
                return Ok(());
            }
            let (loose, _) = closed(&doc, &terms).unwrap();
            let (again, left) = closed(&loose, &terms).unwrap();
            prop_assert_eq!(again.tree(), loose.tree());
            prop_assert_eq!(left, Left::default(), "nothing more is left");
            Ok(())
        })?;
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
        let paged = |value: &Value| {
            matches!(value, Value::Config(Piece::Pages(_)))
        };
        let so = |says: &Value| {
            let own = matches!(says, Value::Own(..));
            let is = of(&since, says);
            own || paged(says) || is.is_some_and(|is| is.same(says))
        };
        let holds = states
            .iter()
            .any(|state| state.says.iter().all(so));
        prop_assert!(let_be.is_empty() || holds, "all of it, or nothing");
        let pages = |value: &Value| match value {
            Value::Config(Piece::Pages(pages)) => pages.clone(),
            _ => Vec::new(),
        };
        let theirs: Vec<Page> = states
            .iter()
            .flat_map(|state| &state.says)
            .flat_map(pages)
            .collect();
        let others = |value: &Value| {
            let mut pages = pages(value);
            pages.retain(|page| !theirs.iter().any(|one| one.kin(page)));
            pages
        };
        let_be
            .iter()
            .filter(|value| paged(value))
            .for_each(|value| {
                let is = of(&since, value).unwrap();
                assert_eq!(others(&is), others(value), "let be");
            });
    }
}
