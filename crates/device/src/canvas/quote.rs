//! # Quote Module
//!
//! How a link to something whole is set where it is pasted: a highlight as
//! its words, in the reading face behind a black rule, over a grey line
//! citing where they are from; a page, a turn, or a document as that line
//! alone. It is drawn finer than the panel, so that it stays sharp as it
//! is seen nearer.

use stepanova_core::geom::Point;
use stepanova_core::geom::Scale;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_ui::flow::Mark;
use stepanova_ui::flow::flow;
use stepanova_ui::geom::Area;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::Type;
use stepanova_ui::widget::cut;
use stepanova_ui::widget::measure;
use tiny_skia::Pixmap;

use std::sync::Arc;

use crate::canvas::preview;

/* CONSTANTS */

/// How many pixels a panel pixel is drawn as, across and down.
const FINE: i32 = 2;
/// How wide the words may run, in panel pixels.
const WIDE: i32 = 900;
/// The size of the words, in panel pixels to the em.
const SIZE: f32 = 32.0;
/// How wide the rule is.
const RULE: i32 = 5;
/// The room between the rule and what it is beside.
const ROOM: i32 = 24;
/// The room above and under it all.
const EDGE: i32 = 8;
/// The gap between the words and the line citing them.
const GAP: i32 = 12;
/// How many characters are set: the rest is left to the source.
const LONG: usize = 1_200;

/* IMPLEMENTATIONS */

/// A citation of `place` in `title`, and of `words` there, if any, as an
/// image, and how large it is on a page.
pub(super) fn picture(
    words: Option<&str>,
    (title, place): (&str, &str),
) -> Option<(Pixmap, Point)> {
    let kind = if words.is_some() { SMALL } else { BODY };
    let cite = &cited((title, place), kind);
    let text = words
        .map(whole)
        .unwrap_or_default();
    let blocks = match text.is_empty() {
        false => vec![Block::Para(vec![Inline::Text(text)])],
        true => Vec::new(),
    };
    let set = flow(&blocks, WIDE as f32, SIZE);
    let across = set
        .marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Text { path, at, .. } => {
                Some((at.0 + path.bounds().width()).ceil() as i32)
            },
            Mark::Figure { .. } | Mark::Bar { .. } => None,
        })
        .max()
        .unwrap_or(0);
    let wide = across.max((measure(cite, kind) + 2).min(WIDE));
    let tall = match blocks.is_empty() {
        false => set.height.ceil() as i32 + GAP,
        true => 0,
    };
    let line = (kind.size * 1.3).ceil() as i32;
    let size = (
        RULE + ROOM + wide + EDGE,
        EDGE + tall + line + EDGE,
    );
    let fine = |x: i32, y: i32, w: i32, h: i32| {
        Area::sized(x * FINE, y * FINE, w * FINE, h * FINE)
    };
    let mut scene = Scene::new();
    let rule = Look::fill(ICON_DEFAULT, 0.0);
    scene.push((), fine(0, 0, RULE, size.1), rule);
    set.marks
        .into_iter()
        .for_each(|mark| word(&mut scene, mark));
    let color = match words {
        Some(_) => TEXT_SECONDARY,
        None => TEXT_PRIMARY,
    };
    let kind = Type::new(kind.size * FINE as f32, 400.0);
    let look = Look::label(cite, kind, color, Align::Start);
    let at = fine(RULE + ROOM, EDGE + tall, wide, line);
    scene.push((), at, look);
    let mut strip = Strip::new(fine(0, 0, size.0, size.1), Class::Page);
    strip.draw(&scene);
    let image = preview::screen(&strip.pixels, strip.area.size())?;
    let sp = |px: i32| Scale::PANEL.sp(i64::from(px));
    Some((image, Point::new(sp(size.0), sp(size.1))))
}

