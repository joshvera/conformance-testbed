//! A driver for `consensus::memref` against `specs/memref/memref.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/memref/memref.spock --model small --lang rust` (a
//! test checks it is current). The driver plays the processes, and holds the model's
//! environment to its limits: one `create`, no write while an increment is in flight, and at
//! most `MAX_INCRS` increments.

#[rustfmt::skip]
pub mod generated;

use consensus::memref::Cell;
use generated::{Observation, Proc, State};

/// `small`'s `MAX_INCRS`.
const MAX_INCRS: u32 = 4;

#[derive(Clone)]
pub struct Memref {
    cell: Option<Cell<Proc>>,
}

impl Memref {
    fn cell(&mut self) -> Result<&mut Cell<Proc>, String> {
        self.cell.as_mut().ok_or_else(|| "no cell yet".to_string())
    }
}

impl generated::Driver for Memref {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Memref { cell: None })
    }

    fn create(&mut self) -> Result<(), String> {
        if self.cell.is_some() {
            return Err("the cell exists already".to_string());
        }
        self.cell = Some(Cell::new());
        Ok(())
    }

    fn write(&mut self, x: i64) -> Result<(), String> {
        let cell = self.cell()?;
        if cell.in_flight().next().is_some() {
            return Err("an increment is in flight".to_string());
        }
        cell.write(x);
        Ok(())
    }

    fn incr_start(&mut self, p: Proc) -> Result<(), String> {
        let cell = self.cell()?;
        if cell.started() >= MAX_INCRS {
            return Err(format!("{MAX_INCRS} increments started already"));
        }
        cell.incr_start(&p)
            .map(|_| ())
            .ok_or_else(|| format!("{p:?} has an increment in flight"))
    }

    fn incr_end(&mut self, p: Proc) -> Result<(), String> {
        self.cell()?
            .incr_end(&p)
            .ok_or_else(|| format!("{p:?} has no increment in flight"))
    }

    fn observe(&self) -> Observation {
        let cell = self.cell.as_ref();
        Observation {
            made: Some(cell.is_some()),
            value: Some(cell.map_or(0, Cell::value)),
            busy: Some(
                cell.map(|c| c.in_flight().cloned().collect())
                    .unwrap_or_default(),
            ),
            incrs: Some(cell.map_or(0, |c| i64::from(c.started()))),
        }
    }
}
