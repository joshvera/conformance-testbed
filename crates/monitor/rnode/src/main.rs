//! One tikv/raft-rs node as an OS process (eval/monitor, F0021 experiment).
//!
//! The node keeps raft-rs's `MemStorage` in memory and a write-ahead file on disk, written and
//! fsynced once per Ready, and replayed into a fresh `MemStorage` at start. Peers talk over UDP
//! on localhost. Every step the monitor reads is one JSON line in the RFD0014 envelope, `seq`
//! per process run, with F0021 rev 3's `begin` fields.
//!
//! Faults (`RNODE_FAULT`) sit in the storage layer below the logged interface: the log records
//! what raft asked to save, and the disk keeps something else. See eval/monitor/PREREG.md.
//!
//! usage: rnode ID N DIR BASE_PORT SCOPE

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use protobuf::Message as _;
use raft::prelude::*;
use raft::storage::MemStorage;
use raft::{Config, StateRole, Storage};
use serde_json::{Value, json};
use slog::{Drain, o};

fn fault(name: &str) -> bool {
    static FAULT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FAULT.get_or_init(|| std::env::var("RNODE_FAULT").unwrap_or_default()) == name
}

/// The monitor's log: one JSON object per line, flushed per line (the page cache survives
/// `kill -9`, so a line written is a line the monitor reads).
struct Events {
    file: File,
    run: String,
    seq: u64,
}

impl Events {
    fn open(dir: &Path, id: u64, scope: &str) -> Events {
        let path = dir.join("events.jsonl");
        // The previous incarnation's last line: its run and seq.
        let (mut incarnation, mut prev_last) = (0u64, None::<u64>);
        if let Ok(f) = File::open(&path) {
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v["kind"] == "begin" {
                    incarnation = v["incarnation"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                prev_last = v["seq"].as_str().and_then(|s| s.parse().ok());
            }
            incarnation += 1;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path).unwrap();
        let run = format!("n{id}-{incarnation}");
        let mut ev = Events { file, run, seq: 0 };
        let mut begin = json!({"v":1,"run":ev.run,"seq":"0","kind":"begin","producer":format!("n{id}"),
            "scope":scope,"incarnation":incarnation.to_string(),"state":{}});
        if let Some(p) = prev_last {
            begin["prev_last"] = json!(p.to_string());
        }
        ev.write(begin);
        ev
    }

    fn write(&mut self, v: Value) {
        let mut s = serde_json::to_string(&v).unwrap();
        s.push('\n');
        self.file.write_all(s.as_bytes()).unwrap();
    }

    fn step(&mut self, action: &str, args: Value, ops: Option<Value>) {
        self.seq += 1;
        let mut event = json!({"action": action, "args": args});
        if let Some(ops) = ops {
            event["ops"] = ops;
        }
        let v = json!({"v":1,"run":self.run,"seq":self.seq.to_string(),"kind":"step","event":event});
        self.write(v);
    }
}

/// The write-ahead file: `{"e":[[index,term,data]..]}` appends (truncating from the first
/// index, as `MemStorage::append` does) and `{"h":[term,vote,commit]}` hard states.
struct Wal {
    path: PathBuf,
    file: File,
    /// Under `nosync`, records not yet written: a disk that loses unsynced writes.
    buffered: Vec<u8>,
    last_flush: Instant,
}

impl Wal {
    fn open(dir: &Path) -> Wal {
        let path = dir.join("wal.jsonl");
        let file = OpenOptions::new().create(true).append(true).open(&path).unwrap();
        Wal { path, file, buffered: vec![], last_flush: Instant::now() }
    }

    fn record(&mut self, v: Value) {
        let mut s = serde_json::to_string(&v).unwrap();
        s.push('\n');
        self.buffered.extend_from_slice(s.as_bytes());
    }

    /// Makes the records durable, as the application believes.
    fn sync(&mut self) {
        if fault("nosync") && self.last_flush.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.file.write_all(&self.buffered).unwrap();
        self.buffered.clear();
        if !fault("nosync") {
            self.file.sync_data().unwrap();
        }
        self.last_flush = Instant::now();
    }

