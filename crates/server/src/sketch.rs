//! # Sketch Module
//!
//! Drawings as the agent writes them, in SVG or in Mermaid, made into plain
//! shapes by a program of their own, as either can be written to be drawn
//! for ever. Those of an answer stand in its Markdown, each in a block of
//! code that says which it is written in, so that whoever reads the answer
//! again reads what was drawn; a device shows the shapes.

use std::array;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use mermaid_rs_renderer::LayoutConfig;
use mermaid_rs_renderer::RenderOptions;
use mermaid_rs_renderer::Theme;
use mermaid_rs_renderer::render_strict;
use serde_json::Value;
use stepanova_core::backdrop::Again;
use stepanova_draw::drawing::Drawing;
use tiny_skia::Color;
use tiny_skia::Pixmap;
use tiny_skia::Transform;

use crate::apart::Aide;
use crate::apart::Limits;
use crate::apart::Task;
use crate::apart::answer;
use crate::apart::given;
use crate::plain::plain;
use crate::plain::whole;

/* CONSTANTS */

/// The most characters one is written in, and its shapes are kept in.
const SOURCE: usize = 200_000;
const DRAWN: usize = 2_000_000;
/// The same of one in an answer, which is read again with every question
/// after it, and painted whenever the page moves.
const WRITTEN: usize = 40_000;
const SHOWN: usize = 500_000;
/// The longest and the shortest side of one, in points: one that is there
/// again and again would else be drawn too often.
const LONGEST: f32 = 3_000.0;
const SHORTEST: f32 = 8.0;
/// The most memory one may take to draw, in bytes, and how long.
const LIMITS: Limits = (1 << 30, Duration::from_secs(10));
/// How wide an answer is, in points, its text set at 12.
const ANSWER: f32 = 600.0;
/// The size of a diagram's text, and of a pie's title, in points.
const TEXT: f32 = 12.0;
const TITLE: f32 = 15.0;
/// The longest side of a picture of one, in pixels, and the most of them to
/// a point.
const PICTURE: f32 = 1_500.0;
const SHARP: f32 = 2.0;
/// What a block of code is fenced with.
const FENCE: &str = "```";
/// The greys of a diagram: its lines, the edges of what holds others, the
/// ground of that, and what is set off from its ground.
const INK: &str = "#000000";
const EDGE: &str = "#999999";
const GROUND: &str = "#f4f4f4";
const TINT: &str = "#e8e8e8";
const PAPER: &str = "#ffffff";
/// The greys of a pie's slices, one after another, each far from those
/// beside it, and pale enough to read black on.
const SLICES: [&str; 6] = [
    "#c4c4c4", "#8a8a8a", "#e2e2e2", "#a6a6a6", "#d2d2d2", "#979797",
];
/// What starts a part of a sequence that is in a frame, and what ends it.
const FRAMES: [&str; 6] = ["critical", "break", "loop", "alt", "opt", "par"];
const END: &str = "end";
const NOTE: &str = "note";

/* ENUMERATIONS */

/// What a drawing is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// What a diagram shows, for it to be laid out.
    Mermaid,
    /// Its shapes.
    Svg,
}

/* API STRUCTURES */

/// A drawing for an answer.
#[derive(Clone)]
pub(crate) struct Sketch {
    pub(crate) drawing: Drawing,
    source: String,
    script: Script,
}

/* IMPLEMENTATIONS */

impl Script {
    /// What code in `lang` is, if it is a drawing.
    pub fn named(lang: &str) -> Option<Self> {
        match lang.trim() {
            "mermaid" => Some(Script::Mermaid),
            "svg" => Some(Script::Svg),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Script::Mermaid => "mermaid",
            Script::Svg => "svg",
        }
    }

    /// What `source` draws, or why it cannot be.
    fn plain(self, source: &str) -> Result<Drawing> {
        match self {
            Script::Mermaid => diagram(source),
            Script::Svg => whole(source),
        }
    }

