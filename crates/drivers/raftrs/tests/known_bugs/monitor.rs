//! Project a single node's application events onto the supplemental Ready
//! contract. Record the inputs and observations, never a Rust safety verdict.
use super::{Walk, input, root};
use harness::Run;
use serde::Serialize;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Serialize)]
struct Ticket {
    ctx: i64,
    floor: i64,
}

#[derive(Default, Serialize)]
struct Journal {
    tickets: Vec<Ticket>,
    done: usize,
}

#[derive(Serialize)]
struct Transport {
    seeded: bool,
}

#[derive(Serialize)]
struct State {
    app: Journal,
    tx: Transport,
    minimum: i64,
    index: i64,
    allowed: bool,
    started: bool,
    sent: bool,
}

pub struct Monitor {
    state: State,
    run: Run,
}

impl Monitor {
    pub fn new(seeded: bool) -> Self {
        let state = State {
            app: Journal::default(),
            tx: Transport { seeded },
            minimum: 0,
            index: 0,
            allowed: false,
            started: false,
            sent: true,
        };
        Self {
            run: Run::new(&state),
            state,
        }
    }

    fn event(&mut self, action: &str, args: Value, op: Value) {
        self.run
            .step_ops(&input(action, args), &self.state, Some(json!([op])));
    }

    // This schedule submits distinct outstanding local reads to n1. Never
    // allocate a ticket to a forwarded, dropped or coalesced request.
    pub fn read(&mut self, w: &mut Walk, ctx: i64) {
        let before = w.node("n1");
        assert_eq!(before.role, super::Role::Leader);
        let floor = ["n1", "n2", "n3"]
            .map(|n| w.node(n).commit)
            .into_iter()
            .max()
            .unwrap();
        w.act("read", json!(["n1", ctx]));
        let after = w.node("n1");
        assert_eq!(after.read_queue.len(), before.read_queue.len() + 1);
        assert_eq!(after.handed, before.handed);
        self.state.app.tickets.push(Ticket { ctx, floor });
        self.event(
            "read",
            json!([ctx, floor]),
            json!({"op":"request","args":[ctx,floor]}),
        );
    }

    pub fn ready(&mut self, w: &Walk) {
        let n = w.node("n1");
        let end = usize::try_from(n.handed).unwrap();
        for rs in &n.reads[self.state.app.done..end] {
            let app = &mut self.state.app;
            let ticket = &app.tickets[app.done];
            assert_eq!(ticket.ctx, rs.ctx);
            self.state.minimum = ticket.floor;
            app.done += 1;
            self.state.index = rs.index;
            self.event(
                "ready",
                json!([rs.ctx, rs.index]),
                json!({"op":"answer","args":[rs.ctx],"res":self.state.minimum}),
            );
        }
        assert_eq!(self.state.app.done, self.state.app.tickets.len());
    }

    pub fn attempt(&mut self, promotable: bool, started: bool) {
        self.state.allowed = promotable;
        self.state.started = started;
        self.event(
            "attempt",
            json!([promotable, started]),
            json!({"op":"campaign","args":[promotable],"res":promotable}),
        );
    }

    pub fn respond(&mut self, term: i64, rejected: bool, sent: bool) {
        self.state.sent = sent;
        self.event(
            "respond",
            json!([term, rejected]),
            json!({"op":"pre_vote_response","args":[term,rejected],"res":sent}),
        );
    }

    // This CLI reads the effect-trait dialect used by Vrai Discipline.
    pub fn check(&self, violation: Option<(&str, usize)>) {
        let model = if self.state.tx.seeded {
            "issue511"
        } else {
            "fixed"
        };
        let mut child = Command::new(std::env::var_os("MONITOR_BIN").expect("MONITOR_BIN"))
            .args([
                "trace",
                "check",
                "--require-all-fields",
                "--json",
                "--model",
                model,
            ])
            .arg(root().join("eval/raftrs/known-bugs/ready.spock"))
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(self.run.jsonl().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let report: Value = serde_json::from_slice(&out.stdout).expect("monitor report");
        let result = &report["outcome"];
        eprintln!("Ready {model} {} events {result}", self.run.steps());
        match violation {
            None => {
                assert!(out.status.success(), "{report}");
                assert_eq!(result["kind"], "matches");
            }
            Some((name, event)) => {
                assert_eq!(out.status.code(), Some(12), "{report}");
                assert_eq!(result["kind"], "invariant");
                assert_eq!(result["name"], format!("State::{name}"));
                assert_eq!(result["line"], event + 1);
            }
        }
    }
}
