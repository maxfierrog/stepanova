//! # Bare Module
//!
//! A PDF without its lock. Many forms are locked against changes, though they
//! open without a password: all their text and pictures are encrypted. What is
//! added to such a file would have to be too, and a program that reads it may
//! take it for so if it is not. So the file is written anew first, all that
//! its pages reach of it, as it reads once it is open.

use std::collections::HashSet;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::object::MaybeRef;
use hayro::hayro_syntax::object::ObjRef;
use hayro::hayro_syntax::object::Object;
use hayro::hayro_syntax::object::ObjectIdentifier;

/* CONSTANTS */

/// What in a name would end it, or be taken for something else.
const MARKS: &[u8] = b"()<>[]{}/%#";

/* STRUCTURES */

/// An object being written: its bytes so far, and what it names.
#[derive(Default)]
struct Copy {
    names: Vec<ObjectIdentifier>,
    bytes: Vec<u8>,
}

/* IMPLEMENTATIONS */

impl Copy {
    fn text(&mut self, text: &str) {
        self.bytes.extend(text.as_bytes());
    }

    fn name(&mut self, name: &[u8]) {
        self.text("/");
        name.iter().for_each(|byte| {
            let plain = byte.is_ascii_graphic() && !MARKS.contains(byte);
            match plain {
                false => self.text(&format!("#{byte:02x}")),
                true => self.bytes.push(*byte),
            }
        });
    }

    /// Writes what `dict` holds, but for what it says of its length.
    fn fields(&mut self, dict: &Dict<'_>, long: bool) {
        dict.entries()
            .filter(|(name, _)| !long || name.as_ref() != b"Length")
            .for_each(|(name, held)| {
                self.name(&name);
                self.held(held);
            });
    }

    fn held(&mut self, held: MaybeRef<Object<'_>>) {
        self.text(" ");
        match held {
            MaybeRef::NotRef(object) => self.object(&object),
            MaybeRef::Ref(at) => {
                self.names.push(at.into());
                self.text(&told(at));
            },
        }
        self.text(" ");
    }

    fn object(&mut self, object: &Object<'_>) {
        match object {
            Object::Boolean(is) => self.text(&is.to_string()),
            Object::Number(n) => self.text(&n.as_f64().to_string()),
            Object::Name(name) => self.name(name),
            Object::Null(_) => self.text("null"),
            Object::String(text) => {
                let hex: String = text
                    .as_bytes()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                self.text(&format!("<{hex}>"));
            },
            Object::Array(all) => {
                self.text("[");
                all.raw_iter()
                    .for_each(|held| self.held(held));
                self.text("]");
            },
            Object::Dict(dict) => {
                self.text("<<");
                self.fields(dict, false);
                self.text(">>");
            },
            Object::Stream(stream) => {
                let data = stream.raw_data();
                self.text("<<");
                self.fields(stream.dict(), true);
                self.text(&format!("/Length {}>>\nstream\n", data.len()));
                self.bytes.extend(&*data);
                self.text("\nendstream");
            },
        }
    }
}

/// The file `pdf`, without its lock.
pub(crate) fn bare(pdf: &Pdf) -> Vec<u8> {
    let root = pdf.xref().root_id();
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut table = String::new();
    let mut seen = HashSet::from([root]);
    let mut work = vec![root];
    let mut most = 0;
    while let Some(id) = work.pop() {
        let Some(object) = pdf.xref().get::<Object>(id) else {
            continue;
        };
        let mut copy = Copy::default();
        copy.object(&object);
        let (n, age) = (id.obj_number, id.gen_number);
        most = most.max(n);
        table.push_str(&line((n, age), bytes.len()));
        bytes.extend(format!("{n} {age} obj\n").as_bytes());
        bytes.extend(copy.bytes);
        bytes.extend(b"\nendobj\n");
        let fresh = copy
            .names
            .into_iter()
            .filter(|id| seen.insert(*id));
        work.extend(fresh);
    }
    let at = bytes.len();
    let end = format!(
        "xref\n{table}trailer\n<< /Size {} /Root {} >>\nstartxref\n{at}\n%%EOF\n",
        most + 1,
        told(root.into())
    );
    bytes.extend(end.as_bytes());
    bytes
}

/* Utilities for bare */

/// `at`, as a file names an object.
pub(crate) fn told(at: ObjRef) -> String {
    format!("{} {} R", at.obj_number, at.gen_number)
}

/// The part of a file's table that says that object `n` of `age` is `at`.
pub(crate) fn line((n, age): (u32, i32), at: usize) -> String {
    format!("{n} 1\n{at:010} {age:05} n \n")
}

#[cfg(test)]
mod test {
    use super::*;

    use hayro::hayro_syntax::object::Stream;

    #[test]
    fn a_file_without_its_lock_holds_what_it_did() {
        let file = include_bytes!("../tests/locked.pdf");
        let locked = Pdf::new(file.to_vec()).unwrap();
        let open = Pdf::new(bare(&locked)).unwrap();
        let [was, is] = [&locked, &open].map(|pdf| {
            let field = ObjectIdentifier::new(6, 0);
            let field = pdf
                .xref()
                .get::<Dict>(field)
                .unwrap();
            let said = field.get::<Object>(b"V").unwrap();
            let look = ObjectIdentifier::new(7, 0);
            let look = pdf
                .xref()
                .get::<Stream>(look)
                .unwrap();
            let page = pdf.pages()[0]
                .page_stream()
                .unwrap();
            (
                said.into_string()
                    .unwrap()
                    .as_bytes()
                    .to_vec(),
                look.decoded_data()
                    .unwrap()
                    .into_owned(),
                page.to_vec(),
            )
        });
        assert_eq!(was, is);
        assert_eq!(is.0, b"Ada Lovelace");
        let lock = b"/Encrypt";
        assert!(
            !open
                .data()
                .as_ref()
                .windows(lock.len())
                .any(|at| at == lock)
        );
    }

    #[test]
    fn names_and_text_of_any_bytes_are_written_as_they_read() {
        let file = b"%PDF-1.7\n1 0 obj\n<< /Pages 2 0 R /A#20#2f\
            (a\\)\\001) /B [-1.5 7 true null /C#23] >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>\n\
            endobj\ntrailer\n<< /Size 4 /Root 1 0 R >>\n";
        let was = Pdf::new(file.to_vec()).unwrap();
        let is = Pdf::new(bare(&was)).unwrap();
        let root = ObjectIdentifier::new(1, 0);
        let [was, is] = [&was, &is].map(|pdf| {
            let root = pdf
                .xref()
                .get::<Dict>(root)
                .unwrap();
            let text = root.get::<Object>(b"A /").unwrap();
            let list = root.get::<Object>(b"B").unwrap();
            let list = list.into_array().unwrap();
            let list: Vec<String> = list
                .iter::<Object>()
                .map(|object| format!("{object:?}"))
                .collect();
            (
                text.into_string()
                    .unwrap()
                    .as_bytes()
                    .to_vec(),
                list,
            )
        });
        assert_eq!(was, is);
        assert_eq!((is.0, is.1.len()), (b"a)\x01".to_vec(), 5));
    }
}
