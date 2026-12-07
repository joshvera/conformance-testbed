#!/usr/bin/env python3
"""Run 3c's Multi-Paxos sample (eval/RULE.md v4, item 2): 30 implementation mutants (the viable
ids of eval/mutants/multipaxos.json and multipaxos-del.json) and 30 spec mutants (the ids
spec-freeze classes wrong or same-counts), each pool sorted by SplitMix64's finalizer of the
64-bit FNV-1a hash of the UTF-8 bytes of "3c:" plus the id, the first 30 taken (a pool under 30 whole). Writes
eval/mutants/multipaxos-3c.json."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent / "mutants"


def fnv1a64(s):
    h = 0xCBF29CE484222325
    for b in s.encode():
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def ids(name, keep):
    return [m["id"] for m in json.loads((ROOT / name).read_text())["mutants"] if keep(m)]


def mix(z):
    """SplitMix64's finalizer: FNV-1a alone sorts ids by their shared prefix."""
    m = 0xFFFFFFFFFFFFFFFF
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & m
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & m
    return z ^ (z >> 31)


def sample(pool):
    return sorted(sorted(pool, key=lambda i: mix(fnv1a64("3c:" + i)))[:30])


impl = ids("multipaxos.json", lambda m: m["viable"]) + ids("multipaxos-del.json", lambda m: m["viable"])
spec = ids("multipaxos-spec.json", lambda m: m["genre"] in ("wrong", "same-counts"))
out = {
    "rule": "eval/RULE.md v4, item 2",
    "implementation_pool": len(impl),
    "spec_pool": len(spec),
    "implementation": sample(impl),
    "spec": sample(spec),
}
(ROOT / "multipaxos-3c.json").write_text(json.dumps(out, indent=1) + "\n")
print(f"implementation {len(out['implementation'])} of {len(impl)}, spec {len(out['spec'])} of {len(spec)}")
