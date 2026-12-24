//! # Package Module
//!
//! What an EPUB says of itself: where its package is, and in that what the
//! book is called, who wrote it, in what language, which of its files are
//! read in what order, which is its cover, and which lists its contents.
//! Names are looked for by their own part alone, whatever stands before
//! them, so that packages of every version read alike.

use std::collections::BTreeMap;

use roxmltree::Node;

use crate::archive::Archive;
use crate::book::Fault;
use crate::markup;
use crate::markup::first;
use crate::markup::words;

/* CONSTANTS */

const CONTAINER: &str = "META-INF/container.xml";
const LOCKS: &str = "META-INF/encryption.xml";
/// How a file whose letters are only shuffled, as fonts are, is locked.
const SHUFFLES: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];
/// The most files that are read in order.
const SPINE: usize = 5000;
/// How deep a list of contents nests.
const DEPTH: u8 = 8;
/// The most entries a list of contents has.
const ENTRIES: usize = 5000;
/// The longest a title or a name is, in characters.
const LONGEST: usize = 300;

/* TYPE ALIASES */

/// A place in a book: a file, and the name of something in it.
pub(crate) type Target = (String, Option<String>);

/* API STRUCTURES */

/// What an EPUB says of itself; paths are of files in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Package {
    /// The language it is in, as its tag says, such as `en-GB`.
    pub(crate) language: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) title: Option<String>,
    /// The image on its cover.
    pub(crate) cover: Option<String>,
    /// What lists its contents.
    pub(crate) index: Option<String>,
    /// What is read, in order.
    pub(crate) spine: Vec<String>,
}

/// An entry of a list of contents: what it says, how deep it is, from 0,
/// and where it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) title: String,
    pub(crate) to: Target,
    pub(crate) depth: u8,
}

/* STRUCTURES */

/// A file as the package lists it.
struct Item<'a> {
    traits: &'a str,
    path: String,
    kind: &'a str,
    id: &'a str,
}

/* IMPLEMENTATIONS */

impl Package {
    /// The package of the book in `archive`.
    pub(crate) fn read(archive: &mut Archive) -> Result<Self, Fault> {
        let container = archive
            .read(CONTAINER)
            .ok_or(Fault::Foreign)?;
        let root = rooted(&markup::text(&container)).ok_or(Fault::Broken)?;
        let bytes = archive
            .read(&root)
            .ok_or(Fault::Broken)?;
        let package = described(&markup::text(&bytes), &root);
        let locked = archive
            .read(LOCKS)
            .is_some_and(|bytes| locks(&markup::text(&bytes)));
        match package {
            Some(_) if locked => Err(Fault::Locked),
            Some(package) if !package.spine.is_empty() => Ok(package),
            _ => Err(Fault::Broken),
        }
    }

    /// The contents of the book in `archive`, as it lists them itself.
    pub(crate) fn contents(&self, archive: &mut Archive) -> Vec<Entry> {
        let Some(path) = &self.index else {
            return Vec::new();
        };
        archive
            .read(path)
            .map(|bytes| listed(&markup::text(&bytes), path))
            .unwrap_or_default()
    }
}

/// Where `href`, written in file `base`, leads.
pub(crate) fn resolve(base: &str, href: &str) -> Target {
    let (path, name) = match href.split_once('#') {
        Some((path, name)) => (path, Some(plain(name))),
        None => (href, None),
    };
    if path.is_empty() {
        return (base.to_owned(), name);
    }
    let folder = base
        .rsplit_once('/')
        .map_or("", |(folder, _)| folder);
    let path = plain(path);
    let parts = folder
        .split('/')
        .chain(path.split('/'));
    let path = parts
        .filter(|part| !matches!(*part, "" | "."))
        .fold(Vec::new(), |mut path, part| {
            match part {
                ".." => drop(path.pop()),
                part => path.push(part),
            }
            path
        })
        .join("/");
    (path, name)
}

/* Utilities for Package */

/// The path of the package that `text`, a container, names.
fn rooted(text: &str) -> Option<String> {
    let mut room = String::new();
    let doc = markup::parse(text, &mut room)?;
    let root = first(doc.root(), "rootfile")?;
    let path = root.attribute("full-path")?;
    Some(resolve("", path).0)
}

/// Whether `text`, which lists what is locked and how, locks more than
/// fonts.
fn locks(text: &str) -> bool {
    let Some(doc) = markup::strict(text) else {
        return true;
    };
    doc.descendants()
        .filter(|node| node.tag_name().name() == "EncryptionMethod")
        .filter_map(|node| node.attribute("Algorithm"))
        .any(|way| !SHUFFLES.contains(&way))
}

/// The package `text` describes, itself at `path`.
fn described(text: &str, path: &str) -> Option<Package> {
    let mut room = String::new();
    let doc = markup::parse(text, &mut room)?;
    let root = doc.root();
    let said = |name: &'static str| {
        root.descendants()
            .filter(move |node| node.tag_name().name() == name)
            .map(words)
            .map(|words| {
                words
                    .chars()
                    .take(LONGEST)
                    .collect()
            })
            .filter(|words: &String| !words.is_empty())
    };
    let items: Vec<Item> = first(root, "manifest")?
        .children()
        .filter_map(|node| item(node, path))
        .collect();
    let listed: BTreeMap<&str, &Item> = items
        .iter()
        .rev()
        .map(|item| (item.id, item))
        .collect();
    let spine = first(root, "spine")?;
    let authors: Vec<String> = said("creator").take(4).collect();
    Some(Package {
        author: (!authors.is_empty()).then(|| authors.join(", ")),
        index: index(&items, spine),
        cover: cover(root, &items),
        language: said("language").next(),
        title: said("title").next(),
        spine: spine
            .children()
            .filter_map(|node| node.attribute("idref"))
            .filter_map(|id| listed.get(id))
            .map(|item| item.path.clone())
            .take(SPINE)
            .collect(),
    })
}

