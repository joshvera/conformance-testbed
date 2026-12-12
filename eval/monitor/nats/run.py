#!/usr/bin/env python3
"""One run of the JetStream bit-flip test (eval/monitor/nats/PREREG.md).

Starts 5 nats-servers, creates one R5 file stream, and for SECONDS publishes unique payloads,
recording each acknowledged (payload, seq). Every 4-8 s it kill -9s 1 or 2 servers and, unless
--no-flip, flips one random bit in one random .blk file of the stream on each, restarting them
after 1 s. A scraper reads every server's /jsz every 200 ms into samples.jsonl (the only input
of monitor.py); /healthz is polled every second (baseline). After the faults stop, the cluster
settles for 20 s, a consumer reads the whole stream (gold), and the final replica states are kept.

usage: run.py BIN OUT SEED SECONDS [--no-flip] [--port-base N]
"""
import asyncio
import glob
import json
import os
import random
import shutil
import subprocess
import sys
import threading
import time
import urllib.request

import nats
from nats.js.api import StreamConfig, StorageType

N = 5
STREAM = "jepsen"


def get(port, path, timeout=1.0):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=timeout) as r:
        return json.loads(r.read())


def replica_state(port):
    """This server's own copy of the stream, or None."""
    j = get(port, "/jsz?streams=true")
    for acc in j.get("account_details") or []:
        for s in acc.get("stream_detail") or []:
            if s["name"] == STREAM:
                st = s["state"]
                return {k: st.get(k, 0) for k in ("messages", "first_seq", "last_seq", "num_deleted")}
    return None