    /// What `source` draws, made out by a program of its own, or why it
    /// cannot be.
    pub(crate) fn drawn(self, source: &str) -> Result<Drawing> {
        if source.len() > SOURCE {
            bail!("It is too long: at most {SOURCE} characters.");
        }
        let source = source.as_bytes();
        let drawing = Aide::at(Task::Draw(self), source, LIMITS)?
            .ask(&Value::Null)?
            .as_str()
            .and_then(|svg| Drawing::read(svg.as_bytes()))
            .context("It cannot be drawn.")?;
        let (wide, tall) = drawing.size;
        if drawing.shapes.is_empty() {
            bail!("It draws nothing.");
        }
        if wide.max(tall) > LONGEST || wide.min(tall) < SHORTEST {
            bail!(
                "It is {wide} by {tall} points: each side is to be from \
                 {SHORTEST} to {LONGEST}."
            );
        }
        Ok(drawing)
    }
}

impl Sketch {
    /// What `source`, written in `script`, draws for an answer, or why it
    /// cannot be.
    pub(crate) fn of(script: Script, source: &str) -> Result<Self> {
        if source.len() > WRITTEN {
            bail!("It is too long: at most {WRITTEN} characters.");
        }
        if source.contains(FENCE) {
            bail!("It may not hold {FENCE}.");
        }
        let drawing = script.drawn(source)?;
        if drawing.svg().len() > SHOWN {
            bail!("It holds too much to draw.");
        }
        let source = source.trim().to_owned();
        Ok(Self {
            drawing,
            source,
            script,
        })
    }

    /// Whether it is what `source`, written in `script`, draws.
    pub(crate) fn shows(&self, script: Script, source: &str) -> bool {
        self.script == script && self.source == source.trim()
    }

    /// How large it is, and how much smaller an answer shows it.
    pub(crate) fn told(&self) -> String {
        let (wide, tall) = self.drawing.size;
        let small = match wide > ANSWER {
            true => format!(
                " An answer is some {ANSWER} wide, so it is shown at {:.0} \
                 % of that, its text with it.",
                100.0 * ANSWER / wide
            ),
            false => String::new(),
        };
        format!("{wide:.0} by {tall:.0} points.{small}")
    }

    /// A picture of it on white, as PNG.
    pub(crate) fn picture(&self) -> Option<Vec<u8>> {
        let (wide, tall) = self.drawing.size;
        let scale = (PICTURE / wide.max(tall)).min(SHARP);
        let side = |points: f32| (points * scale).ceil().max(1.0) as u32;
        let mut sheet = Pixmap::new(side(wide), side(tall))?;
        sheet.fill(Color::WHITE);
        let at = Transform::from_scale(scale, scale);
        self.drawing
            .paint(&mut sheet.as_mut(), at, Again::Never);
        sheet.encode_png().ok()
    }

    /// It as it stands in Markdown, after `before`, which quotes it or makes
    /// it an item of a list, or both.
    fn fenced(&self, before: &str) -> String {
        let name = self.script.name();
        let below: String = before
            .chars()
            .map(|c| if c == '>' { c } else { ' ' })
            .collect();
        format!("{FENCE}{name}\n{}\n{FENCE}", self.source)
            .lines()
            .enumerate()
            .map(|(n, line)| match n {
                0 => format!("{before}{line}\n"),
                _ => format!("{below}{line}\n"),
            })
            .collect()
    }
}

/// Tells what the drawing the program is given, written in `script`, shows.
pub(crate) fn attend(script: Script) -> Result<()> {
    let source = String::from_utf8(given()?)?;
    answer(|_| {
        let svg = script.plain(&source)?.svg();
        if svg.len() > DRAWN {
            bail!("It holds too much to draw.");
        }
        Ok(svg.into())
    })
}

/// What a line of an answer that stands for drawing `n`, from 1, says.
pub(crate) fn mark(n: usize) -> String {
    format!("[drawing {n}]")
}

