//! # Trial Module
//!
//! Two tablets and a server put through what may go wrong between them: a
//! link that loses a request or its answer at any point, a tablet or the
//! server put back to an earlier state, the same document written,
//! retitled or deleted on both. Whatever happens, nothing written is lost,
//! a tablet says all is synced only if it is, and once the link holds they
//! all come to agree.

mod apart;
mod heavy;
mod life;
mod upgrade;
mod waits;

use std::cmp::Ordering as Order;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::fs::Permissions;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::iter;
use std::net::TcpListener;
use std::net::TcpStream;
use std::ops::Range;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;

use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::digest::Print;
use stepanova_core::edit::Edit;
use stepanova_core::entry::Fact;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Card;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::portal::Buffer;
use stepanova_core::profile::Profile;
use stepanova_core::profile::Settings;
use stepanova_core::shelves::SCREEN;
use stepanova_core::version::Bump;
use stepanova_core::version::Head;
use stepanova_core::version::Line;
use stepanova_core::version::Mint;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_pdf::pack::letter;
use stepanova_server::Service;
use stepanova_server::export::Target;
use stepanova_server::export::Wanted;
use stepanova_server::import::import;
use tempfile::TempDir;
use tempfile::tempdir;

use crate::canvas::session::test::stroke;
use crate::library::shelf::Shelf;
use crate::os::random::fresh;
use crate::ports::Loaded;
use crate::ports::News;
use crate::ports::Ports;
use crate::ports::Reach;
use crate::ports::Report;
use crate::store::docs::Minting;
use crate::store::docs::Task;
use crate::store::docs::Written;
use crate::store::docs::tell;
use crate::store::docs::test::taken;
use crate::store::entries::Names;
use crate::sync::Command;
use crate::sync::Latest;
use crate::sync::Mirror;
use crate::sync::latest;
use crate::sync::test::Keeper;
use crate::sync::test::ask;
use crate::sync::test::copied;
use crate::sync::test::hearing;
use crate::sync::test::kept;
use crate::sync::test::load;
use crate::sync::test::made;
use crate::sync::test::media;
use crate::sync::test::object;
use crate::sync::test::redrawn;
use crate::sync::test::unloaded;
use crate::sync::test::written;

/* TYPE ALIASES */

/// What goes wrong with each exchange, if anything, as they come.
type Plan = Box<dyn FnMut() -> Option<Cut> + Send>;

/// What makes a server of the files in a folder.
type Opener = Box<dyn Fn(&Path) -> Service>;

/// The server at the end of a link, while it runs.
type Running = Arc<Mutex<Option<Arc<Service>>>>;

/* ENUMERATIONS */

/// Where the link goes down in the middle of an exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Before the request arrives.
    Asking,
    /// After the server did what it asks, before the answer arrives.
    Answering,
}

/* STRUCTURES */

/// A server with its files in `root`, at the end of a link that fails as
/// planned: the address stays, whatever becomes of the server.
struct Far {
    plan: Arc<Mutex<Plan>>,
    address: Address,
    running: Running,
    opener: Opener,
    root: PathBuf,
}

/// A tablet with its files in `root`: its store, the sync thread's lines,
/// and what that told the app; and the store's end, waited for once nothing
/// asks it anything.
struct Tablet {
    heard: Receiver<Report>,
    tasks: Sender<Task>,
    address: Address,
    mirror: Mirror,
    root: PathBuf,
    _end: Keeper,
}

/// Two tablets backing up to one server, both of which hold note `doc`,
/// "Shared", as it does.
struct Pair {
    tablets: [Tablet; 2],
    _dir: TempDir,
    doc: DocID,
    far: Far,
}

/// Two tablets and a server that live through whatever `dice` bring, and what
/// is known of them: what each file written took the place of, on the tablet it
/// was written, and each title a document was given another over, but for those
/// given while a tablet was adrift, not having synced since it or the server
/// was put back, as then nothing says which is newer, and for those of a
/// document then deleted; the files that need not be kept, deleted by someone
/// who had seen them or lost with an earlier state put back; and what was done,
/// to tell by if anything fails.
struct World {
    titles: HashSet<(DocID, String)>,
    adrift: BTreeSet<usize>,
    over: HashMap<Hash, Hash>,
    written: HashSet<Hash>,
    spent: HashSet<Hash>,
    tablets: Vec<Tablet>,
    done: Vec<String>,
    _dir: TempDir,
    far: Far,
    dice: Dice,
}

/// Numbers that look random, the same ones for the same seed.
pub(crate) struct Dice(u64);

/* IMPLEMENTATIONS */

impl Far {
    /// A server in `root`, with a link that holds.
    fn new(root: &Path) -> Self {
        Self::with(root, Box::new(opened))
    }

    /// The same, made by `opener`.
    fn with(root: &Path, opener: Opener) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = Address {
            secure: false,
            ..Address::from(listener.local_addr().unwrap())
        };
        let service = opener(root);
        let running = Arc::new(Mutex::new(Some(Arc::new(service))));
        let plan: Plan = Box::new(|| None);
        let plan = Arc::new(Mutex::new(plan));
        let (cuts, served) = (Arc::clone(&plan), Arc::clone(&running));
        thread::spawn(move || {
            listener
                .incoming()
                .map_while(Result::ok)
                .for_each(|stream| {
                    let cut = cuts.lock().unwrap()();
                    exchange(&stream, &served, cut);
                });
        });
        Self {
            root: root.to_path_buf(),
            running,
            address,
            opener,
            plan,
        }
    }

    /// Has the link fail as `plan` says from now on.
    fn cut(&self, plan: impl FnMut() -> Option<Cut> + Send + 'static) {
        *self.plan.lock().unwrap() = Box::new(plan);
    }

    /// The server that runs.
    fn service(&self) -> Arc<Service> {
        let running = self.running.lock().unwrap();
        Arc::clone(
            running
                .as_ref()
                .expect("a server that runs"),
        )
    }

    /// Stops the server, once it has done all it was asked, while `work` is
    /// done on its files.
    fn stopped(&self, work: impl FnOnce(&Path)) {
        let service = self
            .running
            .lock()
            .unwrap()
            .take()
            .unwrap();
        while Arc::strong_count(&service) > 1 {
            thread::yield_now();
        }
        drop(service);
        work(&self.root);
        let service = (self.opener)(&self.root);
        *self.running.lock().unwrap() = Some(Arc::new(service));
    }

    /// The latest version of `line`, if there is any.
    fn latest(&self, line: Line) -> Option<(Hash, Head)> {
        let asked = Request::Versions { line, from: None };
        match self.service().handle(asked) {
            Response::Versions(versions) => versions.into_iter().next(),
            other => panic!("versions: {other:?}"),
        }
    }

    /// The named versions of `doc` the server has.
    fn mints(&self, doc: DocID) -> Vec<Mint> {
        self.news()
            .remove(&doc)
            .and_then(|latest| latest.mints)
            .unwrap_or_default()
    }

    /// What all of the server's news says of each document, last.
    fn news(&self) -> BTreeMap<DocID, Latest> {
        match self
            .service()
            .handle(Request::News(None))
        {
            Response::News { items, .. } => latest(items.items),
            other => panic!("news: {other:?}"),
        }
    }

    /// The latest content of `doc`, if the server has it.
    fn head(&self, doc: DocID) -> Option<Hash> {
        self.latest(Line::Content(doc))
            .map(|(head, _)| head)
    }

    /// After how many minutes `tablet` locks itself, as the server has it.
    fn idle(&self, tablet: &Tablet) -> Option<u16> {
        let line = Line::Config(tablet.mirror.device);
        let bytes = self
            .service()
            .get(self.latest(line)?.1.tree);
        let profile: Profile = open(&bytes.unwrap()).unwrap();
        Some(profile.settings.idle)
    }

    /// The card of `doc`, if the server has it.
    fn card(&self, doc: DocID) -> Option<Card> {
        let (_, head) = self.latest(Line::Entry(doc))?;
        let bytes = self
            .service()
            .get(head.tree)
            .unwrap();
        Some(open(&bytes).unwrap())
    }
}

