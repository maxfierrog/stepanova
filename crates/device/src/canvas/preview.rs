//! # Preview Module
//!
//! A document's thumbnail. A note's is its first screen, drawn small with
//! smooth strokes on a transparent ground, so the thumbnail's own page
//! shows under it; a PDF's is its first page, with what is written on it;
//! an EPUB's its cover, or its title set in the middle if it has none;
//! an AI session's is its first screen as painted, ground and all, shrunk.

use stepanova_core::capture;
use stepanova_core::geom;
use stepanova_core::geom::Place;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::Hash;
use stepanova_core::portal::Form;
use stepanova_draw::sheet::Printed;
use stepanova_pdf::book::Book;
use stepanova_ui::book::tome::Tome;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::ink::Shape;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Picture;
use stepanova_ui::text::Face;
use stepanova_ui::text::Line;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::widget::PREVIEW;
use tiny_skia::BlendMode;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::FilterQuality;
use tiny_skia::IntSize;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Mask;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::Transform;

use std::collections::HashMap;
use std::iter;

use crate::canvas::note::Layer;
use crate::canvas::note::Note;
use crate::canvas::session::Turns;
use crate::ports::Ports;

/* CONSTANTS */

const SPAN: i32 = 1380;
/// The sizes of the title and the author on a cover made for a book, in
/// pixels to the em, and how far apart their lines are, in ems.
const TITLE: f32 = 27.0;
const AUTHOR: f32 = 19.0;
const LEADING: f32 = 1.25;
/// The room beside them.
const BESIDE: f32 = 28.0;
/// How small a quotation may be drawn and its first words still be read.
const LEGIBLE: f32 = 0.42;
/// The zooms an image of a part of a document is taken at, if it may, and at
/// the least.
const CLOSE: u32 = 200;
const FAR: u32 = 25;
/// How many pixels it may have.
const MOST: i64 = 12_000_000;

/* TYPE ALIASES */

/// Decoded images, by the PNG each is.
pub(crate) type Images = HashMap<Hash, Pixmap>;

/* IMPLEMENTATIONS */

/// The preview of `note`: its screen at `view`, `screen` pixels wide, what
/// is `printed` on its paper under its rasters, and those under its ink.
pub(crate) fn preview(
    note: &Note,
    (view, printed): (Viewport, &Printed),
    screen: i32,
) -> Option<Picture> {
    let (w, h) = PREVIEW;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let scale = w as f32 / screen as f32;
    let at = Transform::from_scale(scale, scale);
    printed.paint(&mut pixmap.as_mut(), view.points(at));
    show(&mut pixmap, note, &view, (at, scale));
    Some(Picture::new(pixmap))
}

/// The preview of a session, its turns `turns` and its writing `note`, as
/// `note`'s view shows them on a screen `wide` pixels wide: painted as the
/// desk paints a session, ground and all, as far down as the thumbnail
/// goes, and shrunk.
pub(crate) fn session(
    turns: &Turns,
    note: &Note,
    wide: i32,
) -> Option<Picture> {
    let size = (wide, wide * PREVIEW.1 / PREVIEW.0);
    let area = Area::sized(0, 0, size.0, size.1);
    let mut strip = Strip::new(area, Class::Page);
    turns.paint(&note.view(), &mut strip);
    note.paint(&mut strip.pixels());
    shrunk(&strip.pixels, size)
}

/// A screen painted as `pixels`, opaque RGB32 values row by row, `size`
/// pixels wide and tall.
pub(crate) fn screen(pixels: &[u32], size: (i32, i32)) -> Option<Pixmap> {
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|px| {
            let [_, r, g, b] = px.to_be_bytes();
            [r, g, b, 255]
        })
        .collect();
    let screen = IntSize::from_wh(size.0 as u32, size.1 as u32)?;
    Pixmap::from_vec(bytes, screen)
}

