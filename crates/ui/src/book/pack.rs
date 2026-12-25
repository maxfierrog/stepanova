//! # Pack Module
//!
//! Books set for tests: those here, and those of what shows books.

use std::ops::Range;

use stepanova_core::epub::Setting;
use stepanova_core::hash::Hash;
use stepanova_epub::pack;
use stepanova_pdf::book::Bytes;

use crate::book::edition::Edition;
use crate::book::edition::Spec;
use crate::book::tome::Tome;
use crate::geom::PANEL;

/// The book of `pages`, by Ann, set at step `size` for an upright
/// screen.
pub fn set(pages: &[&str], size: u8) -> Edition {
    let bytes = pack::book(("A Book", "Ann"), pages, &[]);
    let tome = Tome::open(Bytes::new(bytes), Hash::of(b"t")).unwrap();
    let setting = Setting {
        size,
        ..Setting::default()
    };
    let spec = Spec {
        size: PANEL,
        setting,
    };
    tome.want(spec);
    tome.set(spec).unwrap()
}

/// Words enough for some pages, no two of them alike.
pub fn counted(words: usize) -> String {
    (0..words)
        .map(|n| format!("word{n} "))
        .collect()
}

/// Where `said` is in the text of `edition`.
pub fn sought(edition: &Edition, said: &str) -> Range<u32> {
    let plain: String = edition
        .tome()
        .text()
        .plain
        .iter()
        .collect();
    let at = plain.find(said).unwrap();
    let from = plain[..at].chars().count() as u32;
    from..from + said.chars().count() as u32
}
