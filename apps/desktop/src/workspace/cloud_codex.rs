//! A new Codex cloud session on the person's ChatGPT plan, while its machine signs in (design page "Codex", board C1):
//! the card above the composer with Codex's code, OpenAI's page opened once when the code arrives, and "Use Team API
//! instead", which starts the session again on Team API. The words and rules are
//! `crate::cloud::codex_sign_in`'s; the sign-in itself runs in the start (`cloud::project_start`).

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use nexus_workbench::event::{SessionAgent, Via};

use super::cloud_view::{card, note_line, title_line};
use super::code_view::CodeView;
use super::{View, Workspace, glyph};
use crate::cloud::CloudStart;
use crate::cloud::codex_sign_in::{self as words, Code};
use crate::cloud::waiting::Waiting;
use crate::pages::ui;
use crate::palette::Palette;

/// The code the start of `view` waits on, while its machine signs Codex in.
fn waiting_code(view: &CodeView) -> Option<Code> {
    let start = view.pending.as_ref()?.cloud.as_ref()?;
    let machine = start.run.machine()?;
    let login = crate::machines::get().codex_login(&machine);
    words::shows_card(start.new.agent, start.new.via, login.as_ref())
        .then(|| words::waiting_code(login.as_ref()))
        .flatten()
}

impl Workspace {
    /// Whether the first message of `view` waits for Codex's sign-in: it says "Sends when Codex is signed in".
    pub(super) fn waits_for_codex(&self, view: &CodeView) -> bool {
        waiting_code(view).is_some()
    }

    /// The ChatGPT account this computer's Codex is signed in to, for the card to name.
    fn codex_email(&self) -> Option<String> {
        let plans = self.plan_probe.reading()?.as_ref().ok()?;
        plans
            .iter()
            .find(|plan| plan.agent == SessionAgent::Codex && plan.account.is_none() && plan.signed_in)
            .and_then(|plan| plan.email.clone())
    }

    /// The machine showed a new code: OpenAI's page opens once for it. Called whenever the machines change.
    pub(super) fn open_codex_page_once(&mut self, cx: &mut Context<Self>) {
        let View::Code(view) = &self.view else { return };
        let Some(code) = waiting_code(view) else { return };
        if self.cloud_ui.codex_opened.as_deref() == Some(code.code.as_str()) {
            return;
        }
        self.cloud_ui.codex_opened = Some(code.code.clone());
        crate::external_link::open(&code.link, cx);
    }

    /// C1: the code to enter, Copy, the expiry, "Use Team API instead" and "Open the page again". None while no
    /// code waits.
    pub(super) fn render_codex_sign_in(
        &self,
        view: &CodeView,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let code = waiting_code(view)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
        let (copy, link) = (code.code.clone(), code.link.clone());
        let head = h_flex()
            .gap(px(10.))
            .items_start()
            .child(glyph(Lucide::KeyRound, palette.icon))
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(2.))
                    .child(title_line(words::TITLE, palette))
                    .child(note_line(words::note(self.codex_email().as_deref()), palette)),
            );
        let line = h_flex()
            .gap(px(12.))
            .items_center()
            .pl(px(26.))
            .child(
                div()
                    .debug_selector(|| "codex-sign-in-code".into())
                    .font_family(ui::MONO)
                    .text_size(px(20.))
                    .text_color(palette.strong)
                    .child(code.code.clone()),
            )
            .child(
                ui::button("codex-copy", words::COPY, palette)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))),
            )
            .child(note_line(words::expires_line(code.expires_at, now), palette));
        let actions = h_flex()
            .gap(px(8.))
            .justify_end()
            .child(
                ui::ghost_button("codex-team-api", words::TEAM_API, palette)
                    .on_click(cx.listener(|this, _, window, cx| this.codex_on_team_api(window, cx))),
            )
            .child(
                ui::button("codex-open-again", words::OPEN_AGAIN, palette)
                    .on_click(move |_, _, cx| crate::external_link::open(&link, cx)),
            );
        Some(
            card(palette)
                .debug_selector(|| "codex-sign-in-card".into())
                .child(head)
                .child(line)
                .child(actions)
                .into_any_element(),
        )
    }

    /// Settings › Cloud's Codex "Use Team API instead" (A3): Codex sessions run on Team API until the person picks the
    /// plan again in Who pays, and New session opens on Cloud.
    pub(super) fn codex_cloud_on_team_api(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.code_form.save_via(SessionAgent::Codex, Some(Via::Nexus));
        self.open_new_code(window, cx);
        self.pick_cloud(window, cx);
    }

    /// "Use Team API instead": this start ends and its machine goes; the same messages start again on Team API, in
    /// the same view.
    fn codex_on_team_api(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::Code(view) = &mut self.view else { return };
        let Some(pending) = view.pending.as_mut() else { return };
        let Some(old) = pending.cloud.clone() else { return };
        let fresh = team_api_start(&old);
        pending.new.via = Via::Nexus;
        pending.failed = None;
        pending.cloud = Some(fresh.clone());
        let draft = view.id.clone();
        // The old start stops at its next look, and its machine is deleted: it ran nothing yet.
        old.waiting.end();
        if let (Some(cloud), Some(machine)) = (crate::cloud::get(), old.run.machine()) {
            crate::code_run::runtime().spawn(async move {
                let machines = crate::machines::get();
                let end = crate::cloud::words::End::Delete;
                if let Err(error) = crate::cloud::end_session(&machines, &cloud, &machine, end, true).await {
                    eprintln!("nexus-desktop-gpui: cloud: the Codex sign-in machine stays: {error}");
                }
            });
        }
        self.cloud_ui.codex_opened = None;
        self.run_cloud_start(draft, fresh, window, cx);
        cx.notify();
    }
}

/// `start` again on Team API: a new request, a new run of the same target, and the messages that waited behind it.
fn team_api_start(start: &CloudStart) -> CloudStart {
    let mut new = start.new.clone();
    new.via = Via::Nexus;
    let waiting = Waiting::default();
    for message in start.waiting.take_all() {
        let _ = waiting.push(message);
    }
    let run = match start.run.project_id() {
        Some(project) => crate::cloud::project_start::ProjectRun::new(project),
        None => crate::cloud::run_of(&start.repo),
    };
    CloudStart {
        request_id: uuid::Uuid::new_v4().to_string(),
        repo: start.repo.clone(),
        new,
        waiting,
        run,
        memory: None,
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn team_api_starts_again_on_nexus_with_the_waiting_messages() {
        let new = crate::code_run::NewSession {
            project_id: String::new(),
            agent: SessionAgent::Codex,
            model: None,
            permission_mode: "default".into(),
            effort: None,
            via: Via::Subscription,
            provider: None,
            worktree: false,
            review: None,
            base: None,
            text: "Add pagination".into(),
            attachments: Default::default(),
        };
        let old = CloudStart {
            request_id: "r1".into(),
            repo: "acme/api".into(),
            new,
            waiting: Waiting::default(),
            run: crate::cloud::run_of("acme/api"),
            memory: None,
        };
        let _ = old.waiting.push(crate::cloud::waiting::Message {
            id: 1,
            text: "and tests".into(),
            attachments: Default::default(),
        });
        let fresh = team_api_start(&old);
        assert_eq!(fresh.new.via, Via::Nexus);
        assert_ne!(fresh.request_id, old.request_id);
        assert_eq!(fresh.new.text, "Add pagination");
        assert_eq!(fresh.waiting.take_all().len(), 1);
        assert!(old.waiting.take_all().is_empty());
    }
}
