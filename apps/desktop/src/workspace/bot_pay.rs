//! What a bot page's who-pays strip needs from the window (`pages::bots::pay_strip`): whether the organization lets
//! work run on a person's plan, the person's own budget as the sidebar's card says it, and a way to open Settings.

use std::rc::Rc;

use gpui_kit::*;

use super::{SettingsSection, Workspace, sidebar_budget};
use crate::pages::bots::{BotPage, BudgetWords, OpenPage, PayFacts};

impl Workspace {
    fn bot_pay_facts(&self, cx: &App) -> PayFacts {
        let scope = self.org_scope.entity.read(cx);
        let budget = scope
            .spend()
            .and_then(|spend| sidebar_budget::card(spend, scope.own_budget()))
            .map(|card| {
                let words = sidebar_budget::words(&card, chrono::Utc::now());
                BudgetWords {
                    figure: words.figure,
                    rest: words.rest,
                    used_share: words.used_share,
                    caption: words.caption,
                }
            });
        PayFacts {
            plans_allowed: self.code_form.access.as_ref().map(|access| access.subscriptions),
            budget,
        }
    }

    /// Give bot page `page` what the window knows now. The page redraws only when it changed.
    pub(super) fn sync_bot_pay(&self, page: &Entity<BotPage>, cx: &mut Context<Self>) {
        let facts = self.bot_pay_facts(cx);
        page.update(cx, |page, cx| page.set_pay_facts(facts, cx));
    }

    /// How a bot page's links open a Settings page.
    pub(super) fn bot_open_page(&self, cx: &Context<Self>) -> OpenPage {
        let workspace = cx.entity().downgrade();
        Rc::new(move |page, window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.open_settings(SettingsSection::Page(page), window, cx);
            });
        })
    }
}
