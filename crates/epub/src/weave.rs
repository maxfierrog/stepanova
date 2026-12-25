//! # Weave Module
//!
//! A book's text made of its files, one after another: what stands in each
//! block of a page becomes a paragraph, its white space run together, with
//! the margins of all the blocks around it and the looks its sheets give it.
//! What nests deeper than any book needs is read as plain text.

use std::collections::HashMap;
use std::mem;
use std::ops::Range;

use roxmltree::Node;
use stepanova_core::path::Heading;

use crate::archive::Archive;
use crate::css::Display;
use crate::css::Props;
use crate::css::Sheet;
use crate::css::Tag;
use crate::markup;
use crate::mend::BLOCKS;
use crate::mend::RAW;
use crate::package::Entry;
use crate::package::Package;
use crate::package::Target;
use crate::package::resolve;
use crate::text::Align;
use crate::text::Kind;
use crate::text::Lead;
use crate::text::Length;
use crate::text::Para;
use crate::text::Run;
use crate::text::Style;
use crate::text::Text;

/* CONSTANTS */

/// The most characters a book has.
const CHARS: usize = 16 << 20;
/// The most paragraphs it has.
const PARAS: usize = 500_000;
/// How deep a page nests before what is deeper is read as plain text.
const DEPTH: usize = 80;
/// The most a block stands in from either side, in ems.
const INSET: f32 = 12.0;
/// The most room there is between two paragraphs, in ems.
const APART: f32 = 6.0;
/// What stands between the cells of a table's row.
const CELL: char = '\t';
/// The elements of a formula whose parts are not one after another, and the
/// most parts such a one has.
const FORMULAS: [&str; 8] = [
    "munderover",
    "msubsup",
    "munder",
    "mover",
    "mfrac",
    "mroot",
    "msup",
    "msub",
];
const PARTS: usize = 3;
/// The most signs that part what a formula has in brackets.
const SIGNS: usize = 16;
/// The elements whose text is a heading, the more important first.
const HEADS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
/// How long the name of a file of the book may be, as every link and place in
/// it is kept with it.
const NAMED: usize = 1000;
/// What stands in for a file that cannot be read.
const LOST: &str = "This part of the book could not be read.";

/* STRUCTURES */

/// A book's text being woven: what is done, the paragraph that is open, and
/// what the next one starts with.
struct Weaver {
    leads: Vec<(Range<u32>, Target)>,
    places: HashMap<Target, u32>,
    marker: Option<String>,
    sheet: Sheet,
    path: Vec<Tag>,
    /// How many items stand before the element come to, in what holds it.
    items: u32,
    file: String,
    text: Text,
    above: f32,
    fresh: bool,
    open: bool,
}

/// The block around some text: its sides, and whether it is a heading.
#[derive(Clone, Copy, Debug, Default)]
struct Room {
    right: Length,
    left: Length,
    head: bool,
}

/* IMPLEMENTATIONS */

/// The text of the book `package` describes, in `archive`.
pub(crate) fn weave(archive: &mut Archive, package: &Package) -> Text {
    let mut weaver = Weaver::new();
    let mut sheets = HashMap::new();
    package
        .spine
        .iter()
        .filter(|file| file.len() <= NAMED)
        .for_each(|file| weaver.file(archive, file, &mut sheets));
    let listed = package.contents(archive);
    let (mut text, places) = (weaver.text, weaver.places);
    let heads = contents(listed, &places);
    let mut files: Vec<u32> = places
        .iter()
        .filter(|((_, name), _)| name.is_none())
        .map(|(_, at)| *at)
        .collect();
    files.sort_unstable();
    let lead = |(chars, to): (Range<u32>, Target)| {
        let whole = places.get(&(to.0.clone(), None));
        let own = whole.is_some_and(|whole| {
            let next = files.partition_point(|at| at <= whole);
            let next = files.get(next).copied();
            (*whole..next.unwrap_or(u32::MAX)).contains(&chars.start)
        });
        let to = match own {
            true => places.get(&to).copied(),
            false => led(&to, &places),
        }?;
        Some(Lead { chars, to })
    };
    text.leads = weaver
        .leads
        .into_iter()
        .filter_map(lead)
        .collect();
    if heads
        .iter()
        .filter(|head| head.at.is_some())
        .count()
        > 1
    {
        text.heads = heads;
    }
    text
}

