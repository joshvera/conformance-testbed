//! A driver for `consensus::memref` against `specs/memref/memref.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/memref/memref.spock --model small --lang rust` (a
//! test checks it is current). The driver plays the processes, and holds the model's
//! environment to its limits: one `create`, no write while an increment is in flight, and at
//! most `MAX_INCRS` increments.

#[rustfmt::skip]
pub mod generated;

use consensus::memref::Cell;
use generated::{Applied, DriverError, Observation, Proc, State};

/// `small`'s `MAX_INCRS`.
const MAX_INCRS: u32 = 4;

#[derive(Clone)]
pub struct Memref {
    cell: Option<Cell<Proc>>,
}

const NO_CELL: &str = "no cell yet";

impl generated::Driver for Memref {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Memref { cell: None })
    }

    fn create(&mut self) -> Result<Applied, DriverError> {
        if self.cell.is_some() {
            return Ok(Applied::Refused("the cell exists already".into()));
        }
        self.cell = Some(Cell::new());
        Ok(Applied::Took)
    }

    fn write(&mut self, x: i64) -> Result<Applied, DriverError> {
        let Some(cell) = self.cell.as_mut() else {
            return Ok(Applied::Refused(NO_CELL.into()));
        };
        if cell.in_flight().next().is_some() {
            return Ok(Applied::Refused("an increment is in flight".into()));
        }
        cell.write(x);
        Ok(Applied::Took)
    }

    fn incr_start(&mut self, p: Proc) -> Result<Applied, DriverError> {
        let Some(cell) = self.cell.as_mut() else {
            return Ok(Applied::Refused(NO_CELL.into()));
        };
        if cell.started() >= MAX_INCRS {
            return Ok(Applied::Refused(format!(
                "{MAX_INCRS} increments started already"
            )));
        }
        Ok(match cell.incr_start(&p) {
            Some(_) => Applied::Took,
            None => Applied::Refused(format!("{p:?} has an increment in flight")),
        })
    }

    fn incr_end(&mut self, p: Proc) -> Result<Applied, DriverError> {
        let Some(cell) = self.cell.as_mut() else {
            return Ok(Applied::Refused(NO_CELL.into()));
        };
        Ok(match cell.incr_end(&p) {
            Some(_) => Applied::Took,
            None => Applied::Refused(format!("{p:?} has no increment in flight")),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let cell = self.cell.as_ref();
        Ok(Observation {
            made: Some(cell.is_some()),
            value: Some(cell.map_or(0, Cell::value)),
            busy: Some(
                cell.map(|c| c.in_flight().cloned().collect())
                    .unwrap_or_default(),
            ),
            incrs: Some(cell.map_or(0, |c| i64::from(c.started()))),
        })
    }
}