    /// Replays the file into a fresh store: what a restart loads.
    fn load(&self, store: &MemStorage) -> (u64, u64, u64, u64) {
        let mut hs = HardState::default();
        let mut log: Vec<Entry> = vec![];
        if !fault("restart_fresh") {
            if let Ok(f) = File::open(&self.path) {
                for line in BufReader::new(f).lines().map_while(Result::ok) {
                    // A torn last line (kill -9 mid-write) is not a record.
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(es) = v["e"].as_array() {
                        for e in es {
                            let e = entry(e[0].as_u64().unwrap(), e[1].as_u64().unwrap(), e[2].as_str().unwrap());
                            // An append truncates from its index, as MemStorage's does; a hole
                            // (a skipped write) ends what can be loaded.
                            let at = e.index as usize;
                            if at > log.len() + 1 {
                                continue;
                            }
                            log.truncate(at - 1);
                            log.push(e);
                        }
                    }
                    if let Some(h) = v["h"].as_array() {
                        hs.term = h[0].as_u64().unwrap();
                        hs.vote = h[1].as_u64().unwrap();
                        hs.commit = h[2].as_u64().unwrap();
                    }
                }
            }
        }
        if fault("restart_drop_vote") {
            hs.vote = 0;
        }
        if fault("restart_commit_zero") {
            hs.commit = 0;
        }
        if fault("restart_term_zero") {
            hs.term = 0;
            hs.vote = 0;
        }
        if fault("restart_truncate") {
            log.pop();
        }
        if !log.is_empty() {
            store.wl().append(&log).unwrap();
        }
        store.wl().set_hardstate(hs.clone());
        (hs.term, hs.vote, hs.commit, log.len() as u64)
    }
}

fn entry(index: u64, term: u64, data: &str) -> Entry {
    let mut e = Entry::default();
    e.index = index;
    e.term = term;
    e.data = data.as_bytes().to_vec().into();
    e
}

fn data_of(e: &Entry) -> String {
    String::from_utf8_lossy(&e.data).into_owned()
}

struct Node {
    id: u64,
    n: u64,
    raft: RawNode<MemStorage>,
    sock: UdpSocket,
    base: u16,
    wal: Wal,
    ev: Events,
    dir: PathBuf,
    /// The node cut off by the harness, read from `DIR/../partition`.
    isolated: Option<u64>,
    role: StateRole,
    voted: HashMap<u64, u64>,
    last_hs: HardState,
}

impl Node {
    fn cut(&self, other: u64) -> bool {
        self.isolated == Some(self.id) || self.isolated == Some(other)
    }

    fn send(&self, msgs: Vec<Message>) {
        for m in msgs {
            if self.cut(m.to) {
                continue;
            }
            let bytes = m.write_to_bytes().unwrap();
            let _ = self.sock.send_to(&bytes, ("127.0.0.1", self.base + m.to as u16));
        }
    }

    fn apply(&mut self, ents: Vec<Entry>) {
        for e in ents {
            self.ev.step("apply", json!([e.index, e.term, data_of(&e)]), None);
        }
    }

    fn on_ready(&mut self) {
        if !self.raft.has_ready() {
            return;
        }
        let store = self.raft.raft.raft_log.store.clone();
        let mut ready = self.raft.ready();
        self.send(ready.take_messages());
        let committed = ready.take_committed_entries();
        self.apply(committed);

        let mut persisted = false;
        if !ready.entries().is_empty() {
            let ents = ready.entries().clone();
            store.wl().append(&ents).unwrap();
            if fault("apply_uncommitted") {
                let early: Vec<Entry> = ents.iter().filter(|e| !e.data.is_empty()).cloned().collect();
                self.apply(early);
            }
            let mut disk: Vec<Entry> = ents.clone();
            if fault("append_drop_last") && disk.len() > 1 {
                disk.pop();
            }
            if fault("append_skip_odd") {
                disk.retain(|e| e.index % 2 == 0);
            }
            if fault("append_bump_term") {
                disk.iter_mut().for_each(|e| e.term += 1);
            }
            if !disk.is_empty() {
                self.wal.record(json!({"e": disk.iter().map(|e| json!([e.index, e.term, data_of(e)])).collect::<Vec<_>>()}));
            }
            if fault("append_twice_stale") {
                let stale: Vec<Value> = ents.iter().map(|e| json!([e.index, e.term.saturating_sub(1).max(1), data_of(e)])).collect();
                self.wal.record(json!({"e": stale}));
            }
            self.ev.step("append", json!(ents.iter().map(|e| json!([e.index, e.term, data_of(e)])).collect::<Vec<_>>()), None);
            persisted = true;
        }
        if let Some(hs) = ready.hs() {
            store.wl().set_hardstate(hs.clone());
            persisted = true;
        }
        if persisted {
            self.save(&store);
        }
        self.send(ready.take_persisted_messages());
        let mut light = self.raft.advance(ready);
        if let Some(commit) = light.commit_index() {
            store.wl().mut_hard_state().set_commit(commit);
            if !fault("commit_skip") {
                self.save(&store);
            }
        }
        self.send(light.take_messages());
        let committed = light.take_committed_entries();
        self.apply(committed);
        self.raft.advance_apply();
    }

