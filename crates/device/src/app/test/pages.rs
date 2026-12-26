//! Pages of the library that bubbles add: each once, as many as there may
//! be, and let be once they were changed since.

use super::*;

use stepanova_core::shelves::PAGES;
use stepanova_core::shelves::Split;

/// A section of the documents tagged `name`.
fn tagged(name: &str) -> Shelves {
    Shelves::Section(Section {
        filter: Filter::Tag(name.into()),
        title: name.into(),
        ..Section::default()
    })
}

/// A control that adds `page` to a library of one.
fn adding(page: Page) -> Part {
    let one = vec![Page::default()];
    let states = [one.clone(), [one, vec![page]].concat()]
        .map(|pages| vec![Value::Config(Piece::Pages(pages))]);
    control(applet::Look::Switch, states.into())
}

/// How many pages the library of `app` has.
fn count(app: &App) -> usize {
    app.settings.profile.pages.len()
}

#[test]
fn two_controls_tapped_at_once_each_add_their_page() {
    let (_dir, mut app, _, bubble) = bubbled(|_| {
        ["Rivers", "Lakes"]
            .map(|name| adding(Page::upright(tagged(name))))
            .into()
    });
    let taps = [(0, 1), (1, 1)].map(|to| {
        let at = find(&app, desk::Id::State(bubble, to)).unwrap();
        Report::from(Event::Tap(at))
    });
    app.step(taps);
    assert_eq!(count(&app), 3);
}

#[test]
fn a_page_there_is_no_room_for_is_not_offered() {
    let (_dir, mut app, _, bubble) =
        bubbled(|_| vec![adding(Page::upright(tagged("Rivers")))]);
    let state = desk::Id::State(bubble, (0, 1));
    [(PAGES - 1, true), (PAGES, false)]
        .into_iter()
        .for_each(|(many, offered)| {
            let others =
                (1..many).map(|n| Page::upright(tagged(&format!("Tag {n}"))));
            let pages = iter::once(Page::default())
                .chain(others)
                .collect();
            app.reset(vec![Piece::Pages(pages)]);
            app.step([]);
            assert_eq!(shows(&app, state), offered, "beside {many}");
        });
}

#[test]
fn a_page_resized_since_is_let_be_and_not_added_again() {
    let halves = |share| {
        Page::upright(Shelves::Split(Box::new(Split {
            second: tagged("Lakes"),
            first: tagged("Rivers"),
            below: true,
            share,
        })))
    };
    let (_dir, mut app, _, bubble) = bubbled(|_| vec![adding(halves(500))]);
    choose(&mut app, bubble, 1);
    assert_eq!(count(&app), 2);
    let resized = vec![Page::default(), halves(700)];
    app.reset(vec![Piece::Pages(resized.clone())]);
    app.step([]);
    app.tapped = None;
    let states = [0, 1].map(|to| desk::Id::State(bubble, (0, to)));
    assert!(
        !states
            .into_iter()
            .any(|id| shows(&app, id))
    );
    assert_eq!(app.settings.profile.pages, resized);
    app.reset(vec![Piece::Pages(vec![
        Page::default(),
        halves(500),
    ])]);
    app.step([]);
    choose(&mut app, bubble, 0);
    assert_eq!(app.settings.profile.pages, [], "one, undivided");
}
