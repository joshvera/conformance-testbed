//! Sans-IO consensus protocols: each takes messages in and returns messages out, with no
//! sockets, clocks or threads, so a test driver can deliver exactly the messages a model's
//! behavior names.

pub mod abp;
pub mod admit;
pub mod circbuf;
pub mod ckpt;
pub mod defrag;
pub mod hints;
pub mod hints_control;
pub mod hints_v3;
pub mod inbox;
pub mod kvs;
pub mod locks;
pub mod lossy;
pub mod lsm;
pub mod memref;
pub mod multipaxos;
pub mod paxos;
pub mod placement;
pub mod ring;
pub mod sweep;
pub mod two_phase;
pub mod unrelated;
