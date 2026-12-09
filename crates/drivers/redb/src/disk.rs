//! The `StorageBackend` the driver gives redb: an in-memory file that records every call as the
//! model's `io` operation and can lose power at a chosen operation.
//!
//! Classification (the model's `W`): `set_len` up is `Grow`, down is `Trim`; a write at offset
//! 0 is a header write (`Header`, parsed into the model's `Hdr`, transaction ids mapped to
//! versions); a run of other writes is one `Pages` of the action's version; `sync_data` is
//! `Sync`. Reads are not operations.
//!
//! Power loss: the operation at index `at` of the current action and every later one is cut.
//! At the cut the disk keeps its synced bytes plus a subset of the operations since the last
//! sync, chosen by the action's seed, each whole or not at all; everything after the cut still
//! reaches the in-memory file redb reads (it keeps running) but not the image that survives.

#[cfg(feature = "v4")]
use redb4 as redb;
#[cfg(feature = "v5")]
use redb5 as redb;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::fault::Fault;
use crate::generated::{Hdr, Img, W};

#[cfg(feature = "v4")]
pub type BackendError = std::io::Error;
#[cfg(feature = "v5")]
pub type BackendError = redb::BackendError;

/// redb's header layout (src/tree_store/page_store/header.rs at 5f36b26).
pub(crate) const GOD_BYTE: usize = 9;
pub(crate) const PRIMARY_BIT: u8 = 1;
pub(crate) const RECOVERY_REQUIRED: u8 = 2;
pub(crate) const TWO_PHASE_COMMIT: u8 = 4;
pub(crate) const SLOT0: usize = 64;
pub(crate) const SLOT_SIZE: usize = 128;
const SLOT_TXN: usize = 104;
pub const HEADER_LEN: usize = SLOT0 + 2 * SLOT_SIZE;

/// The raw calls one classified operation made.
#[derive(Clone, Debug)]
enum Raw {
    Write(u64, Vec<u8>),
    SetLen(u64),
}

/// One `io` operation of the current action.
#[derive(Clone, Debug)]
pub struct Op {
    pub w: W,
    raw: Vec<Raw>,
    /// At or after the power loss.
    pub cut: bool,
}

#[derive(Debug, Default)]
struct Inner {
    /// What redb reads: every write lands here, cut or not.
    live: Vec<u8>,
    /// The bytes that survive a power loss: synced, or kept at the cut.
    durable: Vec<u8>,
    /// The model's view of `durable`.
    durable_img: Option<Img>,
    /// Operations since the last sync, not yet durable (they may span actions).
    pending: Vec<Op>,
    ops: Vec<Op>,
    /// The index of the first operation cut, for this action.
    at: Option<usize>,
    /// The image the power loss left, once it happened.
    lost: Option<(Vec<u8>, Img)>,
    /// Seed for the subset kept at the cut.
    seed: u64,
    /// redb transaction id -> model version.
    versions: Versions,
    /// The version a transaction id first seen in this action stands for, and the version of
    /// this action's data pages.
    fresh: Option<i64>,
    /// The last header written (what redb's later header writes are compared against).
    header: Option<Vec<u8>>,
    /// Whether this action named its fresh version (a header slot or a run of pages).
    used: bool,
    /// Calls after the action ended (Database::drop of a lost database) go nowhere.
    detached: bool,
    /// The seeded fault, if any.
    fault: Option<Fault>,
    /// Data writes so far, for the faults that hit every k-th one.
    data_writes: u64,
    /// Data writes held back until the next sync (`PagesAfterSync`).
    deferred: Vec<(u64, Vec<u8>)>,
    /// Whether this action has synced yet (`FirstSyncSkipped`).
    synced: bool,
    error: Option<String>,
}