/// The entries `listed`, each leading to where `places` says it does.
fn contents(listed: Vec<Entry>, places: &HashMap<Target, u32>) -> Vec<Heading> {
    listed
        .into_iter()
        .map(|Entry { title, to, depth }| {
            let at = led(&to, places);
            Heading { title, at, depth }
        })
        .collect()
}

/// Where `places` says `to` is, or else its file.
fn led(to: &Target, places: &HashMap<Target, u32>) -> Option<u32> {
    let whole = || places.get(&(to.0.clone(), None));
    places
        .get(to)
        .or_else(whole)
        .copied()
}

impl Weaver {
    /// A text with nothing in it yet.
    fn new() -> Self {
        Self {
            places: HashMap::new(),
            leads: Vec::new(),
            sheet: Sheet::default(),
            text: Text::default(),
            file: String::new(),
            path: Vec::new(),
            marker: None,
            above: 0.0,
            items: 0,
            fresh: true,
            open: false,
        }
    }

    /// Adds what file `file` of `archive` holds, on a page of its own, with
    /// the looks its sheets give it, which `sheets` keeps.
    fn file(
        &mut self,
        archive: &mut Archive,
        file: &str,
        sheets: &mut HashMap<String, String>,
    ) {
        self.file = file.to_owned();
        self.fresh = true;
        self.place(None);
        let text = archive
            .read(file)
            .map(|bytes| markup::text(&bytes))
            .unwrap_or_default();
        let mut room = String::new();
        let Some(doc) = markup::page(&text, &mut room) else {
            return self.lost();
        };
        let body = markup::shown(&doc).unwrap_or(doc.root_element());
        self.sheet = Sheet::default();
        doc.descendants()
            .filter_map(|node| sheet(node, file, archive, sheets))
            .for_each(|rules| self.sheet.add(&rules));
        self.node(body, &Props::default(), Room::default());
        self.close();
        self.above = 0.0;
    }

    /// Says that what stands here could not be read.
    fn lost(&mut self) {
        let props = Props {
            italic: true,
            ..Props::default()
        };
        self.say(LOST, &props, Room::default());
        self.close();
    }

    /// Adds element `node`, which stands in `room`, `around` saying how what
    /// holds it looks. How the lines it is in are set, that alone says.
    fn node(&mut self, node: Node, around: &Props, room: Room) {
        let anchor = node.tag_name().name() == "a";
        self.place(node.attribute("id"));
        self.place(
            node.attribute("name")
                .filter(|_| anchor),
        );
        self.path.push(tag(node));
        let style = node.attribute("style");
        let mut look = self
            .sheet
            .look(&self.path, around, style);
        if look.display == Display::Inline {
            (look.align, look.indent) = (around.align, around.indent);
        }
        let from = self.text.plain.len() as u32;
        match look.display {
            Display::Block | Display::Item => self.block(node, &look, room),
            Display::Inline | Display::Cell => self.part(node, &look, room),
            Display::None => {},
        }
        let chars = from..self.text.plain.len() as u32;
        let href = node
            .attribute("href")
            .filter(|_| anchor && !chars.is_empty());
        if let Some(href) = href {
            let (file, name) = resolve(&self.file, href);
            let name = match name {
                None if file == self.file => Some(String::new()),
                name => name,
            };
            self.leads
                .push((chars, (file, name)));
        }
        self.path.pop();
    }

    /// Adds `node`, a block that looks as `look` says, in `room`.
    fn block(&mut self, node: Node, look: &Props, room: Room) {
        let name = node.tag_name().name();
        let page = name == "body";
        let inset = |side: Length| match page {
            false => side,
            true => Length::default(),
        };
        let inner = Room {
            right: room.right.and(inset(look.right)),
            left: room.left.and(inset(look.left)),
            head: room.head || HEADS.contains(&name),
        };
        self.close();
        self.above = self
            .above
            .max(look.top.ems.clamp(0.0, APART));
        self.fresh |= look.before;
        if look.display == Display::Item && look.marked {
            self.marker = Some(marker(node, self.items));
        }
        let from = self.text.plain.len();
        match name {
            "hr" => self.lone(Kind::Rule, inner, look),
            _ => self.part(node, look, inner),
        }
        self.close();
        if let Some(level) = HEADS
            .iter()
            .position(|head| *head == name)
        {
            self.head(from, level as u8);
        }
        self.marker = None;
        self.above = self
            .above
            .max(look.bottom.ems.clamp(0.0, APART));
        self.fresh |= look.after;
    }

