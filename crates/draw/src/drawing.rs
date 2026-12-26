//! # Drawing Module
//!
//! Drawings made of plain shapes: paths filled or traced in one colour, in
//! points from a corner, with nothing left to look up, neither a font nor
//! an image. The server makes one of what the agent draws; it is stored as
//! an SVG document of paths alone, and the device and the server paint it
//! alike, as large as asked, once or again beside itself without end.

use stepanova_core::backdrop::Again;
use svgtypes::SimplePathSegment;
use svgtypes::SimplifyingPathParser;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::Mask;
use tiny_skia::Paint;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::PathSegment;
use tiny_skia::PixmapMut;
use tiny_skia::Point;
use tiny_skia::Rect;
use tiny_skia::Transform;

/* CONSTANTS */

/// How many parts of a point a coordinate is written in.
const FINE: f32 = 1000.0;
/// How far out of a drawing's sides a shape may reach before it is cut
/// there, in points: as a line along one does, or a slanted letter of a
/// formula.
const OVER: f32 = 4.0;
/// What says that a path is filled only where it does not cross itself.
const EVEN: &str = " fill-rule=\"evenodd\"";
/// The colour of a shape that says none.
const BLACK: &str = "#000000";
/// Where a drawing says what it was drawn from.
const SOURCE: &str = "data-source";
/// How what an attribute cannot hold is written in one.
const ESCAPES: [(&str, &str); 4] = [
    ("&", "&amp;"),
    ("\"", "&quot;"),
    ("<", "&lt;"),
    ("\n", "&#10;"),
];

/* API STRUCTURES */

/// A drawing: its shapes, the lowest first, and how wide and tall it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// Its shapes.
    pub shapes: Vec<Shape>,
    /// Its width and height, in points.
    pub size: (f32, f32),
}

/// All that a path encloses, in one colour. A line is one too: the path
/// around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// What is enclosed where the path crosses itself.
    pub rule: FillRule,
    /// The path.
    pub path: Path,
    /// Its colour, as `0xrrggbb`.
    pub rgb: u32,
}

/* IMPLEMENTATIONS */

