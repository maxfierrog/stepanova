//! # Verbatim Module
//!
//! What of the agent's Markdown is not to be read as Markdown: its formulas
//! and its code, in which a `|`, a `_` or a `>` means something else, and
//! its HTML. Each is taken out before the rest is read, leaving one
//! character that stands for it. A formula is LaTeX between dollar signs, or
//! as LaTeX itself sets it off, in `\(` and `\[`; a dollar sign that no
//! formula follows, as that of a price, is text. Of HTML the text stays, a
//! line break and a raised or lowered word are kept, and what only looks
//! like a tag, as the type in `Vec<u8>`, is shown as written.

use std::mem;
use std::ops::RangeInclusive;

use crate::fetch::LINES;
use crate::reply::Tex;

/* CONSTANTS */

/// The characters that stand for what is taken out: for private use, so no
/// font draws one.
const STANDING: RangeInclusive<char> = '\u{f0000}'..='\u{ffffd}';
/// The tags of HTML, but for those that part lines.
const TAGS: [&str; 40] = [
    "figcaption",
    "colgroup",
    "summary",
    "caption",
    "details",
    "center",
    "figure",
    "strike",
    "strong",
    "small",
    "tbody",
    "tfoot",
    "thead",
    "abbr",
    "cite",
    "code",
    "font",
    "main",
    "mark",
    "samp",
    "span",
    "big",
    "col",
    "del",
    "dfn",
    "img",
    "ins",
    "kbd",
    "sub",
    "sup",
    "var",
    "wbr",
    "em",
    "td",
    "th",
    "a",
    "b",
    "i",
    "s",
    "u",
];
/// The characters LaTeX reads as more than themselves.
const SPECIAL: [char; 10] = ['\\', '{', '}', '$', '&', '#', '^', '_', '~', '%'];

/* ENUMERATIONS */

/// What a piece taken out is.
#[derive(Clone)]
pub(crate) enum Kind {
    /// Code within a line.
    Code(String),
    /// Text, shown as it is.
    Text(String),
    /// A formula.
    Math(Tex),
}

/* API STRUCTURES */

/// A piece taken out of Markdown: how it was written there, and what it is.
pub(crate) struct Piece {
    pub(crate) source: String,
    pub(crate) kind: Kind,
}

/* STRUCTURES */

/// What marks where code begins, and ends: its character, how many there
/// are, and whether it stands in a quote.
struct Fence {
    quoted: bool,
    mark: char,
    long: usize,
}

/// The taking out under way.
#[derive(Default)]
struct Taker {
    fence: Option<Fence>,
    pieces: Vec<Piece>,
    /// What is left.
    text: String,
    /// The lines read since the last that parts paragraphs.
    held: String,
}

/* IMPLEMENTATIONS */

/// `markdown` with its formulas, its code within lines and its HTML taken
/// out, and what was: the first stands where the first of the characters
/// that [`parts`] tells of does. Blocks of code stay.
pub(crate) fn taken(markdown: &str) -> (String, Vec<Piece>) {
    let mut taker = Taker::default();
    markdown
        .replace(|c| STANDING.contains(&c), "")
        .split_inclusive('\n')
        .for_each(|line| taker.line(line));
    taker.flush();
    (taker.text, taker.pieces)
}

/// The parts of `text`: plain text, and the number of the piece that stands
/// after it, if one does.
pub(crate) fn parts(text: &str) -> impl Iterator<Item = (&str, Option<usize>)> {
    text.split_inclusive(|c| STANDING.contains(&c))
        .map(|part| {
            let last = part
                .chars()
                .next_back()
                .filter(|c| STANDING.contains(c));
            let plain = part.trim_end_matches(|c| STANDING.contains(&c));
            (plain, last.map(number))
        })
}

/// `text` with what of `pieces` stands in it as it was written.
pub(crate) fn restored(text: &str, pieces: &[Piece]) -> String {
    parts(text)
        .flat_map(|(plain, piece)| {
            let piece = piece.and_then(|n| pieces.get(n));
            [plain, piece.map_or("", |piece| &piece.source)]
        })
        .collect()
}

/* Utilities for Taker */

impl Taker {
    /// Takes in `line`: as it is, if it is of a block of code or parts
    /// paragraphs, or else to look for pieces in with those around it, as
    /// one may span them.
    fn line(&mut self, line: &str) {
        let bare = unmarked(line);
        let quoted = line.trim_start().starts_with('>');
        let within = |fence: &Fence| quoted || !fence.quoted;
        if let Some(fence) = self
            .fence
            .take_if(|fence| within(fence))
        {
            self.text.push_str(line);
            self.fence = Some(fence).filter(|fence| !fence.ends(bare));
            return;
        }
        self.fence = Fence::begun(bare, quoted);
        if self.fence.is_none() && !bare.trim().is_empty() {
            return self.held.push_str(line);
        }
        self.flush();
        self.text.push_str(line);
    }

