"""Agents: the boot-order roster, T3-style subagents, the delegate tool's
control actions and MCP server, skipping permission prompts, the Plan lane and
threads in several projects. Offline: fake harnesses only.
Run: python3 -B agents.py /abs/koyori"""
import fcntl, http.server, json, os, select, socket, struct, subprocess, sys, tempfile, termios, threading, time
from contextlib import contextmanager
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
ROSTER = '''max_subagents = 1
[[agents]]
name = "lead"
harness = "fake"
[[agents]]
name = "helper"
harness = "fake"
[[agents]]
name = "ghost"
harness = "codex"
'''
CLAUDE = f'#!{sys.executable}\n' + r'''
import json, sys
from pathlib import Path
a = sys.argv
def send(**d): print(json.dumps(d), flush=True)
q = json.loads(input()); text = q['message']['content']
with open('calls', 'a') as f: print(text.split('\n')[0], file=f)
mode = a[a.index('--permission-mode')+1]
assert '--allowedTools' in a and 'mcp__koyori__delegate' in a[a.index('--allowedTools')+1], a
config = a[a.index('--mcp-config')+1]
assert config.startswith('/') and 'TOKEN' not in ' '.join(a), a
Path('mcp.json').write_text(Path(config).read_text())
if text.startswith('[koyori plan mode]'):
    assert mode == 'manual', a
    send(type='system', subtype='init', session_id='s1', permissionMode='default')
    send(type='control_request', request_id='e1', request=dict(subtype='can_use_tool', tool_name='Edit', input={'file_path':'x'}, tool_use_id='t1'))
    r = json.loads(input())
    assert r['response']['response']['behavior'] == 'deny', r
    send(type='assistant', message=dict(content=[dict(type='text', text='1. Read 2. Change')]))
else:
    assert mode == 'bypassPermissions', a
    send(type='system', subtype='init', session_id='s1', permissionMode='bypassPermissions')
    send(type='assistant', message=dict(content=[dict(type='text', text='done'), dict(type='tool_use', name='Task', id='n1', input={'description':'explore'})]))
    send(type='user', message=dict(content=[dict(type='tool_result', tool_use_id='n1')]))
send(type='result', session_id='s1', subtype='success', result='ok', usage=dict(input_tokens=1000, output_tokens=20), total_cost_usd=0.25, modelUsage={'m':{'contextWindow':200000}})
'''