impl Drawing {
    /// It as an SVG document of paths alone.
    pub fn svg(&self) -> String {
        let (wide, tall) = (round(self.size.0), round(self.size.1));
        let shapes: String = self
            .shapes
            .iter()
            .map(Shape::svg)
            .collect();
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {wide} \
             {tall}\">{shapes}</svg>"
        )
    }

    /// The same, saying that it was drawn from `source`.
    pub fn sourced(&self, source: &str) -> String {
        let source = ESCAPES
            .iter()
            .fold(source.to_owned(), |all, (is, told)| {
                all.replace(is, told)
            });
        let end = format!(" {SOURCE}=\"{source}\">");
        self.svg().replacen('>', &end, 1)
    }

    /// What the drawing `bytes` hold says that it was drawn from, if it does.
    pub fn source(bytes: &[u8]) -> Option<String> {
        let svg = str::from_utf8(bytes).ok()?;
        let source = attribute(svg.split("<path ").next()?, SOURCE)?;
        let whole = ESCAPES
            .iter()
            .rev()
            .fold(source.to_owned(), |all, (is, told)| {
                all.replace(told, is)
            });
        Some(whole)
    }

    /// The drawing `bytes` hold, if they are one as [`svg`](Self::svg)
    /// writes it.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let svg = str::from_utf8(bytes).ok()?;
        let mut parts = svg.split("<path ");
        let mut view = attribute(parts.next()?, "viewBox")?
            .split(' ')
            .skip(2)
            .map(|n| n.parse::<f32>().ok());
        let size = (view.next()??, view.next()??);
        let shapes = parts
            .map(Shape::read)
            .collect::<Option<_>>()?;
        let sound = size.0 > 0.0 && size.1 > 0.0;
        sound.then_some(Self { shapes, size })
    }

    /// How many points its paths go through.
    pub fn points(&self) -> usize {
        self.shapes
            .iter()
            .map(|shape| shape.path.len())
            .sum()
    }

    /// Paints it on `out`, where `at` takes its points to: once, and as
    /// often as `again` says. What reaches out of one that is there only once
    /// is left out.
    pub fn paint(&self, out: &mut PixmapMut, at: Transform, again: Again) {
        let room =
            Rect::from_xywh(0.0, 0.0, out.width() as f32, out.height() as f32);
        let shown = at
            .invert()
            .zip(room)
            .and_then(|(back, room)| room.transform(back));
        let Some(shown) = shown else {
            return;
        };
        let (wide, tall) = self.size;
        let tiles = |from: f32, to: f32, size: f32| {
            (from / size).floor() as i32..=(to / size).floor() as i32
        };
        let rows = tiles(shown.top(), shown.bottom(), tall);
        let columns = tiles(shown.left(), shown.right(), wide);
        let (rows, columns) = match again {
            Again::Below => (0.max(*rows.start())..=*rows.end(), 0..=0),
            Again::Everywhere => (rows, columns),
            Again::Never => (0..=0, 0..=0),
        };
        rows.flat_map(|row| {
            columns
                .clone()
                .map(move |column| (column, row))
        })
        .for_each(|(column, row)| {
            let by = (column as f32 * wide, row as f32 * tall);
            let at = at.pre_translate(by.0, by.1);
            let edge = self.edge((out.width(), out.height()), at, again);
            self.shapes
                .iter()
                .filter(|shape| shape.meets(&shown, by))
                .for_each(|shape| shape.paint(out, at, edge.as_ref()));
        });
    }

    /// Whether some of it reaches out of its sides.
    pub fn spills(&self) -> bool {
        let (wide, tall) = self.size;
        self.shapes.iter().any(|shape| {
            let bounds = shape.path.bounds();
            bounds.left() < -OVER
                || bounds.top() < -OVER
                || bounds.right() > wide + OVER
                || bounds.bottom() > tall + OVER
        })
    }

    /// What of a picture of `size` it may be painted on, `at` taking its
    /// points there, if not all: it is there once, as `again` says, and some
    /// of it reaches out of its sides.
    fn edge(
        &self,
        size: (u32, u32),
        at: Transform,
        again: Again,
    ) -> Option<Mask> {
        if again != Again::Never || !self.spills() {
            return None;
        }
        let own = Rect::from_xywh(0.0, 0.0, self.size.0, self.size.1)?;
        let mut mask = Mask::new(size.0, size.1)?;
        let own = PathBuilder::from_rect(own);
        mask.fill_path(&own, FillRule::Winding, true, at);
        Some(mask)
    }
}

impl Shape {
    /// It as an SVG element.
    fn svg(&self) -> String {
        let rule = match self.rule {
            FillRule::EvenOdd => EVEN,
            FillRule::Winding => "",
        };
        let (d, rgb) = (data(&self.path), self.rgb & 0xff_ffff);
        format!("<path d=\"{d}\" fill=\"#{rgb:06x}\"{rule}/>")
    }

    /// The shape `element` says, one as [`svg`](Self::svg) writes it after
    /// its name: black if it says no colour.
    fn read(element: &str) -> Option<Self> {
        let fill = attribute(element, "fill").unwrap_or(BLACK);
        let rgb = fill.strip_prefix('#')?;
        Some(Self {
            rule: match element.contains(EVEN) {
                true => FillRule::EvenOdd,
                false => FillRule::Winding,
            },
            path: path(attribute(element, "d")?)?,
            rgb: u32::from_str_radix(rgb, 16).ok()?,
        })
    }

    /// Whether any of it, moved by `by`, may lie in `area`.
    fn meets(&self, area: &Rect, by: (f32, f32)) -> bool {
        let bounds = self.path.bounds();
        bounds.left() + by.0 <= area.right()
            && bounds.right() + by.0 >= area.left()
            && bounds.top() + by.1 <= area.bottom()
            && bounds.bottom() + by.1 >= area.top()
    }

    /// Paints it on `out`, where `at` takes its points to, and where `edge`
    /// lets it.
    fn paint(&self, out: &mut PixmapMut, at: Transform, edge: Option<&Mask>) {
        let [b, g, r, _] = self.rgb.to_le_bytes();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(Color::from_rgba8(r, g, b, 255));
        out.fill_path(&self.path, &paint, self.rule, at, edge);
    }
}

