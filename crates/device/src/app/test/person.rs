//! # Person Module
//!
//! Someone who does whatever comes to mind, on a real screen and a real
//! store: writes, taps what shows, drags, turns the tablet, puts it to
//! sleep, asks the agent and uses the bubbles it leaves, undoes it all, and
//! starts the tablet again. Whatever that is, the panel shows what the app
//! would draw anew, the store holds what the app does, and what is undone is
//! as it was.

use super::*;

use std::collections::BTreeMap;
use std::iter;
use std::sync::mpsc::Sender;

use stepanova_core::codec::open;
use stepanova_core::config::Part as Of;
use stepanova_core::meta::Card;
use stepanova_core::panels::standard;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_ui::geom::PANEL;

use crate::reader::worker::Done;
use crate::screen::test::Slate;
use crate::sync::trial::Dice;
use crate::sync::trial::seeds;

/* CONSTANTS */

/// How many pixels may be otherwise than drawn anew: ink is let into the
/// round corners of a button only as the page is drawn.
const FEW: usize = 60;

/// The documents there are at first.
const LETTER: DocID = DocID::new([7; 16]);
const BOOK: DocID = DocID::new([8; 16]);

/// How many steps a hand takes from one place to the next.
const STEPS: i32 = 8;

/// How long someone may wait before they do more, in milliseconds: not at
/// all, until the hand rests, until a note is backed up, and until the
/// tablet sleeps.
const WAITS: [u64; 8] = [
    0, 300, 900, 2_000, 2_000, 61_000, 601_000, 1_500_000,
];

/// The settings that are one of a few.
const CHOICES: [Of; 9] = [
    Of::Answers,
    Of::Locked,
    Of::Thumbs,
    Of::Effort,
    Of::Clock,
    Of::Tier,
    Of::Open,
    Of::Hand,
    Of::Idle,
];

/* STRUCTURES */

/// Someone at a tablet: what the app tells the screen and the page worker,
/// how often each kind of thing was tapped, and all that was done, to tell
/// it by if anything fails.
struct Person {
    taps: BTreeMap<String, usize>,
    heard: Receiver<Report>,
    inputs: Receiver<Input>,
    pages: Receiver<Job>,
    done: Vec<String>,
    slate: Slate,
    dice: Dice,
    app: App,
    dir: Stocked,
}

/* IMPLEMENTATIONS */

impl Person {
    /// The one `seed` makes, with a letter of three pages and a book in the
    /// library.
    fn new(seed: u64) -> Self {
        let (dir, tasks) = Stocked::new();
        let (app, inputs, pages, heard) =
            begun(tasks, Vec::new(), Profile::default());
        let mut person = Self {
            done: vec![format!("person {seed}")],
            dice: Dice::new(seed),
            taps: BTreeMap::new(),
            slate: Slate::new(),
            inputs,
            heard,
            pages,
            app,
            dir,
        };
        let ports = &person.app.ports;
        let page = |n| {
            let to = format!("<a href='p{}.xhtml'>On</a>", 1 - n);
            format!("<h1>Part {n}</h1><p>{to} {}</p>", counted(900))
        };
        let pages = [page(0), page(1)];
        let pages = pages
            .each_ref()
            .map(String::as_str);
        let epub = pack::book(("A Book", "Ann"), &pages, &[]);
        let files = [
            (
                LETTER,
                letter(3),
                Root::Pdf,
                Body::pdf as fn(Hash) -> Body,
            ),
            (BOOK, epub, Root::Epub, Body::epub),
        ];
        let filed = files.map(|(doc, file, root, body)| {
            let content = Doc::new(body(ports.put(file).unwrap()));
            let meta = Meta {
                root,
                ..Meta::new(format!("{root:?}"), Stamp(0))
            };
            ports
                .fork(doc, meta.clone(), &content)
                .unwrap();
            (doc, meta)
        });
        filed
            .into_iter()
            .for_each(|(doc, meta)| {
                person
                    .app
                    .shelf
                    .file(doc, meta, None);
            });
        person.act([Report::News(News::Link(Reach::Up))]);
        person
    }