    /// Adds what `node`, an element in a line, or what a block holds, says,
    /// looking as `look` says, in `room`.
    fn part(&mut self, node: Node, look: &Props, room: Room) {
        match node.tag_name().name() {
            "br" => return self.end(look, room),
            "img" | "image" => return self.image(node, look, room),
            _ if look.display == Display::Cell && self.open => {
                self.push(CELL, look, room);
            },
            _ => {},
        }
        if self.path.len() > DEPTH {
            return self.flat(node, look, room);
        }
        let (before, after) = signs(node);
        self.say(&before, look, room);
        node.children()
            .fold(0, |items, kid| {
                if let Some(text) = kid
                    .text()
                    .filter(|_| kid.is_text())
                {
                    self.say(text, look, room);
                }
                if kid.is_element() {
                    self.items = items;
                    self.node(kid, look, room);
                }
                items + u32::from(kid.tag_name().name() == "li")
            });
        self.say(&after, look, room);
    }

    /// Adds what `node`, which is too deep to look any other way than `look`
    /// says, holds, in `room`: its text, by paragraphs, and its images.
    fn flat(&mut self, node: Node, look: &Props, room: Room) {
        let hidden = |node: &Node| {
            node.parent_element()
                .is_some_and(|over| RAW.contains(&over.tag_name().name()))
        };
        node.descendants()
            .skip(1)
            .filter(|node| !hidden(node))
            .for_each(|node| match node.tag_name().name() {
                "img" | "image" => self.image(node, look, room),
                "br" => self.end(look, room),
                name if BLOCKS.contains(&name) => self.close(),
                _ => {
                    let said = node
                        .text()
                        .filter(|_| node.is_text());
                    self.say(said.unwrap_or_default(), look, room);
                },
            });
    }

    /// Adds `text`, looking as `look` says, in `room`: its white space run
    /// together, with what stands before it, unless it is kept.
    fn say(&mut self, text: &str, look: &Props, room: Room) {
        text.chars().for_each(|c| {
            let gap = c.is_whitespace() && c != '\u{a0}';
            match (look.pre, gap) {
                (true, _) if c == '\n' => self.end(look, room),
                (true, true) => self.push(' ', look, room),
                (false, true) if self.spaced() => {},
                (false, true) => self.push(' ', look, room),
                (_, false) if c.is_control() => {},
                (_, false) => self.push(c, look, room),
            }
        });
    }

    /// Whether a space here would show nothing: at the start of a paragraph
    /// or a line, or after another.
    fn spaced(&self) -> bool {
        let last = self.text.plain.last();
        !self.open || last.is_none_or(|c| c.is_whitespace() && *c != '\u{a0}')
    }

    /// Ends the line, as a break does, but not where nothing is yet.
    fn end(&mut self, look: &Props, room: Room) {
        if !self.open {
            return;
        }
        if !look.pre {
            self.trim(|c| matches!(c, ' ' | CELL));
        }
        self.push('\n', look, room);
    }

    /// Adds `c`, looking as `look` says, opening a paragraph in `room` if
    /// none is open. Nothing once the book is as long as it may be.
    fn push(&mut self, c: char, look: &Props, room: Room) {
        if self.text.plain.len() >= CHARS {
            return;
        }
        if !self.open {
            self.start(Kind::Text, look, room);
        }
        let style = Style {
            italic: look.italic,
            typed: look.typed,
            case: look.case,
            bold: look.bold,
            caps: look.caps,
            size: look.size,
            rise: look.rise,
        };
        let at = self.text.plain.len() as u32;
        self.text.plain.push(c);
        let Some(para) = self.text.paras.last_mut() else {
            return;
        };
        para.chars.end = at + 1;
        match para.runs.last_mut() {
            Some(run) if run.style == style => run.chars.end = at + 1,
            _ => para.runs.push(Run {
                chars: at..at + 1,
                style,
            }),
        }
    }

    /// Opens a paragraph, a `kind`, in `room`, its lines as `look` says.
    fn start(&mut self, kind: Kind, look: &Props, room: Room) {
        if self.text.paras.len() >= PARAS {
            return;
        }
        let at = self.text.plain.len() as u32;
        let within = |side: Length| Length {
            ems: side.ems.clamp(-INSET, INSET),
            part: side.part.clamp(0.0, 0.3),
        };
        let left = within(room.left);
        let least = -left.ems.max(0.0);
        self.text.paras.push(Para {
            fresh: mem::take(&mut self.fresh),
            above: mem::take(&mut self.above),
            marker: self.marker.take(),
            right: within(room.right),
            indent: Length {
                ems: look.indent.ems.max(least),
                ..look.indent
            },
            runs: Vec::new(),
            align: look.align,
            head: room.head,
            chars: at..at,
            left,
            kind,
        });
        self.open = true;
    }

