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
use krilla::SerializeSettings;
use krilla::action::Action;
use krilla::action::LinkAction;
use krilla::annotation::LinkAnnotation;
use krilla::annotation::Target as Way;
use krilla::blend::BlendMode;
use krilla::color::rgb::Color;
use krilla::configure::ConfigurationBuilder;
use krilla::configure::PdfVersion;
use krilla::destination::XyzDestination;
use krilla::error::KrillaError;
use krilla::error::KrillaResult;
use krilla::geom::Path as Trace;
use krilla::geom::PathBuilder as Tracer;
use krilla::geom::Point;
use krilla::geom::Rect;
use krilla::geom::Size;
use krilla::geom::Transform as Shift;
use krilla::graphic::Graphic;
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::outline::Outline;
use krilla::outline::OutlineNode;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::paint::FillRule as Rule;
use krilla::paint::LineCap;
use krilla::paint::LineJoin;
use krilla::paint::Stroke;
use krilla::paint::StrokeDash;
use krilla::pdf::PdfDocument;
use krilla::pdf::PdfError;
use krilla::surface::Surface;
use krilla::text::Font;
use krilla::text::GlyphId;
use krilla::text::KrillaGlyph;
use krilla::text::Tag;
use stepanova_core::backdrop::Again;
use stepanova_core::geom::BP;
use stepanova_core::geom::Point as PagePoint;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Raster;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::path::Heading;
use stepanova_core::path::Path as Target;
use stepanova_draw::drawing::Drawing;
use stepanova_epub::plate::decode;
use stepanova_pdf::outline::Goal;
use stepanova_pdf::outline::Lead;
use stepanova_ui::book::edition::Edition;
use stepanova_ui::book::tome::Tome;
use stepanova_ui::leaf::Leaves;
use stepanova_ui::print::Bounds;
use stepanova_ui::print::Ink;
use stepanova_ui::print::Mark;
use stepanova_ui::print::Printed;
use stepanova_ui::text::Face;
use stepanova_ui::text::Run;
use tiny_skia::FillRule;
use tiny_skia::Path;
use tiny_skia::PathSegment;
use tiny_skia::Pixmap;
use tiny_skia::Transform;

use crate::ink::inside;

/* CONSTANTS */

/// What the file says made it.
const MAKER: &str = "Stepanova";
/// What a JPEG starts with.
const JPEG: &[u8] = &[0xff, 0xd8];

/* TYPE ALIASES */

/// A face, and the bits of its size and weight.
type Key = (Face, u32, u32);

/* ENUMERATIONS */

/// The file a book is.
pub(crate) enum Print {
    /// A PDF, whose pages are taken as they are.
    Pdf(PdfDocument),
    /// An EPUB, of which only its pictures are.
    Epub(Arc<Tome>),
}

/* API STRUCTURES */

/// A book that pages are taken from.
pub(crate) struct Paper {
    /// Its table of contents, and where on its page each entry goes.
    pub(crate) contents: Vec<(Heading, Option<(u32, PagePoint)>)>,
    /// The links on each of its pages.
    pub(crate) leads: Vec<Vec<Lead>>,
    /// Its file.
    pub(crate) print: Print,
}

/// What a PDF is made from.
pub(crate) struct Source<'a> {
    /// The stored files the document names.
    pub(crate) file: &'a dyn Fn(Hash) -> Option<Vec<u8>>,
    /// The book it is, if it is one: a leaf for each page.
    pub(crate) book: Option<Paper>,
    pub(crate) leaves: &'a Leaves,
    pub(crate) card: &'a Card,
    pub(crate) id: DocID,
}

/* STRUCTURES */

/// What was set up to be drawn again.
struct Press<'a> {
    pictures: HashMap<(Hash, Option<Shape>), Option<Image>>,
    /// Those of the EPUB, by where in it they are.
    parts: HashMap<String, Option<Image>>,
    plates: HashMap<usize, Graphic>,
    fonts: HashMap<Key, Font>,
    source: &'a Source<'a>,
}

/* IMPLEMENTATIONS */

