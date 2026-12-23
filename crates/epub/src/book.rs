//! # Book Module
//!
//! An EPUB as its readers open it: what it says it is, read at once, and its
//! text and images, read when they are asked for.

use thiserror::Error;

use crate::archive::Archive;
use crate::package::Package;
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

    /// Its text.
    pub fn text(&mut self) -> Text {
        weave(&mut self.archive, &self.package)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::pack::book;
    use crate::pack::pack;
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
    fn a_place_in_the_text_is_in_a_paragraph() {
        let text = text(&["<p>ab</p><hr/><p>cd</p>"], "");
        let paras: Vec<usize> = (0..9)
            .map(|at| text.para(at))
            .collect();
        assert_eq!(paras, [0, 0, 0, 1, 2, 2, 2, 2, 2]);
    }
}
