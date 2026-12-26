//! # Press Module
//!
//! A document's leaves as a PDF: words that can be selected and searched, ink
//! and drawings as lines and shapes, sharp however near they are seen,
//! pictures as they are kept, and the pages of a book as they came. What is
//! linked within the file can be followed in it.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use krilla::Document;
use krilla::action::Action;
use krilla::annotation::LinkAnnotation;
use krilla::annotation::Target as Way;
use krilla::blend::BlendMode;
use krilla::color::rgb::Color;
use krilla::destination::XyzDestination;
use krilla::geom::Path as Outline;
use krilla::geom::PathBuilder as Outliner;
use krilla::geom::Point;
use krilla::geom::Rect;
use krilla::geom::Size;
use krilla::geom::Transform as Shift;
use krilla::graphic::Graphic;
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::paint::FillRule as Rule;
use krilla::paint::LineCap;
use krilla::paint::LineJoin;
use krilla::paint::Stroke;
use krilla::paint::StrokeDash;
use krilla::pdf::PdfDocument;
use krilla::surface::Surface;
use krilla::text::Font;
use krilla::text::GlyphId;
use krilla::text::KrillaGlyph;
use krilla::text::Tag;
use stepanova_core::backdrop::Again;
use stepanova_core::geom::Point as PagePoint;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Raster;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::path::Path as Target;
use stepanova_draw::drawing::Drawing;
use stepanova_ui::leaf::Leaves;
use stepanova_ui::print::Bounds;
use stepanova_ui::print::Ink;
use stepanova_ui::print::Mark;
use stepanova_ui::print::Printed;
use stepanova_ui::text::Face;
use stepanova_ui::text::Run;
use tiny_skia::FillRule;
use tiny_skia::Mask;
use tiny_skia::Path;
use tiny_skia::PathSegment;
use tiny_skia::Pixmap;
use tiny_skia::Transform;

use crate::ink::clip;

/* CONSTANTS */

/// What the file says made it.
const MAKER: &str = "Stepanova";

/* TYPE ALIASES */

/// A face, and the bits of its size and weight.
type Key = (Face, u32, u32);

/* API STRUCTURES */

/// What a PDF is made from.
pub(crate) struct Source<'a> {
    /// The stored files the document names.
    pub(crate) file: &'a dyn Fn(Hash) -> Option<Vec<u8>>,
    /// The PDF it is written on, if it is a book.
    pub(crate) book: Option<PdfDocument>,
    pub(crate) leaves: &'a Leaves,
    pub(crate) card: &'a Card,
    pub(crate) id: DocID,
}

/* STRUCTURES */

/// What was set up to be drawn again.
struct Press<'a> {
    pictures: HashMap<(Hash, Option<Shape>), Option<Image>>,
    plates: HashMap<usize, Graphic>,
    fonts: HashMap<Key, Font>,
    source: &'a Source<'a>,
}

/* IMPLEMENTATIONS */

