// `npm run mutants`: seeds each known Paxos bug into src/paxos.ts (the same nine as
// `cargo xtask mutants` seeds into the Rust implementation), runs each replay tier, and prints
// which bugs the model-generated tests catch through the generated TypeScript driver. The
// file is restored after each run, also when a run fails.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const file = resolve(root, "src/paxos.ts");

const MUTANTS = [
  ["accept-below-promise", "an acceptor votes in a ballot lower than one it promised",
    "if (accept.bal < this.#maxBal) {", "if (accept.bal + 1 < this.#maxBal) {"],
  ["promise-on-equal", "an acceptor promises again in the ballot it already joined",
    "if (bal <= this.#maxBal) {", "if (bal < this.#maxBal) {"],
  ["promise-omits-vote", "a 1b message leaves out the acceptor's last vote",
    "mbal: this.#maxVbal, mval: this.#maxVal", "mbal: NONE, mval: null"],
  ["ignore-highest-vote", "a leader proposes any value even when a quorum member already voted",
    "if (voted.length === 0) {", "if (true) {"],
  ["vote-keeps-old-ballot", "an acceptor's vote doesn't update max_vbal",
    "this.#maxVbal = accept.bal;", "void accept.bal;"],
  ["propose-twice", "a ballot's leader proposes a second value in the same ballot",
    "if (this.#proposed.has(bal)) {", "if (false && this.#proposed.has(bal)) {"],
  ["propose-without-quorum", "a leader proposes once any acceptor of a quorum promised",
    "if (!q.every((a) =>", "if (!q.some((a) =>"],
  ["refusal-with-effect", "an acceptor refuses a stale 2a but records its ballot as its last vote",
    "if (accept.bal < this.#maxBal) {", "if (accept.bal < this.#maxBal) {\n      this.#maxVbal = accept.bal;"],
  ["refuse-skipped-ballot", "an acceptor refuses a prepare that skips a ballot",
    "if (bal <= this.#maxBal) {", "if (bal <= this.#maxBal || bal > this.#maxBal + 1) {"],
];

const TIERS = [
  ["actions", "every action witness conforms"],
  ["guards strict", "every guard witness conforms strictly$"],
  ["+ Action.all() probes", "every guard witness conforms strictly under Action.all\\(\\) probes"],
];

/** True when the tier passes, so the mutant survives. */
function passes(pattern) {
  try {
    execFileSync("npx", ["vitest", "run", "-t", pattern], { cwd: root, stdio: "pipe" });
    return true;
  } catch {
    return false;
  }
}

for (const [, pattern] of TIERS) {
  if (!passes(pattern)) {
    console.error(`${pattern} fails without mutants; fix that first`);
    process.exit(1);
  }
}
const original = readFileSync(file, "utf8");
const caught = TIERS.map(() => 0);
console.log(`| mutant | bug | ${TIERS.map(([n]) => n).join(" | ")} |`);
console.log(`|---|---|${TIERS.map(() => "---|").join("")}`);
try {
  for (const [name, bug, from, to] of MUTANTS) {
    if (original.split(from).length !== 2) throw new Error(`${name}: ${from} isn't in paxos.ts once`);
    writeFileSync(file, original.replace(from, to));
    const cells = TIERS.map(([, pattern], i) => {
      const survived = passes(pattern);
      if (!survived) caught[i] += 1;
      return survived ? "missed" : "caught";
    });
    console.log(`| ${name} | ${bug} | ${cells.join(" | ")} |`);
  }
} finally {
  writeFileSync(file, original);
}
TIERS.forEach(([name], i) => console.log(`${name}: ${caught[i]} of ${MUTANTS.length} mutants caught`));
