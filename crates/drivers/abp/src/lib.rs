//! A driver for `consensus::abp` against `specs/abp/abp.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/abp/abp.spock --model small --lang rust` (a test
//! checks it is current). The test plays both links: it moves frames and acknowledgements
//! between the ends and loses the ones the model names.

#[rustfmt::skip]
pub mod generated;

use consensus::abp::{Frame, Link, Receiver, Sender};
use generated::{Msg, Observation, State};

/// Each link holds at most this many messages (the model's `MAX_Q`).
const MAX_Q: usize = 2;

#[derive(Clone)]
pub struct Abp {
    sender: Sender<i64>,
    receiver: Receiver<i64>,
    data: Link<Frame<i64>>,
    acks: Link<u8>,
}

impl generated::Driver for Abp {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Abp {
            sender: Sender::new(0),
            receiver: Receiver::new(0),
            data: Link::new(MAX_Q),
            acks: Link::new(MAX_Q),
        })
    }

    fn snd_new_value(&mut self, d: i64) -> Result<(), String> {
        if !self.sender.ready() {
            return Err("the last value is unacknowledged".into());
        }
        let mut s = self.sender.clone();
        let f = s.submit(d).ok_or("busy")?;
        if !self.data.send(f) {
            return Err("the data link is full".into());
        }
        self.sender = s;
        Ok(())
    }

    fn re_snd_msg(&mut self) -> Result<(), String> {
        let f = self.sender.retransmit().ok_or("nothing to resend")?;
        if !self.data.send(f) {
            return Err("the data link is full".into());
        }
        Ok(())
    }

    fn rcv_msg(&mut self) -> Result<(), String> {
        let f = self.data.recv().ok_or("no frame in flight")?;
        self.receiver.on_frame(f);
        Ok(())
    }

    fn snd_ack(&mut self) -> Result<(), String> {
        if !self.acks.send(self.receiver.ack()) {
            return Err("the ack link is full".into());
        }
        Ok(())
    }

    fn rcv_ack(&mut self) -> Result<(), String> {
        let a = self.acks.recv().ok_or("no ack in flight")?;
        self.sender.on_ack(a);
        Ok(())
    }

    fn lose_msg(&mut self, i: i64) -> Result<(), String> {
        let i = usize::try_from(i).map_err(|_| format!("i = {i}"))?;
        self.data.lose(i).then_some(()).ok_or("no such frame".into())
    }

    fn lose_ack(&mut self, i: i64) -> Result<(), String> {
        let i = usize::try_from(i).map_err(|_| format!("i = {i}"))?;
        self.acks.lose(i).then_some(()).ok_or("no such ack".into())
    }

    fn observe(&self) -> Observation {
        Observation {
            msg_q: Some(
                self.data
                    .in_flight()
                    .into_iter()
                    .map(|f| Msg {
                        bit: i64::from(f.bit),
                        d: f.value,
                    })
                    .collect(),
            ),
            ack_q: Some(self.acks.in_flight().into_iter().map(i64::from).collect()),
            s_bit: Some(i64::from(self.sender.bit())),
            s_ack: Some(i64::from(self.sender.acked())),
            r_bit: Some(i64::from(self.receiver.bit())),
            sent: Some(*self.sender.last()),
            rcvd: Some(*self.receiver.value()),
        }
    }
}
