//! # Preview Module
//!
//! A note's thumbnail: its first screen, drawn small with smooth strokes on
//! a transparent ground, so the thumbnail's own page shows under it.

use tiny_skia::Color;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::Stroke;
use tiny_skia::Transform;

use crate::canvas::ink;
use crate::canvas::ink::Shape;
use crate::canvas::note::Note;
use crate::ui::scene::Picture;
use crate::ui::widget::PREVIEW;

/* CONSTANTS */

/* IMPLEMENTATIONS */

/// The preview of `note`, whose first screen is `screen` pixels wide.
pub(crate) fn preview(note: &Note, screen: i32) -> Option<Picture> {
    let (w, h) = PREVIEW;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let scale = w as f32 / screen as f32;
    let at = Transform::from_scale(scale, scale);
    note.shapes()
        .filter(|shape| ink::under(shape.paint))
        .chain(
            note.shapes()
                .filter(|s| !ink::under(s.paint)),
        )
        .for_each(|shape| draw(&mut pixmap, shape, scale, at));
    Some(Picture::new(pixmap))
}

/* Utilities for preview */

fn draw(pixmap: &mut Pixmap, shape: &Shape, scale: f32, at: Transform) {
    let mut builder = PathBuilder::new();
    let points = shape.dots.iter().map(|(p, _)| p);
    points
        .clone()
        .take(1)
        .for_each(|p| builder.move_to(p.x as f32, p.y as f32));
    points.for_each(|p| builder.line_to(p.x as f32, p.y as f32));
    let Some(path) = builder.finish() else {
        return;
    };
    let total: i32 = shape
        .dots
        .iter()
        .map(|(_, r)| r)
        .sum();
    let mean = total as f32 / shape.dots.len().max(1) as f32;
    let stroke = Stroke {
        width: (2.0 * mean).max(1.0 / scale),
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    let [b, g, r, _] = ink::rgb(shape.paint).to_le_bytes();
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(r, g, b, 255));
    paint.anti_alias = true;
    pixmap.stroke_path(&path, &paint, &stroke, at, None);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::canvas::ink::Color;
    use crate::canvas::ink::Ink;
    use crate::canvas::ink::Mark;
    use crate::canvas::ink::Width;
    use crate::canvas::viewport::Viewport;
    use crate::ui::geom::Point;

    #[test]
    fn previews_show_ink_small_and_nothing_else() {
        let mut note = Note::default();
        let mut ink = Ink::new(
            Mark::ink(Width::Medium, Color::Black),
            Viewport::default(),
        );
        ink.push(Point::new(0, 1000), 4096);
        ink.push(Point::new(1600, 1000), 4096);
        note.add(ink.glyph().unwrap());
        let picture = preview(&note, 1620).unwrap();
        let pixmap = picture.pixmap();
        let at = |x: u32, y: u32| pixmap.pixel(x, y).unwrap().alpha();
        assert!(at(170, 213) > 0);
        assert_eq!(at(170, 100), 0);
    }
}