@contextmanager
def launch(home, width=160, args=(), project='demo', extra=None):
    root = home/project
    root.mkdir(exist_ok=True)
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=str(home/'bin'), KOYORI_SESSION='agents', **(extra or {}))
    for name in ('CONFIG_HOME', 'STATE_HOME', 'RUNTIME_DIR', 'CACHE_HOME', 'DATA_HOME'):
        (home/name).mkdir(mode=0o700, exist_ok=True)
        env['XDG_'+name] = str(home/name)
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 48, width, 0, 0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen([BIN, '--standalone', *args], cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    screen = Screen(48, width)
    stop = threading.Event()
    def drain():
        # Keep reading so a large repaint never blocks koyori while a query waits.
        while not stop.is_set():
            if select.select([master], [], [], 0.05)[0]:
                try:
                    screen.feed(os.read(master, 65536))
                except OSError:
                    return
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    sock = home/'RUNTIME_DIR/koyori/agents.sock'
    def rpc(action='status', **a):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(3)
            s.connect(str(sock))
            s.sendall(json.dumps(dict(v=1, id='t', action=action, args=a)).encode()+b'\n')
            return json.loads(s.makefile('rb').readline())
    def wait(keys=b'', *texts, test=None, t=6, **want):
        if keys:
            os.write(master, keys)
        end = time.monotonic()+t
        last = None
        while time.monotonic() < end:
            assert p.poll() is None, 'koyori exited'
            try:
                last = rpc()['result']
            except (FileNotFoundError, ConnectionRefusedError, KeyError):
                time.sleep(.02)
                continue
            if all(x in screen for x in texts) and want.items() <= last.items() and (test is None or test(last)):
                return last
            time.sleep(.02)
        raise AssertionError((want, texts, last, '\n'.join(map(''.join, screen.grid))))
    try:
        wait(mode='Insert')
        yield wait, rpc
        wait(b'\x1b', mode='Normal')
        os.write(master, b' q')
        assert p.wait(3) == 0
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
        stop.set()
        reader.join(2)
        os.close(master)
        os.close(slave)


def jobs(s):
    return [b['job'] for b in s['background']]


def subagents(home):
    (home/'bin').mkdir()
    cfg = home/'CONFIG_HOME/koyori/config.toml'
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text(ROSTER)
    with launch(home) as (w, rpc):
        w(agent='lead', route='fake')
        w(b'@', '@helper', 'not installed')
        w(b'\x15', draft_bytes=0)
        # Two agents, one task: ghost's harness is missing, so it falls back to helper.
        seen = []
        def one_at_a_time(s):
            seen.append(jobs(s))
            return jobs(s) == ['done', 'done']
        s = w(b'@helper @ghost count to three\r', test=one_at_a_time, t=12)
        assert all(j.count('running') <= 1 for j in seen), seen
        assert [b['parent'] for b in s['background']] == [1, 1], s['background']
        assert [b['agent'] for b in s['background']] == ['helper', 'helper'], s['background']
        w(b'', '#1.1', '#1.2', 'finished')
        print('PASS @agent dispatch, max_subagents queue, fallback past a missing harness')
        w(b'\x18h', mode='Normal')
        w(b'p', 'Result from #', mode='Insert', test=lambda s: s['draft_bytes'] > 20)
        w(b'\x03', draft_bytes=0)
        w(test=lambda s: s['inbox'] >= 2)
        w(b'/clear\r', 'Cleared', inbox=0)
        print('PASS left pane focus, paste a result into the parent, /clear')
        w(b'@helper alpha\n@helper beta\r', test=lambda s: len(s['background']) == 4)
        w(b'\x18x', test=lambda s: jobs(s)[2:] == ['stopped', 'stopped'] or jobs(s)[2:] == ['done', 'stopped'])
        print('PASS stopping the parent stops its subagents')
        w(b'/permissions\r', ask='Skip', mode='Confirm')
        w(b'y', skip=True, mode='Insert')
        w(b'/permissions\r', skip=False)
        print('PASS /permissions asks before skipping prompts')
        w(b'\x18A', mode='Agents')
        w(b'j')
        w(b'K', test=lambda s: (home/'CONFIG_HOME/koyori/agents.toml').exists())
        w(b' ', test=lambda s: 'enabled = false' in (home/'CONFIG_HOME/koyori/agents.toml').read_text())
        saved = (home/'CONFIG_HOME/koyori/agents.toml').read_text()
        assert saved.index('"helper"') < saved.index('"lead"') and 'enabled = false' in saved, saved
        w(b'\x1b', mode='Insert')
        w(b'@helper later\r', 'is off', test=lambda s: len(s['background']) == 4)
        w(b'\x03', draft_bytes=0)
        print('PASS Agents screen reorders and toggles, saved to agents.toml; a disabled agent is refused')
        # e steps an agent's effort; the thread running it follows and its subagents start with it.
        roster = home/'CONFIG_HOME/koyori/agents.toml'
        w(b'\x18A', mode='Agents')
        w(b'j')
        w(b'e', effort='low', test=lambda s: 'effort = "low"' in roster.read_text())
        w(b'E', effort=None, test=lambda s: 'effort' not in roster.read_text())
        w(b'k')
        w(b' eee', test=lambda s: 'effort = "high"' in roster.read_text() and 'enabled = false' not in roster.read_text())
        w(b'\x1b', mode='Insert', effort=None)
        w(b'\x14\x14', 'Effort: medium', effort='medium')
        w(b'@helper think hard\r', test=lambda s: len(s['background']) == 5 and s['background'][-1]['effort'] == 'high' and s['background'][-1]['job'] == 'done', t=12)
        w(b'\x14\x14\x14\x14', 'the CLI', effort=None)
        print('PASS effort: e in the Agents screen, the thread follows, a subagent starts with its agent\'s, ctrl+t cycles')
        # X in the left pane clears it: finished threads are archived; the open
        # one has no turns yet, so it stays.
        w(b'\x18h', mode='Normal')
        w(b'X', 'Clear the left pane?', mode='Confirm', test=lambda s: s['ask'].startswith('Nuke { threads: 5'))
        w(b'y', 'Archived 5 threads', mode='Normal', background=[], inbox=0)
        w(b'\x1b', mode='Insert')
        w(b'\x18X', 'Nothing to clear', mode='Insert')
        print('PASS clearing the left pane archives finished threads and empties the inbox')
        # With a turn behind it the open thread goes too; a fresh #1 opens in its place.
        old = w(b'note this\r', last='completed', turns=1)['thread']
        w(b'\x18X', 'This thread goes too', mode='Confirm', test=lambda s: s['ask'].endswith('open: true }'))
        w(b'y', 'Archived 1 thread', mode='Insert', turns=0, tab=1, background=[], test=lambda s: s['thread'] != old)
        print('PASS clearing the left pane takes the open thread too; a fresh one opens in its place')
        other = home/'other'
        other.mkdir()
        w(b'\x18P', mode='Projects')
        w(str(other).encode(), 'Open ')
        s = w(b'\r', project=str(other), mode='Insert')
        w(b'hi there\r', last='completed')
    with launch(home) as (w, rpc):
        s = w(test=lambda s: any(b['project'] == str(home/'other') for b in s['background']))
        assert len(s['background']) == 1, s['background']
        print('PASS a thread in another project, restored on restart; archived threads stay gone')


def delegate(home):
    (home/'bin').mkdir()
    claude = home/'bin/claude'
    claude.write_text(CLAUDE)
    claude.chmod(0o700)
    cfg = home/'CONFIG_HOME/koyori/config.toml'
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text('[[agents]]\nname = "lead"\nharness = "claude"\n[[agents]]\nname = "helper"\nharness = "fake"\n')
    args = ['--trust-workspace', '--dangerously-skip-permissions']
    with launch(home, args=args) as (w, rpc):
        w(agent='lead', route='claude', skip=True)
        w(b'go\r', '$0.25', '⚠ no prompts', last='completed')
        w(b'', 'explore')
        print('PASS --dangerously-skip-permissions, cost and context telemetry, native subagent shown')
        k = json.loads((home/'demo/mcp.json').read_text())['mcpServers']['koyori']
        env = k['env']
        token, thread = env['KOYORI_MCP_TOKEN'], env['KOYORI_MCP_THREAD']
        assert len(token) == 64 and k['args'] == ['mcp'], k
        r = rpc('agents', token=token, thread=thread)
        assert r['ok'] and [a['name'] for a in r['result']['agents']] == ['lead', 'helper'], r
        assert r['result']['can_delegate'] is True, r
        assert rpc('agents', token='0'*64, thread=thread)['error']['code'] == 'forbidden'
        assert rpc('delegate', thread=thread, tasks=[dict(task='x')])['error']['code'] == 'forbidden'
        r = rpc('delegate', token=token, thread=thread, tasks=[dict(task='sum it', agent='helper')])
        assert r['ok'], r
        child = r['result']['children'][0]['thread']
        end = time.monotonic()+8
        while (res := rpc('result', token=token, thread=child)['result'])['state'] != 'completed':
            assert time.monotonic() < end, res
            time.sleep(.1)
        assert 'Received: sum it' in res['answer'] and res['agent'] == 'helper', res
        print('PASS delegate control actions: token, roster, spawn, result')
        mcp = subprocess.Popen([BIN, 'mcp'], env=dict(env, PATH=''), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        def call(i, method, params):
            mcp.stdin.write(json.dumps(dict(jsonrpc='2.0', id=i, method=method, params=params))+'\n')
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())
        assert call(1, 'initialize', dict(protocolVersion='2025-06-18', capabilities={}, clientInfo=dict(name='t', version='1')))['result']['serverInfo']['name'] == 'koyori'
        r = call(2, 'tools/call', dict(name='delegate', arguments=dict(tasks=[dict(task='via mcp', agent='helper')])))
        text = r['result']['content'][0]['text']
        assert 'completed' in text and 'Received: via mcp' in text and not r['result'].get('isError'), r
        mcp.stdin.close()
        assert mcp.wait(3) == 0
        print('PASS koyori mcp delegates through the running instance')
        w(b'\t', lane='plan')
        w(b'plan it\r', '1. Read 2. Change', last='completed')
        calls = (home/'demo/calls').read_text().split('\n')
        assert calls[0] == 'go' and calls[1].startswith('[koyori plan mode]'), calls
        print('PASS Plan lane: plan note sent, edits declined, prompts kept even when skipping')
        saved = home/'CONFIG_HOME/koyori/agents.toml'
        w(b'\x18A', 'this run', mode='Agents')
        w(b't', test=lambda s: saved.exists() and 'delegate = false' in saved.read_text())
        assert 'dangerously_skip_permissions = false' in saved.read_text(), saved.read_text()
        w(b't', test=lambda s: 'delegate = true' in saved.read_text())
        w(b'\x1b', mode='Insert')
        print('PASS the --dangerously-skip-permissions flag is shown, never saved')


class Gateway(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        ok = self.path == '/gw/v1/models' and self.headers.get('Authorization') == 'Bearer test-key'
        self.send_response(200 if ok else 404)
        self.end_headers()
        models = [dict(id=m, context_length=200000) for m in ('first', 'second', 'third/one')]
        self.wfile.write(json.dumps(dict(data=models)).encode())


def catalog(home):
    (home/'bin').mkdir()
    claude = home/'bin/claude'
    claude.write_text(CLAUDE)
    claude.chmod(0o700)
    with http.server.ThreadingHTTPServer(('127.0.0.1', 0), Gateway) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        conn = home/'CONFIG_HOME/koyori/connections.toml'
        conn.parent.mkdir(parents=True, exist_ok=True)
        conn.write_text(f"""# Written by koyori /connect.
[gateways.lab]
kind = "bifrost"
base = "http://127.0.0.1:{server.server_port}/gw"
key = {{env = "TEST_KEY"}}
list_path = "v1/models"
[gateways.lab.models.first]
""")
        with launch(home, extra=dict(KOYORI_HARNESS='fake', TEST_KEY='test-key', http_proxy='http://127.0.0.1:1')) as (w, rpc):
            w(b'\x18m', 'lab / first', 'All lab models', mode='Model')
            # Every model the gateway lists shows up in /model itself.
            w(test=lambda s: {'lab / second', 'lab / third/one'} <= set(s['menu']['rows']))
            w(b'All lab', test=lambda s: s['menu']['selected'].startswith('All lab'))
            w(b'\r', mode='All models', test=lambda s: {'second', 'third/one'} <= set(s['menu']['rows']))
            w(b'secon', test=lambda s: s['menu']['selected'] == 'second')
            w(b'\r', route='claude', gateway='lab / second', mode='Insert')
            assert '[gateways.lab.models.second]' in conn.read_text(), conn.read_text()
            print('PASS the full gateway catalog: browse, pick and declare a model')
            w(b'\x18m', mode='Model')
            w(b'All lab\r', mode='All models', test=lambda s: 'first' in s['menu']['rows'])
            w(b'first', test=lambda s: s['menu']['selected'] == 'first')
            w(b'\x04', test=lambda s: '.first]' not in conn.read_text())
            w(b'\x15brand-new', test=lambda s: s['menu']['selected'] == 'Use brand-new')
            w(b'\r', gateway='lab / brand-new', mode='Insert')
            assert '[gateways.lab.models.brand-new]' in conn.read_text(), conn.read_text()
            print('PASS remove a declared model, add and use a typed model ID')
        server.shutdown()


with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    catalog(Path(tmp))
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    subagents(Path(tmp))
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    delegate(Path(tmp))
