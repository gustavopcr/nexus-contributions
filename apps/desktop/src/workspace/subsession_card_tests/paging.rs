use super::*;
use crate::workspace::runs::{Runs, Source};
use futures::channel::oneshot;
use nexus_workbench::linked::results::cut_message;
use nexus_workbench::session_results::snapshot::{self, Answer, Body, Failure, Reply, Request};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

type PendingReply = (Request, oneshot::Sender<Result<Value, String>>);
type Pending = Arc<Mutex<VecDeque<PendingReply>>>;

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
    let awaiting = pending.lock().unwrap().pop_front().expect("one pending request");
    let request = deliver(awaiting, reply, cx);
    assert!(pending.lock().unwrap().is_empty());
    assert_eq!(request.thread_id, PARENT);
    assert_eq!(request.child_id, "t_tax");
    request
}

fn deliver((request, send): PendingReply, reply: Result<Reply, String>, cx: &mut VisualTestContext) -> Request {
    send.send(reply.map(|reply| serde_json::to_value(reply).unwrap()))
        .unwrap();
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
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
    format!("**{title}**\n\n[ref]: /{}\n\né and 🙂 at the end.\n", "x".repeat(9_500))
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
    let _ = answer(&pending, Ok(Err(Failure::Retryable)), cx);
    assert!(cx.debug_bounds("load-full-session-result").is_none());
    click(cx, copy);
    cx.run_until_parked();
    let _ = answer(&pending, Ok(Err(Failure::Halted)), cx);
    assert!(cx.debug_bounds("load-full-session-result").is_some());
    click(cx, copy);
    assert_clipboard(cx, &preview_of(&raw));
    click(cx, "load-full-session-result");
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(raw).unwrap()))), cx);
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
fn a_child_revert_clears_an_open_body_and_ignores_a_late_copy(cx: &mut TestAppContext) {
    use nexus_workbench::event::{StoredEvent, WbEvent};

    let raw = raw("Report later reverted");
    let (workspace, cx) = open(cx, vec![results(&[result_frame(&raw, 7, true)])]);
    let (_dir, pending) = install(&workspace, cx);
    let copy = "session-result-1-0-body-copy";
    click(cx, "session-result-1-0");
    click(cx, copy);
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(raw.clone()).unwrap()))), cx);
    assert!(cx.debug_bounds("load-full-session-result").is_none());
    click(cx, copy);
    let event = |seq, event| StoredEvent {
        thread_id: "t_tax".into(),
        at: seq,
        seq,
        event,
    };
    let push = |event, cx: &mut VisualTestContext| {
        workspace.update(cx, |ws, cx| {
            ws.code_state.run_fixtures[PARENT].result_event_for_test(&event);
            crate::workspace::session_result_body::discard_revoked(ws, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    push(event(8, WbEvent::Read { seq: 7 }), cx);
    assert!(cx.debug_bounds("load-full-session-result").is_none());
    push(event(9, WbEvent::Revert { turn: 6, files: 0 }), cx);
    assert!(cx.debug_bounds("load-full-session-result").is_some());
    let _ = answer(&pending, Ok(Ok(Answer::Confirmed)), cx);
    assert_clipboard(cx, &preview_of(&raw));
}

#[gpui_kit::test]
fn a_parent_cut_blocks_late_card_copy_before_the_transcript_refresh(cx: &mut TestAppContext) {
    use nexus_workbench::event::{StoredEvent, WbEvent};

    let text = raw("Delivered to parent");
    let mut events: Vec<_> = start("call-1", "t_tax").into();
    events.push(results(&[result_frame(&text, 7, true)]));
    let (workspace, cx) = open(cx, events);
    let (_dir, pending) = install(&workspace, cx);
    click(cx, "subsession-card-head-t_tax");
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(text.clone()).unwrap()))), cx);
    let copy = "subsession-result-t_tax-copy";
    let push = |keeps_delivery, cx: &mut VisualTestContext| {
        workspace.update(cx, |ws, _| {
            let View::Code(view) = &ws.view else {
                panic!("parent transcript")
            };
            let delivery = view
                .subsessions
                .result_delivery("t_tax")
                .expect("saved delivery sequence");
            ws.code_state.run_fixtures[PARENT].result_event_for_test(&StoredEvent {
                thread_id: PARENT.into(),
                seq: delivery + 2,
                at: 0,
                event: WbEvent::Rewind {
                    before: delivery + i64::from(keeps_delivery),
                    cursor: None,
                },
            });
        });
    };
    click(cx, copy);
    push(true, cx);
    let _ = answer(&pending, Ok(Ok(Answer::Confirmed)), cx);
    assert_clipboard(cx, &text);

    cx.write_to_clipboard(ClipboardItem::new_string("new clipboard contents".into()));
    click(cx, copy);
    push(false, cx);
    let _ = answer(&pending, Ok(Ok(Answer::Confirmed)), cx);
    assert_clipboard(cx, "new clipboard contents");
    assert!(cx.debug_bounds("load-full-session-result").is_some());
}

#[gpui_kit::test]
fn reopening_a_batch_reloads_each_known_child_only_when_opened(cx: &mut TestAppContext) {
    let raw = raw("A result in a batch");
    let (workspace, cx) = open(cx, vec![results(&[result_frame(&raw, 7, true)])]);
    let (_dir, pending) = install(&workspace, cx);
    let row = "session-result-1-0";
    click(cx, row);
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(raw.clone()).unwrap()))), cx);
    click(cx, "session-message-1");
    click(cx, "session-message-1");
    cx.run_until_parked();
    assert!(pending.lock().unwrap().is_empty());
    click(cx, row);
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

#[gpui_kit::test]
fn the_latest_copy_wins_when_earlier_confirmations_arrive_later(cx: &mut TestAppContext) {
    let first = raw("First result");
    let latest = raw("Newer copy");
    let preview = raw("Preview copy");
    let (workspace, cx) = open(
        cx,
        vec![results(&[
            result_frame(&first, 7, true),
            result_frame(&latest, 8, true),
            result_frame(&preview, 9, false),
        ])],
    );
    let (_dir, pending) = install(&workspace, cx);
    click(cx, "session-result-1-0");
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(first).unwrap()))), cx);
    click(cx, "session-result-1-1");
    let _ = answer(&pending, Ok(Ok(Answer::Body(Body::new(latest.clone()).unwrap()))), cx);
    click(cx, "session-result-1-2");

    let first_copy = "session-result-1-0-body-copy";
    click(cx, first_copy);
    click(cx, "session-result-1-1-body-copy");
    let (earlier, later) = {
        let mut queue = pending.lock().unwrap();
        (queue.pop_front().unwrap(), queue.pop_front().unwrap())
    };
    assert_eq!(i64::from(deliver(later, Ok(Ok(Answer::Confirmed)), cx).turn_end_seq), 8);
    assert_clipboard(cx, &latest);
    assert_eq!(
        i64::from(deliver(earlier, Ok(Ok(Answer::Confirmed)), cx).turn_end_seq),
        7
    );
    assert_clipboard(cx, &latest);

    click(cx, first_copy);
    click(cx, "session-result-1-2-body-copy");
    let _ = answer(&pending, Ok(Ok(Answer::Confirmed)), cx);
    assert_clipboard(cx, &preview_of(&preview));
}
