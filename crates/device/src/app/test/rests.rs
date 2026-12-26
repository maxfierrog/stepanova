//! What is there when a tablet that was put down is started again, its
//! battery having run out meanwhile.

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