    /// Has the app take `reports`, the screen what the app tells it, and the
    /// app what comes of that, until nothing does.
    fn act(&mut self, reports: impl IntoIterator<Item = Report>) {
        reports
            .into_iter()
            .for_each(|report| self.app.step([report]));
        self.inputs
            .try_iter()
            .for_each(|input| match input {
                Input::Cmd(cmd) => self.slate.told(cmd),
                Input::Pen(_) => {},
            });
        let more: Vec<Report> = self
            .slate
            .heard
            .try_iter()
            .chain(rendered(&self.pages))
            .chain(self.heard.try_iter())
            .collect();
        if !more.is_empty() {
            self.act(more);
        }
    }

    /// Has the hand do `events`, one after another.
    fn does(&mut self, events: Vec<Event>) {
        self.done
            .push(format!("{events:?}"));
        self.act(
            events
                .into_iter()
                .map(Report::Input),
        );
    }

    /// Does one thing, and checks what must hold.
    fn turn(&mut self) {
        match self.dice.roll(20) {
            0..=3 => self.write(),
            4..=9 => self.tap(|_| true),
            10..=12 => self.tap(leads),
            13 => self.slide(),
            14 => self.hold(),
            15..=16 => self.answer(),
            17 => self.choose(),
            18 => self.undo(),
            _ => self.again(),
        }
        let time = self.dice.pick(&WAITS).unwrap();
        self.rest(Duration::from_millis(time));
        self.check();
        if self.app.asleep.is_some() {
            self.does(vec![Event::Wake]);
            self.check();
        }
    }

    /// Has `time` pass, and what waited for that happen, but for the search
    /// for where the tablet is.
    fn rest(&mut self, time: Duration) {
        self.done
            .push(format!("rests {time:?}"));
        clock::pass(time);
        self.app.seek = clock::instant() + SEEK;
        self.app.due();
        self.act([]);
        let unset = |app: &App| {
            let content = app.desk.content();
            let root = content.map(|content| content.tree().body);
            let book = matches!(root, Some(Body::Epub(_)));
            book && app.desk.sheet.paging().is_none()
        };
        while unset(&self.app) {
            let next = self
                .heard
                .recv_timeout(Duration::from_secs(60));
            self.act([next.unwrap()]);
        }
    }

    fn point(&mut self) -> Point {
        let (w, h) = self.app.size;
        let mut below = |n: i32| self.dice.roll(n as usize) as i32;
        Point::new(below(w), below(h))
    }

    /// Where on the panel `at` of the screen is.
    fn on(&self, at: Point) -> Point {
        self.app
            .turn
            .panel(at, self.app.panel)
    }

    /// Draws the pen, or its eraser, through some points; it may rest at the
    /// last one before it lifts.
    fn write(&mut self) {
        let wide = 40 + self.dice.roll(400) as i32;
        let (w, h) = self.app.size;
        let mut path = vec![self.point()];
        (0..2 + self.dice.roll(4)).for_each(|n| {
            let mut by = || self.dice.roll(2 * wide as usize) as i32 - wide;
            let (x, y) = (path[n].x + by(), path[n].y + by());
            path.push(Point::new(x.clamp(0, w - 1), y.clamp(0, h - 1)));
        });
        let (rubs, rests) = (self.dice.roll(6) == 0, self.dice.roll(4) == 0);
        self.done
            .push(format!("writes {path:?} {rubs} {rests}"));
        let far = |a, b, n| a + (b - a) * n / STEPS;
        let went: Vec<Point> = path
            .windows(2)
            .flat_map(|pair| (0..=STEPS).map(move |n| (pair[0], pair[1], n)))
            .map(|(a, b, n)| Point::new(far(a.x, b.x, n), far(a.y, b.y, n)))
            .collect();
        let last = went[went.len() - 1];
        let wait = if rests { 900 } else { 5 };
        let moves = went
            .iter()
            .map(|at| (*at, true, 5));
        moves
            .chain([(last, true, wait), (last, false, 5)])
            .for_each(|(at, down, later)| {
                let at = self.on(at);
                let later = Duration::from_millis(later);
                self.slate
                    .touch(at, (down, rubs), later);
            });
        self.handed(&went);
    }

