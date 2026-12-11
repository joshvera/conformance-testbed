#!/usr/bin/env python3
"""Run a 3-node raft-rs cluster of `rnode` processes with kill -9 restarts and partitions
(eval/monitor/PREREG.md). Leaves DIR/n{i}/events.jsonl and DIR/n{i}/stderr.log.

usage: cluster.py RNODE DIR SEED SECONDS BASE_PORT [FAULT]
"""
import os
import random
import signal
import subprocess
import sys
import time


def main():
    rnode, out, seed, seconds, base = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4]), int(sys.argv[5])
    fault = sys.argv[6] if len(sys.argv) > 6 else ""
    n = 3
    rng = random.Random(seed)
    os.makedirs(out, exist_ok=True)
    part = os.path.join(out, "partition")
    if os.path.exists(part):
        os.remove(part)
    env = dict(os.environ, RNODE_FAULT=fault)
    scope = os.path.basename(out.rstrip("/"))
    procs = {}

    def start(i):
        d = os.path.join(out, f"n{i}")
        os.makedirs(d, exist_ok=True)
        err = open(os.path.join(d, "stderr.log"), "a")
        procs[i] = subprocess.Popen([rnode, str(i), str(n), d, str(base), scope], env=env,
                                    stdout=subprocess.DEVNULL, stderr=err)

    for i in range(1, n + 1):
        start(i)
    t0 = time.monotonic()
    next_kill = t0 + rng.uniform(2, 4)
    next_part = t0 + rng.uniform(3, 6)
    part_end = None
    down = {}
    kills = restarts = parts = 0
    while time.monotonic() - t0 < seconds:
        now = time.monotonic()
        for i, at in list(down.items()):
            if now >= at:
                start(i)
                del down[i]
                restarts += 1
        if now >= next_kill and not down:
            i = rng.randint(1, n)
            procs[i].send_signal(signal.SIGKILL)
            procs[i].wait()
            down[i] = now + rng.uniform(0.3, 1.0)
            kills += 1
            next_kill = now + rng.uniform(2, 4)
        if part_end is None and now >= next_part:
            with open(part, "w") as f:
                f.write(str(rng.randint(1, n)))
            part_end = now + rng.uniform(1, 2)
            parts += 1
        if part_end is not None and now >= part_end:
            os.remove(part)
            part_end = None
            next_part = now + rng.uniform(3, 6)
        # A node that exited by itself (a panic) is restarted too, as a supervisor would.
        for i, p in procs.items():
            if i not in down and p.poll() is not None:
                down[i] = now + 0.5
        time.sleep(0.02)
    for p in procs.values():
        if p.poll() is None:
            p.send_signal(signal.SIGKILL)
            p.wait()
    with open(os.path.join(out, "run.json"), "w") as f:
        f.write(f'{{"seed":{seed},"seconds":{seconds},"fault":"{fault}","kills":{kills},"restarts":{restarts},"partitions":{parts}}}\n')


if __name__ == "__main__":
    main()
