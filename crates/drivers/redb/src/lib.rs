//! Drives redb from `specs/redb/redb.spock`. The database runs on [`disk::Disk`], a
//! `StorageBackend` that records each call as the model's `Disk.io` operation and loses power
//! where an action's `at` says; the driver hands those operations to the trace line
//! (`ops`) and reopens the image the power loss left.
//!
//! What is observed: the two keys while the database is up, and whether it is. The version
//! history, redb's header and the image stay hidden: the operations say them.

pub mod disk;
pub mod fault;
#[rustfmt::skip]
pub mod generated;

#[cfg(feature = "v4")]
use redb4 as redb;
#[cfg(feature = "v5")]
use redb5 as redb;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[cfg(feature = "v5")]
use redb::ReadableTable;
use redb::{Database, Durability, ReadableDatabase, TableDefinition};
use serde_json::{Value, json};

use disk::{Disk, Op};
use generated::{Action, Applied, Driver, DriverError, Hdr, Img, Observation, State, dispatch};

const TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("t");
/// Key 2 changes on every commit, so that each commit dirties pages.
const COUNTER: u64 = 2;
/// Value sizes, chosen per action by the seed: from inline values to several pages. The
/// largest is `REDB_BIG` bytes (default 20000); a larger one grows the file more often.
const SIZES: [usize; 3] = [8, 600, 5000];

fn big() -> usize {
    std::env::var("REDB_BIG")
        .ok()
        .and_then(|b| b.parse().ok())
        .unwrap_or(20000)
}

use fault::Fault;

fn fault() -> Option<Fault> {
    Fault::from_env()
}

/// splitmix64.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn init_hdr() -> Hdr {
    Hdr {
        primary: 0,
        s0: 0,
        s1: 0,
        two_phase: true,
        recovery: true,
    }
}

fn init_img() -> Img {
    Img {
        hdr: init_hdr(),
        pages: [0].into(),
    }
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "panic".into())
}

/// The database and the disk under it.
pub struct Redb {
    db: Option<Database>,
    disk: Disk,
    /// What a power loss left, while down: bytes and the model's view of them.
    image: Option<(Vec<u8>, Img)>,
    n: i64,
    pend: i64,
    a: i64,
    b: i64,
    /// Seeds the value sizes and the writes a power loss keeps.
    seed: u64,
    steps: u64,
    /// The last action's operations, as a trace line's `ops`.
    ops: Value,
    /// Every action taken, for `Clone`.
    history: Vec<Action>,
    /// Whether the last action's reads were all fresh (for an audit after a refusal).
    last_fresh: bool,
}

/// The version a header's primary slot holds.
fn prim(h: &Hdr) -> i64 {
    if h.primary == 0 { h.s0 } else { h.s1 }
}

/// The version an open of a header picks before checking it (the model's `sel`): a one-phase
/// header's newer secondary, else the primary.
fn picked(h: &Hdr) -> i64 {
    let sec = if h.primary == 0 { h.s1 } else { h.s0 };
    if !h.two_phase && sec > prim(h) {
        sec
    } else {
        prim(h)
    }
}

/// A database builder. `REDB_CACHE` sets redb's cache size in bytes (default redb's own); a
/// small cache makes redb read back pages it has written, so read faults can show.
fn builder() -> redb::Builder {
    let mut b = Database::builder();
    if let Some(bytes) = std::env::var("REDB_CACHE")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        b.set_cache_size(bytes);
    }
    b
}