/// `markdown` with each line that stands for one of `sketches` made into
/// that, and one that no line stands for after the paragraph that first
/// speaks of it.
pub(crate) fn placed(markdown: &str, sketches: &[Sketch]) -> String {
    let stands = |line: &str| {
        let line = line
            .trim_end()
            .trim_end_matches(['*', '_', '.', ':'])
            .to_ascii_lowercase();
        let mut all = sketches.iter().enumerate();
        all.find_map(|(n, sketch)| {
            let before = line
                .strip_suffix(&mark(n + 1))?
                .trim_end_matches(['*', '_']);
            bare(before).then(|| (n, sketch.fenced(before)))
        })
    };
    let lines: Vec<&str> = markdown
        .split_inclusive('\n')
        .collect();
    let stood: Vec<Option<(usize, String)>> = lines
        .iter()
        .map(|line| stands(line))
        .collect();
    let left = (0..sketches.len()).filter(|n| {
        let mut stood = stood.iter().flatten();
        !stood.any(|(placed, _)| placed == n)
    });
    let left: Vec<(usize, usize)> = left
        .filter_map(|n| Some((spoken(&lines, n)?, n)))
        .collect();
    let after = |end: usize| -> String {
        left.iter()
            .filter(|(at, _)| *at == end)
            .map(|(_, n)| format!("\n\n{}", sketches[*n].fenced("")))
            .collect()
    };
    let all = lines
        .iter()
        .zip(stood)
        .enumerate()
        .map(|(n, (line, stood))| {
            let line = stood.map_or((*line).to_owned(), |(_, drawn)| drawn);
            after(n) + &line
        });
    all.collect::<String>() + &after(lines.len())
}

/// Where the paragraph of `lines` ends that first speaks of drawing `n`, if
/// one does: code speaks of none.
fn spoken(lines: &[&str], n: usize) -> Option<usize> {
    let mut coded = false;
    let mut texts = lines.iter().map(|line| {
        coded ^= line
            .trim_start_matches([' ', '>'])
            .starts_with(FENCE);
        if coded { FENCE } else { line }
    });
    let mark = mark(n + 1);
    let said = texts.position(|line| {
        line.to_ascii_lowercase()
            .contains(&mark)
    })?;
    let ends = texts.position(|line| {
        line.trim_matches([' ', '>', '\n'])
            .is_empty()
    });
    Some(ends.map_or(lines.len(), |more| said + 1 + more))
}

/// Whether `before`, the start of a line of Markdown, has no words: it only
/// quotes what follows, or makes it an item of a list.
fn bare(before: &str) -> bool {
    let item = before
        .trim_start_matches([' ', '>'])
        .trim_end();
    let number = item.trim_end_matches(['.', ')']);
    matches!(item, "" | "-" | "*" | "+")
        || (!number.is_empty()
            && number.len() < item.len()
            && number
                .chars()
                .all(|c| c.is_ascii_digit()))
}

/* Utilities for Script */

/// The diagram `source` describes in Mermaid, in ink: each colour as the
/// grey that is as dark, so that what is written on it is read as well.
fn diagram(source: &str) -> Result<Drawing> {
    let source = &sound(source)?;
    let options = RenderOptions {
        layout: LayoutConfig {
            fast_text_metrics: true,
            ..LayoutConfig::default()
        },
        theme: theme(),
    };
    let svg = render_strict(source, options)
        .map_err(|why| anyhow!("It is no Mermaid that can be read: {why}"))?;
    let mut drawing = plain(&svg)?;
    if drawing.shapes.len() < 2 {
        bail!("It draws nothing.");
    }
    drawing
        .shapes
        .iter_mut()
        .for_each(|shape| shape.rgb = grey(shape.rgb));
    Ok(drawing)
}

