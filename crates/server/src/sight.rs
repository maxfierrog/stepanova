//! # Sight Module
//!
//! What the agent sees of a document, drawn as it asks. Each part of one is
//! a scene: what is drawn there, in the frames it is read in. The agent may
//! skim many parts at once, drawn small on numbered sheets; look at one,
//! whole; or look at any area of it close up, everything drawn anew as
//! sharp as it is read well. Places are told in points from the top left of
//! the part, by every picture, of what it shows, and by every link, of what
//! it leads to, so that what one names can be looked at. Nothing drawn is
//! kept.

use std::rc::Rc;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::meta::Root;
use stepanova_draw::sheet::Printed;
use tiny_skia::Color;
use tiny_skia::Paint;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Rect as Frame;
use tiny_skia::Stroke;
use tiny_skia::Transform;

use crate::Service;
use crate::agent::Part;
use crate::ink::DENSITY;
use crate::ink::LONGEST;
use crate::ink::Mark;
use crate::ink::POINT;
use crate::ink::Painter;
use crate::ink::bounds;
use crate::ink::drawn;
use crate::ink::fitting;
use crate::ink::frames;
use crate::shelf::PICTURES;
use crate::shelf::Volume;

/* CONSTANTS */

/// The most pixels to the point of an area looked at close up.
const CLOSE: f64 = 8.0;
/// How many frames lie along the longer and the shorter side of a sheet.
const GRID: (usize, usize) = (4, 3);
/// The most sheets given at once.
const SHEETS: usize = 3;
/// The room above a frame on a sheet, for its number, and beside it, in
/// pixels.
const ROOM: (f64, f64) = (28.0, 12.0);
/// How wide and high a digit is, and how far apart they are, in pixels.
const DIGIT: (f32, f32) = (9.0, 16.0);
const APART: f32 = 15.0;
/// The bars of each digit, a bit each: the top one, those at the right,
/// from above, the bottom one, those at the left, from below, and the
/// middle one.
const BARS: [u8; 10] = [
    0b011_1111, 0b000_0110, 0b101_1011, 0b100_1111, 0b110_0110, 0b110_1101,
    0b111_1101, 0b000_0111, 0b111_1111, 0b110_1111,
];
/// Where each bar goes from and to, in widths and halves of the height.
const ENDS: [[(f32, f32); 2]; 7] = [
    [(0.0, 0.0), (1.0, 0.0)],
    [(1.0, 0.0), (1.0, 1.0)],
    [(1.0, 1.0), (1.0, 2.0)],
    [(0.0, 2.0), (1.0, 2.0)],
    [(0.0, 1.0), (0.0, 2.0)],
    [(0.0, 0.0), (0.0, 1.0)],
    [(0.0, 1.0), (1.0, 1.0)],
];

/* API STRUCTURES */

/// What a part of a document shows: what is drawn there, and the frames it
/// is read in, in order.
pub(crate) struct Scene {
    frames: Vec<Rect>,
    marks: Vec<Mark>,
}

/// The parts of `volume`, to be looked at: of a note, whose parts are the
/// frames of one scene, that scene.
pub(crate) struct Reel<'a> {
    service: &'a Service,
    volume: &'a Volume,
    note: Option<Rc<Scene>>,
}

/// What of a document to look at: part `at`, from 1, or, with none, every
/// part `from` one, from 1, `to` another, small; and of a part, all of it,
/// or an `area`.
#[derive(Clone, Copy, Default)]
pub(crate) struct View {
    pub(crate) area: Option<Rect>,
    pub(crate) from: Option<usize>,
    pub(crate) to: Option<usize>,
    pub(crate) at: Option<usize>,
}

/* STRUCTURES */

/// Frames drawn small, each with the part it is of; whether they are wide,
/// as the first of them is; and the part there was no more room for.
#[derive(Default)]
struct Skim {
    shots: Vec<(usize, Pixmap)>,
    more: Option<usize>,
    wide: Option<bool>,
}

/* IMPLEMENTATIONS */