impl Redb {
    /// A fresh database whose disk choices follow `seed`.
    pub fn start(seed: u64) -> Result<Redb, DriverError> {
        // Creation is fault-free: the run starts from the model's initial state.
        let disk = Disk::new(vec![], init_img(), BTreeMap::new(), None);
        disk.begin(i64::MAX, 0, Some(0));
        let db = builder()
            .create_with_backend(disk.clone())
            .map_err(|e| format!("create: {e}"))?;
        let disk::Ended {
            ops, lost, error, ..
        } = disk.end();
        if let Some(e) = error {
            return Err(DriverError::Broken(format!("create: {e}")));
        }
        if lost.is_some() || !matches!(ops.last().map(|o| &o.w), Some(generated::W::Sync)) {
            return Err(DriverError::Broken(format!(
                "create does not end in a sync: {ops:?}"
            )));
        }
        // What create wrote is synced: the disk starts from it, with the model's initial image.
        disk.settle(init_img(), fault());
        Ok(Redb {
            db: Some(db),
            disk,
            image: None,
            n: 0,
            pend: -1,
            a: 0,
            b: 0,
            seed,
            steps: 0,
            ops: json!([]),
            history: vec![],
            last_fresh: true,
        })
    }

    fn step_seed(&self) -> u64 {
        mix(self.seed ^ mix(self.steps))
    }

    /// Runs `f` on the database as an action whose operations are cut at `at`. Returns
    /// whether the power was lost, after recording the operations.
    fn act<T>(
        &mut self,
        at: i64,
        fresh: Option<i64>,
        f: impl FnOnce(&mut Database) -> Result<T, String>,
    ) -> Result<(bool, Result<T, String>), DriverError> {
        let seed = self.step_seed();
        self.disk.begin(at, seed, fresh);
        let db = self.db.as_mut().ok_or("the database is down")?;
        let r = catch_unwind(AssertUnwindSafe(|| f(db)))
            .unwrap_or_else(|e| Err(format!("panic: {}", panic_text(e))));
        let lost = self.finish()?;
        Ok((lost, r))
    }

    /// Ends the disk's action: records its operations and, if the power was lost, takes the
    /// database down on the image left.
    fn finish(&mut self) -> Result<bool, DriverError> {
        let disk::Ended {
            ops,
            mut lost,
            error,
            torn,
            fresh,
        } = self.disk.end();
        // A torn version is whole if an open that would pick it serves it, and not whole if
        // such an open falls back; when no open would pick it, the operations decide.
        if let (Some(c), Some((bytes, img))) = (torn, lost.as_mut())
            && picked(&img.hdr) == c
        {
            if self.served(bytes, img) == Some(c) {
                img.pages.insert(c);
            } else {
                img.pages.remove(&c);
            }
        }
        let off = lost.as_ref().map(|(_, img)| img);
        let mut lines = ops
            .iter()
            .map(|o| op_json(o, off))
            .collect::<Result<Vec<_>, _>>()?;
        lines.push(json!({ "op": "Disk.reads", "args": [], "res": fresh }));
        self.last_fresh = fresh;
        self.ops = Value::Array(lines);
        if let Some(e) = error {
            let last = format!(
                "{:?}",
                &self.history[self.history.len().saturating_sub(3)..]
            );
            return Err(DriverError::Broken(format!(
                "{e} (step {}, after {last})",
                self.steps
            )));
        }
        let Some((bytes, img)) = lost else {
            return Ok(false);
        };
        self.down(bytes, img);
        Ok(true)
    }

    /// The version an open of `bytes` serves (the primary of the header it serves from),
    /// asked of redb on a copy: whether a torn version's missing early bytes were needed is
    /// for redb's checksums to say. `None` if the copy does not open or writes no header.
    fn served(&self, bytes: &[u8], img: &Img) -> Option<i64> {
        let probe = Disk::new(bytes.to_vec(), img.clone(), self.disk.versions(), None);
        probe.begin(i64::MAX, 0, Some(i64::MAX));
        let db = catch_unwind(AssertUnwindSafe(|| {
            builder().create_with_backend(probe.clone())
        }));
        let first = probe.served_header();
        probe.retire();
        drop(db);
        probe.release();
        first.map(|h| prim(&h))
    }

    fn down(&mut self, bytes: Vec<u8>, img: Img) {
        // The disk is detached: whatever drop writes goes nowhere.
        if let Some(db) = self.db.take() {
            let _ = catch_unwind(AssertUnwindSafe(|| drop(db)));
        }
        self.image = Some((bytes, img));
    }