impl Tablet {
    /// The tablet with its files in `root`, backing up to the server at
    /// `address`.
    fn new(root: &Path, address: &Address) -> Self {
        let (keeper, tasks, device) = kept(root);
        let (mirror, heard) = hearing(address, &tasks, device);
        Self {
            address: address.clone(),
            root: root.to_path_buf(),
            _end: keeper,
            mirror,
            heard,
            tasks,
        }
    }

    /// The tablet started again, after `work` is done on its files.
    fn stopped(self, work: impl FnOnce(&Path)) -> Self {
        let Self { address, root, .. } = self.settled();
        work(&root);
        Self::new(&root, &address)
    }

    /// The tablet, once its store has done all it was asked.
    fn settled(self) -> Self {
        ask(&self.tasks, Task::Footprint).unwrap();
        self
    }

    /// One pass over the server, for all there is to do; what it said last:
    /// that all is synced, that something is stuck, or nothing.
    fn sync(&self) -> Option<Report> {
        self.pass()
            .into_iter()
            .rfind(|told| {
                matches!(
                    told,
                    Report::News(News::Synced(..) | News::Stuck(..))
                )
            })
    }

    /// The same: all it said.
    fn pass(&self) -> Vec<Report> {
        let _ = self.mirror.fresh(Command::Sync);
        self.heard.try_iter().collect()
    }

    /// Loses its place in the server's news, as where a build before this
    /// one kept that in its own way.
    fn lose(&self) {
        fs::write(self.root.join("cursor"), "12\n\n6\n").unwrap();
    }

    /// Asks for the content of `doc`, which is on the server alone.
    fn want(&self, doc: DocID) {
        self.tasks
            .send(Task::Want { doc, wanted: true })
            .unwrap();
    }

    /// Has the content of `doc`, on the server alone, come back at once, in
    /// a pass that does but that. What it says is not kept.
    fn regain(&self, doc: DocID) {
        self.want(doc);
        self.mirror
            .fresh(Command::Look)
            .unwrap();
        self.heard
            .try_iter()
            .for_each(drop);
    }

    /// Has the content of `doc` be on the server alone.
    fn unload(&self, doc: DocID) {
        unloaded(&self.tasks, doc);
    }

    /// Has the settings lock the tablet after `idle` minutes, and makes a
    /// version of them: the version before that.
    fn set(&self, idle: u16) -> Option<Hash> {
        let mut profile = Profile::default();
        profile.settings.idle = idle;
        self.tasks
            .send(Task::Profile(profile))
            .unwrap();
        self.tasks
            .send(Task::Snapshot)
            .unwrap();
        let past = ask(&self.tasks, tell(|store| store.past())).unwrap();
        past.unwrap()[0].head.parent
    }

    /// Lets go of every object nothing needs.
    fn swept(&self) {
        let emptied = Task::Buffer(Buffer::default());
        self.tasks.send(emptied).unwrap();
        ask(&self.tasks, Task::Footprint).unwrap();
    }

    /// Damages object `hash`.
    fn damage(&self, hash: Hash) {
        let path = object(&self.root, hash);
        fs::remove_file(&path).unwrap();
        fs::write(path, b"damaged").unwrap();
    }

    /// Draws the library, and with it the preview of every document.
    fn browse(&self) {
        let (screen, jobs) = (channel().0, channel().0);
        let ports = Ports::new(screen, self.tasks.clone(), jobs);
        let mut shelf = Shelf::new(self.docs().into_iter().collect());
        shelf.fill(&ports, SCREEN, &Settings::default());
    }

    /// Whether a pass says that all is synced.
    fn synced(&self) -> bool {
        matches!(self.sync(), Some(Report::News(News::Synced(..))))
    }

    /// A new note titled `title` holding `bytes`, closed.
    fn note(&self, title: &str, bytes: &[u8]) -> DocID {
        let (doc, _) = written(&self.tasks, title, bytes.to_vec());
        self.shut(doc);
        doc
    }

    /// Opens `doc`, has it hold `bytes`, and closes it: the file it then
    /// holds.
    fn write(&self, doc: DocID, bytes: &[u8]) -> Hash {
        let seq = load(&self.tasks, doc).seq;
        let file = redrawn(&self.tasks, (doc, seq + 1), bytes);
        self.shut(doc);
        file
    }

    /// The file `doc` holds, as the tablet shows it.
    fn shows(&self, doc: DocID) -> Option<Hash> {
        let shown = media(
            &load(&self.tasks, doc)
                .doc
                .tree()
                .body,
        );
        self.shut(doc);
        shown
    }

    /// Closes `doc`.
    fn shut(&self, doc: DocID) {
        self.tasks
            .send(Task::Shut(doc))
            .unwrap();
    }

    /// Makes `change` to the entry of `doc`.
    fn change(&self, doc: DocID, change: Change) {
        let changes = vec![change];
        self.tasks
            .send(Task::Entry { changes, doc })
            .unwrap();
    }

    /// Names what `doc` holds a version, if it is not one yet, saying
    /// `message` of it.
    fn mint(&self, doc: DocID, message: &str) {
        let Loaded { doc: held, seq, .. } = load(&self.tasks, doc);
        let file = media(&held.tree().body).expect("a file");
        let minting = Minting {
            written: Written::of(&held, seq),
            print: Print::new(*file.bytes()),
            message: message.into(),
            bump: Bump::Minor,
        };
        let reply = |reply| Task::Mint {
            reply,
            minting,
            doc,
        };
        ask(&self.tasks, reply).unwrap();
        self.shut(doc);
    }

    /// Has `doc` hold a link to version `head` of `to`, and nothing else.
    fn link(&self, doc: DocID, (to, head): (DocID, Hash)) {
        let mut held = Doc::new(Body::Canvas);
        held.apply(&Edit::insert(
            GlyphID::ROOT,
            0,
            Tree {
                kids: vec![Tree::leaf(GlyphID(2), Body::Snap)],
                ..Tree::leaf(GlyphID(1), taken((to, head), true))
            },
        ))
        .unwrap();
        let seq = load(&self.tasks, doc).seq + 1;
        self.tasks
            .send(Task::Checkpoint {
                written: Written::of(&held, seq),
                doc,
            })
            .unwrap();
        self.shut(doc);
        self.change(doc, Change::Links(Link::all(&held)));
    }

    /// Titles `doc` `title`.
    fn title(&self, doc: DocID, title: &str) {
        self.change(doc, Change::Fact(Fact::Title(title.into())));
    }

    /// Deletes `doc`.
    fn delete(&self, doc: DocID) {
        self.tasks
            .send(Task::Delete { doc })
            .unwrap();
    }