/// What an action did at the disk.
pub struct Ended {
    pub ops: Vec<Op>,
    /// The bytes and the model's image a power loss left, if the power was lost.
    pub lost: Option<(Vec<u8>, Img)>,
    /// A call the driver could not classify.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Disk(Arc<Mutex<Inner>>);

impl Disk {
    /// A disk holding `bytes`, all of them durable, whose header the model reads as `img`.
    pub fn new(bytes: Vec<u8>, img: Img, versions: Versions, fault: Option<Fault>) -> Disk {
        Disk(Arc::new(Mutex::new(Inner {
            header: (bytes.len() >= HEADER_LEN).then(|| bytes[..HEADER_LEN].to_vec()),
            live: bytes.clone(),
            durable: bytes,
            durable_img: Some(img),
            versions,
            fault,
            ..Inner::default()
        })))
    }

    /// Starts an action: its operations are recorded from here, cut from index `at`.
    pub fn begin(&self, at: i64, seed: u64, fresh: Option<i64>) {
        let mut d = self.0.lock().unwrap();
        d.ops.clear();
        d.at = usize::try_from(at).ok();
        d.seed = seed;
        d.fresh = fresh;
        d.used = false;
        d.detached = false;
        d.synced = false;
        if d.fault(Fault::ExtraSync) {
            d.record(W::Sync, vec![]);
        }
    }

    /// Ends an action: its operations, and the image if the power was lost.
    pub fn end(&self) -> Ended {
        let mut d = self.0.lock().unwrap();
        d.detached = true;
        Ended {
            ops: d.ops.clone(),
            lost: d.lost.take(),
            error: d.error.take(),
        }
    }

    /// Takes everything written so far as synced, the model's view of it `img`, and seeds
    /// `fault` from here on.
    pub fn settle(&self, img: Img, fault: Option<Fault>) {
        let mut d = self.0.lock().unwrap();
        d.fault = fault;
        d.durable = d.live.clone();
        d.durable_img = Some(img);
        d.pending.clear();
        d.ops.clear();
    }

    /// Whether the action named its fresh version.
    pub fn used(&self) -> bool {
        self.0.lock().unwrap().used
    }

    pub fn versions(&self) -> Versions {
        self.0.lock().unwrap().versions.clone()
    }

    /// Frees the buffers of a disk the driver is done with.
    pub fn release(&self) {
        let mut d = self.0.lock().unwrap();
        d.live = vec![];
        d.durable = vec![];
        d.ops.clear();
    }
}

/// redb commit slots (transaction id, roots, checksum) -> model version.
pub type Versions = BTreeMap<Vec<u8>, i64>;

/// The model's header of redb's 320-byte header `data`, its slots named by version, and
/// whether it named `fresh`. A slot whose bytes differ from the same slot of `prev` (the header
/// the file held) is a new commit, named `fresh`; an unchanged one keeps its name. Slots are
/// named by their bytes, not their transaction id: an open reuses the id of a secondary it
/// discards. A new commit can even repeat a slot byte for byte (an open's repair commit from
/// the version an earlier, interrupted open repaired); when it overwrites that very slot, it
/// keeps the name, as the model's `base` says.
pub fn parse_header(
    data: &[u8],
    prev: Option<&[u8]>,
    versions: &mut Versions,
    fresh: Option<i64>,
) -> Result<(Hdr, bool), String> {
    if data.len() < HEADER_LEN {
        return Err(format!("short header write ({} bytes)", data.len()));
    }
    let god = data[GOD_BYTE];
    let mut used = false;
    let mut slot = |i: usize| -> Result<i64, String> {
        let range = SLOT0 + i * SLOT_SIZE..SLOT0 + (i + 1) * SLOT_SIZE;
        let t = u64::from_le_bytes(
            data[range.start + SLOT_TXN..range.start + SLOT_TXN + 8]
                .try_into()
                .unwrap(),
        );
        if t == 0 {
            return Ok(0);
        }
        let bytes = data[range.clone()].to_vec();
        let changed =
            prev.is_some_and(|p| p.len() < HEADER_LEN || p[range.clone()] != data[range.clone()]);
        match (versions.get(&bytes), changed, fresh) {
            (Some(v), false, _) => Ok(*v),
            (_, _, Some(v)) => {
                versions.insert(bytes, v);
                used = true;
                Ok(v)
            }
            (_, _, None) => Err(format!("transaction {t} in a header names no version")),
        }
    };
    let (s0, s1) = (slot(0)?, slot(1)?);
    let h = Hdr {
        primary: i64::from(god & PRIMARY_BIT != 0),
        s0,
        s1,
        two_phase: god & TWO_PHASE_COMMIT != 0,
        recovery: god & RECOVERY_REQUIRED != 0,
    };
    Ok((h, used))
}

/// Applies a classified operation to a model image.
fn apply_img(img: &mut Img, w: &W) {
    match w {
        W::Header(h) => img.hdr = (**h).clone(),
        W::Pages(c) => {
            img.pages.insert(*c);
        }
        _ => {}
    }
}

fn apply_raw(bytes: &mut Vec<u8>, r: &Raw) {
    match r {
        Raw::Write(off, data) => {
            let o = *off as usize;
            if bytes.len() < o + data.len() {
                bytes.resize(o + data.len(), 0);
            }
            bytes[o..o + data.len()].copy_from_slice(data);
        }
        Raw::SetLen(n) => bytes.resize(*n as usize, 0),
    }
}

/// splitmix64, for the subset kept at a cut.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl Inner {
    fn fault(&self, f: Fault) -> bool {
        self.fault == Some(f)
    }

