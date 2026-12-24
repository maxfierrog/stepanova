//! # Plain Module
//!
//! SVG made plain: whatever its author wrote it with, text, groups, lines
//! and transforms, it is taken apart into the shapes it fills, each in one
//! colour, which is all a device needs to draw it. Text is set in the type
//! the device has, a line becomes the shape around it, what is seen through
//! is as pale as on white paper, and what a frame hides is cut off. Nothing
//! outside the document is looked up, neither a file nor an address.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use skrifa::FontRef;
use skrifa::MetadataProvider;
use stepanova_draw::drawing::Drawing;
use stepanova_draw::drawing::Shape;
use stepanova_draw::faces;
use tiny_skia::FillRule;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::PathSegment;
use tiny_skia::Point;
use tiny_skia::Rect;
use tiny_skia::Transform;
use usvg::ClipPath;
use usvg::Fill;
use usvg::Font;
use usvg::FontData;
use usvg::FontFamily;
use usvg::FontKey;
use usvg::FontResolver;
use usvg::FontStyle;
use usvg::Group;
use usvg::ImageHrefResolver;
use usvg::Node;
use usvg::Options;
use usvg::Paint;
use usvg::PaintOrder;
use usvg::Resolvers;
use usvg::Stroke;
use usvg::Tree;
use usvg::roxmltree::Document;
use usvg::roxmltree::ParsingOptions;

/* CONSTANTS */

/// How finely a line's edges follow it: parts of a point.
const FINE: f32 = 8.0;
/// The shortest that the dashes of a line are together, in points.
const DASH: f32 = 0.5;
/// How many lines a curve becomes that a frame cuts.
const STEPS: u8 = 16;
/// The most shapes one has.
const SHAPES: usize = 50_000;
/// How far a point is inside each side of a frame, less than nothing outside.
const SIDES: [fn(Rect, Point) -> f32; 4] = [
    |frame, at| at.x - frame.left(),
    |frame, at| frame.right() - at.x,
    |frame, at| at.y - frame.top(),
    |frame, at| frame.bottom() - at.y,
];
/// The elements that would be left out unsaid, each with what to do instead.
const LEFT: [(&str, &str); 3] = [
    ("foreignObject", "write its text in <text>"),
    ("clipPath", "end each shape where it is to end"),
    ("image", "draw plain shapes"),
];
const UNREAD: &str = "It is no SVG that can be read";
/// The faces text is set in, in the order they are looked in for a
/// character.
const FACES: [&[u8]; 5] = [
    faces::INTER,
    faces::LITERATA,
    faces::ITALIC,
    faces::MONO,
    faces::MATH,
];

/* STRUCTURES */

/// The type a drawing's text is set in: the device's own.
struct Type;

/* IMPLEMENTATIONS */

/// What `svg`, as someone wrote it, draws, as [`plain`] has it, or why it
/// cannot be: also where something of it would be left out unsaid.
pub(crate) fn whole(svg: &str) -> Result<Drawing> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(svg, options).context(UNREAD)?;
    let left = doc.descendants().find_map(|node| {
        let name = node.tag_name().name();
        LEFT.iter()
            .find(|(left, _)| *left == name)
    });
    if let Some((name, instead)) = left {
        bail!("It has <{name}>, which is not drawn: {instead}.");
    }
    plain(svg)
}

/// What `svg` draws, in plain shapes, or why it cannot be: one of its units
/// is a point.
pub(crate) fn plain(svg: &str) -> Result<Drawing> {
    let options = Options {
        font_family: "Inter".into(),
        dpi: 72.0,
        ..Options::default()
    };
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &Type,
    };
    let tree = Tree::from_str(svg, &options, &resolvers).context(UNREAD)?;
    let mut shapes = Vec::new();
    group(tree.root(), 1.0, &mut shapes)?;
    let size = (tree.size().width(), tree.size().height());
    Ok(Drawing { shapes, size })
}

