//! Load the answer behind a subsession preview on the parent's owning host.

use std::sync::Arc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;
use nexus_desktop_code_view::result_pages::{Answer, Current, Place, Progress, State};
use nexus_workbench::event::Sender;
use nexus_workbench::session_results::{
    ReadResult,
    pages::{Failure, Request},
};

use super::{
    View, Workspace,
    runs::{Runs, Source},
    session_message_body, subsession_card,
};
use crate::{code::Block, i18n::tr, palette::Palette};

pub(super) fn body_tests(ws: &Workspace, place: &Place, result: &ReadResult) -> Option<String> {
    if let View::Code(view) = &ws.view
        && let Some((State::Complete { tests, .. }, _)) = view.result_pages.get(place, result)
    {
        return tests.clone();
    }
    nexus_workbench::branch_changes::tests_line(&result.text)
}

pub(super) fn render(
    ws: &Workspace,
    place: Place,
    id: impl Into<SharedString>,
    result: &ReadResult,
    palette: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = id.into();
    let View::Code(view) = &ws.view else {
        return div().id(id);
    };
    if !result.is_preview() {
        return session_message_body::render(id, &result.text, palette);
    }
    let state = view.result_pages.get(&place, result);
    if let Some((State::Complete { text, .. }, current)) = state {
        return session_message_body::render_with_copy(id, text.clone(), palette, tr("Copy"), Some(current.clone()));
    }
    let control = match state.map(|(state, _)| state) {
        Some(State::Loading) => status(tr("Loading full result…"), palette),
        Some(State::Failed(Failure::Denied)) => status(tr("Access to the full result was denied."), palette),
        Some(State::Failed(Failure::Unavailable)) => status(tr("The full result is unavailable."), palette),
        Some(State::Failed(Failure::Retryable)) => {
            load_button(ws, place, result, tr("Retry loading full result"), palette, cx)
        }
        Some(State::Complete { .. }) => unreachable!(),
        None if result.page_request().is_some() => load_button(ws, place, result, tr("Load full result"), palette, cx),
        None => status(tr("The full result is unavailable."), palette),
    };
    v_flex()
        .id(SharedString::from(format!("{id}-paging")))
        .w_full()
        .min_w_0()
        .gap_1()
        .child(status(tr("Result preview"), palette))
        .child(control)
        .child(session_message_body::render_with_copy(
            id,
            result.text.clone().into(),
            palette,
            tr("Copy preview"),
            None,
        ))
}

fn status(label: SharedString, palette: Palette) -> AnyElement {
    div()
        .text_sm()
        .text_color(palette.muted)
        .child(label)
        .into_any_element()
}

fn load_button(
    ws: &Workspace,
    place: Place,
    result: &ReadResult,
    label: SharedString,
    palette: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let View::Code(view) = &ws.view else { unreachable!() };
    let parent = view.id.clone();
    let result = result.clone();
    crate::ui::buttons::ghost_button("load-result", label, palette)
        .debug_selector(|| "load-full-session-result".into())
        .self_start()
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            load(this, &parent, place.clone(), result.clone(), cx);
        }))
        .into_any_element()
}

/// Resolve the source from the open parent. A missing remote route cannot fall back to this computer.
fn source(ws: &Workspace, parent: &str) -> Option<(Runs, Current)> {
    let session = ws.code_session().filter(|session| session.id == parent)?;
    let runs = ws.runs(parent)?;
    let current = match runs.source() {
        Source::Local { data, scope } => {
            let (read_data, read_scope) = ws.code.as_ref()?.store_source();
            if session.machine.is_some() || data != read_data || scope != read_scope {
                return None;
            }
            runs.source_guard()
        }
        Source::Machine(machine) => {
            if session.machine.as_deref() != Some(&machine) {
                return None;
            }
            let authority = ws.gateway_account_authority.clone()?;
            let machines = ws.machine_source.clone();
            let parent = parent.to_string();
            Arc::new(move || authority.current() && machines.machine_of(&parent).as_ref() == Some(&machine))
        }
    };
    Some((runs, current))
}

