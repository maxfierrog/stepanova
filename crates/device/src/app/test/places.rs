use stepanova_core::meta::Card;
use stepanova_core::meta::Synced;
use stepanova_ui::bubble::fold::Peek;

use super::*;
use crate::library::map;

/// "Physics", 1, with "Papers", 3, in it, and "Cooking", 5, and a note begun
/// in each of the last two.
fn housed() -> (Stocked, App, DocID, DocID) {
    let (dir, mut app) = stored();
    let mut spaces = Spaces::default();
    spaces.seat(1, "Physics", HOME);
    spaces.seat(3, "Papers", 1);
    spaces.seat(5, "Cooking", HOME);
    app.change(&[Value::Config(Piece::Spaces(spaces))]);
    app.go(View::Library);
    app.frame(Vec::new());
    visit(&mut app, &[1, 3]);
    let paper = begun(&mut app, 1);
    act(&mut app, swiped(Side::Left));
    act(&mut app, swiped(Side::Left));
    visit(&mut app, &[5]);
    let soup = begun(&mut app, 2);
    act(&mut app, swiped(Side::Left));
    assert_eq!(
        (app.view, app.shelf.here()),
        (View::Library, HOME)
    );
    assert_eq!([place(&app, paper), place(&app, soup)], [3, 5]);
    (dir, app, paper, soup)
}

/// Goes into each of `spaces`, one after another.
fn visit(app: &mut App, spaces: &[u16]) {
    spaces.iter().for_each(|id| {
        tap(app, grid::Id::Space(*id));
    });
}

/// Begins a note where the library is, writes in it and goes back.
fn begun(app: &mut App, seq: u32) -> DocID {
    act(app, swiped(Side::Right));
    tap(app, picker::Id::Blank(Band::Note));
    act(app, Report::Pen(Pen::Stroke(seq, line(500))));
    let doc = app.desk.doc().unwrap();
    act(app, swiped(Side::Left));
    assert_eq!(app.view, View::Library);
    doc
}

fn place(app: &App, doc: DocID) -> u16 {
    app.settings
        .profile
        .spaces
        .at(&doc)
}

#[test]
fn a_document_new_here_goes_where_it_was_imported_to_and_only_once() {
    let (_dir, mut app, ..) = housed();
    let doc = DocID::new([9; 16]);
    let new = Meta::new("Rivers".into(), Stamp(1));
    let card = Card {
        place: "physics/Water".into(),
        ..new.card()
    };
    let meta = Meta {
        synced: Some(Synced {
            head: None,
            mints: 0,
            card,
        }),
        ..new
    };
    let news = theirs(&app, doc, meta.clone());
    act(&mut app, news);
    let at = place(&app, doc);
    let spaces = &app.settings.profile.spaces;
    assert_eq!(spaces.trail(at), "Physics / Water");
    visit(&mut app, &[1]);
    let shown = find(&app, grid::Id::Space(at));
    assert!(shown.is_some(), "it is made");
    app.shelf.lodge(doc, 5);
    app.shelve();
    let news = theirs(&app, doc, meta.clone());
    act(&mut app, news);
    assert_eq!(place(&app, doc), 5, "where it was moved since");
}

#[test]
fn looking_into_a_space_of_a_bubble_changes_only_what_it_shows() {
    let mut was = Spaces::default();
    was.seat(1, "Physics", HOME);
    was.seat(5, "Cooking", HOME);
    let mut is = was.clone();
    let pages = vec![Page::default(); 2];
    [1, 5]
        .into_iter()
        .for_each(|id| is.divide(id, pages.clone()));
    let states =
        [&was, &is].map(|way| vec![Value::Config(Piece::Spaces(way.clone()))]);
    let (_dir, mut app, _, bubble) = bubbled(|_| {
        let shown = Part::Shows(applet::View {
            which: vec![0],
            ..applet::View::default()
        });
        vec![
            control(applet::Look::Switch, states.into()),
            shown,
        ]
    });
    app.reset(vec![Piece::Spaces(was.clone())]);
    app.step([]);
    let [physics, cooking] =
        [1, 5].map(|space| desk::Id::Peek(bubble, Peek::Space(space)));
    assert_eq!(
        [physics, cooking].map(|id| shows(&app, id)),
        [true, false]
    );
    let held = |app: &App| {
        let doc = app.desk.content().unwrap();
        digest(doc, GlyphID::ROOT)
    };
    let before = held(&app);
    tap(&mut app, physics);
    app.step([]);
    assert_eq!(
        [physics, cooking].map(|id| shows(&app, id)),
        [false, true]
    );
    assert_eq!(held(&app), before);
    assert_eq!(app.settings.profile.spaces, was);
    choose(&mut app, bubble, 1);
    assert_eq!(app.settings.profile.spaces, is);
    assert!(shows(&app, cooking), "still looked into");
}

