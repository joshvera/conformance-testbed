// A driver for src/paxos.ts against specs/paxos/paxos.spock's `three_acceptors`.
//
// `generated.ts` is `spock types specs/paxos/paxos.spock --model three_acceptors --lang ts
// --driver` (a test checks it is current). The driver plays the network: it holds the messages
// ever sent and delivers the one each step names. Delivering a message never sent is the
// network's refusal (the model refuses it too); every other refusal is the implementation's.
// It observes acceptor state by asking the acceptors, never from the model.

import {
  Applied,
  type Driver,
  DriverError,
  type Spock_Acceptor as AcceptorId,
  type Spock_Phase1b,
  type Spock_Phase2a,
  type Spock_Phase2b,
  type Spock_Value as Value,
  type State,
  type StateObservation,
} from "./generated.js";
import { type Accept, Acceptor, majorities, type Promise1b, Proposer } from "./paxos.js";

const key = (v: unknown) => JSON.stringify(v);

export class PaxosDriver implements Driver {
  acceptors: Acceptor<AcceptorId, Value>[] = [];
  proposer = new Proposer<AcceptorId>([]);
  sent1a = new Set<number>();
  sent1b = new Map<string, Promise1b<AcceptorId, Value>>();
  sent2a = new Map<string, Accept<Value>>();
  sent2b = new Map<string, Spock_Phase2b>();

  async init(state: State): Promise<void> {
    const ids = state.max_bal.map(([a]) => a);
    this.acceptors = ids.map((id) => new Acceptor<AcceptorId, Value>(id));
    this.proposer = new Proposer(majorities(ids));
    this.sent1a = new Set();
    this.sent1b = new Map();
    this.sent2a = new Map();
    this.sent2b = new Map();
  }

  #acceptor(a: AcceptorId): Acceptor<AcceptorId, Value> {
    const found = this.acceptors.find((x) => x.id === a);
    if (found === undefined) throw new DriverError(`no acceptor ${a}`);
    return found;
  }

  async phase1a(b: number): Promise<Applied> {
    this.sent1a.add(b);
    return Applied.took;
  }

  async phase1b(a: AcceptorId, b: number): Promise<Applied> {
    if (!this.sent1a.has(b)) return Applied.refused(`no 1a message for ballot ${b} to deliver`);
    const promise = this.#acceptor(a).onPrepare(b);
    if (promise === null) return Applied.refused(`${a} refused prepare ${b}`);
    this.sent1b.set(key(promise), promise);
    return Applied.took;
  }

  async phase2a(b: number, v: Value): Promise<Applied> {
    const accept = this.proposer.propose(b, v, [...this.sent1b.values()]);
    if (accept === null) return Applied.refused(`leader of ballot ${b} refused to propose ${v}`);
    this.sent2a.set(key(accept), accept);
    return Applied.took;
  }

  async phase2b(a: AcceptorId, m: Spock_Phase2a): Promise<Applied> {
    const accept: Accept<Value> = { bal: m.bal, val: m.val };
    if (!this.sent2a.has(key(accept))) return Applied.refused(`no 2a message ${key(m)} to deliver`);
    const vote = this.#acceptor(a).onAccept(accept);
    if (vote === null) return Applied.refused(`${a} refused ${key(m)}`);
    this.sent2b.set(key(vote), { acc: vote.acc, bal: vote.bal, val: vote.val });
    return Applied.took;
  }

  async observe(): Promise<StateObservation> {
    const option = (v: Value | null) => (v === null ? "None" : { Some: v });
    return {
      max_bal: this.acceptors.map((x) => [x.id, x.maxBal()] as const),
      max_vbal: this.acceptors.map((x) => [x.id, x.maxVbal()] as const),
      max_val: this.acceptors.map((x) => [x.id, option(x.maxVal())] as const),
      phase1a: [...this.sent1a],
      phase1b: [...this.sent1b.values()].map(
        (m): Spock_Phase1b => ({ acc: m.acc, bal: m.bal, mbal: m.mbal, mval: option(m.mval) }),
      ),
      phase2a: [...this.sent2a.values()].map((m) => ({ bal: m.bal, val: m.val })),
      phase2b: [...this.sent2b.values()],
    };
  }
}
