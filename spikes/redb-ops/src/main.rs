//! Spike: is redb's StorageBackend a usable Vrai effect boundary?
//!
//! Random commit / check_integrity / crash / reopen walks against a BTreeMap oracle, through a
//! logging backend. A crash picks an op index in the current epoch and a subset of the writes
//! not yet synced at that point; the image is the durable bytes plus that subset (applied in
//! order). Recovery must open, pass check_integrity, and land on a state between the last
//! durable commit (or the state the previous recovery produced) and the last commit begun.
//!
//! Output: violations, and the classified op shape of every commit / open / check_integrity,
//! grouped by (durability, two-phase, grew).

#[cfg(feature = "v4")]
use redb4 as redb;
#[cfg(feature = "v5")]
use redb5 as redb;

use rand::rngs::SmallRng;
use rand::{Rng, SeedableRng};
use redb::{Database, Durability, ReadableDatabase, ReadableTable, StorageBackend, TableDefinition};
use std::collections::{BTreeMap, HashMap};
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};

thread_local!(static LAST_PANIC: RefCell<String> = RefCell::new(String::new()));

#[cfg(feature = "v4")]
type BErr = std::io::Error;
#[cfg(feature = "v5")]
type BErr = redb::BackendError;

const TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("t");
// Header region: magic + god byte etc, then two transaction slots (header.rs). Anything that
// starts below this offset counts as a header write.
const HEADER_REGION: u64 = 512;

#[derive(Clone, Debug)]
enum Op {
    Write(u64, Vec<u8>),
    SetLen(u64),
    Sync,
    Mark(String),
}

#[derive(Default, Debug)]
struct Disk {
    live: Vec<u8>,
    ops: Vec<Op>,
    base: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
struct LogBackend(Arc<Mutex<Disk>>);

impl LogBackend {
    fn from_image(img: Vec<u8>) -> Self {
        LogBackend(Arc::new(Mutex::new(Disk { live: img.clone(), ops: vec![], base: img })))
    }
    fn mark(&self, m: &str) {
        self.0.lock().unwrap().ops.push(Op::Mark(m.to_string()));
    }
    fn len_ops(&self) -> usize {
        self.0.lock().unwrap().ops.len()
    }
    /// Image after a crash right before op `i`, persisting pending writes where `keep` says so.
    fn crash_image(&self, i: usize, rng: &mut SmallRng, p_keep: f64) -> Vec<u8> {
        let d = self.0.lock().unwrap();
        let mut durable = d.base.clone();
        let mut pending: Vec<&Op> = vec![];
        for op in &d.ops[..i] {
            match op {
                Op::Write(..) | Op::SetLen(_) => pending.push(op),
                Op::Sync => {
                    for p in pending.drain(..) {
                        apply(&mut durable, p);
                    }
                }
                Op::Mark(_) => {}
            }
        }
        for p in pending {
            if rng.gen_bool(p_keep) {
                apply(&mut durable, p);
            }
        }
        durable
    }
}

fn apply(img: &mut Vec<u8>, op: &Op) {
    match op {
        Op::Write(off, data) => {
            let off = *off as usize;
            if img.len() < off + data.len() {
                img.resize(off + data.len(), 0);
            }
            img[off..off + data.len()].copy_from_slice(data);
        }
        Op::SetLen(n) => img.resize(*n as usize, 0),
        _ => {}
    }
}

impl StorageBackend for LogBackend {
    fn len(&self) -> Result<u64, BErr> {
        Ok(self.0.lock().unwrap().live.len() as u64)
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), BErr> {
        let d = self.0.lock().unwrap();
        let o = offset as usize;
        if o + out.len() > d.live.len() {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        out.copy_from_slice(&d.live[o..o + out.len()]);
        Ok(())
    }
    fn set_len(&self, len: u64) -> Result<(), BErr> {
        let mut d = self.0.lock().unwrap();
        d.live.resize(len as usize, 0);
        d.ops.push(Op::SetLen(len));
        Ok(())
    }
    fn sync_data(&self) -> Result<(), BErr> {
        self.0.lock().unwrap().ops.push(Op::Sync);
        Ok(())
    }
    fn write(&self, offset: u64, data: &[u8]) -> Result<(), BErr> {
        let mut d = self.0.lock().unwrap();
        let o = offset as usize;
        if d.live.len() < o + data.len() {
            d.live.resize(o + data.len(), 0);
        }
        d.live[o..o + data.len()].copy_from_slice(data);
        d.ops.push(Op::Write(offset, data.to_vec()));
        Ok(())
    }
}

/// Classify ops between two marks into a shape string: H = header-region write (with length),
/// D = run of data writes, G/T = grow/shrink, F = sync.
fn shape(ops: &[Op], start_len: u64) -> (String, bool) {
    let mut s = String::new();
    let mut len = start_len;
    let mut grew = false;
    let mut last_d = false;
    for op in ops {
        match op {
            Op::Write(off, data) if *off < HEADER_REGION => {
                s.push_str(&format!("H{}@{} ", data.len(), off));
                last_d = false;
            }
            Op::Write(..) => {
                if !last_d {
                    s.push_str("D ");
                }
                last_d = true;
            }
            Op::SetLen(n) => {
                if *n > len {
                    grew = true;
                    s.push_str("G ");
                } else {
                    s.push_str("T ");
                }
                len = *n;
                last_d = false;
            }
            Op::Sync => {
                s.push_str("F ");
                last_d = false;
            }
            Op::Mark(_) => {}
        }
    }
    (s.trim_end().to_string(), grew)
}

type State = BTreeMap<u64, Vec<u8>>;

fn read_state(db: &Database) -> Result<State, String> {
    let txn = db.begin_read().map_err(|e| format!("begin_read: {e}"))?;
    let t = match txn.open_table(TABLE) {
        Ok(t) => t,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(State::new()),
        Err(e) => return Err(format!("open_table: {e}")),
    };
    let mut out = State::new();
    for r in t.iter().map_err(|e| format!("iter: {e}"))? {
        let (k, v) = r.map_err(|e| format!("iter item: {e}"))?;
        out.insert(k.value(), v.value().to_vec());
    }
    Ok(out)
}

fn open(b: LogBackend) -> Result<Database, String> {
    Database::builder().create_with_backend(b).map_err(|e| format!("open: {e}"))
}

#[derive(Default)]
struct Stats {
    shapes: HashMap<String, HashMap<String, u64>>,
    violations: Vec<String>,
    commits: u64,
    crashes: u64,
    walks: u64,
}

struct Walk<'a> {
    rng: SmallRng,
    seed: u64,
    st: &'a mut Stats,
    // Commit history of this lineage: H[0] = empty. Markers name H indices.
    h: Vec<State>,
    // Per epoch: H index the epoch started from (durable), and per op index markers.
    floor: usize,
    // (op index of commit start, H index it will produce, durable?) and (op index of end, H index)
    starts: Vec<(usize, usize)>,
    durable_ends: Vec<(usize, usize)>,
    backend: LogBackend,
    db: Option<ManuallyDrop<Database>>,
    p_keep: f64,
    min_crash: usize,
}

impl<'a> Walk<'a> {
    fn violation(&mut self, what: String) {
        self.st.violations.push(format!("seed {}: {}", self.seed, what));
    }