/// `source`, a diagram in Mermaid, without what would be drawn where it is
/// not said to be, which is when someone is at work in a sequence; or why it
/// cannot be drawn, if that would show something else than it says.
fn sound(source: &str) -> Result<String> {
    let first = |line: &str| {
        let word = line.split_whitespace().next();
        word.unwrap_or_default()
            .to_lowercase()
    };
    let words: Vec<String> = source
        .lines()
        .map(first)
        .filter(|word| !word.is_empty() && !word.starts_with("%%"))
        .collect();
    let is = |kind: &str| {
        words
            .iter()
            .any(|word| word == kind)
    };
    let counts = |line: &str| {
        let ties = line.contains("--") || line.contains("..");
        ties && line.contains('"')
    };
    let counted = is("classdiagram") && source.lines().any(counts);
    if is("erdiagram") || counted {
        bail!(
            "How many there are of each would not show at the ends of its \
             lines: draw a flowchart that says so on its arrows, such as \
             A[Customer] -->|has 0 or more| B[Order]."
        );
    }
    let part = |line: &&str| line.trim().starts_with('"');
    let parts = source.lines().filter(part).count();
    if is("pie") && parts > SLICES.len() {
        bail!(
            "The parts of a pie are told apart by their greys, which end at \
             {}: join the smallest into one, or write a table.",
            SLICES.len()
        );
    }
    if !is("sequencediagram") {
        return Ok(source.to_owned());
    }
    let framed = words.windows(2).any(|pair| {
        let opens = pair[0] == NOTE && FRAMES.contains(&pair[1].as_str());
        opens || (pair[0] == END && pair[1] == NOTE)
    });
    if framed {
        bail!(
            "A note right before or after a part in a frame would be drawn \
             in it: put a message between them, or say it in the text."
        );
    }
    let kept = source
        .lines()
        .filter(|line| !matches!(&*first(line), "activate" | "deactivate"))
        .map(|line| {
            let (sent, said) = line.split_at(
                line.find(':')
                    .unwrap_or(line.len()),
            );
            let sent = sent
                .replace(">>+", ">>")
                .replace(">>-", ">>");
            sent + said + "\n"
        });
    Ok(kept.collect())
}

/// What a diagram is drawn in: black lines on white, in the type of the
/// device.
fn theme() -> Theme {
    let [ink, edge, ground, tint, paper] =
        [INK, EDGE, GROUND, TINT, PAPER].map(str::to_owned);
    Theme {
        sequence_activation_border: ink.clone(),
        sequence_activation_fill: tint.clone(),
        sequence_actor_border: ink.clone(),
        sequence_note_border: edge.clone(),
        primary_border_color: ink.clone(),
        sequence_actor_line: edge.clone(),
        sequence_actor_fill: paper.clone(),
        edge_label_background: paper.clone(),
        sequence_note_fill: tint.clone(),
        primary_text_color: ink.clone(),
        cluster_background: ground.clone(),
        primary_color: paper.clone(),
        secondary_color: tint,
        tertiary_color: ground,
        cluster_border: edge,
        line_color: ink.clone(),
        font_family: "Inter".into(),
        background: paper,
        pie_colors: array::from_fn(|n| SLICES[n % SLICES.len()].to_owned()),
        pie_section_text_color: ink.clone(),
        pie_legend_text_color: ink.clone(),
        pie_title_text_color: ink.clone(),
        pie_title_text_size: TITLE,
        pie_section_text_size: TEXT,
        pie_legend_text_size: TEXT,
        pie_opacity: 1.0,
        font_size: TEXT,
        text_color: ink,
        ..Theme::mermaid_default()
    }
}

/// The grey as dark as `rgb`.
fn grey(rgb: u32) -> u32 {
    let [b, g, r, _] = rgb.to_le_bytes().map(u32::from);
    let light = (299 * r + 587 * g + 114 * b + 500) / 1000;
    light << 16 | light << 8 | light
}

#[cfg(test)]
mod test {
    use super::*;

    const RED: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                       viewBox=\"0 0 90 40\"><rect width=\"9\" height=\"9\" \
                       fill=\"#c00\"/><text y=\"30\">Rivers</text></svg>";
    const FLOW: &str = "flowchart LR\n  A[Rain] --> B[River]\n  \
                        style A fill:#f00\n";

    fn why(script: Script, source: &str) -> String {
        let sketch = Sketch::of(script, source);
        sketch
            .err()
            .map(|why| format!("{why:#}"))
            .unwrap_or_default()
    }

