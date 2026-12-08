//! A log-structured key-value store: a memtable, a level of flushed runs (L0), one bottom
//! run, and at most one open snapshot. Every write gets a sequence number; a snapshot is
//! the sequence number of the next write, and sees the writes before it.
//!
//! A full memtable flushes into L0 before the next write; a flush into a full L0 first
//! merges L0's oldest run into the bottom. That merge keeps, per key, the newest version
//! and the newest one the snapshot sees, and drops tombstones that hide nothing.

use std::collections::BTreeMap;

/// A write: `None` is a tombstone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: u8,
    pub val: Option<u8>,
    pub seq: u64,
}

/// A sorted run: each key's versions, oldest first.
pub type Run = BTreeMap<u8, Vec<Entry>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NothingToFlush,
    SnapshotOpen,
    NoSnapshot,
}

#[derive(Clone, Debug)]
pub struct Store {
    mem_cap: usize,
    l0_cap: usize,
    mem: Vec<Entry>,
    l0: Vec<Run>,
    bottom: Run,
    snapshot: Option<u64>,
    next_seq: u64,
}

impl Store {
    pub fn new(mem_cap: usize, l0_cap: usize) -> Store {
        Store {
            mem_cap,
            l0_cap,
            mem: vec![],
            l0: vec![],
            bottom: Run::new(),
            snapshot: None,
            next_seq: 0,
        }
    }

    pub fn put(&mut self, key: u8, val: u8) {
        self.write(key, Some(val));
    }

    pub fn delete(&mut self, key: u8) {
        self.write(key, None);
    }

    fn write(&mut self, key: u8, val: Option<u8>) {
        if self.mem.len() >= self.mem_cap {
            self.move_mem();
        }
        self.mem.push(Entry {
            key,
            val,
            seq: self.next_seq,
        });
        self.next_seq += 1;
    }

    pub fn flush(&mut self) -> Result<(), Refusal> {
        if self.mem.is_empty() {
            return Err(Refusal::NothingToFlush);
        }
        self.move_mem();
        Ok(())
    }

    fn move_mem(&mut self) {
        if self.l0.len() >= self.l0_cap {
            let oldest = self.l0.remove(0);
            self.compact(oldest);
        }
        let mut run = Run::new();
        for e in self.mem.drain(..) {
            run.entry(e.key).or_default().push(e);
        }
        self.l0.push(run);
    }

    fn compact(&mut self, run: Run) {
        let mut merged = std::mem::take(&mut self.bottom);
        for (k, vs) in run {
            merged.entry(k).or_default().extend(vs);
        }
        for (k, mut vs) in merged {
            vs.sort_by_key(|e| e.seq);
            let kept = self.keep(&vs);
            if !kept.is_empty() {
                self.bottom.insert(k, kept);
            }
        }
    }

    /// What survives of one key's versions, oldest first, at the bottom.
    fn keep(&self, vs: &[Entry]) -> Vec<Entry> {
        let Some(&newest) = vs.last() else {
            return vec![];
        };
        let live = |e: Entry| if e.val.is_none() { vec![] } else { vec![e] };
        match self.snapshot {
            Some(s) if newest.seq >= s => match vs.iter().rev().find(|e| e.seq < s) {
                Some(&seen) if seen.val.is_some() => vec![seen, newest],
                _ => live(newest),
            },
            _ => live(newest),
        }
    }

    pub fn snapshot(&mut self) -> Result<(), Refusal> {
        if self.snapshot.is_some() {
            return Err(Refusal::SnapshotOpen);
        }
        self.snapshot = Some(self.next_seq);
        Ok(())
    }

    pub fn release(&mut self) -> Result<(), Refusal> {
        self.snapshot.take().map(|_| ()).ok_or(Refusal::NoSnapshot)
    }

    pub fn get(&self, key: u8) -> Option<u8> {
        self.lookup(key, u64::MAX)
    }

    pub fn get_at_snapshot(&self, key: u8) -> Result<Option<u8>, Refusal> {
        let s = self.snapshot.ok_or(Refusal::NoSnapshot)?;
        Ok(self.lookup(key, s))
    }

    /// The newest version of `key` written before `before`: memtable, then L0 newest run
    /// first, then the bottom.
    fn lookup(&self, key: u8, before: u64) -> Option<u8> {
        let visible = |e: &&Entry| e.key == key && e.seq < before;
        if let Some(e) = self.mem.iter().rev().find(visible) {
            return e.val;
        }
        for run in self.l0.iter().rev() {
            if let Some(e) = run.get(&key).and_then(|vs| vs.iter().rev().find(visible)) {
                return e.val;
            }
        }
        self.bottom
            .get(&key)
            .and_then(|vs| vs.iter().rev().find(visible))
            .and_then(|e| e.val)
    }

    /// Whether a version was written before the open snapshot.
    pub fn pinned(&self, e: &Entry) -> bool {
        self.snapshot.is_some_and(|s| e.seq < s)
    }

    pub fn mem(&self) -> &[Entry] {
        &self.mem
    }

    pub fn l0(&self) -> &[Run] {
        &self.l0
    }

    pub fn bottom(&self) -> &Run {
        &self.bottom
    }

    pub fn has_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }
}