    fn write_txn(
        db: &Database,
        a: i64,
        b: i64,
        size: usize,
        counter: u64,
    ) -> Result<redb::WriteTransaction, String> {
        let txn = db.begin_write().map_err(|e| format!("begin_write: {e}"))?;
        {
            let mut t = txn
                .open_table(TABLE)
                .map_err(|e| format!("open_table: {e}"))?;
            for (k, v) in [(0u64, a), (1, b)] {
                if v == 0 {
                    t.remove(&k).map_err(|e| format!("remove: {e}"))?;
                } else {
                    t.insert(&k, vec![v as u8; size].as_slice())
                        .map_err(|e| format!("insert: {e}"))?;
                }
            }
            t.insert(&COUNTER, counter.to_le_bytes().as_slice())
                .map_err(|e| format!("insert: {e}"))?;
        }
        Ok(txn)
    }

    fn size(&self) -> usize {
        let k = (self.step_seed() >> 7) as usize % (SIZES.len() + 1);
        SIZES.get(k).copied().unwrap_or_else(big)
    }

    /// The two keys, as a read transaction sees them. A panic in redb is a broken database.
    fn read(&self) -> Result<(i64, i64), DriverError> {
        catch_unwind(AssertUnwindSafe(|| self.read_db())).unwrap_or_else(|e| {
            Err(DriverError::Broken(format!(
                "read: panic: {}",
                panic_text(e)
            )))
        })
    }

    fn read_db(&self) -> Result<(i64, i64), DriverError> {
        let db = self.db.as_ref().ok_or("the database is down")?;
        let txn = db.begin_read().map_err(|e| format!("begin_read: {e}"))?;
        let t = match txn.open_table(TABLE) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok((0, 0)),
            Err(e) => return Err(DriverError::Broken(format!("open_table: {e}"))),
        };
        let get = |k: u64| -> Result<i64, DriverError> {
            Ok(match t.get(&k).map_err(|e| format!("get: {e}"))? {
                Some(v) => i64::from(*v.value().first().ok_or("an empty value")?),
                None => 0,
            })
        };
        Ok((get(0)?, get(1)?))
    }

    fn took(&mut self, action: Action) -> Result<Applied, DriverError> {
        self.history.push(action);
        self.steps += 1;
        Ok(Applied::Took)
    }

    fn refused(&mut self, why: String) -> Result<Applied, DriverError> {
        // A refusal changes nothing the model sees; the operations it made are still the line's.
        self.steps += 1;
        Ok(Applied::Refused(why))
    }

    /// The last action's operations.
    pub fn ops(&self) -> Value {
        self.ops.clone()
    }
}

/// One operation as the trace writes it.
fn op_json(op: &Op, off: Option<&Img>) -> Result<Value, DriverError> {
    let w = serde_json::to_value(&op.w).map_err(|e| e.to_string())?;
    let res = match (op.cut, off) {
        (false, _) => json!("On"),
        (true, Some(img)) => {
            json!({ "Off": serde_json::to_value(img).map_err(|e| e.to_string())? })
        }
        (true, None) => return Err(DriverError::Broken("an operation cut with no image".into())),
    };
    Ok(json!({ "op": "Disk.io", "args": [w, op.cut], "res": res }))
}

impl Driver for Redb {
    fn init(_state: &State) -> Result<Self, DriverError> {
        Redb::start(0)
    }

    fn commit(
        &mut self,
        a: i64,
        b: i64,
        durable: bool,
        two_phase: bool,
        at: i64,
    ) -> Result<Applied, DriverError> {
        let c = self.n + 1;
        let (size, counter) = (self.size(), self.steps);
        let (lost, r) = self.act(at, Some(c), |db| {
            let mut txn = Redb::write_txn(db, a, b, size, counter)?;
            txn.set_durability(if durable {
                Durability::Immediate
            } else {
                Durability::None
            })
            .map_err(|e| format!("set_durability: {e}"))?;
            txn.set_two_phase_commit(two_phase);
            txn.commit().map_err(|e| format!("commit: {e}"))
        })?;
        if let (Err(e), false) = (r, lost) {
            return self.refused(e);
        }
        self.n = c;
        if !lost {
            (self.a, self.b) = (a, b);
            self.pend = if durable { -1 } else { c };
        }
        self.took(Action::Commit {
            a,
            b,
            durable,
            two_phase,
            at,
        })
    }

