//! What is kept of a document as it is put down: with the tablet, whose
//! battery may run out meanwhile, or for another.

use super::*;

use stepanova_pdf::pack::letter;

#[test]
fn a_book_put_down_under_its_cover_opens_where_it_was() {
    let (mut dir, mut app) = stored();
    let doc = DocID::new([20; 16]);
    let media = app.ports.put(letter(20)).unwrap();
    let meta = Meta {
        root: Root::Pdf,
        ..Meta::new("Rivers".into(), Stamp(0))
    };
    let content = Doc::new(Body::pdf(media));
    app.ports
        .fork(doc, meta.clone(), &content)
        .unwrap();
    app.shelf.file(doc, meta, None);
    app.open(doc.into());
    app.frame(Vec::new());
    (0..5).for_each(|_| {
        tap(&mut app, panels::Id::Paging(Paging::Next));
    });
    let reached = app.desk.sheet.last();
    assert_eq!(reached.page, Some(5));
    act(&mut app, Event::Cover(true).into());
    drop(app);
    let kept = dir.kept().catalog();
    assert_eq!(kept[0].1.last, Some(reached));
}

#[test]
fn a_note_left_as_it_was_is_not_drawn_small_again() {
    let (_dir, mut app) = written();
    let doc = app.desk.doc().unwrap();
    act(&mut app, swiped(Side::Left));
    assert!(app.shelf.drew(doc));
    let mut left = |thumbs: Open, does: &dyn Fn(&mut App)| {
        app.open(doc.into());
        does(&mut app);
        let left = app
            .desk
            .leave(&app.ports, app.size, (Some(thumbs), true));
        left.unwrap().2.is_some()
    };
    let write = |app: &mut App| {
        act(app, Report::Pen(Pen::Stroke(2, line(900))));
    };
    let scroll = |app: &mut App| {
        let [from, to] = [1500, 300].map(|y| Point::new(800, y));
        act(app, Event::Drag { from, to }.into());
    };
    assert!(!left(Open::First, &|_| {}), "as it was");
    assert!(!left(Open::First, &scroll), "its first screen is");
    assert!(left(Open::Last, &scroll), "its last is not");
    assert!(left(Open::First, &write));
}
