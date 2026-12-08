#!/usr/bin/env python3
"""Freeze check for eval/RULE.md item 18 (the addendum for actions, guards and writes).

    python3 -I eval/check18.py --pre     # everything but the clean measure (before the freeze)
    python3 -I eval/check18.py           # everything (first step of every later stage)
    python3 -I eval/check18.py --fixtures-only

Each check reads git objects and committed files only. `--pre` writes eval/check18.pre.json
holding its own blob hash; the full check refuses to run if its blob differs from that one.
Every run also runs the negative fixtures (each must make exactly its check fail) and the
positive fixture (eval/fixtures18/, `report3c.py --addendum` must reproduce report18.json).
Exit status 0 only if every check and fixture passes.
"""
import copy
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVAL = ROOT / "eval"
PROMPT_COMMIT = "ba0dac1"
PROMPT_BLOB = "b56865f8"
TARGETS_HEAD = "606e4aa"  # the targets branch's last commit; the candidate list closes here
MODEL = "claude-opus-5-5"

# Every listed spec, its listed models, and the pair it is judged on (item 18, Target).
# reach.py target names per model.
LISTED = {
    "lsm": {"reach": {"small": "lsm"}, "pair": "small", "no_agent": True},
    "locks": {"reach": {"small": "locks", "deep": "locks_deep"}, "pair": "deep", "no_agent": True},
    "admit": {"reach": {"small": "admit_small", "deep": "admit"}, "pair": "deep"},
    "ebr": {"reach": {"small": "ebr", "deep": "ebr_deep"}, "pair": "deep"},
    "buddy": {"reach": {"small": "buddy"}, "pair": "small"},
    "hints": {"reach": {"small": "hints_v3"}, "pair": "small"},
    "sweep": {"reach": {"small": "sweep"}, "pair": "small"},
    "defrag": {"reach": {"small": "defrag"}, "pair": "small"},
    "ckpt": {"reach": {"small": "ckpt"}, "pair": "small"},
    "placement": {"reach": {"small": "placement"}, "pair": "small"},
}
SPEC_PATHS = {
    "lsm": "specs/lsm/lsm.spock",
    "locks": "specs/locks/locks.spock",
    "admit": "specs/admit/admit.spock",
    "ebr": "eval/targets/specs/ebr.spock",
    "buddy": "eval/targets/specs/buddy.spock",
    "hints": "specs/hints/hints.spock",
    "sweep": "specs/sweep/sweep.spock",
    "defrag": "specs/defrag/defrag.spock",
    "ckpt": "specs/ckpt/ckpt.spock",
    "placement": "specs/placement/placement.spock",
}
# Specs listed from ba0dac1 on (listed before their first measure).
LISTED_AFTER_PROMPT = ["placement"]
# The implementing agents (item 18, Implementation), as logged in candidates.md and
# eval/targets/agents/<module>/. "early": the four whose agents started at ba0dac1 (their
# drivers came after; their model pair is the "small" of ba0dac1's spec rows).
AGENTS = {
    "hints_v3": dict(spec="hints", api="specs/hints/API_v3.md", start="ba0dac1", impl="06f3410",
                     drivers=["8112b9c"], driver_dir="crates/drivers/hints", early=True,
                     spec_blob="e345ff8d", api_blob="638eb4a3", repairs=0, protocol="hints-v3"),
    "sweep": dict(spec="sweep", api="specs/sweep/API.md", start="ba0dac1", impl="06f3410",
                  drivers=["8112b9c"], driver_dir="crates/drivers/sweep", early=True,
                  spec_blob="44543fba", api_blob="f8a16c31", repairs=0, protocol="sweep"),
    "defrag": dict(spec="defrag", api="specs/defrag/API.md", start="ba0dac1", impl="06f3410",
                   drivers=["8112b9c"], driver_dir="crates/drivers/defrag", early=True,
                   spec_blob="a6bbe099", api_blob="f8003985", repairs=0, protocol="defrag"),
    "ckpt": dict(spec="ckpt", api="specs/ckpt/API.md", start="ba0dac1", impl="06f3410",
                 drivers=["8112b9c"], driver_dir="crates/drivers/ckpt", early=True,
                 spec_blob="4885225d", api_blob="5eb46b9b", repairs=0, protocol="ckpt"),
    "admit": dict(spec="admit", api="specs/admit/API.md", start="38beb96", impl="716edf5",
                  drivers=["38beb96"], driver_dir="crates/drivers/admit", early=False,
                  spec_blob="408f94fb", api_blob="dec2fddb", repairs=0, protocol="admit"),
    "placement": dict(spec="placement", api="specs/placement/API.md", start="9fe4b7b",
                      impl="40eca01", drivers=["55bc1ed", "9fe4b7b"],
                      driver_dir="crates/drivers/placement", early=False,
                      spec_blob="e3e64d14", api_blob="834800ff", repairs=0,
                      protocol="placement"),
}
FAILED = {}  # module -> reason; a logged failure (none)
PENDING = ["admit", "placement"]  # item 18, Freeze (c)
SUBST = {  # module -> (NAME, MODULE, API_FILE)
    "hints_v3": ("hints", "hints_v3", "specs/hints/API_v3.md"),
    "sweep": ("sweep", "sweep", "specs/sweep/API.md"),
    "defrag": ("defrag", "defrag", "specs/defrag/API.md"),
    "ckpt": ("ckpt", "ckpt", "specs/ckpt/API.md"),
    "admit": ("admit", "admit", "specs/admit/API.md"),
    "placement": ("placement", "placement", "specs/placement/API.md"),
}
FAMILIES = ("actions", "guards", "writes")
GATE = 30
CLEAN_ARMS = ("d60", "d300", "w60", "s60")


