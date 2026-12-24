//! # Snippet Module
//!
//! A line of a longer text, with the words of it that were looked for
//! underlined: as much as fits, from a little before the first of them.

use std::hash::Hash;
use std::ops::Range;

use crate::geom::Area;
use crate::scene::Look;
use crate::scene::Scene;
use crate::text::Line;
use crate::token::TEXT_PRIMARY;
use crate::token::Type;
use crate::widget;

/* CONSTANTS */

/// How many words before its first match a snippet too long to fit is
/// begun.
const LEAD: usize = 3;
/// What stands for text left out.
const ELLIPSIS: &str = "…";

/* API FUNCTIONS */

/// Sets `text` in `kind` and `color` from the left of `area`, its `marks`
/// (ranges of its characters) underlined: as much of it as fits, begun a
/// few words before the first mark, after an ellipsis, if that would not
/// otherwise show, and cut at the end with one; only the marks shown are
/// underlined.
pub fn underlined<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (text, marks): (&str, &[Range<usize>]),
    (kind, color): (Type, u8),
) where
    I: Copy + Eq + Hash,
{
    let (room, h) = area.size();
    let (text, marks) = window((text, marks), room, kind);
    widget::text(scene, id, area, &text, kind, color);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let chars: Vec<char> = text.chars().collect();
    let width = |range: Range<usize>| {
        let part: String = chars[range].iter().collect();
        widget::measure(&part, kind)
    };
    let line = Line::new(&text, kind.size, kind.weight);
    let height = line.ascent - line.descent;
    let baseline = y as f32 + (h as f32 - height) / 2.0 + line.ascent;
    marks
        .iter()
        .filter(|mark| mark.end <= chars.len())
        .for_each(|mark| {
            let left = x + width(0..mark.start);
            let wide = width(mark.clone());
            let rule = Area::sized(left, baseline as i32 + 4, wide, 2);
            scene.push(id, rule, Look::fill(TEXT_PRIMARY, 0.0));
        });
}

/* Utilities */

/// `text` and its `marks`, ranges of its characters, as shown in `room`
/// pixels of `kind`: whole if it fits; else begun [`LEAD`] words before
/// its first mark after an ellipsis, if the mark lies further in, and cut
/// at the end with an ellipsis as the painter cuts a label; with the marks
/// that end inside what shows, in its characters.
fn window(
    (text, marks): (&str, &[Range<usize>]),
    room: i32,
    kind: Type,
) -> (String, Vec<Range<usize>>) {
    if widget::measure(text, kind) <= room {
        return (text.to_owned(), marks.to_vec());
    }
    let chars: Vec<char> = text.chars().collect();
    let first = marks
        .first()
        .map_or(0, |mark| mark.start);
    let starts: Vec<usize> = (1..first.min(chars.len()))
        .filter(|&n| chars[n - 1].is_whitespace() && !chars[n].is_whitespace())
        .collect();
    let start = starts
        .iter()
        .rev()
        .nth(LEAD.saturating_sub(1))
        .copied()
        .unwrap_or(0);
    let lead = if start > 0 { ELLIPSIS } else { "" };
    let shift = |n: usize| n + lead.chars().count() - start;
    let begun: Vec<char> = lead
        .chars()
        .chain(chars[start..].iter().copied())
        .collect();
    let kept = |n: usize| {
        let kept: String = begun[..n].iter().collect();
        kept.trim_end().to_owned()
    };
    let cut = |n: usize| format!("{}{ELLIPSIS}", kept(n));
    let whole: String = begun.iter().collect();
    let (shown, visible) = match widget::measure(&whole, kind) <= room {
        true => (whole, begun.len()),
        false => {
            let lengths: Vec<usize> = (0..begun.len()).collect();
            let fits = lengths
                .partition_point(|&n| widget::measure(&cut(n), kind) <= room)
                .saturating_sub(1);
            (cut(fits), kept(fits).chars().count())
        },
    };
    let marks = marks
        .iter()
        .filter(|mark| mark.start >= start)
        .map(|mark| shift(mark.start)..shift(mark.end))
        .filter(|mark| mark.end <= visible)
        .collect();
    (shown, marks)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::token::BODY;

    #[test]
    fn a_snippet_too_long_shows_its_match_and_underlines_only_what_shows() {
        let short = "the outer measure";
        let outer = [Range { start: 4, end: 9 }];
        let (shown, marks) = window((short, &outer), 1000, BODY);
        assert_eq!(
            (shown.as_str(), marks),
            (short, outer.to_vec()),
            "whole"
        );
        let long = "Cover the set with countably many intervals and add up \
                    their lengths, and the outer measure is the least total";
        let at = long.find("outer").unwrap();
        let mark = at..at + 5;
        let (shown, marks) = window((long, &[mark]), 600, BODY);
        assert!(shown.starts_with('…'), "{shown}");
        assert!(widget::measure(&shown, BODY) <= 600, "{shown}");
        let words: String = shown
            .chars()
            .skip(marks[0].start)
            .take(5)
            .collect();
        assert_eq!(words, "outer", "the mark moved with the text");
        let late = long.len() - 5..long.len();
        let (_, marks) = window((long, &[0..5, late]), 600, BODY);
        let first = [Range { start: 0, end: 5 }];
        assert_eq!(marks, first, "a mark past the cut not underlined");
    }
}
