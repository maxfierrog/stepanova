//! # Flat Module
//!
//! A PDF for who takes no more of its pages than what they draw themselves:
//! what else shows on them, the highlights, notes and form fields that other
//! programs left there as annotations, is drawn by the pages too. The file is
//! gone on with, not written anew: after all its bytes come the pages it
//! concerns, each around the one there was, for what that names to be found,
//! and a table of them.

use hayro::hayro_interpret::util::RectExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object;
use hayro::hayro_syntax::object::Array;
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::object::MaybeRef;
use hayro::hayro_syntax::object::ObjRef;
use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::object::Stream;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::page::Rotation;
use hayro::kurbo::Affine;
use hayro::kurbo::Rect;
use hayro::kurbo::Shape;

/* CONSTANTS */

/// The number of the first object added, more than any file has.
const FIRST: u32 = 8_000_000;
/// The flags of an annotation that does not show.
const UNSEEN: u32 = 1 << 1 | 1 << 5;

/* TYPE ALIASES */

/// What an annotation looks like, and where that goes on its page.
type Mark = (ObjRef, Affine);

/* STRUCTURES */

/// What is added to a file: its bytes so far, and its table, a line for each
/// object.
struct More {
    bytes: Vec<u8>,
    table: String,
}

/* IMPLEMENTATIONS */

impl More {
    /// Adds the object `id`, which is `parts`, one after another.
    fn add(&mut self, id: ObjectIdentifier, parts: &[&[u8]]) {
        let (n, age) = (id.obj_number, id.gen_number);
        let at = self.bytes.len();
        self.table
            .push_str(&format!("{n} 1\n{at:010} {age:05} n \n"));
        self.bytes
            .extend(format!("{n} {age} obj\n").as_bytes());
        parts
            .iter()
            .for_each(|part| self.bytes.extend(*part));
        self.bytes.extend(b"\nendobj\n");
    }

    /// Adds `page`, the `n`th that there are `marks` on, drawing them too: a
    /// page of its own within what it was, which holds what it names. No file
    /// is so locked that its content were taken for locked too.
    fn page(&mut self, page: &Page<'_>, n: u32, marks: &[Mark]) -> Option<()> {
        let was = page.raw();
        let [new, drawn] =
            [2 * n, 2 * n + 1].map(|n| ObjectIdentifier::new(FIRST + n, 0));
        let named = match was.get_raw::<Dict>(b"Resources") {
            Some(MaybeRef::Ref(at)) => told(at).into_bytes(),
            Some(MaybeRef::NotRef(named)) => named.data().to_vec(),
            None => b"<< >>".to_vec(),
        };
        let kid = format!(
            "/Kids [{}] /Count 1 /Resources ",
            told(new.into())
        );
        let around = [
            b"<< /Type /Pages ",
            kid.as_bytes(),
            &named,
            b" >>",
        ];
        self.add(was.obj_id()?, &around);
        let names: String = marks
            .iter()
            .enumerate()
            .map(|(n, (at, _))| format!("/Mark{n} {} ", told(*at)))
            .collect();
        let head = format!(
            "<< /Type /Page /MediaBox {} /CropBox {} /Rotate {} \
             /Resources << /XObject << {names}>> >> /Contents {} >>",
            sides(page.media_box()),
            sides(page.crop_box()),
            match page.rotation() {
                Rotation::None => 0,
                Rotation::Horizontal => 90,
                Rotation::Flipped => 180,
                Rotation::FlippedHorizontal => 270,
            },
            told(drawn.into()),
        );
        self.add(new, &[head.as_bytes()]);
        let own = page
            .page_stream()
            .unwrap_or_default();
        let after = format!("{}{}", "\nQ".repeat(1 + open(page)), over(marks));
        let size = b"q\n".len() + own.len() + after.len();
        let head = format!("<< /Type /XRef /Length {size} >>\nstream\nq\n");
        let parts = [
            head.as_bytes(),
            own,
            after.as_bytes(),
            b"\nendstream",
        ];
        self.add(drawn, &parts);
        Some(())
    }
}