def git(*args, check=True):
    p = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)
    if check and p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr.strip()}")
    return p.stdout


def git_ok(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True).returncode == 0


def blob(commit, path):
    return git("rev-parse", f"{commit}:{path}", check=False).strip()


def show(commit, path):
    return git("show", f"{commit}:{path}", check=False)


def ancestor(a, b):
    """a is an ancestor of (or equal to) b."""
    return git_ok("merge-base", "--is-ancestor", a, b)


# --- facts -------------------------------------------------------------------------------


def transform(prompt_md, name, module, api_file):
    """item 18, Implementation: the pinned transformation of PROMPT.md into an agent's prompt."""
    lines = prompt_md.rstrip("\n").split("\n")
    assert lines[0].startswith("# ") and lines[1] == "", "PROMPT.md layout changed"
    body = " ".join(lines[2:])
    body = body.replace("NAME", name).replace("MODULE", module).replace("API_FILE", api_file)
    return "Working directory: /home/claude/conformance-testbed. " + body + "\n"


def action_bodies(text):
    """Action bodies, normalised as item 18's Target says: the text between an action's
    braces, `//` comments to end of line removed, whitespace runs collapsed, ends stripped."""
    text = re.sub(r"//[^\n]*", "", text)
    out = {}
    for m in re.finditer(r"\baction\s+(\w+)\s*\([^)]*\)[^{]*\{", text):
        depth, i = 1, m.end()
        while depth and i < len(text):
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            i += 1
        out[m.group(1)] = re.sub(r"\s+", " ", text[m.end() : i - 1]).strip()
    return out


def table_rows(md, heading):
    sec = md.split(heading, 1)[1] if heading in md else ""
    sec = sec.split("\n## ", 1)[0]
    return [ln for ln in sec.splitlines() if ln.startswith("| ") and not ln.startswith("|---")][1:]


def rare_counts(path):
    """Parse `eval/witness_reach.py`'s committed output (eval/reach/witness_reach18.txt) into
    {target: {family: {"rare": n, "zero": n}}}."""
    if not Path(path).exists():
        return None
    out, cur = {}, None
    for ln in Path(path).read_text().splitlines():
        m = re.match(r"== (\w+) \(", ln)
        if m:
            cur = out.setdefault(m.group(1), {})
            continue
        m = re.match(r"  (\w+): \d+ witness goals; reached by none of the strongest arm's 100 "
                     r"walks: (\d+); by fewer than \d+: (\d+);", ln)
        if m and cur is not None:
            cur[m.group(1)] = {"zero": int(m.group(2)), "rare": int(m.group(3))}
    return out


