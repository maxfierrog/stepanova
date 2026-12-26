//! # List Module
//!
//! What of a list shows where not all of it fits. One that scrolls keeps how
//! many of its rows are above, and one that turns, its page; both are held
//! within what the list has as it is shown, so that rows that go, a keyboard
//! put away or a turned screen leave neither blank room nor a drag that does
//! nothing.

/* CONSTANTS */

/// How far a finger goes up or down at the least to scroll a list.
const LEAST: i32 = 24;

/* API STRUCTURES */

/// How many rows a list is scrolled past.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll(usize);

/* IMPLEMENTATIONS */

impl Scroll {
    /// Past the `rows` first.
    pub fn past(rows: usize) -> Self {
        Self(rows)
    }

    /// The first row that shows, `last` being the first of the last
    /// screenful.
    pub fn first(self, last: usize) -> usize {
        self.0.min(last)
    }

    /// Scrolls from what shows by a drag of `dy` pixels down over rows of
    /// `height`, no further than `last`. Returns whether it moved.
    pub fn drag(&mut self, (dy, height): (i32, i32), last: usize) -> bool {
        let before = self.first(last);
        let rows = rows(dy, height) as isize;
        *self = Self(
            before
                .saturating_add_signed(rows)
                .min(last),
        );
        self.0 != before
    }
}

/// The rows of `height` pixels a drag of `dy` pixels down scrolls a list:
/// as many as it nearly covers, at least one, down the list if it went up.
pub fn rows(dy: i32, height: i32) -> i32 {
    if dy.abs() < LEAST {
        return 0;
    }
    let rows = ((dy.abs() + height / 2) / height).max(1);
    if dy < 0 { rows } else { -rows }
}

/// The row a drag of `dy` pixels down leads to from row `first` of those as
/// tall as `heights`: past as many as it nearly covers, at least one, down the
/// list if it went up.
pub fn past(heights: &[i32], first: usize, dy: i32) -> usize {
    if dy.abs() < LEAST {
        return first;
    }
    let (above, below) = heights.split_at(first.min(heights.len()));
    let covered = |rows: &mut dyn Iterator<Item = &i32>| {
        rows.scan(dy.abs(), |left, height| {
            let nearly = *left >= height / 2;
            *left -= height;
            nearly.then_some(())
        })
        .count()
        .max(1)
    };
    match dy < 0 {
        true => first + covered(&mut below.iter()),
        false => first.saturating_sub(covered(&mut above.iter().rev())),
    }
}

/// The first of the last screenful of rows as tall as `heights`, in `room`
/// pixels: a list always shows one.
pub fn last(heights: &[i32], room: i32) -> usize {
    let fits = heights
        .iter()
        .rev()
        .scan(room, |left, height| {
            *left -= height;
            (*left >= 0).then_some(())
        })
        .count();
    heights
        .len()
        .saturating_sub(fits.max(1))
}

/// Page `page` of `rows`, `fits` to each, or the last there is; and which it
/// is, from 0, of how many.
pub fn page<T>(rows: &[T], fits: usize, page: usize) -> (&[T], (usize, usize)) {
    let fits = fits.max(1);
    let pages = rows.len().div_ceil(fits).max(1);
    let page = page.min(pages - 1);
    let shown = rows.chunks(fits).nth(page);
    (shown.unwrap_or_default(), (page, pages))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_drag_straight_across_scrolls_nothing() {
        [-LEAST + 1, 0, LEAST - 1]
            .into_iter()
            .for_each(|dy| assert_eq!(rows(dy, 60), 0, "{dy}"));
        assert_eq!([rows(-LEAST, 60), rows(LEAST, 60)], [1, -1]);
    }

    #[test]
    fn a_drag_goes_on_from_what_shows_whatever_the_list_has_become() {
        let mut scroll = Scroll::past(9);
        assert_eq!(scroll.first(4), 4, "the last screenful");
        assert!(scroll.drag((60, 100), 4), "back by one, at once");
        assert_eq!(scroll.first(4), 3);
        assert!(scroll.drag((-250, 100), 4));
        assert_eq!(scroll.first(4), 4, "no further than the last");
        assert!(!scroll.drag((-100, 100), 4));
        assert!(scroll.drag((900, 100), 4));
        assert_eq!(scroll.first(4), 0);
    }

    #[test]
    fn the_last_screenful_fills_the_room_and_a_page_is_one_there_is() {
        assert_eq!(last(&[80, 64, 64, 80], 210), 1);
        assert_eq!(last(&[80, 300], 210), 1, "one shows, cut off");
        assert_eq!(last(&[80, 64], 210), 0);
        assert_eq!(last(&[], 210), 0);
        assert_eq!(page(&[1, 2, 3], 2, 7), (&[3][..], (1, 2)));
        assert_eq!(page::<u8>(&[], 0, 7), (&[][..], (0, 1)));
    }
}