def main():
    binp, out, seed, seconds = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4])
    flip = "--no-flip" not in sys.argv
    base = int(sys.argv[sys.argv.index("--port-base") + 1]) if "--port-base" in sys.argv else 24000
    rng = random.Random(seed)
    os.makedirs(out, exist_ok=True)
    cport = {i: base + i for i in range(1, N + 1)}
    rport = {i: base + 10 + i for i in range(1, N + 1)}
    hport = {i: base + 20 + i for i in range(1, N + 1)}
    procs = {}
    t0 = time.monotonic()
    events = open(os.path.join(out, "events.jsonl"), "w")
    elock = threading.Lock()

    def note(kind, **kw):
        with elock:
            events.write(json.dumps({"t": round(time.monotonic() - t0, 3), "kind": kind, **kw}) + "\n")
            events.flush()

    routes = ",".join(f"nats://127.0.0.1:{rport[i]}" for i in range(1, N + 1))
    for i in range(1, N + 1):
        with open(os.path.join(out, f"n{i}.conf"), "w") as f:
            f.write(f"""server_name: n{i}
listen: 127.0.0.1:{cport[i]}
http: 127.0.0.1:{hport[i]}
jetstream {{ store_dir: "{os.path.join(out, f'n{i}')}", sync_interval: always }}
cluster {{ name: c{seed}, listen: 127.0.0.1:{rport[i]}, routes: [{routes}] }}
""")

    def start(i):
        log = open(os.path.join(out, f"n{i}.log"), "a")
        procs[i] = subprocess.Popen([os.path.join(binp, "nats-server"), "-c", os.path.join(out, f"n{i}.conf")],
                                    stdout=log, stderr=log)
        note("start", server=i)

    for i in range(1, N + 1):
        start(i)

    stop = threading.Event()     # scraper and health polls
    fstop = threading.Event()    # faults (stop before the settle)
    faults_on = threading.Event()

    def scraper():
        with open(os.path.join(out, "samples.jsonl"), "w") as f:
            while not stop.is_set():
                for i in range(1, N + 1):
                    try:
                        st = replica_state(hport[i])
                    except Exception:
                        continue
                    if st is not None:
                        f.write(json.dumps({"t": round(time.monotonic() - t0, 3), "server": i, **st}) + "\n")
                f.flush()
                time.sleep(0.2)

    def health():
        while not stop.is_set():
            for i in range(1, N + 1):
                try:
                    h = get(hport[i], "/healthz", timeout=0.5)
                    ok = h.get("status") == "ok"
                except urllib.error.HTTPError as e:
                    try:
                        h, ok = json.loads(e.read()), False
                    except Exception:
                        h, ok = {"http": e.code}, False
                except Exception:
                    continue  # down: a kill, not a health signal
                if not ok:
                    note("unhealthy", server=i, detail=json.dumps(h)[:200])
            time.sleep(1.0)

    def faulter():
        faults_on.wait()
        while not fstop.is_set():
            time.sleep(rng.uniform(4, 8))
            if fstop.is_set():
                break
            victims = rng.sample(range(1, N + 1), rng.choice((1, 2)))
            for i in victims:
                procs[i].kill()
                procs[i].wait()
                note("kill", server=i)
            if flip:
                for i in victims:
                    blks = sorted(glob.glob(os.path.join(out, f"n{i}", "jetstream", "*", "streams", STREAM, "msgs", "*.blk")))
                    blks = [b for b in blks if os.path.getsize(b) > 0]
                    if not blks:
                        note("flip_skipped", server=i)
                        continue
                    b = rng.choice(blks)
                    size = os.path.getsize(b)
                    off, bit = rng.randrange(size), rng.randrange(8)
                    with open(b, "r+b") as f:
                        f.seek(off)
                        byte = f.read(1)[0]
                        f.seek(off)
                        f.write(bytes([byte ^ (1 << bit)]))
                    note("flip", server=i, file=os.path.basename(b), offset=off, bit=bit, size=size)
            time.sleep(1.0)
            for i in victims:
                start(i)

    threads = [threading.Thread(target=fn, daemon=True) for fn in (scraper, health, faulter)]
    for t in threads:
        t.start()

    async def drive():
        servers = [f"nats://127.0.0.1:{cport[i]}" for i in range(1, N + 1)]
        nc = await nats.connect(servers=servers, max_reconnect_attempts=-1, reconnect_time_wait=0.2,
                                connect_timeout=2)
        js = nc.jetstream(timeout=3)
        for _ in range(60):
            try:
                await js.add_stream(StreamConfig(name=STREAM, subjects=["t.>"], num_replicas=N,
                                                 storage=StorageType.FILE))
                break
            except Exception:
                await asyncio.sleep(0.5)
        note("stream_created")
        faults_on.set()
        acked = open(os.path.join(out, "acked.jsonl"), "w")
        n = 0
        end = time.monotonic() + seconds

        async def pub(k):
            payload = f"p-{k}"
            try:
                a = await js.publish(f"t.{k % 16}", payload.encode(), timeout=3)
                acked.write(json.dumps({"p": payload, "seq": a.seq, "t": round(time.monotonic() - t0, 3)}) + "\n")
            except Exception:
                pass

        while time.monotonic() < end:
            await asyncio.gather(*(pub(n + j) for j in range(16)))
            n += 16
        acked.close()
        stop_faults()
        note("faults_stopped")
        await asyncio.sleep(25)  # a fault in flight finishes within ~3 s, then 20 s to settle
        note("settled")
        # Gold: read the whole stream through the leader.
        seen = {}
        try:
            info = await js.stream_info(STREAM)
            last = info.state.last_seq
            sub = await js.pull_subscribe("t.>", durable=None, stream=STREAM)
            while True:
                try:
                    msgs = await sub.fetch(512, timeout=3)
                except asyncio.TimeoutError:
                    break
                for m in msgs:
                    seen[m.data.decode()] = m.metadata.sequence.stream
                    await m.ack()
                if msgs and msgs[-1].metadata.sequence.stream >= last:
                    break
        except Exception as e:
            note("gold_error", error=repr(e)[:200])
        json.dump(seen, open(os.path.join(out, "read.json"), "w"))
        await nc.close()

    def stop_faults():
        fstop.set()

    try:
        asyncio.run(drive())
    finally:
        stop.set()
        time.sleep(0.5)
        final = {}
        for i in range(1, N + 1):
            try:
                final[i] = replica_state(hport[i])
            except Exception as e:
                final[i] = repr(e)[:100]
        json.dump(final, open(os.path.join(out, "final.json"), "w"))
        for p in procs.values():
            p.kill()
        for i in range(1, N + 1):
            shutil.rmtree(os.path.join(out, f"n{i}"), ignore_errors=True)


if __name__ == "__main__":
    main()
