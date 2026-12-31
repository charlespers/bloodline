"""Linux. From repo root: tests/apart.sh python3 tests/speed-idle.py OLD NEW
Set PANEL=:7 IDLE=65 N=0 on an isolated X display for Chrome idle only.
ALT=1 changes the mix and adds snapshots. Requires SQLite >=3.43.
"""
import base64
import json
import os
import shutil
import socket
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, closing
from math import ceil
from pathlib import Path

clock = time.perf_counter
alt = bool(os.getenv("ALT"))
rounds = int(os.getenv("ROUNDS", 9))
count = int(os.getenv("N", 120))
bins = [Path(p).resolve() for p in sys.argv[1:] or ["target/release/bloodline"]]


class Front:
    def __init__(self, home):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(30)
            s.connect(str(home / 'bloodline.front'))
            self.f = s.makefile('rwb', buffering=256*1024)

    def call(self, op, **arg):
        line = json.dumps(dict(id=1, op=op, arg=arg)).encode() + b'\n'
        start = clock()
        self.f.write(line)
        self.f.flush()
        while True:
            data = self.f.readline()
            ms = (clock()-start)*1000
            # Don't serialize the 20 clients behind the Python JSON parser.
            if op == 'task.list' and data.startswith(b'{"id":1,"ok":['):
                return ms, None
            msg = json.loads(data)
            if msg.get("id") == 1:
                assert 'ok' in msg, msg
                return ms, msg["ok"]


@contextmanager
def daemon(bin, home):
    ctl = home / "fake_bin/systemctl"
    ctl.parent.mkdir(exist_ok=True)
    ctl.write_text("#!/bin/sh\nexit 0\n")
    ctl.chmod(0o700)
    env = dict(os.environ, HOME=str(home), BLOODLINE_HOME=str(home), BLOODLINE_SYSTEMD=str(ctl))
    if "IDLE_MINUTES" in os.environ:
        (home/"config.json").write_text(json.dumps(dict(idleMinutes=float(os.environ["IDLE_MINUTES"]))))
    start = clock()
    with subprocess.Popen([bin, "daemon"], env=env) as p:
        try:
            while p.poll() is None and clock()-start < 30:
                try:
                    f = Front(home)
                    break
                except (ConnectionRefusedError, FileNotFoundError):
                    time.sleep(.0002)
            else:
                raise RuntimeError("no daemon")
            f.call("task.list", limit=1)
            yield p, f, (clock()-start)*1000
        finally:
            p.terminate()
            p.wait(timeout=15)


def seed(home):
    with daemon(bins[0], home):
        pass
    with closing(sqlite3.connect(home / "workspace.db")) as db:
        db.executescript("""
        BEGIN;
        CREATE TEMP TABLE ids AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<300000) SELECT i FROM n;
        INSERT INTO task(id,title,made,changed)
            SELECT 't'||i,'Check report '||i,unixepoch()-i,unixepoch()-i FROM ids WHERE i<=2000;
        INSERT INTO message(task,at,role,state,text)
            SELECT 't'||(1+i%2000),unixepoch()-i,'agent','done','Report '||i||' '||hex(zeroblob(128)) FROM ids WHERE i<=20000;
        INSERT INTO routine(id,name,instructions,engine,schedule,tz,next_due,made,changed)
            SELECT 'r'||i,'Morning '||i,'Read reports','none','every 1h','UTC',unixepoch()+3600+i,1,1 FROM ids WHERE i<=200;
        INSERT INTO search_doc(kind,ref_id,url,title,snippet,site,ts,trust)
            SELECT 'history','h'||i,'https://docs.test/item/'||i,
            'Chapter '||i||' section'||(i%3000),'Reference','docs.test',unixepoch()-i*105,'web' FROM ids;
        INSERT INTO history_extra(doc_id,url_hash,domain_hash) SELECT doc_id,ref_id,'docs' FROM search_doc WHERE kind='history';
        INSERT INTO search_fts(rowid,title,url,body) SELECT doc_id,title,url,'' FROM search_doc WHERE kind='history';
        INSERT INTO event(at,scope,kind,id) SELECT unixepoch()-i*80,'tasks','task','t'||(1+i%2000) FROM ids WHERE i<=30000;
        COMMIT;
        """)
        if alt:
            db.executescript("""
            BEGIN;
            UPDATE search_doc SET kind='snapshot' WHERE kind='history' AND doc_id%17=0;
            INSERT INTO history_snapshot(doc_id,content_hash,body_z,body_len,captured_at)
                SELECT doc_id,ref_id,CAST('RReference' AS BLOB),9,unixepoch()-doc_id FROM search_doc WHERE kind='snapshot';
            UPDATE history_extra SET pinned=1 WHERE doc_id%119=0;
            COMMIT;
            """)


