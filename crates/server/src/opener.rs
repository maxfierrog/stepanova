//! # Opener Module
//!
//! PDFs and EPUBs, of the library as well as from the web, opened and read
//! by a program of their own, as nobody vouches for either: a page made to be
//! drawn for ever is one that cannot be read, and holds nothing else up.

use std::sync::Arc;
use std::sync::Mutex;
use std::thread::Builder;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use serde_json::json;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Extractor;
use stepanova_core::path::Quote;
use stepanova_core::path::Span;
use tiny_skia::Pixmap;

use crate::apart::Aide;
use crate::apart::Limits;
use crate::apart::Task;
use crate::apart::answer;
use crate::apart::given;
use crate::ink::Mark;
use crate::ink::Painter;
use crate::locked;
use crate::shelf::clipped;
use crate::tome::Tome;
use crate::work::SHORT;
use crate::work::flat;

/* CONSTANTS */

/// The most memory a file may take to read, in bytes, and how long any part
/// of it; and how many parts that take more are tried before it is opened
/// anew.
const LIMITS: Limits = (1 << 30, Duration::from_secs(30));
const TRIES: usize = 2;
/// The same of a file to be kept in the library, as a tablet will have to
/// read it too, with less of both.
const KEPT: Limits = (1 << 29, Duration::from_secs(15));
/// How large the stack is that a file is opened on: a small part of what a
/// tablet opens it on, so that none is kept that ends it there.
const STACK: usize = 1 << 20;
/// How long it is kept open once nothing is asked of it.
const IDLE: Duration = Duration::from_secs(600);
/// The most bytes of text given at once.
pub(crate) const TEXT: usize = 20_000;
/// What stands for the text of a part that cannot be read.
pub(crate) const UNREAD: &str = "(This cannot be read.)";

/* TYPE ALIASES */

/// Whether to go no further through a file: nobody waits for more of it, or
/// it has taken long enough.
pub(crate) type Halts<'a> = &'a dyn Fn() -> bool;

/* API STRUCTURES */

/// A PDF or an EPUB, open: what [`Tome`] tells of it, asked of the program
/// that reads it, with how often that was ended, and when it was asked last.
pub(crate) struct Reader {
    contents: Vec<(usize, String)>,
    aide: Mutex<(Aide, usize, Instant)>,
    /// Its title, and who wrote it, if it says.
    says: [Option<String>; 2],
    kind: [String; 2],
    media: Hash,
    len: usize,
}

/// Some of the parts of a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// The part to read on from, from 1, if there are more.
    pub(crate) next: Option<usize>,
    /// What the file is, and how many parts it has, as `PDF, 3 page(s)`.
    pub(crate) about: String,
    /// What its parts are called.
    pub(crate) unit: String,
    /// The text of each part, under a heading.
    pub(crate) text: String,
}

/* IMPLEMENTATIONS */

impl Reader {
    /// The PDF or EPUB in `bytes`, stored as `media`; an error if it is
    /// damaged, or takes more time or memory than a file should.
    pub(crate) fn open(bytes: &[u8], media: Hash) -> Result<Self> {
        Self::within(bytes, media, LIMITS)
    }

    /// As [`open`](Self::open), if it is one to keep in the library.
    pub(crate) fn kept(bytes: &[u8], media: Hash) -> Result<Self> {
        Self::within(bytes, media, KEPT)
    }

    /// As [`open`](Self::open), held to `limits`.
    pub(crate) fn within(
        bytes: &[u8],
        media: Hash,
        limits: Limits,
    ) -> Result<Self> {
        let mut aide = Aide::at(Task::Book, bytes, limits)?;
        let said = aide.ask(&json!({ "ask": "about" }))?;
        let word = |n: usize| {
            let word = said["kind"][n].as_str();
            word.unwrap_or_default().to_owned()
        };
        let named = |n: usize| {
            let named = said["says"][n]
                .as_str()
                .map(flat)?;
            (!named.is_empty()).then(|| clipped(&named, SHORT))
        };
        let contents = list(&said["contents"])
            .iter()
            .filter_map(|head| Some((count(&head[0])?, head[1].as_str()?)))
            .map(|(n, heading)| (n, heading.to_owned()))
            .collect();
        Ok(Self {
            len: count(&said["len"]).unwrap_or(0),
            aide: Mutex::new((aide, 0, Instant::now())),
            says: [named(0), named(1)],
            kind: [word(0), word(1)],
            contents,
            media,
        })
    }

