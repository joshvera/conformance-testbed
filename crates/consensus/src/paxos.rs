//! Single-decree Paxos without explicit leaders or learners (Lamport), as in Spock's
//! `specs/paxos.spock`: acceptors vote in numbered ballots, and a value is chosen once a
//! quorum votes for it in one ballot.
//!
//! `-1` stands for "no ballot", as in the spec.

use std::collections::BTreeSet;

pub type Ballot = i64;

/// A ballot an acceptor joined or voted in, or `NONE`.
pub const NONE: Ballot = -1;

/// Phase 1b: an acceptor's promise in ballot `bal`, with its last vote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Promise<A, V> {
    pub acc: A,
    pub bal: Ballot,
    pub mbal: Ballot,
    pub mval: Option<V>,
}

/// Phase 2a: a proposal of `val` in ballot `bal`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Accept<V> {
    pub bal: Ballot,
    pub val: V,
}

/// Phase 2b: an acceptor's vote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Accepted<A, V> {
    pub acc: A,
    pub bal: Ballot,
    pub val: V,
}

#[derive(Clone, Debug)]
pub struct Acceptor<A, V> {
    pub id: A,
    max_bal: Ballot,
    max_vbal: Ballot,
    max_val: Option<V>,
}

impl<A: Clone, V: Clone> Acceptor<A, V> {
    pub fn new(id: A) -> Self {
        Acceptor {
            id,
            max_bal: NONE,
            max_vbal: NONE,
            max_val: None,
        }
    }

    /// The highest ballot this acceptor joined.
    pub fn max_bal(&self) -> Ballot {
        self.max_bal
    }

    /// The ballot of this acceptor's last vote, or `NONE`.
    pub fn max_vbal(&self) -> Ballot {
        self.max_vbal
    }

    /// The value of this acceptor's last vote.
    pub fn max_val(&self) -> Option<&V> {
        self.max_val.as_ref()
    }

    /// Phase 1b: join ballot `bal` if it is higher than any joined, promising with the last
    /// vote. `None` refuses.
    pub fn on_prepare(&mut self, bal: Ballot) -> Option<Promise<A, V>> {
        if bal <= self.max_bal {
            return None;
        }
        self.max_bal = bal;
        Some(Promise {
            acc: self.id.clone(),
            bal,
            mbal: self.max_vbal,
            mval: self.max_val.clone(),
        })
    }

    /// Phase 2b: vote for `accept` unless a higher ballot was joined. `None` refuses.
    pub fn on_accept(&mut self, accept: &Accept<V>) -> Option<Accepted<A, V>> {
        if accept.bal < self.max_bal {
            return None;
        }
        self.max_bal = accept.bal;
        self.max_vbal = accept.bal;
        self.max_val = Some(accept.val.clone());
        Some(Accepted {
            acc: self.id.clone(),
            bal: accept.bal,
            val: accept.val.clone(),
        })
    }
}

/// Every majority of `acceptors`: any two share an acceptor.
pub fn majorities<A: Ord + Clone>(acceptors: &[A]) -> Vec<BTreeSet<A>> {
    let n = acceptors.len();
    (0u32..1 << n)
        .filter(|bits| (bits.count_ones() as usize) * 2 > n)
        .map(|bits| {
            (0..n)
                .filter(|i| bits & (1 << i) != 0)
                .map(|i| acceptors[i].clone())
                .collect()
        })
        .collect()
}

/// The leaders of all ballots: a ballot's leader proposes at most once.
#[derive(Clone, Debug)]
pub struct Proposer<A> {
    quorums: Vec<BTreeSet<A>>,
    proposed: BTreeSet<Ballot>,
}

impl<A: Ord + Clone> Proposer<A> {
    pub fn new(quorums: Vec<BTreeSet<A>>) -> Self {
        Proposer {
            quorums,
            proposed: BTreeSet::new(),
        }
    }

    /// Phase 2a: with promises in ballot `bal` from every acceptor of some quorum, propose
    /// `val` if none of them voted, or if `val` is the vote in the highest ballot any of
    /// them voted in. `None` when the ballot already has a proposal or no quorum allows it.
    pub fn propose<V: Clone + PartialEq>(
        &mut self,
        bal: Ballot,
        val: &V,
        promises: &BTreeSet<Promise<A, V>>,
    ) -> Option<Accept<V>> {
        if self.proposed.contains(&bal) {
            return None;
        }
        let allowed = self.quorums.iter().any(|q| {
            let q1b: Vec<_> = promises
                .iter()
                .filter(|m| q.contains(&m.acc) && m.bal == bal)
                .collect();
            if !q.iter().all(|a| q1b.iter().any(|m| &m.acc == a)) {
                return false;
            }
            let voted: Vec<_> = q1b.iter().filter(|m| m.mbal >= 0).collect();
            match voted.iter().map(|m| m.mbal).max() {
                None => true,
                Some(top) => voted
                    .iter()
                    .any(|m| m.mbal == top && m.mval.as_ref() == Some(val)),
            }
        });
        if !allowed {
            return None;
        }
        self.proposed.insert(bal);
        Some(Accept {
            bal,
            val: val.clone(),
        })
    }
}