    /// The documents on the tablet, and their entries.
    fn docs(&self) -> BTreeMap<DocID, Meta> {
        ask(&self.tasks, Task::Footprint).unwrap();
        fs::read_dir(self.root.join("docs"))
            .unwrap()
            .map(Result::unwrap)
            .map(|folder| {
                let name = folder.file_name();
                let meta = fs::read(folder.path().join("meta")).unwrap();
                let doc = DocID::parse(name.to_str().unwrap()).unwrap();
                (doc, open(&meta).unwrap())
            })
            .collect()
    }

    /// The versions of `doc` the tablet knows by name.
    fn names(&self, doc: DocID) -> Names {
        made(&self.tasks, move |store| store.names(doc))
            .flatten()
            .unwrap_or_default()
    }

    /// The documents that have something the server has yet to take.
    fn owes(&self) -> Vec<DocID> {
        made(&self.tasks, |store| Ok(store.pushes())).unwrap()
    }
}

impl Dice {
    /// Those of `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// A number below `sides`.
    pub(crate) fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }

    /// One of `from`, if there is any.
    pub(crate) fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
}

/// Reads one request off `stream` and has the server `running` answer it,
/// unless the link goes down where `cut` says.
fn exchange(mut stream: &TcpStream, running: &Running, cut: Option<Cut>) {
    let Some((path, put, body)) = request(stream) else {
        return;
    };
    let service = running.lock().unwrap().clone();
    let (Some(service), true) = (service, cut != Some(Cut::Asking)) else {
        return;
    };
    let (code, answer) = match path.strip_prefix(OBJECTS) {
        Some(name) => {
            answered(&service, Hash::parse(name).unwrap(), put, &body)
        },
        None => {
            assert_eq!(path, MESSAGES);
            let Ok(Message::Request(request)) = open(&body) else {
                panic!("not a request");
            };
            (200, seal(&service.reply(request, true)))
        },
    };
    drop(service);
    if cut.is_none() {
        let length = answer.len();
        let head = format!(
            "HTTP/1.1 {code} Done\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n"
        );
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(&answer));
    }
}

/// The answer to a request to `put` object `hash`, which is `body`, or to
/// get it.
fn answered(
    service: &Service,
    hash: Hash,
    put: bool,
    body: &[u8],
) -> (u16, Vec<u8>) {
    match put {
        true => {
            assert!(service.put(hash, body).unwrap());
            (200, Vec::new())
        },
        false => match service.get(hash) {
            Ok(bytes) => (200, bytes),
            Err(_) => (404, Vec::new()),
        },
    }
}

/// The request that came over `stream`: its path, whether it is a put, and
/// its body.
fn request(stream: &TcpStream) -> Option<(String, bool, Vec<u8>)> {
    let mut reader = BufReader::new(stream);
    let head: Vec<String> = iter::from_fn(|| {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        (!line.trim().is_empty()).then_some(line)
    })
    .collect();
    let mut first = head.first()?.split(' ');
    let (method, path) = (first.next()?, first.next()?.to_owned());
    let length = head
        .iter()
        .filter_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        })
        .next()
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some((path, method == "PUT", body))
}

impl Pair {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let far = Far::new(&dir.path().join("server"));
        let tablets = ["one", "two"]
            .map(|name| Tablet::new(&dir.path().join(name), &far.address));
        let doc = tablets[0].note("Shared", b"at first");
        assert!(tablets.iter().all(Tablet::synced));
        Self {
            _dir: dir,
            tablets,
            doc,
            far,
        }
    }

    /// Has both tablets sync over a link that holds until neither has
    /// anything new to tell the other; then they and the server agree.
    fn agree(&self) {
        let [one, two] = &self.tablets;
        [one, two, one]
            .into_iter()
            .for_each(|tablet| drop(tablet.sync()));
        self.tablets
            .iter()
            .for_each(|tablet| {
                assert!(tablet.synced(), "nothing is stuck");
                assert_eq!(tablet.owes(), []);
                same(tablet, &self.far);
            });
        let docs = self
            .tablets
            .each_ref()
            .map(|tablet| {
                tablet
                    .docs()
                    .into_keys()
                    .collect::<Vec<_>>()
            });
        assert_eq!(docs[0], docs[1]);
    }

    /// What the note holds and is titled, as both tablets show it; nothing
    /// if it is no more.
    fn shown(&self) -> Option<(Hash, String)> {
        let [one, two] = self
            .tablets
            .each_ref()
            .map(|tablet| {
                let title = tablet
                    .docs()
                    .remove(&self.doc)?
                    .title;
                Some((tablet.shows(self.doc)?, title))
            });
        assert_eq!(one, two);
        one
    }

    /// How the server has the note titled, if it has it.
    fn titled(&self) -> Option<String> {
        self.far
            .card(self.doc)
            .map(|card| card.title)
    }
}

/// Checks that what `tablet` holds is what the server `far` does.
fn same(tablet: &Tablet, far: &Far) {
    tablet
        .docs()
        .into_iter()
        .for_each(|(doc, meta)| {
            let Names { base, head, .. } = tablet.names(doc);
            assert_eq!((base, head), (far.head(doc), far.head(doc)));
            let mints = far.mints(doc);
            assert_eq!(meta.mints, mints, "{doc} has the versions there");
            let card = Card {
                place: String::new(),
                ..far.card(doc).expect("an entry")
            };
            assert_eq!(meta.card(), card, "{doc} is entered as there");
        });
}

/// Runs `work` on a new pair, then has the first tablet sync over a link
/// that goes down for good in exchange `n`, for every `n` that takes, both
/// before and after the server acts on it; then runs `check` on the pair
/// once the link is back and all agree.
fn wherever_it_stops(work: impl Fn(&Pair), check: impl Fn(&Pair)) {
    let reached = |(n, cut): &(usize, Cut)| {
        let (n, cut) = (*n, *cut);
        let pair = Pair::new();
        work(&pair);
        let count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&count);
        pair.far.cut(move || {
            match counted
                .fetch_add(1, Ordering::Relaxed)
                .cmp(&n)
            {
                Order::Greater => Some(Cut::Asking),
                Order::Equal => Some(cut),
                Order::Less => None,
            }
        });
        pair.tablets[0].sync();
        pair.far.cut(|| None);
        pair.agree();
        check(&pair);
        count.load(Ordering::Relaxed) > n
    };
    let cuts = [Cut::Asking, Cut::Answering];
    let every = (0..).flat_map(|n| cuts.map(|cut| (n, cut)));
    let stops = every.take_while(reached).count();
    assert!(stops > 4, "a few exchanges: {stops}");
}

/// What a note holds once it holds `bytes`, and its title `title`.
fn holds(bytes: &[u8], title: &str) -> Option<(Hash, String)> {
    Some((Hash::of(bytes), title.into()))
}

#[test]
fn a_change_is_sent_whole_wherever_the_link_goes_down() {
    let work = |pair: &Pair| {
        let one = &pair.tablets[0];
        one.write(pair.doc, b"since");
        one.title(pair.doc, "Retitled");
        one.change(pair.doc, Change::Fact(Fact::Hidden(true)));
    };
    wherever_it_stops(work, |pair| {
        assert_eq!(pair.shown(), holds(b"since", "Retitled"));
    });
}

