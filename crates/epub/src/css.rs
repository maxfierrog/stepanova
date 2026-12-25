//! # CSS Module
//!
//! The part of CSS that says how a book's text is meant to look, and that a
//! reader who chooses the type and the page keeps: how lines are aligned
//! and indented, what is italic, bold, in small capitals or typed, how much
//! larger or smaller than the rest, how far apart paragraphs are, and what
//! starts a page. Rules apply by the names, classes and ids of elements and
//! of what holds them; those that ask for more are left out, and so is
//! everything else a sheet says.

use std::iter;

use crate::text::Align;
use crate::text::Case;
use crate::text::Length;

/* CONSTANTS */

/// How the elements look that no sheet says anything of.
const NATIVE: &str = include_str!("native.css");
/// The most rules a book has.
const RULES: usize = 2000;
/// How deep blocks of rules may stand in one another.
const NESTS: usize = 8;
/// The most elements a rule names, each within the one before.
const STEPS: usize = 8;
/// How many pixels, and points, there are to the em of the text around.
const PIXELS: f32 = 16.0;
const POINTS: f32 = 12.0;

/* ENUMERATIONS */

/// How an element sits among others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Display {
    /// In the line of text around it.
    #[default]
    Inline,
    /// On its own, one under the other.
    Block,
    /// In the line around it, apart from the cell before it.
    Cell,
    /// On its own, with a marker beside it.
    Item,
    /// Not at all.
    None,
}

/// One thing a rule says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Say {
    Margin(Side, Length),
    Display(Display),
    Indent(Length),
    Align(Align),
    Italic(bool),
    Before(bool),
    After(bool),
    Marked(bool),
    Typed(bool),
    Case(Case),
    Caps(bool),
    Bold(bool),
    Size(Size),
    Rise(f32),
    Pre(bool),
}

/// A side of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Bottom,
    Right,
    Left,
    Top,
}

/// How large text is: to the text around it, or to the book's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Around(f32),
    Book(f32),
}

/* API STRUCTURES */

/// The rules of a book's sheets, later ones after those they overrule.
#[derive(Clone, Debug)]
pub(crate) struct Sheet {
    rules: Vec<Rule>,
}

/// An element as rules tell it from others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tag {
    pub(crate) classes: Vec<String>,
    pub(crate) name: String,
    pub(crate) id: String,
}

/// How an element looks. What says how its text looks holds for all in it,
/// and the rest for it alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Props {
    pub(crate) display: Display,
    pub(crate) indent: Length,
    pub(crate) bottom: Length,
    pub(crate) right: Length,
    pub(crate) align: Align,
    pub(crate) left: Length,
    pub(crate) top: Length,
    pub(crate) italic: bool,
    pub(crate) before: bool,
    pub(crate) marked: bool,
    pub(crate) after: bool,
    pub(crate) typed: bool,
    pub(crate) case: Case,
    pub(crate) caps: bool,
    pub(crate) bold: bool,
    pub(crate) size: f32,
    pub(crate) rise: f32,
    pub(crate) pre: bool,
}

/* STRUCTURES */

/// What a rule says of the elements at the end of its steps.
#[derive(Clone, Debug)]
struct Rule {
    says: Vec<(Say, bool)>,
    steps: Vec<Step>,
    own: bool,
}

/// An element a rule names, held by the one before it, or just within that.
#[derive(Clone, Debug, Default)]
struct Step {
    classes: Vec<String>,
    name: String,
    within: bool,
    id: String,
}

/* IMPLEMENTATIONS */

impl Default for Props {
    fn default() -> Self {
        Self {
            display: Display::Inline,
            indent: Length::default(),
            bottom: Length::default(),
            right: Length::default(),
            left: Length::default(),
            top: Length::default(),
            align: Align::Justify,
            case: Case::Written,
            italic: false,
            before: false,
            marked: true,
            after: false,
            typed: false,
            caps: false,
            bold: false,
            size: 1.0,
            rise: 0.0,
            pre: false,
        }
    }
}

