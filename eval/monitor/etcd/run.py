#!/usr/bin/env python3
"""One run of the etcd defrag-crash test (eval/monitor/etcd/PREREG.md).

Starts 3 members of the etcd at BIN, fills ~60 MB, then for SECONDS keeps a put load going and,
every 4-8 s, defrags a random follower and kill -9s it 0-1.5 s later, restarting it 1 s after.
A scraper polls every member's status every 200 ms into samples.jsonl, the only thing the
monitor reads. etcd's own corruption check (initial + 60 s periodic) is the baseline: alarms
are polled every second and member logs are searched after the run.

usage: run.py BIN OUT SEED SECONDS [--no-defrag] [--port-base N]
"""
import base64
import json
import os
import random
import re
import signal
import subprocess
import sys
import threading
import time
import urllib.request


def b64(s):
    return base64.b64encode(s.encode() if isinstance(s, str) else s).decode()


def post(port, path, body, timeout=2.0):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read() or b"{}")


def main():
    binp, out, seed, seconds = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4])
    defrag = "--no-defrag" not in sys.argv
    base = int(sys.argv[sys.argv.index("--port-base") + 1]) if "--port-base" in sys.argv else 23000
    rng = random.Random(seed)
    os.makedirs(out, exist_ok=True)
    cport = {i: base + 10 + i for i in (1, 2, 3)}
    pport = {i: base + 20 + i for i in (1, 2, 3)}
    cluster = ",".join(f"m{i}=http://127.0.0.1:{pport[i]}" for i in (1, 2, 3))
    procs = {}
    t0 = time.monotonic()
    events = open(os.path.join(out, "events.jsonl"), "w")
    elock = threading.Lock()

    def note(kind, **kw):
        with elock:
            events.write(json.dumps({"t": round(time.monotonic() - t0, 3), "kind": kind, **kw}) + "\n")
            events.flush()

    def start(i):
        log = open(os.path.join(out, f"m{i}.log"), "a")
        procs[i] = subprocess.Popen([
            os.path.join(binp, "etcd"), "--name", f"m{i}", "--data-dir", os.path.join(out, f"m{i}"),
            "--listen-client-urls", f"http://127.0.0.1:{cport[i]}",
            "--advertise-client-urls", f"http://127.0.0.1:{cport[i]}",
            "--listen-peer-urls", f"http://127.0.0.1:{pport[i]}",
            "--initial-advertise-peer-urls", f"http://127.0.0.1:{pport[i]}",
            "--initial-cluster", cluster, "--initial-cluster-state", "new", "--initial-cluster-token", f"t{seed}",
            "--experimental-initial-corrupt-check=true", "--experimental-corrupt-check-time=60s",
            "--quota-backend-bytes", str(4 << 30)], stdout=log, stderr=log)
        note("start", member=i)

    for i in (1, 2, 3):
        start(i)
    time.sleep(3)

    # Fill ~60 MB, delete half, compact: defrag then has real work.
    value = b64(os.urandom(768))
    stop = threading.Event()

    def filler(lo, hi):
        for k in range(lo, hi):
            for _ in range(5):
                try:
                    post(cport[1 + k % 3], "/v3/kv/put", {"key": b64(f"k{k:06d}"), "value": value})
                    break
                except Exception:
                    time.sleep(0.05)

    ths = [threading.Thread(target=filler, args=(j * 8000, (j + 1) * 8000)) for j in range(8)]
    [t.start() for t in ths]
    [t.join() for t in ths]
    r = post(cport[1], "/v3/kv/deleterange", {"key": b64("k0"), "range_end": b64("k03")})
    rev = int(post(cport[1], "/v3/maintenance/status", {})["header"]["revision"])
    post(cport[1], "/v3/kv/compaction", {"revision": rev, "physical": True}, timeout=30)
    note("filled", revision=rev)
    t0 = time.monotonic()

    def loader():
        k = 0
        while not stop.is_set():
            k += 1
            # Bursts with quiet gaps, as real traffic has: the scraper's quiet samples come
            # from the gaps.
            if k % 200 == 0:
                time.sleep(0.4)
            try:
                post(cport[1 + k % 3], "/v3/kv/put", {"key": b64(f"k{30000 + (k * 7919) % 34000:06d}"), "value": value}, timeout=1)
            except Exception:
                time.sleep(0.02)

    def scraper():
        f = open(os.path.join(out, "samples.jsonl"), "w")
        while not stop.is_set():
            for i in (1, 2, 3):
                try:
                    # The status reads applied index and revision at different moments, so a
                    # sample counts only if two back-to-back reads agree on both (a quiet one).
                    a = post(cport[i], "/v3/maintenance/status", {}, timeout=0.5)
                    b = post(cport[i], "/v3/maintenance/status", {}, timeout=0.5)
                    ka = (int(a.get("raftAppliedIndex", 0)), int(a["header"]["revision"]))
                    kb = (int(b.get("raftAppliedIndex", 0)), int(b["header"]["revision"]))
                    if ka == kb:
                        f.write(json.dumps({"t": round(time.monotonic() - t0, 3), "member": i,
                                            "applied": ka[0], "revision": ka[1]}) + "\n")
                except Exception:
                    pass
            f.flush()
            time.sleep(0.2)

    def alarms():
        seen = set()
        while not stop.is_set():
            for i in (1, 2, 3):
                try:
                    a = post(cport[i], "/v3/maintenance/alarm", {"action": "GET"}, timeout=0.5)
                    for al in a.get("alarms", []):
                        key = json.dumps(al, sort_keys=True)
                        if key not in seen:
                            seen.add(key)
                            note("alarm", member=i, alarm=al)
                except Exception:
                    pass
            time.sleep(1)

    workers = [threading.Thread(target=f, daemon=True) for f in (loader, loader, scraper, alarms)]
    [w.start() for w in workers]
    next_fault = time.monotonic() + rng.uniform(4, 8)
    leader = None
    while time.monotonic() - t0 < seconds:
        if time.monotonic() >= next_fault:
            try:
                leader = int(post(cport[1], "/v3/maintenance/status", {})["leader"])
            except Exception:
                leader = None
            ids = {}
            for i in (1, 2, 3):
                try:
                    ids[i] = int(post(cport[i], "/v3/maintenance/status", {})["header"]["member_id"])
                except Exception:
                    pass
            followers = [i for i, m in ids.items() if m != leader] or [1, 2, 3]
            i = rng.choice(followers)
            d = None
            if defrag:
                d = subprocess.Popen([os.path.join(binp, "etcdctl"), f"--endpoints=http://127.0.0.1:{cport[i]}",
                                      "--command-timeout=30s", "defrag"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                note("defrag", member=i)
            time.sleep(rng.uniform(0, 1.5))
            procs[i].send_signal(signal.SIGKILL)
            procs[i].wait()
            note("kill", member=i, defrag_done=(d.poll() is not None) if d else None)
            if d:
                d.wait()
            time.sleep(1)
            start(i)
            next_fault = time.monotonic() + rng.uniform(4, 8)
        for i, p in list(procs.items()):
            if p.poll() is not None and time.monotonic() >= next_fault - 3:
                note("exited", member=i, code=p.returncode)
                time.sleep(1)
                start(i)
        time.sleep(0.05)
    stop.set()
    time.sleep(0.5)
    for p in procs.values():
        if p.poll() is None:
            p.send_signal(signal.SIGKILL)
            p.wait()
    # Baseline in the members' own logs: the corruption checks' messages.
    pat = re.compile(r"inconsisten|CORRUPT|corrupted|hash mismatch|mismatch", re.I)
    skip = re.compile(r"enabled corruption checking|corruption checking passed|initial corruption check|starting initial corruption check|corrupt-check")
    for i in (1, 2, 3):
        with open(os.path.join(out, f"m{i}.log"), errors="replace") as f:
            for line in f:
                if pat.search(line) and not skip.search(line):
                    note("log", member=i, line=line.strip()[:300])
                    break
    events.close()
    for i in (1, 2, 3):
        subprocess.run(["rm", "-rf", os.path.join(out, f"m{i}")])


if __name__ == "__main__":
    main()