#[test]
fn what_was_sent_with_no_answer_is_known_as_its_own() {
    let stopped = |new: bool, n: usize| {
        let pair = Pair::new();
        let one = &pair.tablets[0];
        let doc = match new {
            true => one.note("New", b"one"),
            false => pair.doc,
        };
        one.write(doc, b"two");
        let mut asked = 0;
        pair.far.cut(move || {
            asked += 1;
            (asked > n).then_some(Cut::Answering)
        });
        one.sync();
        pair.far.cut(|| None);
        [b"three", b"fours"]
            .into_iter()
            .for_each(|bytes| {
                one.swept();
                one.write(doc, bytes);
            });
        pair.agree();
        let count = 1 + usize::from(new);
        assert_eq!(one.docs().len(), count, "no copy: {new}, {n}");
        assert_eq!(one.shows(doc), Some(Hash::of(b"fours")));
    };
    [false, true]
        .into_iter()
        .flat_map(|new| (0..16).map(move |n| (new, n)))
        .for_each(|(new, n)| stopped(new, n));
}

#[test]
fn a_new_note_is_sent_once_wherever_the_link_goes_down() {
    let work = |pair: &Pair| {
        pair.tablets[0].note("New", b"new");
    };
    wherever_it_stops(work, |pair| {
        assert_eq!(pair.tablets[1].docs().len(), 2);
    });
}

#[test]
fn a_deletion_holds_wherever_the_link_goes_down() {
    let work = |pair: &Pair| pair.tablets[0].delete(pair.doc);
    wherever_it_stops(work, |pair| assert_eq!(pair.shown(), None));
}

#[test]
fn what_was_done_elsewhere_comes_wherever_the_link_goes_down() {
    let work = |pair: &Pair| {
        let two = &pair.tablets[1];
        two.write(pair.doc, b"elsewhere");
        two.title(pair.doc, "Theirs");
        pair.tablets[0].title(pair.doc, "Ours");
        assert!(two.synced());
    };
    wherever_it_stops(work, |pair| {
        assert_eq!(pair.shown(), holds(b"elsewhere", "Ours"));
    });
}

#[test]
fn a_deletion_elsewhere_comes_wherever_the_link_goes_down() {
    let work = |pair: &Pair| {
        pair.tablets[1].delete(pair.doc);
        assert!(pair.tablets[1].synced());
    };
    wherever_it_stops(work, |pair| assert_eq!(pair.shown(), None));
}

#[test]
fn a_title_put_back_after_a_lost_answer_is_put_back_everywhere() {
    (0..12).for_each(|n| {
        let pair = Pair::new();
        let one = &pair.tablets[0];
        one.title(pair.doc, "Changed");
        let mut left = n;
        pair.far.cut(move || {
            left -= 1;
            (left < 0).then_some(Cut::Answering)
        });
        one.sync();
        pair.far.cut(|| None);
        one.title(pair.doc, "Shared");
        pair.agree();
        assert_eq!(pair.titled().as_deref(), Some("Shared"));
    });
}

impl World {
    fn new(seed: u64) -> Self {
        Self::with(seed, Box::new(opened))
    }

    /// One made of `seed`, whose server `opener` makes.
    fn with(seed: u64, opener: Opener) -> Self {
        let dir = tempdir().unwrap();
        let far = Far::with(&dir.path().join("server"), opener);
        let tablets = (0..2)
            .map(|n| {
                let root = dir
                    .path()
                    .join(format!("tablet {n}"));
                Tablet::new(&root, &far.address)
            })
            .collect();
        Self {
            dice: Dice::new(seed),
            written: HashSet::new(),
            titles: HashSet::new(),
            adrift: BTreeSet::new(),
            over: HashMap::new(),
            spent: HashSet::new(),
            done: vec![format!("world {seed}")],
            _dir: dir,
            tablets,
            far,
        }
    }

    /// Has something happen, and checks that nothing written is lost.
    fn turn(&mut self) {
        let n = self.dice.roll(2);
        let docs: Vec<DocID> = self.tablets[n]
            .docs()
            .into_keys()
            .collect();
        let doc = self.dice.pick(&docs);
        match (self.dice.roll(29), doc) {
            (0..=5, Some(doc)) => self.write(n, doc),
            (6..=8, Some(doc)) => self.retitle(n, doc),
            (9, Some(doc)) => self.delete(n, doc),
            (22..=23, Some(doc)) => self.mint(n, doc),
            (24..=25, _) => self.browse(n),
            (26, _) => self.stray(n),
            (27..=28, Some(doc)) => self.borrow(n, doc),
            (10, _) => self.keep(n),
            (11, _) => self.restore(n),
            (12, _) => self.preserve(),
            (13, _) => self.revive(),
            (14..=15, _) | (_, None) => self.create(n),
            _ => self.sync(n),
        }
        self.check();
    }

    /// Notes what is done, `what`, on tablet `n`.
    fn note(&mut self, n: usize, what: String) {
        self.done
            .push(format!("tablet {n} {what}"));
    }

    /// Bytes nothing held before.
    fn fresh(&self) -> Vec<u8> {
        format!("writing {}", self.done.len()).into_bytes()
    }

    fn create(&mut self, n: usize) {
        let bytes = self.fresh();
        let title = format!("Note {}", self.done.len());
        let doc = self.tablets[n].note(&title, &bytes);
        self.written
            .insert(Hash::of(&bytes));
        self.note(n, format!("makes {doc}: {}", Hash::of(&bytes)));
    }

    fn write(&mut self, n: usize, doc: DocID) {
        let bytes = self.fresh();
        let before = self.tablets[n].shows(doc);
        let file = self.tablets[n].write(doc, &bytes);
        self.written.insert(file);
        self.over
            .extend(before.map(|before| (file, before)));
        self.note(n, format!("writes in {doc}: {file}"));
    }

    fn retitle(&mut self, n: usize, doc: DocID) {
        let title = format!("Title {}", self.done.len());
        let before = self.tablets[n]
            .docs()
            .remove(&doc)
            .map(|meta| meta.title);
        self.titles.extend(
            before
                .filter(|_| self.adrift.is_empty())
                .map(|before| (doc, before)),
        );
        self.tablets[n].title(doc, &title);
        self.note(n, format!("titles {doc} {title}"));
    }

    fn mint(&mut self, n: usize, doc: DocID) {
        let message = format!("Version {}", self.done.len());
        self.tablets[n].mint(doc, &message);
        self.note(n, format!("names a version of {doc}: {message}"));
    }

    /// Has tablet `n` delete `doc`, and with it any title it had there:
    /// written in elsewhere, it comes back as it is known there.
    fn delete(&mut self, n: usize, doc: DocID) {
        let seen = self.tablets[n].shows(doc);
        let seen = self.line(seen);
        self.spent.extend(seen);
        self.titles
            .retain(|(titled, _)| *titled != doc);
        self.tablets[n].delete(doc);
        self.note(n, format!("deletes {doc}"));
    }

    /// Looks through the library of tablet `n`.
    fn browse(&mut self, n: usize) {
        self.tablets[n].browse();
        self.note(n, "shows its library".into());
    }

