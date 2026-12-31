"""tests/apart.sh python3 tests/speed-S-TASK.py OLD_BINARY [NEW_BINARY]
Real front socket; the CLI fixtures from engines.rs, no accounts or network.
Milliseconds to first nonblank text, nearest-rank p50/p90. N=11 by default.
"""

import base64
import collections
import contextlib
import json
import math
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
from time import monotonic as now

fixtures = Path(__file__).with_name('engines.rs').read_text()
clock = '''#!/usr/bin/python3
import time,os
def mark(event):
    with open(os.path.expanduser("~/clock"),"a") as f: print(event,time.monotonic(),file=f)
'''


def install(home, engine):
    source = fixtures.split('const ' + engine.upper() + ': &str = r#"')[1].split('"#;')[0]
    source = source.replace("    reply(turn=dict(id=u))", "    mark('request'); reply(turn=dict(id=u))")
    source = source.replace("        send(type='system'", "        mark('request'); send(type='system'")
    source = source.replace(
        "        for ch in q:",
        """        gap=q.startswith('split')
        q=' Lime' if gap else 'Lime'
        mark('output')
        for ch in ([' ', 'Lime'] if gap else [q]):""",
    )
    # Keep the turn open long enough to see the stream, not just its final record.
    source = source.replace("if q.startswith('slow'): __import__('time').sleep(1.4)", "if gap: time.sleep(.15)")
    source = source.replace("    print('{", "    mark('auth'); print('{")
    source = source.replace(
        "        send(type='control_response',response=dict(request_id=v",
        "        mark('init'); send(type='control_response',response=dict(request_id=v",
    )
    source = source.replace("if m=='initialize':reply()", "if m=='initialize':mark('init'); reply()")
    path = home / engine
    path.write_text(clock + source)
    path.chmod(0o700)


@contextlib.contextmanager
def daemon(binary):
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        env = dict(HOME=tmp, BLOODLINE_HOME=tmp, PATH=tmp + ':/usr/bin:/bin')
        for plan in ['claude', 'codex']:
            install(home, plan)
            directory = home / '.local/state/omarchy/agents/accounts'
            directory.mkdir(parents=True, exist_ok=True)
            accounts = [
                dict(id='main', primary=True, accountId='one'),
                dict(id='side', home=tmp + '/side', accountId='two'),
            ]
            (directory / (plan + '.json')).write_text(json.dumps(dict(accounts=accounts)))

        def run(*args):
            return subprocess.check_output([binary, *args], env=env)

        run('ws', 'task.list')
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(20)
            link.connect(str(home / 'bloodline.front'))
            incoming = link.makefile()

            def send(op, **arg):
                link.sendall((json.dumps(dict(id=1, op=op, arg=arg)) + '\n').encode())

            def read():
                msg = json.loads(incoming.readline())
                assert 'error' not in msg, msg
                return msg

            def call(op, **arg):
                send(op, **arg)
                while True:
                    m = read()
                    if m.get('id') == 1:
                        return m['ok']

            try:
                for plan in ['claude', 'codex']:
                    call('engine.enable', id=plan + '@side')
                    call('engine.enable', id=plan)
                blob = None
                chunk = base64.b64encode(b'cost centre 27 | 250 dollars.   \n' * 3900).decode()
                for n in range(40):
                    b = call('blob.put', id=blob, type='text/plain', at=b['size'] if n else 0, last=n == 39, data=chunk)
                    blob = b['id']
                call('watch', scopes=['task:*'])

                def measure(engine, case, rows):
                    arg = dict(engine=engine, text='How much?', access='read')
                    op, count = 'task.new', 1
                    if case == 'switch':
                        engine += '@side' if measure.side else ''
                        measure.side = not measure.side
                        if engine in measure.tasks:
                            op, arg = 'task.send', dict(id=measure.tasks[engine], text='And yesterday?')
                        else:
                            arg['engine'] = engine
                    elif case == 'routine':
                        model = 'sonnet' if engine == 'claude' else 'other'
                        r = call(
                            'routine.put',
                            name='Check',
                            instructions='Is 8 even?',
                            schedule='every day at 7:00',
                            engine=engine,
                            model=model,
                            plan_ok=True,
                            enabled=False,
                            access='read',
                        )
                        op, arg = 'routine.run', dict(id=r['id'])
                    elif case == 'continued':
                        op, arg = 'task.send', dict(id=measure.last, text='And tomorrow?')
                    elif case in ('5MB', 'unread'):
                        arg['data'] = dict(
                            attach=[dict(kind='tab', url='https://example.test/', text=blob, unread=case == 'unread')]
                        )
                    elif case == 'long':
                        arg['text'] = 'Monthly revenue per customer: 30.\n' * 5300
                    elif case == 'split':
                        arg['text'] = 'split reply'
                    elif case == 'burst':
                        count = 20
                    (home / 'clock').write_text('')
                    start = now()
                    for _ in range(count):
                        send(op, **arg)
                    first, done, connected = {}, set(), {}
                    expected, answered = set(), set()
                    while len(expected & done) < count:
                        m = read()
                        t = now()
                        if m.get('id') == 1:
                            result = m['ok']
                            task = result.get('task') if case == 'routine' else arg.get('id', result.get('id'))
                            expected.add('task:' + task)
                            continue
                        scope = m['scope']
                        rec = m.get('now') or {}
                        if rec.get('line') == 'Connecting':
                            connected[scope] = t
                        assert rec.get('state') not in ('failed', 'stuck', 'stopped'), rec.get('line')
                        if (
                            m.get('live', {}).get('add', '').strip()
                            or rec.get('role') == 'agent'
                            and rec['text'].strip()
                        ):
                            first.setdefault(scope, t)
                        if rec.get('role') == 'agent' and rec['state'] == 'done':
                            answered.add(scope)
                        if scope in answered and m.get('kind') == 'task' and rec['state'] == 'done':
                            done.add(scope)
                            measure.last = rec['id']
                    if case == 'switch':
                        measure.tasks[engine] = measure.last
                    assert expected <= first.keys()
                    elapsed = max(first[k] for k in expected)
                    rows['total'].append(elapsed - start)
                    if count == 1:
                        c = connected[next(iter(expected))]
                        marks = {
                            name: float(at) for name, at in map(str.split, (home / 'clock').read_text().splitlines())
                        }
                        rows['queue'].append(c - start)
                        rows['auth'].append(marks.get('auth', c) - c)
                        ready = marks.get('auth', c)
                        rows['init'].append(marks.get('init', ready) - ready)
                        rows['setup'].append(marks['request'] - marks.get('init', ready))
                        rows['stub'].append(marks['output'] - marks['request'])
                        rows['front'].append(elapsed - marks['output'])

                measure.tasks, measure.side = {}, False
                yield measure
            finally:
                run('stop', '--force')


def report(rows):
    for name, values in rows.items():
        ordered = sorted(values)
        print(name, '/'.join(f'{1000*ordered[math.ceil(q*len(values))-1]:.2f}' for q in [0.5, 0.9]), end=' ')
    print(flush=True)


if __name__ == '__main__':
    with contextlib.ExitStack() as stack:
        runs = [stack.enter_context(daemon(b)) for b in sys.argv[1:]]
        assert runs
        for plan in ['claude', 'codex']:
            for case in os.getenv('CASES', 'new continued split long 5MB unread routine switch burst').split():
                results = [collections.defaultdict(list) for _ in runs]
                for i in range(int(os.getenv('N', '11'))):
                    for run, rows in zip(runs, results):
                        run(plan, case, rows)
                for idx, rows in enumerate(results):
                    print(plan, case, idx, end=' ')
                    report(rows)
