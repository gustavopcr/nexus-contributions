//! Who pays for a bot's runs: what the strip under its message box says, when the choice is locked, and what its
//! gauge shows. Design: Nexus page `pag_8qpVhgPs2e2Y`. The drawing is in `pay_strip.rs`.
//!
//! A personal Claude Code bot on a cloud machine can run on its owner's Claude plan or on the Nexus budget. A company
//! bot, a bot of another agent and a bot on the person's own runner have no choice here.

use nexus_client::bots::{Bot, BotOwnerKind, BotPays, BotRunsOn};
use nexus_cloud::desktop::BotAccounts;

/// The agent Gateway lets a plan pay for. A bot carries the registry's `claude-code` or the sessions' `claude`, as the
/// client that made it wrote it.
const CLAUDE: [&str; 2] = ["claude-code", "claude"];
/// A share of a limit this high or more draws the gauge in the low style.
pub(super) const LOW_AT: i64 = 80;

pub(super) const COMPANY: &str = "A company bot runs on the Nexus budget.";
pub(super) const OTHER_AGENT: &str = "Only Claude Code bots can run on a plan.";
pub(super) const PLANS_OFF: &str = "Your organization turned off agent plans.";
pub(super) const EVERY_RUN: &str = "For every run of this bot from now on, its schedules too.";
pub(super) const PICK_ONLY: &str = "A bot changes account only when you pick one.";
/// The account every cloud machine gets, as Settings › Cloud names it.
pub(super) const MAIN_ACCOUNT: &str = "Your Claude plan";

/// What the window knows that the bot page cannot read itself. The workspace gives it (`set_pay_facts`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayFacts {
    /// Whether the organization lets work run on a person's plan. None until Gateway answers.
    pub plans_allowed: Option<bool>,
    /// The person's own budget, as the sidebar's card says it. None until read.
    pub budget: Option<BudgetWords>,
}

/// The person's own budget in words.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetWords {
    /// "$4.10".
    pub figure: String,
    /// "used of $20.00".
    pub rest: String,
    /// The share used, 0 to 1, when the budget has a limit.
    pub used_share: Option<f32>,
    /// "Your budget · resets January 1".
    pub caption: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Payer {
    Plan,
    Budget,
}

/// The strip under the message box.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Strip {
    pub payer: Payer,
    /// Why the person cannot change it. None: the menu opens.
    pub locked: Option<&'static str>,
    /// The gauge beside the payer. None: no gauge (a company bot).
    pub gauge: Option<Gauge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gauge {
    /// Nothing read: an empty ring, never a made-up number.
    Empty,
    /// The share used, in percent.
    Used { percent: i64, low: bool },
}

/// The strip for `bot`, or None where the bot runs on the person's own runner and its sign-in pays.
pub(super) fn strip(bot: &Bot, facts: &PayFacts) -> Option<Strip> {
    if bot.runs_on != BotRunsOn::Cloud {
        return None;
    }
    let budget = || Gauge::of(facts.budget.as_ref());
    let strip = match () {
        _ if bot.owner_kind != BotOwnerKind::Person => Strip {
            payer: Payer::Budget,
            locked: Some(COMPANY),
            gauge: None,
        },
        _ if !CLAUDE.contains(&bot.agent.as_str()) => Strip {
            payer: Payer::Budget,
            locked: Some(OTHER_AGENT),
            gauge: Some(budget()),
        },
        _ if facts.plans_allowed == Some(false) => Strip {
            payer: Payer::Budget,
            locked: Some(PLANS_OFF),
            gauge: Some(budget()),
        },
        _ if bot.pays == Some(BotPays::Plan) => Strip {
            payer: Payer::Plan,
            locked: None,
            // A cloud machine reports no usage for its account (`cloud_accounts.rs`): nothing to show.
            gauge: Some(Gauge::Empty),
        },
        _ => Strip {
            payer: Payer::Budget,
            locked: None,
            gauge: Some(budget()),
        },
    };
    Some(strip)
}

impl Gauge {
    fn of(budget: Option<&BudgetWords>) -> Self {
        match budget.and_then(|budget| budget.used_share) {
            Some(share) => {
                let percent = (share.clamp(0., 1.) * 100.).round() as i64;
                Gauge::Used {
                    percent,
                    low: percent >= LOW_AT,
                }
            }
            None => Gauge::Empty,
        }
    }
}

/// One account in the plan's popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AccountRow {
    /// `""`: the account every machine gets.
    pub id: String,
    pub name: String,
    /// The bot runs on it from its next run.
    pub picked: bool,
}

/// The accounts a bot on the plan can run on, the main one first.
pub(super) fn account_rows(accounts: &BotAccounts) -> Vec<AccountRow> {
    let main = accounts.main.then(|| (String::new(), MAIN_ACCOUNT.to_string()));
    main.into_iter()
        .chain(accounts.extra.iter().cloned())
        .map(|(id, name)| AccountRow {
            picked: id == accounts.picked,
            id,
            name,
        })
        .collect()
}

#[cfg(test)]
#[path = "who_pays_tests.rs"]
mod tests;