def gather():
    """Everything the checks read, from git and committed files."""
    f = {"head": git("rev-parse", "HEAD").strip()}
    f["prompt_md"] = show(PROMPT_COMMIT, "specs/PROMPT.md")
    f["prompt_blob"] = blob(PROMPT_COMMIT, "specs/PROMPT.md")
    f["reach"] = {}
    for spec, d in LISTED.items():
        for model, t in d["reach"].items():
            p = EVAL / "reach" / f"{t}.json"
            f["reach"][t] = json.loads(p.read_text()) if p.exists() else None
    f["rare"] = rare_counts(EVAL / "reach" / "witness_reach18.txt")
    f["agents"] = {}
    for m, a in AGENTS.items():
        d = EVAL / "targets" / "agents" / m
        g = dict(a)
        g["prompt_txt"] = (d / "prompt.txt").read_text() if (d / "prompt.txt").exists() else None
        g["readme"] = (d / "README.md").read_text() if (d / "README.md").exists() else None
        g["spec_blob_at_start"] = blob(a["start"], SPEC_PATHS[a["spec"]])
        g["api_blob_at_start"] = blob(a["start"], a["api"])
        g["spec_blob_at_impl"] = blob(a["impl"], SPEC_PATHS[a["spec"]])
        g["api_blob_at_impl"] = blob(a["impl"], a["api"])
        g["start_before_impl"] = ancestor(a["start"], a["impl"])
        g["drivers_before_start"] = [ancestor(c, a["start"]) for c in a["drivers"]]
        g["impl_before_drivers"] = [ancestor(a["impl"], c) for c in a["drivers"]]
        g["cands_at_start"] = show(a["start"], "eval/targets/candidates.md")
        # Driver commits after the agent ended, up to HEAD (the four early drivers' first
        # commit, 8112b9c, is their creation, not a fix); driver commits while it ran; and
        # repairs (commits to the implementation after the agent's own).
        later = git("rev-list", f"{a['impl']}..HEAD", "--", a["driver_dir"]).split()
        g["driver_fixes"] = max(0, len(later) - (1 if a["early"] else 0))
        g["driver_during"] = git("rev-list", f"{a['start']}..{a['impl']}", "--", a["driver_dir"]).split()
        if a["early"]:
            g["driver_during"] = []
        g["repairs"] = len(git("rev-list", f"{a['impl']}..HEAD", "--", f"crates/consensus/src/{m}.rs").split())
        f["agents"][m] = g
    f["cands_head"] = (EVAL / "targets" / "candidates.md").read_text()
    f["cands_targets"] = show(TARGETS_HEAD, "eval/targets/candidates.md")
    f["targets_head_in_history"] = ancestor(TARGETS_HEAD, "HEAD")
    f["bodies"] = {s: action_bodies((ROOT / p).read_text()) for s, p in SPEC_PATHS.items()}
    f["listing"] = {}
    for s in LISTED_AFTER_PROMPT:
        adds = git("log", "--format=%H", "--reverse", "--diff-filter=A", TARGETS_HEAD, "--",
                   f"eval/targets/reach/{s}.json").split()
        first = adds[0] if adds else None
        f["listing"][s] = (first, show(f"{first}^", "eval/targets/candidates.md") if first else "")
    f["clean"] = {}
    for m, a in AGENTS.items():
        p = EVAL / "clean18" / f"{m}.json"
        f["clean"][m] = json.loads(p.read_text()) if p.exists() else None
        if f["clean"][m]:
            c = f["clean"][m]["commit"]
            paths = [SPEC_PATHS[a["spec"]], a["api"], f"crates/consensus/src/{m}.rs", a["driver_dir"]]
            f["clean"][m]["same_blobs"] = all(
                git("rev-parse", f"{c}:{x}", check=False) == git("rev-parse", f"HEAD:{x}", check=False)
                for x in paths)
    return f


# --- checks --------------------------------------------------------------------------------


