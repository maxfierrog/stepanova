//! Reading a book, and following links: in it, wherever the page is seen
//! from, and back; to it from a note; and back to a document that is no more.

use super::*;

/// How long the reader may take to say anything more.
const QUIET: Duration = Duration::from_millis(300);

/// A book of `pages`, open and set, and what the reader says of it.
fn book(pages: &[&str]) -> (Stocked, App, Receiver<Report>) {
    let (dir, mut app) = stored();
    let (reports, heard) = channel();
    app.ports = app
        .ports
        .reporting(reports, DeviceID::new([1; 16]));
    let bytes = pack::book(("A Book", "Ann"), pages, &[]);
    let content = Doc::new(Body::epub(app.ports.put(bytes).unwrap()));
    let doc = DocID::new([7; 16]);
    let meta = Meta {
        root: Root::Epub,
        ..Meta::new("A Book".into(), Stamp(0))
    };
    app.ports
        .fork(doc, meta.clone(), &content)
        .unwrap();
    app.follow(Outcome::Open(doc.into(), Some(Box::new(meta))));
    set(&mut app, &heard);
    (dir, app, heard)
}

/// Waits for the book on view to be set as it is now asked for.
fn set(app: &mut App, heard: &Receiver<Report>) {
    app.frame(Vec::new());
    let within = Duration::from_secs(20);
    let set = iter::from_fn(|| heard.recv_timeout(within).ok())
        .find(|report| matches!(report, Report::News(News::Set(_))));
    act(app, set.expect("the book set"));
}

/// Takes all the reader says, until it is done.
fn settle(app: &mut App, heard: &Receiver<Report>) {
    while let Ok(report) = heard.recv_timeout(QUIET) {
        act(app, report);
    }
}

/// The first link on the screen: the place it leads to, and where it is.
fn lead(app: &App) -> (u32, Point) {
    app.scene
        .ids()
        .into_iter()
        .find_map(|id| match id {
            Id::Canvas(desk::Id::Lead(Goal::Place(to))) => {
                Some((to, app.scene.find(id)?))
            },
            _ => None,
        })
        .expect("a link on the screen")
}

/// Follows that link, and waits for what it leads to.
fn follow(app: &mut App, heard: &Receiver<Report>) -> u32 {
    let (to, at) = lead(app);
    app.tapped = None;
    act(app, Event::Tap(at).into());
    settle(app, heard);
    to
}

/// Spreads two fingers around `at`, which makes the page twice as large.
fn zoom(app: &mut App, at: Point) {
    let around = |by| {
        [
            Point::new(at.x - by, at.y - by),
            Point::new(at.x + by, at.y + by),
        ]
    };
    let (from, to) = (around(100), around(200));
    act(app, Event::Fingers(2).into());
    act(app, Event::Pinch { from, to }.into());
    act(app, Event::Fingers(0).into());
}

/// Whether the line of the open book at place `at` is on the screen.
fn sees(app: &App, at: u32) -> bool {
    let to = app.desk.sheet.spot(at).unwrap();
    let Selector::Passage(span) = to.path.sel else {
        panic!("a passage");
    };
    app.desk
        .sheet
        .sees(&span, app.size)
}

#[test]
fn where_a_link_leads_is_seen_however_close_the_page_is() {
    let on = "<a href='p1.xhtml'>On</a>";
    let one = format!("<p>{} {on} {}</p>", counted(200), counted(20));
    let two = format!("<h1>Two</h1><p>{}</p>", counted(900));
    let three = "<p>See <a href='p1.xhtml#n'>1</a> it.</p>";
    let four = format!("<p>{}</p><p id='n'>NOTE</p>", counted(290));
    let five = format!(
        "<p>See <a href='#n'>1</a> it. {}</p><p id='n'>NOTE</p>",
        counted(280)
    );
    let books: [(&str, Vec<&str>); 3] = [
        ("a heading above", vec![&one, &two]),
        ("a note below", vec![three, &four]),
        ("on the same page", vec![&five]),
    ];
    books
        .into_iter()
        .for_each(|(name, pages)| {
            let (_dir, mut app, heard) = book(&pages);
            let at = lead(&app).1;
            zoom(&mut app, at);
            let to = follow(&mut app, &heard);
            assert!(sees(&app, to), "{name}");
        });
}

#[test]
fn back_from_a_link_the_page_is_as_close_as_it_was() {
    let on = "<a href='p1.xhtml'>On</a>";
    let one = format!("<p>{} {on} {}</p>", counted(200), counted(200));
    let two = format!("<h1>Two</h1><p>{}</p>", counted(900));
    let (_dir, mut app, heard) = book(&[&one, &two]);
    let before = app.desk.seen();
    follow(&mut app, &heard);
    zoom(&mut app, Point::new(800, 1000));
    assert_ne!(app.desk.seen().zoom(), before.zoom());
    tap(&mut app, desk::Id::Return);
    assert_eq!(app.desk.seen(), before);
}

