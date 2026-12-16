use super::*;
use crate::workspace::runs::{Runs, Source};
use futures::channel::oneshot;
use nexus_workbench::linked::results::{MAX_RESULT_PAGE_BYTES, SessionResultPage, cut_message};
use nexus_workbench::session_results::pages::{self, Reply, Request};
use std::sync::Mutex;

#[gpui_kit::test]
fn a_received_result_loads_on_request_and_copies_the_complete_answer(cx: &mut TestAppContext) {
    let raw = format!(
        "**Report**\n\n{}\n\né and 🙂 at the end.\n",
        "[ref]: /synthetic\n".repeat(600)
    );
    let preview = cut_message(&raw);
    let (workspace, cx) = open(cx, vec![results(&[frame("t_tax", "completed", &preview)])]);
    let dir = tempfile::tempdir().unwrap();
    let _store = nexus_workbench::store::Store::open(&dir.path().join("workbench.sqlite3")).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let source = Source::Local {
        data: dir.path().into(),
        scope: "gw|org".into(),
    };
    let runs = Runs::deferred_source(
        source,
        Arc::new({
            let raw = raw.clone();
            let calls = calls.clone();
            move |name, args| {
                assert_eq!(name, pages::CALL);
                let request = serde_json::from_value::<Request>(args).unwrap();
                assert_eq!(request.thread_id, PARENT);
                assert_eq!(request.child_id, "t_tax");
                assert_eq!(i64::from(request.turn_end), 7);
                let end = raw.floor_char_boundary((request.offset + MAX_RESULT_PAGE_BYTES).min(raw.len()));
                let mut offsets = calls.lock().unwrap();
                offsets.push(request.offset);
                let reply = if offsets.len() == 1 {
                    Err("The connection was lost.".into())
                } else {
                    let page: Reply = Ok(SessionResultPage {
                        text: raw[request.offset..end].into(),
                        next_offset: (end < raw.len()).then_some(end),
                    });
                    Ok(serde_json::to_value(page).unwrap())
                };
                let (send, receive) = oneshot::channel();
                send.send(reply).unwrap();
                receive
            }
        }),
    );
    workspace.update(cx, |ws, _| {
        ws.code = crate::code::CodeStore::open_in(dir.path(), "gw|org").unwrap();
        ws.code_state.run_fixtures.insert(PARENT.into(), runs);
    });

    click(cx, "session-result-1-0");
    assert!(calls.lock().unwrap().is_empty());
    let copy = "session-result-1-0-body-copy";
    click(cx, copy);
    assert_clipboard(cx, &preview);
    click(cx, "load-full-session-result");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(*calls.lock().unwrap(), [0]);
    click(cx, copy);
    assert_clipboard(cx, &preview);
    click(cx, "load-full-session-result");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        *calls.lock().unwrap(),
        [0, 0, MAX_RESULT_PAGE_BYTES, 2 * MAX_RESULT_PAGE_BYTES]
    );
    click(cx, copy);
    assert_clipboard(cx, &raw);
}