fn row(ws: &Workspace, parent: &str, place: &Place, result: &ReadResult) -> Option<usize> {
    let View::Code(view) = &ws.view else { return None };
    if view.id != parent {
        return None;
    }
    match place {
        Place::Card(child) => {
            (view.subsessions.results.get(child)? == result).then_some(*view.subsessions.starts.get(child)?)
        }
        Place::Frame { message, index } => {
            let (row, (text, sender)) =
                view.blocks
                    .iter()
                    .enumerate()
                    .find_map(|(row, block)| match block.inner() {
                        Block::User {
                            seq,
                            text,
                            from: Some(Sender::Session { thread_id, .. }),
                            ..
                        } if seq == message => Some((row, (text, thread_id))),
                        _ => None,
                    })?;
            (!view.subsessions.has_card(&result.session_id)
                && subsession_card::own_results(ws, sender, text)?
                    .iter()
                    .any(|(at, read)| at == index && read == result))
            .then_some(row)
        }
    }
}

fn load(ws: &mut Workspace, parent: &str, place: Place, result: ReadResult, cx: &mut Context<Workspace>) {
    let Some(ix) = row(ws, parent, &place, &result) else {
        return;
    };
    let Some((turn_end, prefix)) = result.page_request() else {
        return;
    };
    let mut answer = Answer::new(prefix.to_string());
    let reader = source(ws, parent)
        .filter(|(_, current)| current())
        .ok_or(Failure::Retryable)
        .and_then(|(runs, authority)| {
            // Wrap the source proof so each click has a distinct request identity.
            let current: Current = Arc::new(move || authority());
            Ok((runs.result_reader(current.clone())?, current))
        });
    let View::Code(view) = &mut ws.view else { return };
    if view
        .result_pages
        .get(&place, &result)
        .is_some_and(|(state, _)| !matches!(state, State::Failed(Failure::Retryable)))
    {
        return;
    }
    let (reader, current) = match reader {
        Ok(reader) => reader,
        Err(error) => {
            let current: Current = Arc::new(|| true);
            view.result_pages.start(place.clone(), result, current.clone());
            view.result_pages.finish(&place, &current, Err(error));
            view.list.remeasure_items(ix..ix + 1);
            cx.notify();
            return;
        }
    };
    view.result_pages.start(place.clone(), result.clone(), current.clone());
    view.list.remeasure_items(ix..ix + 1);
    cx.notify();
    let mut request = Request {
        thread_id: parent.to_string(),
        child_id: result.session_id.clone(),
        turn_end,
        offset: 0,
    };
    cx.spawn(async move |this, cx| {
        let outcome = loop {
            let valid = this
                .update(cx, |ws, _| {
                    row(ws, &request.thread_id, &place, &result).is_some()
                        && matches!(&ws.view, View::Code(view) if view.result_pages.get(&place, &result)
                        .is_some_and(|(_, token)| Arc::ptr_eq(token, &current)))
                })
                .unwrap_or(false);
            if !valid {
                break Err(Failure::Unavailable);
            }
            match reader
                .page(request.clone())
                .await
                .unwrap_or(Err(Failure::Retryable))
                .and_then(|page| answer.push(page))
            {
                Ok(Progress::More(next)) => request.offset = next,
                Ok(Progress::Complete(text)) => break Ok(text),
                Err(error) => break Err(error),
            }
        };
        if let Err(error) = this.update(cx, |ws, cx| {
            let ix = row(ws, &request.thread_id, &place, &result);
            if let View::Code(view) = &mut ws.view {
                let changed = if ix.is_some() && current() {
                    view.result_pages.finish(&place, &current, outcome)
                } else {
                    view.result_pages.discard(&place, &current)
                };
                if let Some(ix) = ix.filter(|_| changed) {
                    view.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }
            }
        }) {
            log::debug!("Result page view closed: {error}");
        }
    })
    .detach();
}
