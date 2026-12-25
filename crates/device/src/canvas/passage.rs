//! # Passage Module
//!
//! What the desk does with an EPUB that it does with no other document. It
//! has it set as its root says, for the screen it is on, and takes it in
//! when it is. As its pages come and go with its setting, nothing is written
//! on them: ink is refused, a highlight belongs to the book itself, and what
//! is chosen is a passage of its text, all kept by the characters they are
//! of, wherever those are set.

use std::iter;
use std::sync::Arc;

use stepanova_core::edit::Edit;
use stepanova_core::epub::Epub;
use stepanova_core::epub::Setting;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::GlyphID;
use stepanova_core::meta::Root;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::path::Span;
use stepanova_ui::book::edition::Edition;
use stepanova_ui::geom::Area;
use stepanova_ui::paint::Class;
use stepanova_ui::widget;

use crate::canvas::layout::Layout;
use crate::canvas::note::Note;
use crate::canvas::selection::Kind;
use crate::canvas::selection::Selection;
use crate::canvas::selection::Whole;
use crate::canvas::sheet::Region;
use crate::canvas::sheet::Sheet;
use crate::overlay::typography;
use crate::ports::Ports;

/* CONSTANTS */

/// How far around a passage its outline goes, in panel pixels.
const AROUND: i64 = 6;
/// How many characters of a heading a link shows.
const HEADING: usize = 40;

/* IMPLEMENTATIONS */

impl Sheet {
    /// Whether what is on view is an EPUB.
    pub(super) fn flows(&self) -> bool {
        self.beneath()
            .book()
            .is_some_and(|reading| reading.root() == Root::Epub)
    }

    /// How the EPUB on view is set, if one is: as its working copy says,
    /// whichever version is on view, as its text is the same in all of them;
    /// as that version says if it has none.
    pub(super) fn setting(&self) -> Option<Setting> {
        let note = match self.viewing.gone() {
            true => self.shown(),
            false => &self.note,
        };
        match note.doc().body(GlyphID::ROOT) {
            Some(Body::Epub(epub)) => Some(epub.setting),
            _ => None,
        }
    }

    /// Whether the EPUB on view may be set otherwise: unless it is locked, or
    /// has no working copy.
    pub(super) fn dials(&self) -> bool {
        !self.entry.meta.locked && !self.viewing.gone()
    }

    /// Has the EPUB on view, if one is, set as its root says for the screen
    /// `frame` is, unless it is or will be.
    pub(super) fn order(&mut self, frame: Area, ports: &Ports) {
        let setting = self.setting();
        if let (Some(setting), Some(reading)) = (setting, self.paper.book_mut())
        {
            reading.order(&setting, frame.size(), ports);
        }
    }

    /// Takes `edition`, the EPUB on view as it is now set, unless it is
    /// wanted otherwise by now, and shows the page the person is at. Returns
    /// the area to repaint, all of a `size` screen: as interface while a card
    /// is over the book, so that the card does not flash.
    pub(crate) fn bind(
        &mut self,
        edition: Arc<Edition>,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let now = self.note.view();
        let view = self
            .paper
            .book_mut()?
            .bind(edition, &now)?;
        let layout = self.paper.layout()?;
        if let Some(past) = self.viewing.past_mut() {
            past.note
                .arrange(Arc::clone(&layout));
        }
        self.note.arrange(layout);
        self.chosen = None;
        self.look(view);
        let class = match self.card {
            Some(_) => Class::Ui,
            None => Class::Page,
        };
        Some((Area::sized(0, 0, size.0, size.1), class))
    }

    /// Applies a tap on the typography card: turns a dial of the book's
    /// setting, as one step of the history, if the book may change.
    pub(super) fn dial(&mut self, id: typography::Id) {
        match id {
            typography::Id::Outside => self.card = None,
            typography::Id::Card => {},
            typography::Id::Turn(dial, step) => {
                let setting = self
                    .setting()
                    .filter(|_| self.dials());
                if let Some(setting) = setting {
                    self.note
                        .set(dial.turned(&setting, step));
                }
            },
        }
    }

