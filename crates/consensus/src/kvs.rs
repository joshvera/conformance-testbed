//! A key-value store with snapshot isolation: each transaction reads and writes a private
//! snapshot, and committing installs its writes unless another transaction committed a write
//! to one of the same keys after the snapshot was taken (first committer wins). Conflicts are
//! found by per-key commit versions.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxError {
    NotOpen,
    AlreadyOpen,
    Exists,
    Missing,
    Unchanged,
    Conflict,
}

#[derive(Clone, Debug)]
struct Tx<K, V> {
    /// The store as it was at open, with this transaction's writes applied.
    view: BTreeMap<K, V>,
    /// Each key's commit version at open.
    seen: BTreeMap<K, u64>,
    writes: BTreeSet<K>,
}

#[derive(Clone, Debug)]
pub struct Store<K: Ord, V, T: Ord> {
    data: BTreeMap<K, V>,
    /// How many commits wrote each key.
    versions: BTreeMap<K, u64>,
    open: BTreeMap<T, Tx<K, V>>,
}

impl<K: Ord + Clone, V: Clone + PartialEq, T: Ord + Clone> Default for Store<K, V, T> {
    fn default() -> Self {
        Store {
            data: BTreeMap::new(),
            versions: BTreeMap::new(),
            open: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq, T: Ord + Clone> Store<K, V, T> {
    pub fn begin(&mut self, t: T) -> Result<(), TxError> {
        if self.open.contains_key(&t) {
            return Err(TxError::AlreadyOpen);
        }
        let tx = Tx {
            view: self.data.clone(),
            seen: self.versions.clone(),
            writes: BTreeSet::new(),
        };
        self.open.insert(t, tx);
        Ok(())
    }

    fn tx(&mut self, t: &T) -> Result<&mut Tx<K, V>, TxError> {
        self.open.get_mut(t).ok_or(TxError::NotOpen)
    }

    /// Adds `k`, which must be absent from the transaction's view.
    pub fn insert(&mut self, t: &T, k: K, v: V) -> Result<(), TxError> {
        let tx = self.tx(t)?;
        if tx.view.contains_key(&k) {
            return Err(TxError::Exists);
        }
        tx.view.insert(k.clone(), v);
        tx.writes.insert(k);
        Ok(())
    }

    /// Changes `k` to a different value; `k` must be present.
    pub fn update(&mut self, t: &T, k: K, v: V) -> Result<(), TxError> {
        let tx = self.tx(t)?;
        match tx.view.get(&k) {
            None => return Err(TxError::Missing),
            Some(old) if *old == v => return Err(TxError::Unchanged),
            Some(_) => {}
        }
        tx.view.insert(k.clone(), v);
        tx.writes.insert(k);
        Ok(())
    }

    pub fn delete(&mut self, t: &T, k: K) -> Result<(), TxError> {
        let tx = self.tx(t)?;
        if tx.view.remove(&k).is_none() {
            return Err(TxError::Missing);
        }
        tx.writes.insert(k);
        Ok(())
    }

    pub fn rollback(&mut self, t: &T) -> Result<(), TxError> {
        self.open.remove(t).map(|_| ()).ok_or(TxError::NotOpen)
    }

    /// Keys `t` wrote that another transaction committed since `t` opened.
    fn conflicts(&self, tx: &Tx<K, V>) -> bool {
        tx.writes.iter().any(|k| self.version(k) > tx.seen.get(k).copied().unwrap_or(0))
    }

    fn version(&self, k: &K) -> u64 {
        self.versions.get(k).copied().unwrap_or(0)
    }

    /// Commits `t`'s writes; on a conflict the transaction stays open.
    pub fn commit(&mut self, t: &T) -> Result<(), TxError> {
        let tx = self.open.get(t).ok_or(TxError::NotOpen)?;
        if self.conflicts(tx) {
            return Err(TxError::Conflict);
        }
        let tx = self.open.remove(t).unwrap();
        for k in &tx.writes {
            match tx.view.get(k) {
                Some(v) => self.data.insert(k.clone(), v.clone()),
                None => self.data.remove(k),
            };
            *self.versions.entry(k.clone()).or_default() += 1;
        }
        Ok(())
    }

    pub fn get(&self, k: &K) -> Option<&V> {
        self.data.get(k)
    }

    pub fn is_open(&self, t: &T) -> bool {
        self.open.contains_key(t)
    }

    /// `t`'s view of `k`, if open.
    pub fn read(&self, t: &T, k: &K) -> Option<Option<&V>> {
        self.open.get(t).map(|tx| tx.view.get(k))
    }

    pub fn written(&self, t: &T) -> BTreeSet<K> {
        self.open.get(t).map(|tx| tx.writes.clone()).unwrap_or_default()
    }

    /// Keys another transaction committed since `t` opened.
    pub fn missed(&self, t: &T) -> BTreeSet<K> {
        let Some(tx) = self.open.get(t) else {
            return BTreeSet::new();
        };
        self.versions
            .keys()
            .filter(|k| self.version(k) > tx.seen.get(*k).copied().unwrap_or(0))
            .cloned()
            .collect()
    }
}
