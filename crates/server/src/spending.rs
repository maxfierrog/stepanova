//! # Spending Module
//!
//! What the device's settings show of the agent: the program that answers
//! and how far it reaches, the model behind each tier, whether the server's
//! key may use it and what it costs, and what each tier has cost today and
//! this month, under the day's limit.

use anyhow::Result;
use stepanova_core::wire::AgentState;
use stepanova_core::wire::Reach;
use stepanova_core::wire::Response;
use stepanova_core::wire::Spent;
use stepanova_core::wire::TierCost;

use crate::Means;
use crate::Service;
use crate::jobs::today;
use crate::locked;
use crate::prices::READ;
use crate::prices::name;
use crate::prices::price;

/* CONSTANTS */

/// What answers without a harness, as a person names it.
const CANNED: &str = "A canned answer";
/// What it does then.
const ANSWERS: &str = "answers every question alike";

/* Utilities for Service */

impl Service {
    /// What answers questions here, and what it has cost. The API is asked
    /// what the key may use, now and then, without the tables, which other
    /// requests go on using meanwhile.
    pub(crate) fn agent(&self) -> Result<Response> {
        let Some(agent) = &self.agent else {
            return Ok(Response::Agent(None));
        };
        let (today, month) = {
            let (db, day) = (self.tables(), today());
            (db.usage(day)?, db.usage(db.month(day)?)?)
        };
        let tiers = today
            .into_iter()
            .zip(month)
            .map(|((tier, today), (_, month))| {
                let model = agent.models.of(tier).to_owned();
                let claude = match &agent.means {
                    Means::Harness(harness) => Some(harness.claude()),
                    Means::Answerer(_) => None,
                };
                TierCost {
                    allowed: claude.and_then(|claude| claude.allows(&model)),
                    price: price(&model).map(|p| (p.fresh, p.wrote)),
                    up: !locked(&self.failing).contains(&tier),
                    name: name(&model),
                    model,
                    month,
                    today,
                    tier,
                }
            })
            .collect();
        let (program, reach, powers) = match &agent.means {
            Means::Harness(harness) => {
                (harness.name(), harness.reach(), harness.powers())
            },
            Means::Answerer(_) => (
                CANNED.into(),
                Reach::Nothing,
                vec![ANSWERS.into()],
            ),
        };
        Ok(Response::Agent(Some(AgentState {
            priced: READ.into(),
            daily: agent.daily,
            program,
            powers,
            tiers,
            reach,
        })))
    }

    /// What all the tiers cost from day `since` on.
    pub(crate) fn total(&self, since: u64) -> Result<Spent> {
        let usage = self.tables().usage(since)?;
        Ok(usage
            .into_iter()
            .fold(Spent::default(), |sum, (_, spent)| Spent {
                tokens: sum.tokens + spent.tokens,
                micros: sum.micros + spent.micros,
            }))
    }
}
