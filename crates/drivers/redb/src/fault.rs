//! Seeded faults at the effect boundary (`REDB_FAULT`): each makes the disk under redb, or
//! redb's own calls to it, do something a correct `Disk` handler or a correct redb would not.
//! A fault that changes redb's calls stands for a bug in redb's commit protocol; one that
//! changes what the disk does with the calls stands for a storage stack that lies. The model
//! must reject some walk under each, through the operations a line records or the state the
//! database shows after a power loss.

use crate::disk::{
    GOD_BYTE, HEADER_LEN, PRIMARY_BIT, RECOVERY_REQUIRED, SLOT_SIZE, SLOT0, TWO_PHASE_COMMIT,
};

/// One seeded fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    // The disk lies about syncs.
    /// `sync_data` reports success and makes nothing durable.
    SyncNoop,
    /// A sync makes only header writes durable.
    SyncHeaderOnly,
    /// A sync makes only data writes durable.
    SyncDataOnly,
    /// A sync leaves the last write before it pending.
    SyncDropsLast,
    // The disk loses or misplaces writes.
    /// Every seventh data write is dropped.
    WriteLost,
    /// Every fifth data write lands one page further on.
    PageMisdirect,
    /// Reads return the synced bytes, not the latest writes.
    ReadStale,
    /// `set_len` up does nothing (writes past the end still extend the file).
    GrowIgnored,
    /// `set_len` down does nothing.
    TrimIgnored,
    /// `len` reports one page more than the file holds.
    LenLies,
    // redb's header writes go wrong.
    /// The two-phase flag is always written clear.
    HeaderNoTwoPhase,
    /// The two-phase flag is always written set.
    HeaderForceTwoPhase,
    /// The primary bit is never changed from the header before.
    HeaderKeepPrimary,
    /// The recovery flag is always written clear.
    HeaderNoRecovery,
    /// The two commit slots are written in each other's place.
    HeaderSwapSlots,
    /// A header write that changes only the flags or the primary bit is skipped.
    HeaderSkipFlip,
    /// A header write keeps the secondary slot of the header before.
    HeaderStaleSlot,
    /// Every header is written twice.
    HeaderTwice,
    // redb's ordering goes wrong.
    /// Data writes reach the disk after the sync that should cover them.
    PagesAfterSync,
    /// The first sync of each action is skipped.
    FirstSyncSkipped,
    /// The sync after growing the file is skipped.
    GrowSyncSkipped,
    /// An extra sync before each action's first call.
    ExtraSync,
}

impl Fault {
    pub const ALL: [Fault; 22] = [
        Fault::SyncNoop,
        Fault::SyncHeaderOnly,
        Fault::SyncDataOnly,
        Fault::SyncDropsLast,
        Fault::WriteLost,
        Fault::PageMisdirect,
        Fault::ReadStale,
        Fault::GrowIgnored,
        Fault::TrimIgnored,
        Fault::LenLies,
        Fault::HeaderNoTwoPhase,
        Fault::HeaderForceTwoPhase,
        Fault::HeaderKeepPrimary,
        Fault::HeaderNoRecovery,
        Fault::HeaderSwapSlots,
        Fault::HeaderSkipFlip,
        Fault::HeaderStaleSlot,
        Fault::HeaderTwice,
        Fault::PagesAfterSync,
        Fault::FirstSyncSkipped,
        Fault::GrowSyncSkipped,
        Fault::ExtraSync,
    ];

    /// The name `REDB_FAULT` takes.
    pub fn name(self) -> &'static str {
        match self {
            Fault::SyncNoop => "sync_noop",
            Fault::SyncHeaderOnly => "sync_header_only",
            Fault::SyncDataOnly => "sync_data_only",
            Fault::SyncDropsLast => "sync_drops_last",
            Fault::WriteLost => "write_lost",
            Fault::PageMisdirect => "page_misdirect",
            Fault::ReadStale => "read_stale",
            Fault::GrowIgnored => "grow_ignored",
            Fault::TrimIgnored => "trim_ignored",
            Fault::LenLies => "len_lies",
            Fault::HeaderNoTwoPhase => "header_no_two_phase",
            Fault::HeaderForceTwoPhase => "header_force_two_phase",
            Fault::HeaderKeepPrimary => "header_keep_primary",
            Fault::HeaderNoRecovery => "header_no_recovery",
            Fault::HeaderSwapSlots => "header_swap_slots",
            Fault::HeaderSkipFlip => "header_skip_flip",
            Fault::HeaderStaleSlot => "header_stale_slot",
            Fault::HeaderTwice => "header_twice",
            Fault::PagesAfterSync => "pages_after_sync",
            Fault::FirstSyncSkipped => "first_sync_skipped",
            Fault::GrowSyncSkipped => "grow_sync_skipped",
            Fault::ExtraSync => "extra_sync",
        }
    }

    pub fn parse(name: &str) -> Option<Fault> {
        Fault::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The fault `REDB_FAULT` names. An unknown name is a setup error.
    pub fn from_env() -> Option<Fault> {
        let name = std::env::var("REDB_FAULT").ok().filter(|f| !f.is_empty())?;
        Some(Fault::parse(&name).unwrap_or_else(|| panic!("REDB_FAULT: no fault is named {name}")))
    }
}

impl Fault {
    /// What a header write of `data` becomes under this fault, `prev` the header before it,
    /// or `None` if it is skipped.
    pub(crate) fn header(self, data: &[u8], prev: Option<&[u8]>) -> Option<Vec<u8>> {
        let mut h = data.to_vec();
        if h.len() < HEADER_LEN {
            return Some(h);
        }
        let slots = SLOT0..HEADER_LEN;
        match self {
            Fault::HeaderNoTwoPhase => h[GOD_BYTE] &= !TWO_PHASE_COMMIT,
            Fault::HeaderForceTwoPhase => h[GOD_BYTE] |= TWO_PHASE_COMMIT,
            Fault::HeaderNoRecovery => h[GOD_BYTE] &= !RECOVERY_REQUIRED,
            Fault::HeaderKeepPrimary => {
                if let Some(p) = prev {
                    h[GOD_BYTE] = (h[GOD_BYTE] & !PRIMARY_BIT) | (p[GOD_BYTE] & PRIMARY_BIT);
                }
            }
            Fault::HeaderSwapSlots => {
                let (a, b) = h[slots].split_at_mut(SLOT_SIZE);
                a.swap_with_slice(b);
            }
            Fault::HeaderSkipFlip => {
                if prev.is_some_and(|p| {
                    p[slots.clone()] == h[slots] && p[..HEADER_LEN] != h[..HEADER_LEN]
                }) {
                    return None;
                }
            }
            Fault::HeaderStaleSlot => {
                if let Some(p) = prev {
                    let secondary = SLOT0 + usize::from(h[GOD_BYTE] & PRIMARY_BIT == 0) * SLOT_SIZE;
                    h[secondary..secondary + SLOT_SIZE]
                        .copy_from_slice(&p[secondary..secondary + SLOT_SIZE]);
                }
            }
            _ => {}
        }
        Some(h)
    }
}

#[cfg(test)]
mod tests {
    use super::Fault;

    #[test]
    fn names_are_distinct_and_parse_back() {
        for f in Fault::ALL {
            assert_eq!(Fault::parse(f.name()), Some(f));
        }
        let mut names: Vec<_> = Fault::ALL.iter().map(|f| f.name()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Fault::ALL.len());
    }
}
