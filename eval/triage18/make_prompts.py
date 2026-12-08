"""Writes each triage prompt (eval/triage18/PROMPT.md with MUTANT_ID, DIFF, SPEC and
IMPLEMENTATION substituted) for the ids in eval/stage3_18.json into the directory argv[1].
Deletion mutants get a unified diff made from their byte range at the mutant set's commit."""
import json, difflib, subprocess, sys
from pathlib import Path
R = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1])
OUT.mkdir(parents=True, exist_ok=True)
SPEC = {"hints_v3":"specs/hints/hints.spock","sweep":"specs/sweep/sweep.spock","defrag":"specs/defrag/defrag.spock",
        "ckpt":"specs/ckpt/ckpt.spock","admit":"specs/admit/admit.spock","placement":"specs/placement/placement.spock"}
txt = (R/"eval/triage18/PROMPT.md").read_text()
tmpl = txt.split("----- prompt -----\n",1)[1].split("----- end -----",1)[0]
ids = json.load(open(R/"eval/stage3_18.json"))["triage"]
def show(c, p): return subprocess.run(["git","-C",str(R),"show",f"{c}:{p}"],capture_output=True,text=True,check=True).stdout
for mid in ids:
    t = next(k for k in SPEC if mid.startswith(k+"-"))
    rest = mid[len(t)+1:]
    f = f"{t}-spec" if rest.startswith("spec-") else f"{t}-del" if rest.startswith("del-") else t
    d = json.load(open(R/f"eval/mutants/{f}.json")); m = next(x for x in d["mutants"] if x["id"]==mid)
    ch = m["change"]
    if ch["kind"] == "diff":
        diff = ch["diff"]
    else:
        src = show(d["source_commit"], d["file"]); b = src.encode()
        assert b[ch["start"]:ch["end"]].decode() == ch["text"], mid
        new = (b[:ch["start"]] + b[ch["end"]:]).decode()
        diff = "".join(difflib.unified_diff(src.splitlines(True), new.splitlines(True), "a/"+d["file"], "b/"+d["file"], n=3))
    impl = json.load(open(R/f"eval/mutants/{t}.json"))
    p = (tmpl.replace("MUTANT_ID", mid).replace("DIFF", diff.rstrip("\n"))
           .replace("SPEC", show(impl["source_commit"], SPEC[t]).rstrip("\n"))
           .replace("IMPLEMENTATION", show(impl["source_commit"], impl["file"]).rstrip("\n")))
    (OUT / f"{mid}.txt").write_text(p)
print(len(ids))
