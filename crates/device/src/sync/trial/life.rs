//! # Life Module
//!
//! Worlds in which the agent is asked. Two tablets write in sessions, ask,
//! take back what they asked and have jobs run at set times, wherever they
//! are, while the link loses anything, a tablet or the server starts again,
//! and sessions are deleted or have their content on the server alone.
//! Whatever happens, no stroke is lost, nothing is asked twice, and once the
//! link holds every answer is in its session, once.

use super::*;

use std::sync::atomic::AtomicBool;

use stepanova_core::geom::Sp;
use stepanova_core::hash::DeviceID;
use stepanova_core::meta::Home;
use stepanova_core::profile::Clock;
use stepanova_core::routine::DAILY;
use stepanova_core::routine::DAY;
use stepanova_core::routine::Days;
use stepanova_core::routine::Hours;
use stepanova_core::routine::LAST;
use stepanova_core::routine::Routine;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Spent;
use stepanova_server::Agent;
use stepanova_server::Answerer;
use stepanova_server::agent::Part;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Completion;
use stepanova_server::claude::Models;
use stepanova_server::routines;

use crate::canvas::sheet;
use crate::os::clock;
use crate::sync::test::until;

/* CONSTANTS */

/// How many seconds a world lasts at most: less than after which a tablet
/// not seen has no more jobs run.
const LONG: i64 = 6 * 86_400;
/// Where a tablet may be.
const ZONES: [&str; 3] = ["America/New_York", "Europe/London", "Asia/Tokyo"];

/* STRUCTURES */

/// Two tablets and a server that live through whatever its dice bring, and
/// what is known of them: what the agent was asked, in the order it was,
/// each answered by its number; how each tablet is set; which tablet made
/// each session, and alone writes in it; those deleted; how many questions
/// were sent; and the time, in seconds since 1970, which passes only as the
/// dice say.
struct Life {
    asked: Arc<Mutex<Vec<String>>>,
    owners: HashMap<DocID, usize>,
    gone: HashSet<DocID>,
    profiles: [Profile; 2],
    world: World,
    sent: usize,
    ids: u16,
    now: i64,
}

/* IMPLEMENTATIONS */

impl Life {
    fn new(seed: u64) -> Self {
        let asked = Arc::default();
        let heard = Arc::clone(&asked);
        let opener = move |root: &Path| {
            let answerer = counting(Arc::clone(&heard));
            let agent = Agent::new(answerer, Models::all("model"));
            opened(root).answering(agent)
        };
        let profile = Profile {
            zone: ZONES[0].into(),
            ..Profile::default()
        };
        Self {
            world: World::with(seed, Box::new(opener)),
            profiles: [profile.clone(), profile],
            now: clock::stamp().0 / 1000,
            owners: HashMap::new(),
            gone: HashSet::new(),
            sent: 0,
            ids: 0,
            asked,
        }
    }

    /// Has something happen, and checks that no stroke is lost.
    fn turn(&mut self) {
        let n = self.world.dice.roll(2);
        let docs = self.world.tablets[n].docs();
        let mine = |doc: &DocID| self.owners.get(doc) == Some(&n);
        let (here, away): (Vec<_>, Vec<_>) = docs
            .into_iter()
            .partition(|(_, meta)| meta.home == Home::Device);
        let here: Vec<DocID> = here
            .into_iter()
            .map(|(doc, _)| doc)
            .filter(mine)
            .collect();
        let away: Vec<DocID> = away
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        let doc = self.world.dice.pick(&here);
        let far = self.world.dice.pick(&away);
        match (self.world.dice.roll(36), doc) {
            (0..=6, Some(doc)) => self.ink(n, doc),
            (7..=11, Some(doc)) => self.ask(n, doc),
            (12, Some(doc)) => self.withdraw(n, doc),
            (13..=14, Some(doc)) => self.plan(n, doc),
            (15, Some(doc)) => self.delete(n, doc),
            (16, Some(doc)) => self.unload(n, doc),
            (17, _) => self.replan(n),
            (18, _) => self.travel(n),
            (19..=22, _) => self.pass(),
            (23, _) => self.world.stray(n),
            (24, _) => self.world.keep(n),
            (25, _) => self.world.preserve(),
            (26..=27, _) => far
                .into_iter()
                .for_each(|doc| self.world.tablets[n].want(doc)),
            (28, _) | (_, None) => self.create(n),
            _ => self.sync(n),
        }
        self.check();
    }