    /// Has the app take what the screen tells it, any ink of which lies
    /// where the pen `went`.
    fn handed(&mut self, went: &[Point]) {
        let told: Vec<Report> = self
            .slate
            .heard
            .try_iter()
            .collect();
        let view = self.app.desk.seen();
        let near = |a: Point, b: Point| (a.x - b.x).abs() + (a.y - b.y).abs();
        told.iter()
            .filter_map(|report| match report {
                Report::Pen(
                    Pen::Stroke(_, ink) | Pen::Snap { wet: ink, .. },
                ) => Some(ink),
                _ => None,
            })
            .flat_map(|ink| ink.spots())
            .map(|spot| view.px(spot.at))
            .for_each(|spot| {
                let by = went
                    .iter()
                    .any(|at| near(*at, spot) < 6);
                assert!(by, "ink at {spot:?}, where no pen went");
            });
        self.act(told);
    }

    /// Taps, or presses, what shows that is `of` interest, of the kind
    /// tapped least so far.
    fn tap(&mut self, of: fn(&Id) -> bool) {
        let kind = |id: &Id| {
            let named = format!("{id:?}").replace("DocID(", "0");
            let end = named.find(|c: char| c.is_ascii_digit());
            named[..end.unwrap_or(named.len())].to_owned()
        };
        let start = self.dice.roll(100);
        let ids = self.app.scene.ids();
        let next = ids
            .iter()
            .cycle()
            .skip(start)
            .take(ids.len())
            .filter(|id| of(id) && !shuns(id))
            .min_by_key(|id| self.taps.get(&kind(id)));
        let Some(id) = next else {
            return;
        };
        *self
            .taps
            .entry(kind(id))
            .or_default() += 1;
        match self.dice.roll(8) {
            0 => self.press(*id),
            _ => drop(self.touch(*id)),
        }
    }

    fn press(&mut self, id: Id) {
        if let Some(at) = self.app.scene.find(id) {
            let press = Event::Press(self.on(at));
            self.does(vec![Event::Fingers(1), press, Event::Fingers(0)]);
        }
    }

    /// Taps `id`, if it shows; whether what is open is changed.
    fn touch(&mut self, id: impl Into<Id>) -> bool {
        let id = id.into();
        let Some(at) = self.app.scene.find(id) else {
            return false;
        };
        self.done
            .push(format!("taps {id:?}"));
        let was = self.tree();
        self.act([Event::Tap(self.on(at)).into()]);
        self.app.tapped = None;
        self.tree() != was
    }

    /// Drags a finger, spreads or closes two, or swipes in from an edge.
    fn slide(&mut self) {
        let [a, b, c, d] = [(); 4].map(|()| {
            let at = self.point();
            self.on(at)
        });
        let (w, h) = self.app.size;
        let way = self.dice.roll(4);
        let edge = |x: i32, to| [x, to].map(|x| self.on(Point::new(x, h / 2)));
        let events = match way {
            0 => vec![
                Event::Fingers(1),
                Event::Dragging { from: a, to: b },
                Event::Dragging { from: a, to: c },
                Event::Drag { from: a, to: c },
            ],
            1 => {
                let (from, to) = ([a, b], [c, d]);
                vec![
                    Event::Fingers(2),
                    Event::Pinching { from, to },
                    Event::Pinch { from, to },
                ]
            },
            2 => vec![Event::Swipe(Side::Left, edge(10, 600))],
            _ => vec![Event::Swipe(Side::Right, edge(w - 10, w - 600))],
        };
        self.does(events);
    }

