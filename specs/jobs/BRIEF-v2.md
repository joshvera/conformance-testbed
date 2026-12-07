# Brief: bugs for the job queue worker

You are adding realistic bugs to `crates/consensus/src/jobs_v2.rs`, a job queue with one
worker on a virtual clock. Read only that file. Don't read `specs/`, `crates/harness`,
`crates/drivers`, or any docs: how the bugs get caught must not shape them.

Add `pub enum Bug` with one variant per class below, a `bug: Option<Bug>` field on
`Worker`, and `pub fn with_bug(seed: u64, bug: Bug) -> Worker`. `Worker::new` keeps no bug.
Each bug changes only what its class says, and the worker keeps its public API. Make each
bug the kind a real programmer would write: it should depend on the state (timing, queue
length, which job, how many failures), so that some runs never trigger it. Don't make the
worker panic.

- **S1 lost wakeup:** a job enqueued at some moment doesn't wake a sleeping worker.
- **S2 retry not armed:** after some failures the worker records the job as waiting for a
  retry but never arms its timer.
- **S3 stops early:** after a job ends, the worker sometimes stops looking at its queue
  although jobs are still queued.
- **S4 lost timer:** something a client does makes a pending retry timer disappear while
  the job still waits for its retry.
- **L1 never gives up failing:** some job keeps failing on every run, forever.

Add a unit test per bug showing it triggers on some seed and input sequence, and one showing
`Worker::new` is unaffected. Run `cargo test -p consensus jobs_v2`. Report what each bug does
and when it triggers, in a few lines each.