    /// Takes what is a `gap` off the end of what is open.
    fn trim(&mut self, gap: fn(char) -> bool) {
        let Some(para) = self.text.paras.last_mut() else {
            return;
        };
        while para.chars.end > para.chars.start
            && self
                .text
                .plain
                .last()
                .is_some_and(|c| gap(*c))
        {
            self.text.plain.pop();
            para.chars.end -= 1;
            let run = para.runs.pop().map(|mut run| {
                run.chars.end = para.chars.end;
                run
            });
            para.runs
                .extend(run.filter(|run| !run.chars.is_empty()));
        }
        let end = self.text.plain.len() as u32;
        self.leads
            .iter_mut()
            .rev()
            .take_while(|(chars, _)| chars.end > end)
            .for_each(|(chars, _)| chars.end = end);
    }

    /// Closes the paragraph that is open, if one is: one with nothing in it
    /// goes, and what it was to start with is left for the next.
    fn close(&mut self) {
        if !mem::take(&mut self.open) {
            return;
        }
        self.trim(|c| c.is_whitespace() && c != '\u{a0}');
        let empty = self
            .text
            .paras
            .pop_if(|para| para.kind == Kind::Text && para.runs.is_empty());
        match empty {
            Some(para) => {
                self.above = self.above.max(para.above);
                self.marker = para.marker;
                self.fresh |= para.fresh;
            },
            None => self.text.plain.push('\n'),
        }
    }

    /// Adds a paragraph that is no text, a `kind`, in `room`.
    fn lone(&mut self, kind: Kind, room: Room, look: &Props) {
        self.close();
        self.start(kind, look, room);
        self.close();
    }

    /// Adds the image `node` shows, as a paragraph of its own.
    fn image(&mut self, node: Node, look: &Props, room: Room) {
        let named = |name: &str| {
            node.attributes()
                .find(|at| at.name() == name)
                .map(|at| at.value())
        };
        let Some(href) = named("src").or(named("href")) else {
            return;
        };
        let (path, _) = resolve(&self.file, href);
        let shows = named("alt")
            .unwrap_or_default()
            .to_owned();
        let look = Props {
            align: match look.align {
                Align::Justify => Align::Center,
                align => align,
            },
            ..*look
        };
        self.lone(Kind::Image(path, shows), room, &look);
    }

    /// Lists the heading whose text starts at character `from`, if it has
    /// any, among the heads, `level` deep.
    fn head(&mut self, from: usize, level: u8) {
        let title: String = self.text.plain[from..]
            .iter()
            .collect();
        let title = title
            .split_whitespace()
            .collect::<Vec<&str>>()
            .join(" ");
        if level < 3 && !title.is_empty() {
            self.text.heads.push(Heading {
                at: Some(from as u32),
                depth: level,
                title,
            });
        }
    }

    /// Marks this place as that of `id`, in this file; or as its start.
    fn place(&mut self, id: Option<&str>) {
        let start = !self
            .places
            .contains_key(&(self.file.clone(), None));
        let full = self.places.len() >= PARAS;
        if full || (id.is_none() && !start) {
            return;
        }
        let at = self.text.plain.len() as u32;
        let to = (self.file.clone(), id.map(str::to_owned));
        self.places.entry(to).or_insert(at);
    }
}

/* Utilities for Weaver */

/// The rules `node` brings, if it is a sheet or leads to one, from `file` of
/// `archive`; `sheets` keeps those that files share.
fn sheet(
    node: Node,
    file: &str,
    archive: &mut Archive,
    sheets: &mut HashMap<String, String>,
) -> Option<String> {
    match node.tag_name().name() {
        "style" => Some(node.text()?.to_owned()),
        "link" => {
            let kind = node
                .attribute("rel")
                .unwrap_or_default();
            let (path, _) = resolve(file, node.attribute("href")?);
            if !kind.contains("stylesheet") || kind.contains("alternate") {
                return None;
            }
            let rules = sheets
                .entry(path)
                .or_insert_with_key(|path| {
                    let bytes = archive
                        .read(path)
                        .unwrap_or_default();
                    String::from_utf8_lossy(&bytes).into_owned()
                });
            Some(rules.clone())
        },
        _ => None,
    }
}