    /// Whether it is worth keeping open: it was asked something of late, and
    /// the program was not ended too often.
    pub(crate) fn serves(&self) -> bool {
        let Ok(aide) = self.aide.try_lock() else {
            return true;
        };
        let (_, ends, asked) = &*aide;
        *ends < TRIES && asked.elapsed() < IDLE
    }

    /// The hash its file is stored under.
    pub(crate) fn media(&self) -> Hash {
        self.media
    }

    /// Its title, and who wrote it, if it says.
    pub(crate) fn says(&self) -> &[Option<String>; 2] {
        &self.says
    }

    /// How many parts it has.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The headings of an EPUB, with the part, from 0, each starts.
    pub(crate) fn contents(&self) -> &[(usize, String)] {
        &self.contents
    }

    /// The text of part `n`, from 0, blank if there is none, or why it cannot
    /// be read.
    pub(crate) fn said(&self, n: usize) -> Result<String> {
        let said = self.ask(&json!({ "ask": "text", "part": n }))?;
        Ok(said
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// What there is to see in part `n`, from 0, in its space: a PDF's page,
    /// or the images in a section, one under another, a pixel to the point.
    pub(crate) fn marks(self: &Arc<Self>, n: usize) -> Vec<Mark> {
        let marks = self.ask(&json!({ "ask": "marks", "part": n }));
        list(&marks.unwrap_or_default())
            .iter()
            .filter_map(|mark| {
                let (reader, whole) = (Arc::clone(self), area(&mark[0])?);
                let plate = mark[1].clone();
                let paint: Painter = Box::new(move |asked, scale| {
                    let shown = match plate.is_null() {
                        false => whole,
                        true => asked,
                    };
                    let picture = json!({
                        "ask": "picture", "part": n, "plate": plate,
                        "area": sides(shown), "scale": scale,
                    });
                    let png = reader.ask(&picture).ok()?;
                    let png = STANDARD
                        .decode(png.as_str()?)
                        .ok()?;
                    Some((Pixmap::decode_png(&png).ok()?, shown))
                });
                Some(Mark::Page(paint, whole))
            })
            .collect()
    }

    /// Which part, from 0, `span` starts in, and the byte of its text the
    /// paragraph does, if it is of the characters of an EPUB.
    pub(crate) fn holds(&self, span: &Span) -> Option<(usize, usize)> {
        let quote = &span.quote;
        let place = self.ask(&json!({
            "quote": [quote.before, quote.exact, quote.after],
            "by": [span.extractor.version, span.extractor.engine],
            "from": span.from,
            "ask": "place",
        }));
        let place = place.ok()?;
        Some((count(&place[0])?, count(&place[1])?))
    }

    /// Its text from part `from` on, from 1, as far as is given at once, or
    /// until it `halts`, or why it cannot be read.
    pub(crate) fn opening(&self, from: usize, halts: Halts) -> Result<Opening> {
        let [kind, unit] = &self.kind;
        let (mut text, mut next) = (String::new(), from.max(1));
        while next <= self.len && text.len() < TEXT && !halts() {
            let said = self.said(next - 1)?;
            text.push_str(&format!("\n--- {unit} {next} ---\n{said}"));
            next += 1;
        }
        Ok(Opening {
            about: format!("{kind}, {} {unit}(s)", self.len),
            next: (next <= self.len).then_some(next),
            unit: unit.clone(),
            text,
        })
    }

    /// What the program says to `question`, unless it was ended too often.
    fn ask(&self, question: &Value) -> Result<Value> {
        let (aide, ends, asked) = &mut *locked(&self.aide);
        if *ends >= TRIES {
            bail!("It takes too much.");
        }
        let said = aide.ask(question);
        *ends += usize::from(aide.ended());
        *asked = Instant::now();
        said
    }
}

/* Utilities for Task */

/// Tells of the PDF or EPUB the program is given what it is asked.
pub(crate) fn attend() -> Result<()> {
    let bytes = given()?;
    let tome = Builder::new()
        .stack_size(STACK)
        .spawn(move || Tome::open(bytes))?
        .join()
        .unwrap_or_default();
    answer(|question| {
        let tome = tome
            .as_ref()
            .context("It is damaged, or no PDF or EPUB.")?;
        said(tome, question).ok_or_else(|| anyhow!("It cannot be read."))
    })
}

/// What `tome` says to `question`.
fn said(tome: &Tome, question: &Value) -> Option<Value> {
    let part = count(&question["part"]).unwrap_or(0);
    match question["ask"].as_str()? {
        "about" => Some(json!({
            "contents": tome.contents(),
            "kind": tome.kind(),
            "says": tome.says(),
            "len": tome.len(),
        })),
        "marks" => Some(
            tome.marks(part)
                .into_iter()
                .map(|(area, plate)| json!([sides(area), plate]))
                .collect(),
        ),
        "picture" => {
            let place = (part, question["plate"].as_str());
            let (area, scale) = (
                area(&question["area"])?,
                question["scale"].as_f64()?,
            );
            let sheet = tome.picture(place, area, scale)?;
            Some(json!(STANDARD.encode(sheet.encode_png().ok()?)))
        },
        "place" => {
            let by = |n: usize| count(&question["by"][n]);
            let by = Extractor {
                version: u32::try_from(by(0)?).ok()?,
                engine: u8::try_from(by(1)?).ok()?,
            };
            let from = u32::try_from(count(&question["from"])?).ok()?;
            let said = |n: usize| question["quote"][n].as_str();
            let quote = Quote {
                before: said(0)?.into(),
                exact: said(1)?.into(),
                after: said(2)?.into(),
            };
            Some(json!(tome.holds(by, from, &quote)))
        },
        "text" => tome
            .text(part)
            .map(|text| json!(&*text)),
        _ => None,
    }
}

fn list(said: &Value) -> &[Value] {
    said.as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn count(said: &Value) -> Option<usize> {
    usize::try_from(said.as_u64()?).ok()
}

/// The sides of `area`, as [`area`] reads them.
fn sides(area: Rect) -> [i64; 4] {
    let Rect { min, max } = area;
    [min.x, min.y, max.x, max.y].map(|side| side.0)
}

fn area(said: &Value) -> Option<Rect> {
    let side = |n: usize| said[n].as_i64().map(Sp);
    Some(Rect {
        min: Point::new(side(0)?, side(1)?),
        max: Point::new(side(2)?, side(3)?),
    })
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_pdf::pack::chained;
    use stepanova_pdf::pack::printed;
    use stepanova_pdf::pack::swelling;

    fn reader(bytes: &[u8]) -> Result<Reader> {
        Reader::open(bytes, Hash::of(bytes))
    }

    #[test]
    fn a_book_that_would_end_a_tablet_is_not_opened() {
        assert_eq!(reader(&chained(50)).unwrap().len(), 1);
        let why = reader(&chained(5000))
            .err()
            .unwrap();
        assert_eq!(why.to_string(), "It ended without a word.");
    }

    #[test]
    fn a_file_is_read_in_a_program_of_its_own_part_by_part() {
        let reads = reader(&printed(&["Rivers end."; 1_000])).unwrap();
        let first = reads
            .opening(1, &|| false)
            .unwrap();
        assert_eq!(first.about, "PDF, 1000 page(s)");
        let start = "\n--- page 1 ---\nRivers end.\n--- page 2";
        assert!(first.text.starts_with(start));
        let next = first.next.unwrap();
        assert!((500..1_000).contains(&next), "{next}");
        let rest = reads
            .opening(next, &|| false)
            .unwrap();
        let start = format!("\n--- page {next} ---\nRivers end.");
        assert!(rest.text.starts_with(&start));
        assert!(
            rest.text
                .ends_with("page 1000 ---\nRivers end.")
        );
        assert_eq!((rest.next, rest.unit.as_str()), (None, "page"));
        let past = reads
            .opening(1_001, &|| false)
            .unwrap();
        assert_eq!(past.text, "");
        let left = reads.opening(5, &|| true).unwrap();
        assert_eq!((left.next, left.text.as_str()), (Some(5), ""));
        let why = reader(b"%PDF-1.7 no more")
            .err()
            .unwrap();
        assert!(why.to_string().contains("damaged"), "{why}");
    }

    #[test]
    fn a_page_drawn_for_ever_is_one_that_cannot_be_read() {
        let reads = Arc::new(reader(&swelling("Rivers end.")).unwrap());
        assert_eq!(reads.said(0).unwrap(), "Rivers end.");
        assert!(reads.said(1).is_err());
        let marks = reads.marks(1);
        let [Mark::Page(paint, area)] = &marks[..] else {
            panic!("it is a page");
        };
        assert!(paint(*area, 1.0).is_none());
        assert_eq!(
            reads.said(0).unwrap(),
            "Rivers end.",
            "its other pages are"
        );
        assert!(reads.serves());
        locked(&reads.aide).1 = TRIES;
        assert!(
            reads.said(0).is_err(),
            "once it was ended too often"
        );
        assert!(!reads.serves(), "to be opened anew");
    }
}
