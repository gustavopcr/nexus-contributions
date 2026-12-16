use super::*;
use nexus_workbench::linked::results::RESULTS_HEADER;
use nexus_workbench::session_results::session_results;
use std::sync::atomic::{AtomicBool, Ordering};

fn frame(seq: i64) -> ReadResult {
    let text = format!(
        "{RESULTS_HEADER}\n<nexus-session-result session=\"child\" title=\"Child\" agent=\"codex\" status=\"completed\" seq=\"{seq}\">answer</nexus-session-result>"
    );
    session_results(&text).unwrap().remove(0)
}

#[test]
fn an_old_read_cannot_replace_a_new_request_or_survive_its_child_changing() {
    let place = Place::Card("child".into());
    let first = frame(9);
    let second = frame(11);
    let old: Current = Arc::new(|| true);
    let valid = Arc::new(AtomicBool::new(true));
    let current: Current = Arc::new({
        let valid = valid.clone();
        move || valid.load(Ordering::SeqCst)
    });
    let mut bodies = Bodies::default();
    bodies.start(place.clone(), first, Some(8), old.clone());
    assert!(bodies.get(&place, &second, Some(8)).is_none());
    bodies.start(place.clone(), second.clone(), Some(12), current.clone());
    assert!(!bodies.finish(&place, &old, Body::new("stale".into()).map(Loaded::from)));
    assert!(matches!(
        bodies.get(&place, &second, Some(12)),
        Some((State::Loading, _))
    ));
    assert!(bodies.finish(&place, &current, Body::new("complete".into()).map(Loaded::from)));
    assert!(bodies.get(&place, &second, Some(13)).is_none());
    valid.store(false, Ordering::SeqCst);
    assert!(bodies.get(&place, &second, Some(12)).is_none());
}

#[test]
fn a_copy_refusal_invalidates_the_complete_body() {
    let place = Place::Card("child".into());
    let result = frame(9);
    let current: Current = Arc::new(|| true);
    let mut bodies = Bodies::default();
    bodies.start(place.clone(), result.clone(), Some(8), current.clone());
    assert!(bodies.finish(&place, &current, Body::new("complete".into()).map(Loaded::from)));
    assert!(bodies.check_copy(&place, &current));
    assert!(!bodies.check_copy(&place, &current));
    assert_eq!(bodies.finish_copy(&place, &current, Err(Failure::Unavailable)), None);
    assert!(matches!(
        bodies.get(&place, &result, Some(8)),
        Some((State::Failed(Failure::Unavailable), _))
    ));
}
