use super::*;
use nexus_workbench::linked::results::RESULTS_HEADER;
use nexus_workbench::session_results::session_results;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn pages_keep_raw_markdown_and_utf8_boundaries() {
    let first = "a".repeat(MAX_RESULT_PAGE_BYTES - 1);
    let rest = "é\n```rust\nfn main() {}\n```\n";
    let mut answer = Answer::new(format!("{first}é"));
    let next = answer.push(SessionResultPage {
        text: first.clone(),
        next_offset: Some(first.len()),
    });
    assert_eq!(next, Ok(Progress::More(first.len())));
    let full = answer.push(SessionResultPage {
        text: rest.into(),
        next_offset: None,
    });
    assert_eq!(full, Ok(Progress::Complete(format!("{first}{rest}"))));
}

#[test]
fn malformed_pages_cannot_complete_a_result() {
    let mut answer = Answer::new("prefix".into());
    assert_eq!(
        answer.push(SessionResultPage {
            text: "prefix".into(),
            next_offset: None
        }),
        Err(Failure::Unavailable),
    );
    let mut answer = Answer::new("wrong".into());
    assert_eq!(
        answer.push(SessionResultPage {
            text: "different answer".into(),
            next_offset: None
        }),
        Err(Failure::Unavailable),
    );
    let mut answer = Answer::new("a".into());
    assert_eq!(
        answer.push(SessionResultPage {
            text: "a".repeat(MAX_RESULT_PAGE_BYTES),
            next_offset: Some(0)
        }),
        Err(Failure::Unavailable),
    );
}

fn frame(seq: i64) -> ReadResult {
    let text = format!(
        "{RESULTS_HEADER}\n<nexus-session-result session=\"child\" title=\"Child\" agent=\"codex\" status=\"completed\" seq=\"{seq}\">answer</nexus-session-result>"
    );
    session_results(&text).unwrap().remove(0)
}

#[test]
fn an_old_completion_cannot_replace_a_new_request_at_the_same_card() {
    let place = Place::Card("child".into());
    let first = frame(9);
    let second = frame(11);
    let old: Current = Arc::new(|| true);
    let valid = Arc::new(AtomicBool::new(true));
    let current: Current = Arc::new({
        let valid = valid.clone();
        move || valid.load(Ordering::SeqCst)
    });
    let mut pages = Pages::default();
    pages.start(place.clone(), first.clone(), old.clone());
    assert!(pages.get(&place, &second).is_none());
    pages.start(place.clone(), second.clone(), current.clone());
    assert!(!pages.finish(&place, &old, Ok("stale".into())));
    assert!(matches!(pages.get(&place, &second), Some((State::Loading, _))));
    assert!(pages.finish(&place, &current, Ok("complete".into())));
    valid.store(false, Ordering::SeqCst);
    assert!(pages.get(&place, &second).is_none());
}