    fn create(&mut self, n: usize) {
        let live = session::new(Sp(1 << 24));
        let title = format!("Session {}", self.world.done.len());
        let doc = fresh();
        let create = Task::Create {
            meta: Meta::new(title, clock::stamp()),
            written: Written::of(&live, 0),
            doc,
        };
        let tasks = &self.world.tablets[n].tasks;
        tasks.send(create).unwrap();
        self.world.tablets[n].shut(doc);
        self.owners.insert(doc, n);
        self.world
            .note(n, format!("makes session {doc}"));
    }

    /// Has tablet `n` make the edits of session `doc` that `edits` makes one
    /// after the other of what it holds, each told the record it will be in
    /// the journal, until there is none: how many it made.
    fn edit(
        &self,
        n: usize,
        doc: DocID,
        mut edits: impl FnMut(&Doc, u64) -> Option<Edit>,
    ) -> usize {
        let tasks = &self.world.tablets[n].tasks;
        let Loaded {
            doc: mut live, seq, ..
        } = load(tasks, doc);
        let made = (seq + 1..)
            .map_while(|seq| {
                let edit = edits(&live, seq)?;
                live.apply(&edit).unwrap();
                let journal = Task::Journal { edit, doc, seq };
                tasks.send(journal).ok()
            })
            .count();
        let written = Task::Checkpoint {
            written: Written::of(&live, seq + made as u64),
            doc,
        };
        if made > 0 {
            tasks.send(written).unwrap();
        }
        self.world.tablets[n].shut(doc);
        made
    }

    /// Writes a stroke in the question of `doc` that is being written, if
    /// one is.
    fn ink(&mut self, n: usize, doc: DocID) {
        let ink = Body::Stroke(stroke(self.world.done.len() as i32 * 11));
        let mut left = Some(ink.clone());
        let made = self.edit(n, doc, |live, _| {
            let (turn, _) = session::last(live)
                .filter(|(_, turn)| matches!(turn, Turn::Ask(Stage::Open)))?;
            let ink = Tree::leaf(GlyphID(live.next()), left.take()?);
            Some(Edit::insert(
                turn,
                live.kids(turn).len() as u32,
                ink,
            ))
        });
        if made > 0 {
            let print = print(&ink);
            self.world.written.insert(print);
            self.world
                .note(n, format!("writes {print} in {doc}"));
        }
    }

    /// Sends the question of `doc` that is being written, if it says
    /// anything.
    fn ask(&mut self, n: usize, doc: DocID) {
        let tasks = self.world.tablets[n].tasks.clone();
        let mut asked = None;
        self.edit(n, doc, |live, seq| {
            let (turn, stage) = session::last(live)?;
            match stage {
                Turn::Ask(Stage::Open) if !live.kids(turn).is_empty() => {
                    session::close(live, Params::default())
                },
                Turn::Ask(Stage::Cut(_)) => {
                    let version = ask(&tasks, |reply| Task::Stamp {
                        written: Written::of(live, seq - 1),
                        reply,
                        doc,
                    });
                    let version = version.unwrap().unwrap();
                    let (sent, edit) = session::send(live, doc, version, seq)?;
                    asked = Some(sent);
                    Some(edit)
                },
                _ => None,
            }
        });
        if let Some(asked) = asked {
            self.sent += 1;
            self.world
                .note(n, format!("asks {asked}"));
        }
    }

    fn withdraw(&mut self, n: usize, doc: DocID) {
        let made = self.edit(n, doc, |live, _| {
            session::withdraw(live).map(|(_, edit)| edit)
        });
        self.world
            .note(n, format!("takes back {made} questions of {doc}"));
    }

    fn delete(&mut self, n: usize, doc: DocID) {
        let had = strokes(&content(&self.world.tablets[n], doc));
        self.world.spent.extend(had);
        self.world.tablets[n].delete(doc);
        self.gone.insert(doc);
        self.world
            .note(n, format!("deletes {doc}"));
    }

    /// Has `doc` be on the server alone, if that has all of it.
    fn unload(&mut self, n: usize, doc: DocID) {
        let unload = |reply| Task::Unload {
            cover: None,
            reply,
            doc,
        };
        let done = ask(&self.world.tablets[n].tasks, unload).unwrap();
        self.world
            .note(n, format!("unloads {doc}: {}", done.is_some()));
    }
}

