//! # Case Module
//!
//! Words set before, at hand to set again, as a printer keeps type in a case.
//! Most words of a text are in it more than once, and most of one answer in
//! the next: each is shaped, and its outline drawn, the first time alone, and
//! all that say it share that outline. As the case fills up, what was not set
//! again since it last did goes.

use tiny_skia::Path;
use tiny_skia::Transform;

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;

use crate::text::Face;
use crate::text::Line;
use crate::text::Sort;

/* CONSTANTS */

/// How many words fill the case up: more than the answers of a year have, in
/// some ten megabytes.
const MOST: usize = 8192;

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

/// The words set in a face at a size and weight, and those set before the case
/// last filled up and not since.
struct Tray {
    words: HashMap<Box<str>, Rc<Word>>,
    older: HashMap<Box<str>, Rc<Word>>,
    sort: Sort,
}

/// The trays, and how many words were set since they last filled up.
#[derive(Default)]
struct Case {
    trays: HashMap<Key, Tray>,
    held: usize,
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
            static CASE: RefCell<Case> = RefCell::default();
        }
        CASE.with_borrow_mut(|case| case.word(face, text, (size, weight)))
    }
}

impl Case {
    /// `text` in `face` at a size and a weight, set anew if it is not at hand.
    fn word(
        &mut self,
        face: Face,
        text: &str,
        (size, weight): (f32, f32),
    ) -> Rc<Word> {
        let key = (face, size.to_bits(), weight.to_bits());
        let kept = self
            .trays
            .get(&key)
            .and_then(|tray| tray.words.get(text));
        if let Some(word) = kept {
            return Rc::clone(word);
        }
        if self.held >= MOST {
            self.held = 0;
            self.trays.retain(|_, tray| {
                tray.older = mem::take(&mut tray.words);
                !tray.older.is_empty()
            });
        }
        self.held += 1;
        let tray = self
            .trays
            .entry(key)
            .or_insert_with(|| Tray {
                sort: Sort::new(face, size, weight),
                words: HashMap::new(),
                older: HashMap::new(),
            });
        let word = tray
            .older
            .remove(text)
            .unwrap_or_else(|| Rc::new(tray.sort.line(text).into()));
        tray.words
            .insert(text.into(), Rc::clone(&word));
        word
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
        let fill = |from: usize| {
            (from..from + MOST).for_each(|n| {
                Word::set(Face::Serif, &n.to_string(), 30.0, 400.0);
            });
        };
        fill(0);
        assert!(
            Rc::ptr_eq(&word, &set(Face::Serif, 30.0)),
            "set again in time"
        );
        fill(MOST);
        fill(2 * MOST);
        assert!(
            !Rc::ptr_eq(&word, &set(Face::Serif, 30.0)),
            "let go"
        );
    }
}
