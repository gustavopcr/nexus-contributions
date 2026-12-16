//! The person's result-page request over the authenticated Workbench transport.

use serde::{Deserialize, Serialize};

use crate::Workbench;
use crate::linked::OrchCode;
use crate::linked::results::{ResultTurnEnd, SessionResultPage};

pub const CALL: &str = "wb_session_result_page";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub thread_id: String,
    pub child_id: String,
    pub turn_end: ResultTurnEnd,
    pub offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Unavailable,
    Denied,
    Retryable,
}

pub type Reply = Result<SessionResultPage, Failure>;

impl Request {
    pub(crate) fn read(self, workbench: &Workbench) -> Reply {
        workbench
            .read_session_result(&self.thread_id, &self.child_id, self.turn_end.into(), self.offset)
            .map_err(|error| match error.code {
                OrchCode::BadInput => Failure::Unavailable,
                OrchCode::Failed => Failure::Retryable,
                _ => Failure::Denied,
            })
    }
}

pub fn transport_failure(error: &str) -> Failure {
    if error == format!("Unknown command {CALL}.") {
        Failure::Unavailable
    } else {
        Failure::Retryable
    }
}
