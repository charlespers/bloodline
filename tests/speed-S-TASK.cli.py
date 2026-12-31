"""tests/apart.sh unshare -rn python3 tests/speed-S-TASK.cli.py BINARY
Linux. Installed programs on PATH in an empty home, no network or turns.
Samples in ascending order, milliseconds except process-tree MiB (PSS).
"""

import os, subprocess as sp, json, time, signal, tempfile, pathlib as pl, sys

now = time.monotonic
exe = str(pl.Path(sys.argv[1]).resolve())
stats = {}


def add(key, n):
    stats.setdefault(key, []).append(n)


def pss(pid):
    f = pl.Path('/proc') / str(pid)
    try:
        own = int([l for l in (f / 'smaps_rollup').read_text().splitlines() if l.startswith('Pss:')][0].split()[1])
    except (ProcessLookupError, FileNotFoundError):
        return 0
    try:
        return own + sum(pss(c) for t in (f / 'task').iterdir() for c in (t / 'children').read_text().split())
    except (ProcessLookupError, FileNotFoundError):
        return own


def run(name, overlap=False):
    with tempfile.TemporaryDirectory() as home:
        env = dict(HOME=home, PATH='/usr/local/bin:/usr/bin:/bin', LANG='C.UTF-8')
        prompt = pl.Path(home) / 'prompt'
        prompt.write_text('Read only.')
        mcp = dict(
            command=exe, args=['task-mcp'], env=dict(BLOODLINE_FRONT=home + '/bloodline.front', BLOODLINE_SCOPE='test')
        )
        claude = name == 'claude'
        if claude:
            args = ('-p --input-format stream-json --output-format stream-json --verbose '
                    '--include-partial-messages --replay-user-messages --restricted --tools').split()
            args += ['', '--strict-mcp-config', '--mcp-config', json.dumps(dict(mcpServers=dict(bloodline=mcp)))]
            args += '--permission-mode manual --permission-prompt-tool stdio --system-prompt-file'.split()
            args += [str(prompt), '--system-prompt-snapshot', 'off', '--effort', 'low']
        else:
            args = ('app-server --stdio --forced-login-method chatgpt -c web_search="disabled" '
                    '-c project_doc_max_bytes=0 -c thread_unload_delay_secs=0 --enable skip_host_skill_discovery').split()
            disabled = ('skill_mcp_dependency_install shell_tool unified_exec view_image image_generation plugins '
                        'hooks multi_agent code_mode computer_use shell_snapshot memories apps')
            for f in disabled.split():
                args.extend(['--disable', f])
        start = now()
        if claude:
            auth = sp.Popen([name, 'auth', 'status', '--json'], cwd=home, env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
            if not overlap:
                auth.wait()
                add('auth', now() - start)
        opened = now()
        p = sp.Popen(
            [name, *args],
            cwd=home,
            env=env,
            stdin=sp.PIPE,
            stdout=sp.PIPE,
            stderr=sp.DEVNULL,
            text=True,
            start_new_session=True,
        )
        spawn = now()

        def send(**v):
            print(json.dumps(v), file=p.stdin, flush=True)

        def request(m, **params):
            send(method=m, params=params, id='x')
            for line in p.stdout:
                v = json.loads(line)
                if v.get('id') == 'x':
                    assert 'result' in v, m
                    return v['result']
            raise RuntimeError(m)

        try:
            if claude:
                send(type='control_request', request_id='x', request=dict(subtype='initialize'))
                for line in p.stdout:
                    v = json.loads(line)
                    if v.get('response', {}).get('request_id') == 'x':
                        assert v['response']['subtype'] == 'success'
                        break
                else:
                    raise RuntimeError('Claude init failed')
                auth.wait()
            else:
                request('initialize', clientInfo=dict(name='bloodline', version='0.3.0'))
                send(method='initialized')
                request('config/read')
                request('account/read', refreshToken=False)
            init = now()
            key = name + (' overlap' if overlap else '')
            add(key + ' total', init - start)
            add(key + ' spawn', spawn - opened)
            add(key + ' init', init - spawn)
            if not claude:
                t = request(
                    'thread/start',
                    ephemeral=True,
                    cwd=home,
                    sandbox='read-only',
                    approvalPolicy='on-request',
                    approvalsReviewer='user',
                    modelProvider='openai',
                    config=dict(mcp_servers=dict(bloodline_task=mcp)),
                )
                thread = now()
                tools = request('mcpServerStatus/list', threadId=t['thread']['id'])
                assert tools['data'] and 'read' in tools['data'][0]['tools']
                add(key + ' thread', thread - init)
                add(key + ' mcp', now() - thread)
            add(key + ' MiB', pss(p.pid) / 1024)
        finally:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()


for i in range(int(os.getenv('N', '11'))):
    run('codex')
    run('claude')
    run('claude', overlap=True)
for k, vs in stats.items():
    vs.sort()
    print(k, [round(v * (1 if k.endswith('MiB') else 1000), 2) for v in vs])