def eligible(f):
    """Specs that pass the gate on their pair with a rare goal of actions, guards or writes."""
    out = {}
    for spec, d in LISTED.items():
        t = d["reach"][d["pair"]]
        r = f["reach"].get(t)
        rare = (f["rare"] or {}).get(t, {})
        gate = bool(r and r.get("passes_gate"))
        has_rare = any(rare.get(fam, {}).get("rare", 0) > 0 for fam in FAMILIES)
        out[spec] = gate and has_rare
    return out


def check_reach(f):
    errs = [f"no reach output for {t}" for t, r in f["reach"].items() if r is None]
    if f["rare"] is None:
        errs.append("no eval/reach/witness_reach18.txt")
    else:
        errs += [f"no rare-goal counts for {t}" for t in f["reach"] if t not in f["rare"]]
    return errs


def check_agents_exist(f):
    errs = []
    elig = eligible(f)
    by_spec = {a["spec"]: m for m, a in AGENTS.items()}
    for spec, ok in elig.items():
        if ok and not LISTED[spec].get("no_agent") and spec not in by_spec and spec not in FAILED:
            errs.append(f"{spec} is eligible but has no logged agent run or failure")
    for spec in PENDING:
        if spec not in by_spec and spec not in FAILED:
            errs.append(f"pending spec {spec} has no agent record or failure")
    return errs


def check_agent_records(f):
    errs = []
    for m, g in f["agents"].items():
        if g["readme"] is None or g["prompt_txt"] is None:
            errs.append(f"{m}: missing agent record")
            continue
        for k in ("spec", "api"):
            want = g[f"{k}_blob"]
            if not g[f"{k}_blob_at_start"].startswith(want):
                errs.append(f"{m}: {k} blob at {g['start']} is {g[f'{k}_blob_at_start'][:8]}, logged {want}")
            if g[f"{k}_blob_at_impl"] != g[f"{k}_blob_at_start"]:
                errs.append(f"{m}: {k} changed between the agent's start and its implementation")
            if g[f"{k}_blob_at_start"] not in g["readme"]:
                errs.append(f"{m}: README does not record the {k} blob")
        if not g["start_before_impl"]:
            errs.append(f"{m}: start commit is not an ancestor of the implementation commit")
        if not re.search(rf"^- Model: {re.escape(MODEL)}\b", g["readme"], re.M):
            errs.append(f"{m}: agent model is not {MODEL}")
        if not re.search(rf"^- Time: started after {g['start']}\b.*ended before", g["readme"], re.M):
            errs.append(f"{m}: README does not record the start commit and times")
    return errs


def check_prompts(f):
    errs = []
    if not f["prompt_blob"].startswith(PROMPT_BLOB):
        errs.append(f"PROMPT.md at {PROMPT_COMMIT} is {f['prompt_blob'][:8]}, not {PROMPT_BLOB}")
    for m, g in f["agents"].items():
        want = transform(f["prompt_md"], *SUBST[m])
        if g["prompt_txt"] != want:
            errs.append(f"{m}: prompt.txt differs from the pinned transformation of PROMPT.md")
    return errs


def check_driver_order(f):
    errs = []
    for m, g in f["agents"].items():
        if g["early"]:
            if not all(g["impl_before_drivers"]):
                errs.append(f"{m}: disclosed late driver is not after the implementation")
        elif not all(g["drivers_before_start"]):
            errs.append(f"{m}: a driver commit is not an ancestor of the agent's start commit")
    return errs


def check_model_pairs(f):
    errs = []
    for m, g in f["agents"].items():
        pair = LISTED[g["spec"]]["pair"]
        c = g["cands_at_start"]
        row = [ln for ln in c.splitlines() if ln.startswith("| ") and f"/{g['spec']}" in ln.split("|")[1]]
        ok = any(re.search(rf"\b{pair}\b", ln) for ln in row)
        if not ok:
            errs.append(f"{m}: model pair {pair} not named in candidates.md at {g['start']}")
    return errs


def check_counts(f):
    errs = []
    for m, g in f["agents"].items():
        if g["driver_fixes"] > 2:
            errs.append(f"{m}: {g['driver_fixes']} driver fixes after the agent (max 2)")
        if g["driver_during"]:
            errs.append(f"{m}: driver commits while its agent ran")
        if g["repairs"] > 3:
            errs.append(f"{m}: {g['repairs']} repairs (max 3)")
    return errs