impl Scene {
    /// What `marks` show, in frames each as wide as all of it.
    pub(crate) fn of(marks: Vec<Mark>) -> Self {
        Scene {
            frames: frames(&marks),
            marks,
        }
    }

    /// What `marks` show, in a frame each.
    pub(crate) fn apart(marks: Vec<Mark>) -> Self {
        Scene {
            frames: marks
                .iter()
                .filter_map(bounds)
                .collect(),
            marks,
        }
    }

    /// A picture of each frame it is read in, as many as are given at once,
    /// each after a line saying what it shows.
    pub(crate) fn shots(&self) -> Vec<Part> {
        self.frames
            .iter()
            .take(PICTURES)
            .flat_map(|frame| self.shot(*frame))
            .collect()
    }

    /// The picture of `frame`, one it is read in, after a line saying what
    /// it shows.
    pub(crate) fn shot(&self, frame: Rect) -> Vec<Part> {
        self.framed(frame, DENSITY)
    }

    /// The picture of what it shows within `area`, close up, after a line
    /// saying what that is; or nothing, if `area` is off all its frames.
    fn close(&self, area: Rect) -> Option<Vec<Part>> {
        let all = self
            .frames
            .iter()
            .copied()
            .reduce(Rect::join)?;
        Some(self.framed(area.meet(all)?, CLOSE))
    }

    /// The picture of `frame`, as large as is read well, but of no more
    /// than `most` pixels to the point, after a line saying what it shows.
    fn framed(&self, frame: Rect, most: f64) -> Vec<Part> {
        let scale = fitting(frame, (LONGEST, LONGEST), most);
        let png = drawn(&self.marks, frame, scale)
            .and_then(|pixels| pixels.encode_png().ok());
        let told = Part::Text(format!("(Area {}:)", told(frame)));
        png.map(|png| vec![told, Part::Image(png)])
            .unwrap_or_default()
    }
}

impl<'a> Reel<'a> {
    /// The parts of `volume`, as `service` draws them.
    pub(crate) fn of(service: &'a Service, volume: &'a Volume) -> Result<Self> {
        let whole = || service.looking(None, |look| volume.scene(0, look));
        let note = match volume.root() {
            Root::Canvas => Some(Rc::new(whole()?)),
            Root::Session | Root::Epub | Root::Pdf => None,
        };
        Ok(Reel {
            service,
            volume,
            note,
        })
    }

    /// How many parts there are.
    pub(crate) fn len(&self) -> usize {
        match &self.note {
            Some(note) => note.frames.len().max(1),
            None => self.volume.len(),
        }
    }

    /// The scene part `n`, from 1, is in, and the frames of it there.
    pub(crate) fn part(&self, n: usize) -> Result<(Rc<Scene>, Vec<Rect>)> {
        if let Some(note) = &self.note {
            let frame = note.frames.get(n - 1).copied();
            return Ok((Rc::clone(note), frame.into_iter().collect()));
        }
        let scene = self
            .service
            .looking(None, |look| self.volume.scene(n - 1, look))?;
        let frames = scene.frames.clone();
        Ok((Rc::new(scene), frames))
    }
}

/* Utilities for Service */

impl Service {
    /// What `view` shows of `volume`.
    pub(crate) fn look(
        &self,
        volume: &Volume,
        view: &View,
    ) -> Result<Vec<Part>> {
        let reel = Reel::of(self, volume)?;
        let (count, unit) = (reel.len(), volume.unit());
        let off = [view.at, view.from, view.to]
            .into_iter()
            .flatten()
            .any(|n| !(1..=count).contains(&n));
        if off {
            bail!("\"{}\" has {count} {unit}s.", volume.title);
        }
        let lone = count == 1 || (reel.note.is_some() && view.area.is_some());
        let seen = match (view.at.or(lone.then_some(1)), view.area) {
            (Some(n), Some(area)) => reel
                .part(n)?
                .0
                .close(area)
                .context("Nothing is drawn in that area.")?,
            (None, Some(_)) => bail!("Say which {unit} it is an area of."),
            (Some(n), None) => reel.whole(n)?,
            (None, None) => reel.skim(view)?,
        };
        Ok([volume.headed(count)]
            .into_iter()
            .chain(seen)
            .collect())
    }
}

