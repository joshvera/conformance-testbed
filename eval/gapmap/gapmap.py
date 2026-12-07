#!/usr/bin/env python3
"""Model-gap map: which parts of a model are missing, ranked by what is at stake.

    gapmap.py --walk EXE=PROFDATA [...] --ref EXE=PROFDATA [...] --src DIR_OR_FILE [...]
              [--spec FILE ...] [--driver FILE ...] [--mutants FILE] [--json OUT] [--top N]

Inputs are LLVM source-based coverage (`-C instrument-coverage`, merged `.profdata`):

- `--walk`: the implementation's coverage under the model's own tests (Spock walks, probes,
  cases). This is what the model can drive.
- `--ref`: coverage under a reference workload that is known to matter: the system's own
  test suite, an integration run, production traces. This says the code is reachable.
- `--mutants`: optional JSON list of `{"id", "file", "line", "col", "ref_kill", "walk_kill"}`.
  A mutant the reference kills and the walks miss is a unit of stake.

Output: a ranked list of *frontiers*. A frontier is the outermost block of code that the walks
never execute (and the reference does), headed by the decision that the walks never take: an
`if`/`match` arm in executed code, or, for a function the walks never call, its call sites
(recursively), or none (an entry point the driver never calls). A gap region's charge sums to
1 over its frontiers: a function never called is charged to the frontiers of its call sites,
split evenly, and an unexecuted closure where it is written. Regions no frontier can take (a
cycle no executed code reaches) are counted in `lost_regions`. Each frontier carries its head text, the *concepts* in it (identifiers:
message kinds, config flags, enum variants, fields, called functions), whether each concept
occurs in the spec, and its stake: mutants, then reference-covered lines.

Concepts then group frontiers into *areas*: each frontier joins the area of its most specific
concept that no spec mentions (else its first concept). The areas, ranked by stake, are the
suggestion of what to model next; the frontier list is the evidence an agent reads to decide
how. The tool is exact and deterministic: same profiles, same answer. Naming areas well and
judging the cost of modelling one is the agent's part (Spockular).
"""
import argparse
import collections
import json
import pathlib
import re
import subprocess
import sys

# Words that are syntax or too generic to name a modelling concept.
STOP = set("""
self Self if else match let mut return true false None Some Ok Err ref as in for while loop
break continue fn pub use crate super mod impl where unwrap expect clone into iter len
is_empty is_some is_none get set get_mut to_vec map and_then ok_or unwrap_or contains
contains_key insert remove push first last cmp max min debug info warn error trace fatal
logger fmt format new default u64 usize i64 bool String Vec Option Result Box m e r x
""".split())

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


def llvm(tool):
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    host = re.search(r"host: (\S+)", subprocess.check_output(["rustc", "-vV"], text=True))[1]
    p = pathlib.Path(sysroot, "lib/rustlib", host, "bin", tool)
    return str(p) if p.exists() else tool


def export(exe, prof):
    out = subprocess.check_output([llvm("llvm-cov"), "export", "-format=text",
                                   "-skip-expansions", "-instr-profile", prof, exe])
    return json.loads(out)["data"][0]["functions"]


ALIAS = []


def canon(path):
    p = str(pathlib.Path(path).resolve())
    for old, new in ALIAS:
        if p.startswith(old):
            return new + p[len(old):]
    return p


def load(specs, files):
    """Region counts keyed by (file, start, end), summed over profiles, binaries and generic
    instantiations, and the functions' extents per file."""
    count = collections.Counter()
    fns = collections.defaultdict(set)
    for spec in specs:
        exe, _, prof = spec.partition("=")
        for f in export(exe, prof):
            for r in f["regions"]:
                if r[7] != 0:  # code regions only (not skipped, gap or expansion)
                    continue
                path = canon(f["filenames"][r[5]])
                if path not in files:
                    continue
                count[path, (r[0], r[1]), (r[2], r[3])] += r[4]
            rs = [r for r in f["regions"] if r[7] == 0 and canon(f["filenames"][r[5]]) in files]
            if rs:
                path = canon(f["filenames"][rs[0][5]])
                fns[path].add((min((r[0], r[1]) for r in rs), max((r[2], r[3]) for r in rs)))
    return count, fns