/// The path that SVG path data `d` describes, if it has any length.
pub fn path(d: &str) -> Option<Path> {
    let mut builder = PathBuilder::new();
    SimplifyingPathParser::from(d)
        .map_while(Result::ok)
        .for_each(|segment| trace(&mut builder, segment));
    builder.finish()
}

fn trace(builder: &mut PathBuilder, segment: SimplePathSegment) {
    let f = |v: f64| v as f32;
    match segment {
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => builder.cubic_to(f(x1), f(y1), f(x2), f(y2), f(x), f(y)),
        SimplePathSegment::Quadratic { x1, y1, x, y } => {
            builder.quad_to(f(x1), f(y1), f(x), f(y))
        },
        SimplePathSegment::MoveTo { x, y } => builder.move_to(f(x), f(y)),
        SimplePathSegment::LineTo { x, y } => builder.line_to(f(x), f(y)),
        SimplePathSegment::ClosePath => builder.close(),
    }
}

/// `path` as SVG path data, in absolute commands (M, L, Q, C and Z).
pub fn data(path: &Path) -> String {
    let mut d = String::new();
    let mut step = |command: char, points: &[Point]| {
        d.push(command);
        let numbers: Vec<String> = points
            .iter()
            .flat_map(|point| [point.x, point.y])
            .map(|n| round(n).to_string())
            .collect();
        d.push_str(&numbers.join(" "));
    };
    path.segments()
        .for_each(|segment| match segment {
            PathSegment::CubicTo(a, b, to) => step('C', &[a, b, to]),
            PathSegment::QuadTo(a, to) => step('Q', &[a, to]),
            PathSegment::MoveTo(to) => step('M', &[to]),
            PathSegment::LineTo(to) => step('L', &[to]),
            PathSegment::Close => step('Z', &[]),
        });
    d
}

/// The value of attribute `name` of `element`, if it has it.
fn attribute<'a>(element: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    element
        .match_indices(&key)
        .map(|(at, _)| at)
        .find(|at| *at == 0 || element[..*at].ends_with(' '))
        .and_then(|at| {
            element[at + key.len()..]
                .split('"')
                .next()
        })
}

fn round(n: f32) -> f32 {
    (n * FINE).round() / FINE
}

#[cfg(test)]
mod test {
    use super::*;

    use tiny_skia::Pixmap;

    /// A drawing 100 points wide and 40 tall: a black mark at its top, and a
    /// grey ring at its left, cut out of a square.
    fn drawing() -> Drawing {
        let shape = |d, (rule, rgb)| {
            let path = path(d).unwrap();
            Shape { rule, path, rgb }
        };
        let ring = "M10 10H30V30H10ZM15 15H25V25H15Z";
        Drawing {
            shapes: vec![
                shape("M48 3H52V7H48Z", (FillRule::Winding, 0)),
                shape(ring, (FillRule::EvenOdd, 0x80_8080)),
            ],
            size: (100.0, 40.0),
        }
    }

    /// `drawing` at `at` on a sheet of 100 by 200 pixels, white.
    fn painted(at: Transform, again: Again) -> impl Fn(u32, u32) -> u8 {
        let mut sheet = Pixmap::new(100, 200).unwrap();
        sheet.fill(Color::WHITE);
        drawing().paint(&mut sheet.as_mut(), at, again);
        move |x, y| sheet.pixel(x, y).unwrap().red()
    }

    #[test]
    fn a_drawing_reads_as_it_was_written() {
        let svg = drawing().svg();
        assert_eq!(
            Drawing::read(svg.as_bytes()),
            Some(drawing()),
            "{svg}"
        );
        [
            "",
            "<svg viewBox=\"0 0 0 9\"></svg>",
            "<svg/>",
            "%PDF-",
        ]
        .iter()
        .for_each(|other| {
            assert_eq!(Drawing::read(other.as_bytes()), None, "{other}");
        });
        let broken = svg.replace("d=\"M48", "d=\"Q48");
        assert_eq!(Drawing::read(broken.as_bytes()), None);
    }

