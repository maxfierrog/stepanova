//! # Preview Module
//!
//! A document's thumbnail. A note's is its first screen, drawn small with
//! smooth strokes on a transparent ground, so the thumbnail's own page
//! shows under it; a PDF's is its first page, with what is written on it.

use stepanova_core::geom;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use tiny_skia::BlendMode;
use tiny_skia::Color;
use tiny_skia::FilterQuality;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::Transform;

use crate::canvas::note::Note;
use crate::reader::pdf::Book;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::ink;
use crate::ui::ink::Shape;
use crate::ui::scene::Picture;
use crate::ui::viewport::Viewport;
use crate::ui::widget::PREVIEW;

/* CONSTANTS */

const SPAN: i32 = 1380;

/* IMPLEMENTATIONS */

/// The preview of `note`: its screen at `view`, `screen` pixels wide, its
/// rasters under its ink.
pub(crate) fn preview(
    note: &Note,
    view: Viewport,
    screen: i32,
) -> Option<Picture> {
    let (w, h) = PREVIEW;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let scale = w as f32 / screen as f32;
    let at = Transform::from_scale(scale, scale);
    note.rasters(&view)
        .into_iter()
        .filter_map(|(png, area)| Some((note.image(&png)?, area)))
        .for_each(|(image, area)| {
            let (x, y, _, _) = area.bounds().unwrap_or_default();
            let (w, h) = area.size();
            let fit = at
                .pre_translate(x as f32, y as f32)
                .pre_scale(
                    w as f32 / image.width() as f32,
                    h as f32 / image.height() as f32,
                );
            let paint = PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            };
            pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, fit, None);
        });
    let shapes = note.shapes_at(view);
    let shapes: Vec<&Shape> = shapes.iter().collect();
    layers(&mut pixmap, &shapes, scale, at);
    Some(Picture::new(pixmap))
}

/// The preview of a PDF, `book`, written on in `doc`: page `page` with its
/// ink, as wide as the thumbnail.
pub(crate) fn cover(book: &Book, doc: &Doc, page: usize) -> Option<Picture> {
    let (w, h) = PREVIEW;
    let (width, _) = *book.sizes().get(page)?;
    let scale = w as f32 * 65_536.0 / width.0 as f32;
    let raster = book.render(page, scale, (0, 0, w, h), (0.0, 0.0))?;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let sheet = raster.sheet()?;
    let paint = PixmapPaint::default();
    pixmap.draw_pixmap(
        0,
        0,
        sheet.as_ref(),
        &paint,
        Transform::identity(),
        None,
    );
    strokes(&mut pixmap, doc, page, width);
    Some(Picture::new(pixmap))
}

/// The miniature of `entry`, a portal: what it holds, over `under`, the
/// image its raster shows if it has one, fitted into a box of `size` pixels
/// and centred in it.
pub(crate) fn miniature(
    entry: &Tree,
    size: (i32, i32),
    under: Option<&Pixmap>,
) -> Option<Picture> {
    let view = Viewport::default();
    let held: Vec<&Body> = entry
        .kids
        .iter()
        .flat_map(|kid| match kid.body {
            Body::Snap => kid.kids.iter().collect(),
            _ => vec![kid],
        })
        .map(|tree| &tree.body)
        .collect();
    let shapes: Vec<Shape> = held
        .iter()
        .filter_map(|body| Shape::glyph(body, &view))
        .collect();
    let raster = held
        .iter()
        .find_map(|body| match body {
            Body::Raster(raster) => Some(*raster),
            _ => None,
        });
    let image = raster
        .zip(under)
        .map(|(raster, image)| {
            let corner = geom::Point::new(raster.width, raster.height);
            let end = view.px(corner);
            (Area::new(0, 0, end.x - 1, end.y - 1), image)
        });
    let bounds = shapes
        .iter()
        .map(|shape| shape.bounds)
        .chain(image.map(|(area, _)| area))
        .fold(Area::default(), Area::join);
    let (x0, y0, x1, y1) = bounds.bounds()?;
    let (w, h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let scale = (size.0 as f32 / w).min(size.1 as f32 / h);
    let dx = (size.0 as f32 - w * scale) / 2.0 - x0 as f32 * scale;
    let dy = (size.1 as f32 - h * scale) / 2.0 - y0 as f32 * scale;
    let at = Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    let mut pixmap = Pixmap::new(size.0 as u32, size.1 as u32)?;
    if let Some((area, image)) = image {
        let (aw, ah) = area.size();
        let sx = aw as f32 / image.width() as f32;
        let sy = ah as f32 / image.height() as f32;
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        let fit = at.pre_scale(sx, sy);
        pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, fit, None);
    }
    let shapes: Vec<&Shape> = shapes.iter().collect();
    layers(&mut pixmap, &shapes, scale, at);
    Some(Picture::new(pixmap))
}

