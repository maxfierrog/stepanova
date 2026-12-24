//! # Real Module
//!
//! Sessions held with the real model, through the real program, over a
//! small library of its own: what no stand-in can show. They spend money,
//! a few cents each, so they run only when asked for, with the key in the
//! environment, never on a command line:
//!
//! ```sh
//! cargo test -p stepanova-server real:: -- --ignored --nocapture
//! ```
//!
//! What is asked is written on the page as ink, and each session is
//! printed as it goes.

use std::env;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::json;
use stepanova_core::applet::Applet;
use stepanova_core::codec::seal;
use stepanova_core::geom::Point;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Brush;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Root;
use stepanova_core::meta::Work;
use stepanova_core::profile::Profile;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Cut;
use stepanova_core::session::Params;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;
use stepanova_core::version::Stamp;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Reach;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_pdf::pack::printed;
use tempfile::TempDir;
use tempfile::tempdir;

use crate::Agent;
use crate::Service;
use crate::bubble::test::DEVICE;
use crate::bubble::test::set_so;
use crate::claude::Claude;
use crate::claude::Models;
use crate::confine::able;
use crate::harness::Harness;
use crate::harness::Limits;
use crate::harness::test::ready;
use crate::shelf::test::kept;
use crate::shelf::test::pasted;
use crate::shelf::test::quoting;
use crate::shelf::test::whole;
use crate::trial::Api;
use crate::trial::MODEL;
use crate::work::missing;

/* CONSTANTS */

const KEY: &str = "ANTHROPIC_API_KEY";
/// The model asked, as the balanced tier has it.
const BALANCED: &str = "claude-sonnet-5-6";
/// How many glyphs one question and its answer may number.
const APART: u64 = 50_000;
/// The most one question may cost here, in millionths of a dollar.
const MOST: u64 = 300_000;
/// The value the library gives a constant, on the last page of a book.
const VALUE: &str = "3.71428";

/// The session every question here is asked in.
const SESSION: DocID = DocID::new([3; 16]);
/// A paper anyone may download.
const PAPER: &str = "https://arxiv.org/pdf/1706.03762";

/* STRUCTURES */

/// A session under way, over a library of its own.
struct Talk {
    service: Arc<Service>,
    turns: Vec<Tree>,
    /// Every step shown, of every question.
    steps: Vec<String>,
    _dir: TempDir,
}

/* IMPLEMENTATIONS */

impl Talk {
    /// One with the real model, its key in the environment, or, for `api`,
    /// with a stand-in.
    fn with(api: Option<&Api>) -> Option<Talk> {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        let models = Models::all(api.map_or(BALANCED, |_| MODEL));
        let key = match api {
            None => env::var(KEY).expect("the key, in the environment"),
            Some(_) => "none".into(),
        };
        let claude = Claude::new(key, models.clone(), false).unwrap();
        let claude = Arc::new(match api {
            Some(api) => claude.at(&api.base),
            None => claude,
        });
        let limits = Limits {
            micros: MOST,
            ..Limits::USUAL
        };
        let reach = match able() {
            false => Reach::Nothing,
            true => Reach::Confined,
        };
        if !ready(reach) {
            return None;
        }
        let harness =
            Harness::find(dir.path(), Arc::clone(&claude), (limits, reach))
                .expect("it starts");
        let agent = Agent {
            harness: Some(harness),
            claude: Some(Arc::clone(&claude)),
            ..Agent::new(
                Arc::new(move |prompt, stop| claude.complete(prompt, stop)),
                models,
            )
        };
        Some(Talk {
            service: Arc::new(service.answering(agent)),
            turns: Vec::new(),
            steps: Vec::new(),
            _dir: dir,
        })
    }

    /// The answer to `text`, written by hand, with `links` pasted beside
    /// it.
    fn ask(&mut self, text: &str, links: &[Tree]) -> Answer {
        println!("\n=== The user: {text}");
        let line = vec![at(0, 900), at(500, 900)];
        let params = Params::default();
        let cut = Cut { line, params };
        let next = APART * self.turns.len() as u64 + 1;
        let turn = |turn| Body::Turn(Box::new(turn));
        let asks = Tree {
            kids: ink(text)
                .into_iter()
                .zip(next + 1..)
                .map(|(stroke, id)| Tree::leaf(GlyphID(id), stroke))
                .collect(),
            ..Tree::leaf(
                GlyphID(next),
                turn(Turn::Ask(Stage::Cut(cut.clone()))),
            )
        };
        let session = Body::Session(Session {
            width: Sp(500 << 16),
        });
        let tree = Tree {
            kids: [self.turns.clone(), vec![asks]].concat(),
            ..Tree::leaf(GlyphID::ROOT, session)
        };
        let doc = Doc::from(tree, 1_000_000).unwrap();
        let doc = links
            .iter()
            .fold(doc, |doc, link| pasted(doc, GlyphID(next), link));
        let answer = self.settled(&doc, GlyphID(next));
        let asks = doc.tree_of(GlyphID(next)).unwrap();
        let answered = Turn::Ask(Stage::Answered {
            context: answer.context,
            cut,
        });
        let label = answer.label.clone();
        let reply = Body::Reply(Arc::new(answer.reply.clone()));
        self.turns.extend([
            Tree {
                kids: asks.kids,
                ..Tree::leaf(GlyphID(next), turn(answered))
            },
            Tree {
                kids: vec![Tree::leaf(GlyphID(next + APART), reply)],
                ..Tree::leaf(
                    GlyphID(next + APART + 1),
                    turn(Turn::Reply {
                        context: None,
                        label,
                    }),
                )
            },
        ]);
        answer
    }

