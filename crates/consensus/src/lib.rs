//! Sans-IO consensus protocols: each takes messages in and returns messages out, with no
//! sockets, clocks or threads, so a test driver can deliver exactly the messages a model's
//! behavior names.

pub mod abp;
pub mod circbuf;
pub mod inbox;
pub mod jobs;
pub mod jobs_v2;
pub mod kvs;
pub mod lossy;
pub mod memref;
pub mod multipaxos;
pub mod paxos;
pub mod ring;
pub mod two_phase;
pub mod unrelated;