/// The file `bytes`, which is `pdf`, with what the annotations on its pages
/// look like drawn by those; none if there are none, or it cannot be done.
pub fn flat(bytes: &[u8], pdf: &Pdf) -> Option<Vec<u8>> {
    let marked: Vec<(&Page<'_>, Vec<Mark>)> = pdf
        .pages()
        .iter()
        .map(|page| (page, marks(page)))
        .filter(|(_, marks)| !marks.is_empty())
        .collect();
    if marked.is_empty() {
        return None;
    }
    let mut more = More {
        bytes: [bytes, b"\n"].concat(),
        table: "xref\n".into(),
    };
    marked
        .iter()
        .zip(0..)
        .try_for_each(|((page, marks), n)| more.page(page, n, marks))?;
    let More { mut bytes, table } = more;
    let at = bytes.len();
    let trailer = format!(
        "trailer\n<< /Size {} /Root {} /Prev {} {} >>\nstartxref\n{at}\n",
        FIRST + 2 * marked.len() as u32,
        told(pdf.xref().root_id().into()),
        last(&bytes, b"startxref")?
            .split_ascii_whitespace()
            .next()?,
        locked(&bytes)?,
    );
    bytes.extend(table.as_bytes());
    bytes.extend(trailer.as_bytes());
    bytes.extend(b"%%EOF\n");
    let there = Pdf::new(bytes.clone()).ok()?;
    (there.pages().len() == pdf.pages().len()).then_some(bytes)
}

/* Utilities for flat */

/// What the annotations on `page` look like, those that show.
fn marks(page: &Page<'_>) -> Vec<Mark> {
    page.raw()
        .get::<Array>(b"Annots")
        .iter()
        .flat_map(|notes| notes.iter::<Dict>())
        .filter(|note| note.get::<u32>(b"F").unwrap_or(0) & UNSEEN == 0)
        .filter_map(|note| mark(&note))
        .collect()
}

/// What annotation `note` looks like, and where it goes: what bounds it, by
/// its own matrix, fills the annotation's area.
fn mark(note: &Dict<'_>) -> Option<Mark> {
    let looks = note.get::<Dict>(b"AP")?;
    let states = looks.get::<Dict>(b"N");
    let (at, look) = match looks.get::<Stream>(b"N") {
        Some(look) => (looks.get_ref(b"N")?, look),
        None => {
            let states = states?;
            let state = note.get::<object::Name>(b"AS");
            let state = state.map_or(b"Off".to_vec(), |state| state.to_vec());
            (
                states.get_ref(&state)?,
                states.get::<Stream>(&state)?,
            )
        },
    };
    let area = note
        .get::<object::Rect>(b"Rect")?
        .to_kurbo();
    let own = look.dict();
    let matrix = own.get::<[f64; 6]>(b"Matrix");
    let bounds: Rect = own
        .get::<object::Rect>(b"BBox")?
        .to_kurbo();
    let bounds =
        (Affine::new(matrix.unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]))
            * bounds.to_path(0.1))
        .bounding_box();
    let (wide, tall) = (
        area.width() / bounds.width(),
        area.height() / bounds.height(),
    );
    let place = Affine::new([
        wide,
        0.0,
        0.0,
        tall,
        area.x0 - wide * bounds.x0,
        area.y0 - tall * bounds.y0,
    ]);
    place
        .is_finite()
        .then_some((at, place))
}

/// The instructions that draw `marks`.
fn over(marks: &[Mark]) -> String {
    marks
        .iter()
        .enumerate()
        .map(|(n, (_, place))| {
            let place = place
                .as_coeffs()
                .map(|x| x.to_string());
            format!("\nq {} cm /Mark{n} Do Q", place.join(" "))
        })
        .collect()
}

/// How many states what `page` draws leaves open.
fn open(page: &Page<'_>) -> usize {
    let mut drawn = page.operations();
    let mut open: usize = 0;
    while let Some(one) = drawn.next() {
        open = match one.operator.as_ref() {
            b"q" => open + 1,
            b"Q" => open.saturating_sub(1),
            _ => open,
        };
    }
    open
}

/// What the end of the file `bytes` says of its lock, if it has one, though it
/// opens without a password.
fn locked(bytes: &[u8]) -> Option<String> {
    let Some(lock) = last(bytes, b"/Encrypt") else {
        return Some(String::new());
    };
    let lock: Vec<&str> = lock
        .split_ascii_whitespace()
        .take(3)
        .collect();
    let name = last(bytes, b"/ID")?;
    let name = &name[..=name.find(']')?];
    Some(format!("/Encrypt {} /ID {name}", lock.join(" ")))
}

/// What follows the last `word` in `bytes`, as far as it is text.
fn last<'a>(bytes: &'a [u8], word: &[u8]) -> Option<&'a str> {
    let at = bytes
        .windows(word.len())
        .rposition(|there| there == word)?;
    let after = &bytes[at + word.len()..];
    let after = &after[..after.len().min(200)];
    match str::from_utf8(after) {
        Err(e) => str::from_utf8(&after[..e.valid_up_to()]).ok(),
        Ok(after) => Some(after),
    }
}

/// `at`, as a file names an object.
fn told(at: ObjRef) -> String {
    format!("{} {} R", at.obj_number, at.gen_number)
}

/// `area`, as a file tells it.
fn sides(area: object::Rect) -> String {
    format!(
        "[{} {} {} {}]",
        area.x0, area.y0, area.x1, area.y1
    )
}