/// What an image of just `region` of a document, in its space, is seen from,
/// and its size: as close as `view`, or closer, unless it is large; nothing
/// if it is too large from however far.
pub(crate) fn around(
    region: geom::Rect,
    view: Viewport,
) -> Option<(Viewport, (i32, i32))> {
    let (from, to) = (region.min, region.max);
    let zoom = view.zoom().max(CLOSE);
    iter::successors(Some(zoom), |zoom| Some(zoom / 2))
        .take_while(|zoom| *zoom >= FAR)
        .map(|zoom| {
            let view = view.zoomed(zoom, 0);
            let wide = view.length(to.x - from.x).max(1);
            let tall = view.length(to.y - from.y).max(1);
            (view.top(from.y, 0).left(from.x, 0), (wide, tall))
        })
        .find(|(_, (w, h))| i64::from(*w) * i64::from(*h) <= MOST)
}

/// The images the rasters of `tree` show, from the store.
pub(crate) fn images(tree: &Tree, ports: &Ports) -> Images {
    tree.files()
        .into_iter()
        .filter_map(|png| {
            let map = ports.media(png)?;
            Some((png, Pixmap::decode_png(map.as_ref()).ok()?))
        })
        .collect()
}

/// The preview of a screen painted as `pixels`, `size` pixels wide and
/// tall, as [`screen`] has it, shrunk to the thumbnail's width.
fn shrunk(pixels: &[u32], size: (i32, i32)) -> Option<Picture> {
    let screen = screen(pixels, size)?;
    let (w, h) = PREVIEW;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let scale = w as f32 / size.0 as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    let at = Transform::from_scale(scale, scale);
    pixmap.draw_pixmap(0, 0, screen.as_ref(), &paint, at, None);
    Some(Picture::new(pixmap))
}

/// The preview of a PDF, `book`, written on in `note`: page `page` with
/// what is on it, as wide as the thumbnail.
pub(crate) fn cover(book: &Book, note: &Note, page: usize) -> Option<Picture> {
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
    let id = GlyphID::page(page as u32);
    let corner = note
        .layout()
        .and_then(|layout| layout.offset(id))
        .unwrap_or_default();
    let view = Viewport::fit(width, SPAN, Point::new(0, 0)).within(-corner);
    let scale = w as f32 / view.length(width).max(1) as f32;
    let at = Transform::from_scale(scale, scale);
    lay(
        &mut pixmap,
        note,
        &note.upon(id, &view),
        (at, scale),
    );
    Some(Picture::new(pixmap))
}

/// The preview of an EPUB, `tome`: its cover, all of it, as large as it
/// can be on white, or, if it has none, its title and author. It never
/// changes, so it is drawn once.
pub(crate) fn jacket(tome: &Tome) -> Option<Picture> {
    tome.jacket(bound)
}

/// Draws the preview of `tome`.
fn bound(tome: &Tome) -> Option<Picture> {
    let (w, h) = PREVIEW;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    pixmap.fill(Color::WHITE);
    let Some(cover) = tome.cover() else {
        titled(&mut pixmap, tome.named());
        return Some(Picture::new(pixmap));
    };
    let (wide, tall) = (cover.width() as f32, cover.height() as f32);
    let scale = (w as f32 / wide).min(h as f32 / tall);
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    let at = Transform::from_row(
        scale,
        0.0,
        0.0,
        scale,
        (w as f32 - wide * scale) / 2.0,
        (h as f32 - tall * scale) / 2.0,
    );
    pixmap.draw_pixmap(0, 0, cover.as_ref(), &paint, at, None);
    Some(Picture::new(pixmap))
}