    /// Records the next classified operation; cuts the power when it is the one at `at`.
    fn record(&mut self, w: W, raw: Vec<Raw>) {
        let idx = self.ops.len();
        if self.lost.is_none() && self.at == Some(idx) {
            self.cut();
        }
        let cut = self.lost.is_some();
        self.ops.push(Op {
            w: w.clone(),
            raw,
            cut,
        });
        if cut {
            return;
        }
        match w {
            W::Sync => self.sync(),
            W::Grow | W::Trim | W::Header(_) | W::Pages(_) => {
                self.pending.push(self.ops[idx].clone())
            }
        }
    }

    /// Makes every pending operation durable (all but some, under a fault that lies).
    fn sync(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        let last = pending.len().saturating_sub(1);
        let (kept, pending): (Vec<_>, Vec<_>) =
            pending
                .into_iter()
                .enumerate()
                .partition(|(k, op)| match self.fault {
                    Some(Fault::SyncNoop) => true,
                    Some(Fault::SyncHeaderOnly) => !matches!(op.w, W::Header(_)),
                    Some(Fault::SyncDataOnly) => !matches!(op.w, W::Pages(_)),
                    Some(Fault::SyncDropsLast) => *k == last,
                    _ => false,
                });
        self.pending = kept.into_iter().map(|(_, op)| op).collect();
        for (_, op) in pending {
            for r in &op.raw {
                apply_raw(&mut self.durable, r);
            }
            if let Some(img) = self.durable_img.as_mut() {
                apply_img(img, &op.w);
            }
        }
    }

    /// The power goes: keep a seeded subset of the pending operations.
    fn cut(&mut self) {
        let mut bytes = self.durable.clone();
        let mut img = self.durable_img.clone().expect("a durable image");
        let pending = std::mem::take(&mut self.pending);
        for (k, op) in pending.iter().enumerate() {
            if mix(self.seed ^ (k as u64).wrapping_mul(0x1000_0000_01B3)) & 1 == 0 {
                continue;
            }
            for r in &op.raw {
                apply_raw(&mut bytes, r);
            }
            apply_img(&mut img, &op.w);
        }
        self.lost = Some((bytes, img));
    }

    /// Adds a data write to the current `Pages` run, or starts one.
    fn data(&mut self, off: u64, data: &[u8]) {
        if let Some(last) = self.ops.last_mut()
            && matches!(last.w, W::Pages(_))
        {
            last.raw.push(Raw::Write(off, data.to_vec()));
            // A run before the cut is the last pending operation: it grows there too.
            if !last.cut {
                let p = self
                    .pending
                    .last_mut()
                    .expect("a run before the cut is pending");
                p.raw.push(Raw::Write(off, data.to_vec()));
            }
            return;
        }
        let Some(v) = self.fresh else {
            let ops: Vec<&W> = self.ops.iter().map(|o| &o.w).collect();
            self.error = Some(format!(
                "a data write at {off} ({} bytes) in an action with no version, after {ops:?}",
                data.len()
            ));
            return;
        };
        self.used = true;
        self.record(W::Pages(v), vec![Raw::Write(off, data.to_vec())]);
    }
}