    /// Holds the tablet another way, or puts it to sleep and wakes it.
    fn hold(&mut self) {
        let ways = [
            Facing::Up,
            Facing::Left,
            Facing::Right,
            Facing::Down,
        ];
        let events = match self.dice.pick(&ways) {
            Some(way) if self.dice.roll(3) > 0 => vec![Event::Turn(way)],
            _ => vec![Event::Power, Event::Power],
        };
        self.does(events);
    }

    /// Undoes some of what was done, and does it again: all is as it was.
    fn undo(&mut self) {
        let before = self.tree();
        let taps = 1 + self.dice.roll(4);
        let mut times = |id| {
            iter::repeat_with(|| self.touch(id))
                .take(taps)
                .take_while(|changed| *changed)
                .count()
        };
        if times(panels::Id::Undo) == times(panels::Id::Redo) {
            assert_eq!(self.tree(), before, "undone and done again");
        }
    }
}

/* Utilities for Person: the agent, as it answers and is used */

impl Person {
    /// Has the agent answer a question it was asked, with a bubble.
    fn answer(&mut self) {
        self.app.ports.flush();
        let listed = String::from_utf8(self.dir.file("asking")).unwrap();
        let asked: Vec<Asked> = listed
            .lines()
            .filter_map(Asked::parse)
            .collect();
        let Some(asked) = self.dice.pick(&asked) else {
            return;
        };
        let source = "It is so and so. ".repeat(1 + self.dice.roll(90));
        let link = Inline::link(LETTER, "On Rivers".into());
        let para = vec![Inline::Text(source.clone()), link];
        let parts = (0..1 + self.dice.roll(3))
            .filter_map(|_| self.control())
            .collect();
        let answer = Answer {
            context: Hash::of(format!("{}", self.done.len()).as_bytes()),
            applets: vec![Applet {
                own: vec![0],
                parts,
            }],
            reply: session::Reply {
                blocks: vec![Block::Para(para)],
                source,
            },
            label: "Sonnet · medium".into(),
        };
        let state = match self.dice.roll(6) {
            0 => JobState::Failed("It did not work.".into()),
            _ => JobState::Done(answer),
        };
        self.done
            .push(format!("answers {asked}: {state:?}"));
        self.act([Report::News(News::Answered(asked, state))]);
    }

    /// A control of up to two things: of how they are, as the server has the
    /// first state be, and of how they might be.
    fn control(&mut self) -> Option<Part> {
        let mut things: Vec<(Value, Value)> = (0..2)
            .filter_map(|_| {
                let to = self.value();
                let is = self.now(&to)?;
                (is != to).then_some((is, to))
            })
            .collect();
        things.dedup_by(|a, b| a.0.of(&b.0));
        let (is, to) = things.into_iter().unzip();
        let states: Vec<Vec<Value>> = vec![is, to];
        let looks = [
            applet::Look::Button,
            applet::Look::Switch,
            applet::Look::Check,
            applet::Look::Choice,
        ];
        let look = self.dice.pick(&looks)?;
        (!states[0].is_empty()).then(|| control(look, states))
    }

    /// How what `value` says something of is: a bubble's own begins as 0.
    fn now(&self, value: &Value) -> Option<Value> {
        let things = self.app.things_of(&[value]);
        match value {
            Value::Own(n, _) => Some(Value::Own(*n, 0)),
            _ => things.values.into_iter().next(),
        }
    }