class Source:
    def __init__(self, path):
        self.path = path
        self.lines = pathlib.Path(path).read_text().split("\n")

    def text(self, lo, hi):
        (l1, c1), (l2, c2) = lo, hi
        if l1 == l2:
            return self.lines[l1 - 1][c1 - 1:c2 - 1]
        return "\n".join([self.lines[l1 - 1][c1 - 1:], *self.lines[l1:l2 - 1],
                          self.lines[l2 - 1][:c2 - 1]])

    def head(self, at):
        """The decision guarding a block starting at `at`: the whole statement or match arm
        around it, from the line after the last one ending in `;`, `{`, `}` or `,`, up to the
        `{` or `=>` that opens the block."""
        line, col = at
        k = line
        if not re.search(r"[A-Za-z_]", self.lines[line - 1][:col - 1]):
            while k > 1 and not self.lines[k - 2].strip():
                k -= 1
            k = max(1, k - 1) if not re.search(r"[A-Za-z_]", self.lines[line - 1][:col - 1]) \
                and self.lines[line - 1][:col - 1].strip() in ("", "{", "=>") else k
        while k > 1 and not self.lines[k - 2].split("//")[0].rstrip().endswith((";", "{", "}", ",")):
            k -= 1
        end = line
        while end < len(self.lines) and not re.search(r"(\{|=>)\s*(//.*)?$", self.lines[end - 1]) \
                and end - line < 6:
            end += 1
        h = " ".join(s.split("//")[0].strip() for s in self.lines[k - 1:end])
        h = re.sub(r"\s+", " ", h).strip()
        return k, h[:200]

    def test_from(self):
        """The first line of a `#[cfg(test)]` module: test code is not system behaviour."""
        for i, l in enumerate(self.lines, 1):
            if l.strip() == "#[cfg(test)]" and i < len(self.lines) and \
                    re.match(r"\s*(pub )?mod ", self.lines[i]):
                return i
        return len(self.lines) + 1

    def fn_name(self, line):
        for k in range(line, max(0, line - 6), -1):
            m = re.search(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", self.lines[k - 1])
            if m:
                return m[1]
        return None

    def owner(self, line):
        """The `impl` block (type) holding `line`, for a qualified function name."""
        for k in range(line, 0, -1):
            m = re.match(r"\s*impl(?:<[^>]*>)?\s+(?:[A-Za-z_:<>, ]+\s+for\s+)?([A-Za-z_][A-Za-z0-9_]*)",
                         self.lines[k - 1])
            if m:
                return m[1]
            if re.match(r"(pub )?(fn|mod|struct|enum|trait) ", self.lines[k - 1]) and k != line:
                if self.lines[k - 1].startswith(("pub fn", "fn")):
                    return None
        return None


def concepts(head):
    """Identifiers in a decision that could name a modelling concept."""
    out = []
    for w in IDENT.findall(head):
        if w in STOP or len(w) < 3 or w.isupper() and len(w) < 4:
            continue
        if w not in out:
            out.append(w)
    return out


def norm(w):
    return re.sub(r"[^a-z0-9]", "", w.lower())


def specificity(w):
    """Prefer message kinds and enum variants, then flags and fields, then calls."""
    if re.match(r"Msg[A-Z]", w):
        return 4
    if w[0].isupper():
        return 3
    if "_" in w:
        return 2
    return 1


class Map:
    def __init__(self, a):
        files = set()
        for s in a.src:
            p = pathlib.Path(s).resolve()
            files |= {str(f) for f in (p.rglob("*.rs") if p.is_dir() else [p])}
        self.src = {f: Source(f) for f in sorted(files)}
        self.walk, wf = load(a.walk, files)
        self.ref, rf = load(a.ref, files)
        cut = {f: self.src[f].test_from() for f in files}
        self.fns = {f: sorted(e for e in wf[f] | rf[f] if e[0][0] < cut[f]) for f in files}
        spec_text = " ".join(pathlib.Path(s).read_text() for s in a.spec)
        driver_text = " ".join(pathlib.Path(s).read_text() for s in a.driver)
        self.spec_words = {norm(w) for w in IDENT.findall(spec_text)}
        self.driver_words = {norm(w) for w in IDENT.findall(driver_text)}
        self.regions = collections.defaultdict(list)
        for key in set(self.walk) | set(self.ref):
            f, lo, hi = key
            self.regions[f].append((lo, hi, self.walk[key], self.ref[key]))
        self.byfn = collections.defaultdict(list)
        for f in self.regions:
            self.regions[f].sort()
            for r in self.regions[f]:
                ext = self.fn_of(f, r[0])
                if ext:
                    self.byfn[f, ext].append(r)
        self.memo = {}
        self.cuts = 0
        self.tests_from = {f: self.src[f].test_from() for f in self.src}
        self.calls = collections.defaultdict(list)
        call = re.compile(r"(?<![A-Za-z0-9_])([A-Za-z_][A-Za-z0-9_]*)\s*(?:::<[^>]*>)?\(")
        for f, s in self.src.items():
            for i, line in enumerate(s.lines, 1):
                code = line.split("//")[0]
                for m in call.finditer(code):
                    if not re.search(r"\bfn\s+$", code[:m.start()]):
                        self.calls[m[1]].append((f, (i, m.start() + 1)))

    def fn_of(self, f, at):
        best = None
        for lo, hi in self.fns[f]:
            if lo <= at <= hi and (best is None or lo >= best[0]):
                best = (lo, hi)
        return best

    def fn_regions(self, f, ext):
        return self.byfn.get((f, ext), [])

    def outermost_gap(self, f, r):
        """The outermost walk-unexecuted region of r's function that contains r."""
        ext = self.fn_of(f, r[0])
        rs = self.fn_regions(f, ext)
        cands = [g for g in rs if g[2] == 0 and g[0] <= r[0] and r[1] <= g[1]]
        return min(cands, key=lambda g: (g[0], (-g[1][0], -g[1][1])))

    def entry(self, f, ext):
        rs = self.fn_regions(f, ext)
        top = [r for r in rs if r[0] == ext[0]]
        return max((r[2] for r in top), default=0), max((r[3] for r in top), default=0)

    def call_sites(self, name, defn):
        return self.calls.get(name, [])

    def region_at(self, f, at):
        ext = self.fn_of(f, at)
        rs = self.fn_regions(f, ext) if ext else self.regions[f]
        inside = [r for r in rs if r[0] <= at < r[1]]
        return max(inside, key=lambda r: r[0]) if inside else None

    def build(self):
        """Frontiers: key -> record; charge: (file, region) -> {frontier key: weight}."""
        self.frontiers = {}
        self.charge = {}
        self.uncalled = {}
        for f in self.src:
            for ext in self.fns[f]:
                w, _ = self.entry(f, ext)
                if w == 0:
                    self.uncalled[f, ext] = None
        for f in self.src:
            for r in self.regions[f]:
                if r[2] == 0 and self.fn_of(f, r[0]):
                    self.charge[f, r] = self.attribute(f, r, set())
        for key in self.frontiers:
            self.frontiers[key]["via"] = set()
        defs = collections.Counter(self.src[f].fn_name(e[0][0]) for f in self.src for e in self.fns[f])
        for (f, ext), _ in self.uncalled.items():
            rs = [r for r in self.fn_regions(f, ext) if r[3] > 0]
            name = self.src[f].fn_name(ext[0][0])
            if not rs or defs[name] > 1 or name in STOP:
                continue
            for k in self.charge.get((f, rs[0]), {}):
                self.frontiers[k]["via"].add(self.qual(f, ext))

    def parent_of(self, f, ext):
        """The function extent strictly holding `ext` (a closure's enclosing function)."""
        outer = [e for e in self.fns[f] if e != ext and e[0] <= ext[0] and ext[1] <= e[1]]
        return max(outer, key=lambda e: e[0]) if outer else None

    def add(self, key, **fr):
        if key not in self.frontiers:
            self.frontiers[key] = fr
        return {key: 1.0}

    def attribute(self, f, r, seen):
        """Frontier keys and weights (summing to 1) for an unexecuted region, or {} when the
        region belongs to no function or only a cut cycle reaches it."""
        ext = self.fn_of(f, r[0])
        if ext is None:
            return {}
        s = self.src[f]
        w, _ = self.entry(f, ext)
        if w > 0:
            g = self.outermost_gap(f, r)
            line, head = s.head(g[0])
            return self.add(("branch", f, line), kind="branch", file=f, line=line, head=head,
                            function=self.qual(f, ext), anchor=[f, *g[0], *g[1]])
        if (f, ext) in self.memo:
            return self.memo[f, ext]
        top = min(self.fn_regions(f, ext))
        parent = self.parent_of(f, ext)
        if parent is not None:
            # an unexecuted closure: charged where it is written
            pr = [x for x in self.fn_regions(f, parent) if x[0] <= ext[0] < x[1]]
            pr = max(pr, key=lambda x: x[0]) if pr else None
            if pr is not None and pr[2] == 0:
                out = self.attribute(f, pr, seen)
            else:  # the closure is built but never called
                line, head = s.head(ext[0])
                out = self.add(("closure", f, ext[0][0]), kind="closure", file=f,
                               line=ext[0][0], head=head, function=self.qual(f, parent),
                               anchor=[f, *top[0], *top[1]])
            self.memo[f, ext] = out
            return out
        # the whole function is unexecuted: charge its call sites' frontiers
        name = s.fn_name(ext[0][0])
        if (f, ext) in seen or name is None:
            if name is not None:
                self.cuts += 1
            return {}
        cuts0 = self.cuts
        seen = seen | {(f, ext)}
        sites = []
        for cf, at in self.call_sites(name, (f, ext)):
            if cf in self.tests_from and at[0] >= self.tests_from[cf]:
                continue  # a call from a test module
            cr = self.region_at(cf, at)
            if cr is None or cr[2] > 0:
                continue  # an executed call site calls some other function of this name
            if self.fn_of(cf, at) == ext and cf == f:
                continue  # recursion
            sites.append((cf, cr))
        subs = [x for x in (self.attribute(cf, cr, seen) for cf, cr in sites) if x]
        out = collections.Counter()
        for sub in subs:
            for k, v in sub.items():
                out[k] += v / len(subs)
        if not out:
            if self.cuts > cuts0 and seen != {(f, ext)}:
                return {}  # only a cycle reaches it so far: decided at the cycle's entry
            out = self.add(("entry", f, ext[0][0]), kind="entry", file=f, line=ext[0][0],
                           head=f"fn {self.qual(f, ext)}", function=self.qual(f, ext),
                           anchor=[f, *top[0], *top[1]])
        out = dict(out)
        if self.cuts == cuts0 or seen == {(f, ext)}:
            self.memo[f, ext] = out
        return out

    def qual(self, f, ext):
        s = self.src[f]
        name = s.fn_name(ext[0][0]) or "?"
        own = s.owner(ext[0][0])
        return f"{own}::{name}" if own else name

    def lines_of(self, f, r):
        (l1, _), (l2, _) = r[0], r[1]
        return range(l1, l2 + 1)

    def score(self, mutants):
        rec = collections.defaultdict(lambda: {"ref_lines": 0.0, "dead_lines": 0.0,
                                               "mutants": 0.0, "mutant_ids": [], "regions": 0})
        # lines: a line counts once, for the innermost gap region holding it
        for (f, ext), rs in self.byfn.items():
            lines = self.src[f].lines
            inner = [e for e in self.fns[f] if e != ext and ext[0] <= e[0] and e[1] <= ext[1]]
            for ln in range(ext[0][0], ext[1][0] + 1):
                if any(e[0][0] < ln <= e[1][0] for e in inner):
                    continue  # a closure's own lines are scored with the closure
                text = lines[ln - 1]
                if not text.strip() or text.strip().startswith("//"):
                    continue
                at = (ln, len(text) - len(text.lstrip()) + 1)
                inside = [r for r in rs if r[0] <= at < r[1]]
                if not inside:
                    continue
                r = max(inside, key=lambda r: r[0])
                if r[2] != 0:
                    continue
                for k, wt in self.charge.get((f, r), {}).items():
                    rec[k]["ref_lines" if r[3] > 0 else "dead_lines"] += wt
            for r in self.regions[f]:
                if r[2] == 0:
                    for k, wt in self.charge.get((f, r), {}).items():
                        rec[k]["regions"] += wt
        unplaced, unknown = [], []
        for m in mutants:
            if not (m["ref_kill"] and not m["walk_kill"]):
                continue
            f = str(pathlib.Path(m["file"]).resolve())
            p = (m["line"], m["col"])
            r = self.region_at(f, p)
            if m.get("how") == "next":  # a match arm: its body, the first region after it
                ext = self.fn_of(f, p)
                after = [x for x in self.fn_regions(f, ext) if x[0] >= p] if ext else []
                r = min(after) if after else None
            if r is None:
                ext = self.fn_of(f, (m["line"], m["col"]))
                before = [x for x in self.fn_regions(f, ext)
                          if x[1] <= (m["line"], m["col"])] if ext else []
                r = max(before, key=lambda x: x[1]) if before else None
            if r is None:
                unknown.append(m["id"])
                continue
            if r[2] > 0:
                unplaced.append(m["id"])  # walks executed its code: an observation gap
                continue
            if not self.charge.get((f, r)):
                unknown.append(m["id"])
                continue
            for k, wt in self.charge.get((f, r), {}).items():
                rec[k]["mutants"] += wt
                rec[k]["mutant_ids"].append(m["id"])
        return rec, unplaced, unknown

    def report(self, mutants):
        rec, unplaced, self.unknown = self.score(mutants)
        out = []
        for key, fr in self.frontiers.items():
            st = rec.get(key)
            if not st or st["ref_lines"] + st["mutants"] == 0:
                continue
            cs = concepts(fr["head"]) if fr["kind"] == "branch" else [fr["function"].split("::")[-1]]
            out.append({**fr, "key": key, "file": str(pathlib.Path(fr["file"]).name),
                        "via": sorted(fr["via"]),
                        "concepts": [{"name": c, "in_spec": norm(c) in self.spec_words,
                                      "in_driver": norm(c) in self.driver_words} for c in cs],
                        "mutants": round(st["mutants"], 2), "mutant_ids": sorted(set(st["mutant_ids"])),
                        "ref_lines": round(st["ref_lines"], 1), "dead_lines": round(st["dead_lines"], 1)})
        out.sort(key=lambda x: (-x["mutants"], -x["ref_lines"]))
        return out, unplaced


def split_words(name):
    name = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name)
    return [w.lower() for w in name.split("_") if len(w) >= 3]


