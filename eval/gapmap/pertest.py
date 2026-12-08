#!/usr/bin/env python3
"""Per-test coverage of a reference suite, for gapmap.py's feature areas.

    pertest.py --bin EXE [...] --src DIR --out FILE.json [--jobs N]

Runs every test of each libtest binary (built with `-C instrument-coverage`) in its own
process and profile, and records, per test, the code regions under --src it executed:
{"test": [[file, line_start, col_start, line_end, col_end], ...]}.
"""
import argparse, concurrent.futures, json, os, pathlib, subprocess, sys, tempfile
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from gapmap import llvm


def one(exe, name, files, tmp):
    d = pathlib.Path(tempfile.mkdtemp(dir=tmp))
    env = dict(os.environ, LLVM_PROFILE_FILE=str(d / "p-%p.profraw"))
    subprocess.run([exe, name, "--exact", "--test-threads=1"], env=env,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    raws = [str(p) for p in d.glob("*.profraw")]
    if not raws:
        return name, []
    subprocess.run([llvm("llvm-profdata"), "merge", "-sparse", "-o", str(d / "m.profdata"), *raws],
                   check=True)
    out = subprocess.check_output([llvm("llvm-cov"), "export", "-format=text", "-skip-expansions",
                                   "-instr-profile", str(d / "m.profdata"), exe, *files],
                                  stderr=subprocess.DEVNULL)
    hit = set()
    for f in json.loads(out)["data"][0]["functions"]:
        for r in f["regions"]:
            if r[7] == 0 and r[4] > 0:
                hit.add((str(pathlib.Path(f["filenames"][r[5]]).resolve()), r[0], r[1], r[2], r[3]))
    return name, sorted(hit)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", nargs="+", required=True)
    ap.add_argument("--src", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    a = ap.parse_args()
    files = [str(p.resolve()) for p in pathlib.Path(a.src).rglob("*.rs")]
    jobs = []
    for exe in a.bin:
        ls = subprocess.check_output([exe, "--list"], text=True, stderr=subprocess.DEVNULL)
        jobs += [(exe, l[:-len(": test")]) for l in ls.splitlines() if l.endswith(": test")]
    tmp = tempfile.mkdtemp()
    res = {}
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        for name, hit in ex.map(lambda j: one(j[0], j[1], files, tmp), jobs):
            res[name] = hit
    json.dump(res, open(a.out, "w"))
    print(f"{len(res)} tests, {sum(map(len, res.values()))} region hits")


if __name__ == "__main__":
    sys.exit(main())