    /// Has tablet `n` let go of the content of `doc`, if the server holds all
    /// of it, and want it back once the other tablet wrote in it.
    fn borrow(&mut self, n: usize, doc: DocID) {
        let other = 1 - n;
        let tasks = self.tablets[n].tasks.clone();
        let cover = None;
        let gone = |reply| Task::Unload { reply, cover, doc };
        if !self.adrift.is_empty()
            || ask(&tasks, gone)
                .unwrap()
                .is_none()
        {
            return;
        }
        made(&tasks, move |store| store.part(doc)).unwrap();
        ask(&tasks, Task::Footprint).unwrap();
        if self.tablets[other]
            .docs()
            .contains_key(&doc)
        {
            self.write(other, doc);
            self.tablets[other].sync();
        }
        self.tablets[n].regain(doc);
        self.note(n, format!("lets go of {doc}, and wants it back"));
    }

    /// Has tablet `n` lose its place in the server's news.
    fn stray(&mut self, n: usize) {
        self.tablets[n].lose();
        self.note(n, "loses its place".into());
    }

    /// Has the link lose anything, from now on: one exchange in how many.
    fn weaken(&mut self) -> usize {
        let mut dice = Dice(self.dice.roll(1 << 30) as u64 | 1);
        let odds = [2, 6, 30, 1 << 40][self.dice.roll(4)];
        self.far
            .cut(move || match dice.roll(odds * 2) {
                0 => Some(Cut::Answering),
                1 => Some(Cut::Asking),
                _ => None,
            });
        odds
    }

    /// Syncs tablet `n` over a link that may lose anything.
    fn sync(&mut self, n: usize) {
        let odds = self.weaken();
        let told = self.tablets[n].sync();
        self.far.cut(|| None);
        let said = match &told {
            Some(Report::News(News::Stuck(_, why))) => why,
            Some(_) => "synced",
            None => "nothing",
        };
        self.note(n, format!("syncs, losing 1 in {odds}: {said}"));
        if let Some(Report::News(News::Synced(..))) = told {
            self.adrift.remove(&n);
            self.agrees(n);
        }
    }

    /// Checks that tablet `n` holds just what the server does.
    fn agrees(&self, n: usize) {
        let tablet = &self.tablets[n];
        same(tablet, &self.far);
        let theirs: BTreeSet<DocID> = self.docs();
        let ours = tablet.docs().into_keys().collect();
        assert_eq!(theirs, ours);
    }

    /// The documents the server has.
    fn docs(&self) -> BTreeSet<DocID> {
        self.far
            .news()
            .into_iter()
            .filter(|(_, latest)| !latest.deleted && latest.head.is_some())
            .map(|(doc, _)| doc)
            .collect()
    }

    /// Keeps a copy of tablet `n` as it is.
    fn keep(&mut self, n: usize) {
        self.reopen(n, |root| {
            let kept = root.with_extension("kept");
            let _ = fs::remove_dir_all(&kept);
            copied(root, &kept);
        });
        self.note(n, "is backed up".into());
    }

    /// Puts tablet `n` back to the last copy kept of it, if there is one.
    fn restore(&mut self, n: usize) {
        self.reopen(n, returned);
        self.note(n, "is put back".into());
        self.adrift.insert(n);
        self.forgive();
    }

    fn reopen(&mut self, n: usize, work: impl FnOnce(&Path)) {
        let tablet = self
            .tablets
            .remove(n)
            .stopped(work);
        self.tablets.insert(n, tablet);
    }

    /// Keeps a copy of the server as it is.
    fn preserve(&mut self) {
        self.far.stopped(|root| {
            let kept = root.with_extension("kept");
            let _ = fs::remove_dir_all(&kept);
            copied(root, &kept);
        });
        self.done
            .push("the server is backed up".into());
    }

    /// Puts the server back to the last copy kept of it, if there is one. A
    /// document only it had, as one just made of what another tablet wrote,
    /// goes with it, and what that holds need not be kept.
    fn revive(&mut self) {
        let had = self.docs().into_iter().map(|doc| {
            let file = self.theirs(doc);
            (doc, self.line(file))
        });
        let had: Vec<(DocID, Vec<Hash>)> = had.collect();
        self.far.stopped(returned);
        let left: HashSet<DocID> = self
            .tablets
            .iter()
            .flat_map(|tablet| tablet.docs().into_keys())
            .chain(self.docs())
            .collect();
        let gone = had
            .into_iter()
            .filter(|(doc, _)| !left.contains(doc))
            .flat_map(|(_, files)| files);
        self.spent.extend(gone);
        self.done
            .push("the server is put back".into());
        self.adrift = (0..self.tablets.len()).collect();
        self.forgive();
    }

    /// Takes what is nowhere, an earlier state having been put back, as lost
    /// with what was there, and any title given before as one that may
    /// stand.
    fn forgive(&mut self) {
        let held = self.held();
        let lost = self
            .written
            .iter()
            .filter(|file| !held.contains(file));
        self.spent.extend(lost);
        self.titles.clear();
    }

    /// `file` and all it took the place of, one after the other.
    fn line(&self, file: Option<Hash>) -> Vec<Hash> {
        iter::successors(file, |file| self.over.get(file).copied()).collect()
    }

    /// The file the server has in `doc`.
    fn theirs(&self, doc: DocID) -> Option<Hash> {
        let (_, head) = self
            .far
            .latest(Line::Content(doc))
            .unwrap();
        let bytes = self
            .far
            .service()
            .get(head.tree)
            .unwrap();
        media(&open::<Tree>(&bytes).unwrap().body)
    }

    /// Everything written that somebody still holds, or that something they
    /// hold took the place of.
    fn held(&self) -> HashSet<Hash> {
        let there = self
            .docs()
            .into_iter()
            .map(|doc| self.theirs(doc));
        let here = self
            .tablets
            .iter()
            .flat_map(|tablet| {
                tablet
                    .docs()
                    .into_keys()
                    .map(|doc| tablet.shows(doc))
            });
        here.chain(there)
            .flat_map(|file| self.line(file))
            .collect()
    }

    /// Checks that nothing written is lost.
    fn check(&self) {
        let held = self.held();
        let lost: Vec<&Hash> = self
            .written
            .iter()
            .filter(|file| !held.contains(file) && !self.spent.contains(file))
            .collect();
        assert!(lost.is_empty(), "lost: {lost:?}");
    }
}

impl World {
    /// Checks that no document has a title another was given over.
    fn named(&self) {
        let stale: Vec<(DocID, String)> = self
            .tablets
            .iter()
            .flat_map(|tablet| tablet.docs())
            .map(|(doc, meta)| (doc, meta.title))
            .filter(|titled| self.titles.contains(titled))
            .collect();
        assert!(stale.is_empty(), "given over: {stale:?}");
    }
}

impl Drop for World {
    /// Says what was done, if it is what failed.
    fn drop(&mut self) {
        if thread::panicking() {
            println!("\n{}", self.done.join("\n"));
        }
    }
}

/// A server with its files in `root`, which answers any tablet.
fn opened(root: &Path) -> Service {
    Service::open(root)
        .unwrap()
        .opened()
}

/// The seeds to try many worlds of: as many as `WORLDS` says, from `SEED`.
pub(crate) fn seeds() -> Range<u64> {
    let given = |name| {
        env::var(name)
            .ok()?
            .parse::<u64>()
            .ok()
    };
    let from = given("SEED").unwrap_or(100);
    from..from + given("WORLDS").unwrap_or(100)
}

/// Puts what is kept of `root` in its place, if anything is.
fn returned(root: &Path) {
    let kept = root.with_extension("kept");
    if kept.exists() {
        fs::remove_dir_all(root).unwrap();
        copied(&kept, root);
    }
}

