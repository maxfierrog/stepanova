//! # Math Module
//!
//! Formulas drawn by MathJax, run by Node with the MathJax installed in a given
//! directory. One Node process draws every formula, one line each way. What a
//! formula names or defines is known to those after it in the same text, and
//! forgotten with that. MathJax measures in ex; a figure is sized as it would
//! sit in text set at 12 points, where an ex is half an em. Its SVG is
//! flattened into one path in a plain view box, all a device needs to draw it.
//! A formula MathJax cannot read is not drawn, nor one that takes more than
//! [`LIMITS`].

use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use serde_json::json;
use stepanova_core::geom::Sp;
use stepanova_draw::drawing::Drawing;
use stepanova_draw::drawing::Shape;
use stepanova_draw::drawing::data;
use stepanova_draw::drawing::path;
use tiny_skia::FillRule;

use crate::apart::Aide;
use crate::apart::Limits;
use crate::confine::sealed;
use crate::locked;
use crate::log;
use crate::plain::plain;
use crate::reply::Formula;
use crate::reply::Tex;
use crate::shelf::clipped;
use crate::work::SHORT;

/* CONSTANTS */

const SCRIPT: &str = include_str!("mathjax.js");
const NODE: &str = "node";
/// Scaled points per ex, in text set at 12 points.
const EX: f64 = 6.0 * 65_536.0;
/// The most memory Node may take, and how long a formula may to draw.
const LIMITS: Limits = (1 << 30, Duration::from_secs(10));

/* API STRUCTURES */

/// MathJax, as Node runs it.
pub struct MathJax {
    node: Mutex<Aide>,
}

/* IMPLEMENTATIONS */

impl MathJax {
    /// MathJax installed in the `node_modules` under `dir`: in a sandbox if
    /// Node draws there, which it does not where what is called so only
    /// starts another.
    pub fn new(dir: PathBuf) -> Self {
        let whole = |path: PathBuf| path.canonicalize().ok();
        let path = env::var_os("PATH").unwrap_or_default();
        let modules = dir.join("node_modules");
        let modules = whole(modules.clone()).unwrap_or(modules);
        let node = |mut command: Command| {
            command
                .args(["-e", SCRIPT])
                .env_clear()
                .env("PATH", &path)
                .env("NODE_PATH", &modules);
            Aide::new(command, Vec::new(), LIMITS)
        };
        let held = env::split_paths(&path)
            .find_map(|folder| whole(folder.join(NODE)))
            .and_then(|program| sealed(&program, &modules))
            .map(node)
            .and_then(|mut node| {
                let tried = node.ask(&json!({ "tex": "x", "first": true }));
                tried.is_ok().then_some(node)
            });
        let node = held.unwrap_or_else(|| {
            log("formulas are drawn without a sandbox");
            node(Command::new(NODE))
        });
        Self {
            node: Mutex::new(node),
        }
    }

    /// Each of `texs`, the formulas of one text, drawn; nothing for one that
    /// cannot be.
    pub fn draw(&self, texs: &[Tex]) -> Vec<Option<Formula>> {
        let mut node = locked(&self.node);
        texs.iter()
            .enumerate()
            .map(|(n, Tex { tex, display })| {
                let first = n == 0;
                let question =
                    json!({ "tex": tex, "display": display, "first": first });
                let answer = node.ask(&question);
                let answer = answer.inspect_err(|e| {
                    let start = clipped(tex, SHORT);
                    log(format_args!("the formula {start:?}: {e:#}"));
                });
                described(&answer.ok()?, tex)
            })
            .collect()
    }
}

/// The formula `answer` describes, unless it is an error: as high as it
/// says, and as wide as its picture then is, as one with a number at its
/// side says only that it takes all there is. It says that it is of `tex`.
fn described(answer: &Value, tex: &str) -> Option<Formula> {
    let whole = flat(answer["svg"].as_str()?)?;
    let (wide, tall) = whole.size;
    let sp = |ex: f64| Sp((ex * EX).round() as i64);
    let measure = |key: &str| answer[key].as_f64();
    let height = measure("height")?;
    Some(Formula {
        width: sp(height * f64::from(wide) / f64::from(tall)),
        depth: sp(-measure("align")?),
        svg: whole.sourced(tex).into_bytes(),
        height: sp(height),
    })
}