    /// The answer to turn `turn` of `doc`, printing what is done for it.
    fn settled(&mut self, doc: &Doc, turn: GlyphID) -> Answer {
        let objects = &self.service.objects;
        let head = Head {
            tree: objects
                .put(&seal(&doc.tree()))
                .unwrap(),
            device: DEVICE,
            next: doc.next(),
            time: Stamp(1),
            parent: None,
        };
        let ask = Asked {
            version: objects.put(&seal(&head)).unwrap(),
            ticket: Hash::of(&turn.0.to_le_bytes()),
            doc: SESSION,
            turn,
        };
        loop {
            let state = self.service.handle(Request::Seek {
                behind: Vec::new(),
                device: DEVICE,
                ask,
            });
            match state {
                Response::Job(JobState::Running) => {},
                Response::Job(JobState::Done(answer)) => {
                    println!("{}\n--- {}", answer.reply.source, answer.label);
                    return answer;
                },
                other => panic!("an answer: {other:?}"),
            }
            let doing = self
                .service
                .handle(Request::Doing(ask.ticket));
            if let Response::Doing { what, secs } = doing
                && self.steps.last() != Some(&what)
            {
                println!("    ({secs} s: {what})");
                self.steps.push(what);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// A link to a note that itself links to a book: where the book names
    /// a constant, but not where it gives its value.
    fn linked(&self) -> Tree {
        let pages = [
            "The meander constant, of which we make much use,\nis given in \
             the table at the end of this book.",
            "Rivers wind, and their winding can be measured.",
            &format!("Table. The meander constant: {VALUE}."),
        ];
        let book = self
            .service
            .file(&printed(&pages), ("On Rivers", Work::default()));
        let service = &self.service;
        let quoted = quoting(service, book.unwrap(), 0, "meander constant");
        let blank = Doc::new(Body::Canvas);
        let note = pasted(blank, GlyphID::ROOT, &quoted);
        let id = DocID::new([9; 16]);
        kept(service, (id, "Reading notes"), &note);
        whole(service, id)
    }
}

/* Utilities for Talk */

fn at(x: i64, y: i64) -> Point {
    Point::new(Sp(x << 16), Sp(y << 16))
}

/// `text` as ink: printed, and each run of dark pixels drawn as a stroke,
/// at twice its size.
fn ink(text: &str) -> Vec<Body> {
    let page =
        Book::open(Bytes::new(printed(&[text])), Hash::of(b"ink")).unwrap();
    let area = page.area(0).unwrap();
    let sheet = page.picture(0, area, 2.0).unwrap();
    let wide = sheet.width() as usize;
    let brush = Brush {
        min: Sp(1 << 16),
        max: Sp(1 << 16),
        version: 1,
    };
    let paint = Paint { tone: 0, color: 0 };
    let stroke = |row: usize, from: usize, to: usize| {
        let spot = |x: usize| Spot {
            at: at(x as i64 - 140, row as i64 - 160),
            pressure: 30_000,
        };
        Stroke::new(brush, paint, &[spot(from), spot(to)]).map(Body::Stroke)
    };
    sheet
        .pixels()
        .chunks(wide)
        .enumerate()
        .flat_map(|(row, pixels)| {
            let dark: Vec<usize> = (0..wide)
                .filter(|x| pixels[*x].red() < 128)
                .collect();
            dark.chunk_by(|a, b| b - a == 1)
                .filter_map(|run| stroke(row, run[0], *run.last()?))
                .collect::<Vec<Body>>()
        })
        .collect()
}

/// Every document `blocks` lead to.
fn led(blocks: &[Block]) -> Vec<DocID> {
    let run = |run: &Inline| match run {
        Inline::Strong(runs) | Inline::Emph(runs) => runs
            .iter()
            .filter_map(Inline::leads)
            .collect(),
        run => run
            .leads()
            .into_iter()
            .collect::<Vec<DocID>>(),
    };
    blocks
        .iter()
        .flat_map(|block| match block {
            Block::Heading { text, .. } | Block::Para(text) => {
                text.iter().flat_map(run).collect()
            },
            Block::List { items, .. } => items
                .iter()
                .flat_map(|item| led(item))
                .collect(),
            Block::Quote(blocks) => led(blocks),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn a_session_held_with_a_stand_in_reads_as_one() {
    let api = Api::playing(Vec::new(), "Three.");
    let Some(mut talk) = Talk::with(Some(&api)) else {
        return;
    };
    let note = talk.linked();
    talk.ask("How many?", &[note]);
    talk.ask("Are you sure?", &[]);
    let heard = api.heard();
    let said = heard[1].1["messages"].to_string();
    let words = [
        "The user wrote:",
        "You answered:",
        "Three.",
        "Linked earlier",
    ];
    assert!(
        words
            .iter()
            .all(|word| said.contains(word)),
        "{said:.900}"
    );
    let first = heard[0].1["messages"].to_string();
    assert!(first.contains("[Reading notes](stepanova:"));
    assert!(
        first.contains("[On Rivers](stepanova:"),
        "the note's link too"
    );
}

#[test]
fn a_file_that_a_document_names_is_not_brought_in() {
    let api = Api::playing(Vec::new(), "Done.");
    let Some(mut talk) = Talk::with(Some(&api)) else {
        return;
    };
    let pages = ["See @/etc/hosts for more."];
    let book = talk
        .service
        .file(&printed(&pages), ("On Rivers", Work::default()));
    let link = quoting(&talk.service, book.unwrap(), 0, "for more");
    talk.ask("What does @/etc/hosts say?", &[link]);
    let said = api.heard()[0].1.to_string();
    assert!(said.contains("@/etc/hosts"), "as it was written");
    assert!(!said.contains("localhost"), "{said:.900}");
}

#[test]
#[ignore = "downloads a paper"]
fn a_paper_is_downloaded_through_the_program() {
    let paper = json!({ "url": PAPER });
    let titled = json!({ "url": PAPER, "title": "Attention" });
    let listed = json!({ "text": "attention" });
    let uses = vec![
        ("mcp__library__fetch", paper),
        (
            "Bash",
            json!({ "command": "ls -l; head -c 5 1706*" }),
        ),
        ("mcp__library__import", titled),
        ("mcp__library__list", listed),
    ];
    let api = Api::playing(uses, "Added.");
    let mut talk = Talk::with(Some(&api)).unwrap();
    talk.ask("Yes please", &[]);
    let results = api.results();
    results
        .iter()
        .for_each(|result| println!("> {result:.700}"));
    assert!(results[1].contains("%PDF-"), "in its folder");
    assert!(
        results[3].starts_with("1 document(s)"),
        "in the library"
    );
}

#[test]
#[ignore = "spends money"]
fn a_linked_document_is_explored() {
    let mut talk = Talk::with(None).unwrap();
    let note = talk.linked();
    let text = "What is the value of the constant\nmy note is about?";
    let answer = talk.ask(text, &[note]);
    assert!(
        answer.reply.source.contains(VALUE),
        "read on to the end"
    );
    assert!(
        !led(&answer.reply.blocks).is_empty(),
        "the book is linked"
    );
}

#[test]
#[ignore = "spends money"]
fn code_is_run_for_an_answer() {
    let mut talk = Talk::with(None).unwrap();
    let text = "What is the 1000th prime times the 77th\nFibonacci number, \
                exactly? (F1 = F2 = 1)";
    let answer = talk.ask(text, &[]);
    let digits: String = answer
        .reply
        .source
        .chars()
        .filter(|c| !matches!(c, ',' | '\\' | '{' | '}' | ' ' | '\u{202f}'))
        .collect();
    assert!(
        digits.contains("43775754491306390683"),
        "{digits}"
    );
}

#[test]
#[ignore = "spends money"]
fn the_parts_of_longer_work_are_named() {
    let mut talk = Talk::with(None).unwrap();
    let text = "How winding are rivers on average, according\nto two papers \
                you find? Then check with a small\nsimulation of your own.";
    talk.ask(text, &[]);
    let said = [
        "Thinking",
        "Reading ",
        "Running code",
        "Searching the web",
        "Working on its files",
        "Writing the answer",
    ];
    let named = talk.steps.iter().filter(|step| {
        !said
            .iter()
            .any(|said| step.starts_with(said))
    });
    assert!(named.count() > 0, "{:?}", talk.steps);
}

#[test]
#[ignore = "spends money"]
fn a_session_is_named_for_what_it_is_about() {
    let mut talk = Talk::with(None).expect("the program runs");
    let session = Doc::new(Body::Session(Session { width: Sp(0) }));
    let title = Root::Session.dated("23 Dec 2026");
    kept(&talk.service, (SESSION, &title), &session);
    let answer = talk.ask("Why is the sky blue?", &[]);
    let card = talk.service.tables().card(SESSION);
    let (card, _) = card.unwrap().expect("it is there");
    println!("=== It is called: {}", card.title);
    let words = card.title.split(' ').count();
    assert!((2..=6).contains(&words), "{}", card.title);
    let said = answer.reply.source.to_lowercase();
    assert!(
        !said.contains("title") && !said.contains("named"),
        "{said}"
    );
}

#[test]
#[ignore = "spends money"]
fn an_answer_holds_only_what_the_tablet_can_show() {
    let mut talk = Talk::with(None).unwrap();
    let text = "How does e-paper show a dot?\nDraw it for me, and tell me\n\
                where I can read more.";
    let answer = talk
        .ask(text, &[])
        .reply
        .source
        .clone();
    println!("{answer}");
    let shown = ["http", "www.", "```mermaid", "<svg", "!["]
        .into_iter()
        .filter(|kind| answer.contains(kind));
    assert_eq!(shown.collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
#[ignore = "spends money"]
fn a_paper_is_offered_and_added_once_it_is_wanted() {
    let mut talk = Talk::with(None).unwrap();
    let text = "Which paper introduced the transformer?\nI would like to \
                read it myself.";
    let docs = |talk: &Talk| {
        talk.service
            .tables()
            .docs()
            .unwrap()
            .len()
    };
    let offer = talk.ask(text, &[]);
    assert_eq!(docs(&talk), 0, "not before it is wanted");
    assert!(offer.reply.source.contains('?'), "it asks");
    assert!(
        !offer.reply.source.contains("http"),
        "with no address"
    );
    let added = talk.ask("Yes please", &[]);
    assert_eq!(docs(&talk), 1, "added");
    assert_eq!(led(&added.reply.blocks).len(), 1, "and linked");
    let card = {
        let db = talk.service.tables();
        let (doc, _) = db.docs().unwrap()[0];
        db.card(doc).unwrap().unwrap().0
    };
    println!("{:#?}", card.work);
    assert!(card.work.authors.len() > 6, "all who wrote it");
    assert!(card.work.date.starts_with("2017"), "and when");
    assert_eq!(missing(&card.work), None, "nothing is left out");
}

/// Prints what the bubbles of `answer` say, and returns the words on their
/// controls.
fn worded(answer: &Answer) -> Vec<String> {
    let controls = answer
        .applets
        .iter()
        .flat_map(Applet::controls);
    controls
        .flat_map(|control| {
            let options: Vec<&str> = control
                .states
                .iter()
                .map(|state| &*state.label)
                .collect();
            println!(
                "[{:?}] {} {options:?}",
                control.look, control.label
            );
            let label = Some(&*control.label).filter(|label| !label.is_empty());
            label.into_iter().chain(options)
        })
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "spends money"]
fn controls_are_called_what_they_do_in_a_few_words() {
    let asked = [
        "My library is a mess. Can you sort it so I\nfind my course \
         readings and my own notes fast?",
        "Your answers are hard on my eyes, and the PDF\ntoolbar has too \
         much on it. I only read and mark.",
        "Give me one practice problem on Bayes' rule\nwith a hint, then \
         the solution. And ask me one\nevery weekday at 8.",
    ];
    let held = |text: &str| {
        let mut talk = Talk::with(None).unwrap();
        set_so(&talk.service, &Profile::default());
        [
            ("Lecture 4: Priors", "Statistics"),
            ("Problem set 2", "Statistics"),
            ("The Birth of Tragedy", "Philosophy"),
            ("Attention Is All You Need", ""),
        ]
        .into_iter()
        .for_each(|(title, tag)| {
            let tags = [tag]
                .into_iter()
                .filter(|tag| !tag.is_empty());
            let work = Work {
                tags: tags.map(str::to_owned).collect(),
                ..Work::default()
            };
            let pages = printed(&[title]);
            talk.service
                .file(&pages, (title, work))
                .unwrap();
        });
        let answer = talk.ask(text, &[]);
        let words = worded(&answer);
        assert!(!words.is_empty(), "it offers something");
        words.iter().for_each(|label| {
            assert!(label.chars().count() <= 40, "{label}");
            assert!(label.split(' ').count() <= 8, "{label}");
        });
    };
    thread::scope(|scope| {
        asked.into_iter().for_each(|text| {
            scope.spawn(move || held(text));
        });
    });
}