/// The file `node`, of a package at `path`, lists.
fn item<'a>(node: Node<'a, '_>, path: &str) -> Option<Item<'a>> {
    let said = |name| {
        node.attribute(name)
            .unwrap_or_default()
    };
    let href = node.attribute("href")?;
    Some(Item {
        traits: said("properties"),
        path: resolve(path, href).0,
        kind: said("media-type"),
        id: node.attribute("id")?,
    })
}

/// The one of `items` that lists the contents: the newer kind, which is a
/// page, or else the older, which `spine` names.
fn index(items: &[Item], spine: Node) -> Option<String> {
    let page = items
        .iter()
        .find(|item| has(item.traits, "nav"));
    let list = |item: &&Item| Some(item.id) == spine.attribute("toc");
    page.or_else(|| items.iter().find(list))
        .map(|item| item.path.clone())
}

/// The image among `items` that is the cover: the one that says so, or the
/// one that the package at `root` says is.
fn cover(root: Node, items: &[Item]) -> Option<String> {
    let named = root
        .descendants()
        .find(|node| node.attribute("name") == Some("cover"))
        .and_then(|node| node.attribute("content"));
    items
        .iter()
        .find(|item| has(item.traits, "cover-image"))
        .or_else(|| {
            items
                .iter()
                .find(|item| Some(item.id) == named)
        })
        .filter(|item| item.kind.starts_with("image/"))
        .map(|item| item.path.clone())
}

/// Whether `list`, of words, has `word`.
fn has(list: &str, word: &str) -> bool {
    list.split_whitespace()
        .any(|part| part == word)
}

/// The contents that `text` lists, itself at `path`: a page's nested lists,
/// or the older kind's nested points.
fn listed(text: &str, path: &str) -> Vec<Entry> {
    let mut room = String::new();
    let Some(doc) = markup::parse(text, &mut room) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let map = first(doc.root(), "navMap");
    let list = doc
        .descendants()
        .filter(|node| node.tag_name().name() == "nav")
        .find(|node| {
            node.attributes()
                .any(|at| at.name() == "type" && has(at.value(), "toc"))
        });
    match (map, list.and_then(|list| first(list, "ol"))) {
        (Some(map), _) => points(map, path, 0, &mut out),
        (None, Some(list)) => lines(list, path, 0, &mut out),
        (None, None) => {},
    }
    out.truncate(ENTRIES);
    out
}

/// Adds the entries of `list`, a list of a page at `path`, `depth` deep.
fn lines(list: Node, path: &str, depth: u8, out: &mut Vec<Entry>) {
    let rows = list
        .children()
        .filter(|node| node.tag_name().name() == "li");
    rows.for_each(|row| {
        let named = |name: &'static str| {
            row.children()
                .find(move |node| node.tag_name().name() == name)
        };
        let label = named("a");
        let href = label.and_then(|label| label.attribute("href"));
        if let (Some(label), Some(href)) = (label, href) {
            enter(words(label), resolve(path, href), depth, out);
        }
        let mut under = Vec::new();
        if let (Some(list), true) = (named("ol"), depth < DEPTH) {
            lines(list, path, depth + 1, &mut under);
        }
        let first = under
            .first()
            .map(|entry: &Entry| entry.to.clone());
        if let (None, Some(name), Some(to)) = (label, named("span"), first) {
            enter(words(name), to, depth, out);
        }
        let room = ENTRIES.saturating_sub(out.len());
        out.extend(under.into_iter().take(room));
    });
}

/// Adds the entries of the points in `node`, of a list at `path`, `depth`
/// deep.
fn points(node: Node, path: &str, depth: u8, out: &mut Vec<Entry>) {
    let kids = node
        .children()
        .filter(|node| node.tag_name().name() == "navPoint");
    kids.for_each(|point| {
        let named = |name: &'static str| {
            point
                .children()
                .find(move |node| node.tag_name().name() == name)
        };
        let src = named("content").and_then(|node| node.attribute("src"));
        if let (Some(label), Some(src)) = (named("navLabel"), src) {
            enter(words(label), resolve(path, src), depth, out);
        }
        if depth < DEPTH {
            points(point, path, depth + 1, out);
        }
    });
}

/// Adds the entry titled `title` that leads `to`, unless it says nothing.
fn enter(title: String, to: Target, depth: u8, out: &mut Vec<Entry>) {
    let title: String = title
        .chars()
        .take(LONGEST)
        .collect();
    if !title.is_empty() && out.len() < ENTRIES {
        out.push(Entry { title, to, depth });
    }
}

/// `text` with what is written as `%` and two digits as what it stands for.
fn plain(text: &str) -> String {
    let mut parts = text.split('%');
    let start = parts
        .next()
        .unwrap_or_default()
        .as_bytes()
        .to_vec();
    let bytes = parts.fold(start, |mut out, part| {
        let code = part
            .get(..2)
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        match code {
            Some(code) => {
                out.push(code);
                out.extend(&part.as_bytes()[2..]);
            },
            None => {
                out.push(b'%');
                out.extend(part.as_bytes());
            },
        }
        out
    });
    String::from_utf8_lossy(&bytes).into_owned()
}