/// Adds to `out` the shapes under `from`, shown as strongly as `shown` says.
fn group(from: &Group, shown: f32, out: &mut Vec<Shape>) -> Result<()> {
    if from.mask().is_some() || !from.filters().is_empty() {
        bail!("It has a mask or a filter: draw plain shapes.");
    }
    if out.len() > SHAPES {
        bail!("It has too many shapes: at most {SHAPES}.");
    }
    let shown = shown * from.opacity().get();
    let before = out.len();
    from.children()
        .iter()
        .try_for_each(|node| match node {
            Node::Image(_) => bail!("It has an image: draw plain shapes."),
            Node::Text(text) => group(text.flattened(), shown, out),
            Node::Group(inner) => group(inner, shown, out),
            Node::Path(path) => laid(path, shown, out),
        })?;
    let Some(clip) = from.clip_path() else {
        return Ok(());
    };
    let frame = frame(clip, from.abs_transform());
    let inside = |shape: Shape| {
        let path = cut(shape.path, frame?)?;
        Some(Shape { path, ..shape })
    };
    let drawn = out.split_off(before);
    out.extend(
        drawn
            .into_iter()
            .filter_map(inside),
    );
    Ok(())
}

/// The bounds of what `clip` lets be seen of a group that `at` places, if it
/// lets anything be.
fn frame(clip: &ClipPath, at: Transform) -> Option<Rect> {
    let own = clip
        .root()
        .abs_bounding_box()?
        .transform(at.pre_concat(clip.transform()))?;
    match clip.clip_path() {
        Some(other) => frame(other, at)?.intersect(&own),
        None => Some(own),
    }
}

/// What of `path` is inside `frame`, if anything.
fn cut(path: Path, frame: Rect) -> Option<Path> {
    let bounds = path.bounds();
    if frame.intersect(&bounds) == Some(bounds) {
        return Some(path);
    }
    let mut out = PathBuilder::new();
    contours(&path)
        .into_iter()
        .map(|contour| {
            SIDES
                .iter()
                .fold(contour, |left, side| {
                    trimmed(&left, |at| side(frame, at))
                })
        })
        .for_each(|contour| outline(&mut out, &contour));
    out.finish()
}

/// The corners of each contour of `path`, its curves taken as short lines.
fn contours(path: &Path) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = Vec::new();
    path.segments()
        .for_each(|segment| match segment {
            PathSegment::CubicTo(a, b, to) => bend(&mut out, &[a, b, to]),
            PathSegment::QuadTo(a, to) => bend(&mut out, &[a, to]),
            PathSegment::LineTo(to) => bend(&mut out, &[to]),
            PathSegment::MoveTo(to) => out.push(vec![to]),
            PathSegment::Close => {},
        });
    out
}

/// Takes the last of `contours` on along the curve that `pulls` end.
fn bend(contours: &mut [Vec<Point>], pulls: &[Point]) {
    let Some(contour) = contours.last_mut() else {
        return;
    };
    let from = contour.last().copied();
    let curve: Vec<Point> = from
        .into_iter()
        .chain(pulls.iter().copied())
        .collect();
    let steps = if pulls.len() == 1 { 1 } else { STEPS };
    contour.extend(
        (1..=steps).map(|n| along(&curve, f32::from(n) / f32::from(steps))),
    );
}

/// The point `part` of the way along `curve`, as its points pull it.
fn along(curve: &[Point], part: f32) -> Point {
    match curve {
        [] => Point::zero(),
        [only] => *only,
        _ => {
            let nearer: Vec<Point> = curve
                .windows(2)
                .map(|two| between(two[0], two[1], part))
                .collect();
            along(&nearer, part)
        },
    }
}

/// The point `part` of the way from `a` to `b`.
fn between(a: Point, b: Point, part: f32) -> Point {
    let way = |from: f32, to: f32| from + (to - from) * part;
    Point::from_xy(way(a.x, b.x), way(a.y, b.y))
}

/// `contour` cut off along the line where `inside` is nothing.
fn trimmed(contour: &[Point], inside: impl Fn(Point) -> f32) -> Vec<Point> {
    let from = contour
        .last()
        .into_iter()
        .chain(contour);
    from.zip(contour)
        .flat_map(|(from, to)| {
            let (a, b) = (inside(*from), inside(*to));
            let crosses = (a < 0.0) != (b < 0.0);
            let edge = crosses.then(|| between(*from, *to, a / (a - b)));
            let corner = (b >= 0.0).then_some(*to);
            edge.into_iter().chain(corner)
        })
        .collect()
}

/// Adds `contour` to `out`, closed.
fn outline(out: &mut PathBuilder, contour: &[Point]) {
    let [first, rest @ ..] = contour else {
        return;
    };
    out.move_to(first.x, first.y);
    rest.iter()
        .for_each(|to| out.line_to(to.x, to.y));
    out.close();
}

