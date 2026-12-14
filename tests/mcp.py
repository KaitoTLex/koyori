"""Offline `koyori mcp`: stdio JSON-RPC 2.0 against a fake koyori control socket."""
import json, os, re, select, socket, subprocess as sp, sys, tempfile, threading, time, tomllib
from pathlib import Path

binary = os.path.abspath(sys.argv[1])
VERSION = tomllib.loads((Path(__file__).resolve().parents[1]/'Cargo.toml').read_text())['package']['version']
PARENT = '0f6f1c2e-5b1d-4c2e-9f7a-0123456789ab'
TOKEN = '5e'*32
A = '11111111-2222-4333-8444-55555555555a'
B = '66666666-7777-4888-9999-aaaaaaaaaaab'
NOT_DONE = 'call check with this id for its answer.'

class Refuse(dict):
    """An ok:false reply: {code, message}."""

class Fake:
    """koyori's side: one request line per connection, answered by self.reply(action, args)."""
    def __init__(self, path):
        self.seen, self.errors, self.reply = [], [], None
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(path); os.chmod(path, 0o600); self.server.listen(16)
        threading.Thread(target=self.loop, daemon=True).start()
    def loop(self):
        while True:
            conn, _ = self.server.accept()
            with conn:
                try:
                    req = json.loads(conn.makefile('rb').readline())
                    self.seen.append((time.monotonic(), req))
                    out = self.reply(req['action'], req['args'])
                    frame = dict(v=1, id=req['id'])
                    if isinstance(out, Refuse): frame.update(ok=False, error=dict(out, retryable=False))
                    else: frame.update(ok=True, result=out)
                    conn.sendall(json.dumps(frame).encode()+b'\n')
                except Exception as e: self.errors.append(repr(e))
    def take(self):
        assert not self.errors, self.errors
        seen, self.seen = self.seen, []
        return [r for _, r in seen]
    def polled(self):
        return any(r['action'] == 'result' for _, r in self.seen)

class Mcp:
    """`koyori mcp` on pipes; every stdout line must be one JSON-RPC object."""
    def __init__(self, path=None):
        env = dict(PATH=os.environ.get('PATH', ''), KOYORI_MCP_SOCKET=path or sock, KOYORI_MCP_THREAD=PARENT, KOYORI_MCP_TOKEN=TOKEN, KOYORI_MCP_NOTES='1')
        self.p = sp.Popen([binary, 'mcp'], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, env=env)
        self.buf, self.last, self.progress = b'', 0, []
    def write(self, data):
        self.p.stdin.write(data); self.p.stdin.flush()
    def send(self, **msg):
        self.write(json.dumps(dict(jsonrpc='2.0', **msg)).encode()+b'\n')
    def read(self, timeout=8):
        end = time.monotonic()+timeout
        while b'\n' not in self.buf:
            left = end-time.monotonic()
            assert left > 0 and select.select([self.p.stdout], [], [], left)[0], ('no message', fake.errors)
            chunk = os.read(self.p.stdout.fileno(), 1 << 16)
            assert chunk, 'stdout closed'
            self.buf += chunk
        line, self.buf = self.buf.split(b'\n', 1)
        msg = json.loads(line)
        assert msg.pop('jsonrpc') == '2.0', msg
        return msg
    def quiet(self, seconds):
        assert not self.buf and not select.select([self.p.stdout], [], [], seconds)[0], os.read(self.p.stdout.fileno(), 4096)
    def call(self, name, arguments=None, meta=None):
        self.last += 1
        params = dict(name=name)
        if arguments is not None: params['arguments'] = arguments
        if meta: params['_meta'] = meta
        self.send(id=self.last, method='tools/call', params=params)
        self.progress = []
        while 'id' not in (msg := self.read(10)):
            assert msg['method'] == 'notifications/progress', msg
            self.progress.append(msg['params'])
        assert msg['id'] == self.last and set(msg) == {'id', 'result'}, msg
        return msg['result']
    def close(self):
        self.p.stdin.close()
        assert self.p.wait(2) == 0
        assert self.buf == b'' and self.p.stdout.read() == b'' and self.p.stderr.read() == b''

