"""tests/apart.sh python3 tests/speed-open.py /tmp/before target/release/bloodline"""
import argparse
import concurrent.futures
import contextlib
import http.server
import json
import os
import pathlib
import statistics
import subprocess
import sys
import tempfile
import threading
import time

# The answer changes on every request. Never count the last document as a hit.
button = '<button>Ticket ID</button>'
pages = {
    'small': button,
    '5MB': '<!--' + 'x' * 5_000_000 + '-->' + button,
    'photo': button + '<img src="/picture">',
    'never': button + '<img src="/lost">',
    'onload': '<p>Shop</p><img src="/picture"><script>onload=()=>document.body.innerHTML="' + button + '"</script>',
    'defer': '<p>Shop</p><script defer src="/script?ID"></script>',
    'data': '<p>Shop</p><script>fetch("/stock?ID").then(r=>r.text()).then(s=>document.body.innerHTML=s)</script>',
    'late': '<main aria-busy="true">Loading...</main><script>setTimeout(()=>document.body.innerHTML="' + button + '",200)</script>',
    'catalog': '<h1>Past orders</h1>' + '<article><a href="/detail">Invoice</a><picture><img width="80" height="60" alt="product" src="/picture"></picture></article>' * 16 + button,
    'busy': button + '<script>for(let t=Date.now();Date.now()-t<25;);</script>',
}


class Server(http.server.ThreadingHTTPServer):
    request_queue_size = 64

    def handle_error(self, request, client_address):
        if not isinstance(sys.exception(), (ConnectionError, TimeoutError)):
            super().handle_error(request, client_address)


class Site(http.server.BaseHTTPRequestHandler):
    disable_nagle_algorithm = True
    protocol_version = 'HTTP/1.1'

    def log_message(self, *_):
        pass

    def do_GET(self):
        path, _, nonce = self.path[1:].partition('?')
        if path in pages:
            self.server.ports[nonce] = self.client_address[1]
        mime = 'text/html'
        if path == 'lost':
            self.connection.settimeout(30)
            self.connection.recv(1)  # Until the tab leaves or closes.
            return
        if path == 'picture':
            time.sleep(.36)
            mime = 'image/svg+xml'
            html = '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60"/>'
        elif path == 'script':
            time.sleep(.17)
            mime = 'text/javascript'
            html = 'document.body.innerHTML="' + button + '"'
        elif path == 'stock':
            time.sleep(.23)
            html = button
        else:
            html = pages.get(path, '')
        body = html.replace('ID', nonce).encode()
        self.send_response(200)
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Content-Type', mime)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def idle(pid):
    # Linux process tree; shared memory counts once.
    tree = [pid]
    rows = subprocess.check_output(['ps', '-eo', 'pid=,ppid='], text=True).splitlines()
    children = [tuple(map(int, row.split())) for row in rows]
    for parent in tree:
        tree.extend(p for p, pp in children if pp == parent)
    pss, ticks = 0, {}
    for p in tree:
        try:
            proc = pathlib.Path('/proc', str(p))
            stat = (proc / 'stat').read_text().rsplit(')', 1)[1].split()
            ticks[p] = int(stat[11]) + int(stat[12])
            pss += int((proc / 'smaps_rollup').read_text().split('Pss:')[1].split()[0])
        except OSError:
            pass
    return pss / 1024, ticks


@contextlib.contextmanager
def agents(program, engine, count):
    with tempfile.TemporaryDirectory() as home:
        env = dict(PATH=os.environ['PATH'], HOME=os.environ['HOME'], BLOODLINE_HOME=home)
        pathlib.Path(home, 'config.json').write_text('{"maxJobs":20}')
        children = []
        try:
            for _ in range(count):
                p = subprocess.Popen([program, 'mcp'], env=env, text=True, stdin=-1, stdout=-1)
                children.append(p)
                response = call(p, 'session', engine=engine)
                assert engine in response, response
            pid = json.loads(subprocess.check_output([program, 'status'], env=env))['pid']
            yield children, pid
        finally:
            for p in children:
                p.stdin.close()
                p.wait()
            subprocess.run([program, 'stop', '--force'], env=env, stdout=-1, check=True)


def call(p, name, **args):
    params = dict(name=name, arguments=args, _meta={'threadId': f't{p.pid}'})
    print(json.dumps(dict(jsonrpc='2.0', id=1, method='tools/call', params=params)), file=p.stdin, flush=True)
    reply = json.loads(p.stdout.readline())['result']
    assert not reply.get('isError'), reply
    return reply['content'][0]['text']


