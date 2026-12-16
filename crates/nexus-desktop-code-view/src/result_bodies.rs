//! On-demand result bodies for one open transcript.

use std::{collections::HashMap, sync::Arc};

use gpui_kit::SharedString;
use nexus_workbench::session_results::{
    ReadResult,
    snapshot::{Body, Digest, Failure},
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Card(String),
    Frame { message: i64, index: usize },
}

pub type Current = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
pub struct Bodies(HashMap<Place, Entry>);

struct Entry {
    result: ReadResult,
    child_updated_at: Option<i64>,
    current: Current,
    state: State,
}

pub enum State {
    Loading,
    Complete(Loaded),
    CheckingCopy(Loaded),
    Failed(Failure),
}

pub struct Loaded {
    pub text: SharedString,
    pub tests: Option<String>,
    pub digest: Digest,
}

impl From<Body> for Loaded {
    fn from(body: Body) -> Self {
        Self {
            tests: nexus_workbench::branch_changes::tests_line(&body.text),
            text: body.text.into(),
            digest: body.digest,
        }
    }
}

impl Bodies {
    pub fn get(&self, place: &Place, result: &ReadResult, child_updated_at: Option<i64>) -> Option<(&State, &Current)> {
        let entry = self.0.get(place)?;
        (entry.result == *result && entry.child_updated_at == child_updated_at && (entry.current)())
            .then_some((&entry.state, &entry.current))
    }

    pub fn start(&mut self, place: Place, result: ReadResult, child_updated_at: Option<i64>, current: Current) {
        self.0.insert(
            place,
            Entry {
                result,
                child_updated_at,
                current,
                state: State::Loading,
            },
        );
    }

    pub fn check_copy(&mut self, place: &Place, current: &Current) -> bool {
        let Some(entry) = self
            .entry(place, current)
            .filter(|entry| matches!(entry.state, State::Complete(_)))
        else {
            return false;
        };
        if let State::Complete(body) = std::mem::replace(&mut entry.state, State::Loading) {
            entry.state = State::CheckingCopy(body);
            true
        } else {
            unreachable!("only a complete result offers Copy")
        }
    }

    pub fn finish(&mut self, place: &Place, current: &Current, result: Result<Loaded, Failure>) -> bool {
        let Some(entry) = self.entry(place, current) else {
            return false;
        };
        entry.state = match result {
            Ok(body) => State::Complete(body),
            Err(failure) => State::Failed(failure),
        };
        true
    }

    pub fn finish_copy(
        &mut self,
        place: &Place,
        current: &Current,
        result: Result<(), Failure>,
    ) -> Option<SharedString> {
        let entry = self
            .entry(place, current)
            .filter(|entry| matches!(entry.state, State::CheckingCopy(_)))?;
        let State::CheckingCopy(body) = std::mem::replace(&mut entry.state, State::Loading) else {
            return None;
        };
        match result {
            Ok(()) => {
                let text = body.text.clone();
                entry.state = State::Complete(body);
                Some(text)
            }
            Err(failure) => {
                entry.state = State::Failed(failure);
                None
            }
        }
    }

    pub fn discard(&mut self, place: &Place, current: &Current) -> bool {
        let matching = self
            .0
            .get(place)
            .is_some_and(|entry| Arc::ptr_eq(&entry.current, current));
        matching && self.0.remove(place).is_some()
    }

    fn entry(&mut self, place: &Place, current: &Current) -> Option<&mut Entry> {
        self.0
            .get_mut(place)
            .filter(|entry| Arc::ptr_eq(&entry.current, current))
    }
}