WORD_STOP = set("""msg get set the and has fn raft core node new step self for with from into
mut type ref ret none some len inner try""".split())


def words(frs, spec_words):
    """Stake per word of a concept or a function the frontier names, for words no spec
    identifier contains: the coarse areas (snapshot, read index, group commit...)."""
    spec_parts = set()
    for w in spec_words:
        spec_parts.add(w)
    acc = collections.defaultdict(lambda: {"mutants": set(), "ref_lines": 0.0, "frontiers": 0})
    for fr in frs:
        names = [c["name"] for c in fr["concepts"]] + fr["via"] + [fr["function"].split("::")[-1]]
        ws = set()
        for n in names:
            for w in split_words(n.split("::")[-1]):
                if w not in WORD_STOP and not any(w in p for p in spec_parts):
                    ws.add(w)
        for w in ws:
            acc[w]["mutants"] |= set(fr["mutant_ids"])
            acc[w]["ref_lines"] += fr["ref_lines"]
            acc[w]["frontiers"] += 1
    out = [{"word": w, "mutants": len(v["mutants"]), "ref_lines": round(v["ref_lines"], 1),
            "frontiers": v["frontiers"], "mutant_ids": sorted(v["mutants"])} for w, v in acc.items()]
    out.sort(key=lambda x: (-x["mutants"], -x["ref_lines"]))
    return out