    /// How something might be.
    fn value(&mut self) -> Value {
        let docs: Vec<DocID> = self.cards().into_keys().collect();
        let doc = self
            .dice
            .pick(&docs)
            .unwrap_or(LETTER);
        let roots = [Root::Canvas, Root::Session, Root::Epub, Root::Pdf];
        let root = self.dice.pick(&roots).unwrap();
        let n = self.dice.roll(100);
        let named = format!("Name {}", n % 5);
        let panels = standard(roots[n % 4])[n % 2..].to_vec();
        let part = CHOICES[n % CHOICES.len()];
        match self.dice.roll(9) {
            0 => Value::Own(0, 1 + n as u16),
            7 => Value::Config(Piece::Spaces(self.housed(doc, named))),
            1 => Value::Entry(doc, Fact::Title(named)),
            2 => Value::Entry(doc, Fact::Hidden(n.is_multiple_of(2))),
            3 => Value::Entry(doc, Fact::Tag(named, n.is_multiple_of(2))),
            4 => Value::Config(Piece::Layout(root, Some(panels))),
            5 => {
                let section = Section {
                    filter: Filter::Tag(named),
                    ..Section::default()
                };
                let page = Page::upright(Shelves::Section(section));
                let pages = vec![Page::default(), page];
                Value::Config(Piece::Pages(pages))
            },
            _ => match part.choices().get(n % 3) {
                Some(piece) => Value::Config(piece.clone()),
                None => Value::Own(0, 1),
            },
        }
    }

    /// The spaces of the library, as they might be: one more, called `name`,
    /// one gone, or `doc` in another.
    fn housed(&mut self, doc: DocID, name: String) -> Spaces {
        let profile = &self.app.settings.profile;
        let (mut spaces, new) = (profile.spaces.clone(), profile.offered());
        let all = spaces.below(HOME);
        let [at, to] = [0, 1].map(|_| self.dice.pick(&all).unwrap());
        match (self.dice.roll(3), new) {
            (0, _) => spaces.remove(at),
            (1, Some(new)) => {
                let name = spaces.called(new, &name, at);
                spaces.seat(new, &name, at);
                spaces.file(doc, new);
            },
            _ => spaces.file(doc, to),
        }
        spaces.tidy()
    }

    /// Uses a control of a bubble that shows, then may put it back: all is
    /// as it was.
    fn choose(&mut self) {
        let ids = self.app.scene.ids();
        let states: Vec<(GlyphID, (u16, u16))> = ids
            .into_iter()
            .filter(|id| self.app.scene.find(*id).is_some())
            .filter_map(|id| match id {
                Id::Canvas(desk::Id::State(bubble, choice)) => {
                    Some((bubble, choice))
                },
                _ => None,
            })
            .collect();
        let Some((bubble, (n, to))) = self.dice.pick(&states) else {
            return;
        };
        let was = self.chosen(bubble, n);
        let before = (self.app.settings.profile.clone(), self.cards());
        self.touch(desk::Id::State(bubble, (n, to)));
        assert_eq!(self.chosen(bubble, n), Some(to), "chosen");
        self.rest(HAND);
        self.check();
        let back = was.map(|was| desk::Id::State(bubble, (n, was)));
        if back.is_some_and(|back| self.touch(back)) {
            let after = &self.app.settings.profile;
            assert_eq!(after.changes(&before.0), [], "put back");
            assert_eq!(self.cards(), before.1, "put back");
        }
    }

    /// The state control `n` of `bubble` is in.
    fn chosen(&self, bubble: GlyphID, n: u16) -> Option<u16> {
        let content = self.app.desk.content()?;
        let Some(Body::Applet(applet)) = content.body(bubble) else {
            return None;
        };
        let now = |value: &Value| applet.now(value, &|value| self.now(value));
        let control = *applet
            .controls()
            .get(usize::from(n))?;
        control
            .chosen(&now)
            .map(|at| at as u16)
    }
}

/* Utilities for Person: what must hold */

impl Person {
    /// The library's documents, and the open one, as the app has them.
    fn cards(&self) -> BTreeMap<DocID, Card> {
        let docs = self.app.shelf.docs().into_iter();
        docs.chain(self.app.desk.doc())
            .filter_map(|doc| Some((doc, self.app.entry(doc)?.card())))
            .collect()
    }

    /// What is open, unless it is a past version.
    fn tree(&self) -> Option<Tree> {
        self.app
            .desk
            .content()
            .map(Doc::tree)
    }

