//! What a tap made twice does, by a finger that could not mean the second:
//! no more than the first.

use super::*;

use crate::store::passcode::Passcode;

/// Taps `at` with a finger, as soon after the last tap as a hand does, however
/// long the machine that tests took over that one.
fn quick(app: &mut App, at: Point) {
    let last = app.tapped.iter_mut();
    last.for_each(|(_, since, _)| *since = clock::instant());
    clock::pass(Duration::from_millis(150));
    act(app, Event::Tap(at).into());
}

/// Taps the widget `id` twice, by one movement.
fn twice(app: &mut App, id: impl Into<Id>) {
    let at = tap(app, id);
    quick(app, at);
}

/// The library of `app`, with its one document chosen.
fn chosen(app: &mut App) {
    act(app, swiped(Side::Left));
    held(app, THUMB);
}

/// `count` jobs, on the Agent page of Settings, which shows.
fn jobs(app: &mut App, count: u16) {
    let session = app.desk.doc().unwrap();
    (1..=count).for_each(|id| {
        let job = Routine {
            on: Some(DeviceID::new([4; 16])),
            title: format!("News {id}"),
            params: Params::default(),
            words: "News?".into(),
            hours: Hours::At(vec![420]),
            zone: String::new(),
            days: Days::Week(DAILY),
            session,
            id,
        };
        app.settings
            .profile
            .put(Piece::Routine(id, Some(job)));
    });
    app.go(View::Settings);
    app.frame(Vec::new());
    tap(app, sidebar::Id::Group(Group::Agent));
}

#[test]
fn what_is_deleted_can_be_undone_though_done_was_tapped_twice() {
    let (_dir, mut app) = written();
    chosen(&mut app);
    tap(
        &mut app,
        select::Id::Toggle(select::Action::Delete),
    );
    twice(&mut app, select::Id::Done);
    assert!(shows(&app, select::Id::Undo));
}

#[test]
fn undo_tapped_twice_marks_nothing_for_deletion() {
    let (_dir, mut app) = written();
    chosen(&mut app);
    tap(&mut app, select::Id::Toggle(select::Action::Hide));
    tap(&mut app, select::Id::Toggle(select::Action::Lock));
    tap(&mut app, select::Id::Done);
    twice(&mut app, select::Id::Undo);
    tap(&mut app, select::Id::Done);
    assert_eq!(app.shelf.docs().len(), 1);
}

#[test]
fn a_job_is_deleted_by_a_second_tap_and_not_by_one_made_twice() {
    let (_dir, mut app) = written();
    app.session();
    act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
    jobs(&mut app, 1);
    let left = |app: &App| app.settings.profile.routines.len();
    twice(&mut app, panes::Id::Bin(1));
    assert_eq!(left(&app), 1, "it asks first");
    tap(&mut app, panes::Id::Bin(1));
    assert_eq!(left(&app), 0);
}

#[test]
fn a_thumbnail_tapped_twice_only_opens() {
    let (_dir, mut app, _, bubble) = bubbled(|_| {
        let states =
            Size::ALL.map(|size| vec![Value::Config(Piece::Answers(size))]);
        vec![control(applet::Look::Choice, states.into())]
    });
    let at = find(&app, desk::Id::State(bubble, (0, 0))).unwrap();
    act(&mut app, swiped(Side::Left));
    let size = app
        .settings
        .profile
        .settings
        .answers;
    app.tapped = None;
    act(&mut app, Event::Tap(at).into());
    assert_eq!(app.view, View::Note, "it opens");
    quick(&mut app, at);
    assert_eq!(
        app.settings
            .profile
            .settings
            .answers,
        size
    );
}

#[test]
fn the_last_digit_tapped_twice_opens_nothing_under_the_pad() {
    let (_dir, mut app) = stored();
    (0..12).for_each(|n| {
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(
            &mut app,
            Report::Pen(Pen::Stroke(n + 1, stroke())),
        );
        act(&mut app, swiped(Side::Left));
    });
    app.guard.code = Some(Passcode::new("0004"));
    act(&mut app, Event::Power.into());
    act(&mut app, Event::Wake.into());
    let digits = [0, 0, 0, 4].map(lock::Id::Digit);
    let last = digits
        .into_iter()
        .map(|digit| tap(&mut app, digit))
        .last();
    assert!(app.lock.is_none(), "let in");
    quick(&mut app, last.unwrap());
    assert_eq!(app.view, View::Library);
}

#[test]
fn pages_and_letters_tapped_fast_all_count() {
    let (_dir, mut app) = written();
    app.session();
    act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
    jobs(&mut app, 40);
    let next = tap(&mut app, panes::Id::Jobs(1));
    quick(&mut app, next);
    assert_eq!(app.settings.spot.page, 2, "each turns a page");
    let mut app = shelved(3);
    let (from, to) = (Point::new(400, 1000), Point::new(1200, 1080));
    act(&mut app, Event::Drag { from, to }.into());
    let key = |key| Id::from(search::Id::Key(key));
    tap(&mut app, key(Key::Shift));
    let at = tap(&mut app, key(Key::Char('a')));
    assert!(!app.twice(at), "a capital, and then a small one");
}

#[test]
fn a_switch_tapped_twice_is_switched_once() {
    let (_dir, mut app) = written();
    app.set(|s| s.lamp.boost = false);
    tap(&mut app, Id::Status);
    twice(&mut app, quick::Id::Boost);
    assert!(app.chosen().lamp.boost, "it is lit");
    app.quick = false;
    chosen(&mut app);
    twice(
        &mut app,
        select::Id::Toggle(select::Action::Delete),
    );
    tap(&mut app, select::Id::Done);
    assert!(app.shelf.docs().is_empty(), "it is deleted");
}

#[test]
fn an_item_of_a_panel_tapped_twice_stays_on_it() {
    let (_dir, mut app) = written();
    app.edit();
    app.frame(Vec::new());
    let count = |app: &App| -> usize {
        app.settings
            .panels(app.worn, app.desk.root())
            .iter()
            .map(|panel| panel.items.len())
            .sum()
    };
    let before = count(&app);
    twice(&mut app, editor::Id::Item(Item::Tool(Tool::Pen)));
    assert_eq!(count(&app), before);
}

#[test]
fn older_versions_are_gone_on_to_as_fast_as_they_are_tapped() {
    let (_dir, mut app) = written();
    app.go(View::Settings);
    app.frame(Vec::new());
    tap(&mut app, sidebar::Id::Group(Group::History));
    let mut past = app.ports.past();
    past[0].head.parent = None;
    app.settings
        .history
        .renew(vec![past.remove(0); 60]);
    app.frame(Vec::new());
    let next = (1..60)
        .map(history::Id::From)
        .find(|id| shows(&app, *id));
    let Some(history::Id::From(fits)) = next else {
        panic!("more than one page");
    };
    twice(&mut app, history::Id::From(fits));
    assert!(shows(&app, history::Id::From(3 * fits)));
    let last = history::Id::From(59 / fits * fits);
    (3..)
        .map(|n| history::Id::From(n * fits))
        .take_while(|id| *id != last)
        .for_each(|id| {
            tap(&mut app, id);
        });
    twice(&mut app, last);
    assert!(!shows(&app, last), "the last page, and not back");
}