impl Default for Sheet {
    /// The rules for elements that no sheet says anything of.
    fn default() -> Self {
        let mut sheet = Self { rules: Vec::new() };
        sheet.add(NATIVE);
        sheet
            .rules
            .iter_mut()
            .for_each(|rule| rule.own = true);
        sheet
    }
}

impl Sheet {
    /// Adds the rules `text` holds.
    pub(crate) fn add(&mut self, text: &str) {
        self.within(text, 0);
    }

    /// As [`Sheet::add`], of `text` that is `depth` blocks deep.
    fn within(&mut self, text: &str, depth: usize) {
        if depth > NESTS || self.rules.len() >= RULES {
            return;
        }
        let text = bare(text);
        let mut rest = &text[..];
        while let Some((head, body, after)) = block(rest)
            && self.rules.len() < RULES
        {
            let head = head.trim();
            match head.strip_prefix('@') {
                Some(at) if screens(at) => self.within(body, depth + 1),
                Some(_) => {},
                None => self.rule(head, body),
            }
            rest = after;
        }
    }

    /// How the element at the end of `path`, which leads to it from the
    /// root, looks: as `around` it, but for what the rules and its own
    /// `style` say.
    pub(crate) fn look(
        &self,
        path: &[Tag],
        around: &Props,
        style: Option<&str>,
    ) -> Props {
        let own = said(style.unwrap_or_default());
        let mut says: Vec<_> = self
            .rules
            .iter()
            .filter(|rule| rule.fits(path))
            .flat_map(|rule| {
                rule.says
                    .iter()
                    .map(|(say, must)| ((*must, rule.weight()), *say))
            })
            .chain(own.into_iter().map(|(say, must)| {
                let first = (true, usize::MAX, 0, 0);
                ((must, first), say)
            }))
            .collect();
        says.sort_by_key(|(weight, _)| *weight);
        says.into_iter()
            .fold(around.inner(), |props, (_, say)| {
                props.with(say, around)
            })
    }

    /// Adds the rule that says `body` of the elements `head` names.
    fn rule(&mut self, head: &str, body: &str) {
        let says = said(body);
        let steps = head.split(',').filter_map(steps);
        let rules = steps.map(|steps| Rule {
            says: says.clone(),
            own: false,
            steps,
        });
        let room = RULES.saturating_sub(self.rules.len());
        self.rules.extend(rules.take(room));
    }
}

impl Rule {
    /// How much it counts against others: a sheet's rule more than an
    /// element's own, and then the more it names, ids most.
    fn weight(&self) -> (bool, usize, usize, usize) {
        let count = |of: fn(&Step) -> usize| self.steps.iter().map(of).sum();
        (
            !self.own,
            count(|step| usize::from(!step.id.is_empty())),
            count(|step| step.classes.len()),
            count(|step| usize::from(!step.name.is_empty())),
        )
    }

    /// Whether it is of the element at the end of `path`.
    fn fits(&self, path: &[Tag]) -> bool {
        let ends = self.steps.last().zip(path.last());
        if !ends.is_some_and(|(step, tag)| step.fits(tag)) {
            return false;
        }
        let start: Option<Vec<bool>> = None;
        self.steps
            .iter()
            .fold(start, |ends, step| Some(step.follow(ends, path)))
            .and_then(|ends| ends.last().copied())
            .unwrap_or_default()
    }
}

impl Step {
    /// Which elements of `path` it is of, `ends` saying at which the steps
    /// before it end.
    fn follow(&self, ends: Option<Vec<bool>>, path: &[Tag]) -> Vec<bool> {
        path.iter()
            .enumerate()
            .scan(false, |seen, (n, tag)| {
                let led = match &ends {
                    Some(ends) if self.within => n > 0 && ends[n - 1],
                    Some(_) => *seen,
                    None => true,
                };
                *seen |= ends
                    .as_ref()
                    .is_some_and(|ends| ends[n]);
                Some(led && self.fits(tag))
            })
            .collect()
    }

    /// Whether `tag` is one it names.
    fn fits(&self, tag: &Tag) -> bool {
        (self.name.is_empty() || self.name == tag.name)
            && (self.id.is_empty() || self.id == tag.id)
            && self
                .classes
                .iter()
                .all(|class| tag.classes.contains(class))
    }