/// Has a world made of `seed` live through some turns, then come to agree.
fn lived(seed: u64) {
    let mut world = World::new(seed);
    (0..60).for_each(|_| world.turn());
    [0, 1, 0, 1]
        .into_iter()
        .for_each(|n| {
            world.tablets[n].sync();
            world.check();
        });
    [0, 1].into_iter().for_each(|n| {
        assert!(world.tablets[n].synced(), "tablet {n} is stuck");
        world.agrees(n);
    });
    world.named();
}

#[test]
fn a_note_written_on_both_tablets_is_kept_twice() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let theirs = two.write(pair.doc, b"an hour of work");
    let ours = one.write(pair.doc, b"a stray dot");
    assert!(two.synced() && one.synced());
    pair.agree();
    assert_eq!(pair.shown(), holds(b"a stray dot", "Shared"));
    let (copy, meta) = one
        .docs()
        .into_iter()
        .find(|(doc, _)| *doc != pair.doc)
        .expect("a second document");
    assert_eq!(meta.title, "Shared (other copy)");
    let both = [one, two].map(|tablet| tablet.shows(copy));
    assert_eq!(both, [Some(theirs), Some(theirs)]);
    let theirs = two.write(pair.doc, b"after both");
    assert!(two.synced() && one.synced());
    assert_eq!(one.shows(pair.doc), Some(theirs), "in step again");
    assert_ne!(ours, theirs);
    assert_eq!(one.docs().len(), 2, "with no more copies");
}

#[test]
fn a_server_put_back_makes_no_copy_of_what_the_tablet_wrote_over() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| copied(root, &kept));
    [&b"second"[..], b"third"]
        .into_iter()
        .for_each(|bytes| {
            one.write(pair.doc, bytes);
            assert!(one.synced());
        });
    pair.far.stopped(returned);
    pair.agree();
    assert_eq!(pair.shown(), holds(b"third", "Shared"));
    assert_eq!(one.docs().len(), 1);
}

#[test]
fn an_entry_changed_on_both_tablets_keeps_what_each_changed() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.title(pair.doc, "Ours");
    two.change(pair.doc, Change::Fact(Fact::Hidden(true)));
    two.title(pair.doc, "Theirs");
    assert!(one.synced());
    pair.agree();
    let card = pair
        .far
        .card(pair.doc)
        .expect("an entry");
    assert_eq!(
        (card.title.as_str(), card.hidden),
        ("Theirs", true)
    );
    let asked = Request::Versions {
        line: Line::Entry(pair.doc),
        from: None,
    };
    let answer = pair.far.service().handle(asked);
    let Response::Versions(versions) = answer else {
        panic!("no versions");
    };
    assert_eq!(versions.len(), 3, "each kept");
}

#[test]
fn versions_named_on_both_tablets_both_stay() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.mint(pair.doc, "ours");
    two.write(pair.doc, b"elsewhere");
    two.mint(pair.doc, "theirs");
    assert!(two.synced());
    pair.agree();
    let named: Vec<(String, String)> = pair
        .far
        .mints(pair.doc)
        .into_iter()
        .map(|mint| (mint.number.to_string(), mint.message))
        .collect();
    let [first, second] = &named[..] else {
        panic!("{named:?}");
    };
    assert_eq!(first, &("0.1.0".into(), "theirs".into()));
    assert_eq!(second, &("0.2.0".into(), "ours".into()));
}

#[test]
fn what_was_written_elsewhere_comes_once_a_note_is_closed() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let shown = || {
        media(
            &load(&one.tasks, pair.doc)
                .doc
                .tree()
                .body,
        )
    };
    let before = shown();
    let newer = two.write(pair.doc, b"an hour of work");
    assert!(two.synced());
    assert!(
        !one.synced(),
        "something waits for it to be closed"
    );
    assert_eq!(shown(), before, "open, and so as it was");
    one.shut(pair.doc);
    assert!(one.synced());
    assert_eq!(one.shows(pair.doc), Some(newer));
}

#[test]
fn a_note_deleted_elsewhere_goes_once_it_is_closed() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    load(&one.tasks, pair.doc);
    two.delete(pair.doc);
    assert!(two.synced());
    assert!(!one.synced(), "it waits to be closed");
    assert_eq!(one.docs().len(), 1);
    one.title(pair.doc, "Renamed");
    one.shut(pair.doc);
    one.mirror
        .fresh(Command::Sync)
        .unwrap();
    let gone = one
        .heard
        .try_iter()
        .filter(|told| matches!(told, Report::News(News::Gone(doc)) if *doc == pair.doc));
    assert_eq!(gone.count(), 1, "the app is told, once");
    pair.agree();
    assert_eq!(pair.shown(), None, "a new title keeps no note");
}

#[test]
fn a_note_deleted_elsewhere_and_written_in_here_comes_back_whole() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.title(pair.doc, "Mine");
    one.mint(pair.doc, "first");
    pair.agree();
    two.delete(pair.doc);
    assert!(two.synced());
    one.write(pair.doc, b"written since");
    pair.agree();
    assert_eq!(pair.shown(), holds(b"written since", "Mine"));
    assert_eq!(
        pair.far.mints(pair.doc).len(),
        1,
        "its versions too"
    );
}

#[test]
fn a_note_written_elsewhere_is_not_deleted_and_comes_back() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.delete(pair.doc);
    two.write(pair.doc, b"written meanwhile");
    assert!(two.synced());
    pair.agree();
    assert_eq!(
        pair.shown(),
        holds(b"written meanwhile", "Shared")
    );
    one.delete(pair.doc);
    pair.agree();
    assert_eq!(pair.shown(), None, "deleted as it is now");
}

#[test]
fn whatever_happens_nothing_is_lost_and_all_come_to_agree() {
    (1..=6).for_each(lived);
}

#[test]
#[ignore = "takes minutes: run it after changing how things are synced"]
fn whatever_happens_in_many_worlds_nothing_is_lost() {
    seeds().for_each(lived);
}

#[test]
fn a_document_looked_at_in_the_library_goes_on_following_the_other_tablet() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.browse();
    two.write(pair.doc, b"an hour of work");
    assert!(two.synced() && one.synced());
    assert_eq!(pair.shown(), holds(b"an hour of work", "Shared"));
    one.browse();
    two.delete(pair.doc);
    assert!(two.synced() && one.synced());
    assert_eq!(pair.shown(), None);
}

#[test]
fn a_tablet_that_starts_over_undoes_nothing_done_elsewhere() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let other = one.note("Other", b"other");
    assert!(one.synced() && two.synced());
    two.title(pair.doc, "The Antichrist");
    two.delete(other);
    assert!(two.synced());
    one.lose();
    one.change(pair.doc, Change::Fact(Fact::Hidden(true)));
    pair.agree();
    assert_eq!(pair.titled().as_deref(), Some("The Antichrist"));
    assert!(
        two.docs()[&pair.doc].hidden,
        "what it changed stands too"
    );
    assert_eq!(two.docs().len(), 1, "what was deleted stays so");
}

#[test]
fn a_document_deleted_elsewhere_goes_though_its_content_is_not_here() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.unload(pair.doc);
    two.delete(pair.doc);
    assert!(two.synced());
    one.lose();
    pair.agree();
    assert_eq!(pair.shown(), None);
}