/* Jobs, and the time */

impl Life {
    /// Has tablet `n` keep itself set as its profile says.
    fn set(&self, n: usize) {
        let tasks = &self.world.tablets[n].tasks;
        let profile = Task::Profile(self.profiles[n].clone());
        [profile, Task::Snapshot]
            .into_iter()
            .for_each(|task| tasks.send(task).unwrap());
    }

    /// One of the ways to time a job: its hours, its days, and where it
    /// keeps to the clock of, if not to the tablet's.
    fn timing(&mut self) -> (Hours, Days, String) {
        let day = (self.now / 86_400) as u32;
        let dice = &mut self.world.dice;
        let minute = dice.roll(1440) as u16;
        let hours = match dice.roll(3) {
            0 => Hours::Every(20 + minute / 2, minute / 3, DAY - 1),
            _ => Hours::At(vec![minute]),
        };
        let days = match dice.roll(5) {
            0 => Days::Month(LAST | (1 + dice.roll(1 << 30)) as u32),
            1 => Days::Week(1 + dice.roll(127) as u16),
            2 => Days::Every(2, day),
            _ => Days::Week(DAILY),
        };
        let zone = dice.pick(&["", ZONES[0], ZONES[2]]);
        (hours, days, zone.unwrap_or_default().into())
    }

    /// Has a job answer in `doc`.
    fn plan(&mut self, n: usize, doc: DocID) {
        self.ids += 1;
        let device: DeviceID = self.world.tablets[n].mirror.device;
        let (hours, days, zone) = self.timing();
        let routine = Routine {
            words: format!("What is new, {}?", self.ids),
            title: format!("Job {}", self.ids),
            params: Params::default(),
            on: Some(device),
            id: self.ids,
            session: doc,
            hours,
            days,
            zone,
        };
        let (id, when) = (routine.id, routine.when(Clock::Full));
        self.profiles[n]
            .routines
            .push(routine);
        self.set(n);
        self.world
            .note(n, format!("has job {id} in {doc}: {when}"));
    }

    /// Changes one of the jobs of tablet `n`: when it runs, whether it does,
    /// or what it asks; or has it no more.
    fn replan(&mut self, n: usize) {
        let jobs: Vec<usize> = (0..self.profiles[n].routines.len()).collect();
        let Some(at) = self.world.dice.pick(&jobs) else {
            return;
        };
        let device = self.world.tablets[n].mirror.device;
        let what = self.world.dice.roll(4);
        let (hours, days, zone) = self.timing();
        let routines = &mut self.profiles[n].routines;
        let id = routines[at].id;
        match what {
            0 => drop(routines.remove(at)),
            1 => {
                routines[at] = Routine {
                    hours,
                    days,
                    zone,
                    ..routines[at].clone()
                }
            },
            2 => {
                let on = &mut routines[at].on;
                *on = on.is_none().then_some(device);
            },
            _ => routines[at].words.push('!'),
        }
        self.set(n);
        self.world
            .note(n, format!("changes job {id}: {what}"));
    }

    fn travel(&mut self, n: usize) {
        let zone = self
            .world
            .dice
            .pick(&ZONES)
            .unwrap();
        self.profiles[n].zone = zone.into();
        self.set(n);
        self.world
            .note(n, format!("is in {zone}"));
    }

    /// Lets some hours go by, and the server run what is then due.
    fn pass(&mut self) {
        let hours = 1 + self.world.dice.roll(14) as i64;
        let start = clock::stamp().0 / 1000;
        self.now = (self.now + hours * 3_600).min(start + LONG);
        let had = self.asked.lock().unwrap().len();
        let mut keeper = routines::Keeper::new(self.world.far.service());
        while keeper.look(self.now) > 0 {
            thread::yield_now();
        }
        let ran = self.asked.lock().unwrap()[had..].join("; ");
        self.world
            .done
            .push(format!("{hours} hours go by: {ran}"));
    }
}

/* What comes of it */

impl Life {
    /// Syncs tablet `n` over a link that may lose anything.
    fn sync(&mut self, n: usize) {
        let odds = self.world.weaken();
        let (synced, answers) = self.heard(n);
        self.world.far.cut(|| None);
        self.world.note(
            n,
            format!("syncs, losing 1 in {odds}: {answers} answers, {synced}"),
        );
    }