#[test]
fn a_bubble_files_nothing_where_its_space_was_removed() {
    let start = |doc: DocID| {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Inbox", HOME);
        spaces.seat(3, "Physics", HOME);
        spaces.file(doc, 1);
        spaces
    };
    let (_dir, mut app, doc, bubble) = bubbled(|doc| {
        let was = start(doc);
        let mut then = was.clone();
        then.file(doc, 3);
        let says = [was, then]
            .map(|spaces| vec![Value::Config(Piece::Spaces(spaces))]);
        vec![control(applet::Look::Button, says.into())]
    });
    app.change(&[Value::Config(Piece::Spaces(start(doc)))]);
    app.step([]);
    let offered = |app: &App| shows(app, desk::Id::State(bubble, (0, 1)));
    assert!(offered(&app));
    let mut spaces = start(doc);
    spaces.remove(3);
    app.change(&[Value::Config(Piece::Spaces(spaces))]);
    app.step([]);
    assert!(!offered(&app), "it would land at home");
    app.change(&[Value::Config(Piece::Spaces(start(doc)))]);
    app.step([]);
    assert!(offered(&app), "Physics is back");
}

#[test]
fn what_is_in_a_space_a_bubble_takes_away_is_in_the_one_around() {
    let was = |doc: DocID| {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        spaces.seat(3, "Papers", 1);
        spaces.seat(4, "Old", 3);
        spaces.file(doc, 3);
        spaces
    };
    let (_dir, mut app, doc, bubble) = bubbled(|doc| {
        let mut then = was(doc);
        then.remove(3);
        let says = [was(doc), then]
            .map(|spaces| vec![Value::Config(Piece::Spaces(spaces))]);
        vec![control(applet::Look::Button, says.into())]
    });
    app.change(&[Value::Config(Piece::Spaces(was(doc)))]);
    app.step([]);
    choose(&mut app, bubble, 1);
    let trail = |app: &App| {
        app.settings
            .profile
            .spaces
            .trail(4)
    };
    assert_eq!(place(&app, doc), 1);
    assert_eq!(trail(&app), "Physics / Old");
    choose(&mut app, bubble, 0);
    assert_eq!(place(&app, doc), 3, "put back");
    assert_eq!(trail(&app), "Physics / Papers / Old");
}

#[test]
fn two_bubbles_that_make_the_same_space_file_into_one() {
    let into = |id: u16| {
        move |doc: DocID| {
            let was = Spaces::default();
            let mut then = was.clone();
            then.seat(id, "Journal", HOME);
            then.file(doc, id);
            let says = [was, then]
                .map(|spaces| vec![Value::Config(Piece::Spaces(spaces))]);
            vec![control(applet::Look::Button, says.into())]
        }
    };
    let (_dir, mut app, doc, bubble) = bubbled(into(4));
    let mut made = Spaces::default();
    made.seat(2, "Journal", HOME);
    app.change(&[Value::Config(Piece::Spaces(made.clone()))]);
    app.step([]);
    choose(&mut app, bubble, 1);
    let spaces = |app: &App| app.settings.profile.spaces.clone();
    assert_eq!(spaces(&app).within(HOME).len(), 1);
    assert_eq!(place(&app, doc), 2);
    choose(&mut app, bubble, 0);
    assert_eq!(spaces(&app), made, "it was there before");
}

#[test]
fn a_blank_left_unwritten_in_a_space_moves_no_other_document_there() {
    let (_dir, mut app, _, soup) = housed();
    visit(&mut app, &[1]);
    act(&mut app, swiped(Side::Right));
    tap(&mut app, picker::Id::Blank(Band::Note));
    act(&mut app, swiped(Side::Left));
    act(&mut app, swiped(Side::Left));
    visit(&mut app, &[5]);
    tap(&mut app, grid::Id::Doc(soup));
    assert_eq!(app.desk.doc(), Some(soup));
    act(&mut app, swiped(Side::Left));
    assert_eq!(place(&app, soup), 5, "only read");
}