impl From<&Edition> for Paper {
    /// The pages of an EPUB, as they are set.
    fn from(edition: &Edition) -> Self {
        let goal = |at| {
            let (n, spot) = edition.spot(at);
            (n as u32, spot)
        };
        let leads = |n| {
            edition
                .leads(n)
                .iter()
                .map(|(area, to)| {
                    let (n, spot) = goal(*to);
                    Lead {
                        goal: Goal::Page(n, spot),
                        area: *area,
                    }
                })
                .collect()
        };
        let tome = edition.tome();
        Self {
            contents: tome
                .text()
                .heads
                .iter()
                .map(|head| (head.clone(), head.at.map(goal)))
                .collect(),
            leads: (0..edition.sizes().len())
                .map(leads)
                .collect(),
            print: Print::Epub(Arc::clone(tome)),
        }
    }
}

impl Source<'_> {
    /// The PDF, a page for each leaf, of the version of the book's own, if
    /// that is a later one than is usual.
    pub(crate) fn printed(&self) -> Result<Vec<u8>> {
        let made = match self.made(PdfVersion::default())? {
            Err(KrillaError::Pdf(_, PdfError::VersionMismatch(own), _)) => {
                self.made(own)?
            },
            made => made,
        };
        made.map_err(|why| anyhow!("It cannot be a PDF: {why:?}"))
    }

    /// The PDF as one of `version`, or why there is none.
    fn made(&self, version: PdfVersion) -> Result<KrillaResult<Vec<u8>>> {
        let mut press = Press {
            pictures: HashMap::new(),
            parts: HashMap::new(),
            plates: HashMap::new(),
            fonts: HashMap::new(),
            source: self,
        };
        let configuration = ConfigurationBuilder::new()
            .with_version(version)
            .finish()
            .map_err(|why| anyhow!("It cannot be a PDF: {why:?}"))?;
        let mut document = Document::new_with(SerializeSettings {
            configuration,
            ..SerializeSettings::default()
        });
        document.set_metadata(self.about());
        document.set_outline(self.contents());
        self.leaves
            .leaves
            .iter()
            .enumerate()
            .try_for_each(|(n, leaf)| {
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
                    .chain(self.kept(n))
                    .for_each(|way| page.add_annotation(way.into()));
                page.finish();
                anyhow::Ok(())
            })?;
        Ok(document.finish())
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

    /// The contents of the book it is written on, but what leads nowhere is
    /// put where the next goes.
    fn contents(&self) -> Outline {
        let known = self
            .book
            .as_ref()
            .map_or(&[][..], |book| &book.contents);
        let mut next = None;
        let mut entries: Vec<(&Heading, XyzDestination)> = known
            .iter()
            .rev()
            .filter_map(|(heading, goal)| {
                let place = goal.and_then(|(n, at)| self.spot(n as usize, at));
                next = place.or_else(|| next.take());
                Some((heading, next.clone()?))
            })
            .collect();
        entries.reverse();
        let mut outline = Outline::new();
        nested(&entries)
            .into_iter()
            .for_each(|entry| outline.push_child(entry));
        outline
    }

    /// The links of page `n` of the book it is written on.
    fn kept(&self, n: usize) -> impl Iterator<Item = LinkAnnotation> {
        self.book
            .iter()
            .filter_map(move |book| book.leads.get(n))
            .flatten()
            .filter_map(move |lead| {
                let ends = [lead.area.min, lead.area.max];
                let [from, to] = ends.map(|end| self.at(n, end));
                let (from, to) = (from?, to?);
                let area = Rect::from_ltrb(from.x, from.y, to.x, to.y)?;
                let way = match &lead.goal {
                    Goal::Web(address) => {
                        LinkAction::new(address.clone()).into()
                    },
                    Goal::Page(n, spot) => Action::Goto(
                        self.spot(*n as usize, *spot)?
                            .into(),
                    ),
                };
                Some(LinkAnnotation::new(area, Way::Action(way)))
            })
    }

    /// Where `spot` of page `n` of the book it is written on is in the file.
    fn spot(&self, n: usize, spot: PagePoint) -> Option<XyzDestination> {
        Some(XyzDestination::new(n, self.at(n, spot)?))
    }

    /// Where `spot` of page `n` of the book it is written on is on its leaf.
    fn at(&self, n: usize, spot: PagePoint) -> Option<Point> {
        let leaf = self.leaves.leaves.get(n)?;
        let page = self
            .leaves
            .spot(GlyphID::page(n as u32))
            .unwrap_or(*leaf);
        let points = |v: Sp| v.0 as f32 / BP as f32;
        Some(Point::from_xy(
            page.left - leaf.left + points(spot.x),
            page.top - leaf.top + points(spot.y),
        ))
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

/* Utilities for Source */

/// `entries` as the parts of an outline, each with those under it.
fn nested(entries: &[(&Heading, XyzDestination)]) -> Vec<OutlineNode> {
    let top = entries
        .first()
        .map_or(0, |(heading, _)| heading.depth);
    entries
        .chunk_by(|_, (next, _)| next.depth > top)
        .map(|part| {
            let (heading, place) = &part[0];
            let title = heading.title.clone();
            let mut entry = OutlineNode::new(title, place.clone());
            nested(&part[1..])
                .into_iter()
                .for_each(|under| entry.push_child(under));
            entry
        })
        .collect()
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
                if let Some(path) = trace(path, printed.at) {
                    drawn(surface, *ink, &path);
                }
            },
            Mark::Line(path, (width, dash), ink) => {
                let scale = printed.at.sx;
                surface.set_fill(None);
                surface.set_stroke(Some(line(*ink, *width, *dash, scale)));
                if let Some(path) = trace(path, printed.at) {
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
                let print = self
                    .source
                    .book
                    .as_ref()
                    .map(|book| &book.print);
                if let (Some(Print::Pdf(pdf)), Some(size)) = (print, size) {
                    surface.push_transform(&place);
                    surface.draw_pdf_page(pdf, size, *n);
                    surface.pop();
                }
            },
            Mark::Part(path) => {
                let from = printed.area;
                let place = Shift::from_translate(from.left, from.top);
                if let Some(image) = self.part(path) {
                    surface.push_transform(&place);
                    laid(surface, image, from.size());
                    surface.pop();
                }
            },
            Mark::Said(runs) => {
                surface.set_stroke(None);
                surface.set_fill(Some(Fill {
                    opacity: NormalizedF32::ZERO,
                    ..Fill::default()
                }));
                self.words(runs, printed.at, surface);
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
            let lean = at.kx / at.sy;
            if lean != 0.0 {
                let back = -lean * at.ty;
                surface.push_transform(&Shift::from_row(
                    1.0, 0.0, lean, 1.0, back, 0.0,
                ));
            }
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
            if lean != 0.0 {
                surface.pop();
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

    /// The picture the file `path` of the EPUB is, if it reads: as it is kept
    /// there, if a PDF can have it so.
    fn part(&mut self, path: &str) -> Option<Image> {
        let print = &self.source.book.as_ref()?.print;
        let Print::Epub(tome) = print else {
            return None;
        };
        self.parts
            .entry(path.to_owned())
            .or_insert_with(|| {
                let file = tome.file(path)?;
                let pixels = decode(&file)?;
                let kept = match file.starts_with(JPEG) {
                    true => Image::from_jpeg(file.into(), false).ok(),
                    false => None,
                };
                kept.or_else(|| Some(image(&pixels)))
            })
            .clone()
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
                    let shown = inside(raster, mask, &pixels)?;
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
fn drawn(surface: &mut Surface, ink: Ink, path: &Trace) {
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
            if let Some(path) = trace(&shape.path, Transform::identity()) {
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

/// `path` where `at` takes it.
fn trace(path: &Path, at: Transform) -> Option<Trace> {
    let mut outline = Tracer::new();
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
fn around((wide, tall): (f32, f32)) -> Option<Trace> {
    let mut path = Tracer::new();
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