/// Sets `title` on `pixmap`, in the middle, over `author`.
fn titled(pixmap: &mut Pixmap, (title, author): (String, String)) {
    let (wide, tall) = (pixmap.width() as f32, pixmap.height() as f32);
    let lines: Vec<(String, f32)> = [(title, TITLE), (author, AUTHOR)]
        .into_iter()
        .flat_map(|(said, size)| {
            wrapped(&said, size, wide - 2.0 * BESIDE)
                .into_iter()
                .map(move |line| (line, size))
        })
        .collect();
    let black = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    lines
        .into_iter()
        .fold(0.3 * tall, |y, (said, size)| {
            let line = Line::set(Face::Serif, &said, size, 400.0);
            let at = Transform::from_translate((wide - line.width) / 2.0, y);
            if let Some(path) = line.path {
                pixmap.fill_path(&path, &black, FillRule::Winding, at, None);
            }
            y + size * LEADING
        });
}

/// `said` in lines no wider than `room`, at `size` pixels to the em, as
/// long as its words let them be.
fn wrapped(said: &str, size: f32, room: f32) -> Vec<String> {
    let fits =
        |line: &str| Line::measure(Face::Serif, line, size, 400.0) <= room;
    said.split_whitespace()
        .fold(Vec::new(), |mut lines, word| {
            let longer = lines
                .last()
                .map(|line| format!("{line} {word}"))
                .filter(|line| fits(line));
            match (longer, lines.last_mut()) {
                (Some(longer), Some(line)) => *line = longer,
                _ => lines.push(word.to_owned()),
            }
            lines
        })
}

/// The miniature of `entry`, a portal: what it holds, as a note would show
/// it, its rasters by their `images`, fitted into a box of `size` pixels
/// and centred in it; of a quotation, how it starts, large enough to read.
pub(crate) fn miniature(
    entry: &Tree,
    size: (i32, i32),
    images: &Images,
) -> Option<Picture> {
    let doc = Doc::new(Body::Canvas);
    let edit = capture::paste(&doc, GlyphID::ROOT, 0, entry, Place::IDENTITY);
    let mut doc = doc;
    doc.apply(&edit).ok()?;
    let mut note = Note::open(doc, None);
    images
        .iter()
        .for_each(|(png, image)| note.adopt(*png, Some(image.clone())));
    let view = Viewport::default();
    let bounds = note
        .seen(&view)
        .iter()
        .map(Layer::area)
        .fold(Area::default(), Area::join);
    let (x0, y0, x1, y1) = bounds.bounds()?;
    let (w, h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let quoted = entry
        .body
        .portal()
        .is_some_and(|portal| portal.form == Form::Passage);
    let least = if quoted { LEGIBLE } else { 0.0 };
    let scale = (size.0 as f32 / w)
        .min(size.1 as f32 / h)
        .max(least);
    let beside =
        |room: i32, long: f32| ((room as f32 - long * scale) / 2.0).max(0.0);
    let dx = beside(size.0, w) - x0 as f32 * scale;
    let dy = beside(size.1, h) - y0 as f32 * scale;
    let at = Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    let mut pixmap = Pixmap::new(size.0 as u32, size.1 as u32)?;
    show(&mut pixmap, &note, &view, (at, scale));
    Some(Picture::new(pixmap))
}

/// Draws `note` as seen from `view` onto `pixmap` through `at`, which
/// takes panel pixels to the pixmap's at `scale`: its ink, and its rasters'
/// images that it has, cut to their masks.
pub(super) fn show(
    pixmap: &mut Pixmap,
    note: &Note,
    view: &Viewport,
    through: (Transform, f32),
) {
    lay(pixmap, note, &note.seen(view), through);
}

/// Draws `layers` of `note` onto `pixmap`, as [`show`] does: those that show.
fn lay(
    pixmap: &mut Pixmap,
    note: &Note,
    layers: &[Layer],
    (at, scale): (Transform, f32),
) {
    let thin = (1.0 / scale).ceil() as i32 + 1;
    let far = |end: u32, by: f32| ((end as f32 - by) / scale) as i32;
    let shown = Area::new(
        far(0, at.tx) - thin,
        far(0, at.ty) - thin,
        far(pixmap.width(), at.tx) + thin,
        far(pixmap.height(), at.ty) + thin,
    );
    layers
        .iter()
        .filter(|layer| layer.area().meets(shown))
        .for_each(|layer| match layer {
            Layer::Ink(shape) => draw(pixmap, shape, scale, at),
            Layer::Image(sunk) => {
                let Some(image) = note.image(&sunk.raster.png) else {
                    return;
                };
                let (x, y, _, _) = sunk
                    .area
                    .bounds()
                    .unwrap_or_default();
                let (w, h) = sunk.area.size();
                let fit = at
                    .pre_translate(x as f32, y as f32)
                    .pre_scale(
                        w as f32 / image.width() as f32,
                        h as f32 / image.height() as f32,
                    );
                let cut = (&sunk.raster, sunk.mask.as_ref());
                spread(pixmap, image, cut, fit);
            },
        });
}

/// The pixels of `window` of `sheet`, the image of `raster`, scaled to a
/// `size` area and cut to `mask`, in the raster's space, if there is one;
/// the window is in the area's own pixels. Nothing if the window is empty.
pub(crate) fn fitted(
    sheet: &Pixmap,
    (size, window): ((i32, i32), Area),
    (raster, mask): (&Raster, Option<&geom::Shape>),
) -> Option<Vec<u32>> {
    let (x, y, _, _) = window.bounds()?;
    let (w, h) = window.size();
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let at = Transform::from_scale(
        size.0.max(1) as f32 / sheet.width() as f32,
        size.1.max(1) as f32 / sheet.height() as f32,
    )
    .post_translate(-x as f32, -y as f32);
    spread(&mut out, sheet, (raster, mask), at);
    let pixels = out
        .pixels()
        .iter()
        .map(|p| {
            let c = p.demultiply();
            u32::from_le_bytes([c.blue(), c.green(), c.red(), c.alpha()])
        })
        .collect();
    Some(pixels)
}

/// Draws `image`, the image of `raster`, onto `pixmap` through `at`, which
/// takes the image's pixels to the pixmap's, cut to `mask`, in the
/// raster's space, if there is one.
fn spread(
    pixmap: &mut Pixmap,
    image: &Pixmap,
    (raster, mask): (&Raster, Option<&geom::Shape>),
    at: Transform,
) {
    let size = (pixmap.width(), pixmap.height());
    let clip = mask.and_then(|mask| cut(mask, raster, image, size, at));
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, at, clip.as_ref());
}