/// `title` and then `place` in it, on one line of `kind`: a title too long
/// is cut short, never the place, which tells links to one book apart.
fn cited((title, place): (&str, &str), kind: Type) -> String {
    let whole = |most: usize| format!("{}{place}", cut(title, most));
    (0..=title.chars().count())
        .rev()
        .map(whole)
        .find(|line| measure(line, kind) + 2 <= WIDE)
        .unwrap_or_else(|| whole(0))
}

/// Adds `mark`, a word of the text, beside the rule.
fn word(scene: &mut Scene<()>, mark: Mark) {
    let Mark::Text { path, at, tone, .. } = mark else {
        return;
    };
    let fine = FINE as f32;
    let (x, y) = (at.0 + (RULE + ROOM) as f32, at.1 + EDGE as f32);
    let bounds = path.bounds();
    let area = Area::sized(
        (x * fine) as i32,
        (y * fine) as i32,
        (bounds.width() * fine).ceil() as i32 + 1,
        (bounds.height() * fine).ceil() as i32 + 1,
    );
    let look = Look::Path {
        path: Arc::clone(&path),
        color: tone,
        scale: fine,
    };
    scene.push((), area, look);
}

/// `text` as it reads in one piece: a word a line's end broke with a hyphen
/// joined again, and what is too long cut short.
fn whole(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let low = |n: usize| {
        chars
            .get(n)
            .is_some_and(|c| c.is_lowercase())
    };
    let broken = |n: usize| {
        let after =
            chars.get(n) == Some(&'-') && chars.get(n + 1) == Some(&' ');
        after && n > 0 && low(n - 1) && low(n + 2)
    };
    let kept: String = chars
        .iter()
        .enumerate()
        .filter(|(n, _)| !broken(*n) && !(*n > 0 && broken(n - 1)))
        .map(|(_, c)| *c)
        .collect();
    match kept.char_indices().nth(LONG) {
        Some((end, _)) => format!("{}…", kept[..end].trim_end()),
        None => kept,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_word_broken_by_a_line_is_joined_and_a_dash_kept() {
        assert_eq!(
            whole("an outer mea- sure is"),
            "an outer measure is"
        );
        assert_eq!(whole("one - two"), "one - two");
        assert_eq!(whole("Gauss- Bonnet"), "Gauss- Bonnet");
        assert_eq!(whole("-"), "-");
        let long = whole(&"word ".repeat(1000));
        assert!(long.ends_with("word…") && long.chars().count() <= 1201);
    }

    #[test]
    fn a_long_title_is_cut_before_the_page_it_is_on() {
        let title = "Probability and measure theory ".repeat(4);
        let line = |page: &str| cited((&title, page), BODY);
        let (one, other) = (line(", page 3"), line(", page 204"));
        assert!(one.ends_with("…, page 3") && other.ends_with("…, page 204"));
        assert!(measure(&other, BODY) <= WIDE);
        assert_eq!(cited(("Book", ", page 3"), BODY), "Book, page 3");
    }

    #[test]
    fn a_quotation_is_as_large_as_its_words() {
        let (short, small) = picture(Some("Few words"), ("Book", "")).unwrap();
        let words = "Many more words than that. ".repeat(12);
        let (_, large) = picture(Some(&words), ("Book", "")).unwrap();
        assert!(small.x < large.x && small.y < large.y);
        let most = Scale::PANEL.sp(i64::from(WIDE + RULE + ROOM + EDGE));
        assert!(large.x <= most, "no wider than it may run");
        let wide = Scale::PANEL
            .sp(i64::from(short.width()))
            .0;
        let off = (wide - 2 * small.x.0).abs();
        assert!(off <= 1, "drawn twice as fine");
        let (_, line) = picture(None, ("Book", ", page 3")).unwrap();
        assert!(line.y < small.y, "a page is one line");
        assert!(
            short
                .pixels()
                .iter()
                .any(|p| p.red() < 40),
            "in ink"
        );
    }
}
