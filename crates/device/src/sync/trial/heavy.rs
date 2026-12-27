//! One large book, and a link that goes down before it is through, or carries
//! it slowly: everything else goes on, and it comes in the end.

use super::*;

use std::io::Read;
use std::io::Write;
use std::iter;
use std::net::Shutdown;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use std::time::Instant;

use stepanova_core::wire::Spent;
use stepanova_pdf::pack::document;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Completion;

use crate::os::net::lost;
use crate::sync::test::agent;
use crate::sync::test::asking;
use crate::sync::test::held;
use crate::sync::test::until;

/// How many bytes a link carries in all until it is down.
type Rest = Arc<AtomicU64>;

/// A tablet with a note its server has, whose agent notes when it is asked.
struct Setting {
    asked: Arc<Mutex<Vec<Instant>>>,
    service: Arc<Service>,
    tablet: Tablet,
    direct: Address,
    dir: TempDir,
    /// What the link of the last passes still carries.
    rest: Rest,
}

impl Setting {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let asked: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let noted = Arc::clone(&asked);
        let answerer = Arc::new(move |_: &Prompt, _: &AtomicBool| {
            noted
                .lock()
                .unwrap()
                .push(Instant::now());
            Ok(Completion {
                markdown: "It is so.".into(),
                spent: Spent::default(),
                model: "model".into(),
                cut: false,
            })
        });
        let (service, direct) = agent(dir.path(), answerer);
        let tablet = Tablet::new(&dir.path().join("tablet"), &direct);
        tablet.note("First", b"first");
        assert!(tablet.synced());
        Self {
            service,
            rest: Rest::default(),
            tablet,
            direct,
            asked,
            dir,
        }
    }

    /// Has the tablet reach the server by `link`.
    fn through(&mut self, link: &Address) {
        let device = self.tablet.mirror.device;
        let (mirror, heard) = hearing(link, &self.tablet.tasks, device);
        self.tablet.mirror = mirror;
        self.tablet.heard = heard;
    }

    /// `n` passes of the tablet over a link that is down after 3 MB of each,
    /// which nothing else ends early.
    fn passes(&mut self, n: usize) {
        let (link, rest) = link(&self.direct, u64::MAX);
        self.through(&link);
        self.rest = rest;
        (0..n)
            .inspect(|_| {
                self.rest
                    .store(3 << 20, Ordering::SeqCst)
            })
            .filter_map(|_| {
                self.tablet
                    .mirror
                    .pass(Command::Sync)
                    .err()
            })
            .for_each(|e| assert!(lost(&e), "{e:#}"));
    }

    /// How often the server's agent was asked, once it was. Until then the
    /// tablet goes on with its passes: a question that went down with the
    /// link is due again a while later.
    fn asked(&self) -> usize {
        until(|| {
            let asked = self.asked.lock().unwrap().len();
            if asked == 0 {
                self.rest
                    .store(3 << 20, Ordering::SeqCst);
                let _ = self
                    .tablet
                    .mirror
                    .pass(Command::Look);
            }
            (asked > 0).then_some(asked)
        })
    }

    /// Whether the server has `doc`.
    fn has(&self, doc: DocID) -> bool {
        held(&self.service, doc).is_some()
    }
}

/// A link to `to` that carries at most `rate` bytes a second.
fn link(to: &Address, rate: u64) -> (Address, Rest) {
    let rest = Rest::new(AtomicU64::new(u64::MAX));
    let given = Rest::clone(&rest);
    let secure = to.secure;
    let to = format!("{}:{}", to.host, to.port);
    let at = clear(move |near| {
        let near = Arc::new(near);
        let far = Arc::new(TcpStream::connect(&to).unwrap());
        [(&near, &far), (&far, &near)]
            .map(|(from, to)| (Arc::clone(from), Arc::clone(to)))
            .into_iter()
            .for_each(|ends| {
                let rest = Rest::clone(&given);
                thread::spawn(move || carry(&ends, &rest, rate));
            });
        Some(())
    });
    (Address { secure, ..at }, rest)
}