    /// Checks that the store has what is open and what is set, that the pen
    /// taps wherever there is no note, and that the panel shows what the app
    /// draws.
    fn check(&mut self) {
        if let Some((doc, tree)) = self
            .app
            .desk
            .doc()
            .zip(self.tree())
        {
            let held = self.app.ports.look(doc).unwrap();
            assert_eq!(held.doc.tree(), tree, "kept");
        }
        self.app.ports.look(LETTER);
        let kept = open::<Profile>(&self.dir.file("profile"));
        let kept = kept.unwrap_or_default();
        let set = &self.app.settings.profile;
        assert_eq!(set.changes(&kept), [], "kept");
        let screen = self.app.area();
        let taps = self
            .app
            .scene
            .holes()
            .contains(&screen);
        assert!(
            taps || self.app.view == View::Note,
            "the pen taps"
        );
        self.shows();
    }

    /// The panel shows what the app would draw anew, but for what the pen
    /// writes yet.
    fn shows(&mut self) {
        let screen = self.app.area();
        let Some(shown) = self.slate.shown() else {
            return;
        };
        let strip = self.app.strip(screen, Class::Page);
        let (turn, panel) = (self.app.turn, self.app.panel);
        let anew = match turn {
            Facing::Up => strip.pixels,
            _ => {
                turn.pixels(screen, &strip.pixels, panel)
                    .1
            },
        };
        let odd = odd(&anew, &shown);
        assert!(odd.len() < FEW, "not as drawn anew: {odd:?}");
    }

    /// Has the tablet start again, all of a sudden or not: all is as it was.
    fn again(&mut self) {
        let sudden = self.dice.roll(2) == 0;
        self.done
            .push(format!("starts again, sudden: {sudden}"));
        self.app.forget();
        if !sudden {
            self.app.leave(false);
        }
        let before = (self.app.settings.profile.clone(), self.cards());
        let none = channel().0;
        (self.app, ..) = begun(none, Vec::new(), Profile::default());
        let store = self.dir.kept();
        let (profile, catalog) = (store.profile().unwrap(), store.catalog());
        let tasks = self.dir.run(store);
        (self.app, self.inputs, self.pages, self.heard) =
            begun(tasks, catalog, profile);
        let after = &self.app.settings.profile;
        assert_eq!(after.changes(&before.0), [], "started again");
        assert_eq!(self.cards(), before.1, "started again");
        self.slate
            .told(Cmd::Turn(Facing::Up));
        self.act([Report::News(News::Link(Reach::Up))]);
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        if thread::panicking() {
            say!("{}", self.done.join("\n"));
        }
    }
}

/// An app on the store `tasks` reaches, which holds `catalog`, as it first
/// shows.
fn begun(
    tasks: Sender<Task>,
    catalog: Vec<(DocID, Meta)>,
    profile: Profile,
) -> (
    App,
    Receiver<Input>,
    Receiver<Job>,
    Receiver<Report>,
) {
    let ((screen, inputs), (jobs, pages)) = (channel(), channel());
    let (reports, heard) = channel();
    let ports = Ports::new(screen, tasks, jobs)
        .reporting(reports, DeviceID::new([1; 16]));
    let mut app = App::new(ports, PANEL, catalog, profile);
    app.frame(vec![(app.area(), Class::Page)]);
    (app, inputs, pages, heard)
}

/// What the page worker makes of the jobs in `pages`.
fn rendered(pages: &Receiver<Job>) -> Vec<Report> {
    let done = pages.try_iter().filter_map(|job| {
        let book = job.source.open()?;
        let done: Option<Done> = job.done(&book.press());
        Some(done?.into())
    });
    done.collect()
}

