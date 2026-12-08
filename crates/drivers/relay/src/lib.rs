//! A rig for `consensus::relay` against `specs/relay/relay.spock` (F0009).
//!
//! A test sends requests (`Relay::send`); the system's other steps are its own, and the rig
//! waits for them: it releases one per [`Target::wait`] (a reply or a retransmission) and
//! certifies the system idle when `step` has nothing to do, which on a virtual clock is a
//! fact. The rig logs the client's fields and not the network's; in [`Log::Client`] mode not
//! the server's inbox either, so after a send the run could be in several states. In
//! [`Log::Inbox`] mode it logs the inbox too.

use consensus::relay::Req;
use harness::{Applied, DriverError, Fields, Input, Target, Waited, Witness};
use serde_json::{Value, json};

/// The model's requests, by number: `type Req = {a, b, c}`.
pub const REQS: [&str; 3] = ["a", "b", "c"];

/// The system's own visible actions.
pub const OWN: [&str; 2] = ["Relay::reply", "Relay::retransmit"];

/// `w` without its hidden steps (`lose`, `deliver`): no one gives them; the network and the
/// server take them if they do.
pub fn visible(mut w: Witness) -> Witness {
    w.inputs.retain(|i| i.action == "Relay::send" || OWN.contains(&i.action.as_str()));
    w
}

/// What the rig logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Log {
    /// The client's fields: pending, done, tries.
    Client,
    /// The client's and the server's inbox.
    Inbox,
}

/// A client and server the rig drives: each copy ([`consensus::relay`],
/// [`consensus::relay_m`]) has the same API.
pub trait Link: Clone {
    fn send(&mut self, k: Req) -> bool;
    /// The system's next step the client sees, by the model's action name and request.
    fn step(&mut self) -> Option<(&'static str, Req)>;
    fn pending(&self) -> Vec<Req>;
    fn done(&self) -> Vec<Req>;
    fn tries(&self, k: Req) -> u8;
    fn inbox(&self) -> Vec<Req>;
}

macro_rules! link {
    ($m:ident) => {
        impl Link for consensus::$m::Relay {
            fn send(&mut self, k: Req) -> bool {
                self.send(k)
            }
            fn step(&mut self) -> Option<(&'static str, Req)> {
                Some(match self.step()? {
                    consensus::$m::Event::Replied(k) => ("Relay::reply", k),
                    consensus::$m::Event::Retransmitted(k) => ("Relay::retransmit", k),
                })
            }
            fn pending(&self) -> Vec<Req> {
                self.pending().iter().copied().collect()
            }
            fn done(&self) -> Vec<Req> {
                self.done().iter().copied().collect()
            }
            fn tries(&self, k: Req) -> u8 {
                self.tries(k)
            }
            fn inbox(&self) -> Vec<Req> {
                self.inbox().into_iter().collect()
            }
        }
    };
}

link!(relay);
link!(relay_m);

#[derive(Clone)]
pub struct Rig<L: Link = consensus::relay::Relay> {
    pub link: L,
    pub log: Log,
    /// How many requests the model has (`REQS[..requests]`): `tries` logs each.
    pub requests: usize,
}

impl<L: Link> Rig<L> {
    pub fn new(link: L, log: Log, requests: usize) -> Rig<L> {
        Rig { link, log, requests }
    }
}

fn req(args: &Value) -> Result<Req, DriverError> {
    let name = args.get(0).and_then(Value::as_str).unwrap_or_default();
    REQS.iter()
        .position(|r| *r == name)
        .map(|r| r as Req)
        .ok_or_else(|| DriverError::Broken(format!("no request {args}")))
}

fn name(k: Req) -> Result<&'static str, DriverError> {
    REQS.get(k as usize)
        .copied()
        .ok_or_else(|| DriverError::Unmodelled(format!("request {k}, outside the model's")))
}

fn names(reqs: Vec<Req>) -> Result<Value, DriverError> {
    let mut all = reqs.into_iter().map(name).collect::<Result<Vec<_>, _>>()?;
    all.sort();
    Ok(json!(all))
}

impl<L: Link> Target for Rig<L> {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        Ok(match input.action.as_str() {
            "Relay::send" => {
                if self.link.send(req(&input.args)?) {
                    Applied::Took
                } else {
                    Applied::Refused("a request it sent before".into())
                }
            }
            own if OWN.contains(&own) => {
                return Err(DriverError::Broken(format!("{own} is the system's own: wait for it")));
            }
            other => Applied::Unsupported(format!("no action {other}")),
        })
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let l = &self.link;
        let mut state = json!({
            "pending": names(l.pending())?,
            "done": names(l.done())?,
            "tries": (0..self.requests as Req)
                .map(|k| Ok(json!([name(k)?, l.tries(k)])))
                .collect::<Result<Vec<_>, DriverError>>()?,
        });
        if self.log == Log::Inbox {
            state["inbox"] = names(l.inbox())?;
        }
        Ok(state)
    }

    fn own(&self) -> &'static [&'static str] {
        &OWN
    }

    fn wait(&mut self) -> Result<Waited, DriverError> {
        Ok(match self.link.step() {
            Some((action, k)) => {
                Waited::Stepped(Input { action: action.into(), args: json!([name(k)?]) })
            }
            None => Waited::Idle,
        })
    }

    fn fields(&self) -> Fields {
        Fields::Logged
    }
}