def check_rows(f):
    errs = []
    if not f["targets_head_in_history"]:
        errs.append(f"{TARGETS_HEAD} is not an ancestor of HEAD")
    for h in ("## Specs", "## Implementation attempts"):
        old, new = table_rows(f["cands_targets"], h), table_rows(f["cands_head"], h)
        it = iter(new)
        if not all(r in it for r in old):
            errs.append(f"candidates.md: {h} rows of {TARGETS_HEAD} not kept in order")
    return errs


def share_graph(bodies):
    """Specs sharing an action body with hints, transitively."""
    seen, todo = {"hints"}, ["hints"]
    while todo:
        s = todo.pop()
        mine = set(bodies[s].values())
        for o, b in bodies.items():
            if o not in seen and mine & set(b.values()):
                seen.add(o)
                todo.append(o)
    return seen - {"hints"}


def check_shares(f):
    shared = share_graph(f["bodies"])
    errs = []
    if shared - {"sweep"}:
        errs.append(f"specs sharing an action body with hints besides sweep: {sorted(shared - {'sweep'})}")
    return errs


def check_listing(f):
    errs = []
    for s, (first, cands) in f["listing"].items():
        if first is None:
            errs.append(f"{s}: no committed reach measure")
        elif f"specs/{s}/" not in cands and f"`{s}" not in cands:
            errs.append(f"{s}: not listed in candidates.md before its first measure ({first[:7]})")
    return errs


def check_clean(f):
    errs = []
    for m, c in f["clean"].items():
        if c is None:
            errs.append(f"{m}: no admission test output (eval/clean18/)")
            continue
        if not c.get("same_blobs"):
            errs.append(f"{m}: admission test ran at {c['commit'][:7]} with different blobs")
        if c.get("alarms"):
            errs.append(f"{m}: false alarm in the admission test")
        missing = [a for a in CLEAN_ARMS if a not in c.get("arms", [])]
        if missing or not c.get("families"):
            errs.append(f"{m}: admission test incomplete ({missing or 'families'})")
    return errs


def check_reproduction(f):
    """Switch off, the patched report3c.py reproduces 3c's committed report byte for byte."""
    p = subprocess.run([sys.executable, "-I", str(EVAL / "report3c.py")], capture_output=True)
    if p.returncode != 0:
        return ["report3c.py (switch off) failed"]
    if not git_ok("diff", "--quiet", "HEAD", "--", "eval/report3c.json", "eval/report3c.md"):
        git("checkout", "HEAD", "--", "eval/report3c.json", "eval/report3c.md")
        return ["report3c.py (switch off) does not reproduce report3c.{json,md}"]
    return []


FROZEN = ["crates", "specs", "eval/report3c.py", "eval/run3c.sh", "eval/corpus3c.py",
          "eval/reach.py", "eval/witness_reach.py", "eval/clean18.py", "eval/check18.py",
          "eval/fixtures18", "eval/triage18/PROMPT.md", "eval/mutants", "eval/weights", "eval/reach"]


def check_frozen(f):
    """After the freeze (the commit adding the mutant sets, made at its parent, with the
    admission test's eval/clean18/ outputs committed in or before it), no code or frozen
    input changes."""
    adds = git("log", "--format=%H", "--diff-filter=A", "--", "eval/mutants/hints_v3-3c.json").split()
    if not adds:
        return ["no freeze commit (eval/mutants/hints_v3-3c.json is not committed)"]
    freeze = adds[-1]
    if not git_ok("cat-file", "-e", f"{freeze}:eval/clean18/hints_v3.json"):
        return [f"the freeze {freeze[:7]} does not hold eval/clean18/"]
    if not git_ok("diff", "--quiet", freeze, "HEAD", "--", *FROZEN):
        return [f"frozen files changed since the freeze {freeze[:7]}"]
    return []


PRE_CHECKS = [check_reach, check_agents_exist, check_agent_records, check_prompts,
              check_driver_order, check_model_pairs, check_counts, check_rows, check_shares,
              check_listing]