impl Inner {
    fn header_write(&mut self, data: &[u8]) {
        let fresh = self.fresh;
        let mut versions = std::mem::take(&mut self.versions);
        let prev = self.header.take();
        let parsed = parse_header(data, prev.as_deref(), &mut versions, fresh);
        self.versions = versions;
        self.header = Some(data.to_vec());
        match parsed {
            Ok((h, used)) => {
                self.used |= used;
                let times = if self.fault(Fault::HeaderTwice) { 2 } else { 1 };
                for _ in 0..times {
                    self.record(
                        W::Header(Box::new(h.clone())),
                        vec![Raw::Write(0, data.to_vec())],
                    );
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn write_live(&mut self, offset: u64, data: &[u8]) {
        let o = offset as usize;
        if self.live.len() < o + data.len() {
            self.live.resize(o + data.len(), 0);
        }
        self.live[o..o + data.len()].copy_from_slice(data);
    }
}

impl redb::StorageBackend for Disk {
    fn len(&self) -> Result<u64, BackendError> {
        let d = self.0.lock().unwrap();
        let extra = if d.fault(Fault::LenLies) { 4096 } else { 0 };
        Ok(d.live.len() as u64 + extra)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), BackendError> {
        let d = self.0.lock().unwrap();
        let o = offset as usize;
        let from = if d.fault(Fault::ReadStale) && o + out.len() <= d.durable.len() {
            &d.durable
        } else {
            &d.live
        };
        if o + out.len() > from.len() {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        out.copy_from_slice(&from[o..o + out.len()]);
        Ok(())
    }

    fn set_len(&self, len: u64) -> Result<(), BackendError> {
        let mut d = self.0.lock().unwrap();
        let old = d.live.len() as u64;
        if (d.fault(Fault::GrowIgnored) && len > old) || (d.fault(Fault::TrimIgnored) && len < old)
        {
            return Ok(());
        }
        d.live.resize(len as usize, 0);
        if d.detached || len == old {
            return Ok(());
        }
        let w = if len > old { W::Grow } else { W::Trim };
        d.record(w, vec![Raw::SetLen(len)]);
        Ok(())
    }

    fn sync_data(&self) -> Result<(), BackendError> {
        let mut d = self.0.lock().unwrap();
        if d.detached {
            return Ok(());
        }
        let first = !d.synced;
        d.synced = true;
        if (d.fault(Fault::FirstSyncSkipped) && first)
            || (d.fault(Fault::GrowSyncSkipped)
                && matches!(d.ops.last().map(|o| &o.w), Some(W::Grow)))
        {
            return Ok(());
        }
        d.record(W::Sync, vec![]);
        for (off, data) in std::mem::take(&mut d.deferred) {
            d.data(off, &data);
        }
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), BackendError> {
        let mut d = self.0.lock().unwrap();
        if d.detached {
            d.write_live(offset, data);
            return Ok(());
        }
        if offset == 0 {
            let prev = d.header.as_deref().filter(|p| p.len() >= HEADER_LEN);
            let Some(h) = (match d.fault {
                Some(f) => f.header(data, prev),
                None => Some(data.to_vec()),
            }) else {
                return Ok(());
            };
            d.write_live(0, &h);
            d.header_write(&h);
            return Ok(());
        }
        d.data_writes += 1;
        let k = d.data_writes;
        if d.fault(Fault::WriteLost) && k.is_multiple_of(7) {
            return Ok(());
        }
        let offset = if d.fault(Fault::PageMisdirect) && k.is_multiple_of(5) {
            offset + 4096
        } else {
            offset
        };
        d.write_live(offset, data);
        if d.fault(Fault::PagesAfterSync) {
            d.deferred.push((offset, data.to_vec()));
        } else {
            d.data(offset, data);
        }
        Ok(())
    }
}