#[test]
fn a_title_stands_though_the_server_went_back_before_it() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| copied(root, &kept));
    one.title(pair.doc, "Changed");
    assert!(one.synced() && two.synced());
    pair.far.stopped(returned);
    pair.agree();
    assert_eq!(pair.titled().as_deref(), Some("Changed"));
}

#[test]
fn what_a_deletion_never_saw_is_kept_though_the_tablet_lost_its_place() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| copied(root, &kept));
    one.write(pair.doc, b"since");
    assert!(one.synced());
    pair.far.stopped(returned);
    two.delete(pair.doc);
    assert!(two.synced());
    one.lose();
    pair.agree();
    assert_eq!(pair.shown(), holds(b"since", "Shared"));
}

#[test]
fn a_document_the_server_lists_no_more_is_listed_again_though_unloaded() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let tables = |from: &Path, to: &Path| {
        fs::create_dir_all(to).unwrap();
        ["server.db", "server.db-wal", "server.db-shm"]
            .into_iter()
            .for_each(|name| {
                let _ = fs::remove_file(to.join(name));
                let _ = fs::copy(from.join(name), to.join(name));
            });
    };
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| tables(root, &kept));
    let doc = one.note("Second", b"since");
    assert!(one.synced());
    one.unload(doc);
    assert!(one.synced());
    pair.far
        .stopped(|root| tables(&kept, root));
    assert!(one.synced() && two.synced());
    assert!(two.docs().contains_key(&doc));
}

#[test]
fn a_note_deleted_after_the_server_went_back_stays_deleted() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| copied(root, &kept));
    one.write(pair.doc, b"since");
    assert!(one.synced());
    pair.far.stopped(returned);
    one.delete(pair.doc);
    pair.agree();
    assert_eq!(pair.shown(), None);
}

#[test]
fn naming_what_both_tablets_hold_makes_no_second_document() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.mint(pair.doc, "Mine");
    two.mint(pair.doc, "Yours");
    pair.agree();
    assert_eq!(one.docs().len(), 1);
    let names: Vec<String> = pair
        .far
        .mints(pair.doc)
        .into_iter()
        .map(|mint| mint.message)
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn a_tablet_put_back_offers_no_version_the_server_has() {
    let Pair {
        tablets,
        far,
        doc,
        _dir,
    } = Pair::new();
    let [one, two] = tablets;
    two.write(doc, b"elsewhere");
    two.mint(doc, "Theirs");
    assert!(two.synced());
    one.mint(doc, "Ours");
    let one = one.stopped(|root| copied(root, &root.with_extension("kept")));
    one.sync();
    assert!(one.synced());
    let one = one.stopped(returned);
    one.sync();
    assert!(one.synced(), "nothing is offered twice");
    assert_eq!(far.mints(doc).len(), 2);
}

#[test]
fn a_named_version_that_is_nowhere_does_not_stop_those_after_it() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    let kept = pair
        .far
        .root
        .with_extension("kept");
    pair.far
        .stopped(|root| copied(root, &kept));
    one.write(pair.doc, b"second");
    one.mint(pair.doc, "Lost");
    assert!(one.synced());
    one.unload(pair.doc);
    assert!(one.synced());
    pair.far.stopped(returned);
    one.sync();
    one.want(pair.doc);
    one.sync();
    one.write(pair.doc, b"third");
    one.mint(pair.doc, "Kept");
    pair.agree();
    let named: Vec<String> = pair
        .far
        .mints(pair.doc)
        .into_iter()
        .map(|mint| mint.message)
        .collect();
    assert_eq!(named.last().map(String::as_str), Some("Kept"));
    assert!(!named.contains(&"Lost".to_owned()), "{named:?}");
}

#[test]
fn what_was_only_journaled_as_the_tablet_stopped_is_sent() {
    let Pair { tablets, _dir, .. } = Pair::new();
    let [one, two] = tablets;
    let doc = fresh();
    let written = Written::of(&Doc::new(Body::Canvas), 0);
    let meta = Meta::new("Diary".into(), Stamp(1));
    let make = Task::Create { written, meta, doc };
    one.tasks.send(make).unwrap();
    assert!(one.synced() && two.synced());
    let edit = Edit::insert(
        GlyphID::ROOT,
        0,
        Tree::leaf(GlyphID(1), Body::Stroke(stroke(100))),
    );
    let seq = 1;
    one.tasks
        .send(Task::Journal { edit, doc, seq })
        .unwrap();
    let one = one.stopped(|_| ());
    assert_eq!(one.owes(), [doc]);
    assert!(one.synced() && two.synced());
    let strokes = [&one, &two].map(|tablet| {
        let held = load(&tablet.tasks, doc).doc;
        held.kids(GlyphID::ROOT).len()
    });
    assert_eq!(strokes, [1, 1]);
}

#[test]
fn a_link_opens_though_its_source_was_unloaded_and_then_deleted() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    one.mint(pair.doc, "Read");
    let head = one.docs()[&pair.doc].mints[0].head;
    let holder = one.note("Holder", b"holder");
    one.link(holder, (pair.doc, head));
    assert!(one.synced());
    one.unload(pair.doc);
    one.delete(pair.doc);
    assert!(one.synced());
    let there = ask(&one.tasks, tell(move |store| store.version(head)));
    assert!(there.unwrap().is_some());
}

#[test]
fn an_unloaded_document_is_known_to_link_to_what_it_came_to_elsewhere() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.mint(pair.doc, "Read");
    let holder = one.note("Holder", b"holder");
    assert!(one.synced() && two.synced());
    one.unload(holder);
    assert!(one.synced());
    let head = two.docs()[&pair.doc].mints[0].head;
    two.link(holder, (pair.doc, head));
    assert!(two.synced() && one.synced());
    let links = [one, two].map(|tablet| tablet.docs()[&holder].links.len());
    assert_eq!(links, [1, 1]);
}

#[test]
fn a_document_whose_entry_is_damaged_gets_it_back_from_the_server() {
    let Pair {
        tablets, doc, _dir, ..
    } = Pair::new();
    let [one, two] = tablets;
    one.mint(doc, "Read");
    assert!(one.synced() && two.synced());
    let one = one.stopped(|root| {
        let entry = root
            .join("docs")
            .join(doc.to_string())
            .join("meta");
        fs::write(entry, b"").unwrap();
    });
    assert_eq!(
        one.docs()[&doc].title,
        "Untitled",
        "it is there at once"
    );
    assert!(one.synced());
    let [ours, theirs] = [&one, &two].map(|tablet| tablet.docs()[&doc].clone());
    assert_eq!(
        (ours.title, ours.mints),
        (theirs.title, theirs.mints)
    );
}

#[test]
fn a_deletion_taken_as_the_power_goes_leaves_nothing() {
    let Pair {
        tablets, doc, _dir, ..
    } = Pair::new();
    let [one, two] = tablets;
    let file = one.shows(doc).unwrap();
    let dir = one
        .root
        .join("docs")
        .join(doc.to_string());
    two.delete(doc);
    assert!(two.synced());
    let one = one.stopped(|_| fs::remove_file(dir.join("meta")).unwrap());
    assert!(one.synced());
    ask(&one.tasks, Task::Footprint).unwrap();
    assert!(!dir.exists() && !object(&one.root, file).exists());
}