    /// The step `text` writes; none if it asks for more than names.
    fn read(text: &str, within: bool) -> Option<Self> {
        if text.contains([':', '[', '+', '~', '(']) {
            return None;
        }
        let from = text.find(['.', '#']);
        let (name, mut rest) = text.split_at(from.unwrap_or(text.len()));
        let mut step = Step {
            name: name
                .replace('*', "")
                .to_lowercase(),
            within,
            ..Step::default()
        };
        while let Some(mark) = rest.chars().next() {
            let end = rest[1..]
                .find(['.', '#'])
                .map_or(rest.len(), |end| end + 1);
            let word = rest[1..end].to_owned();
            match mark {
                '#' => step.id = word,
                _ => step.classes.push(word),
            }
            rest = &rest[end..];
        }
        Some(step)
    }
}

impl Props {
    /// How what is in an element that looks so looks until something is
    /// said of it.
    fn inner(&self) -> Self {
        Self {
            display: Display::Inline,
            bottom: Length::default(),
            right: Length::default(),
            left: Length::default(),
            top: Length::default(),
            before: false,
            after: false,
            ..*self
        }
    }

    /// The same but for what `say` says, the text around it set as `around`.
    fn with(mut self, say: Say, around: &Self) -> Self {
        match say {
            Say::Margin(side, length) => match side {
                Side::Bottom => self.bottom = length,
                Side::Right => self.right = length,
                Side::Left => self.left = length,
                Side::Top => self.top = length,
            },
            Say::Display(display) => self.display = display,
            Say::Indent(indent) => self.indent = indent,
            Say::Italic(italic) => self.italic = italic,
            Say::Before(before) => self.before = before,
            Say::Marked(marked) => self.marked = marked,
            Say::Align(align) => self.align = align,
            Say::After(after) => self.after = after,
            Say::Typed(typed) => self.typed = typed,
            Say::Caps(caps) => self.caps = caps,
            Say::Bold(bold) => self.bold = bold,
            Say::Case(case) => self.case = case,
            Say::Rise(rise) => self.rise = around.rise + rise * around.size,
            Say::Size(size) => {
                self.size = match size {
                    Size::Around(times) => around.size * times,
                    Size::Book(size) => size,
                }
                .clamp(0.5, 3.0);
            },
            Say::Pre(pre) => self.pre = pre,
        }
        self
    }
}

/* Utilities for Sheet: reading */

/// `text` without its comments.
fn bare(text: &str) -> String {
    let mut parts = text.split("/*");
    let start = parts.next().unwrap_or_default();
    let rest = parts.map(|part| {
        part.split_once("*/")
            .map_or("", |(_, rest)| rest)
    });
    iter::once(start)
        .chain(rest)
        .collect()
}

/// The first block of `text`: what stands before its braces, what stands in
/// them, and what follows. What ends before a brace is passed over.
fn block(text: &str) -> Option<(&str, &str, &str)> {
    let open = text.find('{')?;
    let start = text[..open]
        .rfind([';', '}'])
        .map_or(0, |at| at + 1);
    let mut depth = 0;
    let shut = text[open..].find(|c| {
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        depth == 0
    });
    let shut = open + shut.unwrap_or(text.len() - open);
    let after = text.get(shut + 1..).unwrap_or("");
    Some((&text[start..open], &text[open + 1..shut], after))
}

/// Whether the rules in the block that `at` stands before hold on a screen.
fn screens(at: &str) -> bool {
    let Some(media) = at.strip_prefix("media") else {
        return false;
    };
    media.split(',').any(|media| {
        let media = media.trim();
        matches!(media, "screen" | "all")
    })
}