impl Source<'_> {
    /// The PDF, a page for each leaf.
    pub(crate) fn printed(&self) -> Result<Vec<u8>> {
        let mut press = Press {
            pictures: HashMap::new(),
            plates: HashMap::new(),
            fonts: HashMap::new(),
            source: self,
        };
        let mut document = Document::new();
        document.set_metadata(self.about());
        self.leaves
            .leaves
            .iter()
            .try_for_each(|leaf| {
                let size = leaf.size();
                let settings = PageSettings::from_wh(size.0, size.1)
                    .context("A page of it has no size.")?;
                let mut page = document.start_page_with(settings);
                let mut surface = page.surface();
                let shift = Shift::from_translate(-leaf.left, -leaf.top);
                surface.push_transform(&shift);
                self.on(leaf).for_each(|printed| {
                    press.print(printed, leaf, &mut surface);
                });
                surface.pop();
                surface.finish();
                self.on(leaf)
                    .filter_map(|printed| self.way(printed, leaf))
                    .for_each(|way| page.add_annotation(way.into()));
                page.finish();
                anyhow::Ok(())
            })?;
        document
            .finish()
            .map_err(|why| anyhow!("It cannot be a PDF: {why:?}"))
    }

    /// What the file says of itself.
    fn about(&self) -> Metadata {
        let Card { title, work, .. } = self.card;
        let about = Metadata::new()
            .creator(MAKER.into())
            .title(title.clone());
        match work.authors.is_empty() {
            false => about.authors(work.authors.clone()),
            true => about,
        }
    }

    /// What shows on `leaf`.
    fn on(&self, leaf: &Bounds) -> impl Iterator<Item = &Printed> {
        self.leaves
            .marks
            .iter()
            .map(|(_, printed)| printed)
            .filter(|printed| printed.area.meets(leaf))
    }

    /// The link `printed` is on `leaf`, if it leads to a place in the file.
    fn way(&self, printed: &Printed, leaf: &Bounds) -> Option<LinkAnnotation> {
        let Mark::Lead(to) = &printed.mark else {
            return None;
        };
        let place = self.place(to)?;
        let Bounds {
            right,
            foot,
            left,
            top,
        } = printed.area;
        let area = Rect::from_ltrb(
            left - leaf.left,
            top - leaf.top,
            right - leaf.left,
            foot - leaf.top,
        )?;
        let way = Action::Goto(place.into());
        Some(LinkAnnotation::new(area, Way::Action(way)))
    }

    /// Where in the file `to` is, if it is there.
    fn place(&self, to: &Target) -> Option<XyzDestination> {
        if to.doc != self.id {
            return None;
        }
        let spot = to
            .chain
            .iter()
            .rev()
            .find_map(|id| self.leaves.spot(*id))
            .or_else(|| self.leaves.leaves.first().copied())?;
        let within = |leaf: &Bounds| leaf.foot > spot.top;
        let n = self
            .leaves
            .leaves
            .iter()
            .position(within)?;
        let down = spot.top - self.leaves.leaves[n].top;
        let at = Point::from_xy(0.0, down.max(0.0));
        Some(XyzDestination::new(n, at))
    }
}