/// Carries what comes from the one of `ends` to the other, as [`link`] says.
fn carry(ends: &(Arc<TcpStream>, Arc<TcpStream>), rest: &Rest, rate: u64) {
    let (mut from, mut to) = (&*ends.0, &*ends.1);
    let mut bytes = vec![0; 16 << 10];
    while let Ok(n @ 1..) = from.read(&mut bytes) {
        let n = n as u64;
        let less = |rest: u64| Some(rest.saturating_sub(n));
        let left = rest.try_update(Ordering::SeqCst, Ordering::SeqCst, less);
        if n > 4096 {
            thread::sleep(Duration::from_micros(n * 1_000_000 / rate));
        }
        let up = left.is_ok_and(|left| left > n);
        if !up
            || to
                .write_all(&bytes[..n as usize])
                .is_err()
        {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

/// A PDF of some `size` bytes.
fn heavy(size: usize) -> Vec<u8> {
    let pad = format!("({})", "a".repeat(size));
    document(2, (612, 792), "", &[&pad])
}

#[test]
fn a_book_that_does_not_go_through_holds_up_no_note_nor_question() {
    let mut set = Setting::new();
    let big = set
        .tablet
        .note("Big", &heavy(8 << 20));
    let notes: Vec<DocID> = (0..12)
        .map(|n| {
            set.tablet
                .note(&format!("Note {n}"), &[n; 40])
        })
        .collect();
    asking(&set.tablet.tasks);
    set.passes(4);
    assert!(!set.has(big), "or the link carries it");
    assert!(
        notes
            .iter()
            .all(|doc| set.has(*doc))
    );
    assert_eq!(set.asked(), 1);
}

#[test]
fn a_book_wanted_back_holds_up_nothing_and_comes_bit_by_bit() {
    let mut set = Setting::new();
    let big = set
        .tablet
        .note("Big", &heavy(8 << 20));
    assert!(set.tablet.synced());
    set.tablet.unload(big);
    assert!(set.tablet.synced());
    set.tablet.want(big);
    let note = set
        .tablet
        .note("Note", b"written since");
    asking(&set.tablet.tasks);
    set.passes(4);
    assert!(set.has(note));
    assert_eq!(set.asked(), 1);
    let landed = |told| matches!(told, Report::News(News::Landed(doc, Ok(()))) if doc == big);
    assert!(
        set.tablet
            .heard
            .try_iter()
            .any(landed)
    );
}

#[test]
fn a_book_that_comes_back_tells_how_much_of_it_is_here() {
    let mut set = Setting::new();
    let big = set
        .tablet
        .note("Big", &heavy(3 << 20));
    assert!(set.tablet.synced());
    set.tablet.unload(big);
    assert!(set.tablet.synced());
    set.through(&link(&set.direct, 1 << 20).0);
    set.tablet.want(big);
    set.tablet
        .mirror
        .pass(Command::Sync)
        .unwrap();
    let told: Vec<(u64, u64)> = set
        .tablet
        .heard
        .try_iter()
        .filter_map(|told| match told {
            Report::News(News::Coming(doc, far)) if doc == big => Some(far),
            _ => None,
        })
        .collect();
    assert!(!told.is_empty());
    assert!(told.is_sorted(), "{told:?}");
    assert!(
        told.iter()
            .all(|(here, all)| here <= all && *all >= 3 << 20),
        "{told:?}"
    );
}

#[test]
fn a_new_book_holds_up_no_other_and_comes_bit_by_bit() {
    let mut set = Setting::new();
    let other = Tablet::new(&set.dir.path().join("other"), &set.direct);
    let mut docs: Vec<DocID> = (0..12)
        .map(|n| other.note(&format!("Book {n}"), &letter(n + 1)))
        .collect();
    docs.sort();
    let big = docs.remove(0);
    other.write(big, &heavy(8 << 20));
    assert!(other.synced());
    set.passes(2);
    let here = set.tablet.docs();
    assert!(!here.contains_key(&big), "or the link carries it");
    assert!(
        docs.iter()
            .all(|doc| here.contains_key(doc))
    );
    set.passes(4);
    assert!(
        set.tablet
            .docs()
            .contains_key(&big)
    );
}

#[test]
fn a_question_does_not_wait_for_a_book_that_is_coming() {
    let mut set = Setting::new();
    set.through(&link(&set.direct, 2 << 20).0);
    let other = Tablet::new(&set.dir.path().join("other"), &set.direct);
    let big = other.note("Big", &heavy(12 << 20));
    assert!(other.synced());
    let Tablet {
        mirror,
        tasks,
        heard,
        ..
    } = &set.tablet;
    let question = thread::scope(|scope| {
        let asked = scope.spawn(|| {
            thread::sleep(Duration::from_secs(1));
            asking(tasks).0
        });
        mirror.pass(Command::Sync).unwrap();
        asked.join().unwrap()
    });
    let told = heard
        .try_iter()
        .find_map(|told| match told {
            Report::News(News::Filed(doc, _)) => (doc == big).then_some(false),
            Report::News(News::Answered(asked, _)) => {
                (asked == question).then_some(true)
            },
            _ => None,
        });
    assert_eq!(
        told,
        Some(true),
        "answered before the book was there"
    );
}

#[test]
fn a_document_tapped_amid_another_comes_right_after_it() {
    let set = Setting::new();
    let docs = [1, 2, 3].map(|n| {
        set.tablet
            .note(&format!("Book {n}"), &heavy((1 << 20) + n))
    });
    assert!(set.tablet.synced());
    docs.iter()
        .for_each(|doc| set.tablet.unload(*doc));
    assert!(set.tablet.synced());
    let (link, rest) = link(&set.direct, 1 << 19);
    let device = set.tablet.mirror.device;
    let (mirror, heard) = hearing(&link, &set.tablet.tasks, device);
    let commands = mirror.spawn();
    let hears = |what: &dyn Fn(&News) -> bool| {
        let wait = Duration::from_secs(30);
        iter::from_fn(|| heard.recv_timeout(wait).ok())
            .any(|told| matches!(told, Report::News(news) if what(&news)))
    };
    let lands = |doc: DocID| {
        hears(&|news| matches!(news, News::Landed(on, Ok(())) if *on == doc))
    };
    let tap = |doc: DocID| {
        set.tablet.want(doc);
        commands
            .send(Command::Look)
            .unwrap();
    };
    let amid = || {
        rest.store(u64::MAX, Ordering::SeqCst);
        let gone = || u64::MAX - rest.load(Ordering::SeqCst);
        until(|| (gone() > 1 << 19).then_some(()));
    };
    assert!(hears(&|news| matches!(news, News::Synced(..))));
    let [first, second, third] = docs;
    tap(first);
    amid();
    tap(second);
    assert!(lands(first));
    amid();
    tap(third);
    assert!(lands(second));
    assert!(
        lands(third),
        "not only once something else is to be done"
    );
}