TEST_STOP = {"test", "tests", "with", "and", "the", "when", "should", "case", "cases",
             "integration", "test_raft", "raft"}


def test_words(name):
    leaf = name.split("::")[-1]
    return {w for w in re.split(r"[_:]+", leaf.lower()) if len(w) >= 3 and w not in TEST_STOP}


def features(frs, pertest, charged, threshold=0.5):
    """Group frontiers by which reference tests execute them (software reconnaissance, Wilde
    and Scully 1995): a frontier joins the first group, in stake order, whose seed's tests
    overlap its own by Jaccard >= threshold. A group is named by the test-name words most
    over-represented among its tests."""
    hits = collections.defaultdict(set)
    for t, rs in pertest.items():
        for r in rs:
            hits[tuple(r)].add(t)
    all_words = collections.Counter(w for t in pertest for w in test_words(t))
    n = len(pertest)
    groups = []
    for fr in frs:
        T = set()
        for r in charged.get(fr["key"], []):
            T |= hits.get(r, set())
        fr["tests"] = len(T)
        for g in groups:
            if T and len(T & g["seed"]) / len(T | g["seed"]) >= threshold:
                g["members"].append(fr)
                g["tests"] |= T
                break
        else:
            groups.append({"seed": T, "tests": set(T), "members": [fr]})
    out = []
    for g in groups:
        U = g["tests"]
        cw = collections.Counter(w for t in U for w in test_words(t))
        lift = {w: (c / len(U)) / (all_words[w] / n) for w, c in cw.items() if c >= 2} if U else {}
        name = sorted(lift, key=lambda w: (-lift[w], -cw[w]))[:3]
        ids = set().union(*[set(f["mutant_ids"]) for f in g["members"]])
        out.append({"feature": " ".join(name) if name else ("(no reference test)" if not U else "(broad)"),
                    "mutants": len(ids), "ref_lines": round(sum(f["ref_lines"] for f in g["members"]), 1),
                    "tests": len(U), "example_tests": sorted(U, key=lambda t: len(t))[:4],
                    "frontiers": [f'{f["file"]}:{f["line"]}' for f in g["members"]],
                    "functions": sorted({f["function"] for f in g["members"]}),
                    "in_spec_concepts": sorted({c["name"] for f in g["members"] for c in f["concepts"] if c["in_spec"]}),
                    "mutant_ids": sorted(ids)})
    out.sort(key=lambda x: (-x["mutants"], -x["ref_lines"]))
    return out