    /// Goes to `path`, if it leads to a passage of the EPUB on view, or a
    /// highlight in it: to the page it starts on, once the book is set.
    /// Returns whether it does.
    pub(super) fn seek(&mut self, path: &Path, size: (i32, i32)) -> bool {
        let span = match (
            &path.sel,
            self.shown()
                .doc()
                .body(path.leaf()),
        ) {
            (Selector::Passage(span), _) => Some(span.clone()),
            (Selector::Shape(_), _) => None,
            (_, Some(Body::Highlight(mark))) => Some(mark.span.clone()),
            _ => None,
        };
        let view = self.note.view();
        let (true, Some(span)) = (self.flows(), span) else {
            return false;
        };
        let sought = self
            .paper
            .book_mut()
            .and_then(|reading| reading.seek(&span, &view));
        if let Some(view) = sought {
            self.go(view, size);
            if !self.sees(&span, size) {
                self.center(&span, size);
            }
        }
        true
    }

    /// Whether the first line of `span` is on a `size` screen.
    pub(crate) fn sees(&self, span: &Span, size: (i32, i32)) -> bool {
        let Some(line) = self
            .shown()
            .lines(span)
            .first()
            .copied()
        else {
            return true;
        };
        let (view, (w, h)) = (self.note.view(), size);
        let (min, max) = (view.px(line.min), view.px(line.max));
        min.y >= 0 && max.y <= h && max.x > 0 && min.x < w
    }

    /// Moves the view so that the first line of `span` is a third down.
    pub(super) fn center(&mut self, span: &Span, size: (i32, i32)) {
        let line = self.shown().lines(span)[0];
        let view = self
            .note
            .view()
            .top(line.min.y, size.1 / 3);
        let from = view.px(line.min).x;
        let view = match (0..size.0).contains(&from) {
            true => view,
            false => view.left(line.min.x, size.0 / 8),
        };
        self.go(view, size);
    }
}

/* Utilities for Sheet: passages */

impl Sheet {
    /// The passage of the EPUB on view that `shape`, in document space, is
    /// drawn around: from the first word in it to the last.
    pub(super) fn within(&self, shape: &Shape) -> Option<Selection> {
        let (page, corner) = self.shown().owner(shape);
        let edition = self.beneath().book()?.edition()?;
        let page = page.number()? as usize;
        let chars = edition.within(page, &shape.moved(-corner))?;
        self.passage((page, edition.span(chars)), None)
    }

    /// The paragraph of the EPUB on view that `at`, in document space, is
    /// on, picked by a tap there, if one is.
    pub(super) fn paragraph(&self, at: geom::Point) -> Option<Selection> {
        let (page, corner) = self.shown().layout()?.under(at)?;
        let edition = self.beneath().book()?.edition()?;
        let page = page.number()? as usize;
        let chars = edition.para(page, at - corner)?;
        let whole = Whole {
            kind: Kind::Passage,
            id: GlyphID::ROOT,
            at,
        };
        self.passage((page, edition.span(chars)), Some(whole))
    }

    /// `span` chosen on page `page`, as `whole` if it was tapped, outlined
    /// where it is on that page.
    fn passage(
        &self,
        (page, span): (usize, Span),
        whole: Option<Whole>,
    ) -> Option<Selection> {
        let page = GlyphID::page(page as u32);
        let lines = self
            .shown()
            .layout()?
            .on(&span, page);
        Some(Selection {
            shape: around(&lines)?,
            passage: Some(span),
            owner: GlyphID::ROOT,
            glyphs: Vec::new(),
            whole,
        })
    }

    /// Where `span` is, as follows the title of the EPUB on view: the
    /// heading it comes under, if any.
    pub(super) fn placed(&self, span: &Span) -> String {
        let title = &self.entry.meta.title;
        let heading = self
            .beneath()
            .book()
            .and_then(|reading| reading.edition())
            .and_then(|edition| edition.chapter(edition.find(span).start))
            .map(str::trim)
            .filter(|heading| !heading.is_empty() && heading != title);
        heading
            .map(|heading| format!(", {}", widget::cut(heading, HEADING)))
            .unwrap_or_default()
    }

