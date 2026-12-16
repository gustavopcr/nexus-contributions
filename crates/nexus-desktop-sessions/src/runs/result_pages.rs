use futures::channel::oneshot;
use nexus_remote::machine::Status;
use nexus_workbench::session_results::pages::{self, Failure, Reply, Request};
use serde_json::Value;

use super::{CALL_LIMIT, Runs, Settled, settle};
use crate::services::browser_calls::Guard;

/// A result read stays on the same runner or named machine across all pages.
pub struct ResultReader {
    runs: Runs,
    current: Guard,
}

impl Runs {
    pub fn result_reader(&self, current: Guard) -> Result<ResultReader, Failure> {
        if let Self::There(relay) = self
            && relay
                .machines
                .remote(&relay.machine)
                .is_ok_and(|remote| matches!(remote.status(), Status::NeedsUpdate { .. }))
        {
            return Err(Failure::Unavailable);
        }
        Ok(ResultReader {
            runs: self.clone(),
            current,
        })
    }
}

impl ResultReader {
    pub fn page(&self, request: Request) -> oneshot::Receiver<Reply> {
        let args = serde_json::to_value(request).expect("Result page request serializes");
        let read = self.read(args);
        settle(read, Some(CALL_LIMIT), |answer| match answer {
            Settled::Answered(Ok(value)) => serde_json::from_value::<Reply>(value).unwrap_or(Err(Failure::Unavailable)),
            Settled::Answered(Err(error)) => Err(pages::transport_failure(&error)),
            Settled::Lost | Settled::TimedOut => Err(Failure::Retryable),
        })
    }

    fn read(&self, args: Value) -> oneshot::Receiver<Result<Value, String>> {
        let current = self.current.clone();
        match &self.runs {
            Runs::Here(runner) => runner.git(move |api| async move { api.result_page(args, &*current).await }),
            Runs::There(relay) if current() => relay.request(pages::CALL, args),
            Runs::There(_) => {
                let (send, receive) = oneshot::channel();
                let _ = send.send(Err("The result's original source is unavailable.".into()));
                receive
            }
        }
    }
}