def text(result):
    [content] = result['content']
    assert content['type'] == 'text', content
    return content['text']
def nulls(v):
    if isinstance(v, dict): return any(nulls(x) for x in v.values())
    if isinstance(v, list): return any(nulls(x) for x in v)
    return v is None
def until(cond, timeout=5):
    end = time.monotonic()+timeout
    while not cond():
        assert time.monotonic() < end, 'timed out'
        time.sleep(.01)
def child(thread, tab, agent, state, answer='', error=None, approvals=0):
    return dict(thread=thread, tab=tab, agent=agent, state=state, answer=answer, error=error, approvals=approvals)
def slow(action, args):
    if action == 'delegate': return dict(children=[dict(thread=A, tab=7, agent='agy', state='running')])
    return child(A, 7, 'agy', 'running')

procs = []
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    sock = os.path.join(tmp, 'k.sock')
    fake = Fake(sock)
    try:
        env = dict(PATH=os.environ.get('PATH', ''), KOYORI_MCP_SOCKET=sock, KOYORI_MCP_THREAD=PARENT, KOYORI_MCP_TOKEN=TOKEN)
        for bad in (dict(KOYORI_MCP_SOCKET='k.sock'), dict(KOYORI_MCP_SOCKET=None), dict(KOYORI_MCP_SOCKET='/'+'x'*120),
                    dict(KOYORI_MCP_THREAD=PARENT.upper()), dict(KOYORI_MCP_THREAD=PARENT.replace('-', '')), dict(KOYORI_MCP_THREAD=None),
                    dict(KOYORI_MCP_TOKEN=TOKEN[1:]), dict(KOYORI_MCP_TOKEN=TOKEN.upper()), dict(KOYORI_MCP_TOKEN='g'*64), dict(KOYORI_MCP_TOKEN=None)):
            run = sp.run([binary, 'mcp'], env={k: v for k, v in {**env, **bad}.items() if v is not None},
                         input=b'{"jsonrpc":"2.0","id":1,"method":"ping"}\n', capture_output=True, timeout=5)
            assert run.returncode != 0 and run.stdout == b'' and len(run.stderr.strip().splitlines()) == 1, (bad, run)
        assert fake.take() == []
        print('PASS bad environment: one stderr line, nonzero exit, no protocol output')

        m = Mcp(); procs.append(m.p)
        for asked, want in (('2025-03-26',)*2, ('2024-11-05',)*2, ('2025-06-18',)*2, ('2099-01-01', '2025-06-18')):
            m.send(id=asked, method='initialize', params=dict(protocolVersion=asked, capabilities={}, clientInfo=dict(name='test', version='0')))
            init = m.read()
            assert init['id'] == asked and init['result']['protocolVersion'] == want, init
        r = init['result']
        assert r['capabilities'] == dict(tools=dict(listChanged=False)) and r['serverInfo'] == dict(name='koyori', version=VERSION), r
        assert 'parallel' in r['instructions'] and 'self-contained' in r['instructions'], r
        m.send(method='notifications/initialized')
        m.send(id='p1', method='ping')
        assert m.read() == dict(id='p1', result={})
        print('PASS initialize negotiates the version; notifications get no reply')

        m.send(id=2, method='resources/list')
        assert m.read() == dict(id=2, error=dict(code=-32601, message='Method not found'))
        m.send(method='notifications/unknown', params={})
        m.send(id=3, result={})
        m.write(b'{"jsonrpc":"2.0","id":4,"method":\n')
        assert m.read() == dict(id=None, error=dict(code=-32700, message='Parse error'))
        m.write(b'[]\n')
        assert m.read() == dict(id=None, error=dict(code=-32600, message='Invalid Request'))
        m.write(b'{"jsonrpc":"2.0","id":5,"method":"ping","pad":"'+b'x'*(1 << 20)+b'"}\n')
        big = m.read()
        assert big['id'] is None and big['error']['code'] in (-32600, -32700), big
        m.write(b'\n')
        m.send(id=6, method='tools/call', params=dict(name='shell', arguments={}))
        assert m.read()['error']['code'] == -32602
        m.send(id=7, method='ping')
        assert m.read() == dict(id=7, result={})
        print('PASS -32601, -32700, -32600 for invalid and oversized lines, -32602 for unknown tools')

        m.send(id=8, method='tools/list')
        tools = {t['name']: t for t in m.read()['result']['tools']}
        assert list(tools) == ['agents', 'delegate', 'check', 'propose_todo', 'decision'], list(tools)
        for t in tools.values():
            s = t['inputSchema']
            assert len(t['description']) > 80 and s['type'] == 'object' and s['additionalProperties'] is False, t
        schema = lambda name: tools[name]['inputSchema']
        tasks = schema('delegate')['properties']['tasks']
        assert schema('delegate')['required'] == ['tasks'] and (tasks['minItems'], tasks['maxItems']) == (1, 6)
        assert tasks['items']['required'] == ['task'] and tasks['items']['additionalProperties'] is False
        assert tasks['items']['properties']['task']['maxLength'] == 8000 and schema('delegate')['properties']['wait']['type'] == 'boolean'
        assert schema('check')['required'] == ['threads'] and schema('propose_todo')['required'] == ['title']
        assert schema('decision')['required'] == ['choice', 'reason'] and 'required' not in schema('agents')
        print('PASS tools/list names, schemas and required fields')

        roster = [dict(slot=1, name='claude', harness='claude', label='Claude Code', model='sonnet', route=None, enabled=True, available=True, note='ready'),
                  dict(slot=2, name='codex', harness='codex', label='Codex', model=None, route=None, enabled=True, available=True, note='ready')]
        fake.reply = lambda action, args: dict(agents=roster, max_subagents=3, depth=0, can_delegate=True)
        r = m.call('agents')
        assert r == dict(content=[dict(type='text', text='1. claude — Claude Code · sonnet — ready\n2. codex — Codex · default — ready\nSubagents run 3 at a time.')]), r
        [req] = fake.take()
        assert req['v'] == 1 and req['action'] == 'agents' and req['args'] == dict(token=TOKEN, thread=PARENT) and re.fullmatch('[0-9a-f]{16,32}', req['id']), req
        fake.reply = lambda action, args: dict(agents=roster[:1], max_subagents=1, depth=1, can_delegate=False)
        r = m.call('agents', {})
        assert 'isError' not in r and text(r).endswith('Delegation is not available from this thread (nesting depth 1); do the work yourself.'), r
        fake.take()
        print('PASS agents: roster lines, default model, concurrency and nesting note')

        polls = {A: 0}
        def script(action, args):
            if action == 'delegate':
                return dict(children=[dict(thread=A, tab=3, agent='codex', state='queued'), dict(thread=B, tab=4, agent='claude', state='running')])
            assert action == 'result', action
            if args['thread'] == B: return child(B, 4, 'claude', 'failed', answer='partial B', error='boom: rate limited')
            polls[A] += 1
            if polls[A] <= 2: return child(A, 3, 'codex', 'running', approvals=int(polls[A] == 1))
            return child(A, 3, 'codex', 'completed', answer='ANSWER A\nsecond line')
        fake.reply = script
        r = m.call('delegate', dict(tasks=[dict(task='Task one', agent='codex'), dict(task='Task two')]), meta=dict(progressToken='tok-1'))
        assert 'isError' not in r and text(r) == '## #3 codex · completed\nANSWER A\nsecond line\n\n## #4 claude · failed\npartial B\nError: boom: rate limited', r
        assert m.progress == [dict(progressToken='tok-1', progress=1, total=2, message="1/2 subagents finished; 1 waiting for the user's approval in koyori"),
                              dict(progressToken='tok-1', progress=2, total=2, message='2/2 subagents finished')], m.progress
        seen = fake.seen
        reqs = fake.take()
        assert reqs[0]['action'] == 'delegate' and reqs[0]['args'] == dict(token=TOKEN, thread=PARENT, tasks=[dict(task='Task one', agent='codex'), dict(task='Task two')]), reqs[0]
        assert [(q['action'], q['args']) for q in reqs[1:]] == [('result', dict(token=TOKEN, thread=t)) for t in (A, B, A, A)], reqs
        assert all(q['v'] == 1 and re.fullmatch('[0-9a-f]{16,32}', q['id']) for q in reqs) and len({q['id'] for q in reqs}) == len(reqs), reqs
        assert not nulls(reqs), reqs
        times = [t for t, q in seen if q['args']['thread'] == A]
        gaps = [b-a for a, b in zip(times, times[1:])]
        assert len(gaps) == 2 and all(.8 < g < 1.8 for g in gaps), gaps
        print('PASS delegate wait=true: parallel children, 1 s polls, progress with approvals, answers and errors, exact control requests without nulls')

        def script(action, args):
            if action == 'delegate':
                return dict(children=[dict(thread=A, tab=5, agent='codex', state='queued'), dict(thread=B, tab=6, agent='claude', state='running')])
            if args['thread'] == A: return child(A, 5, 'codex', 'completed', answer='DONE A')
            return child(B, 6, 'claude', 'running', approvals=2)
        fake.reply = script
        r = m.call('delegate', dict(tasks=[dict(task='x'), dict(task='y', agent='claude')], wait=False))
        assert 'isError' not in r and text(r) == (f'## #5 codex · queued\nThread {A}: {NOT_DONE}\n\n## #6 claude · running\nThread {B}: {NOT_DONE}\n\n'
                                                  'Started: call check with these thread ids for their answers.'), r
        [req] = fake.take()
        assert req['action'] == 'delegate' and req['args'] == dict(token=TOKEN, thread=PARENT, tasks=[dict(task='x'), dict(task='y', agent='claude')]), req
        r = m.call('check', dict(threads=[A, B, A]))
        assert 'isError' not in r and text(r) == f"## #5 codex · completed\nDONE A\n\n## #6 claude · running\nPaused, waiting for the user's approval in koyori.\nThread {B}: {NOT_DONE}", r
        assert [(q['action'], q['args']) for q in fake.take()] == [('result', dict(token=TOKEN, thread=A)), ('result', dict(token=TOKEN, thread=B))]
        fake.reply = lambda action, args: child(A, 5, 'codex', 'completed', answer='HEAD'+'x'*30000+'TAIL')
        body = text(m.call('check', dict(threads=[A]))).split('\n', 1)[1]
        assert len(body) == 12000 and body.startswith('HEAD') and body.endswith('TAIL') and '\n[truncated]\n' in body, len(body)
        fake.take()
        print('PASS delegate wait=false returns thread ids at once; check reads states and answers, truncated to 12000 chars')

        for code, message, want in (('forbidden', 'forbidden', 'delegation is not allowed here: bad token or nesting limit'),
                                    ('busy', 'busy', 'too many threads or subagents; try later'),
                                    ('unknown_agent', 'unknown_agent', 'unknown agent; call agents for the roster names'),
                                    ('no_agent', 'no_agent', 'no enabled agent is available'),
                                    ('invalid_args', 'task too long', 'koyori rejected the arguments (task too long)'),
                                    ('teapot', 'short and stout', 'teapot: short and stout')):
            fake.reply = lambda action, args: Refuse(code=code, message=message)
            r = m.call('delegate', dict(tasks=[dict(task='x', agent='nobody')]))
            assert r == dict(content=[dict(type='text', text=want)], isError=True), r
        fake.reply = lambda action, args: Refuse(code='forbidden', message='forbidden')
        r = m.call('agents')
        assert r == dict(content=[dict(type='text', text='delegation is not allowed here: bad token or nesting limit')], isError=True), r
        r = m.call('check', dict(threads=[A]))
        assert r['isError'] is True and text(r) == f'## {A} · unknown\nError: delegation is not allowed here: bad token or nesting limit', r
        fake.take()
        print('PASS control errors map to readable isError results')

        gone = Mcp(os.path.join(tmp, 'missing.sock')); procs.append(gone.p)
        for name, args in (('agents', None), ('delegate', dict(tasks=[dict(task='x')])), ('check', dict(threads=[A]))):
            assert gone.call(name, args) == dict(content=[dict(type='text', text='koyori is not running')], isError=True)
        gone.close()
        os.chmod(sock, 0o660)
        r = m.call('agents')
        assert r['isError'] is True and 'ownership' in text(r) and fake.take() == [], r
        os.chmod(sock, 0o600)
        print('PASS koyori not running and a non-0600 socket are isError results; nothing sent')

        fake.reply = lambda action, args: dict(children=[dict(thread=A, tab=1, agent='codex', state='running')])
        for name, args in (('delegate', None), ('delegate', dict(tasks=[])), ('delegate', dict(tasks=[dict(task='a')]*7)),
                           ('delegate', dict(tasks=[dict(task='x'*8001)])), ('delegate', dict(tasks=[dict(task=' \n')])),
                           ('delegate', dict(tasks=[dict(task='a', model='x')])), ('delegate', dict(tasks=[dict(task='a', agent='')])),
                           ('delegate', dict(tasks=[dict(task='a')], wait='no')), ('delegate', dict(tasks='a')),
                           ('check', dict(threads=['nope'])), ('check', dict(threads=[])), ('check', dict(threads=[A]*7)),
                           ('propose_todo', dict(title='')), ('propose_todo', dict(title='a\nb')), ('propose_todo', dict(title='x'*257)),
                           ('decision', dict(choice='a')), ('decision', dict(choice='a', reason='b', extra=1)),
                           ('agents', dict(x=1)), ('agents', 'not an object')):
            r = m.call(name, args)
            assert r['isError'] is True and text(r), (name, args, r)
        assert fake.take() == []
        assert m.call('propose_todo', dict(title='Add parser tests')) == dict(content=[dict(type='text', text="Proposed; the user will review it in koyori's inbox.")])
        assert m.call('decision', dict(choice='Keep the server synchronous', reason='No runtime needed.\nSmaller.')) == dict(content=[dict(type='text', text='Recorded.')])
        assert fake.take() == []
        r = m.call('delegate', dict(tasks=[dict(task='é'*8000, agent=None)], wait=False))
        [req] = fake.take()
        assert 'isError' not in r and req['args']['tasks'] == [dict(task='é'*8000)], req
        print('PASS bad arguments are isError results that never reach koyori; propose_todo and decision acknowledge')

        fake.reply = slow
        m.send(id=100, method='tools/call', params=dict(name='delegate', arguments=dict(tasks=[dict(task='slow')]), _meta=dict(progressToken=9)))
        until(fake.polled)
        m.send(id=101, method='ping')
        assert m.read() == dict(id=101, result={})
        m.send(id=102, method='tools/list')
        m.send(id=103, method='tools/call', params=dict(name='agents'))
        m.send(method='notifications/cancelled', params=dict(requestId=103))
        m.quiet(1.2)
        m.send(method='notifications/cancelled', params=dict(requestId=100, reason='test'))
        queued = m.read()
        assert queued['id'] == 102 and len(queued['result']['tools']) == 5, queued
        m.send(id=104, method='ping')
        assert m.read() == dict(id=104, result={})
        assert len(fake.take()) >= 2
        m.quiet(2.5)
        assert fake.take() == []
        print('PASS cancel during a wait: no reply and no more polls; pings answered meanwhile; queued requests served after, a cancelled one dropped')

        w = Mcp(); procs.append(w.p)
        w.send(id=1, method='tools/call', params=dict(name='delegate', arguments=dict(tasks=[dict(task='slow')])))
        until(fake.polled)
        start = time.monotonic(); w.p.stdin.close()
        assert w.p.wait(2) == 0 and time.monotonic()-start < 2
        assert w.p.stdout.read() == b'' and w.p.stderr.read() == b''
        fake.take()
        start = time.monotonic(); m.close()
        assert time.monotonic()-start < 2
        print('PASS EOF exits 0 within 2 s, idle or waiting; nothing on stderr')
    finally:
        for p in procs:
            if p.poll() is None: p.kill(); p.wait()
