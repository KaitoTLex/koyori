"""Direct: koyori's own agent loop (`koyori agent`, an ACP agent in koyori's
binary) through a PTY, on offline fakes of its model backends: `claude -p`
over stream-json, `opencode acp`, and an OpenAI-compatible and Anthropic
Messages server on 127.0.0.1. Direct leads the default boot order. No real
CLI, credentials or inference."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

# What the fake models answer, from the newest user message.
SCRIPT = r'''
import re
def reply(last, n_user):
    last = last.split('[end of earlier messages]')[-1]
    if '<result' in last:
        if 'tool="read"' in last and 'status="ok"' in last and 'hello' in last:
            return 'Now the edit.\n<tool name="edit" path="notes.txt">\n<old>\nhello\n</old>\n<new>\ngoodbye\n</new>\n</tool>'
        if 'tool="edit"' in last:
            return '```xml\n<tool name="bash">echo ran-$((40+2))</tool>\n```\n' if 'status="ok"' in last else 'The edit was declined.'
        if 'tool="bash"' in last:
            return 'All done: the command printed ran-42.' if 'ran-42' in last else 'All done; the command was declined.'
        if 'tool="write"' in last:
            return 'Write ok.' if 'status="ok"' in last else 'Plan: write plan.txt once allowed.'
        if 'tool="list"' in last:
            return 'Listed: ' + ', '.join(re.findall(r'\b\w+\.txt\b', last))
        if 'tool="delegate"' in last:
            m = re.search(r'Received: ([^\n<]*)', last)
            return 'The helper said: ' + (m.group(1).strip() if m else 'nothing')
        return 'Results seen.'
    if 'edit the notes' in last:
        return 'Let me read it first.\n<tool name="read">notes.txt</tool>'
    if 'plan the change' in last:
        return '<tool name="write" path="plan.txt">step one\n</tool>'
    if 'write a file' in last:
        return '<tool name="write" path="made.txt">made by direct\n</tool>'
    if 'list files' in last:
        return '<tool name="list" glob="*.txt"/>'
    if 'delegate it' in last:
        return '<tool name="delegate" agent="helper">echo from subagent</tool>'
    if 'think' in last:
        return 'THINK:pondering\nThought about it.'
    m = re.search(r'say (\w+)', last)
    if m:
        return f'{m.group(1).title()} from the fake model ({n_user} user messages).'
    return 'Okay.'
'''
CLAUDE = r'''
import os, sys, json, uuid
from pathlib import Path
home = Path(os.environ['HOME'])
sys.path.insert(0, str(home / 'fake'))
from script import reply
log = home / 'log'
def note(name, text):
    with open(log / name, 'a') as f: print(text, file=f)
def send(**d): print(json.dumps(d), flush=True)
a = sys.argv[1:]
note('claude-argv', json.dumps(a))
assert 'secret' not in os.environ and not any(k.endswith('_API_KEY') for k in os.environ), sorted(os.environ)
assert not any(k.startswith('KOYORI') or k.startswith('OPENCODE') for k in os.environ), sorted(os.environ)
def opt(name):
    return a[a.index(name) + 1] if name in a else None
assert '-p' in a and a.count('stream-json') == 2, a
assert opt('--tools') == '' and opt('--setting-sources') == '' and '--strict-mcp-config' in a and '--disable-slash-commands' in a, a
assert opt('--permission-mode') == 'dontAsk' and opt('--permission-prompts') == 'none' and opt('--system-prompt-snapshot') == 'off', a
assert opt('--system-prompt').startswith('You are koyori'), a
assert '--mcp-config' not in a and '--allowedTools' not in a, a
sessions = log / 'claude-sessions'
sessions.mkdir(exist_ok=True)
sid = opt('--resume')
if sid:
    if not (sessions / sid).exists():
        print(f'No conversation found with session ID: {sid}', file=sys.stderr); sys.exit(1)
else:
    sid = str(uuid.uuid4())
    (sessions / sid).write_text('')
if (home / 'signed-out').exists():
    send(type='system', subtype='init', session_id=sid, tools=[], mcp_servers=[], model='claude-fake')
    send(type='result', subtype='success', is_error=True, result='Not logged in · Please run /login', session_id=sid)
    sys.exit(1)
send(type='system', subtype='init', session_id=sid, tools=[], mcp_servers=[], model='claude-fake-4', permissionMode='dontAsk')
cost = 0.0
for line in sys.stdin:
    q = json.loads(line)
    assert q['type'] == 'user' and q['message']['role'] == 'user', q
    text = q['message']['content']
    with open(sessions / sid, 'a') as f: print(json.dumps(text), file=f)
    n = len((sessions / sid).read_text().splitlines())
    out = reply(text, n)
    if out.startswith('THINK:'):
        thought, out = out[6:].split('\n', 1)
        send(type='stream_event', event=dict(type='content_block_delta', index=0, delta=dict(type='thinking_delta', thinking=thought)))
    for i in range(0, len(out), 7):
        send(type='stream_event', event=dict(type='content_block_delta', index=1, delta=dict(type='text_delta', text=out[i:i+7])))
    send(type='assistant', session_id=sid, message=dict(role='assistant', content=[dict(type='text', text=out)]))
    cost += 0.01
    send(type='result', subtype='success', is_error=False, result=out, session_id=sid,
         usage=dict(input_tokens=100, output_tokens=10, cache_read_input_tokens=5), total_cost_usd=round(cost, 4),
         modelUsage={'claude-fake-4': dict(contextWindow=200000)})
'''
OPENCODE = r'''
import os, sys, json, uuid
from pathlib import Path
home = Path(os.environ['HOME'])
sys.path.insert(0, str(home / 'fake'))
from script import reply
log = home / 'log'
def note(name, text):
    with open(log / name, 'a') as f: print(text, file=f)
MODELS = ['fakeprov/model-a', 'fakeprov/model-b']
if sys.argv[1:] == ['models', '--standalone']:
    print('\n'.join(MODELS)); sys.exit()
assert sys.argv[1:] == ['acp'], sys.argv
assert 'secret' not in os.environ, sorted(os.environ)
cfg = json.loads(os.environ['OPENCODE_CONFIG_CONTENT'])
agent = cfg['agents']['koyori-direct']
# Every action denied: OpenCode offers the model none of its tools.
assert agent['permissions'] == [dict(action='*', resource='*', effect='deny')], agent
assert agent['system'].startswith('You are koyori') and agent['mode'] == 'primary', agent
assert cfg['default_agent'] == 'koyori-direct' and cfg['agents']['title'] == dict(disabled=True), cfg
def send(**d): print(json.dumps(dict(jsonrpc='2.0', **d)), flush=True)
sessions = log / 'opencode-sessions'
sessions.mkdir(exist_ok=True)
state = dict(model=MODELS[0], mode='build', effort='default')
def options():
    return [dict(id='model', category='model', type='select', currentValue=state['model'], options=[dict(value=m, name=m) for m in MODELS]),
            dict(id='effort', category='thought_level', type='select', currentValue=state['effort'], options=[dict(value=v, name=v) for v in ('high', 'max', 'default')]),
            dict(id='mode', category='mode', type='select', currentValue=state['mode'], options=[dict(value=m, name=m) for m in ('build', 'plan', 'koyori-direct')])]
sid = None
for line in sys.stdin:
    q = json.loads(line)
    m, p = q.get('method'), q.get('params', {})
    note('opencode-calls', m + ' ' + json.dumps({k: v for k, v in p.items() if k != 'prompt'}, sort_keys=True))
    if m == 'initialize':
        send(id=q['id'], result=dict(protocolVersion=1, agentCapabilities=dict(loadSession=True, sessionCapabilities=dict(resume={}, close={}))))
    elif m == 'session/new':
        assert p['mcpServers'] == [], p
        sid = 'ses_' + uuid.uuid4().hex[:8]
        (sessions / sid).write_text('')
        send(id=q['id'], result=dict(sessionId=sid, configOptions=options()))
    elif m == 'session/resume':
        if not (sessions / p['sessionId']).exists():
            send(id=q['id'], error=dict(code=-32002, message='Session not found')); continue
        sid = p['sessionId']
        send(id=q['id'], result=dict(configOptions=options()))
    elif m == 'session/set_config_option':
        state[p['configId']] = p['value']
        send(id=q['id'], result=dict(configOptions=options()))
    elif m == 'session/prompt':
        assert state['mode'] == 'koyori-direct', state
        text = p['prompt'][0]['text']
        with open(sessions / sid, 'a') as f: print(json.dumps(text), file=f)
        n = len((sessions / sid).read_text().splitlines())
        out = reply(text, n)
        for i in range(0, len(out), 11):
            send(method='session/update', params=dict(sessionId=sid, update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text=out[i:i+11]))))
        send(method='session/update', params=dict(sessionId=sid, update=dict(sessionUpdate='usage_update', used=500, size=128000, cost=dict(amount=0.003 * n, currency='USD'))))
        send(id=q['id'], result=dict(stopReason='end_turn', usage=dict(inputTokens=400, outputTokens=40, cachedReadTokens=0)))
    elif m == 'session/close':
        send(id=q['id'], result={})
    else:
        send(id=q['id'], error=dict(code=-32601, message='nope'))
'''
SERVER = r'''
import json, os, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
home = Path(sys.argv[1])
sys.path.insert(0, str(home / 'fake'))
from script import reply
KEYS = sys.argv[2:]
def text_of(content):
    return content if isinstance(content, str) else ''.join(c.get('text', '') for c in content)
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def respond(self, code, data):
        self.send_response(code); self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(data))); self.end_headers(); self.wfile.write(data)
    def do_GET(self):
        with open(home / 'log' / 'http-get', 'a') as f: print(self.path, file=f)
        if self.path.endswith('/models'):
            self.respond(200, json.dumps(dict(data=[dict(id='m1', context_length=64000), dict(id='vendor/listed-model')])).encode())
        else:
            self.respond(404, b'{}')
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get('Content-Length', 0))))
        auth = self.headers.get('Authorization') or 'x-api-key ' + self.headers.get('x-api-key', '')
        with open(home / 'log' / 'http', 'a') as f:
            print(json.dumps(dict(path=self.path, auth=auth, version=self.headers.get('anthropic-version'), body=body)), file=f)
        if not any(auth.endswith(' ' + k) for k in KEYS):
            self.respond(401, json.dumps(dict(error=dict(message='Incorrect API key', type='authentication_error'))).encode())
            return
        users = [m for m in body['messages'] if m['role'] == 'user']
        out = reply(text_of(users[-1]['content']), len(users))
        thought = None
        if out.startswith('THINK:'):
            thought, out = out[6:].split('\n', 1)
        self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers()
        def event(d):
            self.wfile.write(f'data: {json.dumps(d)}\n\n'.encode()); self.wfile.flush()
        if self.path.endswith('/messages'):
            event(dict(type='message_start', message=dict(model=body['model'], usage=dict(input_tokens=300, output_tokens=1, cache_read_input_tokens=7))))
            if thought: event(dict(type='content_block_delta', index=0, delta=dict(type='thinking_delta', thinking=thought)))
            for i in range(0, len(out), 9):
                event(dict(type='content_block_delta', index=1, delta=dict(type='text_delta', text=out[i:i+9])))
            event(dict(type='message_delta', delta=dict(stop_reason='end_turn'), usage=dict(output_tokens=30)))
            event(dict(type='message_stop'))
        else:
            if thought: event(dict(choices=[dict(index=0, delta=dict(reasoning_content=thought))]))
            for i in range(0, len(out), 9):
                event(dict(model=body['model'], choices=[dict(index=0, delta=dict(content=out[i:i+9]), finish_reason=None)]))
            event(dict(choices=[dict(index=0, delta={}, finish_reason='stop')]))
            event(dict(choices=[], usage=dict(prompt_tokens=200, completion_tokens=20, prompt_tokens_details=dict(cached_tokens=3), cost=0.002)))
            self.wfile.write(b'data: [DONE]\n\n'); self.wfile.flush()
s = ThreadingHTTPServer(('127.0.0.1', 0), H)
print(s.server_address[1], flush=True)
s.serve_forever()
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    (home/'fake').mkdir()
    (home/'log').mkdir()
    (home/'fake'/'script.py').write_text(SCRIPT)
    bin_ = home/'.local/bin'
    bin_.mkdir(parents=True)
    for name, src in [('claude', CLAUDE), ('opencode', OPENCODE)]:
        (bin_/name).write_text(f'#!{sys.executable}\n'+src)
        (bin_/name).chmod(0o700)
    (home/'fake'/'server.py').write_text(SERVER)
    server = subprocess.Popen([sys.executable, str(home/'fake'/'server.py'), tmp, 'lab-key', 'env-key'], stdout=subprocess.PIPE, text=True)
    port = int(server.stdout.readline())
    keys_dir = home/'.local/state/koyori/keys'
    keys_dir.mkdir(parents=True, mode=0o700)
    (home/'.local/state/koyori').chmod(0o700)
    for name, key in [('lab', 'lab-key'), ('bad', 'wrong-key')]:
        (keys_dir/name).write_text(key)
        (keys_dir/name).chmod(0o600)
    cfgdir = home/'.config/koyori'
    cfgdir.mkdir(parents=True)
    (cfgdir/'connections.toml').write_text(f'''
[gateways.lab]
kind = "chat"
base = "http://127.0.0.1:{port}/v1"
key = {{ file = "{keys_dir/'lab'}" }}
list_path = "models"
models = {{ m1 = {{ context = 64000 }} }}

[gateways.anth]
kind = "messages"
base = "http://127.0.0.1:{port}"
key = {{ file = "{keys_dir/'lab'}" }}
models = {{ claude-x = {{}} }}

[gateways.bad]
kind = "chat"
base = "http://127.0.0.1:{port}/v1"
key = {{ file = "{keys_dir/'bad'}" }}
models = {{ m1 = {{}} }}
''')
    project = home/'proj'
    project.mkdir()
    (project/'notes.txt').write_text('hello\n')
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='direct', secret='canary',
               OPENAI_API_KEY='env-key', OPENAI_BASE_URL=f'http://127.0.0.1:{port}/v1')
    master,slave=os.openpty()
    def setup():
        os.setsid()
        fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start(width=120, extra=()):
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
        return subprocess.Popen([binary,'--standalone',*extra],cwd=project,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=setup)
    output=bytearray()
    def drain():
        while select.select([master],[],[],0)[0]: output.extend(os.read(master,65536))
    def log(name):
        p=home/'log'/name
        return p.read_text().splitlines() if p.exists() else []
    def wait(text=b'',timeout=8,**want):
        end=time.monotonic()+timeout
        last=None
        while time.monotonic()<end:
            drain()
            assert proc.poll() is None,(output[-800:],)
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori'/(env['KOYORI_SESSION']+'.sock')))
                    s.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n')
                    last=json.loads(s.makefile('rb').readline())['result']
                    if text in output and all(last.get(k)==v if not callable(v) else v(last.get(k)) for k,v in want.items()): return last
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError): pass
            time.sleep(.02)
        raise AssertionError((want,text,last,output[-800:]))
    def keys(k): os.write(master,k)
    def call(*args):
        return subprocess.run([binary,*args],cwd=project,env=env,capture_output=True,text=True,timeout=5)
    def review(allow):
        s=wait(mode='Insert',approvals=1)
        keys(b'\x18r');s=wait(mode='Review')
        while not s['reviewed']:
            keys(b'j');s=wait(mode='Review',page=s['page']+1)
        keys(b'A' if allow else b'X');wait(mode='Decision');keys(b'y')
    proc=None
    try:
        listing=call('harness')
        lines=[l for l in listing.stdout.splitlines() if l.strip()]
        assert listing.returncode==0 and lines[0].split()[0]=='direct' and lines[0].endswith('ready'),listing
        assert "koyori's own agent \u00b7 claude, opencode, anth, bad, lab, openai" in lines[0],lines[0]
        assert [l.split()[0] for l in lines[1:]]==['opencode','dsh','claude','codex','agy'],listing
        assert not log('claude-argv'),'discovery runs nothing'
        print('PASS koyori harness: Direct first, its backends: the CLIs, /connect routes and a provider key')
        proc=start()
        # Direct leads the boot order: no harness flag, no config.
        wait(b'Direct',route='direct',agent='direct',trusted=False,turns=0,mode='Insert')
        keys(b'say hello\r');wait(mode='Confirm',ask='Trust',turns=0)
        keys(b'y');wait(trusted=True,turns=1,last='completed',mode='Insert')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        def turns(): return db.execute('select prompt,answer,state from turns order by ordinal').fetchall()
        def stats(): return [json.loads(b) for (b,) in db.execute("select body from events where kind='stats' order by seq")]
        answer=turns()[0][1]
        lines=answer.split('\n')
        # The session names the default; Claude Code's init frame names the model that ran, which the footer shows.
        assert lines[:3]==['direct \u00b7 default \u00b7 manual','direct \u00b7 claude/default \u00b7 manual','direct \u00b7 claude/claude-fake-4 \u00b7 manual'],answer
        assert 'Hello from the fake model (1 user messages).' in answer and answer.endswith('\n100 in / 10 out'),answer
        s=stats()[-1]
        assert (s['model'],s['input'],s['output'],s['cache'],s['window'],round(s['cost'],4))==('claude/claude-fake-4',100,10,5,200000,0.01),s
        argv=json.loads(log('claude-argv')[0])
        assert '--resume' not in argv and '--model' not in argv,argv
        saved=list((home/'.local/state/koyori/direct').iterdir())
        assert len(saved)==1 and saved[0].stat().st_mode&0o777==0o600,saved
        assert (home/'.local/state/koyori/direct').stat().st_mode&0o777==0o700
        print('PASS default boot: Direct on Claude Code as a tool-less model pipe; streamed answer, usage, cost; a private conversation file')
        # The overseers board knows a Direct orchestrator is ready to prompt.
        mark=len(output)
        keys(b'\x18O');wait(b'Overseers',mode='Overseers')
        time.sleep(.3);drain()
        assert b'Direct' in output[mark:] and b'not installed' not in output[mark:],output[mark:][-800:]
        keys(b'\x1b');wait(mode='Insert')
        print('PASS the overseers board shows the Direct orchestrator ready')
        keys(b'edit the notes\r');review(True)
        review(True)
        wait(turns=2,last='completed',approvals=0,mode='Insert')
        answer=turns()[1][1]
        assert (project/'notes.txt').read_text()=='goodbye\n'
        for part in ['Let me read it first.','Tool Read notes.txt t1\n','Tool t1 done','Tool Edit notes.txt t2\n','Allowed once ask1','Tool t2 done',
                     'Tool Run echo ran-$((40+2)) t3\n','Allowed once ask2','Tool t3 done','All done: the command printed ran-42.']:
            assert part in answer,(part,answer)
        assert '<tool' not in answer and '```' not in answer,answer
        argv=json.loads(log('claude-argv')[1])
        sid=argv[argv.index('--resume')+1]
        sent=[json.loads(l) for l in (home/'log'/'claude-sessions'/sid).read_text().splitlines()]
        assert sent[0]=='say hello' and sent[1]=='edit the notes' and len(sent)==5 and sent[2].startswith('<result n="1" tool="read" status="ok">'),sent
        assert len(log('claude-argv'))==2,'one process per turn'
        # On screen: tool rows and the footer's model, never the raw tags or route lines.
        wait(b'claude/claude-fake-4')
        assert b'<tool' not in output and b'<result' not in output and 'direct \u00b7 default \u00b7 manual'.encode() not in output,output[-2000:]
        print('PASS the loop: read, then an edit and a command approved on the review card; results go back as <result> blocks; resumes the CLI session')
        keys(b'edit the notes\r');wait(turns=3,last='completed')
        keys(b'\t');wait(lane='plan')
        keys(b'plan the change\r');wait(turns=4,last='completed',approvals=0)
        answer=turns()[3][1]
        assert 'Declined in plan mode' in answer and 'Plan: write plan.txt once allowed.' in answer and not (project/'plan.txt').exists(),answer
        keys(b'\t\t');wait(lane='build')
        print('PASS the Plan lane declines writes')
        keys(b'/permissions\r');wait(mode='Confirm',ask='Skip');keys(b'y');wait(skip=True,mode='Insert')
        keys(b'write a file\r');wait(turns=5,last='completed',approvals=0)
        assert (project/'made.txt').read_text()=='made by direct\n' and 'Allowed once ask1 \u00b7 skipping prompts' in turns()[4][1],turns()[4][1]
        keys(b'/permissions\r');wait(skip=False)
        print('PASS skipping prompts: koyori allows once for its own agent')
        # /model lists Direct's models by backend, with what the catalogs list.
        keys(b'/model\r');s=wait(mode='Model')
        want={'Direct \u00b7 default model','claude/sonnet','claude/opus','lab/m1','anth/claude-x','opencode/default','opencode/fakeprov/model-a','openai/vendor/listed-model','lab/vendor/listed-model'}
        end=time.monotonic()+8
        while not want<=set(s['menu']['rows']):
            assert time.monotonic()<end,(want-set(s['menu']['rows']),s['menu']);s=wait(mode='Model')
        assert s['menu']['selected']=='Direct \u00b7 default model',s['menu']
        keys(b'lab/m1');wait(mode='Model',menu=lambda m: bool(m) and m['selected']=='lab/m1')
        keys(b'\r');wait(route='direct',model='lab/m1',mode='Insert',notice='Using Direct \u00b7 lab/m1 from the next turn')
        keys(b'say lab\r');wait(turns=6,last='completed')
        answer=turns()[5][1]
        assert answer.startswith('direct \u00b7 lab/m1 \u00b7 manual\n') and 'Lab from the fake model' in answer and answer.endswith('200 in / 20 out'),answer
        req=json.loads(log('http')[-1])
        assert req['path']=='/v1/chat/completions' and req['auth']=='Bearer lab-key' and req['body']['model']=='m1',req
        msgs=req['body']['messages']
        assert msgs[0]['role']=='system' and msgs[0]['content'].startswith('You are koyori') and msgs[1]=={'role':'user','content':'say hello'},msgs[:2]
        assert msgs[-1]=={'role':'user','content':'say lab'} and len(turns())==6,msgs[-1]
        print('PASS a /connect route over HTTP in the same thread: the whole conversation, the route key as Bearer, streamed')
        keys(b'/model\r');wait(mode='Model',menu=lambda m: bool(m) and 'anth/claude-x' in m['rows'])
        keys(b'anth/claude-x\r');wait(model='anth/claude-x',mode='Insert')
        keys(b'think about it\r');wait(turns=7,last='completed')
        req=json.loads(log('http')[-1])
        assert req['path']=='/v1/messages' and req['version']=='2023-06-01' and req['body']['stop_sequences']==['<result n='],req
        assert '\u2234 pondering' in turns()[6][1] and 'Thought about it.' in turns()[6][1],turns()[6][1]
        keys(b'/model\r');wait(mode='Model',menu=lambda m: bool(m) and 'openai/m1' in m['rows'])
        keys(b'openai/m1\r');wait(model='openai/m1',mode='Insert')
        keys(b'say openai\r');wait(turns=8,last='completed')
        req=json.loads(log('http')[-1])
        assert req['auth']=='Bearer env-key' and 'Openai from the fake model' in turns()[7][1],(req['auth'],turns()[7][1])
        print('PASS Anthropic Messages with reasoning, and a provider key from the environment')
        keys(b'/model\r');wait(mode='Model',menu=lambda m: bool(m) and 'opencode/fakeprov/model-b' in m['rows'])
        keys(b'opencode/fakeprov/model-b\r');wait(model='opencode/fakeprov/model-b',mode='Insert')
        keys(b'say opencode\r');wait(turns=9,last='completed')
        calls=log('opencode-calls')
        assert [c.split()[0] for c in calls]==['initialize','session/new','session/set_config_option','session/set_config_option','session/prompt','session/close'],calls
        assert '"value": "koyori-direct"' in calls[2] and '"value": "fakeprov/model-b"' in calls[3],calls
        [ses]=os.listdir(home/'log'/'opencode-sessions')
        first=json.loads((home/'log'/'opencode-sessions'/ses).read_text().splitlines()[0])
        assert first.startswith('[koyori] Earlier messages') and '<message role="user">\nsay hello\n</message>' in first and first.endswith('say opencode'),first
        assert 'Opencode from the fake model' in turns()[8][1],turns()[8][1]
        print('PASS OpenCode as a model pipe: koyori\'s tool-less agent, the model set, the conversation caught up')
        keys(b'/model\r');wait(mode='Model',menu=lambda m: bool(m) and 'bad/m1' in m['rows'])
        keys(b'bad/m1\r');wait(model='bad/m1',mode='Insert')
        keys(b'say bad\r');wait(turns=10,last='failed')
        answer=turns()[9][1]
        assert 'HTTP 401' in answer and '/connect bad again with a valid key' in answer and 'wrong-key' not in answer,answer
        keys(b'/model\r');wait(mode='Model',menu=lambda m: bool(m) and 'claude/sonnet' in m['rows'])
        keys(b'claude/sonnet\r');wait(model='claude/sonnet',mode='Insert')
        (home/'signed-out').write_text('')
        keys(b'say signed\r');wait(turns=11,last='failed')
        answer=turns()[10][1]
        assert "Claude Code isn't signed in" in answer and 'run `claude` in a terminal and log in' in answer,answer
        (home/'signed-out').unlink()
        print('PASS errors say what to do: a refused key, a signed-out CLI')
        keys(b'say back\r');wait(turns=12,last='completed')
        argv=json.loads(log('claude-argv')[-1])
        assert argv[argv.index('--model')+1]=='sonnet' and argv[argv.index('--resume')+1]==sid,argv
        sent=[json.loads(l) for l in (home/'log'/'claude-sessions'/sid).read_text().splitlines()]
        assert sent[-1].startswith('[koyori] Earlier messages') and 'say opencode' in sent[-1] and sent[-1].endswith('say back'),sent[-1][-300:]
        print('PASS back on Claude Code: its session resumes and catches up on what other models saw')
        keys(b'\x18q');assert proc.wait(5)==0
        drain();output.clear()
        # Reopened: the thread keeps Direct and its model; the conversation resumes.
        proc=start(60)
        wait(b'Direct',route='direct',model='claude/sonnet',turns=12,trusted=True,mode='Insert')
        keys(b'say again\r');wait(turns=13,last='completed')
        argv=json.loads(log('claude-argv')[-1])
        assert argv[argv.index('--resume')+1]==sid,argv
        assert 'Again from the fake model' in turns()[12][1],turns()[12][1]
        print('PASS reopened: Direct and its model kept, the conversation resumed')
        keys(b'\x18q');assert proc.wait(5)==0
        drain();output.clear()
        # The agent can dispatch through koyori's MCP server.
        (cfgdir/'agents.toml').write_text('[[agents]]\nname = "direct"\nharness = "direct"\n\n[[agents]]\nname = "helper"\nharness = "fake"\n')
        proc=start(120)
        wait(b'Direct',route='direct',turns=13)
        keys(b'delegate it\r');wait(turns=14,last='completed',timeout=30)
        answer=turns()[13][1]
        assert 'Tool Delegate echo from subagent' in answer and 'The helper said: echo from subagent' in answer,answer
        print('PASS delegate: a subagent thread on the roster\'s helper, its answer back in the loop')
        keys(b'\x18q');assert proc.wait(5)==0
        # No CLI got a key or koyori's internals; no stray processes.
        assert all('_API_KEY' not in a for a in log('claude-argv'))
        print('PASS no keys in any argv')
        # A script prompts the Direct orchestrator (remote_prompt), as the board does.
        (cfgdir/'config.toml').write_text('remote_prompt = true\n')
        proc=start(120)
        wait(b'Direct',route='direct',turns=14)
        r=call('action','prompt',json.dumps({'text':'hello from a script'}),'--id','script-1')
        assert r.returncode==0 and json.loads(r.stdout)['state']=='sent',(r.stdout,r.stderr)
        wait(turns=15,last='completed',timeout=30)
        assert [t[2] for t in turns() if t[0]=='hello from a script']==['completed'],turns()[-2:]
        print('PASS action prompt reaches a Direct orchestrator')
        keys(b'\x18q');assert proc.wait(5)==0
    finally:
        if proc is not None and proc.poll() is None: proc.terminate();proc.wait(3)
        server.terminate();server.wait(3)