/// Adds to `out` what `path` fills and the line along it.
fn laid(path: &usvg::Path, shown: f32, out: &mut Vec<Shape>) -> Result<()> {
    if !path.is_visible() {
        return Ok(());
    }
    let filled = path
        .fill()
        .map(|fill| filled(path, fill, shown))
        .transpose()?;
    let traced = path
        .stroke()
        .map(|line| traced(path, line, shown))
        .transpose()?;
    let both = match path.paint_order() {
        PaintOrder::FillAndStroke => [filled, traced],
        PaintOrder::StrokeAndFill => [traced, filled],
    };
    out.extend(
        both.into_iter()
            .flatten()
            .flatten(),
    );
    Ok(())
}

/// What `path` encloses, as `fill` has it.
fn filled(path: &usvg::Path, fill: &Fill, shown: f32) -> Result<Option<Shape>> {
    let rgb = rgb(fill.paint(), shown * fill.opacity().get())?;
    let rule = match fill.rule() {
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
        usvg::FillRule::NonZero => FillRule::Winding,
    };
    let placed = path
        .data()
        .clone()
        .transform(path.abs_transform());
    Ok(placed.map(|path| Shape { rule, path, rgb }))
}

/// The shape around the line `line` draws along `path`.
fn traced(
    path: &usvg::Path,
    line: &Stroke,
    shown: f32,
) -> Result<Option<Shape>> {
    let rgb = rgb(line.paint(), shown * line.opacity().get())?;
    let at = path.abs_transform();
    let (wide, tall) = at.get_scale();
    let scale = wide.max(tall);
    let dash: f32 = line
        .dasharray()
        .unwrap_or_default()
        .iter()
        .sum();
    if line.dasharray().is_some() && dash * scale < DASH {
        bail!("It has dashes too short to see: draw a whole line.");
    }
    let line = line.to_tiny_skia();
    let along: Option<Path> = match &line.dash {
        Some(dash) => path
            .data()
            .dash(dash, FINE * scale),
        None => Some(path.data().clone()),
    };
    let placed = along
        .and_then(|along| along.stroke(&line, FINE * scale))
        .and_then(|around| around.transform(at));
    let rule = FillRule::Winding;
    Ok(placed.map(|path| Shape { rule, path, rgb }))
}

/// The one colour of `paint`, shown as strongly as `shown` says on white.
fn rgb(paint: &Paint, shown: f32) -> Result<u32> {
    let Paint::Color(color) = paint else {
        bail!(
            "It has a gradient or a pattern: draw plain shapes in one colour \
             each. What is there again and again is drawn once, as a tile."
        );
    };
    let on_white = |part: u8| {
        let paler = 255.0 - (255.0 - f32::from(part)) * shown;
        paler.round() as u8
    };
    let [r, g, b] = [color.red, color.green, color.blue].map(on_white);
    Ok(u32::from_be_bytes([0, r, g, b]))
}

impl Type {
    /// The face for `family`, slanted or not, if it is one there is.
    fn face(family: &FontFamily, slanted: bool) -> Option<&'static [u8]> {
        let serif = if slanted { faces::ITALIC } else { faces::LITERATA };
        match family {
            FontFamily::Named(name) => match name.to_lowercase().as_str() {
                "jetbrains mono" => Some(faces::MONO),
                "literata" => Some(serif),
                "inter" => Some(faces::INTER),
                _ => None,
            },
            FontFamily::SansSerif => Some(faces::INTER),
            FontFamily::Monospace => Some(faces::MONO),
            FontFamily::Serif => Some(serif),
            _ => None,
        }
    }
}