    /// What `region`'s tab goes to the right edge of, in line with it: the
    /// page of a highlight, and the EPUB of a passage; nothing for a region
    /// whose tab goes at its corner.
    pub(super) fn margin(&self, region: &Region) -> Option<Rect> {
        let doc = self.shown().doc();
        let leaf = region.key.leaf;
        let of = match (region.sel(), doc.body(leaf)) {
            (Some(Selector::Passage(_)), _) => leaf,
            (_, Some(Body::Highlight(_))) => doc.up(leaf)?,
            _ => return None,
        };
        self.extent(of)
    }
}

/* Utilities for Note */

impl Note {
    /// Sets the EPUB it is as `setting` says, as one step of the history.
    fn set(&mut self, setting: Setting) {
        if let Some(Body::Epub(epub)) = self.doc().body(GlyphID::ROOT) {
            let epub = Epub { setting, ..*epub };
            let edit = Edit::Set {
                body: Body::Epub(epub),
                id: GlyphID::ROOT,
            };
            self.record(|_| Some(edit));
        }
    }

    /// Whether glyph `id` is a highlight of an EPUB, which is wherever the
    /// characters it is of are set.
    pub(super) fn flows(&self, id: GlyphID) -> bool {
        let root = self.doc().body(GlyphID::ROOT);
        matches!(root, Some(Body::Epub(_)))
            && self.doc().up(id) == Some(GlyphID::ROOT)
    }

    /// Where the lines of `span` are, in document space.
    pub(super) fn lines(&self, span: &Span) -> Vec<Rect> {
        self.layout()
            .map_or(Vec::new(), |layout| layout.lines(span))
    }
}

/* Utilities for Layout */

impl Layout {
    /// The lines of `span` that are on the page it starts on.
    pub(super) fn first(&self, span: &Span) -> Vec<Rect> {
        let lines = self.lines(span);
        let page = lines
            .first()
            .and_then(|line| self.under(line.min));
        page.map_or(Vec::new(), |(page, _)| self.on(span, page))
    }

    /// The lines of `span` that are on `page`.
    fn on(&self, span: &Span, page: GlyphID) -> Vec<Rect> {
        let mut lines = self.lines(span);
        lines.retain(|line| {
            self.under(line.min)
                .is_some_and(|(under, _)| under == page)
        });
        lines
    }
}