impl Press<'_> {
    /// Prints `printed` on `surface`, whose points are the document's, as far
    /// as `leaf` has it.
    fn print(
        &mut self,
        printed: &Printed,
        leaf: &Bounds,
        surface: &mut Surface,
    ) {
        let at = shift(printed.at);
        match &printed.mark {
            Mark::Fill(path, rule, ink) => {
                fill(surface, *ink, *rule);
                if let Some(path) = outline(path, printed.at) {
                    drawn(surface, *ink, &path);
                }
            },
            Mark::Line(path, (width, dash), ink) => {
                let scale = printed.at.sx;
                surface.set_fill(None);
                surface.set_stroke(Some(line(*ink, *width, *dash, scale)));
                if let Some(path) = outline(path, printed.at) {
                    drawn(surface, *ink, &path);
                }
            },
            Mark::Words(runs, ink) => {
                fill(surface, *ink, FillRule::Winding);
                self.words(runs, printed.at, surface);
            },
            Mark::Plate(drawing, Again::Never) => {
                surface.push_transform(&at);
                let edge = drawing
                    .spills()
                    .then(|| around(drawing.size))
                    .flatten();
                if let Some(edge) = &edge {
                    surface.push_clip_path(edge, &Rule::NonZero);
                }
                plate(drawing, surface);
                if edge.is_some() {
                    surface.pop();
                }
                surface.pop();
            },
            Mark::Plate(drawing, again) => {
                self.paper(drawing, *again, leaf, surface);
            },
            Mark::Pixels(picture) => {
                let map = picture.pixmap();
                let size = (map.width() as f32, map.height() as f32);
                surface.push_transform(&at);
                laid(surface, image(map), size);
                surface.pop();
            },
            Mark::Raster(raster, mask) => {
                let (wide, tall) = printed.area.size();
                let from = printed.area;
                let place = Shift::from_translate(from.left, from.top);
                if let Some(image) = self.picture(raster, mask.as_ref()) {
                    surface.push_transform(&place);
                    laid(surface, image, (wide, tall));
                    surface.pop();
                }
            },
            Mark::Page(n) => {
                let from = printed.area;
                let size = from.size();
                let place = Shift::from_translate(from.left, from.top);
                let size = Size::from_wh(size.0, size.1);
                if let Some((book, size)) = self.source.book.as_ref().zip(size)
                {
                    surface.push_transform(&place);
                    surface.draw_pdf_page(book, size, *n);
                    surface.pop();
                }
            },
            Mark::Lead(_) => {},
        }
    }

    /// Prints `runs`, the pen starting at the start of the space `at` takes
    /// to the document.
    fn words(&mut self, runs: &[Run], at: Transform, surface: &mut Surface) {
        runs.iter().fold(0.0, |pen, run| {
            let glyphs: Vec<KrillaGlyph> = run
                .glyphs
                .iter()
                .zip(run.says())
                .map(|(cast, said)| KrillaGlyph {
                    x_advance: cast.advance / run.size,
                    glyph_id: GlyphId::new(cast.id),
                    text_range: said,
                    location: None,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                })
                .collect();
            let start = Point::from_xy(at.tx + pen * at.sx, at.ty);
            if let Some(font) = self.font(run) {
                surface.draw_glyphs(
                    start,
                    &glyphs,
                    font,
                    &run.text,
                    run.size * at.sx,
                    false,
                );
            }
            let along: f32 = run
                .glyphs
                .iter()
                .map(|cast| cast.advance)
                .sum();
            pen + along
        });
    }

    /// The font `run` is set in.
    fn font(&mut self, run: &Run) -> Option<Font> {
        let key = (run.face, run.size.to_bits(), run.weight.to_bits());
        if let Some(font) = self.fonts.get(&key) {
            return Some(font.clone());
        }
        let axes: Vec<(Tag, f32)> = run
            .face
            .axes(run.size, run.weight)
            .into_iter()
            .filter_map(|(name, at)| Some((Tag::try_from_str(name)?, at)))
            .collect();
        let font = Font::new_variable(run.face.file().into(), 0, &axes)?;
        self.fonts
            .insert(key, font.clone());
        Some(font)
    }

    /// Prints `drawing` as often as `again` says and `leaf` has room.
    fn paper(
        &mut self,
        drawing: &Arc<Drawing>,
        again: Again,
        leaf: &Bounds,
        surface: &mut Surface,
    ) {
        let one = self
            .plates
            .entry(Arc::as_ptr(drawing) as usize)
            .or_insert_with(|| {
                let mut builder = surface.stream_builder();
                let mut sheet = builder.surface();
                plate(drawing, &mut sheet);
                sheet.finish();
                Graphic::new(builder.finish(), false)
            })
            .clone();
        let (wide, tall) = drawing.size;
        let tiles = |from: f32, to: f32, size: f32| {
            (from / size).floor() as i32..(to / size).ceil() as i32
        };
        let rows = tiles(leaf.top, leaf.foot, tall);
        let (rows, columns) = match again {
            Again::Everywhere => (rows, tiles(leaf.left, leaf.right, wide)),
            Again::Below => (rows.start.max(0)..rows.end, 0..1),
            Again::Never => (0..1, 0..1),
        };
        rows.flat_map(|row| {
            columns
                .clone()
                .map(move |column| (column, row))
        })
        .for_each(|(column, row)| {
            let by = (column as f32 * wide, row as f32 * tall);
            surface.push_transform(&Shift::from_translate(by.0, by.1));
            surface.draw_graphic(one.clone());
            surface.pop();
        });
    }

    /// The picture `raster` is, clear where `mask` does not let it show, if
    /// it reads.
    fn picture(
        &mut self,
        raster: &Raster,
        mask: Option<&Shape>,
    ) -> Option<Image> {
        let key = (raster.png, mask.cloned());
        let file = self.source.file;
        self.pictures
            .entry(key)
            .or_insert_with(|| {
                let png = file(raster.png)?;
                let mut pixels = Pixmap::decode_png(&png).ok()?;
                if let Some(mask) = mask {
                    let shown = shown(raster, mask, &pixels)?;
                    pixels.apply_mask(&shown);
                }
                Some(image(&pixels))
            })
            .clone()
    }
}