def pinned_config(struct_src, driver_src, struct="Config"):
    """Config fields the driver never varies: {field: value as written, or "default"}. A field
    the driver sets from anything but a literal (a node id, a model constant) varies."""
    text = pathlib.Path(struct_src).read_text()
    m = re.search(r"pub struct " + struct + r"\s*\{(.*?)\n\}", text, re.S)
    fields = re.findall(r"^\s*pub (\w+):", m[1], re.M)
    drv = pathlib.Path(driver_src).read_text()
    lit = re.compile(r"^(true|false|-?[0-9_]+|[A-Za-z_:]*NO_LIMIT|[A-Z][A-Za-z]*::[A-Z]\w*)$")
    out = {f: "default" for f in fields}
    for body in re.findall(struct + r"\s*\{(.*?)\.\.Default::default\(\)", drv, re.S):
        for f, v in re.findall(r"^\s*(\w+):\s*([^,\n]+),", body, re.M):
            if f in out:
                out[f] = v.strip() if lit.match(v.strip()) else None
    return {f: v for f, v in out.items() if v is not None}


def field_names(f):
    """Names a config field goes by in code: itself, and without its last word when two words
    remain (`read_only_option` -> `read_only`, `max_inflight_msgs` -> `max_inflight`)."""
    parts = f.split("_")
    return {f} | ({"_".join(parts[:-1])} if len(parts) >= 3 else set())