PRE_CHECKS.append(check_reproduction)
ALL_CHECKS = PRE_CHECKS + [check_clean, check_frozen]


# --- fixtures ------------------------------------------------------------------------------


def _set(path, value):
    def mut(f):
        d = f
        for k in path[:-1]:
            d = d[k]
        d[path[-1]] = value(d[path[-1]]) if callable(value) else value
    return mut


NEGATIVE = [  # (name, the check that must fail, mutation)
    ("missing reach output", check_reach, _set(["reach", "sweep"], None)),
    ("missing rare counts", check_reach, _set(["rare"], None)),
    ("eligible spec without agent", check_agents_exist, None),
    ("wrong spec hash", check_agent_records, _set(["agents", "ckpt", "spec_blob"], "deadbeef")),
    ("spec changed during agent", check_agent_records,
     _set(["agents", "defrag", "spec_blob_at_impl"], "0" * 40)),
    ("missing record", check_agent_records, _set(["agents", "sweep", "readme"], None)),
    ("wrong model", check_agent_records,
     _set(["agents", "sweep", "readme"], lambda r: r.replace(MODEL, "claude-sonnet-5-5"))),
    ("prompt differs outside the table", check_prompts,
     _set(["agents", "placement", "prompt_txt"], lambda p: p.replace("Write it once.", "Write it."))),
    ("wrong prompt blob", check_prompts, _set(["prompt_blob"], "0" * 40)),
    ("driver after its agent", check_driver_order,
     _set(["agents", "placement", "drivers_before_start"], [False, True])),
    ("pair not named before agent", check_model_pairs,
     _set(["agents", "admit", "cands_at_start"], "")),
    ("too many driver fixes", check_counts, _set(["agents", "ckpt", "driver_fixes"], 3)),
    ("too many repairs", check_counts, _set(["agents", "ckpt", "repairs"], 4)),
    ("rows reordered", check_rows, None),
    ("shared action body", check_shares,
     _set(["bodies", "defrag"], lambda b: dict(b, copy="BODY-OF-HINTS"))),
    ("transitive share", check_shares, None),
    ("listed after measure", check_listing,
     _set(["listing", "placement"], lambda v: (v[0], ""))),
    ("missing admission test", check_clean, _set(["clean", "sweep"], None)),
    ("admission test at other blobs", check_clean, _set(["clean", "sweep", "same_blobs"], False)),
    ("admission test missing an arm", check_clean, _set(["clean", "sweep", "arms"], ["d60", "d300", "w60"])),
    ("admission test without families", check_clean, _set(["clean", "sweep", "families"], False)),
    ("driver commit while agent ran", check_counts, _set(["agents", "admit", "driver_during"], ["x"])),
    ("no times recorded", check_agent_records,
     _set(["agents", "ckpt", "readme"], lambda r: re.sub(r"(?m)^- Time:.*$", "", r))),
    ("admission test false alarm", check_clean,
     _set(["clean", "sweep"], {"commit": "0" * 40, "same_blobs": True, "alarms": [1],
                              "arms": list(CLEAN_ARMS), "families": True})),
]


def _transitive(f):
    """defrag shares with sweep only; sweep shares with hints."""
    sweep_body = next(iter(f["bodies"]["sweep"].values()))
    f["bodies"]["defrag"] = dict(f["bodies"]["defrag"], copy=sweep_body)
    f["bodies"]["sweep"] = dict(f["bodies"]["sweep"], only_sweep="X-UNIQUE")


