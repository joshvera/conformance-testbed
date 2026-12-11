#!/usr/bin/env python3
"""Keep at most MAX f2 chunks (walks_conform children of the run_chunked wrapper W) running.
The youngest beyond MAX get SIGSTOP (the replay process and its spock children); when a slot
frees, the oldest paused one gets SIGCONT. On exit (wrapper gone, or SIGTERM) resume all."""
import os, signal, subprocess, sys, time
from datetime import datetime

W, MAX = int(sys.argv[1]), int(sys.argv[2])
STATUS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "throttle.status")


def ps():
    out = subprocess.run(["ps", "-axo", "pid=,ppid=,lstart=,command="], capture_output=True, text=True).stdout
    rows = []
    for l in out.splitlines():
        f = l.split(None, 7)
        if len(f) < 8:
            continue
        rows.append((int(f[0]), int(f[1]), datetime.strptime(" ".join(f[2:7]), "%a %b %d %H:%M:%S %Y"), f[7]))
    return rows


def chunks(rows):
    return sorted([(t, p) for p, pp, t, c in rows if pp == W and "walks_conform" in c])


def sig(s, pid, rows):
    for p in [pid] + [p for p, pp, _, _ in rows if pp == pid]:
        try:
            os.kill(p, s)
        except ProcessLookupError:
            pass


def resume_all(*_):
    rows = ps()
    for _, p in chunks(rows):
        sig(signal.SIGCONT, p, rows)
    open(STATUS, "w").write(f"{datetime.now():%m-%d %H:%M:%S} exited; all resumed\n")
    sys.exit(0)


signal.signal(signal.SIGTERM, resume_all)
signal.signal(signal.SIGINT, resume_all)
while True:
    try:
        os.kill(W, 0)
    except ProcessLookupError:
        resume_all()
    rows = ps()
    cs = chunks(rows)
    for i, (_, p) in enumerate(cs):
        sig(signal.SIGCONT if i < MAX else signal.SIGSTOP, p, rows)
    open(STATUS, "w").write(f"{datetime.now():%m-%d %H:%M:%S} running={min(len(cs), MAX)} "
                            f"paused={max(0, len(cs) - MAX)} oldest-first={[p for _, p in cs]}\n")
    time.sleep(10)