    /// Writes the hard state to disk (with the fault, if any), then logs what raft asked to
    /// save once the sync returns.
    fn save(&mut self, store: &MemStorage) {
        let hs = store.rl().hard_state().clone();
        let mut disk = hs.clone();
        if fault("hs_no_vote") {
            disk.vote = 0;
        }
        if fault("hs_term_minus") && disk.term > 1 {
            disk.term -= 1;
        }
        if fault("hs_old_commit") || fault("commit_zero") {
            disk.commit = if fault("commit_zero") { 0 } else { self.last_hs.commit };
        }
        if fault("commit_plus") {
            disk.commit += 1;
        }
        if !fault("hs_skip") {
            self.wal.record(json!({"h": [disk.term, disk.vote, disk.commit]}));
        }
        self.wal.sync();
        let last = store.last_index().unwrap();
        self.ev.step("save", json!([hs.term, hs.vote, hs.commit, last]),
            Some(json!([{"op":"Storage.save","on":self.id,"args":[hs.term, hs.vote, hs.commit, last]}])));
        if hs.vote != 0 && self.voted.get(&hs.term) != Some(&hs.vote) {
            self.voted.insert(hs.term, hs.vote);
            self.ev.step("vote", json!([hs.term, self.id, hs.vote]), None);
        }
        self.last_hs = hs;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let id: u64 = args[1].parse().unwrap();
    let n: u64 = args[2].parse().unwrap();
    let dir = PathBuf::from(&args[3]);
    let base: u16 = args[4].parse().unwrap();
    let scope = &args[5];
    fs::create_dir_all(&dir).unwrap();

    let mut ev = Events::open(&dir, id, scope);
    let voters: Vec<u64> = (1..=n).collect();
    let store = MemStorage::new_with_conf_state((voters, vec![]));
    let wal = Wal::open(&dir);
    let (term, vote, commit, last) = wal.load(&store);
    ev.step("load", json!([]), Some(json!([{"op":"Storage.load","on":id,"res":[term, vote, commit, last]}])));

    let cfg = Config { id, election_tick: 10, heartbeat_tick: 3, max_inflight_msgs: 256,
        max_size_per_msg: 1 << 20, applied: 0, ..Default::default() };
    let decorator = slog_term_plain();
    let logger = slog::Logger::root(decorator, o!("node" => id));
    let raft = RawNode::new(&cfg, store, &logger).expect("raft");
    let sock = UdpSocket::bind(("127.0.0.1", base + id as u16)).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
    let mut node = Node { id, n, raft, sock, base, wal, ev, dir, isolated: None, role: StateRole::Follower,
        voted: HashMap::new(), last_hs: HardState::default() };
    let _ = node.n;

    let (mut last_tick, mut last_propose, mut last_part) = (Instant::now(), Instant::now(), Instant::now());
    let mut k = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if let Ok((len, _)) = node.sock.recv_from(&mut buf) {
            if let Ok(m) = Message::parse_from_bytes(&buf[..len]) {
                if !node.cut(m.from) {
                    let _ = node.raft.step(m);
                }
            }
        }
        if last_tick.elapsed() >= Duration::from_millis(20) {
            node.raft.tick();
            last_tick = Instant::now();
        }
        if last_part.elapsed() >= Duration::from_millis(100) {
            node.isolated = fs::read_to_string(node.dir.join("../partition")).ok()
                .and_then(|s| s.trim().parse().ok());
            last_part = Instant::now();
            node.wal.sync();
        }
        if node.raft.raft.state == StateRole::Leader && last_propose.elapsed() >= Duration::from_millis(30) {
            k += 1;
            let inc = node.ev.run.clone();
            let _ = node.raft.propose(vec![], format!("{inc}-{k}").into_bytes());
            last_propose = Instant::now();
        }
        let role = node.raft.raft.state;
        if role != node.role {
            if role == StateRole::Leader {
                let term = node.raft.raft.term;
                node.ev.step("became_leader", json!([term, id]), None);
            }
            node.role = role;
        }
        node.on_ready();
    }
}

/// Raft's own log to stderr, warnings and up: its panics and errors are baseline (a).
fn slog_term_plain() -> slog::Fuse<slog::LevelFilter<slog::Fuse<std::sync::Mutex<StderrDrain>>>> {
    slog::LevelFilter::new(std::sync::Mutex::new(StderrDrain).fuse(), slog::Level::Warning).fuse()
}

struct StderrDrain;

impl Drain for StderrDrain {
    type Ok = ();
    type Err = std::io::Error;
    fn log(&self, record: &slog::Record, _: &slog::OwnedKVList) -> Result<(), std::io::Error> {
        eprintln!("{} {}", record.level(), record.msg());
        Ok(())
    }
}
