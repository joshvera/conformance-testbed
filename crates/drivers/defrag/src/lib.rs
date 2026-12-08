//! A driver for `consensus::defrag` against `specs/defrag/defrag.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/defrag/defrag.spock --model small --lang rust` (a
//! test checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::defrag::ExtentMap;
use generated::{Applied, DriverError, Observation, State};

/// `small`'s `DIRTY`.
pub const DIRTY: u32 = 3;
/// `small`'s `RUNS`.
pub const RUNS: u32 = 3;

#[derive(Clone)]
pub struct Defrag {
    map: ExtentMap,
    slots: usize,
}

fn slot(i: i64) -> Result<usize, DriverError> {
    usize::try_from(i).map_err(|_| DriverError::Broken(format!("slot = {i}")))
}

impl generated::Driver for Defrag {
    /// As many slots as the initial state has, holding its blocks.
    fn init(state: &State) -> Result<Self, DriverError> {
        let blocks = state
            .slots
            .0
            .values()
            .map(|&b| u32::try_from(b).map_err(|_| DriverError::Broken(format!("block = {b}"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Defrag {
            map: ExtentMap::new(&blocks, DIRTY, RUNS),
            slots: blocks.len(),
        })
    }

    fn relocate(&mut self, i: i64, j: i64) -> Result<Applied, DriverError> {
        self.map.relocate(slot(i)?, slot(j)?);
        Ok(Applied::Took)
    }

    fn checkpoint(&mut self) -> Result<Applied, DriverError> {
        self.map.checkpoint();
        Ok(Applied::Took)
    }

    fn freeze(&mut self) -> Result<Applied, DriverError> {
        self.map.freeze();
        Ok(Applied::Took)
    }

    fn thaw(&mut self) -> Result<Applied, DriverError> {
        self.map.thaw();
        Ok(Applied::Took)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            slots: Some(
                (0..self.slots)
                    .map(|i| (i as i64, i64::from(self.map.block_at(i))))
                    .collect(),
            ),
            dirty: Some(i64::from(self.map.dirty())),
            run: Some(i64::from(self.map.run())),
            frozen: Some(self.map.is_frozen()),
        })
    }
}