    /// Has tablet `n` sync, and take the answers that come, as the app does:
    /// whether all is synced, and how many came.
    fn heard(&self, n: usize) -> (bool, usize) {
        let told = self.world.tablets[n].pass();
        let synced = told
            .iter()
            .any(|told| matches!(told, Report::News(News::Synced(..))));
        let answers = told
            .into_iter()
            .filter_map(|told| match told {
                Report::News(News::Answered(asked, state)) => {
                    Some((asked, state))
                },
                _ => None,
            })
            .map(|(asked, state)| self.take(n, &asked, state))
            .count();
        (synced, answers)
    }

    /// Puts `state`, what became of `asked`, in its session on tablet `n`.
    fn take(&self, n: usize, asked: &Asked, state: JobState) {
        let tablet = &self.world.tablets[n];
        let (screen, jobs) = (channel().0, channel().0);
        let ports = Ports::new(screen, tablet.tasks.clone(), jobs);
        let meta = tablet.docs().remove(&asked.doc);
        let entry = meta.and_then(|meta| Some((ports.load(asked.doc)?, meta)));
        let Some((entry, ended)) = entry.zip(state.ended()) else {
            return;
        };
        let _ = sheet::closed(asked, ended, entry, &ports);
        ports.shut(asked.doc);
        if asked.routine() {
            ports.taken(asked.doc, asked.ticket);
        }
    }

    /// Checks that no stroke is lost: each is on a tablet, or on the server.
    fn check(&self) {
        let here = self
            .world
            .tablets
            .iter()
            .flat_map(|tablet| {
                tablet
                    .docs()
                    .into_iter()
                    .filter(|(_, meta)| meta.home == Home::Device)
                    .map(|(doc, _)| content(tablet, doc))
            });
        let held: HashSet<Hash> = here
            .chain(self.there().into_values())
            .flat_map(|doc| strokes(&doc))
            .collect();
        let kept = |print: &&Hash| {
            held.contains(print) || self.world.spent.contains(print)
        };
        assert!(
            self.world
                .written
                .iter()
                .all(|print| kept(&print))
        );
    }

    /// What the server has.
    fn there(&self) -> HashMap<DocID, Doc> {
        let service = self.world.far.service();
        self.world
            .docs()
            .into_iter()
            .map(|doc| {
                let line = Line::Content(doc);
                let (_, head) = self
                    .world
                    .far
                    .latest(line)
                    .unwrap();
                let bytes = service.get(head.tree).unwrap();
                let tree: Tree = open(&bytes).unwrap();
                (doc, Doc::from(tree, head.next).unwrap())
            })
            .collect()
    }

    /// Has the two tablets sync over a link that holds until nothing is left
    /// to do or to be answered, and checks what came of it all.
    fn settle(&mut self) {
        until(|| {
            let done = [0, 1, 0].map(|n| {
                let (synced, answers) = self.heard(n);
                let tasks = &self.world.tablets[n].tasks;
                let waits = made(tasks, |store| {
                    let cancelling = store.questions()?.cancelling;
                    Ok(!store.asking().is_empty() || !cancelling.is_empty())
                });
                let none = waits == Some(false) && answers == 0;
                none && synced
            });
            (done == [true; 3]).then_some(())
        });
        self.check();
        [0, 1]
            .into_iter()
            .for_each(|n| self.world.agrees(n));
        let copies = self.world.tablets[0]
            .docs()
            .into_values()
            .filter(|meta| meta.title.contains("copy"));
        assert_eq!(
            copies.count(),
            0,
            "each is written on one tablet alone"
        );
        self.answered();
    }