    /// Takes the pieces out of the lines held.
    fn flush(&mut self) {
        let held = mem::take(&mut self.held);
        let mut rest = held.as_str();
        while let Some(at) = rest.find(['\\', '`', '$', '<']) {
            self.text.push_str(&rest[..at]);
            rest = &rest[at..];
            let long = match piece(&held[..held.len() - rest.len()], rest) {
                Some((kind, long)) => {
                    self.stand(kind, &rest[..long]);
                    long
                },
                None => {
                    let long = plain(rest);
                    self.text.push_str(&rest[..long]);
                    long
                },
            };
            rest = &rest[long..];
        }
        self.text.push_str(rest);
    }

    /// Has a character stand for a piece of `kind`, written as `source`;
    /// past as many as there are of those, it stays.
    fn stand(&mut self, kind: Kind, source: &str) {
        let standing = u32::try_from(self.pieces.len())
            .ok()
            .and_then(|n| char::from_u32(*STANDING.start() as u32 + n))
            .filter(|c| STANDING.contains(c));
        let Some(standing) = standing else {
            return self.text.push_str(source);
        };
        self.text.push(standing);
        self.pieces.push(Piece {
            source: source.into(),
            kind,
        });
    }
}

impl Fence {
    /// The fence that `bare`, a line without what it stands in, begins code
    /// with, if it does.
    fn begun(bare: &str, quoted: bool) -> Option<Self> {
        let mark = bare
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))?;
        let long = run(bare, mark);
        let begins = long >= 3 && !bare[long..].contains('`');
        begins.then_some(Self { quoted, mark, long })
    }

    /// Whether `bare` ends the code.
    fn ends(&self, bare: &str) -> bool {
        let long = run(bare, self.mark);
        long >= self.long && bare[long..].trim().is_empty()
    }
}

/// The number of the piece that `standing` stands for.
fn number(standing: char) -> usize {
    (standing as u32 - *STANDING.start() as u32) as usize
}

/// How many times `text` begins with `mark`.
fn run(text: &str, mark: char) -> usize {
    text.chars()
        .take_while(|c| *c == mark)
        .count()
}

/// `line` without the marks of the quotes and list items it stands in.
fn unmarked(line: &str) -> &str {
    let bare = line.trim_start_matches([' ', '\t', '>']);
    let counted = bare
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .strip_prefix(['.', ')'])
        .filter(|_| bare.starts_with(|c: char| c.is_ascii_digit()));
    let within = bare
        .strip_prefix(['-', '*', '+'])
        .or(counted)
        .filter(|within| within.starts_with([' ', '\t']));
    within.map_or(bare, unmarked)
}

/// How much of `rest`, which begins with a character that may begin a
/// piece and does not, is text whatever follows it.
fn plain(rest: &str) -> usize {
    let mut chars = rest.chars();
    match chars.next() {
        Some('\\') => {
            1 + chars
                .next()
                .map_or(0, char::len_utf8)
        },
        Some(mark @ ('`' | '$')) => run(rest, mark),
        first => first.map_or(0, char::len_utf8),
    }
}

/// The piece that `rest`, which follows `before`, begins with, if it does,
/// and how long it is as written. None goes on past a row of a table.
fn piece(before: &str, rest: &str) -> Option<(Kind, usize)> {
    let (_, line) = before
        .rsplit_once('\n')
        .unwrap_or(("", before));
    let row = match line.is_empty() {
        true => rest.starts_with('|'),
        false => line.trim_start().starts_with('|'),
    };
    let rest = match rest.split_once('\n') {
        Some((of_row, _)) if row => of_row,
        _ => rest,
    };
    match rest.chars().next()? {
        '<' => raised(rest).or_else(|| tag(rest)),
        '`' => code(rest, row),
        _ => math(rest, line),
    }
}

/// The code that `rest` begins with. In the `row` of a table a bar in it may
/// be written `\|`.
fn code(rest: &str, row: bool) -> Option<(Kind, usize)> {
    let long = run(rest, '`');
    let mark = &rest[..long];
    let held = &rest[long..];
    let end = held
        .match_indices(mark)
        .map(|(at, _)| at)
        .find(|at| {
            !held[..*at].ends_with('`') && !held[at + long..].starts_with('`')
        })?;
    let code = held[..end].replace('\n', " ");
    let code = match row {
        true => code.replace("\\|", "|"),
        false => code,
    };
    let bare = code
        .strip_prefix(' ')
        .and_then(|code| code.strip_suffix(' '))
        .filter(|bare| !bare.trim().is_empty());
    let kind = Kind::Code(bare.unwrap_or(&code).into());
    Some((kind, end + 2 * long))
}