/// The mask that cuts `sheet`, the image of `raster`, drawn on a `size`
/// pixmap through `at`, to `shape`, in the raster's space.
fn cut(
    shape: &geom::Shape,
    raster: &Raster,
    sheet: &Pixmap,
    size: (u32, u32),
    at: Transform,
) -> Option<Mask> {
    let sx = sheet.width() as f32 / raster.width.0.max(1) as f32;
    let sy = sheet.height() as f32 / raster.height.0.max(1) as f32;
    let point = |p: &geom::Point| (p.x.0 as f32 * sx, p.y.0 as f32 * sy);
    let corners = match shape {
        geom::Shape::Lasso(points) => points.iter().map(point).collect(),
        geom::Shape::Rect(rect) => {
            let (a, b) = (point(&rect.min), point(&rect.max));
            vec![a, (b.0, a.1), b, (a.0, b.1)]
        },
    };
    let mut path = PathBuilder::new();
    corners
        .iter()
        .enumerate()
        .for_each(|(n, (x, y))| match n {
            0 => path.move_to(*x, *y),
            _ => path.line_to(*x, *y),
        });
    path.close();
    let path = path.finish()?;
    let mut mask = Mask::new(size.0, size.1)?;
    mask.fill_path(&path, FillRule::Winding, true, at);
    Some(mask)
}

/* Utilities for preview */

/// Draws `shapes`, highlights under the rest, at `scale`.
fn layers(pixmap: &mut Pixmap, shapes: &[&Shape], scale: f32, at: Transform) {
    let under = shapes
        .iter()
        .filter(|s| s.paint.under());
    let over = shapes
        .iter()
        .filter(|s| !s.paint.under());
    under
        .chain(over)
        .for_each(|shape| draw(pixmap, shape, scale, at));
}

