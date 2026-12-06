// The closed loop in TypeScript, as crates/harness does it in Rust: `spock check --cover`
// gives behaviors as inputs only, a generated `Driver` replays them against the
// implementation and observes its own state after each step, and `spock trace` judges the
// observed run. Predicted states are never copied into the observation.

import { execFileSync } from "node:child_process";
import { resolve } from "node:path";
import { checkTrace, type TraceLine } from "vitest-spock";
import { Action, type Applied, type Driver, dispatch, type State } from "../src/generated.js";

export const SPEC = resolve(import.meta.dirname, "../../specs/paxos/paxos.spock");
export const MODEL = "three_acceptors";

export const spock = () => process.env["SPOCK_BIN"] ?? "spock";

/** A behavior to replay: its inputs, and an input to try after the last one. */
export interface Witness {
  readonly name: string;
  readonly inputs: readonly Action[];
  readonly probe?: Action | undefined;
}

type Step = { action?: string | null; args?: readonly unknown[] | null; state?: unknown };

const inputs = (trace: readonly Step[]): Action[] =>
  trace.flatMap((s) => (s.action ? [Action.fromStep(s.action, s.args ?? [])] : []));

function check(cover: "actions" | "guards"): { coverage: Record<string, unknown> } {
  const out = execFileSync(
    spock(),
    ["check", "--cover", cover, "--json", "--model", MODEL, SPEC],
    { encoding: "utf8", maxBuffer: 1 << 26 },
  );
  return JSON.parse(out);
}

/** `spock check --cover actions`: the initial state and a shortest behavior per action. */
export function cover(): { init: State; witnesses: Witness[] } {
  const actions = check("actions").coverage["actions"] as { action: string; trace: Step[] }[];
  return {
    init: actions[0]!.trace[0]!.state as State,
    witnesses: actions.map((w) => ({ name: w.action, inputs: inputs(w.trace) })),
  };
}

/** `spock check --cover guards`: per guard, a behavior to where it alone is false, and the
 * input it then disables. */
export function guards(): Witness[] {
  const goals = check("guards").coverage["guards"] as {
    action: string;
    require: number;
    part?: number | null;
    outcome: string;
    trace?: Step[];
    probe?: Step;
  }[];
  return goals
    .filter((g) => g.outcome === "reached")
    .map((g) => ({
      name: `${g.action}#${g.require}${g.part == null ? "" : `.${g.part}`}`,
      inputs: inputs(g.trace ?? []),
      probe: g.probe?.action ? Action.fromStep(g.probe.action, g.probe.args ?? []) : undefined,
    }));
}

/** What `spock trace` said: its outcome's kind, the line it names (from 1), and a summary. */
const traced = async (lines: readonly TraceLine[]) => {
  const report = await checkTrace(lines, SPEC, { model: MODEL, requireAllFields: true });
  const outcome = report.outcome as { kind: string; line?: number };
  return {
    kind: outcome.kind,
    line: typeof outcome.line === "number" ? outcome.line : null,
    why: JSON.stringify(report.outcome).slice(0, 400),
  };
};

const conforms = async (lines: readonly TraceLine[]) => {
  const outcome = await traced(lines);
  return outcome.kind === "matches" ? null : outcome.why;
};

const line = (step: Action, state?: unknown): TraceLine =>
  (state === undefined
    ? { action: step.action, args: step.args }
    : { action: step.action, args: step.args, state }) as TraceLine;

/** How a replay ended: passed, failed (with why), or skipped as unsupported (with why). */
export type Outcome =
  | { readonly kind: "pass" }
  | { readonly kind: "fail"; readonly why: string }
  | { readonly kind: "unsupported"; readonly why: string };

/** How many inputs drivers said were unsupported: witness steps and probes. */
export let unsupported = 0;

/**
 * Replays `witness` on a driver from `make`, trying each of `probes` at every state it reaches
 * and its own probe at the end. A probe the implementation takes must be a step the model
 * takes; one it refuses must change nothing, and with `strict` must be one the model refuses
 * too (a step that matches, or that matches and then breaks an invariant, means the model
 * enables it; if the run before the probe already fails, that is the failure). An unsupported
 * step skips the witness and an unsupported probe is skipped, both counted. A driver's
 * rejection is its own failure: it propagates and aborts the run. The driver isn't cloned: a
 * probe replays the run so far on a fresh driver. `seen` skips probes already tried from the
 * same observed state.
 */
export async function replay(
  make: () => Driver,
  init: State,
  witness: Witness,
  probes: readonly Action[],
  strict: boolean,
  seen: Set<string>,
): Promise<Outcome> {
  const fresh = async (prefix: readonly Action[]) => {
    const d = make();
    await d.init(init);
    for (const s of prefix) {
      const applied: Applied = await dispatch(d, s);
      if (applied.kind !== "took") {
        throw new Error(`a fresh driver didn't take ${JSON.stringify(s)} again: ${applied.reason}`);
      }
    }
    return d;
  };
  const driver = await fresh([]);
  const lines: TraceLine[] = [{ state: (await driver.observe()) as TraceLine["state"] }];
  const done: Action[] = [];
  const fail = (why: string): Outcome => ({ kind: "fail", why });

  const probe = async (inputs: readonly Action[]): Promise<Outcome | null> => {
    const before = JSON.stringify(await driver.observe());
    for (const input of inputs) {
      const id = `${before}|${JSON.stringify(input)}`;
      if (seen.has(id)) continue;
      seen.add(id);
      const d = await fresh(done);
      const at = `after step ${done.length}`;
      const applied = await dispatch(d, input);
      if (applied.kind === "unsupported") {
        unsupported++;
        continue;
      }
      if (applied.kind === "refused") {
        if (JSON.stringify(await d.observe()) !== before) {
          return fail(`refused ${JSON.stringify(input)} ${at} but changed its state`);
        }
        // Strict: the model must not enable what the implementation refused. A line with the
        // action and arguments and no state asks just that.
        if (strict) {
          const asked = [...lines, line(input)];
          const outcome = await traced(asked);
          if (outcome.line !== null && outcome.line < asked.length) {
            return fail(`the run fails before the probe: ${outcome.why}`);
          }
          if (outcome.kind !== "diverges") {
            return fail(`refused ${JSON.stringify(input)} ${at}, which the model enables`);
          }
        }
        continue;
      }
      const why = await conforms([...lines, line(input, await d.observe())]);
      if (why !== null) return fail(`took ${JSON.stringify(input)} ${at}, which the model refuses: ${why}`);
    }
    return null;
  };

  let failed = await probe(probes);
  if (failed) return failed;
  for (const input of witness.inputs) {
    const applied = await dispatch(driver, input);
    if (applied.kind === "unsupported") {
      unsupported++;
      return { kind: "unsupported", why: `${JSON.stringify(input)}: ${applied.reason}` };
    }
    if (applied.kind === "refused") return fail(`refused ${JSON.stringify(input)}: ${applied.reason}`);
    done.push(input);
    lines.push(line(input, await driver.observe()));
    failed = await probe(probes);
    if (failed) return failed;
  }
  failed = await probe(witness.probe ? [witness.probe] : []);
  if (failed) return failed;
  const why = await conforms(lines);
  return why === null ? { kind: "pass" } : fail(why);
}