/// The outline around `lines` of text: down their right ends and back up
/// their left ones, or, where they are in two columns, around them all.
fn around(lines: &[Rect]) -> Option<Shape> {
    let by = Scale::PANEL.sp(AROUND);
    let whole = lines
        .iter()
        .copied()
        .reduce(Rect::join)?;
    let down = lines
        .windows(2)
        .all(|pair| pair[0].min.y < pair[1].min.y);
    if !down || lines.len() == 1 {
        let by = geom::Point::new(by, by);
        return Some(Shape::Rect(Rect {
            min: whole.min + -by,
            max: whole.max + by,
        }));
    }
    let between = lines
        .windows(2)
        .map(|pair| Sp((pair[0].max.y.0 + pair[1].min.y.0) / 2));
    let tops: Vec<Sp> = iter::once(Sp(whole.min.y.0 - by.0))
        .chain(between)
        .chain([Sp(whole.max.y.0 + by.0)])
        .collect();
    let side = |x: fn(&Rect) -> i64| {
        lines
            .iter()
            .zip(tops.windows(2))
            .flat_map(move |(line, ends)| {
                let x = Sp(x(line));
                [
                    geom::Point::new(x, ends[0]),
                    geom::Point::new(x, ends[1]),
                ]
            })
            .collect::<Vec<geom::Point>>()
    };
    let out = |x: i64, by: i64| Sp(x + by);
    let right = side(|line| line.max.x.0)
        .into_iter()
        .map(|at| geom::Point::new(out(at.x.0, by.0), at.y));
    let left = side(|line| line.min.x.0)
        .into_iter()
        .rev()
        .map(|at| geom::Point::new(out(at.x.0, -by.0), at.y));
    Some(Shape::Lasso(right.chain(left).collect()))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::mpsc::channel;

    use stepanova_core::color::Color;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_epub::pack;
    use stepanova_pdf::book::Bytes;
    use stepanova_ui::book::edition::Spec;
    use stepanova_ui::book::pack::counted;
    use stepanova_ui::book::pack::sought;
    use stepanova_ui::book::setting::Dial;
    use stepanova_ui::book::tome::Tome;
    use stepanova_ui::geom::Point;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use stepanova_ui::keyboard::Key;

    use crate::canvas::paper::Paper;
    use crate::canvas::pick::tapped;
    use crate::canvas::reading::Reading;
    use crate::canvas::sheet::Entry;
    use crate::canvas::sheet::Viewing;
    use crate::overlay::outline;
    use crate::ports::Outcome;

    const SIZE: (i32, i32) = (1620, 2160);

    const DOC: DocID = DocID::new([7; 16]);

    fn ports() -> Ports {
        Ports::new(channel().0, channel().0, channel().0)
    }

    /// The way to `span` of the book.
    fn passed(span: Span) -> Path {
        Path::new((DOC, GlyphID::ROOT), Selector::Passage(span))
    }

    /// The desk's sheet with a book of `pages` open, not set yet, and it.
    fn unset(pages: &[&str]) -> (Sheet, Arc<Tome>) {
        let bytes = pack::book(("A Book", "Ann"), pages, &[]);
        let media = Hash::of(&bytes);
        let tome = Tome::open(Bytes::new(bytes), media).unwrap();
        let setting = Setting::default();
        let doc = Doc::new(Body::Epub(Epub { setting, media }));
        let mut paper =
            Paper::Book(Box::new(Reading::bound(Arc::clone(&tome))));
        let view = paper.start(None, SIZE.0);
        let note = paper.note(doc, view);
        let sheet = Sheet {
            entry: Entry::blank(Root::Epub),
            viewing: Viewing::Working,
            paper,
            note,
            ..Sheet::default()
        };
        (sheet, tome)
    }

    /// Sets the book `tome` on `sheet` as it is wanted, on a `size` screen.
    fn bind(sheet: &mut Sheet, tome: &Arc<Tome>, size: (i32, i32)) {
        let ports = ports();
        sheet.order(Area::sized(0, 0, size.0, size.1), &ports);
        let setting = sheet.setting().unwrap();
        let edition = tome
            .set(Spec { setting, size })
            .unwrap();
        sheet
            .bind(Arc::new(edition), size)
            .unwrap();
    }

    /// The same, set for an upright screen.
    fn open(pages: &[&str]) -> (Sheet, Arc<Tome>) {
        let (mut sheet, tome) = unset(pages);
        bind(&mut sheet, &tome, SIZE);
        (sheet, tome)
    }

    fn edition(sheet: &Sheet) -> &Edition {
        let reading = sheet.paper.book().unwrap();
        reading.edition().unwrap()
    }

    /// Where `said` starts and ends on the panel.
    fn spots(sheet: &Sheet, said: &str) -> (Point, Point) {
        let chars = sought(edition(sheet), said);
        let span = edition(sheet).span(chars);
        let lines = sheet.note.lines(&span);
        let (first, last) = (lines[0], lines[lines.len() - 1]);
        let view = sheet.note.view();
        let (a, b) = (view.px(first.min), view.px(first.max));
        let (c, d) = (view.px(last.min), view.px(last.max));
        (
            Point::new(a.x, (a.y + b.y) / 2),
            Point::new(d.x, (c.y + d.y) / 2),
        )
    }

    fn stroke(sheet: &Sheet, mark: Mark, ends: (Point, Point)) -> Stroke {
        let mut ink = Ink::new(mark, sheet.note.view());
        ink.push(ends.0, 100);
        ink.push(ends.1, 100);
        ink.glyph().unwrap()
    }

    fn quotes(sheet: &Sheet) -> Vec<String> {
        let doc = sheet.note.doc();
        doc.kids(GlyphID::ROOT)
            .iter()
            .filter_map(|kid| match doc.body(*kid) {
                Some(Body::Highlight(mark)) => {
                    Some(mark.span.quote.exact.clone())
                },
                _ => None,
            })
            .collect()
    }

    fn page(sheet: &Sheet) -> (usize, usize) {
        sheet.paging().unwrap()
    }

    fn long() -> String {
        format!("<h1>One</h1><p>{}</p>", counted(4_000))
    }

    #[test]
    fn a_book_opens_blank_and_then_at_its_first_page_as_wide_as_the_screen() {
        let (mut sheet, tome) = unset(&[&long()]);
        assert_eq!(page(&sheet), (0, 0), "not set yet");
        bind(&mut sheet, &tome, SIZE);
        let (at, of) = page(&sheet);
        assert!(at == 1 && of > 5, "{at} of {of}");
        let room = sheet
            .extent(GlyphID::page(0))
            .unwrap();
        let area = sheet.note.area(room);
        let (x0, y0, x1, _) = area.bounds().unwrap();
        assert!(x0 <= 0 && x1 >= SIZE.0 - 1, "{area:?}");
        assert!((0..60).contains(&y0), "from its top: {area:?}");
    }

    #[test]
    fn a_change_of_setting_or_of_screen_stays_at_what_is_read() {
        let (mut sheet, tome) = open(&[&long()]);
        let span =
            edition(&sheet).span(sought(edition(&sheet), "word2000 word2001"));
        assert!(sheet.seek(&passed(span.clone()), SIZE));
        let shows = |sheet: &Sheet| {
            let (at, _) = page(sheet);
            let chars = edition(sheet).find(&span);
            assert_eq!(edition(sheet).leaf(chars.start), at - 1);
        };
        shows(&sheet);
        let before = page(&sheet);
        [7, 0, 5]
            .into_iter()
            .for_each(|step| {
                sheet.dial(typography::Id::Turn(Dial::Size, step));
                bind(&mut sheet, &tome, SIZE);
                shows(&sheet);
            });
        assert_ne!(page(&sheet), before);
        sheet.widen(SIZE.1);
        bind(&mut sheet, &tome, (SIZE.1, SIZE.0));
        shows(&sheet);
    }

    #[test]
    fn an_entry_of_the_outline_stays_the_place_however_it_is_set() {
        let body = format!("{}<h2>Two</h2><p>{}</p>", long(), counted(900));
        let (mut sheet, tome) = open(&[&body]);
        sheet.dial(typography::Id::Turn(Dial::Size, 0));
        bind(&mut sheet, &tome, SIZE);
        sheet.choose(outline::Id::Entry(1), &ports(), SIZE);
        let (at, _) = page(&sheet);
        let two = tome.text().heads[1].at.unwrap();
        assert_eq!(at - 1, edition(&sheet).leaf(two));
        sheet.dial(typography::Id::Turn(Dial::Size, 7));
        bind(&mut sheet, &tome, SIZE);
        let (at, _) = page(&sheet);
        assert_eq!(at - 1, edition(&sheet).leaf(two), "still at it");
    }

    /// Searches the book on `sheet` for `word`, and takes what it says.
    fn search(sheet: &mut Sheet, word: &str) -> usize {
        sheet.entry.doc = Some(DOC);
        sheet.contents(SIZE);
        word.chars()
            .map(Key::Char)
            .chain([Key::Action])
            .for_each(|key| {
                sheet.choose(outline::Id::Key(key), &ports(), SIZE);
            });
        let book = sheet.paper.book().unwrap();
        let said = book.pages().book().says(word);
        let found = said.len();
        assert!(
            sheet
                .hear(DOC, word, said)
                .is_some()
        );
        found
    }

    #[test]
    fn what_a_book_says_is_found_and_gone_to_however_it_is_set() {
        let (mut sheet, tome) = open(&[&long()]);
        assert_eq!(search(&mut sheet, "WORD900"), 1);
        let first = page(&sheet);
        let place = outline::Id::Place(0);
        assert!(
            sheet
                .choose(place, &ports(), SIZE)
                .is_some()
        );
        assert_ne!(page(&sheet), first, "at the word");
        assert!(sheet.card.is_none());
        [7, 0]
            .into_iter()
            .for_each(|step| {
                sheet.dial(typography::Id::Turn(Dial::Size, step));
                bind(&mut sheet, &tome, SIZE);
                sheet.go(
                    sheet
                        .paper
                        .book()
                        .unwrap()
                        .reach(&sheet.note.view(), 0),
                    SIZE,
                );
                sheet.contents(SIZE);
                sheet.choose(place, &ports(), SIZE);
                let said = &sheet.finder.places().unwrap()[0];
                assert_eq!(&said.told[said.mark.clone()], "word900");
                assert!(
                    !sheet
                        .note
                        .lines(&said.span)
                        .is_empty()
                );
                assert!(sheet.sees(&said.span, SIZE));
            });
    }

    #[test]
    fn words_that_lead_to_the_page_on_view_lead_nowhere() {
        let body = "<p>Rain<a href='#n'><sup>7</sup></a> falls.</p>\
                    <p id='n'>7. It does.</p>";
        let (mut sheet, _) = open(&[body]);
        sheet.entry.doc = Some(DOC);
        let [(_, goal)] = sheet.leads()[..] else {
            panic!("one mark leads");
        };
        let stays = matches!(
            sheet.follow(goal, (1620, 2160)),
            Outcome::Drawn(None)
        );
        assert!(stays, "nor is there a way back from it");
    }

    #[test]
    fn a_tap_on_words_that_lead_in_the_book_goes_there() {
        let body = format!(
            "<p>Rain<a href='#n'><sup>7</sup></a> falls.</p>{}\
             <p id='n'>7. It does.</p><p>{}</p>",
            long(),
            counted(900)
        );
        let (mut sheet, _) = open(&[&body]);
        sheet.entry.doc = Some(DOC);
        let leads = sheet.leads();
        let [(area, goal)] = leads[..] else {
            panic!("one mark leads: {leads:?}");
        };
        assert!(
            area.bounds()
                .is_some_and(|(x, ..)| x > 0)
        );
        let Outcome::Open(to, None) = sheet.follow(goal, (1620, 2160)) else {
            panic!("it goes nowhere");
        };
        assert!(sheet.seek(&to.path, SIZE));
        let chars = sought(edition(&sheet), "7. It does.");
        let (at, _) = page(&sheet);
        assert_eq!(at - 1, edition(&sheet).leaf(chars.start));
        assert!(at > 5 && sheet.leads().is_empty());
    }

    #[test]
    fn a_step_can_be_undone_and_a_locked_book_takes_none() {
        let (mut sheet, _) = open(&["<p>one</p>"]);
        let turn = typography::Id::Turn(Dial::Face, 1);
        sheet.dial(turn);
        assert_eq!(sheet.setting().map(|set| set.face), Some(1));
        sheet.note.undo();
        assert_eq!(sheet.setting(), Some(Setting::default()));
        sheet.entry.meta.locked = true;
        sheet.dial(turn);
        assert_eq!(sheet.setting(), Some(Setting::default()));
    }

    #[test]
    fn a_highlight_keeps_to_its_words_however_they_are_set() {
        let (mut sheet, tome) = open(&[&long()]);
        let said = "word12 word13 word14";
        let yellow = Mark::highlight(Width::Medium, Color::Yellow);
        let drawn = stroke(&sheet, yellow, spots(&sheet, said));
        let foot = (Point::new(300, 2140), Point::new(700, 2140));
        let missed = stroke(&sheet, yellow, foot);
        sheet.ink((drawn, Some(missed)), false);
        assert_eq!(
            quotes(&sheet),
            [said],
            "though held off the words"
        );
        let read = sheet.paper.book().unwrap();
        let place = read
            .read(&sheet.note.view())
            .unwrap();
        let chars = sought(edition(&sheet), said);
        assert_eq!(place.from, chars.start, "what is read is there");
        let id = sheet
            .note
            .doc()
            .kids(GlyphID::ROOT)[0];
        let on = |sheet: &Sheet| {
            let (from, _) = spots(sheet, said);
            let at = Point::new(from.x + 20, from.y);
            assert_eq!(sheet.note.hit(at, 0), Some(id));
        };
        on(&sheet);
        sheet.dial(typography::Id::Turn(Dial::Size, 7));
        bind(&mut sheet, &tome, SIZE);
        on(&sheet);
        assert!(sheet.seek(&Path::new((DOC, id), Selector::Whole), SIZE));
        let (from, _) = spots(&sheet, said);
        let rubber = Default::default();
        sheet.erase((from, from), rubber);
        assert!(
            quotes(&sheet).is_empty(),
            "erased where it is now"
        );
    }

    #[test]
    fn a_book_takes_no_ink() {
        let (mut sheet, _) = open(&[&long()]);
        let across = spots(&sheet, "word12 word13");
        let pen = Mark::ink(Width::Medium, Color::Black);
        let drawn = stroke(&sheet, pen, across);
        sheet.ink((drawn.clone(), None), true);
        sheet.ink((drawn.clone(), Some(drawn)), true);
        let foot = (Point::new(300, 2140), Point::new(700, 2140));
        let yellow = Mark::highlight(Width::Medium, Color::Yellow);
        let below = stroke(&sheet, yellow, foot);
        sheet.ink((below, None), true);
        let doc = sheet.note.doc();
        assert!(doc.kids(GlyphID::ROOT).is_empty());
    }

    #[test]
    fn a_shape_or_a_tap_chooses_words_and_a_tap_again_what_holds_them() {
        let pages = ["<p>one two three</p><p>four five six</p>"];
        let (mut sheet, _) = open(&pages);
        let (from, to) = spots(&sheet, "four five");
        let view = sheet.note.view();
        let around = Shape::Rect(Rect {
            min: view.sp(Point::new(from.x - 9, from.y - 9)),
            max: view.sp(Point::new(to.x + 9, to.y + 9)),
        });
        let said = |chosen: &Selection| {
            let span = chosen.passage.as_ref();
            span.map(|span| span.quote.exact.clone())
        };
        let chosen = sheet.within(&around).unwrap();
        assert_eq!(said(&chosen).as_deref(), Some("four five"));
        let offer = sheet.offer(&chosen);
        assert!(offer.links && offer.copies && !offer.deletes);
        let from = Point::new(from.x + 20, from.y);
        let first = tapped(&sheet, from).unwrap();
        assert_eq!(said(&first).as_deref(), Some("four five six"));
        assert_eq!(
            sheet.offer(&first).name.as_deref(),
            Some("Paragraph")
        );
        sheet.chosen = Some(first);
        let whole = tapped(&sheet, from).unwrap();
        assert_eq!(whole.whole.unwrap().kind, Kind::Document);
        sheet.chosen = None;
        let margin = tapped(&sheet, Point::new(20, 1500)).unwrap();
        assert_eq!(margin.whole.unwrap().kind, Kind::Document);
    }

    #[test]
    fn a_paragraph_begun_on_an_earlier_page_is_outlined_on_this_one() {
        let (mut sheet, _) = open(&[&long()]);
        let span = edition(&sheet).span(sought(edition(&sheet), "word900"));
        assert!(sheet.seek(&passed(span), SIZE));
        let (from, _) = spots(&sheet, "word900");
        let at = Point::new(from.x + 20, from.y);
        let chosen = tapped(&sheet, at).unwrap();
        assert_eq!(chosen.whole.unwrap().kind, Kind::Passage);
        let spot = sheet.note.view().sp(at);
        assert!(chosen.shape.holds(spot), "around what was tapped");
        assert_eq!(
            chosen.passage.unwrap().from,
            4,
            "all of it, still"
        );
    }

    #[test]
    fn an_outline_follows_the_ends_of_the_lines_and_holds_them_all() {
        let line = |x0: i64, y0: i64, x1: i64, y1: i64| Rect {
            min: geom::Point::new(Sp(x0 << 20), Sp(y0 << 20)),
            max: geom::Point::new(Sp(x1 << 20), Sp(y1 << 20)),
        };
        let lines = [
            line(50, 0, 100, 10),
            line(0, 20, 100, 30),
            line(0, 40, 30, 50),
        ];
        let shape = around(&lines).unwrap();
        lines.iter().for_each(|line| {
            assert!(shape.holds(line.min));
        });
        let away = geom::Point::new(Sp(10 << 20), Sp(5 << 20));
        assert!(
            !shape.holds(away),
            "before the first line's start"
        );
        let columns = [line(0, 40, 30, 50), line(60, 0, 90, 10)];
        let shape = around(&columns).unwrap();
        assert!(matches!(shape, Shape::Rect(_)));
    }
}