/// What is most often done next: a document opened or begun, a question
/// sent, a page added.
fn leads(id: &Id) -> bool {
    use panels::Id::Paging as Turn;
    use panels::Id::Prompt;
    matches!(
        id,
        Id::Canvas(desk::Id::Panel(Prompt | Turn(Paging::Last)))
            | Id::Library(shelf::Id::Grid(grid::Id::Doc(_)))
            | Id::Canvas(desk::Id::Menu(_))
            | Id::Picker(picker::Id::Blank(_))
    )
}

/// Whether nothing is to touch `id`: what leaves the app, and what would
/// ask a server that is made up here.
fn shuns(id: &Id) -> bool {
    matches!(
        id,
        Id::Pane(
            panes::Id::Sidebar(sidebar::Id::Exit)
                | panes::Id::Server(_)
                | panes::Id::Guard(_)
                | panes::Id::Wifi(_)
                | panes::Id::Shutdown
                | panes::Id::Restart
                | panes::Id::Recode
        )
    )
}

/// The pixels that `anew` and `shown`, both of the whole panel, have
/// otherwise, no pixel next to them being as the other has it: an edge may
/// fall a pixel off as it is drawn in other strips.
fn odd(anew: &[u32], shown: &[u32]) -> Vec<(usize, usize)> {
    let wide = PANEL.0 as usize;
    let near = |a: u32, b: u32| {
        a.to_le_bytes()
            .into_iter()
            .zip(b.to_le_bytes())
            .all(|(a, b)| a.abs_diff(b) <= 64)
    };
    let around = |all: &[u32], n: usize, pixel: u32| {
        [n - wide, n, n + wide]
            .into_iter()
            .flat_map(|n| n - 1..=n + 1)
            .any(|n| near(all[n], pixel))
    };
    let rows = anew
        .chunks(wide)
        .zip(shown.chunks(wide));
    rows.enumerate()
        .take(anew.len() / wide - 1)
        .skip(1)
        .filter(|(_, (a, b))| a != b)
        .flat_map(|(y, _)| y * wide + 1..(y + 1) * wide - 1)
        .filter(|&n| !near(anew[n], shown[n]))
        .filter(|&n| !around(shown, n, anew[n]) || !around(anew, n, shown[n]))
        .map(|n| (n % wide, n / wide))
        .collect()
}

/// Someone at the letter.
fn reader() -> Person {
    let mut person = Person::new(1);
    let opened = person.app.open(LETTER.into());
    person
        .app
        .frame(opened.into_iter().collect());
    person.act([]);
    person
}

/// Has `person` draw the pen, or the eraser, across the panel at `y`.
fn across(person: &mut Person, y: i32) {
    (0..=STEPS).for_each(|n| {
        let at = Point::new(400 + 60 * n, y);
        let time = Duration::from_millis(5);
        person
            .slate
            .touch(at, (n < STEPS, false), time);
    });
}

/// Someone at the letter, who does `first` and writes a line across the
/// panel at `y` before what the app shows of that is on it.
fn hasty(first: impl FnOnce(&App) -> Report, y: i32) -> Person {
    let mut person = reader();
    let was = person.app.desk.seen();
    let first = first(&person.app);
    person.app.step([first]);
    assert_ne!(person.app.desk.seen(), was, "it moved");
    across(&mut person, y);
    person.act([]);
    person.shows();
    person
}

/// Whether the eraser takes something at `at` on the panel.
fn rubs(person: &mut Person, at: Point) -> bool {
    let desk = &mut person.app.desk;
    let before = desk.len();
    desk.erase(at, desk.seen());
    desk.len() < before
}

#[test]
fn what_is_written_as_a_page_turns_is_on_the_page_in_view() {
    let mut person = hasty(
        |app| {
            let next = panels::Id::Paging(Paging::Next);
            let next = app
                .scene
                .find(Id::Canvas(next.into()))
                .unwrap();
            Report::Pen(Pen::Tap(next))
        },
        1200,
    );
    assert!(
        rubs(&mut person, Point::new(500, 1200)),
        "where the pen was"
    );
}