/// `drawn` as one path, as large as the picture: all a device needs to draw a
/// formula.
fn flat(drawn: &str) -> Option<Drawing> {
    let drawing = plain(drawn).ok()?;
    let d: String = drawing
        .shapes
        .iter()
        .map(|shape| data(&shape.path))
        .collect();
    Some(Drawing {
        shapes: vec![Shape {
            rule: FillRule::Winding,
            path: path(&d)?,
            rgb: 0,
        }],
        ..drawing
    })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;

    use stepanova_core::backdrop::Again;
    use tiny_skia::Pixmap;
    use tiny_skia::Transform;

    #[test]
    fn formulas_are_drawn_when_mathjax_is_there() {
        let Ok(dir) = env::var("STEPANOVA_MATHJAX") else {
            return;
        };
        let math = MathJax::new(PathBuf::from(dir));
        let draw = |texs: &[(&str, bool)]| {
            let texs: Vec<Tex> = texs
                .iter()
                .map(|(tex, display)| tex_of(tex, *display))
                .collect();
            math.draw(&texs)
        };
        let one = |tex: &str| draw(&[(tex, true)]).remove(0);
        let inline = draw(&[("x^2 + \\frac{1}{y}", false)])
            .remove(0)
            .unwrap();
        let svg = String::from_utf8_lossy(&inline.svg).into_owned();
        assert!(
            svg.starts_with("<svg") && svg.contains("d=\"M"),
            "{svg}"
        );
        assert_eq!(
            Drawing::source(&inline.svg).as_deref(),
            Some("x^2 + \\frac{1}{y}")
        );
        assert!(inline.width.0 > 0 && inline.height.0 > 0);
        assert!(
            inline.depth.0 > 0,
            "a fraction reaches below the line"
        );
        assert!(one("\\frac{1}{").is_none(), "unreadable");
        assert!(one("\\sum_i i").is_some(), "and on after it");
        let stretched = [
            "\\underbrace{a + b + c + d + e + f + g}_{h}",
            "\\xrightarrow{\\text{and so on}}",
        ];
        stretched.iter().for_each(|tex| {
            let drawn = Drawing::read(&one(tex).unwrap().svg).unwrap();
            let ink = drawn.shapes[0].path.bounds();
            let wide = drawn.size.0;
            assert!(
                ink.left() >= -1.0 && ink.right() <= wide + 1.0,
                "{tex} runs past its sides: {ink:?} in {wide}"
            );
        });
        let look = |tex| Drawing::read(&one(tex).unwrap().svg);
        assert_eq!(look("\\bm{x}"), look("\\boldsymbol{x}"));
        assert!(
            one("\\nothing{x}").is_none(),
            "not its name in letters"
        );
        let defines = ("\\newcommand{\\half}{\\frac12} \\half", false);
        let both = draw(&[defines, ("\\half", false)]);
        assert!(
            both.iter().all(Option::is_some),
            "known in its own text"
        );
        assert!(one("\\half").is_none(), "and forgotten with it");
        let named = "x \\label{a}";
        assert!(one(named).is_some() && one(named).is_some());
    }

    #[test]
    fn a_table_is_drawn_with_its_lines_and_what_is_in_it() {
        let Ok(dir) = env::var("STEPANOVA_MATHJAX") else {
            return;
        };
        let math = MathJax::new(PathBuf::from(dir));
        let runs = |tex: &str| {
            let drawn = math
                .draw(&[tex_of(tex, true)])
                .remove(0);
            runs(&Drawing::read(&drawn.unwrap().svg).unwrap())
        };
        let (across, down, _) = runs(
            "\\begin{array}{r|rr} 3 & 2 & 5 \\\\ \\hline & 6 & 3 \\end{array}",
        );
        assert!(across > 0.9 && down > 0.9, "{across}, {down}");
        let (_, down, _) = runs(
            "\\left(\\begin{array}{r|r} 1 & 7 \\\\ 2 & 2 \\end{array}\\right)",
        );
        assert!(down > 0.7, "{down}: more than its brackets");
        let (across, down, dark) = runs(
            "\\begin{array}{|c|c|} \\hline p & q \\\\ \\hline 1 & 0 \\\\ \
             \\hline \\end{array}",
        );
        assert!(across > 0.9 && down > 0.9, "{across}, {down}");
        assert!(dark < 0.3, "{dark}: a frame, and no box");
    }

    #[test]
    fn a_numbered_formula_shows_all_of_itself_and_its_number_beside_it() {
        let Ok(dir) = env::var("STEPANOVA_MATHJAX") else {
            return;
        };
        let math = MathJax::new(PathBuf::from(dir));
        let whole = |tex: &str| {
            let drawn = math
                .draw(&[tex_of(tex, true)])
                .remove(0)
                .unwrap();
            let drawing = Drawing::read(&drawn.svg).unwrap();
            let wide = drawing.size.0;
            let ink = drawing.shapes[0].path.bounds();
            assert!(
                ink.left() >= -1.0 && ink.right() <= wide + 1.0,
                "{tex}: {ink:?} in {wide}"
            );
            (ink.width(), drawn.width.0)
        };
        let number = whole("(1)").0;
        [
            "a = b",
            "\\int_a^b f(x)\\,dx = F(b) - F(a)",
            "f(x) = f(a) + f'(a)(x-a) + \\frac{f''(a)}{2!}(x-a)^2 + \\cdots",
        ]
        .into_iter()
        .for_each(|tex| {
            let (bare, room) = whole(tex);
            let (ink, wide) = whole(&format!("{tex} \\tag{{1}}"));
            assert!(ink > bare + number, "{tex}: beside, not over it");
            assert!(wide < 5 * room, "{tex}: no wider than it shows");
        });
    }

    /// The longest lines of ink across and down `drawing`, as parts of its
    /// width and height, and how much of all of it is ink.
    fn runs(drawing: &Drawing) -> (f32, f32, f32) {
        let scale = 600.0 / drawing.size.0;
        let (w, h) = (600, (drawing.size.1 * scale) as u32);
        let mut sheet = Pixmap::new(w, h).unwrap();
        drawing.paint(
            &mut sheet.as_mut(),
            Transform::from_scale(scale, scale),
            Again::Never,
        );
        let dark = |x, y| sheet.pixel(x, y).unwrap().alpha() > 127;
        let longest = |line: Vec<bool>| {
            line.split(|dark| !dark)
                .map(<[bool]>::len)
                .max()
                .unwrap_or(0) as f32
        };
        let rows = (0..h).map(|y| {
            (0..w)
                .map(|x| dark(x, y))
                .collect()
        });
        let columns = (0..w).map(|x| {
            (0..h)
                .map(|y| dark(x, y))
                .collect()
        });
        let across = rows
            .map(longest)
            .fold(0.0, f32::max);
        let down = columns
            .map(longest)
            .fold(0.0, f32::max);
        let ink = (0..w * h)
            .filter(|at| dark(at % w, at / w))
            .count() as f32;
        (
            across / w as f32,
            down / h as f32,
            ink / (w * h) as f32,
        )
    }

    fn tex_of(tex: &str, display: bool) -> Tex {
        let tex = tex.into();
        Tex { display, tex }
    }

    #[test]
    fn an_answer_is_read_in_scaled_points() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10' width='10' height='10'><g transform='translate(2,3)'><rect width='4' height='1'/></g></svg>";
        let answer = json!({ "svg": svg, "height": 2.0, "align": -0.5 });
        let formula = described(&answer, "x").unwrap();
        assert_eq!(formula.width, Sp((2.0 * EX) as i64));
        assert_eq!(formula.depth, Sp((0.5 * EX) as i64));
        assert!(described(&json!({}), "x").is_none());
        let flat = String::from_utf8(formula.svg).unwrap();
        assert!(flat.contains("viewBox=\"0 0 10 10\""), "{flat}");
        assert!(
            flat.contains("M2 3"),
            "the rect moved by its group: {flat}"
        );
    }
}
