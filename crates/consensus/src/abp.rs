//! The alternating bit protocol: a sender and a receiver over two lossy, bounded queues. The
//! sender tags each new value with a bit that flips per value and resends until the receiver's
//! acknowledgement carries that bit back.

use std::collections::VecDeque;

/// A bounded FIFO link that can lose any message in flight.
#[derive(Clone, Debug)]
pub struct Link<T> {
    queue: VecDeque<T>,
    capacity: usize,
}

impl<T: Clone> Link<T> {
    pub fn new(capacity: usize) -> Self {
        Link {
            queue: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Enqueues `m`; false when the link is full.
    pub fn send(&mut self, m: T) -> bool {
        if self.queue.len() >= self.capacity {
            return false;
        }
        self.queue.push_back(m);
        true
    }

    pub fn recv(&mut self) -> Option<T> {
        self.queue.pop_front()
    }

    /// Drops the message at position `i`; false when there is none.
    pub fn lose(&mut self, i: usize) -> bool {
        self.queue.remove(i).is_some()
    }

    pub fn in_flight(&self) -> Vec<T> {
        self.queue.iter().cloned().collect()
    }
}

/// A data message: the sender's bit and the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<V> {
    pub bit: u8,
    pub value: V,
}

#[derive(Clone, Debug)]
pub struct Sender<V> {
    bit: u8,
    acked: u8,
    last: V,
}

impl<V: Clone> Sender<V> {
    pub fn new(initial: V) -> Self {
        Sender {
            bit: 0,
            acked: 0,
            last: initial,
        }
    }

    /// Whether the last value was acknowledged, so a new one may go.
    pub fn ready(&self) -> bool {
        self.acked == self.bit
    }

    /// Starts sending `value`: the frame to put on the link, or `None` while busy.
    pub fn submit(&mut self, value: V) -> Option<Frame<V>> {
        if !self.ready() {
            return None;
        }
        self.bit ^= 1;
        self.last = value;
        Some(self.frame())
    }

    /// The frame to resend while the last value is unacknowledged.
    pub fn retransmit(&self) -> Option<Frame<V>> {
        if self.ready() {
            return None;
        }
        Some(self.frame())
    }

    fn frame(&self) -> Frame<V> {
        Frame {
            bit: self.bit,
            value: self.last.clone(),
        }
    }

    pub fn on_ack(&mut self, bit: u8) {
        self.acked = bit;
    }

    pub fn bit(&self) -> u8 {
        self.bit
    }

    pub fn acked(&self) -> u8 {
        self.acked
    }

    pub fn last(&self) -> &V {
        &self.last
    }
}

#[derive(Clone, Debug)]
pub struct Receiver<V> {
    bit: u8,
    value: V,
}

impl<V: Clone> Receiver<V> {
    pub fn new(initial: V) -> Self {
        Receiver {
            bit: 0,
            value: initial,
        }
    }

    pub fn on_frame(&mut self, f: Frame<V>) {
        self.bit = f.bit;
        self.value = f.value;
    }

    /// The acknowledgement to send: the bit of the last frame taken.
    pub fn ack(&self) -> u8 {
        self.bit
    }

    pub fn bit(&self) -> u8 {
        self.bit
    }

    pub fn value(&self) -> &V {
        &self.value
    }
}
