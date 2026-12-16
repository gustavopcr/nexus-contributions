use super::*;
use crate::workspace::runs::{Runs, Source};
use futures::channel::oneshot;
use nexus_workbench::linked::results::cut_message;
use nexus_workbench::session_results::snapshot::{self, Answer, Body, Failure, Reply, Request};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

type Pending = Arc<Mutex<VecDeque<(Request, oneshot::Sender<Result<Value, String>>)>>>;

fn install(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (tempfile::TempDir, Pending) {
    let dir = tempfile::tempdir().unwrap();
    let _store = nexus_workbench::store::Store::open(&dir.path().join("workbench.sqlite3")).unwrap();
    let pending: Pending = Default::default();
    let source = Source::Local {
        data: dir.path().into(),
        scope: "gw|org".into(),
    };
    let runs = Runs::deferred_source(
        source,
        Arc::new({
            let pending = pending.clone();
            move |name, args| {
                assert_eq!(name, snapshot::CALL);
                let (send, receive) = oneshot::channel();
                pending
                    .lock()
                    .unwrap()
                    .push_back((serde_json::from_value::<Request>(args).unwrap(), send));
                receive
            }
        }),
    );
    workspace.update(cx, |ws, _| {
        ws.code = crate::code::CodeStore::open_in(dir.path(), "gw|org").unwrap();
        ws.code_state.run_fixtures.insert(PARENT.into(), runs);
    });
    (dir, pending)
}

fn answer(pending: &Pending, reply: Result<Reply, String>, cx: &mut VisualTestContext) -> Request {
    let (request, send) = pending.lock().unwrap().pop_front().expect("one pending request");
    send.send(reply.map(|reply| serde_json::to_value(reply).unwrap()))
        .unwrap();
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(pending.lock().unwrap().is_empty());
    assert_eq!(request.thread_id, PARENT);
    assert_eq!(request.child_id, "t_tax");
    request
}

fn preview_of(raw: &str) -> String {
    cut_message(raw).split_once("\n[Cut here:").unwrap().0.to_string()
}

fn result_frame(raw: &str, seq: u32, known: bool) -> String {
    let attr = if known { " availability=\"pageable\"" } else { "" };
    frame("t_tax", "completed", &cut_message(raw)).replacen("seq=\"7\"", &format!("seq=\"{seq}\"{attr}"), 1)
}

fn raw(title: &str) -> String {
    format!(
        "**{title}**\n\n{}\n\né and 🙂 at the end.\n",
        "[ref]: /synthetic\n".repeat(600)
    )
}

#[gpui_kit::test]
fn opening_a_pageable_row_reads_once_and_copy_rechecks_access(cx: &mut TestAppContext) {
    let raw = raw("Report");
    let (workspace, cx) = open(cx, vec![results(&[result_frame(&raw, 7, true)])]);
    let (_dir, pending) = install(&workspace, cx);
    assert!(pending.lock().unwrap().is_empty());

    let row = "session-result-1-0";
    let copy = "session-result-1-0-body-copy";
    click(cx, row);
    cx.run_until_parked();
    click(cx, row);
    click(cx, row);
    cx.run_until_parked();
    assert_eq!(pending.lock().unwrap().len(), 1);
    click(cx, copy);
    assert_clipboard(cx, &preview_of(&raw));
    let old_host = Err(format!("Unknown command {}.", snapshot::CALL));
    assert_eq!(i64::from(answer(&pending, old_host, cx).turn_end_seq), 7);
    click(cx, row);
    click(cx, row);
    cx.run_until_parked();
    assert!(pending.lock().unwrap().is_empty());

    click(cx, "load-full-session-result");
    let body = Body::new(raw.clone()).unwrap();
    let digest = body.digest;
    assert!(answer(&pending, Ok(Ok(Answer::Body(body))), cx).expected.is_none());
    click(cx, copy);
    cx.run_until_parked();
    assert_clipboard(cx, &preview_of(&raw));
    assert_eq!(answer(&pending, Ok(Ok(Answer::Confirmed)), cx).expected, Some(digest));
    assert_clipboard(cx, &raw);

    click(cx, copy);
    cx.run_until_parked();
    let _ = answer(&pending, Ok(Err(Failure::Unavailable)), cx);
    click(cx, copy);
    assert_clipboard(cx, &preview_of(&raw));
}

#[gpui_kit::test]
fn an_open_legacy_row_waits_for_an_explicit_load(cx: &mut TestAppContext) {
    let raw = raw("Saved report");
    let (workspace, cx) = open(cx, vec![results(&[result_frame(&raw, 7, false)])]);
    let (_dir, pending) = install(&workspace, cx);
    click(cx, "session-result-1-0");
    cx.run_until_parked();
    assert!(pending.lock().unwrap().is_empty());
    click(cx, "load-full-session-result");
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(raw).unwrap()))), cx);
}

#[gpui_kit::test]
fn a_late_snapshot_cannot_replace_an_open_cards_newer_result(cx: &mut TestAppContext) {
    let first = raw("First report");
    let second = raw("New report");
    let mut events: Vec<_> = start("call-1", "t_tax").into();
    events.push(results(&[result_frame(&first, 7, true)]));
    let (workspace, cx) = open(cx, events.clone());
    let (_dir, pending) = install(&workspace, cx);
    click(cx, "subsession-card-head-t_tax");
    cx.run_until_parked();
    assert_eq!(pending.lock().unwrap().len(), 1);

    events.push(results(&[result_frame(&second, 8, true)]));
    show(&workspace, cx, events);
    assert_eq!(pending.lock().unwrap().len(), 1);
    let request = answer(&pending, Ok(Ok(Answer::Body(Body::new(first).unwrap()))), cx);
    assert_eq!(i64::from(request.turn_end_seq), 7);
    click(cx, "subsession-result-t_tax-copy");
    assert_clipboard(cx, &preview_of(&second));

    click(cx, "load-full-session-result");
    let request = answer(&pending, Ok(Ok(Answer::Body(Body::new(second).unwrap()))), cx);
    assert_eq!(i64::from(request.turn_end_seq), 8);
}
