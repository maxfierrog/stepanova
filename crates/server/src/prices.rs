//! # Prices Module
//!
//! What the models cost, in one table, as Anthropic listed them on the day
//! [`READ`], and what an answer's tokens come to by it. A price is what a
//! million tokens cost, in millionths of a dollar, so a token costs a
//! millionth of it. A model the table lacks is counted as the dearest one
//! in it, so that no limit is passed for want of a price.

use serde_json::Value;
use stepanova_core::wire::Spent;

/* CONSTANTS */

/// The day the prices were read.
pub const READ: &str = "2026-12-22";
/// What a search of the web costs, apart from what the model reads of it.
const SEARCH: u64 = 10_000;
/// A prompt longer than this costs more from some models.
const LONG: u64 = 100_000;
const MILLION: u64 = 1_000_000;
/// How many tokens read again count as one: each costs a tenth of one read
/// afresh.
const AGAIN: u64 = 10;

/// Each model's prices, by how its name starts: a model takes the first
/// line it matches.
const PRICES: [(&str, Price); 16] = [
    (
        "claude-fable-5-2",
        dollars([8.0, 10.0, 16.0, 0.2, 40.0]),
    ),
    (
        "claude-fable-5-1",
        dollars([10.0, 12.5, 20.0, 0.25, 50.0]),
    ),
    (
        "claude-fable-5",
        dollars([10.0, 12.5, 20.0, 1.0, 50.0]),
    ),
    (
        "claude-opus-5-6",
        dollars([4.0, 5.0, 8.0, 0.2, 20.0]),
    ),
    (
        "claude-opus-5-5",
        dollars([4.0, 5.0, 8.0, 0.2, 20.0]),
    ),
    (
        "claude-opus-5",
        dollars([5.0, 6.25, 10.0, 0.5, 25.0]),
    ),
    (
        "claude-opus-4-8",
        dollars([5.0, 6.25, 10.0, 0.5, 25.0]),
    ),
    (
        "claude-opus-4-7",
        dollars([5.0, 6.25, 10.0, 0.5, 25.0]),
    ),
    (
        "claude-opus-4-6",
        dollars([5.0, 6.25, 10.0, 0.5, 25.0]),
    ),
    (
        "claude-opus-4-5",
        dollars([5.0, 6.25, 10.0, 0.5, 25.0]),
    ),
    (
        "claude-sonnet-5-6",
        dollars([2.0, 2.5, 4.0, 0.1, 10.0]),
    ),
    (
        "claude-sonnet-5-5",
        dollars([2.0, 2.5, 4.0, 0.1, 10.0]),
    ),
    (
        "claude-sonnet-5",
        dollars([2.0, 2.5, 4.0, 0.2, 10.0]),
    ),
    (
        "claude-sonnet-4-6",
        dollars([3.0, 3.75, 6.0, 0.3, 15.0]),
    ),
    (
        "claude-haiku-5-5",
        longer([0.1, 0.125, 0.2, 0.01, 0.5], 5),
    ),
    (
        "claude-haiku-4-5",
        dollars([1.0, 1.25, 2.0, 0.1, 5.0]),
    ),
];

/* API STRUCTURES */

/// What a million tokens cost, in millionths of a dollar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Price {
    /// Written to the cache for five minutes.
    pub brief: u64,
    /// Written by the model.
    pub wrote: u64,
    /// Read afresh.
    pub fresh: u64,
    /// Read from the cache.
    pub again: u64,
    /// Written to the cache for an hour.
    pub hour: u64,
    /// How many times as much it all costs once a prompt passes
    /// [`LONG`].
    pub long: u64,
}

/// What an answer read and wrote, in tokens, as the API counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// The searches of the web it made.
    pub searches: u64,
    /// Written to the cache, for however long.
    pub cached: u64,
    /// Written by the model.
    pub wrote: u64,
    /// Read afresh.
    pub fresh: u64,
    /// Read from the cache.
    pub again: u64,
    /// Written to the cache for an hour, of `cached`.
    pub hour: u64,
}

/* IMPLEMENTATIONS */

/// The price of `model`, if the table has it.
pub fn price(model: &str) -> Option<Price> {
    PRICES
        .iter()
        .find(|(name, _)| model.starts_with(name))
        .map(|(_, price)| *price)
}

/// `model`, as the API names it, as a person does: "Sonnet 5.5" for
/// `claude-sonnet-5-5`, whatever date ends it.
pub fn name(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else {
        return model.to_owned();
    };
    let digits = |part: &&str| part.len() < 8 && part.parse::<u32>().is_ok();
    let dated = |part: &&str| part.len() == 8 && part.parse::<u32>().is_ok();
    let parts = || {
        rest.split('-')
            .filter(|part| !dated(part))
    };
    let words = parts()
        .filter(|part| !digits(part))
        .map(capital);
    let number = parts()
        .filter(digits)
        .collect::<Vec<&str>>()
        .join(".");
    words
        .chain((!number.is_empty()).then_some(number))
        .collect::<Vec<String>>()
        .join(" ")
}