#[test]
fn what_is_written_as_a_page_scrolls_stays_with_what_is_under_it() {
    let (from, to) = (Point::new(800, 1500), Point::new(800, 1100));
    let mut person = hasty(|_| Event::Drag { from, to }.into(), 1200);
    assert!(
        rubs(&mut person, Point::new(500, 800)),
        "moved along"
    );
}

#[test]
fn undo_and_redo_go_where_they_change_something() {
    let (from, to) = (Point::new(800, 1900), Point::new(800, 300));
    let turned = |person: &mut Person| {
        person.touch(panels::Id::Paging(Paging::Next));
    };
    let scrolled = |person: &mut Person| {
        person.act([Event::Drag { from, to }.into()]);
    };
    let ways: [&dyn Fn(&mut Person); 2] = [&turned, &scrolled];
    ways.into_iter().for_each(|away| {
        let mut person = reader();
        let view = person.app.desk.seen();
        across(&mut person, 500);
        person.act([]);
        person.rest(REST);
        let line = view.sp(Point::new(500, 500));
        let count = person.app.desk.len();
        let shown = |person: &Person| {
            let at = person.app.desk.seen().px(line);
            person.app.area().contains(at)
        };
        [
            (panels::Id::Undo, count - 1),
            (panels::Id::Redo, count),
        ]
        .into_iter()
        .for_each(|(id, left)| {
            away(&mut person);
            person.rest(REST);
            assert!(!shown(&person), "out of sight");
            person.touch(id);
            assert_eq!(person.app.desk.len(), left);
            assert!(shown(&person), "{id:?} shows what it did");
            person.rest(REST);
            person.shows();
        });
    });
}

#[test]
fn the_eraser_held_as_a_page_turns_rubs_out_nothing_between() {
    let mut person = reader();
    let write = |person: &mut Person| {
        (300..1_900)
            .step_by(200)
            .for_each(|y| {
                across(person, y);
                person.act([]);
                person.rest(REST);
            });
    };
    write(&mut person);
    person.touch(panels::Id::Paging(Paging::Next));
    person.rest(REST);
    write(&mut person);
    [
        panels::Id::Paging(Paging::Previous),
        panels::Id::Tool(panels::Tool::Eraser),
        panels::Id::Tool(panels::Tool::Eraser),
        panels::Id::Param(panels::Param::Free(true)),
    ]
    .into_iter()
    .for_each(|id| {
        person.touch(id);
        person.rest(REST);
    });
    let count = person.app.desk.len();
    let next = panels::Id::Paging(Paging::Next);
    let next = person
        .app
        .scene
        .find(Id::Canvas(next.into()));
    let next = Report::Pen(Pen::Tap(next.unwrap()));
    person.app.step([next]);
    let rub = |person: &mut Person, xs: [i32; 2], down| {
        xs.into_iter().for_each(|x| {
            let time = Duration::from_millis(5);
            person
                .slate
                .touch(Point::new(x, 1_100), (down, false), time);
        });
    };
    rub(&mut person, [600, 603], true);
    person
        .inputs
        .try_iter()
        .for_each(|input| match input {
            Input::Cmd(cmd) => person.slate.told(cmd),
            Input::Pen(_) => {},
        });
    rub(&mut person, [606, 609], true);
    rub(&mut person, [609, 609], false);
    person.act([]);
    let cut = person.app.desk.len() - count;
    assert!((1..=2).contains(&cut), "{cut} lines cut in two");
}

/// Has someone made of `seed` do `turns` things.
fn lived(seed: u64, turns: usize) {
    let mut person = Person::new(seed);
    (0..turns).for_each(|_| person.turn());
}

#[test]
fn whatever_someone_does_shows_and_is_kept() {
    (1..3).for_each(|seed| lived(seed, 12));
}

#[test]
#[ignore = "takes minutes: run it after changing what the app shows or keeps"]
fn whatever_many_people_do_shows_and_is_kept() {
    seeds().for_each(|seed| lived(seed, 250));
}
