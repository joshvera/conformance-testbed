//! A driver for `consensus::ckpt` against `specs/ckpt/ckpt.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/ckpt/ckpt.spock --model small --lang rust` (a test
//! checks it is current). Every refusal is the implementation's own.

#[rustfmt::skip]
pub mod generated;

use consensus::ckpt::Checkpoints;
use generated::{Applied, DriverError, Observation, State};

/// `small`'s `LOG`.
pub const LOG: u32 = 3;
/// `small`'s `WINDOW`.
pub const WINDOW: u32 = 2;

#[derive(Clone)]
pub struct Ckpt {
    checkpoints: Checkpoints,
    replicas: usize,
}

impl generated::Driver for Ckpt {
    /// As many replicas as the initial state has reports, each with its report.
    fn init(state: &State) -> Result<Self, DriverError> {
        let reports = state
            .reports
            .0
            .values()
            .map(|&h| u32::try_from(h).map_err(|_| DriverError::Broken(format!("report = {h}"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Ckpt {
            checkpoints: Checkpoints::new(&reports, LOG, WINDOW),
            replicas: reports.len(),
        })
    }

    fn report(&mut self, r: i64, h: i64) -> Result<Applied, DriverError> {
        let r = usize::try_from(r).map_err(|_| DriverError::Broken(format!("r = {r}")))?;
        let h = u32::try_from(h).map_err(|_| DriverError::Broken(format!("h = {h}")))?;
        self.checkpoints.report(r, h);
        Ok(Applied::Took)
    }

    fn execute(&mut self) -> Result<Applied, DriverError> {
        self.checkpoints.execute();
        Ok(Applied::Took)
    }

    fn compact(&mut self) -> Result<Applied, DriverError> {
        self.checkpoints.compact();
        Ok(Applied::Took)
    }

    fn suspect(&mut self) -> Result<Applied, DriverError> {
        self.checkpoints.suspect();
        Ok(Applied::Took)
    }

    fn install(&mut self) -> Result<Applied, DriverError> {
        self.checkpoints.install();
        Ok(Applied::Took)
    }

    fn stabilize(&mut self) -> Result<Applied, DriverError> {
        Ok(match self.checkpoints.stabilize() {
            Ok(()) => Applied::Took,
            Err(why) => Applied::Refused(format!("{why:?}")),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            reports: Some(
                (0..self.replicas)
                    .map(|r| (r as i64, i64::from(self.checkpoints.report_of(r))))
                    .collect(),
            ),
            log: Some(i64::from(self.checkpoints.log_len())),
            view_change: Some(self.checkpoints.in_view_change()),
        })
    }
}