/* Utilities for Reel */

impl Reel<'_> {
    /// All that part `n`, from 1, shows, as it is read.
    fn whole(&self, n: usize) -> Result<Vec<Part>> {
        let (scene, frames) = self.part(n)?;
        if frames.is_empty() {
            let unit = self.volume.unit();
            bail!("Nothing is drawn in {unit} {n}: read it instead.");
        }
        let left = frames
            .len()
            .saturating_sub(PICTURES);
        Ok(frames
            .iter()
            .take(PICTURES)
            .flat_map(|frame| scene.shot(*frame))
            .chain(omitted(left))
            .collect())
    }

    /// Every part `view` names, small, on numbered sheets, as far as one
    /// answer holds.
    fn skim(&self, view: &View) -> Result<Vec<Part>> {
        let unit = self.volume.unit();
        let from = view.from.unwrap_or(1);
        let to = view.to.unwrap_or(self.len());
        let mut skim = Skim::default();
        for n in from..=to {
            let (scene, frames) = self.part(n)?;
            frames
                .iter()
                .for_each(|frame| skim.add(&scene, (n, *frame)));
            if skim.more.is_some() {
                break;
            }
        }
        if skim.shots.is_empty() {
            bail!("Nothing is drawn there: read it instead.");
        }
        let lead = format!("Each {unit}, small, under its number:");
        let more = skim.more.map(|n| {
            Part::Text(format!(
                "(There is more: look on from {unit} {n}.)"
            ))
        });
        Ok([Part::Text(lead)]
            .into_iter()
            .chain(skim.sheets().map(Part::Image))
            .chain(more)
            .collect())
    }
}

/* Utilities for Skim */

impl Skim {
    /// Adds `frame` of `scene`, in part `n`, or notes that it had no room.
    fn add(&mut self, scene: &Scene, (n, frame): (usize, Rect)) {
        if self.shots.len() == SHEETS * GRID.0 * GRID.1 {
            self.more.get_or_insert(n);
            return;
        }
        let across = frame.max.x - frame.min.x > frame.max.y - frame.min.y;
        let wide = *self.wide.get_or_insert(across);
        let (_, (width, height)) = grid(wide);
        let room = (width - ROOM.1, height - ROOM.0 - ROOM.1);
        let shot = drawn(&scene.marks, frame, fitting(frame, room, DENSITY));
        self.shots
            .extend(shot.map(|shot| (n, shot)));
    }

    /// Its frames on sheets, as PNGs, left to right, then down.
    fn sheets(&self) -> impl Iterator<Item = Vec<u8>> {
        let wide = self.wide.unwrap_or(false);
        self.shots
            .chunks(GRID.0 * GRID.1)
            .filter_map(move |shots| {
                sheet(shots, wide)?
                    .encode_png()
                    .ok()
            })
    }
}

/// A line saying that `left` pictures were left out, if any were.
pub(crate) fn omitted(left: usize) -> Option<Part> {
    (left > 0)
        .then(|| Part::Text(format!("({left} more pictures of it left out.)")))
}

/// `area` as it is told, and asked for: its left, top, right and bottom, in
/// points.
pub(crate) fn told(area: Rect) -> String {
    let pt = |side: Sp| (side.0 as f64 / POINT).round();
    format!(
        "[{}, {}, {}, {}]",
        pt(area.min.x),
        pt(area.min.y),
        pt(area.max.x),
        pt(area.max.y)
    )
}

/// The area whose left, top, right and bottom `sides` are, in points, if
/// they are of one.
pub(crate) fn area(sides: &[f64]) -> Option<Rect> {
    let [left, top, right, bottom] = *sides else {
        return None;
    };
    let sp = |side: f64| Sp((side * POINT).round() as i64);
    (left < right && top < bottom).then(|| Rect {
        max: Point::new(sp(right), sp(bottom)),
        min: Point::new(sp(left), sp(top)),
    })
}

