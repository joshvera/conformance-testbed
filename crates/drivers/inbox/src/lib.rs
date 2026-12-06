//! A driver for `consensus::inbox` against `specs/inbox/inbox.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/inbox/inbox.spock --model small --lang rust` (a test
//! checks it is current). The driver plays the producers and the poll outcomes, and holds the
//! model's limits on them: how many rows the inbox takes and how many polls may fail.

#[rustfmt::skip]
pub mod generated;

use consensus::inbox;
use generated::{Map, Observation, State, Task};

/// `small`'s `BATCH` and `MAX_FAILURES`; its rows are the keys of `applied`.
const BATCH: usize = 3;
const MAX_FAILURES: u32 = 8;

#[derive(Clone)]
pub struct Inbox {
    inbox: inbox::Inbox<Task>,
    rows: usize,
}

impl generated::Driver for Inbox {
    type Error = String;

    fn init(state: &State) -> Result<Self, String> {
        Ok(Inbox {
            inbox: inbox::Inbox::new(BATCH),
            rows: state.applied.0.len(),
        })
    }

    fn admit(&mut self, t: Task) -> Result<(), String> {
        if self.inbox.rows().len() >= self.rows {
            return Err(format!("the inbox holds {} rows already", self.rows));
        }
        self.inbox.admit(t);
        Ok(())
    }

    fn poll_ok(&mut self) -> Result<(), String> {
        self.inbox
            .poll()
            .ok_or_else(|| "nothing to serve".to_string())
    }

    fn poll_fails(&mut self, k: i64) -> Result<(), String> {
        if self.inbox.failures() >= MAX_FAILURES {
            return Err(format!("{MAX_FAILURES} polls failed already"));
        }
        let k = usize::try_from(k).map_err(|_| format!("k = {k}"))?;
        self.inbox
            .poll_failing_after(k)
            .ok_or_else(|| format!("a poll serves fewer than {k} rows"))
    }

    fn observe(&self) -> Observation {
        Observation {
            inbox: Some(self.inbox.rows().to_vec()),
            cursor: Some(self.inbox.cursor() as i64),
            failures: Some(i64::from(self.inbox.failures())),
            applied: Some(
                (0..self.rows)
                    .map(|r| (r as i64, i64::from(self.inbox.tasks.applied(r))))
                    .collect::<Map<i64, i64>>(),
            ),
        }
    }
}
