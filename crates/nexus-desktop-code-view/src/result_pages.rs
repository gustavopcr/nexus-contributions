//! On-demand result bodies for one open transcript.

use std::{collections::HashMap, sync::Arc};

use gpui_kit::SharedString;
use nexus_workbench::linked::results::{MAX_RESULT_PAGE_BYTES, SessionResultPage};
use nexus_workbench::session_results::{ReadResult, pages::Failure};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Card(String),
    Frame { message: i64, index: usize },
}

pub type Current = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
pub struct Pages(HashMap<Place, Entry>);

struct Entry {
    result: ReadResult,
    current: Current,
    state: State,
}

pub enum State {
    Loading,
    Complete { text: SharedString, tests: Option<String> },
    Failed(Failure),
}

impl Pages {
    pub fn get(&self, place: &Place, result: &ReadResult) -> Option<(&State, &Current)> {
        let entry = self.0.get(place)?;
        (entry.result == *result && (entry.current)()).then_some((&entry.state, &entry.current))
    }

    pub fn start(&mut self, place: Place, result: ReadResult, current: Current) {
        self.0.insert(
            place,
            Entry {
                result,
                current,
                state: State::Loading,
            },
        );
    }

    pub fn finish(&mut self, place: &Place, current: &Current, result: Result<String, Failure>) -> bool {
        let Some(entry) = self
            .0
            .get_mut(place)
            .filter(|entry| Arc::ptr_eq(&entry.current, current))
        else {
            return false;
        };
        entry.state = match result {
            Ok(text) => State::Complete {
                tests: nexus_workbench::branch_changes::tests_line(&text),
                text: text.into(),
            },
            Err(failure) => State::Failed(failure),
        };
        true
    }

    pub fn discard(&mut self, place: &Place, current: &Current) -> bool {
        let matching = self
            .0
            .get(place)
            .is_some_and(|entry| Arc::ptr_eq(&entry.current, current));
        matching && self.0.remove(place).is_some()
    }
}

pub struct Answer {
    prefix: String,
    text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    More(usize),
    Complete(String),
}

impl Answer {
    pub fn new(prefix: String) -> Self {
        Self {
            prefix,
            text: String::new(),
        }
    }

    /// The complete answer, or the byte offset for the next request.
    pub fn push(&mut self, page: SessionResultPage) -> Result<Progress, Failure> {
        // Bound a broken host's continuing response before it can exhaust the window's memory.
        const MAX_BYTES: usize = 8 * 1024 * 1024;
        let end = self.text.len() + page.text.len();
        if page.text.is_empty()
            || page.text.len() > MAX_RESULT_PAGE_BYTES
            || end > MAX_BYTES
            || page
                .next_offset
                .is_some_and(|next| next != end || page.text.len() < MAX_RESULT_PAGE_BYTES - 3)
        {
            return Err(Failure::Unavailable);
        }
        self.text.push_str(&page.text);
        if !self.text.starts_with(&self.prefix) && !self.prefix.starts_with(&self.text) {
            return Err(Failure::Unavailable);
        }
        match page.next_offset {
            Some(next) => Ok(Progress::More(next)),
            None if self.text.len() > self.prefix.len() => Ok(Progress::Complete(std::mem::take(&mut self.text))),
            None => Err(Failure::Unavailable),
        }
    }
}