#[test]
fn a_link_in_a_past_version_leads_on_in_that_version() {
    let one = format!(
        "<p><a href='p1.xhtml'>On</a> {}</p>",
        counted(500)
    );
    let two = format!("<h1>Two</h1><p>{}</p>", counted(900));
    let (_dir, mut app, heard) = book(&[&one, &two]);
    mint(&mut app);
    tap(&mut app, panels::Id::Type);
    tap(&mut app, typography::Id::Turn(Dial::Size, 5));
    settle(&mut app, &heard);
    tap(&mut app, typography::Id::Outside);
    tap(&mut app, panels::Id::Version);
    tap(&mut app, versions::Id::Version(0));
    tap(&mut app, versions::Id::Close);
    settle(&mut app, &heard);
    let past = |app: &App| {
        let spot = app.desk.sheet.spot(1);
        spot.and_then(|to| to.version)
            .is_some()
    };
    assert!(past(&app), "it shows");
    let page = app.desk.sheet.paging();
    follow(&mut app, &heard);
    assert_ne!(app.desk.sheet.paging(), page, "it went on");
    assert!(past(&app), "and still shows it");
}

#[test]
fn nothing_leads_back_to_a_document_that_is_no_more() {
    let (_dir, mut app, note) = answered();
    let session = app.desk.doc().unwrap();
    tap(&mut app, desk::Id::Lead(Goal::Doc(note)));
    assert_eq!(app.desk.doc(), Some(note));
    assert!(shows(&app, desk::Id::Return));
    act(&mut app, Report::News(News::Gone(session)));
    assert!(!shows(&app, desk::Id::Return));
}

#[test]
fn a_link_in_a_book_is_followed_and_come_back_from() {
    let page = format!(
        "<p>Rain<a href='#n'><sup>7</sup></a> falls.</p><p>{}</p>\
         <p id='n'>7. It <a href='#n'>does</a>.</p><p>{}</p>",
        counted(3_000),
        counted(900)
    );
    let (_dir, mut app, heard) = book(&[&page]);
    let doc = app.desk.doc();
    assert_eq!(app.desk.sheet.paging().unwrap().0, 1);
    follow(&mut app, &heard);
    let (at, of) = app.desk.sheet.paging().unwrap();
    assert!(at > 5, "at the note: {at} of {of}");
    lead(&app);
    tap(&mut app, panels::Id::Type);
    tap(&mut app, typography::Id::Turn(Dial::Size, 7));
    set(&mut app, &heard);
    tap(&mut app, typography::Id::Outside);
    let (at, more) = app.desk.sheet.paging().unwrap();
    assert!(more > of && at > 5, "{at} of {more}");
    tap(&mut app, desk::Id::Return);
    assert_eq!(app.desk.doc(), doc);
    assert_eq!(
        app.desk.sheet.paging().unwrap().0,
        1,
        "back at the mark"
    );
    lead(&app);
}

#[test]
fn an_epub_is_read_quoted_and_come_back_to_from_a_link() {
    let page = format!("<h1>One</h1><p>{}</p>", counted(3_000));
    let (_dir, mut app, heard) = book(&[&page]);
    let doc = app.desk.doc();
    let pages = app.desk.sheet.paging().unwrap();
    assert!(pages.0 == 1 && pages.1 > 5, "{pages:?}");
    tap(&mut app, panels::Id::Paging(Paging::Next));
    tap(&mut app, panels::Id::Paging(Paging::Next));
    tap(&mut app, panels::Id::Type);
    tap(&mut app, typography::Id::Turn(Dial::Size, 7));
    set(&mut app, &heard);
    let (at, of) = app.desk.sheet.paging().unwrap();
    assert!(
        at > 3 && of > 2 * pages.1,
        "further on: {at} of {of}"
    );
    tap(&mut app, typography::Id::Outside);
    tap(&mut app, panels::Id::Tool(Tool::Lasso));
    let still = [(700, 1000), (701, 1000)];
    act(
        &mut app,
        Report::Pen(Pen::Stroke(1, drawn(Width::Thin, &still))),
    );
    tap(&mut app, Act::Link);
    act(&mut app, swiped(Side::Right));
    act(&mut app, Event::Tap(BLANK).into());
    paste(&mut app, 900);
    let back = back(&app);
    tap(&mut app, back);
    set(&mut app, &heard);
    assert_eq!(app.desk.doc(), doc);
    assert_eq!(app.desk.sheet.paging().unwrap().1, of);
    forward(&app);
    tap(&mut app, panels::Id::Type);
    tap(&mut app, typography::Id::Turn(Dial::Size, 0));
    set(&mut app, &heard);
    let (_, fewer) = app.desk.sheet.paging().unwrap();
    assert!(
        fewer < pages.1,
        "though the link's version is older"
    );
}

#[test]
fn an_epub_that_is_gone_is_read_as_its_link_kept_it() {
    let page = format!("<h1>One</h1><p>{}</p>", counted(3_000));
    let (_dir, mut app, heard) = book(&[&page]);
    let pages = app.desk.sheet.paging();
    mint(&mut app);
    let mint = app.desk.mints()[0].clone();
    app.follow(Outcome::Back(Box::new(Origin {
        version: Stamped {
            number: mint.number,
            head: mint.head,
        },
        path: Path {
            sel: Selector::Whole,
            chain: Vec::new(),
            doc: DocID::new([9; 16]),
        },
        cite: "A Book".into(),
        when: Stamp(0),
    })));
    set(&mut app, &heard);
    assert_eq!(app.desk.sheet.paging(), pages);
    app.scene = app.view();
    tap(&mut app, panels::Id::Type);
    app.scene = app.view();
    assert!(!shows(&app, typography::Id::Turn(Dial::Size, 7)));
}
