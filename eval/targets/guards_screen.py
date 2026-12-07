#!/usr/bin/env python3
"""Per-walk reach of each guards goal: screen.py SPEC MODEL STEPS N [w=a=1,...]"""
import json, os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
S=os.environ.get("SPOCK_BIN", "spock")
spec, model, steps, n = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
weights = sys.argv[5:]
def one(seed):
    a=[S,"check","--json","--model",model,"--cover","guards","--walk-seed",str(seed),"--walk-steps",str(steps)]
    for w in weights: a+=["--walk-weight",w]
    c=json.loads(subprocess.run(a+[spec],capture_output=True).stdout)["coverage"]
    return {f"{g['action'].split('::')[-1]}:{g['require']}:{g['form'][:2]}:{g['condition'][:24]}" for g in c["guards"] if g["status"]=="reached"}, {f"{g['action'].split('::')[-1]}:{g['require']}:{g['form'][:2]}:{g['condition'][:24]}" for g in c["guards"]}
cnt={}; allg=set()
with ThreadPoolExecutor(8) as ex:
    for r,a in ex.map(one, range(100000, 100000+n)):
        allg|=a
        for g in r: cnt[g]=cnt.get(g,0)+1
for g in sorted(allg): print(f"{cnt.get(g,0):6d}/{n} {100*cnt.get(g,0)/n:6.2f}%  {g}")