def run_fixtures(f):
    errs = []
    for name, chk, mut in NEGATIVE:
        g = copy.deepcopy(f)
        if name == "shared action body":
            hb = next(iter(g["bodies"]["hints"].values()))
            g["bodies"]["defrag"] = dict(g["bodies"]["defrag"], copy=hb)
        elif name == "transitive share":
            _transitive(g)
            # make the sweep-defrag link the only path from hints to defrag
            g["bodies"]["defrag"] = {k: v for k, v in g["bodies"]["defrag"].items()
                                     if v not in set(g["bodies"]["hints"].values())}
        elif name == "eligible spec without agent":
            # buddy (not pending) made eligible: the gate passes and it has a rare guards goal.
            t = LISTED["buddy"]["reach"]["small"]
            g["reach"][t] = dict(g["reach"][t] or {}, passes_gate=True)
            g["rare"][t] = dict(g["rare"].get(t, {}), guards={"rare": 1, "zero": 0})
        elif name == "rows reordered":
            rows = table_rows(g["cands_head"], "## Specs")
            g["cands_head"] = g["cands_head"].replace(rows[0], "@@").replace(rows[1], rows[0]).replace("@@", rows[1])
        elif name.startswith("missing admission") or name.startswith("admission test"):
            g["clean"] = {m: {"commit": "0" * 40, "same_blobs": True, "alarms": [],
                              "arms": list(CLEAN_ARMS), "families": True} for m in AGENTS}
            mut(g)
        else:
            mut(g)
        if not chk(g):
            errs.append(f"fixture '{name}' was not rejected by {chk.__name__}")
    return errs


