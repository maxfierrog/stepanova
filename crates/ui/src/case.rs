//! # Case Module
//!
//! Words set before, at hand to set again, as a printer keeps type in a case.
//! Most words of a text are in it more than once, and most of one answer in
//! the next: each is shaped, and its outline drawn, the first time alone, and
//! all that say it share that outline.

use tiny_skia::Path;
use tiny_skia::Transform;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::text::Face;
use crate::text::Line;
use crate::text::Sort;

/* CONSTANTS */

/// The most words kept: about as many as a few megabytes hold.
const MOST: usize = 4096;

/* TYPE ALIASES */

/// A face, and the bits of its size and weight.
type Key = (Face, u32, u32);

/* STRUCTURES */

/// A word as it is set, from where its pen starts on the baseline.
pub(crate) struct Word {
    /// Its outline, if it has one, from its own top left, and where that is.
    pub(crate) path: Option<(Arc<Path>, (f32, f32))>,
    pub(crate) descent: f32,
    pub(crate) ascent: f32,
    pub(crate) width: f32,
}

/// The words set in a face at a size and weight.
struct Tray {
    words: HashMap<Box<str>, Rc<Word>>,
    sort: Sort,
}

/* IMPLEMENTATIONS */

impl Word {
    /// `text` in `face` at `size` pixels per em and weight `weight`.
    pub(crate) fn set(
        face: Face,
        text: &str,
        size: f32,
        weight: f32,
    ) -> Rc<Self> {
        thread_local! {
            static CASE: RefCell<HashMap<Key, Tray>> = RefCell::default();
        }
        CASE.with_borrow_mut(|case| {
            let key = (face, size.to_bits(), weight.to_bits());
            let kept = case
                .get(&key)
                .and_then(|tray| tray.words.get(text));
            if let Some(word) = kept {
                return Rc::clone(word);
            }
            let held: usize = case
                .values()
                .map(|tray| tray.words.len())
                .sum();
            if held >= MOST {
                case.clear();
            }
            let tray = case
                .entry(key)
                .or_insert_with(|| Tray {
                    sort: Sort::new(face, size, weight),
                    words: HashMap::new(),
                });
            let word = Rc::new(Self::from(tray.sort.line(text)));
            tray.words
                .insert(text.into(), Rc::clone(&word));
            word
        })
    }
}

impl From<Line> for Word {
    fn from(line: Line) -> Self {
        let path = line.path.and_then(|path| {
            let (left, top) = (path.bounds().left(), path.bounds().top());
            let back = Transform::from_translate(-left, -top);
            Some((Arc::new(path.transform(back)?), (left, top)))
        });
        Self {
            descent: line.descent,
            ascent: line.ascent,
            width: line.width,
            path,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_word_is_set_once_in_each_type() {
        let set = |face, size| Word::set(face, "measure", size, 400.0);
        let word = set(Face::Serif, 30.0);
        assert!(Rc::ptr_eq(&word, &set(Face::Serif, 30.0)));
        assert!(!Rc::ptr_eq(&word, &set(Face::Italic, 30.0)));
        assert!(!Rc::ptr_eq(&word, &set(Face::Serif, 31.0)));
        (0..MOST).for_each(|n| {
            Word::set(Face::Serif, &n.to_string(), 30.0, 400.0);
        });
        assert!(
            !Rc::ptr_eq(&word, &set(Face::Serif, 30.0)),
            "let go"
        );
    }
}
