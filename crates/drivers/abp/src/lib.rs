//! A driver for `consensus::abp` against `specs/abp/abp.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/abp/abp.spock --model small --lang rust` (a test
//! checks it is current). The test plays both links: it moves frames and acknowledgements
//! between the ends and loses the ones the model names.

#[rustfmt::skip]
pub mod generated;

use consensus::abp::{Frame, Link, Receiver, Sender};
use generated::{Applied, DriverError, Msg, Observation, State};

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
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Abp {
            sender: Sender::new(0),
            receiver: Receiver::new(0),
            data: Link::new(MAX_Q),
            acks: Link::new(MAX_Q),
        })
    }

    fn snd_new_value(&mut self, d: i64) -> Result<Applied, DriverError> {
        if !self.sender.ready() {
            return Ok(Applied::Refused("the last value is unacknowledged".into()));
        }
        let mut s = self.sender.clone();
        let Some(f) = s.submit(d) else {
            return Ok(Applied::Refused("busy".into()));
        };
        if !self.data.send(f) {
            return Ok(Applied::Refused("the data link is full".into()));
        }
        self.sender = s;
        Ok(Applied::Took)
    }

    fn re_snd_msg(&mut self) -> Result<Applied, DriverError> {
        let Some(f) = self.sender.retransmit() else {
            return Ok(Applied::Refused("nothing to resend".into()));
        };
        if !self.data.send(f) {
            return Ok(Applied::Refused("the data link is full".into()));
        }
        Ok(Applied::Took)
    }

    fn rcv_msg(&mut self) -> Result<Applied, DriverError> {
        let Some(f) = self.data.recv() else {
            return Ok(Applied::Refused("no frame in flight".into()));
        };
        self.receiver.on_frame(f);
        Ok(Applied::Took)
    }

    fn snd_ack(&mut self) -> Result<Applied, DriverError> {
        if !self.acks.send(self.receiver.ack()) {
            return Ok(Applied::Refused("the ack link is full".into()));
        }
        Ok(Applied::Took)
    }

    fn rcv_ack(&mut self) -> Result<Applied, DriverError> {
        let Some(a) = self.acks.recv() else {
            return Ok(Applied::Refused("no ack in flight".into()));
        };
        self.sender.on_ack(a);
        Ok(Applied::Took)
    }

    fn lose_msg(&mut self, i: i64) -> Result<Applied, DriverError> {
        let i = usize::try_from(i).map_err(|_| DriverError::Broken(format!("i = {i}")))?;
        Ok(if self.data.lose(i) {
            Applied::Took
        } else {
            Applied::Refused("no such frame".into())
        })
    }

    fn lose_ack(&mut self, i: i64) -> Result<Applied, DriverError> {
        let i = usize::try_from(i).map_err(|_| DriverError::Broken(format!("i = {i}")))?;
        Ok(if self.acks.lose(i) {
            Applied::Took
        } else {
            Applied::Refused("no such ack".into())
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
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
        })
    }
}
