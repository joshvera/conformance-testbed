//! A driver for `consensus::inbox` against `specs/inbox/inbox.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/inbox/inbox.spock --model small --lang rust` (a test
//! checks it is current). The driver plays the producers and the poll outcomes, and holds the
//! model's limits on them: how many rows the inbox takes and how many polls may fail.

#[rustfmt::skip]
pub mod generated;

use consensus::inbox;
use generated::{Applied, DriverError, Map, Observation, State, Task};

/// `small`'s `BATCH` and `MAX_FAILURES`; its rows are the keys of `applied`.
const BATCH: usize = 3;
const MAX_FAILURES: u32 = 8;

#[derive(Clone)]
pub struct Inbox {
    inbox: inbox::Inbox<Task>,
    rows: usize,
}

impl generated::Driver for Inbox {
    fn init(state: &State) -> Result<Self, DriverError> {
        Ok(Inbox {
            inbox: inbox::Inbox::new(BATCH),
            rows: state.applied.0.len(),
        })
    }

    fn admit(&mut self, t: Task) -> Result<Applied, DriverError> {
        if self.inbox.rows().len() >= self.rows {
            return Ok(Applied::Refused(format!(
                "the inbox holds {} rows already",
                self.rows
            )));
        }
        self.inbox.admit(t);
        Ok(Applied::Took)
    }

    fn poll_ok(&mut self) -> Result<Applied, DriverError> {
        Ok(match self.inbox.poll() {
            Some(()) => Applied::Took,
            None => Applied::Refused("nothing to serve".into()),
        })
    }

    fn poll_fails(&mut self, k: i64) -> Result<Applied, DriverError> {
        if self.inbox.failures() >= MAX_FAILURES {
            return Ok(Applied::Refused(format!(
                "{MAX_FAILURES} polls failed already"
            )));
        }
        let k = usize::try_from(k).map_err(|_| DriverError::Broken(format!("k = {k}")))?;
        Ok(match self.inbox.poll_failing_after(k) {
            Some(()) => Applied::Took,
            None => Applied::Refused(format!("a poll serves fewer than {k} rows")),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            inbox: Some(self.inbox.rows().to_vec()),
            cursor: Some(self.inbox.cursor() as i64),
            failures: Some(i64::from(self.inbox.failures())),
            applied: Some(
                (0..self.rows)
                    .map(|r| (r as i64, i64::from(self.inbox.tasks.applied(r))))
                    .collect::<Map<i64, i64>>(),
            ),
        })
    }
}