/// `sheet` drawn `size` pixels across and down, as panel pixels, row by
/// row.
pub(crate) fn fitted(sheet: &Pixmap, size: (i32, i32)) -> Option<Vec<u32>> {
    let (w, h) = (size.0.max(1) as u32, size.1.max(1) as u32);
    let mut out = Pixmap::new(w, h)?;
    let scale = (
        w as f32 / sheet.width() as f32,
        h as f32 / sheet.height() as f32,
    );
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let at = Transform::from_scale(scale.0, scale.1);
    out.draw_pixmap(0, 0, sheet.as_ref(), &paint, at, None);
    let pixels = out
        .pixels()
        .iter()
        .map(|p| {
            let c = p.demultiply();
            u32::from_le_bytes([c.blue(), c.green(), c.red(), 0xff])
        })
        .collect();
    Some(pixels)
}

/* Utilities for preview */

/// Draws `shapes`, highlights under the rest, at `scale`.
fn layers(pixmap: &mut Pixmap, shapes: &[&Shape], scale: f32, at: Transform) {
    let under = shapes
        .iter()
        .filter(|s| ink::under(s.paint));
    let over = shapes
        .iter()
        .filter(|s| !ink::under(s.paint));
    under
        .chain(over)
        .for_each(|shape| draw(pixmap, shape, scale, at));
}

/// Draws the strokes on a PDF's page `page`, `width` sp wide, at the
/// thumbnail's width.
fn strokes(pixmap: &mut Pixmap, doc: &Doc, page: usize, width: Sp) {
    let view = Viewport::fit(width, SPAN, Point::new(0, 0));
    let scale = PREVIEW.0 as f32 / view.length(width).max(1) as f32;
    let shapes: Vec<Shape> = doc
        .kids(GlyphID::page(page as u32))
        .iter()
        .filter_map(|id| Shape::glyph(doc.body(*id)?, &view))
        .collect();
    let shapes: Vec<&Shape> = shapes.iter().collect();
    layers(
        pixmap,
        &shapes,
        scale,
        Transform::from_scale(scale, scale),
    );
}

fn draw(pixmap: &mut Pixmap, shape: &Shape, scale: f32, at: Transform) {
    let mut builder = PathBuilder::new();
    let starts = |n: usize| n == 0 || (shape.apart && n.is_multiple_of(2));
    shape
        .dots
        .iter()
        .enumerate()
        .for_each(|(n, (p, _))| {
            let (x, y) = (p.x as f32, p.y as f32);
            if starts(n) {
                builder.move_to(x, y);
            }
            builder.line_to(x, y);
        });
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
    if ink::under(shape.paint) {
        paint.blend_mode = BlendMode::Darken;
    }
    pixmap.stroke_path(&path, &paint, &stroke, at, None);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;
    use crate::ui::ink::Color;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;
    use crate::ui::viewport::Viewport;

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
        let picture = preview(&note, note.view(), 1620).unwrap();
        let pixmap = picture.pixmap();
        let at = |x: u32, y: u32| pixmap.pixel(x, y).unwrap().alpha();
        assert!(at(170, 213) > 0);
        assert_eq!(at(170, 100), 0);
    }
}