impl Usage {
    /// Takes in what `usage`, as the API writes it, says: of each count,
    /// the latest it gives.
    pub fn hear(&mut self, usage: &Value) {
        let kept = &usage["cache_creation"]["ephemeral_1h_input_tokens"];
        let searched = &usage["server_tool_use"]["web_search_requests"];
        [
            (
                &mut self.cached,
                &usage["cache_creation_input_tokens"],
            ),
            (&mut self.again, &usage["cache_read_input_tokens"]),
            (&mut self.wrote, &usage["output_tokens"]),
            (&mut self.fresh, &usage["input_tokens"]),
            (&mut self.searches, searched),
            (&mut self.hour, kept),
        ]
        .into_iter()
        .for_each(|(count, said)| *count = said.as_u64().unwrap_or(*count));
    }

    /// What it comes to, from `model`: every token read and written, those
    /// read again counted as the part of one that they cost, and their
    /// price.
    pub fn spent(&self, model: &str) -> Spent {
        let read = self.fresh + self.cached + self.again;
        let price = price(model).unwrap_or_else(dearest);
        let hour = self.hour.min(self.cached);
        let times = match read > LONG {
            true => price.long,
            false => 1,
        };
        let tokens = (self.cached - hour) * price.brief
            + self.wrote * price.wrote
            + self.fresh * price.fresh
            + self.again * price.again
            + hour * price.hour;
        Spent {
            micros: (tokens * times).div_ceil(MILLION) + self.searches * SEARCH,
            tokens: self.fresh + self.cached + self.again / AGAIN + self.wrote,
        }
    }
}

/* Utilities for prices */

/// The dearest price of the table.
fn dearest() -> Price {
    let (_, price) = PRICES
        .into_iter()
        .max_by_key(|(_, price)| price.wrote)
        .unwrap_or(PRICES[0]);
    price
}

/// The price whose tokens cost, in dollars a million: read afresh, written
/// to the cache for five minutes and for an hour, read from it, and
/// written by the model.
const fn dollars(costs: [f64; 5]) -> Price {
    longer(costs, 1)
}

/// The price of `costs`, `long` times as much for a long prompt.
const fn longer(costs: [f64; 5], long: u64) -> Price {
    let [fresh, brief, hour, again, wrote] = costs;
    Price {
        brief: micros(brief),
        wrote: micros(wrote),
        fresh: micros(fresh),
        again: micros(again),
        hour: micros(hour),
        long,
    }
}

/// `dollars` in millionths of one.
const fn micros(dollars: f64) -> u64 {
    (dollars * 1e6 + 0.5) as u64
}

/// `word` with its first letter a capital.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| {
            first
                .to_uppercase()
                .chain(letters)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;

    #[test]
    fn a_model_is_named_as_a_person_names_it() {
        let names = [
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("claude-sonnet-5-5", "Sonnet 5.5"),
            ("claude-3-5-haiku-20241022", "Haiku 3.5"),
            ("claude-opus-5", "Opus 5"),
            ("canned", "canned"),
        ];
        names
            .into_iter()
            .for_each(|(model, said)| assert_eq!(name(model), said));
    }

    #[test]
    fn a_model_takes_the_price_of_its_own_line() {
        let fresh = |model| price(model).map(|price| price.fresh);
        assert_eq!(fresh("claude-opus-5-5"), Some(4_000_000));
        assert_eq!(fresh("claude-opus-5-20260601"), Some(5_000_000));
        assert_eq!(fresh("claude-haiku-5-5"), Some(100_000));
        assert_eq!(fresh("gpt"), None);
    }

    #[test]
    fn an_answer_costs_what_each_kind_of_token_does() {
        let mut usage = Usage::default();
        usage.hear(&json!({
            "cache_creation": { "ephemeral_1h_input_tokens": 1_000 },
            "server_tool_use": { "web_search_requests": 2 },
            "cache_creation_input_tokens": 3_000,
            "cache_read_input_tokens": 10_000,
            "input_tokens": 500,
            "output_tokens": 1,
        }));
        usage.hear(&json!({ "output_tokens": 800 }));
        let spent = usage.spent("claude-sonnet-5-5");
        assert_eq!(spent.tokens, 3_000 + 10_000 / 10 + 500 + 800);
        let tokens = 2_000 * 25 / 10 + 1_000 * 4 + 1_000 + 500 * 2 + 8_000;
        assert_eq!(spent.micros, tokens + 20_000);
        let unknown = usage.spent("another");
        assert!(unknown.micros > spent.micros, "as the dearest");
        let long = Usage {
            fresh: 100_001,
            ..Usage::default()
        };
        let costs = long
            .spent("claude-haiku-5-5")
            .micros;
        assert_eq!(costs, 50_001, "five times as much");
    }

    #[test]
    fn what_is_read_again_counts_as_what_it_costs() {
        let usage = Usage {
            again: 100_000,
            cached: 2_000,
            wrote: 500,
            ..Usage::default()
        };
        assert_eq!(
            usage
                .spent("claude-opus-5-6")
                .tokens,
            12_500
        );
    }
}