    #[test]
    fn svg_is_drawn_as_written_and_a_diagram_in_greys() {
        let svg = Sketch::of(Script::Svg, RED).unwrap();
        assert_eq!(svg.drawing.size, (90.0, 40.0));
        assert_eq!(svg.drawing.shapes[0].rgb, 0xcc_0000);
        assert!(svg.drawing.shapes.len() > 1, "and its text");
        let flow = Sketch::of(Script::Mermaid, FLOW).unwrap();
        let greys = |rgb: u32| {
            let [b, g, r, _] = rgb.to_le_bytes();
            b == g && g == r
        };
        let shapes = &flow.drawing.shapes;
        assert!(
            shapes
                .iter()
                .all(|shape| greys(shape.rgb))
        );
        let red = shapes
            .iter()
            .any(|shape| shape.rgb == 0x4c_4c4c);
        assert!(red, "as dark as the red was");
        let (wide, tall) = flow.drawing.size;
        assert!(
            wide > 2.0 * tall,
            "from left to right: {wide}, {tall}"
        );
        let pixels = Pixmap::decode_png(&flow.picture().unwrap()).unwrap();
        assert_eq!(pixels.width(), (2.0 * wide).ceil() as u32);
    }

    #[test]
    fn a_diagram_says_nothing_its_source_does_not() {
        let head = "sequenceDiagram\n  T->>S: Push\n  S-->>T: Taken\n";
        let note = "  Note over T,S: Both hold it\n";
        let part = "  loop Daily\n    T->>S: New?\n  end\n";
        let sequence = |rest: &[&str]| head.to_owned() + &rest.concat();
        let framed = "drawn in it";
        let refused = |source: &str| why(Script::Mermaid, source);
        assert!(refused(&sequence(&[note, "\n", part])).contains(framed));
        assert!(refused(&sequence(&[part, note])).contains(framed));
        assert_eq!(
            refused(&sequence(&[part, "  T->>S: a\n", note])),
            ""
        );
        let plain = sound(head).unwrap();
        let active = "sequenceDiagram\n  T->>+S: Push\n  activate S\n  \
                      S-->>-T: Taken\n  deactivate S\n";
        assert_eq!(sound(active).unwrap(), plain);
        let sum = "sequenceDiagram\n  T->>S: 1 >>+ 1\n";
        assert_eq!(sound(sum).unwrap(), sum, "words stay as they are");
        let many = "erDiagram\n  A ||--o{ B : has\n";
        assert!(refused(many).contains("draw a flowchart"));
        let many = "classDiagram\n  A \"1\" --> \"many\" B : has\n";
        assert!(refused(many).contains("draw a flowchart"));
        assert_eq!(refused("classDiagram\n  A <|-- B\n"), "");
    }

    #[test]
    fn a_pie_s_slices_are_told_apart() {
        let slices: String = (0..6)
            .map(|n| format!("  \"{n}\" : 10\n"))
            .collect();
        let source = format!("pie title Hours\n{slices}");
        let pie = Sketch::of(Script::Mermaid, &source).unwrap();
        let greys: Vec<u32> = SLICES
            .iter()
            .filter_map(|grey| u32::from_str_radix(&grey[1..], 16).ok())
            .collect();
        let shown = |grey: &u32| {
            let shapes = pie.drawing.shapes.iter();
            shapes
                .filter(|shape| shape.rgb == *grey)
                .count()
        };
        assert!(
            greys
                .iter()
                .all(|grey| shown(grey) > 1),
            "each, and its square beside its name"
        );
        let more = format!("{source}  \"6\" : 10\n");
        assert!(why(Script::Mermaid, &more).contains("end at 6"));
    }