def run(p, page):
    nonce = str(time.monotonic_ns())
    code = f"""const t=Date.now(); await open('{url}/{page}?{nonce}');
    const u=Date.now(), s=await snap({{full:true}}), v=Date.now();
    return [u-t,v-u,s.includes('Ticket {nonce}')?1:0].join(',')"""
    result = call(p, 'run', code=code).splitlines()[0]
    return [*map(int, result.split(',')), site.ports.pop(nonce)]


def bench(engine, cases, count):
    with contextlib.ExitStack() as stack, concurrent.futures.ThreadPoolExecutor(count) as pool:
        groups, pids = zip(*(stack.enter_context(agents(prog, engine, count)) for prog in args.programs))
        for group in groups:
            warm = list(pool.map(run, group, ['small'] * count))
            assert all(row[2] for row in warm), warm
        for page in cases:
            samples = [[] for _ in groups]
            for _ in range(args.runs):
                for group, rows in zip(groups, samples):
                    start = time.monotonic()
                    batch = list(pool.map(run, group, [page] * count))
                    wall = (time.monotonic() - start) * 1000
                    rows.append((wall, *map(statistics.median, zip(*(r[:2] for r in batch))), sum(r[2] for r in batch), {r[3] for r in batch}))
            for prog, rows in zip(args.programs, samples):
                total, opened, snap, correct, ports = zip(*rows)
                print(f'{engine} {page:8} {prog}  MCP {statistics.median(total):7.2f} ms  '
                      f'open {statistics.median(opened):4}  snap {statistics.median(snap):4}  '
                      f'correct {sum(correct)}/{count * args.runs}  connections {len(set.union(*ports))}', flush=True)
        time.sleep(2)
        starts = [idle(pid)[1] for pid in pids]
        time.sleep(2)
        for prog, pid, start in zip(args.programs, pids, starts):
            mb, end = idle(pid)
            ticks = sum(t - start.get(p, 0) for p, t in end.items())
            print(f'{engine} x{count} {prog} idle PSS {mb:.1f} MiB, {ticks} ticks in 2s', flush=True)


def exam():
    # The first outline only, not a model score or an HTTP self-test.
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
    from tests.exam.sites import ExamServer
    from tests.exam2.sites import Exam2Server
    from tests.exam3.sites import Exam3Server
    with contextlib.ExitStack() as stack:
        cases = []
        for cls, fixtures in [
            (ExamServer, {'spa/app': ['Harbor Redesign', 'Billing V2'], 'prices/chair': ['$289.00'], 'prices/lamps': ['$72.00', '$64.00']}),
            (Exam2Server, {'linearboard/board': ['ENG-407', 'ENG-409'], 'teamchat/app': ['coffee machine']}),
            (Exam3Server, {'desk/tickets': ['HD-301', 'HD-303']}),
        ]:
            srv = stack.enter_context(contextlib.closing(cls()))
            cases.extend((srv.base_url + '/s/' + path, checks) for path, checks in fixtures.items())
        for engine in engines:
            with contextlib.ExitStack() as group:
                clients = [group.enter_context(agents(prog, engine, 1))[0][0] for prog in args.programs]
                for address, checks in cases:
                    hits = [0] * len(clients)
                    for _ in range(args.runs):
                        for j, p in enumerate(clients):
                            result = call(p, 'run', code=f"await open('{address}'); return snap({{full:true}})")
                            hits[j] += all(key in result for key in checks)
                    print(engine, address.split('/s/')[1], hits, 'of', args.runs, flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('programs', nargs='+')
    parser.add_argument('--runs', type=int, default=9)
    parser.add_argument('--pages', nargs='+', choices=pages, default=list(pages))
    parser.add_argument('--engine', choices=['chrome', 'blood'])
    parser.add_argument('--exam', action='store_true')
    args = parser.parse_args()
    engines = [args.engine] if args.engine else ['chrome', 'blood']
    if args.exam:
        exam()
        sys.exit()
    with Server(('127.0.0.1', 0), Site) as site:
        site.ports = {}
        url = f'http://127.0.0.1:{site.server_port}'
        threading.Thread(target=site.serve_forever, daemon=True).start()
        for engine in engines:
            if cases := [p for p in args.pages if p != 'busy']:
                bench(engine, cases, 1)
            if 'busy' in args.pages:
                bench(engine, ['busy'], 20)
        site.shutdown()
