//! A driver for `consensus::placement` against `specs/placement/placement.spock`'s `small`,
//! written from the spec and `specs/placement/API.md` before the implementation existed.
//!
//! `generated.rs` is `spock types specs/placement/placement.spock --model small --lang rust`
//! (a test checks it is current). Every refusal is the implementation's own.

#[rustfmt::skip]
pub mod generated;

use consensus::placement::Placement as Layout;
use generated::{Applied, DriverError, Observation, State};

/// `small`'s `GENS`.
pub const GENS: u32 = 2;

#[derive(Clone)]
pub struct Placement {
    layout: Layout,
    shards: usize,
}

fn shard(i: i64) -> Result<usize, DriverError> {
    usize::try_from(i).map_err(|_| DriverError::Broken(format!("shard = {i}")))
}

fn took() -> Result<Applied, DriverError> {
    Ok(Applied::Took)
}

impl generated::Driver for Placement {
    /// As many shards as the initial state places, each on its node.
    fn init(state: &State) -> Result<Self, DriverError> {
        let nodes = state
            .place
            .0
            .values()
            .map(|&n| u32::try_from(n).map_err(|_| DriverError::Broken(format!("node = {n}"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Placement {
            layout: Layout::new(&nodes, GENS),
            shards: nodes.len(),
        })
    }

    fn migrate(&mut self, i: i64, j: i64) -> Result<Applied, DriverError> {
        self.layout.migrate(shard(i)?, shard(j)?);
        took()
    }

    fn begin_move(&mut self) -> Result<Applied, DriverError> {
        self.layout.begin_move();
        took()
    }

    fn end_move(&mut self) -> Result<Applied, DriverError> {
        self.layout.end_move();
        took()
    }

    fn drain(&mut self) -> Result<Applied, DriverError> {
        self.layout.drain();
        took()
    }

    fn undrain(&mut self) -> Result<Applied, DriverError> {
        self.layout.undrain();
        took()
    }

    fn refill(&mut self) -> Result<Applied, DriverError> {
        self.layout.refill();
        took()
    }

    fn charge(&mut self) -> Result<Applied, DriverError> {
        self.layout.charge();
        took()
    }

    fn rebalance(&mut self) -> Result<Applied, DriverError> {
        Ok(match self.layout.rebalance() {
            Ok(()) => Applied::Took,
            Err(why) => Applied::Refused(format!("{why:?}")),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            place: Some(
                (0..self.shards)
                    .map(|s| (s as i64, i64::from(self.layout.node_of(s))))
                    .collect(),
            ),
            inflight: Some(i64::from(self.layout.moves_in_flight())),
            draining: Some(self.layout.is_draining()),
            credits: Some(i64::from(self.layout.credits())),
            r#gen: Some(i64::from(self.layout.generation())),
        })
    }
}