/// `node` as rules tell it from others.
fn tag(node: Node) -> Tag {
    let said = |name| {
        node.attribute(name)
            .unwrap_or_default()
    };
    Tag {
        name: lifted(node)
            .unwrap_or(node.tag_name().name())
            .to_lowercase(),
        id: said("id").to_owned(),
        classes: said("class")
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    }
}

/// Which part, from 0, `node` is of the one of [`FORMULAS`] around it, with
/// what that is called, if one is.
fn part<'a>(node: Node<'a, '_>) -> Option<(&'a str, usize)> {
    let over = node
        .parent_element()?
        .tag_name()
        .name();
    let before = |node: Node| {
        node.prev_siblings()
            .skip(1)
            .filter(Node::is_element)
            .take(PARTS)
            .count()
    };
    FORMULAS
        .contains(&over)
        .then(|| (over, before(node)))
}

/// What `node` would be in HTML, if it is what a formula has above or below
/// its line.
fn lifted(node: Node) -> Option<&'static str> {
    match part(node)? {
        ("msup" | "mover" | "mroot", 1) | ("msubsup" | "munderover", 2) => {
            Some("sup")
        },
        ("msub" | "munder" | "msubsup" | "munderover", 1) => Some("sub"),
        _ => None,
    }
}

/// What a line has to say before and after `node` for how a formula draws
/// it: that it is under another, in a fraction, or under a root, in brackets
/// if it is of several signs; and what parts it from the one before it, and
/// what it is in, in a table or in brackets.
fn signs(node: Node) -> (String, String) {
    let flat = node.parent().is_some_and(|over| {
        let line = over.attribute("linethickness");
        let bare =
            |line: &str| line.trim_end_matches(char::is_alphabetic) == "0";
        line.is_some_and(bare)
    });
    let sign = match part(node) {
        Some(("mfrac", 1)) if flat => return ("; ".into(), String::new()),
        Some(("mfrac", _)) if flat => None,
        Some(("mfrac", 1)) => Some("/"),
        Some(("mroot", 1)) => Some("1/"),
        Some(("mfrac" | "mroot", _)) => Some(""),
        _ => None,
    };
    let root = (node.tag_name().name() == "msqrt").then_some("√");
    let apart = apart(node);
    if sign.or(root).is_none() {
        let (open, close) = fence(node);
        return (apart + open, close.to_owned());
    }
    let sign = apart + sign.unwrap_or_default() + root.unwrap_or_default();
    let several = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|node| node.text())
        .filter(|text| !text.trim().is_empty())
        .nth(1)
        .is_some();
    match several {
        true => (sign + "(", ")".into()),
        false => (sign, String::new()),
    }
}

/// What a formula's line says between `node` and the one before it: a table's
/// rows and cells, and what is in brackets, are parted.
fn apart(node: Node) -> String {
    let before = || {
        node.prev_siblings()
            .skip(1)
            .filter(Node::is_element)
            .take(SIGNS)
            .count()
    };
    let over = node.parent_element();
    let fenced = over.filter(|over| over.tag_name().name() == "mfenced");
    match (node.tag_name().name(), fenced) {
        ("mtr" | "mlabeledtr", _) if before() > 0 => "; ".into(),
        ("mtd", _) if before() > 0 => " ".into(),
        (_, Some(over)) if before() > 0 => {
            let signs = over.attribute("separators");
            let signs: Vec<char> = signs
                .unwrap_or(",")
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let sign = signs
                .get(before() - 1)
                .or(signs.last());
            sign.map(char::to_string)
                .unwrap_or_default()
        },
        _ => String::new(),
    }
}

/// The brackets `node` draws around what is in it, if it is an element of a
/// formula that does.
fn fence<'a>(node: Node<'a, '_>) -> (&'a str, &'a str) {
    let says = |name, usual| {
        node.attribute(name)
            .unwrap_or(usual)
    };
    match node.tag_name().name() {
        "mfenced" => (says("open", "("), says("close", ")")),
        _ => ("", ""),
    }
}

/// What marks `node`, an item of a list after `before` others: its number,
/// or a dot.
fn marker(node: Node, before: u32) -> String {
    let list = node.parent_element();
    let numbered = list.is_some_and(|list| list.tag_name().name() == "ol");
    if !numbered {
        return "•".to_owned();
    }
    let first = list
        .and_then(|list| list.attribute("start"))
        .and_then(|start| start.parse::<u32>().ok())
        .unwrap_or(1);
    let own = node
        .attribute("value")
        .and_then(|value| value.parse::<u32>().ok());
    let number = own.unwrap_or(first.saturating_add(before));
    format!("{number}.")
}