    /// Checks that nothing was asked twice, and that what a job asked is
    /// answered, in its session, once.
    fn answered(&self) {
        let asked = self.asked.lock().unwrap();
        let (jobs, questions): (Vec<_>, Vec<_>) = asked
            .iter()
            .enumerate()
            .partition(|(_, words)| words.contains("scheduled job"));
        assert!(questions.len() <= self.sent, "{questions:?}");
        let once: HashSet<&String> = jobs
            .iter()
            .map(|(_, words)| *words)
            .collect();
        assert_eq!(once.len(), jobs.len(), "{jobs:?}");
        let there: Vec<String> = self
            .there()
            .values()
            .flat_map(replies)
            .collect();
        let alone: HashSet<&String> = there.iter().collect();
        assert_eq!(alone.len(), there.len(), "{there:?}");
        if self.gone.is_empty() {
            let missing: Vec<&(usize, &String)> = jobs
                .iter()
                .filter(|(n, _)| {
                    let said = format!("Answer {n}.");
                    !there
                        .iter()
                        .any(|there| there.ends_with(&said))
                })
                .collect();
            assert!(missing.is_empty(), "not there: {missing:?}");
        }
    }
}

/// An agent that keeps what it is asked, and answers with its number.
fn counting(asked: Arc<Mutex<Vec<String>>>) -> Answerer {
    Arc::new(move |prompt: &Prompt, _: &AtomicBool| {
        let last = prompt.turns.last().unwrap();
        let said: Vec<String> = last
            .parts
            .iter()
            .map(|part| match part {
                Part::Image(png) => Hash::of(png).to_string(),
                Part::Text(text) => text.clone(),
            })
            .collect();
        let mut asked = asked.lock().unwrap();
        asked.push(said.join(" "));
        Ok(Completion {
            markdown: format!("Answer {}.", asked.len() - 1),
            spent: Spent::default(),
            model: "model".into(),
            cut: false,
        })
    })
}

/// What `doc` holds on `tablet`.
fn content(tablet: &Tablet, doc: DocID) -> Doc {
    let held = load(&tablet.tasks, doc).doc;
    tablet.shut(doc);
    held
}

/// What tells a stroke from every other.
fn print(ink: &Body) -> Hash {
    Hash::of(&seal(&Tree::leaf(GlyphID::ROOT, ink.clone())))
}

/// What the turns of session `doc` hold.
fn held(doc: &Doc) -> impl Iterator<Item = &Body> {
    doc.kids(GlyphID::ROOT)
        .iter()
        .flat_map(|turn| doc.kids(*turn))
        .filter_map(|kid| doc.body(*kid))
}

fn strokes(doc: &Doc) -> Vec<Hash> {
    held(doc)
        .filter(|body| matches!(body, Body::Stroke(_)))
        .map(print)
        .collect()
}

fn replies(doc: &Doc) -> Vec<String> {
    held(doc)
        .filter_map(|body| match body {
            Body::Reply(reply) => Some(reply.source.clone()),
            _ => None,
        })
        .collect()
}

/// Has a life made of `seed` go on for some turns, then settle.
fn led(seed: u64) {
    let mut life = Life::new(seed);
    (0..80).for_each(|_| life.turn());
    life.settle();
}

#[test]
fn whatever_happens_each_answer_is_in_its_session_once() {
    (1..7).for_each(led);
}

#[test]
fn a_job_answers_at_once_in_a_session_whose_content_is_on_the_server() {
    let mut life = Life::new(1);
    life.create(0);
    let session = *life.owners.keys().next().unwrap();
    life.ink(0, session);
    let device = life.world.tablets[0].mirror.device;
    life.profiles[0].routines = vec![Routine {
        words: "What is new?".into(),
        params: Params::default(),
        title: "News".into(),
        on: Some(device),
        hours: Hours::At(vec![700]),
        zone: String::new(),
        days: Days::Week(DAILY),
        id: 1,
        session,
    }];
    life.set(0);
    life.heard(0);
    life.unload(0, session);
    life.heard(0);
    let home = |life: &Life| life.world.tablets[0].docs()[&session].home;
    assert_eq!(home(&life), Home::Server);
    life.now += 2 * 86_400;
    let mut keeper = routines::Keeper::new(life.world.far.service());
    while keeper.look(life.now) > 0 {
        thread::yield_now();
    }
    let told = life.world.tablets[0].pass();
    assert_eq!(home(&life), Home::Device, "it came back");
    let answered =
        |told: &Report| matches!(told, Report::News(News::Answered(..)));
    assert!(told.iter().any(answered), "and has its answer");
}

/// For a change to how questions, jobs or sessions sync: `SEED` says where
/// it starts, and `WORLDS` how many it tries.
#[test]
#[ignore = "slow; for a change to how the agent is asked"]
fn in_many_lives_each_answer_is_in_its_session_once() {
    seeds().for_each(led);
}