/// The steps `text`, a selector, writes; none if it asks for more than the
/// names of elements within one another.
fn steps(text: &str) -> Option<Vec<Step>> {
    let spaced = text.replace('>', " > ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let within = |n: usize| n > 0 && words[n - 1] == ">";
    let steps = words
        .iter()
        .enumerate()
        .filter(|(_, word)| **word != ">")
        .map(|(n, word)| Step::read(word, within(n)))
        .collect::<Option<Vec<Step>>>()?;
    (1..=STEPS)
        .contains(&steps.len())
        .then_some(steps)
}

/// What `text`, the inside of a rule, says, each with whether it must be so
/// whatever else is said.
fn said(text: &str) -> Vec<(Say, bool)> {
    text.split(';')
        .filter_map(|part| part.split_once(':'))
        .flat_map(|(name, value)| {
            let value = value.trim().to_lowercase();
            let (value, must) = match value.strip_suffix("!important") {
                Some(value) => (value.trim().to_owned(), true),
                None => (value, false),
            };
            let name = name.trim().to_lowercase();
            says(&name, &value)
                .into_iter()
                .map(move |say| (say, must))
        })
        .collect()
}

/// What it says that `name` is `value`: nothing, one thing, or several.
fn says(name: &str, value: &str) -> Vec<Say> {
    let one = |say: Option<Say>| say.into_iter().collect();
    let side = |side| {
        let length = length(value);
        one(length.map(|length| Say::Margin(side, length)))
    };
    match name {
        "page-break-before" | "break-before" => one(breaks(value, Say::Before)),
        "page-break-after" | "break-after" => one(breaks(value, Say::After)),
        "list-style" | "list-style-type" => {
            vec![Say::Marked(!value.contains("none"))]
        },
        "vertical-align" => one(rise(value).map(Say::Rise)),
        "text-transform" => one(case(value).map(Say::Case)),
        "text-indent" => one(length(value).map(Say::Indent)),
        "font-variant" => vec![Say::Caps(value.contains("small-caps"))],
        "margin-bottom" => side(Side::Bottom),
        "margin-right" => side(Side::Right),
        "font-weight" => one(bold(value).map(Say::Bold)),
        "margin-left" => side(Side::Left),
        "font-family" => vec![Say::Typed(value.contains("mono"))],
        "white-space" => vec![Say::Pre(value.starts_with("pre"))],
        "margin-top" => side(Side::Top),
        "text-align" => one(align(value).map(Say::Align)),
        "font-style" => {
            vec![Say::Italic(matches!(value, "italic" | "oblique"))]
        },
        "visibility" if value == "hidden" => {
            vec![Say::Display(Display::None)]
        },
        "font-size" => one(size(value).map(Say::Size)),
        "display" => one(display(value).map(Say::Display)),
        "margin" => margins(value),
        _ => Vec::new(),
    }
}

/// The margins `value` gives all four sides, as CSS has it: the top, the
/// right, the bottom, the left, each as the one across from it, or the first,
/// if it is not said.
fn margins(value: &str) -> Vec<Say> {
    let given: Vec<Length> = value
        .split_whitespace()
        .map(|part| length(part).unwrap_or_default())
        .collect();
    let sides = [
        (Side::Top, [0, 0, 0, 0]),
        (Side::Right, [0, 1, 1, 1]),
        (Side::Bottom, [0, 0, 2, 2]),
        (Side::Left, [0, 1, 1, 3]),
    ];
    let Some(count) = given.len().checked_sub(1) else {
        return Vec::new();
    };
    sides
        .into_iter()
        .map(|(side, from)| Say::Margin(side, given[from[count.min(3)]]))
        .collect()
}

/// How long `value` is, if it says: ems, or parts of the room across.
fn length(value: &str) -> Option<Length> {
    let value = value.trim();
    if value == "auto" || value == "0" {
        return Some(Length::default());
    }
    if let Some(part) = value.strip_suffix('%') {
        let part = part.parse::<f32>().ok()? / 100.0;
        return part.is_finite().then_some(Length {
            part: part.clamp(-0.4, 0.4),
            ems: 0.0,
        });
    }
    let ems = ems(value)?.clamp(-20.0, 20.0);
    Some(Length { ems, part: 0.0 })
}

/// How many ems `value`, a number and its unit, is.
fn ems(value: &str) -> Option<f32> {
    let units = [
        ("rem", 1.0),
        ("em", 1.0),
        ("ex", 0.5),
        ("px", 1.0 / PIXELS),
        ("pt", 1.0 / POINTS),
    ];
    units
        .into_iter()
        .find_map(|(unit, times)| {
            let count: f32 = value
                .strip_suffix(unit)?
                .parse()
                .ok()?;
            Some(count * times)
        })
        .filter(|ems| ems.is_finite())
}

/// The size `value` says.
fn size(value: &str) -> Option<Size> {
    let named = [
        ("xx-small", 0.6),
        ("x-small", 0.75),
        ("small", 0.85),
        ("medium", 1.0),
        ("large", 1.2),
        ("x-large", 1.5),
        ("xx-large", 2.0),
    ];
    let around = [("smaller", 0.85), ("larger", 1.2)];
    let of = |names: &[(&str, f32)]| {
        names
            .iter()
            .find(|(name, _)| *name == value)
            .map(|(_, size)| *size)
    };
    let part = |value: &str| {
        let part: f32 = value
            .strip_suffix('%')?
            .parse()
            .ok()?;
        part.is_finite()
            .then_some(part / 100.0)
    };
    let own = value.ends_with("em") && !value.ends_with("rem");
    of(&named)
        .map(Size::Book)
        .or(of(&around).map(Size::Around))
        .or(part(value).map(Size::Around))
        .or(ems(value).map(if own { Size::Around } else { Size::Book }))
}

/// How `value` aligns lines, if it says.
fn align(value: &str) -> Option<Align> {
    match value {
        "center" | "-webkit-center" => Some(Align::Center),
        "left" | "start" => Some(Align::Left),
        "right" | "end" => Some(Align::Right),
        "justify" => Some(Align::Justify),
        _ => None,
    }
}

/// The letters `value` sets text in, if it says.
fn case(value: &str) -> Option<Case> {
    match value {
        "uppercase" => Some(Case::Upper),
        "lowercase" => Some(Case::Lower),
        "none" => Some(Case::Written),
        _ => None,
    }
}

/// How `value` has an element sit among others, if it says.
fn display(value: &str) -> Option<Display> {
    match value {
        "table" | "table-row" | "table-caption" | "table-row-group"
        | "table-header-group" | "table-footer-group" | "block" | "flex"
        | "grid" | "flow-root" => Some(Display::Block),
        "contents" | "initial" | "ruby" => Some(Display::Inline),
        value if value.starts_with("inline") => Some(Display::Inline),
        "table-cell" => Some(Display::Cell),
        "list-item" => Some(Display::Item),
        "none" => Some(Display::None),
        _ => None,
    }
}

/// How far `value` lifts text off its line, in ems, if it says.
fn rise(value: &str) -> Option<f32> {
    match value {
        "super" => Some(0.33),
        "sub" => Some(-0.16),
        "baseline" => Some(0.0),
        _ => None,
    }
}

/// Whether `value` is bold, if it says.
fn bold(value: &str) -> Option<bool> {
    match value {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        value => value
            .parse::<u16>()
            .ok()
            .map(|weight| weight >= 600),
    }
}

/// What `value` says of a page's break, as `say`, if it says.
fn breaks(value: &str, say: fn(bool) -> Say) -> Option<Say> {
    match value {
        "always" | "page" | "left" | "right" | "recto" | "verso" => {
            Some(say(true))
        },
        "avoid" | "auto" | "avoid-page" => Some(say(false)),
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn tag(text: &str) -> Tag {
        let Step {
            classes, name, id, ..
        } = Step::read(text, false).unwrap();
        Tag { classes, name, id }
    }

    /// How the last of `path` looks by `rules`, each inside the one before.
    fn look(rules: &str, path: &[&str]) -> Props {
        let mut sheet = Sheet::default();
        sheet.add(rules);
        let path: Vec<Tag> = path
            .iter()
            .map(|text| tag(text))
            .collect();
        (1..=path.len()).fold(Props::default(), |around, n| {
            sheet.look(&path[..n], &around, None)
        })
    }

    #[test]
    fn rules_within_more_blocks_than_any_book_has_are_passed_over() {
        let deep = |depth: usize| {
            let (open, shut) = ("@media all { ", " }");
            let rule = "p { text-align: center }";
            let rules = [&open.repeat(depth), rule, &shut.repeat(depth)];
            look(&rules.concat(), &["p"]).align
        };
        assert_eq!(deep(2), Align::Center);
        assert_ne!(deep(20_000), Align::Center);
    }

    #[test]
    fn a_book_s_rules_say_how_it_looks() {
        let rules = "@charset \"utf-8\";\n/* p { text-indent: 9em } */
            p { text-indent: 1em; margin-top: 0.25em }
            h1, h2.x { text-align: center; page-break-before: always }
            blockquote { margin: 0 10%; font-size: 90% }";
        let para = look(rules, &["body", "p"]);
        assert_eq!(
            para.indent,
            Length {
                ems: 1.0,
                part: 0.0
            }
        );
        assert_eq!(para.top.ems, 0.25);
        assert_eq!(para.display, Display::Block);
        let head = look(rules, &["body", "h2.x.y"]);
        assert!(head.align == Align::Center && head.before && head.bold);
        assert_eq!(look(rules, &["h2"]).align, Align::Left);
        let quote = look(rules, &["blockquote"]);
        assert_eq!((quote.left.part, quote.right.part), (0.1, 0.1));
        assert_eq!((quote.top.ems, quote.size), (0.0, 0.9));
        let inner = look(rules, &["blockquote", "p", "i"]);
        assert_eq!(inner.size, 0.9, "text in it is as large");
        assert!(inner.italic && inner.left == Length::default());
    }

    #[test]
    fn the_rule_that_names_more_holds() {
        let rules = "p.a { font-weight: bold } p { font-weight: normal }
            #n p { font-style: italic } div p.a { font-style: normal }
            p { text-align: right !important } p.a { text-align: left }";
        let props = look(rules, &["div#n", "p.a"]);
        assert!(props.bold, "a class more than a name");
        assert!(props.italic, "an id more than a class");
        assert_eq!(
            props.align,
            Align::Right,
            "and what must be, most"
        );
    }

    #[test]
    fn rules_are_of_what_is_within_what() {
        let rules = "div p { font-size: 2em } ul > li { font-size: 2em }";
        let size = |path: &[&str]| look(rules, path).size;
        assert_eq!(size(&["div", "section", "p"]), 2.0);
        assert_eq!(size(&["section", "p"]), 1.0);
        assert_eq!(size(&["ul", "li"]), 2.0);
        assert_eq!(size(&["ul", "div", "li"]), 1.0);
        assert_eq!(size(&["p", "div"]), 1.0);
    }

    #[test]
    fn what_is_not_understood_is_left_out() {
        let rules = "p:first-letter { font-size: 3em }
            a[href], p { colour: red; font-style }
            @font-face { font-family: X; src: url(x) }
            @media print { p { font-size: 3em } }
            @media screen { p { text-align: center } }
            p { font-size: huge; margin: ; text-indent: 1furlong }";
        let props = look(rules, &["p"]);
        assert_eq!((props.size, props.align), (1.0, Align::Center));
        assert_eq!(props.indent, Length::default());
        look("p { font-size: 2em", &["p"]);
        look("}}}} {{{{ ;;; @media", &["p"]);
        look("/* never closed", &["p"]);
    }

    #[test]
    fn sizes_are_told_in_every_unit() {
        let size =
            |value| look(&format!("p {{ font-size: {value} }}"), &["p"]).size;
        assert_eq!((size("24px"), size("18pt")), (1.5, 1.5));
        assert_eq!((size("1.5rem"), size("150%")), (1.5, 1.5));
        assert_eq!((size("x-large"), size("1e9em")), (1.5, 3.0));
        assert_eq!((size("infem"), size("NaNem")), (1.0, 1.0));
    }

    #[test]
    fn no_sheet_has_more_rules_than_a_book_needs() {
        let mut sheet = Sheet::default();
        sheet.add(&"p { margin: 0 }\n".repeat(3 * RULES));
        assert_eq!(sheet.rules.len(), RULES);
        let deep = "div ".repeat(100) + "{ margin: 0 }";
        let mut sheet = Sheet::default();
        let before = sheet.rules.len();
        sheet.add(&deep);
        assert_eq!(sheet.rules.len(), before);
    }
}