def close(a, b):
    if isinstance(a, float) or isinstance(b, float):
        return isinstance(a, (int, float)) and isinstance(b, (int, float)) and abs(a - b) <= 1e-9 * max(1.0, abs(b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(close(a[k], b[k]) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))
    return a == b


def compare18(got, want):
    """The fields of report18.json the hand computation pins."""
    errs = []
    for fam, w in want["B"].items():
        g = got["B"][fam]
        if g["result"] != w["result"]:
            errs.append(f"{fam}: result {g['result']}, expected {w['result']}")
        if g["sufficiency"]["counting_targets"] != w["counting_targets"]:
            errs.append(f"{fam}: counting targets {g['sufficiency']['counting_targets']}")
        if g["seed"] != want["seed"] + fam:
            errs.append(f"{fam}: stream seed {g['seed']}")
        if w["result"] == "insufficient":
            continue
        if g["corrected_real"] != w["corrected_real"]:
            errs.append(f"{fam}: corrected real {g['corrected_real']}")
        for name in ("without_hints", "with_hints"):
            for k, v in w[name].items():
                if not close(g[name].get(k), v):
                    errs.append(f"{fam} {name} {k}: {g[name].get(k)!r}, expected {v!r}")
    for fam, v in want["verdict"].items():
        if {k: got["verdict"][fam][k] for k in v} != v:
            errs.append(f"verdict {fam}: {got['verdict'][fam]}")
    if got.get("equiv_fams") != want["equiv_fams"]:
        errs.append(f"equiv_fams {got.get('equiv_fams')}")
    return errs


def positive_fixture():
    """eval/fixtures18/{a,b}: synthetic runs; report3c.py --addendum must reproduce the
    hand-computed fields of each expected/report18.json."""
    errs = []
    for name in ("a", "b"):
        d = EVAL / "fixtures18" / name
        if not (d / "expected" / "report18.json").exists():
            errs.append(f"no positive fixture {name}")
            continue
        p = subprocess.run([sys.executable, "-I", str(EVAL / "report3c.py"), "--addendum",
                            "--eval", str(d), "--json-only"], capture_output=True, text=True)
        if p.returncode != 0:
            errs.append(f"positive fixture {name}: report3c.py --addendum failed: {p.stderr.strip()[-400:]}")
            continue
        got = json.loads((d / "report18.json").read_text())
        (d / "report18.json").unlink()
        (d / "report18.md").unlink(missing_ok=True)
        want = json.loads((d / "expected" / "report18.json").read_text())
        errs += [f"positive fixture {name}: {e}" for e in compare18(got, want)]
    return errs


def refusal_fixtures():
    """Each refusal of `report3c.py --addendum` and `run3c.sh --addendum`, in a scratch clone
    of HEAD made to violate it; each must be refused."""
    import os
    import tempfile
    errs = []
    with tempfile.TemporaryDirectory() as tmp:
        clone = Path(tmp) / "c"
        subprocess.run(["git", "clone", "-q", str(ROOT), str(clone)], check=True)

        def sh(*a):
            return subprocess.run(list(a), cwd=clone, capture_output=True, text=True)

        def commit(msg):
            sh("git", "-c", "user.name=f", "-c", "user.email=f@f", "commit", "-qam", msg)

        def gone(path):
            if (clone / path).exists():
                sh("git", "rm", "-rq", path)
                commit("fixture: remove " + path)

        def run3c(stage):
            env = dict(os.environ, SPOCK_BIN="/bin/false")
            return subprocess.run(["bash", "eval/run3c.sh", "--addendum", stage], cwd=clone,
                                  capture_output=True, text=True, env=env)

        # report3c.py: stage-3 runs committed before triage18.json.
        gone("eval/triage18.json")
        r = clone / "eval" / "runs" / "sweep-seeds0-49"
        r.mkdir(parents=True, exist_ok=True)
        (r / "x.jsonl").write_text("{}\n")
        sh("git", "add", "-f", str(r / "x.jsonl"))
        commit("fixture: early stage-3 run")
        (clone / "eval" / "triage18.json").write_text("{}\n")
        sh("git", "add", "eval/triage18.json")
        commit("fixture: late triage")
        p = sh(sys.executable, "-I", "eval/report3c.py", "--addendum", "--json-only")
        if p.returncode == 0 or "committed before triage18.json" not in p.stderr:
            errs.append("fixture 'stage-3 runs before triage' was not refused by report3c.py")
        # run3c.sh: each stage's refusal.
        cases = []
        (clone / "eval" / "clean18").mkdir(exist_ok=True)
        for m in AGENTS:
            (clone / "eval" / "clean18" / f"{m}.json").write_text("{}")
        cases.append(("clean", "admission test runs once"))
        (clone / "eval" / "measure" / "hints_v3.jsonl").write_text("")
        cases.append(("measure", "measures are final"))
        for stage, msg in cases:
            p = run3c(stage)
            if p.returncode != 3 or msg not in p.stdout:
                errs.append(f"fixture '{stage} overwrite' was not refused by run3c.sh")
        (clone / "eval" / "measure" / "hints_v3.jsonl").unlink()
        sh("git", "rm", "-q", "--ignore-unmatch", "eval/measure/hints_v3.jsonl")
        commit("fixture: no measure")
        p = run3c("base")
        if p.returncode != 3 or "stage 1 waits" not in p.stdout:
            errs.append("fixture 'stage 1 before measures' was not refused by run3c.sh")
        gone("eval/triage18.json")
        for stage in ("sufficiency", "replay"):
            p = run3c(stage)
            if p.returncode != 3 or "triage18.json first" not in p.stdout:
                errs.append(f"fixture '{stage} before triage' was not refused by run3c.sh")
        (clone / "eval" / "triage18.json").write_text("{}\n")
        sh("git", "add", "eval/triage18.json")
        commit("fixture: triage")
        gone("eval/sufficiency18.json")
        p = run3c("replay")
        if p.returncode != 3 or "sufficiency18.json first" not in p.stdout:
            errs.append("fixture 'replay before sufficiency' was not refused by run3c.sh")
    return errs


def main():
    pre = "--pre" in sys.argv
    me = hashlib.sha1(b"blob %d\0" % len(Path(__file__).read_bytes()) + Path(__file__).read_bytes()).hexdigest()
    errs = []
    if not pre and "--fixtures-only" not in sys.argv:
        rec = EVAL / "check18.pre.json"
        if not rec.exists():
            errs.append("no eval/check18.pre.json (run --pre first)")
        elif json.loads(rec.read_text())["check18_blob"] != me:
            errs.append("check18.py differs from the copy its latest --pre run used")
    f = gather()
    if "--fixtures-only" not in sys.argv:
        for chk in PRE_CHECKS if pre else ALL_CHECKS:
            errs += chk(f)
    errs += run_fixtures(f)
    errs += refusal_fixtures()
    errs += positive_fixture()
    for e in errs:
        print("FAIL", e)
    if pre and not errs:
        (EVAL / "check18.pre.json").write_text(json.dumps(
            {"check18_blob": me, "head": f["head"], "eligible": eligible(f)}, indent=1) + "\n")
    print("check18:", "ok" if not errs else f"{len(errs)} failures")
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main())
