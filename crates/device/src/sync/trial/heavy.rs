//! One large book, and a link that does not carry it in one go, or carries it
//! slowly: everything else goes on.

use super::*;

use std::net::Shutdown;
use std::sync::atomic::AtomicBool;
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

/// A tablet with a note its server has, whose agent notes when it is asked.
struct Setting {
    asked: Arc<Mutex<Vec<Instant>>>,
    service: Arc<Service>,
    tablet: Tablet,
    direct: Address,
    dir: TempDir,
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

    /// Passes of the tablet, as the sync thread makes them, that nothing but
    /// the link ends early.
    fn passes(&self) {
        (0..6)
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

/// A link to `to` whose connections are each lost after `most` bytes, and
/// carry at most `rate` of them a second.
fn link(to: &Address, most: u64, rate: u64) -> Address {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let secure = to.secure;
    let to = format!("{}:{}", to.host, to.port);
    thread::spawn(move || {
        listener
            .incoming()
            .map_while(Result::ok)
            .for_each(|near| {
                let far = TcpStream::connect(&to).unwrap();
                let (near, far) = (Arc::new(near), Arc::new(far));
                [(&near, &far), (&far, &near)]
                    .into_iter()
                    .map(|(from, to)| (Arc::clone(from), Arc::clone(to)))
                    .for_each(|ends| {
                        thread::spawn(move || carry(&ends, most, rate));
                    });
            });
    });
    Address {
        secure,
        ..Address::from(at)
    }
}

/// Carries what comes from the one of `ends` to the other, as [`link`] says.
fn carry(ends: &(Arc<TcpStream>, Arc<TcpStream>), most: u64, rate: u64) {
    let (mut from, mut to) = (&*ends.0, &*ends.1);
    let mut bytes = vec![0; 16 << 10];
    let mut left = most;
    while let Ok(n @ 1..) = from.read(&mut bytes) {
        left = left.saturating_sub(n as u64);
        if n > 4096 {
            let nap = n as u64 * 1_000_000 / rate;
            thread::sleep(Duration::from_micros(nap));
        }
        if left == 0 || to.write_all(&bytes[..n]).is_err() {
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
fn a_book_the_link_cannot_carry_out_holds_up_no_note_nor_question() {
    let mut set = Setting::new();
    set.through(&link(&set.direct, 2 << 20, u64::MAX));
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
    set.passes();
    assert!(!set.has(big), "or the link carries it");
    assert!(
        notes
            .iter()
            .all(|doc| set.has(*doc))
    );
    assert_eq!(set.asked(), 1);
}

#[test]
fn a_book_the_link_cannot_bring_back_holds_up_no_note_nor_question() {
    let mut set = Setting::new();
    let big = set
        .tablet
        .note("Big", &heavy(8 << 20));
    assert!(set.tablet.synced());
    set.tablet.unload(big);
    assert!(set.tablet.synced());
    set.through(&link(&set.direct, 2 << 20, u64::MAX));
    set.tablet.want(big);
    let note = set
        .tablet
        .note("Note", b"written since");
    asking(&set.tablet.tasks);
    set.passes();
    assert!(set.has(note));
    assert_eq!(set.asked(), 1);
}

#[test]
fn a_new_book_the_link_cannot_bring_holds_up_no_other() {
    let mut set = Setting::new();
    set.through(&link(&set.direct, 2 << 20, u64::MAX));
    let other = Tablet::new(&set.dir.path().join("other"), &set.direct);
    let mut docs: Vec<DocID> = (0..12)
        .map(|n| other.note(&format!("Book {n}"), &letter(n + 1)))
        .collect();
    docs.sort();
    let big = docs.remove(3);
    other.write(big, &heavy(8 << 20));
    assert!(other.synced());
    set.passes();
    let here = set.tablet.docs();
    assert!(!here.contains_key(&big), "or the link carries it");
    assert!(
        docs.iter()
            .all(|doc| here.contains_key(doc))
    );
}

#[test]
fn a_question_does_not_wait_for_a_book_that_is_coming() {
    let mut set = Setting::new();
    set.through(&link(&set.direct, u64::MAX, 2 << 20));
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
