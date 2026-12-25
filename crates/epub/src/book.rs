//! # Book Module
//!
//! An EPUB as its readers open it: what it says it is, read at once, and its
//! text and images, read when they are asked for.

use thiserror::Error;

use crate::archive::Archive;
use crate::package::Package;
use crate::plate;
use crate::text::Text;
use crate::weave::weave;

/* ENUMERATIONS */

/// Why a file cannot be read as an EPUB.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Fault {
    /// It is something else.
    #[error("it is not an EPUB")]
    Foreign,
    /// It is locked to the shop that sold it, or its apps.
    #[error("it is locked by its seller (DRM)")]
    Locked,
    /// What says which of its files to read cannot be read.
    #[error("it is damaged")]
    Broken,
}

/* API STRUCTURES */

/// An EPUB file.
pub struct Epub<'a> {
    archive: Archive<'a>,
    package: Package,
}

/* IMPLEMENTATIONS */

impl<'a> Epub<'a> {
    /// The EPUB in `bytes`, or why there is none.
    pub fn open(bytes: &'a [u8]) -> Result<Self, Fault> {
        let mut archive = Archive::open(bytes)?;
        let package = Package::read(&mut archive)?;
        Ok(Self { archive, package })
    }

    /// What it is called, if it says.
    pub fn title(&self) -> Option<&str> {
        self.package.title.as_deref()
    }

    /// Who wrote it, if it says.
    pub fn author(&self) -> Option<&str> {
        self.package.author.as_deref()
    }

    /// Whether it is in the language whose tag is `tag`, such as `en`,
    /// wherever that is spoken.
    pub fn speaks(&self, tag: &str) -> bool {
        self.package
            .language
            .as_ref()
            .and_then(|said| said.split(['-', '_']).next())
            .is_some_and(|said| said.eq_ignore_ascii_case(tag))
    }

    /// The image on its cover, as its file has it, if it has one.
    pub fn cover(&mut self) -> Option<Vec<u8>> {
        let path = self.package.cover.as_ref()?;
        self.archive.read(path)
    }

    /// Its file `path`, such as an image, if it is there.
    pub fn file(&mut self, path: &str) -> Option<Vec<u8>> {
        self.archive.read(path)
    }

    /// The width and height of its image `path`, if that can be shown: only
    /// the start of the file is read, unless that does not say.
    pub fn size(&mut self, path: &str) -> Option<(u32, u32)> {
        let start = self.archive.start(path)?;
        plate::size(&start).or_else(|| plate::size(&self.archive.read(path)?))
    }