    #[test]
    fn what_cannot_be_drawn_says_why() {
        [
            (Script::Mermaid, "Rivers", "no Mermaid"),
            (Script::Mermaid, "flowchart TD\n", "draws nothing"),
            (Script::Svg, "<svg", "no SVG"),
            (Script::Svg, "a ``` b", "may not hold"),
        ]
        .into_iter()
        .for_each(|(script, source, says)| {
            let why = why(script, source);
            assert!(why.contains(says), "{source}: {why}");
        });
        let empty = RED
            .replace("<rect width", "<a wide")
            .replace("Rivers", "");
        assert!(why(Script::Svg, &empty).contains("draws nothing"));
        let vast = RED.replace("0 0 90 40", "0 0 90 4000");
        assert!(why(Script::Svg, &vast).contains("90 by 4000 points"));
        let long = RED.replace("Rivers", &"r".repeat(WRITTEN));
        assert!(why(Script::Svg, &long).contains("too long"));
        let twice = |n: usize| {
            format!("<g id=\"a{}\">{}</g>", n + 1, use_of(n).repeat(2))
        };
        let use_all: String = (0..40).map(twice).collect();
        let bomb = RED.replace(
            "<text y=\"30\">Rivers</text>",
            &format!("<rect id=\"a0\" width=\"9\" height=\"9\"/>{use_all}"),
        );
        assert!(!why(Script::Svg, &bomb).is_empty(), "it ends");
    }

    /// What shows shape `n` again.
    fn use_of(n: usize) -> String {
        format!("<use href=\"#a{n}\"/>")
    }

    #[test]
    fn one_wider_than_an_answer_says_how_small_it_is_shown() {
        let svg = Sketch::of(Script::Svg, RED).unwrap();
        assert_eq!(svg.told(), "90 by 40 points.");
        let wide = RED.replace("0 0 90 40", "0 0 1200 40");
        let wide = Sketch::of(Script::Svg, &wide).unwrap();
        assert!(wide.told().contains("at 50 %"), "{}", wide.told());
    }

    #[test]
    fn a_line_that_stands_for_a_drawing_becomes_what_it_is_written_in() {
        let sketches = [
            Sketch::of(Script::Mermaid, FLOW).unwrap(),
            Sketch::of(Script::Svg, RED).unwrap(),
        ];
        let set = |markdown: &str| placed(markdown, &sketches);
        let red = format!("```svg\n{RED}\n```\n");
        assert_eq!(
            set("So:\n\n[drawing 2]\n"),
            format!("So:\n\n{red}")
        );
        assert_eq!(set("[drawing 2]"), red, "at the end");
        let quoted = set("> [drawing 1]\n> \n> - as\n>   [drawing 2]");
        assert!(quoted.starts_with("> ```mermaid\n> flowchart LR\n>   A["));
        assert!(
            quoted.contains("\n>   ```svg\n>   <svg"),
            "{quoted}"
        );
        let item = set("1. As\n2. **[Drawing 2]**.\n");
        let inside = red.replace('\n', "\n   ");
        assert_eq!(item, format!("1. As\n2. {}\n", inside.trim_end()));
        [
            "**[drawing 2]**",
            "[Drawing 2].",
            "_[drawing 2]:_",
        ]
        .into_iter()
        .for_each(|alone| assert_eq!(set(alone), red, "{alone}"));
        [
            "[drawing 3]",
            "```\n[drawing 9]\n\n[drawing 2]s\n```\n",
        ]
        .into_iter()
        .for_each(|kept| assert_eq!(set(kept), kept));
    }

    #[test]
    fn a_drawing_only_spoken_of_comes_after_its_paragraph() {
        let sketches = [Sketch::of(Script::Svg, RED).unwrap()];
        let set = |markdown: &str| placed(markdown, &sketches);
        let red = format!("```svg\n{RED}\n```\n");
        let says = "As [Drawing 1] shows,\nit rains.";
        assert_eq!(set(says), format!("{says}\n\n{red}"));
        assert_eq!(
            set(&format!("{says}\n\nAnd [drawing 1] again.\n")),
            format!("{says}\n\n\n{red}\nAnd [drawing 1] again.\n"),
            "once"
        );
        let stands = "See [drawing 1].\n\n[drawing 1]\n";
        assert_eq!(set(stands), format!("See [drawing 1].\n\n{red}"));
        let coded = "See [drawing 1]:\n```\na\n\nb\n```\nThere.\n";
        assert_eq!(set(coded), format!("{coded}\n\n{red}"));
    }
}