/// Lays the highlights on page `page` of `doc` on `image`, which shows
/// `region` of that page.
pub(crate) fn highlight(
    image: &mut Pixmap,
    doc: &Doc,
    page: GlyphID,
    region: geom::Rect,
) {
    let view = Viewport::default();
    let from = view.px(region.min);
    let wide = view.length(region.max.x - region.min.x);
    let scale = image.width() as f32 / wide.max(1) as f32;
    let shapes: Vec<Shape> = doc
        .kids(page)
        .iter()
        .filter_map(|id| Shape::glyph(doc.body(*id)?, &view))
        .filter(|shape| shape.apart)
        .collect();
    let shapes: Vec<&Shape> = shapes.iter().collect();
    let at = Transform::from_translate(-from.x as f32, -from.y as f32)
        .post_scale(scale, scale);
    layers(image, &shapes, scale, at);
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
    let [b, g, r, _] = shape.paint.shown().to_le_bytes();
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(r, g, b, 255));
    paint.anti_alias = true;
    if shape.paint.under() {
        paint.blend_mode = BlendMode::Darken;
    }
    pixmap.stroke_path(&path, &paint, &stroke, at, None);
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::color::Color as Shade;
    use stepanova_core::hash::Hash;
    use stepanova_epub::pack;
    use stepanova_pdf::book::Bytes;
    use stepanova_ui::geom::Point;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use stepanova_ui::viewport::Viewport;

    #[test]
    fn previews_show_ink_small_and_nothing_else() {
        let mut note = Note::default();
        [
            (0, 1600, 1000),
            (1616, 5000, 500),
            (2000, 5000, 100),
        ]
        .into_iter()
        .for_each(|(from, to, y)| {
            let mark = Mark::ink(Width::Medium, Shade::Black);
            let mut ink = Ink::new(mark, Viewport::default());
            ink.push(Point::new(from, y), 4096);
            ink.push(Point::new(to, y), 4096);
            note.add(ink.glyph().unwrap());
        });
        let blank = Printed::default();
        let picture = preview(&note, (note.view(), &blank), 1620).unwrap();
        let pixmap = picture.pixmap();
        let at = |x: u32, y: u32| pixmap.pixel(x, y).unwrap().alpha();
        assert!(at(155, 194) > 0);
        assert!(
            at(PREVIEW.0 as u32 - 1, 97) > 0,
            "what is cut off"
        );
        assert_eq!(at(170, 100), 0);
    }

    #[test]
    fn an_epub_shows_all_of_its_cover_or_else_its_title() {
        let shown = |extra: &[(&str, &[u8])]| {
            let bytes = pack::book(("A Book", "Ann"), &["<p>a</p>"], extra);
            let media = Hash::of(&bytes);
            let tome = Tome::open(Bytes::new(bytes), media).unwrap();
            jacket(&tome).unwrap()
        };
        let red = pack::png((200, 100), Color::from_rgba8(200, 0, 0, 255));
        let wide = shown(&[("cover.png", &red)]);
        let (w, h) = PREVIEW;
        let at = |picture: &Picture, x: i32, y: i32| {
            let image = picture.pixmap();
            let pixel = image
                .pixel(x as u32, y as u32)
                .unwrap();
            [pixel.red(), pixel.green()]
        };
        assert_eq!(
            at(&wide, 2, h / 2),
            [200, 0],
            "as wide as there is"
        );
        assert_eq!(at(&wide, w / 2, 2), [255, 255], "white above it");
        let titled = shown(&[]);
        let dark = titled
            .pixmap()
            .pixels()
            .iter()
            .filter(|pixel| pixel.red() < 100)
            .count();
        assert!(dark > 100, "its title is written: {dark}");
        assert_ne!(at(&titled, w / 2, h / 2), [200, 0]);
    }
}