impl FontResolver for Type {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        let slanted = font.style() != FontStyle::Normal;
        let face = font
            .families()
            .iter()
            .find_map(|family| Type::face(family, slanted))
            .unwrap_or(faces::INTER);
        let n = FACES
            .iter()
            .position(|has| std::ptr::eq(*has, face))?;
        Some(FontKey(n as u64))
    }

    fn select_fallback(
        &self,
        c: char,
        _: &Font,
        used: &[FontKey],
    ) -> Option<FontKey> {
        let has = |face: &&[u8]| {
            FontRef::new(face).is_ok_and(|font| font.charmap().map(c).is_some())
        };
        FACES
            .iter()
            .zip((0..).map(FontKey))
            .find(|(face, key)| !used.contains(key) && has(face))
            .map(|(_, key)| key)
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        let face = FACES.get(usize::try_from(key.0).ok()?)?;
        Some(FontData::new(*face, 0))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::backdrop::Again;
    use tiny_skia::Color;
    use tiny_skia::Pixmap;

    fn svg(size: (u32, u32), inside: &str) -> String {
        let (wide, tall) = size;
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             viewBox=\"0 0 {wide} {tall}\">{inside}</svg>"
        )
    }

    /// How red each pixel of what `inside` draws is, two pixels a point, on
    /// white.
    fn seen(inside: &str) -> impl Fn(u32, u32) -> [u8; 3] {
        let drawing = plain(&svg((100, 50), inside)).unwrap();
        let drawing = Drawing::read(drawing.svg().as_bytes()).unwrap();
        let mut out = Pixmap::new(200, 100).unwrap();
        out.fill(Color::WHITE);
        let at = Transform::from_scale(2.0, 2.0);
        drawing.paint(&mut out.as_mut(), at, Again::Never);
        move |x, y| {
            let at = out.pixel(x, y).unwrap();
            [at.red(), at.green(), at.blue()]
        }
    }

    const WHITE: [u8; 3] = [255; 3];

    #[test]
    fn shapes_land_through_their_groups_in_their_colours() {
        let at = seen(
            "<g transform=\"translate(10 5) scale(2)\" fill=\"#0000ff\">\
             <rect width=\"10\" height=\"5\"/></g>\
             <rect x=\"60\" width=\"20\" height=\"20\" opacity=\"0.5\"/>",
        );
        assert_eq!(
            (at(22, 12), at(58, 28)),
            ([0, 0, 255], [0, 0, 255])
        );
        assert_eq!((at(18, 12), at(62, 28)), (WHITE, WHITE));
        assert_eq!(at(140, 20), [128; 3], "half seen through");
    }

    #[test]
    fn a_line_is_the_shape_around_it_dashes_and_all() {
        let at = seen(
            "<path d=\"M0 10H100\" stroke=\"red\" stroke-width=\"4\"/>\
             <path d=\"M5 30H100\" stroke=\"black\" stroke-width=\"4\" \
             stroke-linecap=\"round\" stroke-dasharray=\"0 20\"/>",
        );
        let red = [255, 0, 0];
        assert_eq!((at(5, 17), at(195, 22)), (red, red));
        assert_eq!((at(5, 14), at(5, 25)), (WHITE, WHITE));
        assert_eq!((at(10, 60), at(50, 60)), ([0; 3], [0; 3]), "dots");
        assert_eq!(at(30, 60), WHITE, "and nothing between");
    }

    #[test]
    fn what_a_frame_hides_is_cut_off() {
        let framed = "<svg x=\"20\" y=\"10\" width=\"40\" height=\"20\" \
             viewBox=\"50 0 40 20\"><path d=\"M0 5H200V15H0Z\"/></svg>";
        let at = seen(framed);
        assert_eq!((at(42, 40), at(117, 40)), ([0; 3], [0; 3]));
        assert_eq!((at(37, 40), at(123, 40)), (WHITE, WHITE));
        let round = "<svg x=\"20\" width=\"10\" height=\"40\" \
             viewBox=\"0 0 10 40\"><circle cx=\"10\" cy=\"20\" r=\"9\"/>\
             <path d=\"M50 0H60V9H50Z\"/></svg>";
        let half = plain(&svg((100, 50), round)).unwrap();
        assert_eq!(half.shapes.len(), 1, "nothing of what is outside");
        let bounds = half.shapes[0].path.bounds();
        let near = |a: f32, b: f32| (a - b).abs() < 0.1;
        assert!(
            near(bounds.left(), 21.0) && near(bounds.right(), 30.0),
            "{bounds:?}"
        );
        assert!(near(bounds.height(), 18.0), "round as it was");
        let twice = "<clipPath id=\"a\"><path d=\"M0 0H30V50H0Z\"/></clipPath>\
             <clipPath id=\"b\" clip-path=\"url(#a)\">\
             <path d=\"M10 0H90V50H10Z\"/></clipPath>\
             <rect clip-path=\"url(#b)\" width=\"99\" height=\"50\"/>";
        let bounds = plain(&svg((100, 50), twice))
            .unwrap()
            .shapes[0]
            .path
            .bounds();
        assert_eq!((bounds.left(), bounds.right()), (10.0, 30.0));
    }

    #[test]
    fn text_is_set_in_the_type_there_is() {
        let ink = |family: &str, text: &str| {
            let text = format!(
                "<text x=\"5\" y=\"30\" font-size=\"20\" \
                 font-family=\"{family}\">{text}</text>"
            );
            plain(&svg((100, 50), &text)).unwrap()
        };
        let inter = ink("Inter", "Monday");
        let bounds = inter.shapes[0].path.bounds();
        assert!(
            bounds.left() > 5.0 && bounds.width() > 40.0,
            "{bounds:?}"
        );
        assert_eq!(ink("Helvetica, sans-serif", "Monday"), inter);
        assert_eq!(
            ink("Comic Sans", "Monday"),
            inter,
            "for want of it"
        );
        assert_ne!(ink("Georgia, serif", "Monday"), inter);
        assert_ne!(ink("monospace", "Monday"), inter);
        assert_eq!(
            ink("serif", "ℝ").shapes.len(),
            1,
            "of another face"
        );
        let bold = "<text y=\"30\" font-weight=\"700\">M</text>";
        let plainly = "<text y=\"30\">M</text>";
        let drawn = |text| plain(&svg((100, 50), text)).unwrap();
        assert_ne!(drawn(bold), drawn(plainly));
    }

    #[test]
    fn a_unit_is_a_point_and_an_inch_is_seventy_two() {
        let size = |attributes: &str| {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" {attributes}/>"
            );
            plain(&svg).unwrap().size
        };
        assert_eq!(size("viewBox=\"0 0 509 679\""), (509.0, 679.0));
        assert_eq!(
            size("width=\"2in\" height=\"72pt\""),
            (144.0, 72.0)
        );
    }

    #[test]
    fn what_is_not_plain_is_refused_and_nothing_is_looked_up() {
        let refused = |inside: &str| {
            plain(&svg((9, 9), inside))
                .unwrap_err()
                .to_string()
        };
        let fill = "<rect width=\"9\" height=\"9\" fill=\"url(#a)\"/>";
        let gradient = format!(
            "<linearGradient id=\"a\"><stop/><stop offset=\"1\" \
             stop-color=\"red\"/></linearGradient>{fill}"
        );
        assert!(refused(&gradient).contains("gradient"));
        let dash = "<path d=\"M0 1H9\" stroke=\"red\" \
                    stroke-dasharray=\"0.01\"/>";
        assert!(refused(dash).contains("dashes"));
        assert!(plain("<svg").is_err() && plain("a drawing").is_err());
        let image = "<image href=\"/etc/hosts\" width=\"9\" height=\"9\"/>";
        let looked = plain(&svg((9, 9), image));
        assert!(looked.is_ok_and(|drawing| drawing.shapes.is_empty()));
    }

    #[test]
    fn what_would_be_left_out_unsaid_is_refused() {
        let why = |inside: &str| {
            let inside = format!("<rect width=\"9\" height=\"9\"/>{inside}");
            let drawn = whole(&svg((100, 50), &inside));
            drawn
                .err()
                .map(|why| format!("{why:#}"))
                .unwrap_or_default()
        };
        let clip = "<clipPath id=\"c\"><circle r=\"9\"/></clipPath>";
        assert!(why(clip).contains("<clipPath>"), "{}", why(clip));
        assert!(why("<image href=\"a.png\"/>").contains("<image>"));
        let words = "<foreignObject><p>Hello</p></foreignObject>";
        assert!(why(words).contains("<text>"));
        assert_eq!(why("<text y=\"30\">&lt;image&gt;</text>"), "");
        assert!(whole("<svg").is_err());
    }

    #[test]
    fn a_drawing_may_say_what_kind_of_file_it_is() {
        let drawing = "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.1//EN' \
                       'http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd'>\
                       <svg xmlns='http://www.w3.org/2000/svg' width='10' \
                       height='10'><rect width='5' height='5'/></svg>";
        assert_eq!(
            whole(drawing)
                .unwrap()
                .shapes
                .len(),
            1
        );
    }
}
