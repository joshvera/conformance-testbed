// Single-decree Paxos without explicit leaders or learners (Lamport), a TypeScript port of
// crates/consensus/src/paxos.rs. `-1` stands for "no ballot", as in the spec.

export type Ballot = number;

/** A ballot an acceptor joined or voted in, or NONE. */
export const NONE: Ballot = -1;

/** Phase 1b: an acceptor's promise in ballot `bal`, with its last vote. */
export interface Promise1b<A, V> {
  readonly acc: A;
  readonly bal: Ballot;
  readonly mbal: Ballot;
  readonly mval: V | null;
}

/** Phase 2a: a proposal of `val` in ballot `bal`. */
export interface Accept<V> {
  readonly bal: Ballot;
  readonly val: V;
}

/** Phase 2b: an acceptor's vote. */
export interface Accepted<A, V> {
  readonly acc: A;
  readonly bal: Ballot;
  readonly val: V;
}

export class Acceptor<A, V> {
  #maxBal: Ballot = NONE;
  #maxVbal: Ballot = NONE;
  #maxVal: V | null = null;

  constructor(readonly id: A) {}

  /** The highest ballot this acceptor joined. */
  maxBal(): Ballot {
    return this.#maxBal;
  }

  /** The ballot of this acceptor's last vote, or NONE. */
  maxVbal(): Ballot {
    return this.#maxVbal;
  }

  /** The value of this acceptor's last vote. */
  maxVal(): V | null {
    return this.#maxVal;
  }

  /** Phase 1b: join ballot `bal` if it is higher than any joined. `null` refuses. */
  onPrepare(bal: Ballot): Promise1b<A, V> | null {
    if (bal <= this.#maxBal) {
      return null;
    }
    this.#maxBal = bal;
    return { acc: this.id, bal, mbal: this.#maxVbal, mval: this.#maxVal };
  }

  /** Phase 2b: vote for `accept` unless a higher ballot was joined. `null` refuses. */
  onAccept(accept: Accept<V>): Accepted<A, V> | null {
    if (accept.bal < this.#maxBal) {
      return null;
    }
    this.#maxBal = accept.bal;
    this.#maxVbal = accept.bal;
    this.#maxVal = accept.val;
    return { acc: this.id, bal: accept.bal, val: accept.val };
  }
}

/** Every majority of `acceptors`: any two share an acceptor. */
export function majorities<A>(acceptors: readonly A[]): A[][] {
  const n = acceptors.length;
  const out: A[][] = [];
  for (let bits = 0; bits < 1 << n; bits++) {
    const q = acceptors.filter((_, i) => (bits >> i) & 1);
    if (q.length * 2 > n) out.push(q);
  }
  return out;
}

/** The leaders of all ballots: a ballot's leader proposes at most once. */
export class Proposer<A> {
  readonly #proposed = new Set<Ballot>();

  constructor(readonly quorums: readonly (readonly A[])[]) {}

  /**
   * Phase 2a: with promises in ballot `bal` from every acceptor of some quorum, propose `val`
   * if none of them voted, or if `val` is the vote in the highest ballot any of them voted
   * in. `null` when the ballot already has a proposal or no quorum allows it.
   */
  propose<V>(bal: Ballot, val: V, promises: readonly Promise1b<A, V>[]): Accept<V> | null {
    if (this.#proposed.has(bal)) {
      return null;
    }
    const allowed = this.quorums.some((q) => {
      const q1b = promises.filter((m) => q.includes(m.acc) && m.bal === bal);
      if (!q.every((a) => q1b.some((m) => m.acc === a))) {
        return false;
      }
      const voted = q1b.filter((m) => m.mbal >= 0);
      if (voted.length === 0) {
        return true;
      }
      const top = Math.max(...voted.map((m) => m.mbal));
      return voted.some((m) => m.mbal === top && m.mval === val);
    });
    if (!allowed) {
      return null;
    }
    this.#proposed.add(bal);
    return { bal, val };
  }
}
