//! # Template Module
//!
//! The templates the agent makes: notes with nothing on them but what is
//! printed on their paper, which it draws in SVG. One is tagged as what it
//! is, and kept out of the library, as it has its place where a new note is
//! begun. It takes the place of nothing: another version of one is another.

use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::backdrop::Again;
use stepanova_core::backdrop::Backdrop;
use stepanova_core::edit::Edit;
use stepanova_core::entry::TEMPLATE;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Work;
use stepanova_draw::drawing::Drawing;
use stepanova_draw::sheet::Printed;

use crate::Service;
use crate::agent::Part;
use crate::import::filed;
use crate::import::stamp;
use crate::plain::plain;
use crate::shelf::Edition;
use crate::sight::Scene;
use crate::sight::paper;

/* CONSTANTS */

/// The most characters one is written in, and its shapes are kept in.
const SOURCE: usize = 200_000;
const DRAWN: usize = 2_000_000;
/// The longest and the shortest side of one, in points: one that is there
/// again and again would else be drawn too often.
const LONGEST: f32 = 3_000.0;
const SHORTEST: f32 = 8.0;

/* API STRUCTURES */

/// Paper the agent drew, not made into a template yet.
pub(crate) struct Paper {
    drawing: Drawing,
    source: String,
    again: Again,
}

/* IMPLEMENTATIONS */

impl Paper {
    /// The paper `source` draws in SVG, there again as `again` says, or why
    /// it cannot be.
    pub(crate) fn drawn(source: &str, again: Again) -> Result<Self> {
        if source.len() > SOURCE {
            bail!("It is too long: at most {SOURCE} characters.");
        }
        let drawing = plain(source)?;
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
        if drawing.svg().len() > DRAWN {
            bail!("It holds too much to draw.");
        }
        Ok(Self {
            source: source.to_owned(),
            drawing,
            again,
        })
    }

    /// Pictures of it as a new note shows it, each after a line saying of
    /// what.
    pub(crate) fn pictures(&self) -> Vec<Part> {
        let svg = self.drawing.svg();
        let backdrop = Backdrop {
            drawing: Hash::of(svg.as_bytes()),
            source: Hash::of(self.source.as_bytes()),
            again: self.again,
        };
        let mut printed = Printed::of(&note(backdrop));
        printed.develop(|_| Some(&svg));
        let paper = paper(&Arc::new(printed), &[]);
        Scene::of(paper.into_iter().collect()).shots()
    }
}

impl Service {
    /// Files a template titled `title` with `paper`.
    pub(crate) fn template(&self, title: &str, paper: &Paper) -> Result<DocID> {
        let backdrop = Backdrop {
            drawing: self
                .objects
                .put(paper.drawing.svg().as_bytes())?,
            source: self
                .objects
                .put(paper.source.as_bytes())?,
            again: paper.again,
        };
        let work = Work {
            tags: vec![TEMPLATE.into()],
            ..Work::default()
        };
        let card = Card {
            hidden: true,
            work,
            ..Meta::new(title.to_owned(), stamp()).card()
        };
        let mut db = self.tables();
        let from = (&self.objects, self.id);
        let (doc, head) = filed(&mut db, from, &note(backdrop), card)?;
        self.index(&mut db, doc, head);
        Ok(doc)
    }

    /// The SVG the paper of note `doc` was drawn in, and where it is again.
    pub(crate) fn source(&self, doc: DocID) -> Result<(String, Again)> {
        let backdrop = self
            .glanced(doc, Edition::Latest)?
            .backdrop()
            .context("Nothing is printed on its paper.")?;
        let source = self
            .objects
            .read(&backdrop.source)
            .context("The server lacks its drawing")?;
        Ok((String::from_utf8(source)?, backdrop.again))
    }
}

/// A note with `backdrop` on its paper and nothing else.
fn note(backdrop: Backdrop) -> Doc {
    let mut doc = Doc::new(Body::Canvas);
    let edit = Edit::Insert {
        tree: Tree::leaf(GlyphID(doc.next()), Body::Backdrop(backdrop)),
        parent: GlyphID::ROOT,
        at: 0,
    };
    let done = doc.apply(&edit);
    debug_assert!(done.is_ok(), "a note takes it");
    doc
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    const LINED: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                         viewBox=\"0 0 509 24\"><path d=\"M30 20H479\" \
                         stroke=\"#999\"/></svg>";

    #[test]
    fn a_template_is_a_hidden_note_with_print_on_its_paper() {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        let paper = Paper::drawn(LINED, Again::Below).unwrap();
        let doc = service
            .template("Lined", &paper)
            .unwrap();
        let (card, _) = service
            .tables()
            .card(doc)
            .unwrap()
            .unwrap();
        assert!(card.hidden && card.work.template() && card.told());
        assert_eq!(card.title, "Lined");
        let (source, again) = service.source(doc).unwrap();
        assert_eq!((&source[..], again), (LINED, Again::Below));
        let listed = service.listed("lined", 1).unwrap();
        assert!(listed.contains("[Lined](stepanova:"), "{listed}");
        assert!(listed.contains("tagged template"), "{listed}");
    }

    #[test]
    fn it_is_shown_as_far_down_as_a_screen_goes() {
        let shown = |again| {
            let parts = Paper::drawn(LINED, again)
                .unwrap()
                .pictures();
            match &parts[..] {
                [Part::Text(told), Part::Image(png)] => {
                    let size = png.len();
                    (told.clone(), size)
                },
                other => panic!("{other:?}"),
            }
        };
        let (once, few) = shown(Again::Never);
        let (below, more) = shown(Again::Below);
        assert!(
            once.contains(", 24") || once.contains(", 3"),
            "{once}"
        );
        assert!(
            below.contains(", 520, 707]") && more > few,
            "{below}"
        );
    }

    #[test]
    fn paper_that_is_blank_or_of_no_size_is_refused() {
        let refused = |svg: &str| {
            Paper::drawn(svg, Again::Everywhere)
                .err()
                .unwrap()
                .to_string()
        };
        let sized = |size: &str, inside: &str| {
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                 viewBox=\"0 0 {size}\">{inside}</svg>"
            )
        };
        let rect = "<rect width=\"2\" height=\"2\"/>";
        assert_eq!(refused(&sized("9 9", "")), "It draws nothing.");
        assert!(refused(&sized("9 4", rect)).contains("9 by 4 points"));
        assert!(refused(&sized("9 4000", rect)).contains("4000"));
        assert!(refused(&"<svg>".repeat(50_000)).contains("too long"));
    }
}