/// Has what follows be filled with `ink`, as `rule` says.
fn fill(surface: &mut Surface, ink: Ink, rule: FillRule) {
    surface.set_stroke(None);
    surface.set_fill(Some(Fill {
        opacity: NormalizedF32::ONE,
        paint: color(ink).into(),
        rule: match rule {
            FillRule::EvenOdd => Rule::EvenOdd,
            FillRule::Winding => Rule::NonZero,
        },
    }));
}

/// A line of `ink` with round ends, `scale` times as wide as `width`, and
/// dashed so.
fn line(ink: Ink, width: f32, dash: Option<[f32; 2]>, scale: f32) -> Stroke {
    Stroke {
        dash: dash.map(|dash| StrokeDash {
            array: dash
                .iter()
                .map(|long| long * scale)
                .collect(),
            offset: 0.0,
        }),
        opacity: NormalizedF32::ONE,
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        paint: color(ink).into(),
        width: width * scale,
        ..Stroke::default()
    }
}

/// Draws `path` as `surface` was told to, only darkening what is there if
/// `ink` does.
fn drawn(surface: &mut Surface, ink: Ink, path: &Outline) {
    if ink.under {
        surface.push_blend_mode(BlendMode::Darken);
    }
    surface.draw_path(path);
    if ink.under {
        surface.pop();
    }
}

/// Draws the shapes of `drawing` from the start of the space of `surface`.
fn plate(drawing: &Drawing, surface: &mut Surface) {
    drawing
        .shapes
        .iter()
        .for_each(|shape| {
            let ink = Ink {
                under: false,
                rgb: shape.rgb,
            };
            fill(surface, ink, shape.rule);
            if let Some(path) = outline(&shape.path, Transform::identity()) {
                surface.draw_path(&path);
            }
        });
}

/// Lays `image` over `size` from the start of the space of `surface`.
fn laid(surface: &mut Surface, image: Image, (wide, tall): (f32, f32)) {
    if let Some(size) = Size::from_wh(wide, tall) {
        surface.draw_image(image, size);
    }
}

/// The picture that `pixels` are.
fn image(pixels: &Pixmap) -> Image {
    let data = pixels
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [
                color.red(),
                color.green(),
                color.blue(),
                color.alpha(),
            ]
        })
        .collect();
    Image::from_rgba8(data, pixels.width(), pixels.height())
}

/// What of `pixels`, which are what `raster` shows, `mask` lets show.
fn shown(raster: &Raster, mask: &Shape, pixels: &Pixmap) -> Option<Mask> {
    let part = |at: Sp, of: Sp| at.0 as f64 / of.0.max(1) as f64;
    let (wide, tall) = (pixels.width(), pixels.height());
    let at = |point: PagePoint| {
        (
            (part(point.x, raster.width) * f64::from(wide)) as f32,
            (part(point.y, raster.height) * f64::from(tall)) as f32,
        )
    };
    clip(&mask.corners(), &at, pixels)
}

/// `path` where `at` takes it.
fn outline(path: &Path, at: Transform) -> Option<Outline> {
    let mut outline = Outliner::new();
    path.clone()
        .transform(at)?
        .segments()
        .for_each(|segment| match segment {
            PathSegment::CubicTo(a, b, to) => {
                outline.cubic_to(a.x, a.y, b.x, b.y, to.x, to.y);
            },
            PathSegment::QuadTo(a, to) => {
                outline.quad_to(a.x, a.y, to.x, to.y);
            },
            PathSegment::MoveTo(to) => outline.move_to(to.x, to.y),
            PathSegment::LineTo(to) => outline.line_to(to.x, to.y),
            PathSegment::Close => outline.close(),
        });
    outline.finish()
}

/// The edge of an area of `size`.
fn around((wide, tall): (f32, f32)) -> Option<Outline> {
    let mut path = Outliner::new();
    path.push_rect(Rect::from_xywh(0.0, 0.0, wide, tall)?);
    path.finish()
}

fn shift(at: Transform) -> Shift {
    Shift::from_row(at.sx, at.ky, at.kx, at.sy, at.tx, at.ty)
}

fn color(ink: Ink) -> Color {
    let [b, g, r, _] = ink.rgb.to_le_bytes();
    Color::new(r, g, b)
}
