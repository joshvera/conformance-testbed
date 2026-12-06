// Replays behaviors the checker generates against src/paxos.ts through the generated
// TypeScript driver, and checks what it observed with `spock trace`. Needs `spock` on the
// PATH or $SPOCK_BIN.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";
import { PaxosDriver } from "../src/driver.js";
import { Action, Applied, DriverError } from "../src/generated.js";
import { cover, guards, MODEL, replay, SPEC, spock, type Witness } from "./harness.js";

async function run(witnesses: readonly Witness[], probes: readonly Action[], strict: boolean) {
  const { init } = cover();
  const seen = new Set<string>();
  const failed: string[] = [];
  for (const w of witnesses) {
    const outcome = await replay(() => new PaxosDriver(), init, w, probes, strict, seen);
    const shown = outcome.kind === "pass" ? "pass" : `${outcome.kind}: ${outcome.why}`;
    console.error(`${w.name.padEnd(26)} ${w.inputs.length} steps  ${shown}`);
    // An unsupported witness is skipped, not passed: none is expected here.
    if (outcome.kind !== "pass") failed.push(`${w.name}: ${shown}`);
  }
  return failed;
}

const both = () => [...cover().witnesses, ...guards()];

test("every action witness conforms", async () => {
  const { witnesses } = cover();
  expect(witnesses).toHaveLength(4);
  expect(await run(witnesses, [], false)).toEqual([]);
});

test("every guard witness conforms strictly", async () => {
  expect(await run(both(), [], true)).toEqual([]);
});

test("every guard witness conforms strictly under Action.all() probes", async () => {
  expect(Action.all()).toHaveLength(24);
  expect(await run(both(), Action.all(), true)).toEqual([]);
});

test("a driver error aborts the run, and a refusal is a verdict", async () => {
  const { init, witnesses } = cover();
  const w = witnesses.find((x) => x.inputs.length > 1)!;
  class Broken extends PaxosDriver {
    override async phase1b(): Promise<Applied> {
      throw new DriverError("the acceptor's server is down");
    }
  }
  await expect(replay(() => new Broken(), init, w, [], false, new Set())).rejects.toThrow(
    "the acceptor's server is down",
  );
  class Refusing extends PaxosDriver {
    override async phase1b(): Promise<Applied> {
      return Applied.refused("no");
    }
  }
  const outcome = await replay(() => new Refusing(), init, w, [], false, new Set());
  expect(outcome.kind).toBe("fail");
});

test("generated code is current", () => {
  const out = execFileSync(
    spock(),
    ["types", "--lang", "ts", "--driver", "--model", MODEL, SPEC],
    { encoding: "utf8" },
  );
  expect(out).toBe(readFileSync(resolve(import.meta.dirname, "../src/generated.ts"), "utf8"));
});
