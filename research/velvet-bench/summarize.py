"""Sum Lean profiler lines per category over a directory of .prof files."""
import re, sys, pathlib, collections
root = pathlib.Path(sys.argv[1])
cum_re = re.compile(r"^\s+(.+?) (\d+(?:\.\d+)?)(ms|s)$")
total = collections.Counter()
rows = []
for p in sorted(root.glob("*.prof")):
    wall = (p.with_suffix(".time")).read_text().split()[1] if p.with_suffix(".time").exists() else "?"
    cats = collections.Counter()
    in_cum = False
    for line in p.read_text(errors="replace").splitlines():
        if line.startswith("cumulative profiling times"):
            in_cum = True; continue
        if in_cum:
            m = cum_re.match(line)
            if not m: in_cum = False; continue
            v = float(m.group(2)) / (1000 if m.group(3) == "ms" else 1)
            cats[m.group(1)] += v
    total.update(cats)
    top = ", ".join(f"{k} {v:.2f}" for k, v in cats.most_common(6))
    rows.append(f"| {p.stem} | {wall} | {top} |")
print("| file | wall s | top categories (s) |\n|---|---|---|")
print("\n".join(rows))
print("\nTotals over all files (s):")
for k, v in total.most_common(25):
    print(f"  {k}: {v:.2f}")
