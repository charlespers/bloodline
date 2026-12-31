"""tests/apart.sh python3 tests/speed-read.py OLD/bloodline [NEW/bloodline]
Linux, release builds. First URL group uses batches of 20 for 200 (old limit).
RUNS=1 for a smoke test. BUSY=2 occupies two cores. Uses local fixtures. For exact token counts install tiktoken with o200k_base cached.
"""
import http.server
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import threading
import time

try:
    import tiktoken
    encoding = tiktoken.get_encoding('o200k_base')
except ImportError:
    encoding = None

now = time.monotonic
story = '<h1>News</h1>' + ''.join(
    f'<p>On day {i}, the children went to school and found a new library book.</p>' for i in range(45))
pages = {
    'article': story, 'batch': story, 'many': story, 'cache': story,
    'large': '<pre>' + ('abcdefghij ' * 476626) + '</pre>',
    'hang': story + '<iframe src="/never"></iframe>',
    'dynamic': '<body><script>setTimeout(()=>document.body.innerHTML=' + json.dumps(story) + ',150)</script>',
    # Hold-out: mixed languages, entities, markup and repeated links.
    'paper': '<article><h2>潮流</h2>' + ''.join(
        f'<section><h3>Étape {i}</h3><ul><li>From <a href="/maps/{i}">map {i}</a></li>'
        '<li>Wind &amp; tide: <em>11 knots</em></li></ul></section>' for i in range(24)) + '</article>',
    'table': '<table>' + ''.join(f'<tr><td>Score {i}</td><td>£4</td></tr>' for i in range(70)) + '</table>',
}
sizes = {'batch':20, 'many':200, 'table':20, 'cache':20, 'paper':20}
starts, ends, ports = [], [], set()


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    disable_nagle_algorithm = True
    def do_GET(self):
        case = self.path.split('/')[1]
        if case == 'never':
            self.connection.settimeout(60)
            self.connection.recv(1)
            self.close_connection = True
            return
        if case not in pages:
            self.send_error(404)
            return
        starts.append(now())
        ports.add(self.client_address)
        content = ('<meta charset=utf-8><title>Report</title>' + pages[case]).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.send_header('Cache-Control', 'max-age=30' if case == 'cache' else 'no-store')
        self.send_header('Content-Length', str(len(content)))
        self.end_headers()
        self.wfile.write(content)
        ends.append(now())

    def log_message(self, *_):
        pass


def pss(pid):
    root = Path('/proc') / str(pid)
    try:
        with (root / 'smaps_rollup').open() as f:
            kb = next(int(l.split()[1]) for l in f if l.startswith('Pss:'))
        for f in (root / 'task').glob('*/children'):
            try:
                kb += sum(pss(p) for p in f.read_text().split())
            except OSError:
                pass
        return kb
    except (OSError, StopIteration):
        return 0


def measure(case, base, path, limit, home):
    def cli(*args):
        return subprocess.check_output([path, *args], env=home)
    cli('ws', 'agents.state')
    pid = json.loads(cli('status'))['pid']
    peak = [pss(pid)]
    done = threading.Event()
    def sample():
        while not done.wait(.005):
            peak[0] = max(peak[0], pss(pid))
    monitor = threading.Thread(target=sample)
    monitor.start()
    starts.clear()
    ends.clear()
    ports.clear()
    cmd = [path, 'read', '--thread', 'speed']
    n = sizes.get(case, 1)
    urls = [f'{base}/{case}/{i}' for i in range(n)]
    try:
        if case == 'cache':
            cli(*cmd[1:], *urls)
            starts.clear()
            ends.clear()
            ports.clear()
        start = now()
        first, output = None, b''
        for i in range(0, n, limit):
            with subprocess.Popen(cmd + urls[i:i+limit], stdout=subprocess.PIPE, env=home) as p:
                head = p.stdout.readline()
                first = first or now()
                output += head + p.stdout.read()
                assert p.wait() == 0, output[:200]
        last = now()
        assert output.count(b'# Report') == n, output[:200]
        mark = {'large':b'abcdefghij', 'table':b'Score 69', 'paper':'Étape 23'.encode()}.get(case, b'On day 44')
        assert output.count(mark) >= n, output[:200]
    finally:
        done.set()
        monitor.join()
        peak[0] = max(peak[0], pss(pid))
        cli('stop')
    ms = [1000*x for x in (first-start, last-start, min(starts, default=start)-start,
                           max(ends, default=start)-min(starts, default=start), last-max(ends, default=start))]
    return [*ms, peak[0]/1024, len(encoding.encode_ordinary(output.decode())) if encoding else len(output.decode())/4, len(ports)]


if __name__ == '__main__':
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = 'http://127.0.0.1:%d' % server.server_port
    load = [subprocess.Popen(['yes'], stdout=subprocess.DEVNULL) for _ in range(int(os.getenv('BUSY',0)))]
    try:
        print('case binary  first    last    preGET   span    tail ms   peak MiB PSS  tokens  sockets', 'o200k_base' if encoding else 'approx chars/4')
        for case in os.getenv('CASES', ' '.join(pages)).split():
            rows = [[] for _ in sys.argv[1:]]
            for _ in range(int(os.getenv('RUNS',9))):
                for k, path in enumerate(sys.argv[1:]):
                    with tempfile.TemporaryDirectory() as tmp:
                        rows[k].append(measure(case, base, path, 200 if k else 20, dict(os.environ, BLOODLINE_HOME=tmp)))
            for k, samples in enumerate(rows):
                print(f'{case:8} {k}', *(f'{statistics.median(col):8.2f}' for col in zip(*samples)), flush=True)
    finally:
        for p in load:
            p.terminate()