/// The formula that `rest` begins with, its line having `line` before it. A
/// `\[` begins one only where it begins its line: elsewhere it is a bracket.
fn math(rest: &str, line: &str) -> Option<(Kind, usize)> {
    let begins = unmarked(line).is_empty();
    let (display, marks) = match rest {
        _ if rest.starts_with("$$") => (true, ("$$", "$$")),
        _ if rest.starts_with("\\[") && begins => (true, ("\\[", "\\]")),
        _ if rest.starts_with("\\(") => (false, ("\\(", "\\)")),
        _ if rest.starts_with('$') => (false, ("$", "$")),
        _ => return None,
    };
    let held = &rest[marks.0.len()..];
    let end = match marks.0 {
        "$" => within(held)?,
        _ => ended(held, marks.1)?,
    };
    let tex = match line.trim_start().starts_with('>') {
        true => held[..end]
            .split('\n')
            .map(|line| line.trim_start_matches([' ', '>']))
            .collect::<Vec<&str>>()
            .join("\n"),
        false => held[..end].to_owned(),
    };
    let tex = tex.trim().to_owned();
    let long = marks.0.len() + end + marks.1.len();
    (!tex.is_empty()).then_some((Kind::Math(Tex { display, tex }), long))
}

/// Where in `held` its `mark` ends it.
fn ended(held: &str, mark: &str) -> Option<usize> {
    let mut escaped = false;
    held.char_indices()
        .find(|(at, c)| {
            let ends = !escaped && held[*at..].starts_with(mark);
            escaped = !escaped && *c == '\\';
            ends
        })
        .map(|(at, _)| at)
}

/// Where in `held`, which follows a dollar sign, the next ends a formula: it
/// does not where a space is within either, nor where what they hold and
/// what follows both begin with a digit, as between two prices.
fn within(held: &str) -> Option<usize> {
    let (mut escaped, mut depth) = (false, 0);
    let (at, _) = held
        .char_indices()
        .find(|(_, c)| {
            let (ends, before) = (!escaped && *c == '$' && depth <= 0, escaped);
            escaped = !escaped && *c == '\\';
            depth += match c {
                '{' if !before => 1,
                '}' if !before => -1,
                _ => 0,
            };
            ends
        })?;
    let priced = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let loose = held.starts_with(char::is_whitespace)
        || held[..at].ends_with(char::is_whitespace);
    let prices = priced(held) && priced(&held[at + 1..]);
    (at > 0 && !loose && !prices).then_some(at)
}

/// The raised or lowered word that `rest` begins with, as a formula.
fn raised(rest: &str) -> Option<(Kind, usize)> {
    let marks = [("<sup>", "</sup>", '^'), ("<sub>", "</sub>", '_')];
    let (first, last, mark) = marks
        .into_iter()
        .find(|(first, ..)| rest.starts_with(first))?;
    let (held, _) = rest[first.len()..].split_once(last)?;
    if held.trim().is_empty() || held.contains(SPECIAL) || held.contains('<') {
        return None;
    }
    let letters = held
        .chars()
        .filter(|c| c.is_alphabetic())
        .count();
    let word = match letters > 1 {
        true => format!("\\text{{{held}}}"),
        false => held.to_owned(),
    };
    let tex = Tex {
        tex: format!("{{}}{mark}{{{word}}}"),
        display: false,
    };
    Some((
        Kind::Math(tex),
        first.len() + held.len() + last.len(),
    ))
}

/// What the tag or the comment that `rest` begins with is in text; the
/// character itself if it begins neither, and nothing if it begins an
/// address, which Markdown reads.
fn tag(rest: &str) -> Option<(Kind, usize)> {
    if let Some((comment, _)) = rest.split_once("-->")
        && rest.starts_with("<!--")
    {
        return Some((Kind::Text(String::new()), comment.len() + 3));
    }
    let (inside, after) = rest[1..]
        .split_once('>')
        .unwrap_or_default();
    let address = inside
        .split_once(':')
        .is_some_and(|(scheme, _)| {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric())
        });
    if address && !inside.contains(char::is_whitespace) {
        return None;
    }
    let closes = inside.starts_with('/');
    let name = inside
        .trim_start_matches('/')
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or_default();
    let parts = LINES.contains(&name);
    if !parts && name != "hr" && !TAGS.contains(&name) {
        return Some((Kind::Text("<".into()), 1));
    }
    let more = !after.is_empty() && !after.starts_with('\n');
    let text = match name {
        "br" | "hr" => "\n",
        "td" | "th" if closes => " ",
        _ if closes && parts && more => "\n",
        _ => "",
    };
    Some((Kind::Text(text.into()), inside.len() + 2))
}