#[test]
fn damage_to_what_was_does_not_stop_backing_up_what_is() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    one.write(pair.doc, b"second");
    let second = one.names(pair.doc).head.unwrap();
    one.write(pair.doc, b"third");
    one.damage(second);
    one.set(7);
    one.set(8);
    let before = one.set(9).unwrap();
    one.damage(before);
    assert!(one.synced(), "though neither history reads");
    one.set(10);
    one.write(pair.doc, b"fourth");
    assert!(one.synced() && two.synced());
    assert_eq!(pair.shown(), holds(b"fourth", "Shared"));
}

#[test]
fn damage_to_where_the_settings_stand_stops_nothing() {
    let Pair {
        tablets,
        doc,
        _dir,
        far,
    } = Pair::new();
    let [one, _two] = tablets;
    one.set(5);
    assert!(one.synced());
    let one = one.stopped(|root| fs::write(root.join("config"), b"?").unwrap());
    let file = one.shows(doc).unwrap();
    one.delete(doc);
    one.swept();
    assert!(!object(&one.root, file).exists(), "nor a sweep");
    one.set(6);
    assert!(one.synced());
    assert_eq!(far.idle(&one), Some(6));
    let one = one.stopped(|root| fs::write(root.join("config"), b"?").unwrap());
    far.stopped(|root| {
        fs::remove_dir_all(root).unwrap();
        fs::create_dir_all(root).unwrap();
    });
    let note = one.note("New", b"new");
    assert!(one.synced(), "nor starting over");
    assert!(far.head(note).is_some());
}

#[test]
fn a_version_of_the_settings_that_is_damaged_holds_back_no_other() {
    let Pair {
        tablets, _dir, far, ..
    } = Pair::new();
    let [one, _two] = tablets;
    one.set(5);
    assert!(one.synced());
    one.set(6);
    let before = one.set(7).unwrap();
    let before = fs::read(object(&one.root, before)).unwrap();
    let before: Head = open(&before).unwrap();
    fs::remove_file(object(&one.root, before.tree)).unwrap();
    one.set(8);
    assert!(one.synced());
    assert_eq!(far.idle(&one), Some(8));
}

#[test]
fn settings_that_cannot_be_sent_are_never_told_as_synced() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    one.set(5);
    assert!(one.synced());
    one.set(6);
    let place = one.root.join("config");
    fs::set_permissions(&place, Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(
        one.sync(),
        Some(Report::News(News::Stuck(None, _)))
    ));
    one.write(pair.doc, b"second");
    let _ = one.mirror.fresh(Command::Look);
    let told: Vec<Report> = one.heard.try_iter().collect();
    assert!(
        matches!(told[..], [.., Report::News(News::Rested)]),
        "nor by a look"
    );
}

#[test]
fn a_sweep_during_a_push_takes_nothing_it_sends() {
    (0..16).for_each(|at| {
        let pair = Pair::new();
        let one = &pair.tablets[0];
        let other = one.note("Other", b"other");
        one.sync();
        one.write(pair.doc, b"second");
        let (tasks, doc) = (one.tasks.clone(), pair.doc);
        let mut n = 0;
        pair.far.cut(move || {
            n += 1;
            if n == at {
                let seq = load(&tasks, doc).seq;
                redrawn(&tasks, (doc, seq + 1), b"third");
                tasks
                    .send(Task::Shut(doc))
                    .unwrap();
                tasks
                    .send(Task::Delete { doc: other })
                    .unwrap();
                ask(&tasks, Task::Footprint).unwrap();
            }
            None
        });
        let stuck = matches!(one.sync(), Some(Report::News(News::Stuck(..))));
        pair.far.cut(|| None);
        assert!(!stuck, "at request {at}");
    });
}

#[test]
fn a_book_that_changes_elsewhere_while_open_has_its_new_count() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    let (doc, _) = written(&one.tasks, "Book", letter(3));
    one.shut(doc);
    assert!(one.synced() && two.synced());
    load(&two.tasks, doc);
    one.write(doc, &letter(4));
    assert!(one.synced());
    two.sync();
    two.shut(doc);
    assert!(two.synced());
    assert_eq!(two.docs()[&doc].count, Some(4));
}

#[test]
fn a_pass_that_failed_is_done_whole_whatever_is_asked_next() {
    let Pair {
        tablets,
        doc,
        _dir,
        far,
    } = Pair::new();
    let [one, _two] = tablets;
    one.sync();
    let file = one.write(doc, b"unsent");
    far.cut(|| Some(Cut::Asking));
    let Tablet {
        heard,
        mirror,
        tasks,
        _end,
        ..
    } = one;
    let sync = mirror.spawn();
    let down =
        |told: &Report| matches!(told, Report::News(News::Link(Reach::Down)));
    assert!(
        heard
            .iter()
            .any(|told| down(&told))
    );
    far.cut(|| None);
    sync.send(Command::Look).unwrap();
    let synced = |told: &Report| matches!(told, Report::News(News::Synced(..)));
    assert!(
        heard
            .iter()
            .any(|told| synced(&told))
    );
    drop((sync, tasks));
    let head = far
        .latest(Line::Content(doc))
        .unwrap()
        .1;
    let tree: Tree = open(
        &far.service()
            .get(head.tree)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(media(&tree.body), Some(file));
}

#[test]
fn an_entry_is_taken_before_what_it_says_so_it_is_never_behind() {
    let Pair {
        tablets, doc, _dir, ..
    } = Pair::new();
    let [one, two] = tablets;
    let refs = one
        .root
        .join("docs")
        .join(doc.to_string())
        .join("refs");
    let before = fs::read(&refs).unwrap();
    two.write(doc, b"elsewhere");
    assert!(two.synced() && one.synced());
    let one = one.stopped(|_| fs::write(&refs, before).unwrap());
    one.lose();
    assert!(one.synced());
    assert_eq!(one.shows(doc), Some(Hash::of(b"elsewhere")));
}

#[test]
fn what_another_library_exported_is_a_tablets_to_go_on_with() {
    let pair = Pair::new();
    let there = &pair.tablets[0];
    let linked = |title: &str, to: DocID| {
        assert!(there.synced());
        let doc = there.note(title, title.as_bytes());
        there.link(doc, (to, pair.far.head(to).unwrap()));
        doc
    };
    linked("Holder", linked("Source", pair.doc));
    assert!(there.synced());
    let dir = tempdir().unwrap();
    let [file, root, own] =
        ["Holder.stepanova", "server", "one"].map(|name| dir.path().join(name));
    let wanted = Wanted {
        target: Target::Stepanova,
        out: Some(file.clone()),
        words: "Holder".into(),
        hidden: false,
        linked: true,
        all: false,
    };
    wanted
        .export(&pair.far.root, &mut io::sink())
        .unwrap();
    let far = Far::new(&root);
    let tablet = Tablet::new(&own, &far.address);
    let came = import(&root, &file, "Math/algebra").unwrap();
    assert!(tablet.synced());
    let [holder, source] = [0, 1].map(|n: usize| came[n].doc);
    let docs = tablet.docs();
    let synced = docs[&holder]
        .synced
        .as_ref()
        .unwrap();
    assert_eq!(synced.card.place, "Math/algebra");
    assert_eq!(docs[&holder].links[0].path.doc, source);
    assert!(
        docs[&source].links.is_empty(),
        "a copy, of what stayed"
    );
    let before = far.head(source);
    tablet.link(source, (holder, far.head(holder).unwrap()));
    assert!(tablet.synced());
    same(&tablet, &far);
    assert_ne!(
        far.head(source),
        before,
        "what is written there is sent"
    );
}
