//! An inbox poller with at-least-once delivery, and task handlers that drop rows they have
//! already applied, remembering only a bounded window of recent rows per task.
//!
//! A poll serves up to `batch` unacked rows from the cursor and delivers them in order. When
//! the poll completes it acks them; when it fails after delivering some, nothing is acked
//! and the next poll serves the same rows again. Only rows a poll served can come back, so
//! each task remembers its last `batch` applied rows and no more.

use std::collections::BTreeMap;

/// The rows a task applied most recently, in a ring of fixed capacity.
#[derive(Clone, Debug)]
pub struct Window {
    slots: Vec<Option<usize>>,
    next: usize,
}

impl Window {
    pub fn new(capacity: usize) -> Window {
        Window {
            slots: vec![None; capacity.max(1)],
            next: 0,
        }
    }

    pub fn contains(&self, row: usize) -> bool {
        self.slots.iter().any(|s| *s == Some(row))
    }

    /// Remembers `row`, forgetting the oldest row when the ring is full.
    pub fn remember(&mut self, row: usize) {
        self.slots[self.next] = Some(row);
        self.next = (self.next + 1) % self.slots.len();
    }
}

/// The task handlers: each applies a row once, dropping a row its window remembers.
#[derive(Clone, Debug)]
pub struct Tasks<T: Ord> {
    capacity: usize,
    windows: BTreeMap<T, Window>,
    applied: BTreeMap<usize, u32>,
}

impl<T: Ord + Clone> Tasks<T> {
    pub fn new(capacity: usize) -> Tasks<T> {
        Tasks {
            capacity,
            windows: BTreeMap::new(),
            applied: BTreeMap::new(),
        }
    }

    /// Handles a delivery of `row` to `task`; true when the task applied it.
    pub fn deliver(&mut self, task: &T, row: usize) -> bool {
        let capacity = self.capacity;
        let window = self
            .windows
            .entry(task.clone())
            .or_insert_with(|| Window::new(capacity));
        if window.contains(row) {
            return false;
        }
        window.remember(row);
        *self.applied.entry(row).or_default() += 1;
        true
    }

    /// How many times a task applied `row`.
    pub fn applied(&self, row: usize) -> u32 {
        self.applied.get(&row).copied().unwrap_or(0)
    }
}

/// The inbox and its poller.
#[derive(Clone, Debug)]
pub struct Inbox<T: Ord> {
    batch: usize,
    rows: Vec<T>,
    cursor: usize,
    failures: u32,
    pub tasks: Tasks<T>,
}

impl<T: Ord + Clone> Inbox<T> {
    /// An empty inbox serving `batch` rows a poll, with windows as large as a batch.
    pub fn new(batch: usize) -> Inbox<T> {
        Inbox {
            batch,
            rows: Vec::new(),
            cursor: 0,
            failures: 0,
            tasks: Tasks::new(batch),
        }
    }

    pub fn admit(&mut self, task: T) {
        self.rows.push(task);
    }

    /// The rows a poll serves: up to a batch of unacked rows from the cursor.
    fn served(&self) -> std::ops::Range<usize> {
        self.cursor..(self.cursor + self.batch).min(self.rows.len())
    }

    /// A poll that delivers what it serves and acks it. None when there is nothing to serve.
    pub fn poll(&mut self) -> Option<()> {
        let served = self.served();
        if served.is_empty() {
            return None;
        }
        for row in served.clone() {
            let task = self.rows[row].clone();
            self.tasks.deliver(&task, row);
        }
        self.cursor = served.end;
        Some(())
    }

    /// A poll that delivers the first `k` rows it serves and then fails, acking nothing.
    /// None when it serves fewer than `k` rows.
    pub fn poll_failing_after(&mut self, k: usize) -> Option<()> {
        let served = self.served();
        if k == 0 || served.len() < k {
            return None;
        }
        for row in served.start..served.start + k {
            let task = self.rows[row].clone();
            self.tasks.deliver(&task, row);
        }
        self.failures += 1;
        Some(())
    }

    pub fn rows(&self) -> &[T] {
        &self.rows
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }
}
