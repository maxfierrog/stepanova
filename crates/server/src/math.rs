//! # Math Module
//!
//! Formulas drawn by MathJax, run by Node with the MathJax installed in a
//! given directory. One Node process draws every formula, started at the
//! first and again if it ever stops. MathJax measures in ex; a figure is
//! sized as it would sit in text set at 12 points, where an ex is half an
//! em. Its SVG is flattened into one path in a plain view box, all a device
//! needs to draw it. A formula MathJax cannot read is not drawn.

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;

use anyhow::Result;
use anyhow::anyhow;
use serde_json::Value;
use serde_json::json;
use stepanova_core::geom::Sp;
use usvg::Group;
use usvg::Node;
use usvg::Options;
use usvg::Resolvers;
use usvg::Tree;
use usvg::tiny_skia_path::PathSegment;

use crate::reply::Formula;

/* CONSTANTS */

const SCRIPT: &str = include_str!("mathjax.js");
/// Scaled points per ex, in text set at 12 points.
const EX: f64 = 6.0 * 65_536.0;

/* API STRUCTURES */

/// MathJax, installed under `modules`.
pub struct MathJax {
    running: Mutex<Option<Running>>,
    modules: PathBuf,
}

/// The Node process drawing formulas, and its lines in and out.
struct Running {
    output: BufReader<ChildStdout>,
    input: ChildStdin,
    child: Child,
}

/* IMPLEMENTATIONS */

impl MathJax {
    /// MathJax installed in the `node_modules` under `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            modules: dir.join("node_modules"),
            running: Mutex::new(None),
        }
    }

    /// Formula `tex`, set apart if `display`, drawn; nothing if it cannot
    /// be.
    pub fn draw(&self, tex: &str, display: bool) -> Option<Formula> {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if running.is_none() {
            *running = self.start().ok();
        }
        let answer = running
            .as_mut()
            .map(|node| ask(node, tex, display))?;
        match answer {
            Ok(answer) => drawn(&answer),
            Err(_) => {
                *running = None;
                None
            },
        }
    }

    fn start(&self) -> Result<Running> {
        let mut child = Command::new("node")
            .args(["-e", SCRIPT])
            .env("NODE_PATH", &self.modules)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("No input."))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("No output."))?;
        let output = BufReader::new(output);
        Ok(Running {
            output,
            input,
            child,
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What Node answers when asked to draw `tex`.
fn ask(node: &mut Running, tex: &str, display: bool) -> Result<Value> {
    let request = json!({ "tex": tex, "display": display });
    writeln!(node.input, "{request}")?;
    node.input.flush()?;
    let mut line = String::new();
    if node.output.read_line(&mut line)? == 0 {
        return Err(anyhow!("MathJax stopped."));
    }
    Ok(serde_json::from_str(&line)?)
}

/// The formula `answer` describes, unless it is an error.
fn drawn(answer: &Value) -> Option<Formula> {
    let svg = flat(answer["svg"].as_str()?)?;
    let sp = |ex: f64| Sp((ex * EX).round() as i64);
    let measure = |key: &str| answer[key].as_f64();
    Some(Formula {
        svg: svg.as_bytes().to_vec(),
        height: sp(measure("height")?),
        width: sp(measure("width")?),
        depth: sp(-measure("align")?),
    })
}

/// `svg` as one path in a plain SVG, every shape in it taken out through
/// its transforms, in a view box as large as the picture: all a device
/// needs to draw a formula.
fn flat(svg: &str) -> Option<String> {
    let resolvers = Resolvers::default();
    let tree = Tree::from_str(svg, &Options::default(), &resolvers).ok()?;
    let mut d = String::new();
    paths(tree.root(), &mut d);
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\"><path d=\"{d}\"/></svg>"
    ))
}

/// Writes the paths under `group` to `d`, where they land.
fn paths(group: &Group, d: &mut String) {
    group
        .children()
        .iter()
        .for_each(|node| match node {
            Node::Group(inner) => paths(inner, d),
            Node::Path(path) => {
                if let Some(placed) = path
                    .data()
                    .clone()
                    .transform(path.abs_transform())
                {
                    placed
                        .segments()
                        .for_each(|segment| segment_to(d, segment));
                }
            },
            _ => {},
        });
}

/// Writes `segment` to `d` as path data.
fn segment_to(d: &mut String, segment: PathSegment) {
    let step = match segment {
        PathSegment::CubicTo(a, b, p) => {
            format!("C{} {} {} {} {} {}", a.x, a.y, b.x, b.y, p.x, p.y)
        },
        PathSegment::QuadTo(a, p) => {
            format!("Q{} {} {} {}", a.x, a.y, p.x, p.y)
        },
        PathSegment::MoveTo(p) => format!("M{} {}", p.x, p.y),
        PathSegment::LineTo(p) => format!("L{} {}", p.x, p.y),
        PathSegment::Close => "Z".to_owned(),
    };
    d.push_str(&step);
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;

    #[test]
    fn formulas_are_drawn_when_mathjax_is_there() {
        let Ok(dir) = env::var("STEPANOVA_MATHJAX") else {
            return;
        };
        let math = MathJax::new(PathBuf::from(dir));
        let inline = math
            .draw("x^2 + \\frac{1}{y}", false)
            .unwrap();
        let svg = String::from_utf8_lossy(&inline.svg).into_owned();
        assert!(
            svg.starts_with("<svg") && svg.contains("d=\"M"),
            "{svg}"
        );
        assert!(inline.width.0 > 0 && inline.height.0 > 0);
        assert!(
            inline.depth.0 > 0,
            "a fraction reaches below the line"
        );
        assert!(
            math.draw("\\frac{1}{", true)
                .is_none(),
            "unreadable"
        );
        assert!(
            math.draw("\\sum_i i", true)
                .is_some(),
            "and on after it"
        );
    }

    #[test]
    fn an_answer_is_read_in_scaled_points() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10' width='10' height='10'><g transform='translate(2,3)'><rect width='4' height='1'/></g></svg>";
        let answer =
            json!({ "svg": svg, "width": 2.0, "height": 1.0, "align": -0.5 });
        let formula = drawn(&answer).unwrap();
        assert_eq!(formula.width, Sp((2.0 * EX) as i64));
        assert_eq!(formula.depth, Sp((0.5 * EX) as i64));
        assert!(drawn(&json!({ "error": "no" })).is_none());
        let flat = String::from_utf8(formula.svg).unwrap();
        assert!(flat.contains("viewBox=\"0 0 10 10\""), "{flat}");
        assert!(
            flat.contains("M2 3"),
            "the rect moved by its group: {flat}"
        );
    }
}