#[test]
fn a_fork_is_beside_what_it_was_made_of() {
    let (_dir, mut app, paper, _) = housed();
    visit(&mut app, &[1, 3]);
    tap(&mut app, grid::Id::Doc(paper));
    tap(&mut app, panels::Id::Version);
    tap(&mut app, versions::Id::Bump(Bump::Minor));
    tap(&mut app, versions::Id::Fork);
    let fork = app.desk.doc().unwrap();
    assert_ne!(fork, paper);
    act(&mut app, swiped(Side::Left));
    assert!(shows(&app, grid::Id::Doc(paper)));
    assert!(shows(&app, grid::Id::Doc(fork)));
    assert_eq!(place(&app, fork), 3);
}

#[test]
fn what_is_selected_moves_and_nothing_that_changed_since() {
    let (_dir, mut app, _, soup) = housed();
    visit(&mut app, &[5]);
    let at = find(&app, grid::Id::Doc(soup)).unwrap();
    act(&mut app, Event::Press(at).into());
    let new = begun(&mut app, 3);
    let mut spaces = app.settings.profile.spaces.clone();
    spaces.seat(8, "Travel", HOME);
    app.change(&[Value::Config(Piece::Spaces(spaces))]);
    tap(&mut app, select::Id::Move);
    tap(&mut app, shelf::Id::Map(map::Id::Space(1)));
    assert_eq!([place(&app, soup), place(&app, new)], [1, 5]);
    let spaces = &app.settings.profile.spaces;
    assert!(spaces.get(8).is_some(), "made meanwhile");
}

#[test]
fn the_map_is_pulled_down_over_a_document_and_leads_to_a_space() {
    let (_dir, mut app, paper, _) = housed();
    visit(&mut app, &[1, 3]);
    tap(&mut app, grid::Id::Doc(paper));
    let to = |id| shelf::Id::Map(map::Id::Space(id));
    act(&mut app, swiped(Side::Top));
    assert!(shows(&app, to(5)) && app.view == View::Note);
    act(&mut app, swiped(Side::Top));
    assert!(!shows(&app, to(5)), "a second pull puts it away");
    act(&mut app, swiped(Side::Top));
    tap(&mut app, to(5));
    assert_eq!((app.view, app.shelf.here()), (View::Library, 5));
    act(&mut app, swiped(Side::Left));
    assert_eq!(app.shelf.here(), HOME, "around it");
}

#[test]
fn quick_settings_take_the_place_of_the_map() {
    let (_dir, mut app, ..) = housed();
    act(&mut app, swiped(Side::Top));
    assert!(app.shelf.charted());
    app.touch(Id::Status);
    assert!(app.quick && !app.shelf.charted());
}

#[test]
fn the_map_moves_nothing_left_selected_out_of_sight() {
    let (_dir, mut app, _, soup) = housed();
    visit(&mut app, &[5]);
    let at = find(&app, grid::Id::Doc(soup)).unwrap();
    act(&mut app, Event::Press(at).into());
    tap(&mut app, select::Id::About);
    act(&mut app, swiped(Side::Right));
    act(&mut app, swiped(Side::Top));
    tap(&mut app, shelf::Id::Map(map::Id::Space(1)));
    assert_eq!((app.view, app.shelf.here()), (View::Library, 1));
    assert!(
        shows(&app, grid::Id::Space(3)),
        "and no card over it"
    );
    assert_eq!(place(&app, soup), 5, "not on view, so not moved");
}

#[test]
fn an_empty_space_is_made_from_the_new_screen() {
    let (_dir, mut app, ..) = housed();
    visit(&mut app, &[1]);
    act(&mut app, swiped(Side::Right));
    tap(&mut app, picker::Id::Space);
    let spaces = |app: &App| app.settings.profile.spaces.clone();
    assert_eq!((app.view, app.shelf.here()), (View::Library, 1));
    let made = spaces(&app)
        .within(1)
        .iter()
        .find(|space| space.name == "New space")
        .map(|space| space.id)
        .unwrap();
    assert!(shows(&app, grid::Id::Space(made)));
    tap(&mut app, select::Id::Undo);
    assert!(spaces(&app).get(made).is_none());
}