def config_tags(text, pinned):
    found = []
    for f in pinned:
        if "_" not in f:
            continue  # a one-word field (`applied`) is too common a word to tag code by
        if any(re.search(r"(?<![A-Za-z0-9_])(set_)?" + re.escape(n) + r"(?![A-Za-z0-9_])", text)
               for n in field_names(f)):
            found.append(f)
    return sorted(found)


def test_bodies(test_src):
    """Test function bodies by name (the last path segment): `fn test_x() { ... }`."""
    out = {}
    for p in [pathlib.Path(t) for t in test_src]:
        for f in (p.rglob("*.rs") if p.is_dir() else [p]):
            text = f.read_text()
            for m in re.finditer(r"\bfn (test_\w+)\s*\(", text):
                i = text.find("{", m.end())
                depth, j = 0, i
                while j < len(text):
                    depth += {"{": 1, "}": -1}.get(text[j], 0)
                    if depth == 0:
                        break
                    j += 1
                out[m[1]] = text[i:j]
    return out


def kill_features(mutants, kills, pertest_names, threshold=0.3):
    """Group stake mutants by the reference tests that kill them (seed Jaccard), labelled by
    over-represented test-name words. Unlike coverage, a killing test names the feature a
    mutant in shared code needs."""
    all_words = collections.Counter(w for t in pertest_names for w in test_words(t))
    n = max(1, len(pertest_names))
    # a test that kills many mutants (an end-to-end check) says little about which feature a
    # mutant needs: keep each mutant's three most specific killing tests
    freq = collections.Counter(t for m in mutants for t in kills.get(m["id"], []))
    groups = []
    for m in mutants:
        K = set(sorted(kills.get(m["id"], []), key=lambda t: (freq[t], t))[:3])
        if not K:
            continue
        for g in groups:
            if len(K & g["seed"]) / len(K | g["seed"]) >= threshold:
                g["ids"].append(m["id"])
                g["tests"].update(K)
                break
        else:
            groups.append({"seed": K, "ids": [m["id"]], "tests": collections.Counter(K)})
    out = []
    for g in groups:
        cw = collections.Counter()
        for t, c in g["tests"].items():
            for w in test_words(t):
                cw[w] += c
        tot = sum(g["tests"].values())
        lift = {w: (c / tot) / max(all_words[w] / n, 1 / n) for w, c in cw.items()}
        name = sorted(lift, key=lambda w: (-lift[w] * min(cw[w], 3), w))[:3]
        out.append({"feature": " ".join(name), "ids": sorted(g["ids"]),
                    "tests": [t for t, _ in g["tests"].most_common(4)]})
    return out