/// How many frames are side by side on a sheet, if they are `wide` or not,
/// and how wide and high the place of each is.
fn grid(wide: bool) -> (usize, (f64, f64)) {
    let (row, rows) = if wide { (GRID.1, GRID.0) } else { GRID };
    (row, (LONGEST / row as f64, LONGEST / rows as f64))
}

/// The sheet of `shots`, `wide` or not, each edged, under its number.
fn sheet(shots: &[(usize, Pixmap)], wide: bool) -> Option<Pixmap> {
    let (row, (width, height)) = grid(wide);
    let rows = shots.len().div_ceil(row) as f64;
    let mut out = Pixmap::new(LONGEST as u32, (rows * height).ceil() as u32)?;
    out.fill(Color::WHITE);
    shots
        .iter()
        .enumerate()
        .for_each(|(at, (n, shot))| {
            let x = ((at % row) as f64 * width).round() + 1.0;
            let y = ((at / row) as f64 * height).round();
            let top = y + ROOM.0;
            number(&mut out, *n, (x as f32 + 2.0, y as f32 + 6.0));
            out.draw_pixmap(
                x as i32,
                top as i32,
                shot.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            edged(&mut out, shot, (x as f32, top as f32));
        });
    Some(out)
}

/// Draws a line round `shot`, laid on `out` at (`x`, `y`).
fn edged(out: &mut Pixmap, shot: &Pixmap, (x, y): (f32, f32)) {
    let (wide, high) = (shot.width() as f32, shot.height() as f32);
    let edge = Frame::from_xywh(x, y, wide, high);
    if let Some(edge) = edge {
        let path = PathBuilder::from_rect(edge);
        line(out, &path, 1.0);
    }
}

/// Writes `n` on `out`, its top left at (`x`, `y`), in bars, as a clock
/// does: no font is at hand here.
fn number(out: &mut Pixmap, n: usize, (x, y): (f32, f32)) {
    let digits = n.to_string();
    let mut path = PathBuilder::new();
    digits
        .bytes()
        .enumerate()
        .for_each(|(at, digit)| {
            let bars = BARS[usize::from(digit - b'0')];
            let left = x + at as f32 * APART;
            let place = |(across, down): (f32, f32)| {
                (left + across * DIGIT.0, y + down * DIGIT.1 / 2.0)
            };
            ENDS.iter()
                .enumerate()
                .filter(|(bar, _)| bars >> bar & 1 == 1)
                .map(|(_, ends)| ends.map(place))
                .for_each(|[(x0, y0), (x1, y1)]| {
                    path.move_to(x0, y0);
                    path.line_to(x1, y1);
                });
        });
    if let Some(path) = path.finish() {
        line(out, &path, 2.0);
    }
}

/// Draws `path` on `out` in black, `width` pixels wide.
fn line(out: &mut Pixmap, path: &Path, width: f32) {
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    let ink = Paint::default();
    out.stroke_path(path, &ink, &stroke, Transform::identity(), None);
}

/// What is `printed` on the paper `marks` lie on: as much of it as shows on
/// a screen, and as far as they go.
pub(crate) fn paper(printed: &Arc<Printed>, marks: &[Mark]) -> Option<Mark> {
    let ink = marks
        .iter()
        .filter_map(bounds)
        .reduce(Rect::join);
    let area = printed.area(ink)?;
    let printed = Arc::clone(printed);
    let paint: Painter = Box::new(move |area, scale| {
        let pixels = |sp: Sp| (sp.0 as f64 / POINT * scale) as f32;
        let mut out = Pixmap::new(
            pixels(area.max.x - area.min.x).ceil() as u32,
            pixels(area.max.y - area.min.y).ceil() as u32,
        )?;
        let (x, y) = (pixels(area.min.x), pixels(area.min.y));
        let at = Transform::from_translate(-x, -y)
            .pre_scale(scale as f32, scale as f32);
        printed.paint(&mut out.as_mut(), at);
        Some((out, area))
    });
    Some(Mark::Page(paint, area))
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DocID;
    use stepanova_core::meta::Work;
    use stepanova_epub::pack;
    use tempfile::TempDir;

    use crate::agent::test::ink;
    use crate::book::test::printed;
    use crate::shelf::Edition;
    use crate::shelf::test::kept;
    use crate::shelf::test::latest;
    use crate::shelf::test::served;

    /// What of a document is looked at: nothing named.
    const ALL: View = View {
        area: None,
        from: None,
        to: None,
        at: None,
    };

    /// A library holding `file`, and that file opened.
    fn shelved(file: &[u8]) -> (TempDir, Service, Volume) {
        let (dir, service) = served();
        let id = service
            .file(file, ("A Book", Work::default()))
            .unwrap();
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        (dir, service, volume)
    }

    /// The texts and the pictures among `parts`.
    fn sorted(parts: &[Part]) -> (Vec<&str>, Vec<Pixmap>) {
        let texts = parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.as_str()),
                Part::Image(_) => None,
            });
        let images = parts
            .iter()
            .filter_map(|part| match part {
                Part::Image(png) => Pixmap::decode_png(png).ok(),
                Part::Text(_) => None,
            });
        (texts.collect(), images.collect())
    }

    /// How many pixels of `image` are dark, `from` one row `to` another.
    fn dark(image: &Pixmap, from: u32, to: u32) -> usize {
        let wide = image.width() as usize;
        image
            .pixels()
            .iter()
            .skip(from as usize * wide)
            .take((to - from) as usize * wide)
            .filter(|pixel| pixel.red() < 128)
            .count()
    }

    #[test]
    fn many_pages_are_seen_small_each_under_its_number() {
        let pages: Vec<String> = (1..=40)
            .map(|n| format!("Page {n}."))
            .collect();
        let pages: Vec<&str> = pages
            .iter()
            .map(String::as_str)
            .collect();
        let (_dir, service, volume) = shelved(&printed(&pages));
        let parts = service
            .look(&volume, &ALL)
            .unwrap();
        let (texts, sheets) = sorted(&parts);
        assert_eq!(sheets.len(), SHEETS, "{texts:?}");
        assert_eq!(
            texts.last().unwrap(),
            &"(There is more: look on from page 37.)"
        );
        let sheet = &sheets[0];
        assert_eq!(f64::from(sheet.width()), LONGEST);
        assert!(f64::from(sheet.height()) <= LONGEST);
        let number = dark(sheet, 4, 24);
        assert!(
            number > 100,
            "numbers over the first row: {number}"
        );
        let view = View {
            from: Some(39),
            ..ALL
        };
        let parts = service
            .look(&volume, &view)
            .unwrap();
        let (texts, sheets) = sorted(&parts);
        let row = LONGEST / GRID.1 as f64;
        assert_eq!(
            f64::from(sheets[0].height()),
            row.ceil(),
            "one row"
        );
        assert_eq!(texts.len(), 2, "and no more: {texts:?}");
    }

    #[test]
    fn an_area_is_seen_as_sharp_as_it_is_read_well() {
        let lines = "Small print.\n".repeat(20);
        let (_dir, service, volume) = shelved(&printed(&[&lines, "Two."]));
        let look = |view: View| service.look(&volume, &view);
        let page = look(View { at: Some(1), ..ALL }).unwrap();
        let (texts, whole) = sorted(&page);
        assert_eq!(texts[1], "(Area [-11, -11, 623, 803]:)");
        let print = area(&[60.0, 60.0, 260.0, 160.0]);
        let near = View {
            at: Some(1),
            area: print,
            ..ALL
        };
        let parts = look(near).unwrap();
        let (texts, close) = sorted(&parts);
        assert_eq!(texts[1], "(Area [60, 60, 260, 160]:)");
        let (whole, close) = (&whole[0], &close[0]);
        assert_eq!(f64::from(close.width()), LONGEST);
        assert_eq!(close.height(), close.width() / 2, "in proportion");
        let all = dark(whole, 0, whole.height());
        let part = dark(close, 0, close.height());
        assert!(part > 5 * all, "{all} of all, {part} of a part");
        let why = |view| {
            look(view)
                .err()
                .unwrap()
                .to_string()
        };
        let off = area(&[700.0, 900.0, 800.0, 950.0]);
        let off = why(View { area: off, ..near });
        assert_eq!(off, "Nothing is drawn in that area.");
        let which = why(View { at: None, ..near });
        assert_eq!(which, "Say which page it is an area of.");
        let past = why(View { at: Some(3), ..ALL });
        assert_eq!(past, "\"A Book\" has 2 pages.");
        assert_eq!(area(&[5.0, 5.0, 5.0, 9.0]), None);
    }

    #[test]
    fn what_is_written_on_a_page_is_seen_with_it() {
        let (dir, service, volume) = shelved(&printed(&["", "Two."]));
        let (mut book, _) = latest(&service, volume.id);
        book.apply(&Edit::Insert {
            tree: Tree::leaf(GlyphID(1), ink((100, 700), (300, 700))),
            parent: GlyphID::page(0),
            at: 0,
        })
        .unwrap();
        kept(&service, (volume.id, "A Book"), &book);
        let volume = service
            .volume(volume.id, Edition::Latest)
            .unwrap();
        let view = View { at: Some(1), ..ALL };
        let parts = service
            .look(&volume, &view)
            .unwrap();
        let (_, pages) = sorted(&parts);
        let (page, middle) = (&pages[0], pages[0].height() / 2);
        assert_eq!(dark(page, 0, middle), 0, "the page is blank");
        assert!(
            dark(page, middle, page.height()) > 100,
            "but for ink"
        );
        drop(dir);
    }

    #[test]
    fn a_note_is_seen_whole_by_part_and_close_up() {
        let (_dir, service) = served();
        let mut note = Doc::new(Body::Canvas);
        let lines = [(1, 0), (2, 4_000)].map(|(id, y)| {
            let ink = ink((0, y), (400, y + 40));
            Tree::leaf(GlyphID(id), ink)
        });
        lines.into_iter().for_each(|tree| {
            note.apply(&Edit::Insert {
                parent: GlyphID::ROOT,
                at: 0,
                tree,
            })
            .unwrap();
        });
        let id = DocID::new([9; 16]);
        kept(&service, (id, "Tall"), &note);
        let volume = service
            .volume(id, Edition::Latest)
            .unwrap();
        let seen = |view: View| {
            let parts = service
                .look(&volume, &view)
                .unwrap();
            let (texts, images) = sorted(&parts);
            let images: Vec<usize> = images
                .iter()
                .map(|image| dark(image, 0, image.height()))
                .collect();
            (texts[1].to_owned(), images)
        };
        let (_, sheets) = seen(ALL);
        assert_eq!(sheets.len(), 1, "its four parts on a sheet");
        let (told, last) = seen(View { at: Some(4), ..ALL });
        assert!(
            told.starts_with("(Area [-13, 3123, 413, "),
            "{told}"
        );
        assert!(last[0] > 100);
        let line = area(&[0.0, 3_990.0, 400.0, 4_050.0]);
        let (told, close) = seen(View { area: line, ..ALL });
        assert_eq!(
            told, "(Area [0, 3990, 400, 4050]:)",
            "no part named"
        );
        assert!(close[0] > 3 * last[0], "{last:?}, then {close:?}");
    }

    #[test]
    fn the_images_of_an_epub_are_seen_by_section() {
        let image = pack::png((300, 200), Color::BLACK);
        let shown = "<p>See:</p><img src='a.png' alt='A river'/>";
        let pages = ["<h1>One</h1><p>Words.</p>", shown];
        let file = pack::book(("T", "A"), &pages, &[("a.png", &image)]);
        let (_dir, service, volume) = shelved(&file);
        let last = volume.len();
        let look = |at| service.look(&volume, &View { at, ..ALL });
        let parts = look(Some(last)).unwrap();
        let (texts, images) = sorted(&parts);
        assert_eq!(texts[1], "(Area [0, 0, 300, 200]:)");
        let count = dark(&images[0], 0, images[0].height());
        assert_eq!(count, images[0].pixels().len(), "all of it black");
        let (_, sheets) = sorted(&look(None).unwrap()).to_owned();
        assert_eq!(sheets.len(), 1);
    }
}
