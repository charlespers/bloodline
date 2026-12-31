"""tests/apart.sh python3 tests/speed-MANY.py /tmp/before target/release/bloodline
Nine alternating pairs. Set RUNS=1 for a check. On small machines use a private
cgroup with a memory limit and set MANY_GROUP to its path for memory readings.
"""
import json
import os
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

clock = time.monotonic
count = int(os.getenv('N', '50'))
assert count >= 20
never = threading.Event()
large = b'<title>ready</title><!--' + b'x' * (5 << 20) + b'-->'


class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/never':
            never.set()
            self.connection.recv(1)
            return
        body = large if self.path == '/large' else b'<title>ready</title><p>Hello</p>'
        self.send_response_only(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


ThreadingHTTPServer.request_queue_size = 100
server = ThreadingHTTPServer(('127.0.0.1', 0), Page)
threading.Thread(target=server.serve_forever, daemon=True).start()
site = f'http://127.0.0.1:{server.server_port}'
group = Path(os.environ['MANY_GROUP']) if 'MANY_GROUP' in os.environ else None


def measure(binary, home, engine):
    env = dict(PATH=os.environ['PATH'], HOME=home, BLOODLINE_HOME=home)
    mcp = subprocess.Popen([binary, 'mcp'], env=env, stdin=-1, stdout=-1, text=True)
    stats = {}

    def send(i, name, args):
        params = dict(name=name, arguments=args, _meta=dict(threadId=f't{i}'))
        print(json.dumps(dict(id=i, method='tools/call', params=params)), file=mcp.stdin, flush=True)

    def recv():
        msg = json.loads(mcp.stdout.readline())
        assert 'result' in msg, (msg, Path(home, 'daemon.log').read_text()[-500:])
        result = msg['result']
        return msg['id'], result['content'][0]['text']

    def wave(name, count, code, expect):
        start = clock()
        for i in range(count):
            send(i, 'run', dict(code=code(i)))
        for _ in range(count):
            i, text = recv()
            assert expect(i) == text.splitlines()[0], (name, i, text[:200])
        stats[name] = (clock() - start) * 1000

    def memory():
        if not group:
            return json.loads(subprocess.check_output([binary, 'status'], env=env))['memoryMb']
        fields = dict(line.split() for line in (group / 'memory.stat').read_text().splitlines())
        return sum(int(fields[k]) for k in ('anon', 'shmem', 'kernel')) / 2**20

    stop = threading.Event()
    try:
        # Measure a separate normal-priority process waking every two milliseconds.
        log = tempfile.TemporaryFile(mode='w+')
        probe = subprocess.Popen([sys.executable, '-uc', """
import time

while True:
    t = time.monotonic()
    time.sleep(.002)
    print(t, (time.monotonic() - t) * 1000 - 2)
"""], stdout=log)
        send(100, 'session', {})
        recv()
        base = memory()
        start = clock()
        if engine == 'chrome':
            for i in range(count):
                send(i, 'session', dict(engine=engine))
            for _ in range(count):
                assert 'Engine: chrome' in recv()[1]
            stats['switch'] = (clock() - start) * 1000
        wave('open', count, lambda i: f"await open('{site}/{i}');state.i={i};return page.title()", lambda i: 'ready')
        stats['idleMiB'] = (memory() - base) / count
        if group:
            stats['processes'] = sum(len(file.read_text().splitlines()) for file in group.rglob('cgroup.procs'))
        wave('warm', count, lambda i: "return state.i+':'+await page.title()", lambda i: f'{i}:ready')
        samples = []

        def sample():
            while not stop.wait(.05):
                samples.append(memory())

        tracker = threading.Thread(target=sample)
        tracker.start()
        start = clock()
        wave('cpu', count, lambda i: "let n=0;for(let j=0;j<2000000;j++)n+=j;return n", lambda i: '1999999000000')
        end = clock()
        stop.set()
        tracker.join()
        stats['busyMiB'] = (max(samples) - base) / count
        wave('mixed20', 20, lambda i: f"await open('{site}/{'large' if i == 0 else i}');return page.title()", lambda i: 'ready')
        wave('table20', 20, lambda i: "return page.evaluate(()=>{document.body.innerHTML='<table>'+'<tr><td>row</td></tr>'.repeat(500)+'</table>';return document.querySelectorAll('td').length})", lambda i: '500')
        never.clear()
        send(count - 1, 'run', dict(code=f"await open('{site}/never')", wait=.15))
        job = recv()[1].split()[1]
        assert never.wait(10)
        wave('other', count - 1, lambda i: f"await open('{site}/more{i}');return page.title()", lambda i: 'ready')
        send(count - 1, 'job', dict(action='cancel', id=job))
        assert 'cancelled' in recv()[1]
        Path(home, 'config.json').write_text('{"idleMinutes":0.001}')
        wave('last', 1, lambda i: "return state.i", lambda i: '0')
        until = clock() + 30
        while json.loads(subprocess.check_output([binary, 'status'], env=env))['engines']:
            assert clock() < until
            time.sleep(.1)
        stats['sleepMiB'] = (memory() - base) / count
        probe.terminate()
        probe.wait()
        log.seek(0)
        times = [list(map(float, s.split())) for s in log if len(s.split()) == 2]
        for name, a, b in [('open', 0, start), ('cpu', start, end)]:
            lag = sorted(d for t, d in times if a <= t < b)
            stats[name + 'Lag99'] = lag[int(.99 * len(lag))]
    finally:
        stop.set()
        probe.terminate()
        probe.wait()
        log.close()
        mcp.stdin.close()
        mcp.wait()
        subprocess.run([binary, 'stop', '--force'], env=env, stdout=-1, timeout=30)
    return stats


for engine in os.getenv('ENGINES', 'blood chrome').split():
    results = {b: [] for b in sys.argv[1:]}
    for _ in range(int(os.getenv('RUNS', '9'))):
        for binary, history in results.items():
            with tempfile.TemporaryDirectory() as home:
                stats = measure(binary, home, engine)
            print(engine, binary, {k: round(v, 3) for k, v in stats.items()}, flush=True)
            history.append(stats)
    for binary, history in results.items():
        print('median', engine, binary, {k: round(statistics.median(x[k] for x in history), 3) for k in history[0]}, flush=True)
