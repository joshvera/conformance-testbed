//! Sans-IO consensus protocols: each takes messages in and returns messages out, with no
//! sockets, clocks or threads, so a test driver can deliver exactly the messages a model's
//! behavior names.

pub mod abp;
pub mod circbuf;
pub mod inbox;
pub mod jobs;
pub mod luck;
pub mod relay;
pub mod relay_m;
pub mod jobs_v2;
pub mod jobs_m;
pub mod kvs;
pub mod lossy;
pub mod memref;
pub mod mutant;
pub mod multipaxos;
pub mod paxos;
pub mod ring;
pub mod two_phase;
pub mod unrelated;