def sample(pid):
    path = Path(f"/proc/{pid}")
    def field(file, key):
        return int(next(l for l in file.read_text().splitlines() if l.startswith(key+':')).split()[1])
    cpu, switches = 0, 0
    threads = set((path/'task').iterdir())
    for t in threads:
        try:
            cpu += int((t/'schedstat').read_text().split()[0])
            switches += field(t/'status', 'voluntary_ctxt_switches')
        except FileNotFoundError:
            pass
    return switches, cpu/1e6, field(path/'io', 'write_bytes'), field(path/'smaps_rollup', 'Pss'), threads


def idle(bin, home, pid):
    panel = None
    if display := os.getenv("PANEL"):
        os.environ.setdefault("CHROME", shutil.which("google-chrome-stable") or "google-chrome")
        panel = subprocess.Popen(["node", "--input-type=module", "-e", """
            import {Chrome, until} from './tests/panel.chrome.mjs'
            const c = await Chrome.start({home:process.env.HOME, args:['--disable-background-networking']})
            const p = await c.open('task.html?panel',[380,900])
            await until('tasks', () => p.run("document.body.innerText.includes('Check report')"))
            await until('first plan checks', () => p.run("import('./panel/plans.js').then(m => !m.asking())"))
            if (process.env.SHOTS) for (const scheme of ['dark','light']) {
                await p.look(['prefers-color-scheme', scheme])
                await p.shot(process.env.SHOTS + '/S-IDLE-' + scheme + '.png')
            }
            console.log("ready")
            for await (const _ of process.stdin) break
            await c.close()
            process.exit()
        """], env=dict(os.environ, DISPLAY=display, HOME=str(home), BLOODLINE=str(bin)),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        assert panel.stdout.readline().strip() == b'ready'
    try:
        time.sleep(1)
        a = sample(pid)
        secs = int(os.getenv("IDLE", 65))
        time.sleep(secs)
        b = sample(pid)
        # A thread exiting during sampling would subtract its startup CPU and switches.
        assert a[4] == b[4], "Thread set changed during idle measurement"
        return dict(wakes_s=(b[0]-a[0])/secs, cpu_ms=b[1]-a[1], writes=b[2]-a[2], PSS_KiB=b[3], growth_KiB=b[3]-a[3])
    finally:
        if panel:
            panel.communicate(b'end', timeout=15)


def ingest(f, result):
    data = base64.b64encode(b"reading " * 16384).decode()
    blob = None
    start = clock()
    for i in range(40):
        blob = f.call("blob.put", id=blob, at=i*131072, data=data, last=i==39)[1]["id"]
    result["upload"] = (clock()-start)*1000
    result["5MiB"], visit = f.call("history.put", url="https://docs.test/large", blob=blob)
    assert visit["snapshot"]


def bench(bin, home):
    result = {}
    with daemon(bin, home) as (p, f, result["start"]):
        f.call("watch", scopes="tasks asks threads engines skills desk routines logins".split())
        for op in ("task.list", "routine.list", "desk.state"):
            f.call(op)
        if os.getenv("IDLE") or os.getenv("PANEL"):
            result.update(idle(bin, home, p.pid))
            if not count:
                return result
        profiles = f.call("desk.profiles")[1]
        f.call("hello", profile=profiles[0]["id"] if profiles else "speed")
        # Marking seen used to trigger FTS merges. Reverse the order too: the next real edit can inherit that work.
        batch = clock()
        if alt:
            ingest(f, result)
        result["seen"] = statistics.median(f.call("task.set", id=f"t{i}", seen=True)[0] for i in range(1, 21))
        a = sample(p.pid)
        for _ in range(20):
            f.call("task.set", id="t1", seen=True)
        result["seen_again_bytes"] = sample(p.pid)[2]-a[2]
        place = "new"
        f.call("draft.put", place=place, text="word")
        a = sample(p.pid)
        for _ in range(100):
            f.call("draft.put", place=place, text="word")
        result["repeat_bytes"] = sample(p.pid)[2]-a[2]
        if not alt:
            ingest(f, result)
        result["edit_and_ingest"] = (clock()-batch)*1000
        stop = threading.Event()
        delays = []
        def write():
            w = Front(home)
            while not stop.is_set():
                delays.append(w.call("draft.put", place="t7", text=f"{len(delays)} " + "x" * (4096 if alt else 512))[0])
            return delays
        def times(name, values):
            result[name] = statistics.median(values), sorted(values)[ceil(.99*len(values))-1]
        with ThreadPoolExecutor(21) as pool:
            writer = pool.submit(write)
            try:
                ops = [("task.list", dict(limit=500 if alt else 1000)), ("task.get", dict(id="t77")), ("ask.list", {}),
                       ("thread.list", {}), ("routine.list", {}), ("desk.state", {}), ("project.list", {}),
                       ("engine.list", {}), ("draft.get", dict(place=place)), ("memory.search", dict(query="section2427 chapter" if alt else "section123"))]
                for op, arg in ops:
                    times(op, [f.call(op, **arg)[0] for _ in range(count)])
                before = len(delays)
                ms, got = f.call("memory.search", query="item" if alt else "chapter")
                assert len(got["hits"]) == 20
                result["common"] = ms
                result["fts_ms"] = got["ms"]
                after = len(delays)
                result["writes_during_search"] = after-before
                clients = [Front(home) for _ in range(20)]
                def load(c):
                    return [c.call("task.list", limit=200)[0] for _ in range(10)]
                times("20 lists", sum(pool.map(load, clients), []))
            finally:
                stop.set()
            times("writer", writer.result())
            result["max_write_at_search"] = max(delays[before:after+1])
        result["busy_KiB"] = sample(p.pid)[3]
        # No client reads after watch: count the extra memory as their queues fill.
        for c in clients:
            c.call("watch", scopes=["draft*"])
        a = sample(p.pid)
        times("20 stalled", [f.call("draft.put", place=place, text=str(i)+"z"*180000)[0] for i in range(16)])
        result["queue_KiB"] = sample(p.pid)[3]-a[3]
        p.kill()
    with daemon(bin, home) as (_, f, result["restart"]):
        assert f.call("draft.get", place="t7")[1]["text"].split()[0] == str(len(writer.result())-1)
        assert len(f.call("memory.search", query="section123")[1]["hits"]) == 20
    return result


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    seed(root)
    rows = {b: [] for b in bins}
    for r in range(rounds):
        for bin in bins:
            with tempfile.TemporaryDirectory(dir=root) as h:
                shutil.copyfile(root/'workspace.db', Path(h)/'workspace.db')
                row = bench(bin, Path(h))
                rows[bin].append(row)
                print(r, bin, json.dumps(row), flush=True)
    print("Medians (ms, p50/p99 for operations)", *bins)
    for k in row:
        def median(data):
            vals = [d[k] if isinstance(d[k], tuple) else (d[k],) for d in data]
            return '/'.join(f"{statistics.median(v):.3f}" for v in zip(*vals))
        print(k, *(median(data) for data in rows.values()))
