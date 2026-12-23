//! # Catalog Module
//!
//! Every document's catalog entry, by id, hidden ones included, and the
//! entries the library shows: the visible ones, newest opened first, kept
//! in order as entries change rather than sorted for every frame.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::HashMap;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;

use crate::ports::Arrival;

/* API STRUCTURES */

/// The catalog.
#[derive(Clone, Debug, Default)]
pub(crate) struct Catalog {
    inbound: HashMap<DocID, Vec<Arrival>>,
    entries: BTreeMap<DocID, Meta>,
    recent: Vec<(DocID, Meta)>,
    hidden: Vec<(DocID, Meta)>,
}

/* IMPLEMENTATIONS */

impl Catalog {
    /// The catalog of `entries`.
    pub(crate) fn new(entries: Vec<(DocID, Meta)>) -> Self {
        let mut catalog = Self {
            entries: entries.into_iter().collect(),
            inbound: HashMap::new(),
            recent: Vec::new(),
            hidden: Vec::new(),
        };
        catalog.order();
        catalog
    }

    /// The entry of `doc`, hidden or not.
    pub(crate) fn get(&self, doc: DocID) -> Option<&Meta> {
        self.entries.get(&doc)
    }

    /// The links other documents hold to `doc`, each with the document
    /// holding it; hidden ones count, as they are still there.
    pub(crate) fn arrivals(&self, doc: DocID) -> Vec<Arrival> {
        self.inbound
            .get(&doc)
            .map(|arrivals| {
                arrivals
                    .iter()
                    .filter(|arrival| arrival.from != doc)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The templates, hidden ones too, by title.
    pub(crate) fn templates(&self) -> Vec<(DocID, &Meta)> {
        let mut all: Vec<(DocID, &Meta)> = self
            .entries
            .iter()
            .filter(|(_, meta)| meta.work.template())
            .map(|(doc, meta)| (*doc, meta))
            .collect();
        all.sort_by_cached_key(|(_, meta)| meta.title.to_lowercase());
        all
    }

    /// The hidden entries, in the order of the others.
    pub(crate) fn hidden(&self) -> &[(DocID, Meta)] {
        &self.hidden
    }

    /// The visible entries, newest opened first, after those that hold an
    /// answer not seen yet.
    pub(crate) fn recent(&self) -> &[(DocID, Meta)] {
        &self.recent
    }

    /// The tags documents have, hidden ones too, each spelled as one of
    /// them does: those most have first, and then in order.
    pub(crate) fn tags(&self) -> Vec<String> {
        let mut all: BTreeMap<String, (usize, &String)> = BTreeMap::new();
        self.entries
            .values()
            .flat_map(|meta| &meta.work.tags)
            .for_each(|tag| {
                let (count, _) = all
                    .entry(tag.to_lowercase())
                    .or_insert((0, tag));
                *count += 1;
            });
        let mut tags: Vec<(usize, &String)> = all.into_values().collect();
        tags.sort_by_key(|(count, _)| Reverse(*count));
        tags.into_iter()
            .map(|(_, tag)| tag.clone())
            .collect()
    }

    /// Files `meta` as the entry of `doc`, replacing any before.
    pub(crate) fn put(&mut self, doc: DocID, meta: Meta) {
        self.entries.insert(doc, meta);
        self.order();
    }

    /// Takes the entry of `doc` out.
    pub(crate) fn remove(&mut self, doc: DocID) {
        self.entries.remove(&doc);
        self.order();
    }

    /// Applies `change` to the entries of `docs`, and returns them as
    /// they were before.
    pub(crate) fn change<F>(
        &mut self,
        docs: &[DocID],
        change: F,
    ) -> Vec<(DocID, Meta)>
    where
        F: Fn(&mut Meta),
    {
        let before: Vec<(DocID, Meta)> = docs
            .iter()
            .filter_map(|doc| Some((*doc, self.entries.get(doc)?.clone())))
            .collect();
        docs.iter().for_each(|doc| {
            if let Some(meta) = self.entries.get_mut(doc) {
                change(meta);
            }
        });
        self.order();
        before
    }
}

/* Utilities for Catalog */

impl Catalog {
    fn order(&mut self) {
        let mut all: Vec<(DocID, Meta)> = self
            .entries
            .iter()
            .map(|(doc, meta)| (*doc, meta.clone()))
            .collect();
        all.sort_by_key(|(_, meta)| Reverse((meta.news, meta.opened)));
        (self.hidden, self.recent) = all
            .into_iter()
            .partition(|(_, meta)| meta.hidden);
        self.inbound = HashMap::new();
        self.entries
            .iter()
            .for_each(|(from, meta)| {
                meta.links.iter().for_each(|link| {
                    let arrival = Arrival {
                        title: meta.title.clone(),
                        link: link.clone(),
                        root: meta.root,
                        from: *from,
                    };
                    self.inbound
                        .entry(link.path.doc)
                        .or_default()
                        .push(arrival);
                });
            });
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::version::Stamp;

    #[test]
    fn the_tags_most_have_come_first_whatever_their_capitals() {
        let tagged = |n: u8, tags: &[&str]| {
            let mut meta = Meta::new("Note".into(), Stamp(0));
            meta.work.tags = tags
                .iter()
                .map(|tag| (*tag).to_owned())
                .collect();
            (DocID::new([n; 16]), meta)
        };
        let catalog = Catalog::new(vec![
            tagged(1, &["Lakes", "Seas"]),
            tagged(2, &["Rivers", "seas"]),
        ]);
        assert_eq!(catalog.tags(), ["Seas", "Lakes", "Rivers"]);
    }

    #[test]
    fn what_holds_an_answer_not_seen_comes_first_until_it_is_seen() {
        let filed = |n: u8, news| {
            let meta = Meta::new("AIS".into(), Stamp(n.into()));
            (DocID::new([n; 16]), Meta { news, ..meta })
        };
        let entries = vec![filed(3, false), filed(1, true), filed(2, false)];
        let mut catalog = Catalog::new(entries);
        let order = |catalog: &Catalog| -> Vec<i64> {
            catalog
                .recent()
                .iter()
                .map(|(_, meta)| meta.opened.0)
                .collect()
        };
        assert_eq!(order(&catalog), [1, 3, 2]);
        let (doc, _) = filed(1, false);
        catalog.change(&[doc], |meta| meta.news = false);
        assert_eq!(order(&catalog), [3, 2, 1]);
    }

    #[test]
    fn the_visible_entries_stay_newest_first_and_hidden_ones_are_kept() {
        let meta = |opened| Meta::new("Note".into(), Stamp(opened));
        let doc = |n| DocID::new([n; 16]);
        let mut catalog =
            Catalog::new(vec![(doc(1), meta(1)), (doc(2), meta(2))]);
        let order = |c: &Catalog| {
            c.recent()
                .iter()
                .map(|(d, _)| *d)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&catalog), [doc(2), doc(1)]);
        catalog.put(doc(1), meta(3));
        assert_eq!(order(&catalog), [doc(1), doc(2)]);
        let before = catalog.change(&[doc(1)], |meta| meta.hidden = true);
        assert!(!before[0].1.hidden);
        assert_eq!(order(&catalog), [doc(2)]);
        assert_eq!(catalog.hidden()[0].0, doc(1), "kept");
        catalog.remove(doc(1));
        assert!(catalog.get(doc(1)).is_none());
    }
}