    fn abort(&mut self, a: i64, b: i64, at: i64) -> Result<Applied, DriverError> {
        let (size, counter) = (self.size(), self.steps);
        let (lost, r) = self.act(at, None, |db| {
            Redb::write_txn(db, a, b, size, counter)?
                .abort()
                .map_err(|e| format!("abort: {e}"))
        })?;
        if let (Err(e), false) = (r, lost) {
            return self.refused(e);
        }
        self.took(Action::Abort { a, b, at })
    }

    fn check(&mut self, at: i64) -> Result<Applied, DriverError> {
        // A pending non-durable commit (the caller's, or the epilogue a durable commit leaves
        // when it frees pages) is made durable by a commit of its own, a new version.
        let c = self.n + 1;
        let (lost, r) = self.act(at, Some(c), |db| match db.check_integrity() {
            Ok(true) => Ok(()),
            Ok(false) => Err("check_integrity found the database corrupt".into()),
            Err(e) => Err(format!("check_integrity: {e}")),
        })?;
        if self.disk.used() {
            self.n = c;
        }
        if let (Err(e), false) = (r, lost) {
            return self.refused(e);
        }
        if !lost {
            self.pend = -1;
        }
        self.took(Action::Check { at })
    }

    fn reopen(&mut self, at: i64) -> Result<Applied, DriverError> {
        let Some((bytes, img)) = self.image.take() else {
            return self.refused("the database is up".into());
        };
        // The repair commit, if the open makes one, is a new version.
        let r = self.n + 1;
        let versions = self.disk.versions();
        self.disk.release();
        self.disk = Disk::new(bytes.clone(), img.clone(), versions, fault());
        self.disk.begin(at, self.step_seed(), Some(r));
        let disk = self.disk.clone();
        let opened = catch_unwind(AssertUnwindSafe(|| builder().create_with_backend(disk)))
            .unwrap_or_else(|e| {
                Err(redb::DatabaseError::Storage(redb::StorageError::Io(
                    std::io::Error::other(panic_text(e)),
                )))
            });
        match opened {
            Ok(db) => self.db = Some(db),
            Err(e) => {
                let _ = self.finish();
                self.image = Some((bytes, img));
                return self.refused(format!("open: {e}"));
            }
        }
        let lost = self.finish()?;
        if self.disk.used() {
            self.n = r;
        }
        self.pend = -1;
        if !lost {
            (self.a, self.b) = self.read()?;
        }
        self.took(Action::Reopen { at })
    }

    fn audit(&mut self) -> Result<Applied, DriverError> {
        let fresh = std::mem::replace(&mut self.last_fresh, true) && self.disk.take_fresh();
        self.ops = json!([{ "op": "Disk.reads", "args": [], "res": fresh }]);
        self.took(Action::Audit)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let up = self.db.is_some();
        let (a, b) = if up { self.read()? } else { (self.a, self.b) };
        Ok(Observation {
            a: up.then_some(a),
            b: up.then_some(b),
            up: Some(up),
            ..Observation::default()
        })
    }
}

impl Clone for Redb {
    /// The same run again from a fresh database: everything the driver does is seeded.
    fn clone(&self) -> Redb {
        let mut r = Redb::start(self.seed).expect("start redb");
        for a in &self.history {
            dispatch(&mut r, a).expect("replay a step");
        }
        r
    }
}

impl Drop for Redb {
    fn drop(&mut self) {
        self.disk.retire();
        if let Some(db) = self.db.take() {
            let _ = catch_unwind(AssertUnwindSafe(|| drop(db)));
        }
        self.disk.release();
    }
}
