//! # Math Module
//!
//! Formulas drawn by MathJax, run by Node with the MathJax installed in a
//! given directory. One Node process draws every formula, started at the
//! first and again if it ever stops. What a formula names or defines is
//! known to those after it in the same text, and forgotten with that.
//! MathJax measures in ex; a figure is
//! sized as it would sit in text set at 12 points, where an ex is half an
//! em. Its SVG is flattened into one path in a plain view box, all a device
//! needs to draw it. A formula MathJax cannot read is not drawn, nor one it
//! takes longer than [`DEADLINE`] to draw: Node is stopped, and started
//! again for the next.

use std::env;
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
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use serde_json::Value;
use serde_json::json;
use stepanova_core::geom::Sp;
use stepanova_core::richtext::svg;
use usvg::Group;
use usvg::Node;
use usvg::Options;
use usvg::Resolvers;
use usvg::Tree;
use usvg::tiny_skia_path::PathSegment;

use crate::locked;
use crate::reply::Formula;
use crate::reply::Tex;

/* CONSTANTS */

const SCRIPT: &str = include_str!("mathjax.js");
/// Scaled points per ex, in text set at 12 points.
const EX: f64 = 6.0 * 65_536.0;
/// The longest a formula may take to draw.
const DEADLINE: Duration = Duration::from_secs(10);

/* API STRUCTURES */

/// MathJax, installed under `modules`.
pub struct MathJax {
    running: Mutex<Option<Running>>,
    modules: PathBuf,
}

/// The Node process drawing formulas, its line in, and its lines out as a
/// thread reads them.
struct Running {
    output: Receiver<String>,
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

    /// Each of `texs`, the formulas of one text, drawn; nothing for one that
    /// cannot be.
    pub fn draw(&self, texs: &[Tex]) -> Vec<Option<Formula>> {
        let mut running = locked(&self.running);
        texs.iter()
            .enumerate()
            .map(|(n, tex)| self.drawn(&mut running, (tex, n == 0)))
            .collect()
    }

    /// Formula `tex`, the `first` of its text or not, drawn by the process
    /// `running`, or by another if that stopped.
    fn drawn(
        &self,
        running: &mut Option<Running>,
        (tex, first): (&Tex, bool),
    ) -> Option<Formula> {
        if running.is_none() {
            *running = self.start().ok();
        }
        let answer = running
            .as_mut()
            .map(|node| ask(node, (tex, first), DEADLINE))?;
        match answer {
            Ok(answer) => described(&answer),
            Err(_) => {
                *running = None;
                None
            },
        }
    }

    fn start(&self) -> Result<Running> {
        let mut node = Command::new("node");
        let path = env::var_os("PATH").unwrap_or_default();
        node.args(["-e", SCRIPT])
            .env_clear()
            .env("PATH", path)
            .env("NODE_PATH", &self.modules);
        run(node)
    }
}

/// `command` started, talking through its lines in and out.
fn run(mut command: Command) -> Result<Running> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let input = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("No input."))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("No output."))?;
    let (lines, output) = channel();
    thread::spawn(move || forward(BufReader::new(stdout), &lines));
    Ok(Running {
        output,
        input,
        child,
    })
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What Node answers when asked to draw `tex`, the `first` of its text or
/// not, within `deadline`.
fn ask(
    node: &mut Running,
    (tex, first): (&Tex, bool),
    deadline: Duration,
) -> Result<Value> {
    let (tex, display) = (&tex.tex, tex.display);
    let request = json!({ "tex": tex, "display": display, "first": first });
    writeln!(node.input, "{request}")?;
    node.input.flush()?;
    let line = match node.output.recv_timeout(deadline) {
        Err(RecvTimeoutError::Disconnected) => bail!("MathJax stopped."),
        Err(RecvTimeoutError::Timeout) => bail!("MathJax took too long."),
        Ok(line) => line,
    };
    Ok(serde_json::from_str(&line)?)
}

/// Sends each line of `output` to `lines` until either ends.
fn forward(output: BufReader<ChildStdout>, lines: &Sender<String>) {
    output
        .lines()
        .map_while(Result::ok)
        .try_for_each(|line| lines.send(line))
        .unwrap_or_default();
}

/// The formula `answer` describes, unless it is an error: as high as it
/// says, and as wide as its picture then is, as one with a number at its
/// side says only that it takes all there is.
fn described(answer: &Value) -> Option<Formula> {
    let (svg, (wide, tall)) = flat(answer["svg"].as_str()?)?;
    let sp = |ex: f64| Sp((ex * EX).round() as i64);
    let measure = |key: &str| answer[key].as_f64();
    let height = measure("height")?;
    Some(Formula {
        width: sp(height * f64::from(wide) / f64::from(tall)),
        depth: sp(-measure("align")?),
        svg: svg.into_bytes(),
        height: sp(height),
    })
}

/// `drawn` as one path in a plain SVG, every shape in it taken out through
/// its transforms, in a view box as large as the picture: all a device
/// needs to draw a formula. And that size.
fn flat(drawn: &str) -> Option<(String, (f32, f32))> {
    let resolvers = Resolvers::default();
    let tree = Tree::from_str(drawn, &Options::default(), &resolvers).ok()?;
    let mut d = String::new();
    paths(tree.root(), &mut d);
    let size = (tree.size().width(), tree.size().height());
    Some((svg(&d, size), size))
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
        assert!(inline.width.0 > 0 && inline.height.0 > 0);
        assert!(
            inline.depth.0 > 0,
            "a fraction reaches below the line"
        );
        assert!(one("\\frac{1}{").is_none(), "unreadable");
        assert!(one("\\sum_i i").is_some(), "and on after it");
        let numbered = one("a = b \\tag{1}").unwrap();
        let bare = one("a = b").unwrap();
        assert!(
            numbered.width.0 < 5 * bare.width.0,
            "{:?} is as wide as it shows",
            numbered.width
        );
        assert_eq!(
            one("\\bm{x}").unwrap().svg,
            one("\\boldsymbol{x}").unwrap().svg
        );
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

    fn tex_of(tex: &str, display: bool) -> Tex {
        let tex = tex.into();
        Tex { display, tex }
    }

    #[test]
    fn a_drawing_that_takes_too_long_is_given_up() {
        let mut sleeper = Command::new("sleep");
        sleeper.arg("30");
        let mut node = run(sleeper).unwrap();
        let wait = Duration::from_millis(100);
        let asked = ask(&mut node, (&tex_of("x", false), true), wait);
        let error = asked.unwrap_err().to_string();
        assert_eq!(error, "MathJax took too long.");
    }

    #[test]
    fn an_answer_is_read_in_scaled_points() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10' width='10' height='10'><g transform='translate(2,3)'><rect width='4' height='1'/></g></svg>";
        let answer = json!({ "svg": svg, "height": 2.0, "align": -0.5 });
        let formula = described(&answer).unwrap();
        assert_eq!(formula.width, Sp((2.0 * EX) as i64));
        assert_eq!(formula.depth, Sp((0.5 * EX) as i64));
        assert!(described(&json!({ "error": "no" })).is_none());
        let flat = String::from_utf8(formula.svg).unwrap();
        assert!(flat.contains("viewBox=\"0 0 10 10\""), "{flat}");
        assert!(
            flat.contains("M2 3"),
            "the rect moved by its group: {flat}"
        );
    }
}