def area_of(fr):
    """A frontier's area: its most specific concept the spec lacks, else its most specific."""
    cs = fr["concepts"]
    if not cs:
        return fr["function"]
    absent = [c for c in cs if not c["in_spec"]]
    pool = absent or cs
    best = max(pool, key=lambda c: specificity(c["name"]))
    return best["name"]


def areas(frs):
    acc = collections.defaultdict(lambda: {"mutants": 0.0, "ref_lines": 0.0, "frontiers": [],
                                           "in_spec": None, "mutant_ids": set()})
    for fr in frs:
        a = area_of(fr)
        x = acc[a]
        x["mutants"] += fr["mutants"]
        x["ref_lines"] += fr["ref_lines"]
        x["mutant_ids"] |= set(fr["mutant_ids"])
        x["frontiers"].append(f'{fr["file"]}:{fr["line"]}')
        c = next((c for c in fr["concepts"] if c["name"] == a), None)
        x["in_spec"] = c["in_spec"] if c else None
    out = [{"area": k, **{**v, "mutant_ids": sorted(v["mutant_ids"]),
                          "mutants": round(v["mutants"], 2), "ref_lines": round(v["ref_lines"], 1)}}
           for k, v in acc.items()]
    out.sort(key=lambda x: (-x["mutants"], -x["ref_lines"]))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--walk", nargs="+", required=True, help="EXE=PROFDATA")
    ap.add_argument("--ref", nargs="+", required=True, help="EXE=PROFDATA")
    ap.add_argument("--src", nargs="+", required=True)
    ap.add_argument("--spec", nargs="*", default=[])
    ap.add_argument("--driver", nargs="*", default=[])
    ap.add_argument("--mutants")
    ap.add_argument("--json")
    ap.add_argument("--pertest", help="pertest.py output: group frontiers into features")
    ap.add_argument("--jaccard", type=float, default=0.5)
    ap.add_argument("--top", type=int, default=25)
    ap.add_argument("--pinned", nargs=2, metavar=("CONFIG_RS", "DRIVER_RS"),
                    help="the Config struct's source and the driver that builds it")
    ap.add_argument("--kills", help="killtests.py output: group stake mutants by killing test")
    ap.add_argument("--tests-src", nargs="*", default=[],
                    help="reference test sources, to see which config a killing test sets")
    ap.add_argument("--alias", nargs="*", default=[],
                    help="OLD=NEW: read source paths under OLD (another checkout) as NEW")
    a = ap.parse_args()
    ALIAS.extend(tuple(x.split("=", 1)) for x in a.alias)
    m = Map(a)
    m.build()
    mutants = json.load(open(a.mutants)) if a.mutants else []
    frs, unplaced = m.report(mutants)
    ar = areas(frs)
    wd = words(frs, m.spec_words)
    pinned = pinned_config(*a.pinned) if a.pinned else {}
    kills = {}
    if a.kills:
        for line in open(a.kills):
            r = json.loads(line)
            kills[r["id"]] = r["failed"]
    bodies = test_bodies(a.tests_src) if a.tests_src else {}
    byid = {x["id"]: x for x in mutants}
    unreached = {i for f in frs for i in f["mutant_ids"]}
    stake = [x for x in mutants if x["ref_kill"] and not x["walk_kill"]]
    tags = {}
    for x in stake:
        f = str(pathlib.Path(x["file"]).resolve())
        src = m.src.get(f)
        if not src:
            continue
        ext = m.fn_of(f, (x["line"], x["col"]))
        lo = max(ext[0][0] if ext else 1, x["line"] - 8)
        hi = min(ext[1][0] if ext else len(src.lines), x["line"] + 8)
        near = "\n".join(src.lines[lo - 1:hi])
        if x.get("genre") == "FnValue" and ext:
            near = "\n".join(src.lines[ext[0][0] - 1:ext[1][0]])
        code = config_tags(near, pinned)
        test = config_tags("\n".join(bodies.get(t.split("::")[-1], "") for t in kills.get(x["id"], [])),
                           pinned)
        if code or test:
            tags[x["id"]] = {"near_code": code, "killing_tests_set": test,
                             "both": sorted(set(code) & set(test)),
                             "reached": x["id"] not in unreached}
    kf = kill_features(stake, kills, list(json.load(open(a.pertest))) if a.pertest else []) \
        if kills else []
    for g in kf:
        g["unreached"] = [i for i in g["ids"] if i in unreached]
        g["reached"] = [i for i in g["ids"] if i not in unreached]
        g["config"] = sorted({c for i in g["ids"] for c in tags.get(i, {}).get("both", [])})
    kf.sort(key=lambda g: -len(g["ids"]))
    charged = collections.defaultdict(list)
    for (f, r), ks in m.charge.items():
        for k in ks:
            charged[k].append((f, *r[0], *r[1]))
    ft = features(frs, json.load(open(a.pertest)), charged, a.jaccard) if a.pertest else []
    for fr in frs:
        fr.pop("key", None)
    if a.json:
        json.dump({"pinned_config": pinned, "config_tags": tags, "kill_features": kf,
                   "features": ft, "frontiers": frs, "areas": ar, "words": wd,
                   "reached_unkilled": unplaced, "unattributed": m.unknown,
                   "lost_regions": sum(1 for v in m.charge.values() if not v)},
                  open(a.json, "w"), indent=1)
    tot_m = sum(f["mutants"] for f in frs)
    tot_l = sum(f["ref_lines"] for f in frs)
    print(f"{len(frs)} frontiers, {len(ar)} areas; at stake {tot_m:.0f} mutants, "
          f"{tot_l:.0f} reference-covered lines; {len(unplaced)} stake mutants the walks "
          f"execute (observation, not width); {len(m.unknown)} stake mutants unattributed\n")
    print("| rank | area | in spec | mutants | ref lines | frontiers |")
    print("|---|---|---|---|---|---|")
    for i, x in enumerate(ar[:a.top], 1):
        fr = ", ".join(x["frontiers"][:4]) + (" ..." if len(x["frontiers"]) > 4 else "")
        print(f'| {i} | {x["area"]} | {"yes" if x["in_spec"] else "no"} | {x["mutants"]:g} '
              f'| {x["ref_lines"]:g} | {fr} |')
    if ft:
        print("\nFeatures (frontiers grouped by the reference tests that reach them):\n")
        print("| rank | feature (test words) | mutants | ref lines | tests | frontiers | functions |")
        print("|---|---|---|---|---|---|---|")
        for i, x in enumerate(ft[:a.top], 1):
            fn = ", ".join(f.split("::")[-1] for f in x["functions"][:5]) + (" ..." if len(x["functions"]) > 5 else "")
            print(f'| {i} | {x["feature"]} | {x["mutants"]} | {x["ref_lines"]:g} | {x["tests"]} '
                  f'| {len(x["frontiers"])} | {fn} |')
    if pinned:
        both = {i: t for i, t in tags.items() if t["both"]}
        print(f"\nPinned Config fields: {', '.join(f'{k}={v}' for k, v in sorted(pinned.items()))}")
        print(f"Stake mutants near a pinned field AND killed by a test that sets it: {len(both)} "
              f"({sum(t['reached'] for t in both.values())} reached by walks)")
        for i, t in sorted(both.items()):
            print(f"  {i} {'reached' if t['reached'] else 'unreached'}: {', '.join(t['both'])}")
    if kf:
        print("\nFeatures by killing test (stake mutants; reached = walks run the code):\n")
        print("| rank | feature (test words) | stake | unreached | reached | config | example killing tests |")
        print("|---|---|---|---|---|---|---|")
        for i, g in enumerate(kf[:a.top], 1):
            print(f'| {i} | {g["feature"]} | {len(g["ids"])} | {len(g["unreached"])} | {len(g["reached"])} '
                  f'| {", ".join(g["config"])} | {", ".join(t.split("::")[-1] for t in g["tests"][:2])} |')
    print("\nWords no spec identifier contains, by stake (mutants deduplicated):")
    print("  " + ", ".join(f'{x["word"]} {x["mutants"]}/{x["ref_lines"]:g}' for x in wd[:a.top]))
    print("\nTop frontiers:")
    for fr in frs[:a.top]:
        cs = " ".join(c["name"] + ("" if c["in_spec"] else "*") for c in fr["concepts"])
        print(f'  {fr["mutants"]:6.2f} {fr["ref_lines"]:6.1f}  {fr["file"]}:{fr["line"]} '
              f'[{fr["kind"]}] {fr["function"]}: {fr["head"][:110]}   {{{cs}}}'
              + (f' via {",".join(fr["via"][:4])}' if fr["via"] else ""))


if __name__ == "__main__":
    sys.exit(main())