    #[test]
    fn a_drawing_says_what_it_was_drawn_from() {
        let source = "\\text{\"<path \" viewBox=\"1\"} &amp; x < y\n\\\\ z > 0";
        let svg = drawing().sourced(source);
        let bytes = svg.as_bytes();
        assert_eq!(Drawing::source(bytes).as_deref(), Some(source));
        assert_eq!(Drawing::read(bytes), Some(drawing()), "{svg}");
        assert_eq!(Drawing::source(drawing().svg().as_bytes()), None);
    }

    #[test]
    fn a_formula_stored_without_a_colour_is_black() {
        let stored = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 \
                      5 3\"><path d=\"M0 0L4 0Q5 1 4 2C3 3 2 3 1 2Z\"/></svg>";
        let read = Drawing::read(stored.as_bytes()).unwrap();
        assert_eq!((read.size, read.shapes.len()), ((5.0, 3.0), 1));
        assert_eq!(read.shapes[0].rgb, 0);
        assert_eq!(
            read.shapes[0]
                .path
                .bounds()
                .bottom(),
            3.0
        );
    }

    #[test]
    fn it_is_painted_once_or_again_below_itself() {
        let once = painted(Transform::identity(), Again::Never);
        assert_eq!(once(12, 20), 0x80, "the ring");
        assert_eq!(once(20, 20), 255, "its hole");
        assert_eq!((once(50, 5), once(55, 5)), (0, 255), "the mark");
        assert_eq!(once(12, 60), 255, "nothing below");
        let below = painted(Transform::identity(), Again::Below);
        [20, 60, 100, 140, 180]
            .into_iter()
            .for_each(|y| assert_eq!(below(12, y), 0x80, "at {y}"));
        assert_eq!(below(50, 165), 0);
    }

    #[test]
    fn what_reaches_out_of_it_is_cut_at_its_sides() {
        let bar = |d| Drawing {
            shapes: vec![Shape {
                rule: FillRule::Winding,
                path: path(d).unwrap(),
                rgb: 0,
            }],
            ..drawing()
        };
        let shown = |drawing: Drawing, again| {
            let mut sheet = Pixmap::new(200, 100).unwrap();
            sheet.fill(Color::WHITE);
            let at = Transform::from_translate(20.0, 20.0);
            drawing.paint(&mut sheet.as_mut(), at, again);
            move |x, y| sheet.pixel(x, y).unwrap().red()
        };
        let long = shown(bar("M-90 10H190V30H-90Z"), Again::Never);
        assert_eq!((long(25, 40), long(115, 40)), (0, 0));
        assert_eq!((long(15, 40), long(125, 40)), (255, 255));
        let near = shown(bar("M-3 10H50V30H-3Z"), Again::Never);
        assert_eq!(near(18, 40), 0, "hardly out");
        let paper = shown(bar("M-90 10H190V30H-90Z"), Again::Below);
        assert_eq!(paper(125, 40), 0);
    }

    #[test]
    fn it_never_shows_above_its_top_unless_it_is_everywhere() {
        let low = Transform::from_translate(0.0, 100.0);
        let down = painted(low, Again::Below);
        assert_eq!((down(12, 80), down(12, 120)), (255, 0x80));
        let far = Transform::from_translate(0.0, -4_000.0);
        assert_eq!(painted(far, Again::Below)(12, 20), 0x80);
        assert_eq!(painted(far, Again::Never)(12, 20), 255);
        let small = painted(Transform::from_scale(0.5, 0.5), Again::Below);
        assert_eq!((small(6, 10), small(6, 190)), (0x80, 0x80));
        assert_eq!(small(60, 10), 255, "nothing beside it");
        let all = Transform::from_translate(50.0, 100.0);
        let all = painted(all.pre_scale(0.5, 0.5), Again::Everywhere);
        [(6, 10), (56, 10), (6, 110), (56, 190)]
            .into_iter()
            .for_each(|(x, y)| assert_eq!(all(x, y), 0x80, "{x}, {y}"));
    }
}
