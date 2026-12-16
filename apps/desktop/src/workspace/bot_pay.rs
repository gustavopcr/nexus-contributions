//! What a bot page's who-pays strip reads from the window (`pages::bots::pay_strip`): whether the organization lets
//! work run on a person's plan, the person's own budget as the sidebar's card says it, and a way to open Settings.
//! The page reads these when it draws, so the workspace does not push them.

use std::rc::Rc;

use gpui_kit::*;

use super::{SettingsSection, Workspace, sidebar_budget};
use crate::pages::bots::{BudgetWords, PayFacts, PayLinks};

/// The links a bot page in `workspace`'s window reads.
pub(super) fn links(workspace: WeakEntity<Workspace>) -> PayLinks {
    let read = workspace.clone();
    PayLinks {
        facts: Rc::new(move |cx: &App| {
            read.upgrade()
                .map(|workspace| facts(workspace.read(cx), cx))
                .unwrap_or_default()
        }),
        open_page: Rc::new(move |page, window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.open_settings(SettingsSection::Page(page), window, cx);
            });
        }),
    }
}

fn facts(workspace: &Workspace, cx: &App) -> PayFacts {
    let scope = workspace.org_scope.entity.read(cx);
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
        plans_allowed: workspace.code_form.access.as_ref().map(|access| access.subscriptions),
        budget,
    }
}