    fn record(&mut self, key: String, from: usize, start_len: u64) {
        let d = self.backend.0.lock().unwrap();
        let (s, grew) = shape(&d.ops[from..], start_len);
        drop(d);
        let key = format!("{key} grew={grew}");
        *self.st.shapes.entry(key).or_default().entry(s).or_default() += 1;
    }

    fn file_len(&self) -> u64 {
        self.backend.0.lock().unwrap().live.len() as u64
    }

    fn commit(&mut self) {
        let db = self.db.as_ref().unwrap();
        let mut txn = db.begin_write().unwrap();
        let durable = self.rng.gen_bool(0.6);
        let two_phase = self.rng.gen_bool(0.5);
        txn.set_durability(if durable { Durability::Immediate } else { Durability::None })
            .unwrap();
        txn.set_two_phase_commit(two_phase);
        let mut next = self.h.last().unwrap().clone();
        {
            let mut t = txn.open_table(TABLE).unwrap();
            for _ in 0..self.rng.gen_range(1..4) {
                let k = self.rng.gen_range(0..8u64);
                if self.rng.gen_bool(0.25) {
                    t.remove(&k).unwrap();
                    next.remove(&k);
                } else {
                    let big: usize = std::env::var("BIG").ok().map(|v| v.parse().unwrap()).unwrap_or(20000);
                    let n = [8usize, 600, 5000, big][self.rng.gen_range(0..4)];
                    let v = vec![self.rng.r#gen::<u8>(); n];
                    t.insert(&k, v.as_slice()).unwrap();
                    next.insert(k, v);
                }
            }
        }
        if self.rng.gen_bool(0.1) {
            txn.abort().unwrap();
            return;
        }
        let from = self.backend.len_ops();
        let start_len = self.file_len();
        self.backend.mark("commit-start");
        self.starts.push((from, self.h.len()));
        let r = txn.commit();
        self.backend.mark("commit-end");
        if let Err(e) = r {
            self.violation(format!("commit failed: {e}"));
            return;
        }
        self.h.push(next);
        let idx = self.h.len() - 1;
        if durable {
            self.durable_ends.push((self.backend.len_ops(), idx));
        }
        self.st.commits += 1;
        self.record(format!("commit dur={durable} 2pc={two_phase}"), from, start_len);
        match read_state(self.db.as_ref().unwrap()) {
            Ok(s) if s == self.h[idx] => {}
            Ok(_) => self.violation("live state != model after commit".into()),
            Err(e) => self.violation(e),
        }
    }

    fn check_integrity(&mut self) {
        let from = self.backend.len_ops();
        let start_len = self.file_len();
        self.backend.mark("ci-start");
        let ok = self.db.as_mut().unwrap().check_integrity();
        self.backend.mark("ci-end");
        self.record("check_integrity".into(), from, start_len);
        match ok {
            Ok(true) => {}
            Ok(false) => self.violation("check_integrity false on live db".into()),
            Err(e) => self.violation(format!("check_integrity: {e}")),
        }
        match read_state(self.db.as_ref().unwrap()) {
            Ok(s) if &s == self.h.last().unwrap() => {}
            Ok(_) => self.violation("state changed by check_integrity".into()),
            Err(e) => self.violation(e),
        }
    }

    /// Crash before op i of this epoch, recover, start a new epoch.
    fn crash(&mut self) -> bool {
        self.st.crashes += 1;
        let n = self.backend.len_ops();
        let lo = self.min_crash.min(n);
        let i = match self.starts.last() {
            Some(&(from, _)) if from >= lo && self.rng.gen_bool(0.5) => self.rng.gen_range(from..=n),
            _ => self.rng.gen_range(lo..=n),
        };
        let img = self.backend.crash_image(i, &mut self.rng, self.p_keep);
        // Never run Database::drop (it commits); free the old backend's buffers instead.
        self.db = None;
        *self.backend.0.lock().unwrap() = Disk::default();
        // Window of acceptable states.
        let floor = self
            .durable_ends
            .iter()
            .filter(|(at, _)| *at <= i)
            .map(|(_, h)| *h)
            .max()
            .unwrap_or(self.floor)
            .max(self.floor);
        let ceil = self
            .starts
            .iter()
            .filter(|(at, _)| *at < i)
            .map(|(_, h)| *h)
            .max()
            .unwrap_or(self.floor)
            .max(floor)
            .min(self.h.len() - 1);
        // Reference recovery on a scratch copy.
        let scratch = LogBackend::from_image(img.clone());
        let mut db = match open(scratch.clone()) {
            Ok(db) => ManuallyDrop::new(db),
            Err(e) => {
                self.violation(format!("unopenable after crash at op {i}/{n}: {e}"));
                return false;
            }
        };
        let s = match read_state(&db) {
            Ok(s) => s,
            Err(e) => {
                self.violation(format!("unreadable after crash: {e}"));
                return false;
            }
        };
        let r = match (floor..=ceil).rev().find(|&j| self.h[j] == s) {
            Some(r) => r,
            None => {
                let older = (0..floor).rev().find(|&j| self.h[j] == s);
                self.violation(format!(
                    "recovered state outside window [{floor},{ceil}] after crash at op {i}/{n} (matches older H[{older:?}])"
                ));
                return false;
            }
        };
        match db.check_integrity() {
            Ok(true) => {}
            Ok(false) => {
                self.violation(format!("check_integrity false after recovery (crash at {i}/{n})"))
            }
            Err(e) => self.violation(format!("check_integrity err after recovery: {e}")),
        }
        let _ = db;
        *scratch.0.lock().unwrap() = Disk::default();
        // New epoch from the same image, logged (repair ops are crashable too).
        self.h.truncate(r + 1);
        self.floor = r;
        self.starts.clear();
        self.durable_ends.clear();
        self.backend = LogBackend::from_image(img.clone());
        self.min_crash = 0;
        let start_len = img.len() as u64;
        self.backend.mark("open-start");
        match open(self.backend.clone()) {
            Ok(db) => self.db = Some(ManuallyDrop::new(db)),
            Err(e) => {
                self.violation(format!("second open failed: {e}"));
                return false;
            }
        }
        self.backend.mark("open-end");
        self.record("open after crash".into(), 0, start_len);
        match read_state(self.db.as_ref().unwrap()) {
            Ok(s2) if s2 == self.h[r] => true,
            _ => {
                self.violation("second open differs from reference".into());
                false
            }
        }
    }
}

fn run(seed: u64, steps: usize, p_keep: f64, st: &mut Stats) {
    let backend = LogBackend::default();
    let db = open(backend.clone()).unwrap();
    let mut w = Walk {
        rng: SmallRng::seed_from_u64(seed),
        seed,
        st,
        h: vec![State::new()],
        floor: 0,
        starts: vec![],
        durable_ends: vec![],
        backend,
        db: Some(ManuallyDrop::new(db)),
        p_keep,
        min_crash: 0,
    };
    w.min_crash = w.backend.len_ops();
    w.st.walks += 1;
    for _ in 0..steps {
        let x: f64 = w.rng.r#gen();
        let p_ci: f64 = std::env::var("P_CI").ok().map(|v| v.parse().unwrap()).unwrap_or(0.1);
        let p_crash: f64 = std::env::var("P_CRASH").ok().map(|v| v.parse().unwrap()).unwrap_or(0.2);
        if x < p_ci {
            w.check_integrity();
        } else if x < p_ci + p_crash {
            if !w.crash() {
                return;
            }
        } else {
            w.commit();
        }
        if !w.st.violations.is_empty() {
            return;
        }
    }
    if w.st.violations.is_empty() {
        w.crash();
    }
    *w.backend.0.lock().unwrap() = Disk::default();
}

fn child(seed: u64, steps: usize, p_keep: f64) {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file().rsplit("src/").next().unwrap(), l.line())).unwrap_or_default();
        eprintln!("PANIC {loc}");
        LAST_PANIC.with(|p| *p.borrow_mut() = loc);
    }));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut local = Stats::default();
        run(seed, steps, p_keep, &mut local);
        local
    }));
    match r {
        Ok(l) => {
            println!("C {} {}", l.commits, l.crashes);
            for v in l.violations {
                println!("V {}", v.replace('\n', " "));
            }
            for (k, m) in l.shapes {
                for (s, c) in m {
                    println!("S {k}\t{s}\t{c}");
                }
            }
        }
        Err(_) => println!("V seed {seed}: panic at {}", LAST_PANIC.with(|p| p.borrow().clone())),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let walks: u64 = args.get(1).map(|s| s.parse().unwrap()).unwrap_or(1000);
    let steps: usize = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(30);
    let p_keep: f64 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(0.5);
    if let Ok(seed) = std::env::var("WALK_SEED") {
        child(seed.parse().unwrap(), steps, p_keep);
        return;
    }
    let mut st = Stats::default();
    let exe = std::env::current_exe().unwrap();
    for seed in 0..walks {
        let out = std::process::Command::new(&exe)
            .args(&args[1..])
            .env("WALK_SEED", seed.to_string())
            .output()
            .unwrap();
        st.walks += 1;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut finished = false;
        for line in stdout.lines() {
            if let Some(r) = line.strip_prefix("C ") {
                let mut it = r.split(' ').map(|x| x.parse::<u64>().unwrap());
                st.commits += it.next().unwrap();
                st.crashes += it.next().unwrap();
                finished = true;
            } else if let Some(v) = line.strip_prefix("V ") {
                st.violations.push(v.to_string());
                finished = true;
            } else if let Some(sh) = line.strip_prefix("S ") {
                let mut it = sh.split('\t');
                let (k, s, c) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
                *st.shapes.entry(k.to_string()).or_default().entry(s.to_string()).or_default() += c.parse::<u64>().unwrap();
            }
        }
        if !finished || !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let first = err.lines().find(|l| l.starts_with("PANIC")).unwrap_or("?").to_string();
            st.violations.push(format!("seed {seed}: abort (first {first})"));
        }
    }
    println!("walks {} commits {} crashes {} violations {}", st.walks, st.commits, st.crashes, st.violations.len());
    let mut kinds: HashMap<String, u64> = HashMap::new();
    for v in &st.violations {
        let k = v.split(": ").nth(1).unwrap_or(v).split(" after crash at").next().unwrap().split(" (").next().unwrap().to_string();
        *kinds.entry(k).or_default() += 1;
    }
    let mut kv: Vec<_> = kinds.into_iter().collect();
    kv.sort();
    for (k, c) in kv {
        println!("  violation x{c}: {k}");
    }
    for v in st.violations.iter().take(5) {
        println!("  e.g. {v}");
    }
    let mut keys: Vec<_> = st.shapes.keys().cloned().collect();
    keys.sort();
    for k in keys {
        let m = &st.shapes[&k];
        let total: u64 = m.values().sum();
        println!("{k}: {} shapes over {total}", m.len());
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for (s, c) in v.iter().take(4) {
            println!("    {c:6}  {s}");
        }
    }
}
