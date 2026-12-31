"""tests/apart.sh python3 tests/speed-start.py [--swap] 11 OLD [NEW]"""
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from contextlib import suppress
import json
import os
from pathlib import Path
import shutil
import socket
from statistics import median
import subprocess
import sys
import tempfile
import threading
from time import perf_counter as clock, sleep


class Page(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == '/hang':
            with suppress(ConnectionError):
                self.connection.recv(1)
            return
        body = b'<title>Ready</title>'
        if self.path == '/large':
            body += b'<div>' + b'x' * 5_000_000 + b'</div>'
        if self.path == '/never':
            body += b'<img src="/hang">'
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.end_headers()
        with suppress(ConnectionError):
            self.wfile.write(body + b'<script>document.title+=" ready"</script>')


def sample(binary, root):
    env = dict(PATH=os.environ['PATH'], HOME=str(root), BLOODLINE_HOME=str(root))

    def cmd(*args, thread='one', want=''):
        out = subprocess.check_output([binary, *args, '--thread', thread], env=env, text=True, timeout=60)
        assert want in out, out
        return out

    def run(code, **args):
        cmd('run', code, **args)

    def visit(path='', **args):
        run(f"await open('{site}/{path}',{{waitUntil:'domcontentloaded'}}); return page.title()", want='Ready ready', **args)

    def replace():
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(20)
            s.connect(str(root / 'bloodline.sock'))
            s.sendall(b'{"version":"99.0.0","thread":"other","fixed":true}\n')
            assert not json.loads(s.makefile().readline())['ready']
        cmd('ws', 'task.list', want='[]')

    def group():
        with ThreadPoolExecutor(20) as pool:
            list(pool.map(lambda i: visit(thread=str(i)), range(20)))

    times = {}

    def time(name, f, *args, **kwargs):
        start = clock()
        f(*args, **kwargs)
        times[name] = (clock()-start)*1000

    try:
        time('fresh run 1', run, '1', want='1')
        time('warm run 1', run, '1', want='1')
        time('replace → task.list', replace)
        cmd('stop')
        time('existing DB → session', cmd, 'session', want='blood')
        time('start Chrome', cmd, 'session', '--engine', 'chrome', want='chrome')
        time('first Chrome page', visit)
        times['Chrome + daemon MiB'] = json.loads(cmd('status'))['memoryMb']
        cmd('session', '--close')
        cmd('session', '--engine', 'chrome')
        cmd('stop')
        time('cold 5 MB', visit, 'large')
        cmd('session', '--close')
        cmd('session', '--engine', 'chrome')
        cmd('stop')
        time('cold never finishes', visit, 'never')
        cmd('stop')
        time('cold Chrome wake', run, 'page.title()', want='Ready ready')
        for n in (1, 512, 1500):
            key = f't{n}'
            storage = {site: {str(i): 'x'*100 for i in range(n)}}
            cookies = [dict(name='fixture', value='red', domain='127.0.0.1', path='/')]
            (root / f'logins/{key}.json').write_text(json.dumps(dict(url=site, signed='mock', cookies=cookies, storage=storage)))
            cmd('session', '--engine', 'chrome', '--login', key, thread=key, want='Signed in')
            if n == 1:
                cmd('stop')
            time(f'signed in ({n})', run, f"await open('{site}/here'); return page.evaluate(() => document.cookie+':'+localStorage.length)",
                 thread=key, want=f'fixture=red:{n}\n')
            cmd('session', 'stop', thread=key, want='saved')
            time(f'wake ({n})', run, "page.evaluate(() => document.cookie+':'+localStorage.length)",
                 thread=key, want=f'fixture=red:{n}\n')
        cmd('stop')
        time('20 cold Blood', group)
    finally:
        cmd('stop', '--force')
    return times


def upgrade(binary, root):
    env = dict(PATH=os.environ['PATH'], HOME=str(root), BLOODLINE_HOME=str(root))
    exe = root / 'bloodline'
    shutil.copy(binary, exe)
    shutil.copy(binary, root / 'next')

    def cmd(*args):
        return subprocess.check_output([exe, *args], env=env, text=True, timeout=60)

    try:
        cmd('ws', 'draft.put', '{"place":"new","text":"kept"}')
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(65)
            link.connect(str(root / 'bloodline.front'))
            link.sendall(b'{"op":"watch","arg":{"scopes":["drafts"]}}\n')
            assert b'protocol' in link.recv(1024)
            start = clock()
            os.replace(root / 'next', exe)
            assert not link.recv(1024)
        assert 'kept' in cmd('ws', 'draft.get', '{"place":"new"}')
        elapsed = (clock()-start)*1000
        proc = Path('/proc') / str(json.loads(cmd('status'))['pid'])

        def switches():
            total = 0
            for status in proc.glob('task/*/status'):
                with suppress(FileNotFoundError, ProcessLookupError):
                    total += int(status.read_text().split('voluntary_ctxt_switches:')[1].split()[0])
            return total

        sleep(1)
        before = switches()
        sleep(2)
        rate = (switches()-before)/2
        anon = int((proc/'smaps_rollup').read_text().split('Pss_Anon:')[1].split()[0])
        return {'swap → saved draft': elapsed, 'daemon anon KiB': anon, 'voluntary switches/s': rate}
    finally:
        cmd('stop', '--force')


measure = sample
if sys.argv[1:2] == ["--swap"]:
    sys.argv.pop(1)
    measure = upgrade
if len(sys.argv) < 3 or 'DISPLAY' in os.environ:
    sys.exit(__doc__)
ThreadingHTTPServer.request_queue_size = 100
server = ThreadingHTTPServer(('127.0.0.1', 0), Page)
site = 'http://127.0.0.1:%s' % server.server_port
threading.Thread(target=server.serve_forever, daemon=True).start()
results = {path: [] for path in sys.argv[2:]}
for _ in range(int(sys.argv[1])):
    for path, runs in results.items():
        with tempfile.TemporaryDirectory() as name:
            row = measure(path, Path(name))
        runs.append(row)
        print(path, ' '.join(f'{v:.1f}' for v in row.values()), flush=True)
for stage in row:
    print(f'{stage:24}', *(f'{median(t[stage] for t in runs):8.2f}' for runs in results.values()))
