//! A client's requests to a server over a lossy network, on a virtual clock
//! (`specs/relay/relay.spock`).
//!
//! The client sends a request and arms a timer. The network loses one message in three and
//! delivers the rest after [`LATENCY`] ticks. The server answers each request it receives. When
//! a request's timer fires with no reply, the client retransmits it and arms the timer again,
//! at most [`MOST_TRIES`] times; when the last timer fires too, the client gives up and the
//! request stays pending.
//!
//! Nothing runs by itself: [`Relay::step`] runs the system until it takes a step a client
//! sees (a reply or a retransmission) and says which, or returns `None` when nothing is in
//! flight, nothing is in the server's inbox and no timer is armed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::luck::Luck;

/// A request, by number.
pub type Req = u8;

/// How long a message is in flight, in ticks.
pub const LATENCY: u64 = 1;

/// How long the client waits for a reply before it retransmits or gives up, in ticks.
pub const TIMEOUT: u64 = 10;

/// How many times the client retransmits a request before it gives up.
pub const MOST_TRIES: u8 = 2;

/// A step of the system's that the client sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Replied(Req),
    Retransmitted(Req),
}

#[derive(Clone, Debug, Default)]
struct Client {
    pending: BTreeSet<Req>,
    done: BTreeSet<Req>,
    /// How many times each request was retransmitted, where it was.
    tries: BTreeMap<Req, u8>,
    /// When each pending request's timer fires.
    timers: BTreeMap<Req, u64>,
}

#[derive(Clone, Debug, Default)]
struct Server {
    inbox: VecDeque<Req>,
}

#[derive(Clone, Debug)]
pub struct Relay {
    clock: u64,
    client: Client,
    server: Server,
    /// Messages in flight: when each arrives, and its request.
    net: Vec<(u64, Req)>,
    luck: Luck,
}

impl Relay {
    /// A client and server with nothing sent, whose network loses messages as `seed` decides.
    pub fn new(seed: u64) -> Relay {
        Relay {
            clock: 0,
            client: Client::default(),
            server: Server::default(),
            net: Vec::new(),
            luck: Luck::new(seed),
        }
    }

    /// Sends request `k`, unless the client has sent it before.
    pub fn send(&mut self, k: Req) -> bool {
        if self.client.pending.contains(&k) || self.client.done.contains(&k) {
            return false;
        }
        self.client.pending.insert(k);
        self.transmit(k);
        self.client.timers.insert(k, self.clock + TIMEOUT);
        true
    }

    fn transmit(&mut self, k: Req) {
        if self.luck.one_in(3) {
            return;
        }
        self.net.push((self.clock + LATENCY, k));
    }

    /// Runs the system until a step the client sees, or `None` when it has nothing to do.
    pub fn step(&mut self) -> Option<Event> {
        loop {
            if let Some(k) = self.server.inbox.pop_front() {
                if let Some(event) = self.reply(k) {
                    return Some(event);
                }
                continue;
            }
            let arrival = self.net.iter().map(|&(at, _)| at).min();
            let timer = self.client.timers.values().copied().min();
            match (arrival, timer) {
                (None, None) => return None,
                (Some(at), timer) if timer.is_none_or(|t| at <= t) => self.deliver(at),
                (_, Some(at)) => {
                    if let Some(event) = self.fire(at) {
                        return Some(event);
                    }
                }
                (Some(_), None) => unreachable!("matched above"),
            }
        }
    }

    /// The first message to arrive at `at` reaches the server.
    fn deliver(&mut self, at: u64) {
        self.clock = self.clock.max(at);
        let i = self.net.iter().position(|&(t, _)| t == at).expect("a message arrives at `at`");
        let (_, k) = self.net.remove(i);
        self.server.inbox.push_back(k);
    }

    /// The server answers `k`; the client takes the reply if it still waits for one.
    fn reply(&mut self, k: Req) -> Option<Event> {
        if !self.client.pending.remove(&k) {
            return None;
        }
        self.client.done.insert(k);
        self.client.timers.remove(&k);
        Some(Event::Replied(k))
    }

    /// The first timer due at `at` fires: the client retransmits its request, at most
    /// [`MOST_TRIES`] times, then gives up on it.
    fn fire(&mut self, at: u64) -> Option<Event> {
        self.clock = self.clock.max(at);
        let (&k, _) = self.client.timers.iter().find(|&(_, &t)| t == at).expect("a timer at `at`");
        self.client.timers.remove(&k);
        let tries = self.client.tries.entry(k).or_insert(0);
        if *tries >= MOST_TRIES {
            return None;
        }
        *tries += 1;
        self.transmit(k);
        self.client.timers.insert(k, self.clock + TIMEOUT);
        Some(Event::Retransmitted(k))
    }

    pub fn pending(&self) -> &BTreeSet<Req> {
        &self.client.pending
    }

    pub fn done(&self) -> &BTreeSet<Req> {
        &self.client.done
    }

    /// How many times request `k` was retransmitted.
    pub fn tries(&self, k: Req) -> u8 {
        self.client.tries.get(&k).copied().unwrap_or(0)
    }

    /// The requests in flight.
    pub fn in_flight(&self) -> BTreeSet<Req> {
        self.net.iter().map(|&(_, k)| k).collect()
    }

    /// The requests the server has received and not answered.
    pub fn inbox(&self) -> BTreeSet<Req> {
        self.server.inbox.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(r: &mut Relay) -> Vec<Event> {
        std::iter::from_fn(|| r.step()).take(100).collect()
    }

    #[test]
    fn every_request_is_answered_or_given_up_after_its_last_retransmission() {
        for seed in 0..50 {
            let mut r = Relay::new(seed);
            for k in 0..3 {
                assert!(r.send(k));
            }
            assert!(!r.send(0));
            let events = drain(&mut r);
            assert!(events.len() < 100);
            for k in 0..3 {
                let replied = events.contains(&Event::Replied(k));
                assert!(replied || r.tries(k) == MOST_TRIES, "seed {seed}");
                assert_eq!(replied, r.done().contains(&k));
            }
            assert!(r.inbox().is_empty());
        }
    }

    #[test]
    fn some_seeds_lose_a_request_and_some_give_up() {
        let mut retried = 0;
        let mut given_up = 0;
        for seed in 0..50 {
            let mut r = Relay::new(seed);
            r.send(0);
            drain(&mut r);
            retried += usize::from(r.tries(0) > 0);
            given_up += usize::from(r.pending().contains(&0));
        }
        assert!(retried > 0 && given_up > 0 && given_up < retried, "{retried} {given_up}");
    }
}