    /// Its text.
    pub fn text(&mut self) -> Text {
        weave(&mut self.archive, &self.package)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::time::Duration;
    use std::time::Instant;

    use crate::pack::book;
    use crate::pack::pack;
    use crate::pack::png;
    use crate::text::Align;
    use crate::text::Case;
    use crate::text::Kind;
    use crate::text::Para;

    const BY: (&str, &str) = ("On Rivers", "A. Writer");

    /// The text of a book of `pages` styled by `css`.
    fn text(pages: &[&str], css: &str) -> Text {
        let bytes = book(BY, pages, &[("a.css", css.as_bytes())]);
        Epub::open(&bytes).unwrap().text()
    }

    /// What `para` of `text` says.
    fn said(text: &Text, para: &Para) -> String {
        text.slice(para.chars.clone())
            .iter()
            .collect()
    }

    fn lines(text: &Text) -> Vec<String> {
        text.paras
            .iter()
            .map(|para| said(text, para))
            .collect()
    }

    #[test]
    fn a_book_says_what_it_is() {
        let bytes = book(BY, &["<p>One.</p>"], &[("cover.png", b"png")]);
        let mut epub = Epub::open(&bytes).unwrap();
        assert_eq!(epub.title(), Some("On Rivers"));
        assert_eq!(epub.author(), Some("A. Writer"));
        assert!(epub.speaks("en") && !epub.speaks("de"));
        assert_eq!(epub.cover().unwrap(), b"png");
        assert_eq!(epub.text().words(), 1);
    }

    #[test]
    fn what_is_no_book_is_refused_and_why() {
        let fault = |files: &[(&str, &[u8])]| Epub::open(&pack(files)).err();
        assert_eq!(
            Epub::open(b"%PDF-1.7").err(),
            Some(Fault::Foreign)
        );
        assert_eq!(fault(&[("a", b"b")]), Some(Fault::Foreign));
        let container = b"<c><rootfile full-path='x'/></c>";
        let container = ("META-INF/container.xml", &container[..]);
        assert_eq!(fault(&[container]), Some(Fault::Broken));
        let package = b"<p><manifest><item id='a' href='a'/></manifest>\
            <spine><itemref idref='a'/></spine></p>";
        let locks = b"<e><EncryptionMethod Algorithm='aes'/></e>";
        let fonts = b"<e><EncryptionMethod \
            Algorithm='http://www.idpf.org/2008/embedding'/></e>";
        let locked = |locks: &[u8]| {
            fault(&[
                container,
                ("x", package),
                ("META-INF/encryption.xml", locks),
            ])
        };
        assert_eq!(locked(locks), Some(Fault::Locked));
        assert_eq!(locked(fonts), None, "only its fonts are");
    }

    #[test]
    fn blocks_become_paragraphs_and_their_space_runs_together() {
        let page = "\n<div>  Loose \n <p> A  <i>very</i>\n long <b/> way.\
            </p><p> </p><p>First,<br/> second</p>tail </div>";
        let text = text(&[page, "<p>Next</p>"], "");
        assert_eq!(
            lines(&text),
            [
                "Loose",
                "A very long way.",
                "First,\nsecond",
                "tail",
                "Next"
            ]
        );
        let plain: String = text.plain.iter().collect();
        assert!(plain.starts_with("Loose\nA very long way.\n"));
        assert!(text.paras[4].fresh, "a file starts a page");
        assert!(text.paras[0].fresh && !text.paras[1].fresh);
        let runs: Vec<(String, bool)> = text.paras[1]
            .runs
            .iter()
            .map(|run| {
                let said = text.slice(run.chars.clone());
                (said.iter().collect(), run.style.italic)
            })
            .collect();
        let runs: Vec<(&str, bool)> = runs
            .iter()
            .map(|(said, italic)| (said.as_str(), *italic))
            .collect();
        assert_eq!(
            runs,
            [
                ("A ", false),
                ("very", true),
                (" long way.", false)
            ]
        );
    }

    #[test]
    fn margins_gather_and_the_larger_of_two_that_meet_holds() {
        let css = "p { margin: 1em 0 2em } blockquote { margin: 3em 10% }
            .hang { text-indent: -9em; margin-left: 2em }
            body { margin: 20% } h2 { page-break-before: always }";
        let page = "<p>One</p><blockquote><p>Two</p></blockquote>\
            <p class='hang'>Three</p><h2>Four</h2><p>Five</p>";
        let text = text(&[page], css);
        let above: Vec<f32> = text
            .paras
            .iter()
            .map(|p| p.above)
            .collect();
        assert_eq!(above[..4], [1.0, 3.0, 3.0, 2.0]);
        let sides = |n: usize| {
            let para: &Para = &text.paras[n];
            (para.left.part, para.left.ems, para.indent.ems)
        };
        assert_eq!(
            sides(0),
            (0.0, 0.0, 0.0),
            "the page is the reader's"
        );
        assert_eq!(sides(1), (0.1, 0.0, 0.0));
        assert_eq!(sides(2), (0.0, 2.0, -2.0), "never off the page");
        assert!(text.paras[3].fresh && text.paras[3].head);
        assert!(!text.paras[4].head);
    }

    #[test]
    fn a_list_within_another_stands_further_in() {
        let page = "<p>Rivers</p><ul><li>Long<ol><li>Nile</li></ol></li>
            <li>Short</li></ul>";
        let text = text(&[page], "");
        let sides: Vec<(f32, f32)> = text
            .paras
            .iter()
            .map(|para| (para.left.ems, para.above))
            .collect();
        assert_eq!(
            sides,
            [(0.0, 1.0), (1.8, 1.0), (3.6, 0.0), (1.8, 0.0)]
        );
    }

    #[test]
    fn lists_tables_rules_and_images_are_read() {
        let page = "<ol start='3'><li>a</li><li><p>b</p><p>c</p></li></ol>\
            <ul><li>d</li></ul><ul style='list-style: none'><li>e</li></ul>\
            <table><tr><th>x</th><td>1</td></tr></table><hr/>\
            <p>See <img src='../i/f.png' alt='A fig'/> it</p>\
            <svg><image href='g.jpg'/></svg>";
        let text = text(&[page], "");
        let marks: Vec<Option<&str>> = text
            .paras
            .iter()
            .map(|para| para.marker.as_deref())
            .collect();
        let dot = Some("•");
        assert_eq!(
            marks[..5],
            [Some("3."), Some("4."), None, dot, None]
        );
        assert_eq!(said(&text, &text.paras[5]), "x\t1");
        assert_eq!(text.paras[6].kind, Kind::Rule);
        assert_eq!(said(&text, &text.paras[7]), "See");
        let image = |path: &str, alt: &str| {
            Kind::Image(path.to_owned(), alt.to_owned())
        };
        assert_eq!(text.paras[8].kind, image("i/f.png", "A fig"));
        assert_eq!(text.paras[8].align, Align::Center);
        assert_eq!(said(&text, &text.paras[9]), "it");
        assert_eq!(text.paras[10].kind, image("book/g.jpg", ""));
        assert!(
            text.paras[8].chars.is_empty(),
            "it has no letters"
        );
    }

    #[test]
    fn letters_are_set_as_the_sheet_says_and_kept_as_written() {
        let css = ".sc { font-variant: small-caps; text-transform: lowercase }";
        let page = "<p>By <span class='sc'>Nietzsche</span><sup>1</sup></p>\
            <pre>a\n  b</pre>";
        let text = text(&[page], css);
        assert_eq!(lines(&text), ["By Nietzsche1", "a\n  b"]);
        let style = |n: usize| text.paras[0].runs[n].style;
        assert!(style(1).caps && style(1).case == Case::Lower);
        assert!(style(2).rise > 0.0 && style(2).size < 1.0);
        assert!(text.paras[1].runs[0].style.typed);
    }

    #[test]
    fn contents_lead_to_their_places_and_headings_stand_in_for_them() {
        let pages = [
            "<h1>One</h1><p>a</p><h2 id='s'>Two</h2>",
            "<p>b</p>",
        ];
        let list = "<ncx><navMap><navPoint><navLabel><text>First </text>\
            </navLabel><content src='p0.xhtml'/><navPoint><navLabel>\
            <text>Part</text></navLabel><content src='p0.xhtml#s'/>\
            </navPoint></navPoint><navPoint><navLabel><text>Next</text>\
            </navLabel><content src='p1.xhtml#gone'/></navPoint>\
            <navPoint><navLabel><text>Lost</text></navLabel>\
            <content src='p9.xhtml'/></navPoint></navMap></ncx>";
        let heads = |extra: &[(&str, &[u8])]| -> Vec<_> {
            let bytes = book(BY, &pages, extra);
            let text = Epub::open(&bytes).unwrap().text();
            text.heads
                .into_iter()
                .map(|head| (head.title, head.at, head.depth))
                .collect()
        };
        let head = |title: &str, at, depth| (title.to_owned(), at, depth);
        assert_eq!(
            heads(&[("toc.ncx", list.as_bytes())]),
            [
                head("First", Some(0), 0),
                head("Part", Some(6), 1),
                head("Next", Some(10), 0),
                head("Lost", None, 0),
            ]
        );
        assert_eq!(
            heads(&[]),
            [head("One", Some(0), 0), head("Two", Some(6), 1)]
        );
    }

    #[test]
    fn a_part_named_without_a_link_leads_where_its_first_chapter_does() {
        let nav = "<html xmlns:epub='e'><body><nav epub:type='toc'><ol>\
            <li><a href='p0.xhtml'>Preface</a></li>\
            <li><span>Part One</span><ol>\
            <li><a href='p1.xhtml'>Rain</a></li></ol></li>\
            </ol></nav></body></html>";
        let pages = ["<p>a</p>", "<p>b</p>"];
        let bytes = book(BY, &pages, &[("toc.ncx", nav.as_bytes())]);
        let text = Epub::open(&bytes).unwrap().text();
        let heads: Vec<_> = text
            .heads
            .iter()
            .map(|head| (head.title.as_str(), head.at, head.depth))
            .collect();
        assert_eq!(
            heads,
            [
                ("Preface", Some(0), 0),
                ("Part One", Some(2), 0),
                ("Rain", Some(2), 1),
            ]
        );
    }

    #[test]
    fn a_link_ends_with_its_words_and_leads_nowhere_if_its_note_is_missing() {
        let page = "<p>a <a href='#gone'>1</a> b <a href='#'>2</a></p>\
                    <pre>see <a href='#n'>word     </a></pre>\
                    <p id='n'>Next</p>";
        let text = text(&[page], "");
        let [lead] = &text.leads[..] else {
            panic!("one link: {:?}", text.leads);
        };
        let says: String = text
            .slice(lead.chars.clone())
            .iter()
            .collect();
        assert_eq!(says, "word");
        let next: String = text
            .slice(lead.to..lead.to + 4)
            .iter()
            .collect();
        assert_eq!(next, "Next");
    }

    #[test]
    fn words_in_a_line_do_not_say_how_it_is_set() {
        let css = "p { text-align: left } \
                   .label { text-align: right; text-indent: 2em }";
        let page = "<p><span class='label'>[1]</span> See Pindar.</p>";
        let text = text(&[page], css);
        let [para] = &text.paras[..] else {
            panic!("one paragraph");
        };
        assert_eq!(para.align, Align::Left);
        assert_eq!(para.indent.ems, 0.0);
    }

    #[test]
    fn words_lead_where_the_book_says_and_nowhere_out_of_it() {
        let pages = [
            "<p>Rain<a href='p1.xhtml#n'><sup>1</sup></a> falls, as \
             <a href='http://x.org'>they</a> say.</p>",
            "<p>Notes</p><p id='n'>1. It <a href='#n'>does</a>.</p>",
        ];
        let text = text(&pages, "");
        let says = |chars| -> String { text.slice(chars).iter().collect() };
        let leads: Vec<(String, String)> = text
            .leads
            .iter()
            .map(|lead| {
                let to = lead.to..lead.to + 5;
                (says(lead.chars.clone()), says(to))
            })
            .collect();
        let lead = |said: &str| (said.to_owned(), "1. It".to_owned());
        assert_eq!(leads, [lead("1"), lead("does")]);
    }

    #[test]
    fn what_cannot_be_read_says_so_and_what_is_too_deep_is_plain() {
        let deep = format!(
            "{}deep <b>down</b>{}",
            "<div>".repeat(30_000),
            "</div>".repeat(30_000)
        );
        let empty = [("a.css", &b""[..]), ("p0.xhtml", b"no page")];
        let bytes = book(BY, &["", &deep, "<p>on</p>"], &empty);
        let text = Epub::open(&bytes).unwrap().text();
        let lines = lines(&text);
        assert!(
            lines[0].contains("could not be read"),
            "{lines:?}"
        );
        assert_eq!(lines[1..], ["deep down", "on"]);
    }

    #[test]
    fn what_windows_wrote_by_number_is_what_it_meant() {
        let said = "don&#146;t &#147;go&#148; 1914&#x96;1918";
        let meant = "don’t “go” 1914–1918";
        let strict = text(&[&format!("<p>{said}</p>")], "");
        assert_eq!(lines(&strict), [meant]);
        let mended = text(&[&format!("<p>{said}<br></p>")], "");
        assert_eq!(lines(&mended), [meant]);
    }

    #[test]
    fn an_image_is_measured_by_the_start_of_its_file() {
        let whole = png((30, 20), tiny_skia::Color::BLACK);
        let app = [&b"\xff\xe1\xff\xff"[..], &[0; 65_533]].concat();
        let frame = b"\xff\xc0\0\x0b\x08\0\x05\0\x09\x01\x01\x11\0";
        let scan = b"\xff\xda\0\x08\x01\x01\0\0\x3f\0\0\0";
        let photo = [&b"\xff\xd8"[..], &app, &app, frame, scan].concat();
        let extra = [("cover.png", &whole[..]), ("a.jpg", &photo)];
        let bytes = book(BY, &["<p>One.</p>"], &extra);
        let mut epub = Epub::open(&bytes).unwrap();
        assert_eq!(epub.size("book/cover.png"), Some((30, 20)));
        assert_eq!(
            epub.size("book/a.jpg"),
            Some((9, 5)),
            "far into it"
        );
        assert_eq!(epub.size("book/b.jpg"), None);
    }

    #[test]
    fn a_table_s_rows_hold_together_whatever_sheet_says_what_it_is() {
        let css = ".t { display: table } .r { display: table-row }
            .c { display: table-cell } b { display: inherit }";
        let page = "<table class='t'><tr class='r'><td class='c'>1914</td>\
            <td class='c'>12</td></tr></table>\
            <div class='r'><span class='c'>a</span><i class='c'>b</i></div>\
            <p>a <b>b</b> c</p>";
        assert_eq!(
            lines(&text(&[page], css)),
            ["1914\t12", "a\tb", "a b c"]
        );
    }

    #[test]
    fn a_page_in_capitals_or_without_a_body_is_read() {
        let read = |page: &str| {
            let pages = [("p0.xhtml", page.as_bytes())];
            let bytes = book(BY, &[""], &pages);
            Epub::open(&bytes).unwrap().text()
        };
        let head = "<HEAD><TITLE>t</TITLE></HEAD>";
        let capitals = format!("<HTML>{head}<BODY><P>One.</P></BODY></HTML>");
        assert_eq!(lines(&read(&capitals)), ["One."]);
        let shown = "<HTML><BODY><P>One.<IMG SRC=\"a.png\" ALT=\"A\"></HTML>";
        assert_eq!(
            read(shown).paras[1].kind,
            Kind::Image("book/a.png".into(), "A".into())
        );
        let bare = "<html><head><title>t</title></head><p>One.</p>x</html>";
        assert_eq!(lines(&read(bare)), ["One.", "x"]);
        assert_eq!(lines(&read("<p>One.<br>Two.")), ["One.\nTwo."]);
    }

    #[test]
    fn anchors_left_open_part_nothing_and_are_led_to() {
        let page: String = (0..200)
            .map(|n| format!("<a name=\"n{n}\"><p>Para {n}.</p>"))
            .collect();
        let list = |n| {
            format!(
                "<navPoint><navLabel><text>Ch</text></navLabel>\
                 <content src='p0.xhtml#n{n}'/></navPoint>"
            )
        };
        let list = [list(0), list(199)].concat();
        let list = format!("<ncx><navMap>{list}</navMap></ncx>");
        let bytes = book(BY, &[&page], &[("toc.ncx", list.as_bytes())]);
        let text = Epub::open(&bytes).unwrap().text();
        assert_eq!(text.paras.len(), 200);
        let to = text.heads[1].at.unwrap();
        assert_eq!(
            said(&text, &text.paras[text.para(to)]),
            "Para 199."
        );
    }

    #[test]
    fn what_is_of_no_use_to_a_book_takes_it_no_time() {
        let begun = Instant::now();
        let many = |tags: &str| tags.repeat(30_000);
        let items = text(&[&format!("<ul>{}</ul>", many("<li>a</li>"))], "");
        assert_eq!(items.paras.len(), 30_000);
        let open = format!("<p>a</p>{}{}<p>b", many("<i>"), many("</b>"));
        assert!(!text(&[&open], "").paras.is_empty());
        let quotes = format!("<p>a</p>{}", many("<a b=\">"));
        assert!(
            !text(&[&quotes], "")
                .paras
                .is_empty()
        );
        let sheet = many("@media x { ");
        assert_eq!(lines(&text(&["<p>a</p>"], &sheet)), ["a"]);
        assert!(begun.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn what_is_too_deep_keeps_its_paragraphs_and_images() {
        let page = format!(
            "{}<p>a<style>p {{}}</style></p><p>b<br/>c</p><img src='d'/>{}",
            "<div>".repeat(90),
            "</div>".repeat(90)
        );
        let text = text(&[&page], "");
        assert_eq!(lines(&text), ["a", "b\nc", ""]);
        assert_eq!(
            text.paras[2].kind,
            Kind::Image("book/d".into(), String::new())
        );
    }

    #[test]
    fn a_formula_says_in_a_line_what_it_draws() {
        let page = "<p>As <math><semantics><mrow><msup><mi>x</mi><mn>2</mn>\
            </msup><mo>+</mo><msub><mi>y</mi><mi>n</mi></msub><mo>=</mo>\
            <mfrac><mn>1</mn><msqrt><mi>a</mi><mo>+</mo><mi>b</mi></msqrt>\
            </mfrac></mrow><annotation encoding='x'>x^2</annotation>\
            </semantics></math> grows</p>";
        let text = text(&[page], "");
        assert_eq!(lines(&text), ["As x2+yn=1/√(a+b) grows"]);
        let rises: Vec<f32> = text.paras[0]
            .runs
            .iter()
            .map(|run| run.style.rise)
            .collect();
        assert!(rises[1] > 0.0 && rises[3] < 0.0, "{rises:?}");
    }

    #[test]
    fn a_formula_of_rows_roots_and_brackets_says_them_apart() {
        let row = |[one, two]: [&str; 2]| {
            format!("<mtr><mtd>{one}</mtd><mtd>{two}</mtd></mtr>")
        };
        let says = |inner: &str| {
            let page = format!("<p><math>{inner}</math></p>");
            lines(&text(&[&page], "")).remove(0)
        };
        let [n, two, three] =
            ["<mi>n</mi>", "<mn>2</mn>", "<mn>3</mn>"].map(str::to_owned);
        let rows = row([&n, &two]) + &row([&two, &three]);
        assert_eq!(
            says(&format!(
                "<mo>[</mo><mtable>{rows}</mtable><mo>]</mo>"
            )),
            "[n 2; 2 3]"
        );
        let over = format!("<mfrac linethickness='0pt'>{n}{two}</mfrac>");
        assert_eq!(
            says(&format!("<mo>(</mo>{over}<mo>)</mo>")),
            "(n; 2)"
        );
        assert_eq!(
            says(&format!("<mroot>{n}{three}</mroot>")),
            "n1/3"
        );
        assert_eq!(
            says(&format!("<mfenced>{n}{two}{three}</mfenced>")),
            "(n,2,3)"
        );
        let apart = format!("<mfenced close=']' separators='; |'>{n}{two}");
        assert_eq!(says(&(apart + &three + "</mfenced>")), "(n;2|3]");
    }

    #[test]
    fn what_is_raised_within_what_is_raised_stands_higher() {
        let page =
            "<p>10<sup>10<sup>9</sup></sup> e<sup>x<sub>i</sub></sup></p>";
        let text = text(&[page], "");
        let rises: Vec<f32> = text.paras[0]
            .runs
            .iter()
            .map(|run| run.style.rise)
            .collect();
        assert!(rises[2] > rises[1] && rises[1] > 0.0, "{rises:?}");
        let (raised, index) = (rises[4], rises[5]);
        assert!(index < raised && index > 0.0, "{rises:?}");
    }

    #[test]
    fn a_place_in_the_text_is_in_a_paragraph() {
        let text = text(&["<p>ab</p><hr/><p>cd</p>"], "");
        let paras: Vec<usize> = (0..9)
            .map(|at| text.para(at))
            .collect();
        assert_eq!(paras, [0, 0, 0, 1, 2, 2, 2, 2, 2]);
    }
}
