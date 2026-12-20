//! # Path Module
//!
//! Places within documents. For now, spans of a page's text as highlights
//! hold them: which characters, where they sit on their pages, and the
//! words themselves with a little context on either side, so a highlight
//! still reads right if the text under it can no longer be extracted the
//! same way. The stored quads and quote are authoritative for display.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::geom::Rect;

/* API STRUCTURES */

/// A run of text: characters `from` up to `to` of what `extractor` read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// Where it sits: on each page (from 0), one box per line.
    pub quads: Vec<(u32, Rect)>,
    /// What read the text.
    pub extractor: Extractor,
    /// The text, and the text around it.
    pub quote: Quote,
    /// Its first character.
    pub from: u32,
    /// Just past its last character.
    pub to: u32,
}

/// A span's words, with a little of the text before and after them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Quote {
    /// The text just before it.
    pub before: String,
    /// The text just after it.
    pub after: String,
    /// The text itself.
    pub exact: String,
}

/// What read a document's text: the engine, and its version, since another
/// version may number the characters differently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Extractor {
    /// Which version of it.
    pub version: u32,
    /// Which engine.
    pub engine: u8,
}

/* IMPLEMENTATIONS */

impl Encode for Span {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.from));
        w.uint(u64::from(self.to));
        w.uint(self.quads.len() as u64);
        self.quads
            .iter()
            .for_each(|(page, quad)| {
                w.uint(u64::from(*page));
                w.put(quad);
            });
        w.str(&self.quote.before);
        w.str(&self.quote.exact);
        w.str(&self.quote.after);
        w.uint(u64::from(self.extractor.engine));
        w.uint(u64::from(self.extractor.version));
    }
}

impl Decode for Span {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (from, to) = (small(r)?, small(r)?);
        if from > to {
            return Err(Error::Range);
        }
        let count = r.count()?;
        let quads = (0..count)
            .map(|_| Ok((small(r)?, r.get()?)))
            .collect::<Result<Vec<(u32, Rect)>>>()?;
        let quote = Quote {
            before: r.str()?,
            exact: r.str()?,
            after: r.str()?,
        };
        let engine = u8::try_from(r.uint()?).map_err(|_| Error::Range)?;
        let extractor = Extractor {
            version: small(r)?,
            engine,
        };
        Ok(Span {
            extractor,
            quads,
            quote,
            from,
            to,
        })
    }
}

fn small(r: &mut Reader<'_>) -> Result<u32> {
    u32::try_from(r.uint()?).map_err(|_| Error::Range)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Point;
    use crate::geom::Sp;

    #[test]
    fn spans_round_trip_and_refuse_reversed_ranges() {
        let corner = |x, y| Point::new(Sp(x), Sp(y));
        let quad = Rect {
            min: corner(-5, 10),
            max: corner(400, 30),
        };
        let span = Span {
            quads: vec![(0, quad), (3, quad)],
            extractor: Extractor {
                version: 10,
                engine: 1,
            },
            quote: Quote {
                before: "the ".into(),
                after: " of".into(),
                exact: "measure".into(),
            },
            from: 4,
            to: 11,
        };
        let mut w = Writer::new();
        w.put(&span);
        let bytes = w.finish();
        assert_eq!(
            Reader::new(&bytes).get::<Span>(),
            Ok(span.clone())
        );
        let reversed = Span { from: 12, ..span };
        let mut w = Writer::new();
        w.put(&reversed);
        let bytes = w.finish();
        assert_eq!(
            Reader::new(&bytes).get::<Span>(),
            Err(Error::Range)
        );
    }
}