#[cfg(test)]
mod test {
    use super::*;

    /// `markdown` once taken apart: each piece where it stood, as what it
    /// is.
    fn shown(markdown: &str) -> String {
        let (text, pieces) = taken(markdown);
        assert_eq!(
            restored(&text, &pieces),
            markdown,
            "as it was written"
        );
        parts(&text)
            .map(|(plain, piece)| {
                let kind = piece.map(|n| &pieces[n].kind);
                let piece = match kind {
                    Some(Kind::Math(Tex { tex, display: true })) => {
                        format!("[[{tex}]]")
                    },
                    Some(Kind::Math(Tex { tex, .. })) => format!("[{tex}]"),
                    Some(Kind::Code(code)) => format!("({code})"),
                    Some(Kind::Text(text)) => text.clone(),
                    None => String::new(),
                };
                format!("{plain}{piece}")
            })
            .collect()
    }

    /// Checks what each of `cases` is shown as.
    fn check<const N: usize>(cases: [(&str, &str); N]) {
        cases
            .into_iter()
            .for_each(|(markdown, due)| assert_eq!(shown(markdown), due));
    }

    #[test]
    fn a_dollar_sign_begins_a_formula_unless_it_is_a_price() {
        check([
            (
                "so $x^2$, $n$th and $$y$$",
                "so [x^2], [n]th and [[y]]",
            ),
            ("$5-$10 a month, or $6", "$5-$10 a month, or $6"),
            (
                "between $5 and $x$ of it",
                "between $5 and [x] of it",
            ),
            (
                "$\\sim$10 GB, \\$5 and $\\$5$",
                "[\\sim]10 GB, \\$5 and [\\$5]",
            ),
            ("$\\text{if $x$ is}$ so", "[\\text{if $x$ is}] so"),
            ("$HOME and $PATH", "$HOME and $PATH"),
            ("$one\n\ntwo$", "$one\n\ntwo$"),
            ("it is $a\n+ b$ then", "it is [a\n+ b] then"),
        ]);
    }

    #[test]
    fn latex_marks_set_off_a_formula_and_escaped_brackets_do_not() {
        check([
            ("so \\(x|y\\) is", "so [x|y] is"),
            ("\\[\na \\\\\nb\n\\]\n", "[[a \\\\\nb]]\n"),
            ("- \\[ x \\]\n", "- [[x]]\n"),
            ("as in \\[1\\]", "as in \\[1\\]"),
            ("> $$\n> a\n> $$\n", "> [[a]]\n"),
        ]);
    }

    #[test]
    fn a_row_keeps_the_bars_of_its_formulas_and_its_code() {
        check([
            ("| $P(A|B)$ | rest |\n", "| [P(A|B)] | rest |\n"),
            (
                "| $\\|x\\|$ | `a|b` |\n",
                "| [\\|x\\|] | (a|b) |\n",
            ),
            ("| `a\\|b` |\n", "| (a|b) |\n"),
            (
                "| $x | y |\n| z$ | w |\n",
                "| $x | y |\n| z$ | w |\n",
            ),
        ]);
    }

    #[test]
    fn nothing_is_taken_out_of_code() {
        check([
            (
                "```sh\necho $a$ <b> `c`\n```\n$x$",
                "```sh\necho $a$ <b> `c`\n```\n[x]",
            ),
            (
                "1. ```\n   $a$\n   ```\n   $x$",
                "1. ```\n   $a$\n   ```\n   [x]",
            ),
            ("> ~~~\n> $a$\n\n$x$", "> ~~~\n> $a$\n\n[x]"),
            (
                "`` a`$b$ `` and ```x``` or `y",
                "(a`$b$) and (x) or `y",
            ),
        ]);
    }

    #[test]
    fn html_leaves_its_text_and_what_only_looks_like_it_stays() {
        check([
            (
                "10<sup>-3</sup> H<sub>2</sub>O 1<sup>st</sup>",
                "10[{}^{-3}] H[{}_{2}]O 1[{}^{\\text{st}}]",
            ),
            ("| one<br>two |", "| one\ntwo |"),
            (
                "a <b>bold</b> <span class=\"x\">word</span>",
                "a bold word",
            ),
            (
                "<details>\n<summary>More</summary>\n\nText\n</details>",
                "\nMore\n\nText\n",
            ),
            ("<p>one</p><p>two</p>", "one\ntwo"),
            (
                "Vec<u8> and a < b, <!-- no -->see",
                "Vec<u8> and a < b, see",
            ),
            ("at <https://a.org/b>", "at <https://a.org/b>"),
        ]);
    }
}
