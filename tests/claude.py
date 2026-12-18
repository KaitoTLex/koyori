"""Offline black-box tests. No inherited config or provider paths."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

binary = os.path.abspath(sys.argv[1])
def shown(word, out):  # a card row may end inside the word: allow cursor moves and colors
    return re.search(rb'(?:\x1b\[[0-9;?]*[A-Za-z])*'.join(re.escape(bytes([c])) for c in word), out)
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='wire')
    cli = home/'.local/bin/claude'
    cli.parent.mkdir(parents=True)
    cli.write_text(f'#!{sys.executable}\nraise AssertionError()\n')
    cli.chmod(0o700)
    env['secret']='canary'
    master,slave=os.openpty()
    def setup():
        os.setsid()
        fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start(provider,width=45,extra=(),trust=True):
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
        args=(['--harness',provider] if provider else [])+(['--trust-workspace'] if trust else [])
        return subprocess.Popen([binary,'--standalone',*args,*extra],cwd=tmp,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=setup)
    output=bytearray()
    def wait(**want):
        end=time.monotonic()+5
        last=None
        while time.monotonic()<end:
            while select.select([master],[],[],0)[0]: output.extend(os.read(master,65536))
            assert proc.poll() is None, output[-500:]
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori'/ (env['KOYORI_SESSION']+'.sock')))
                    s.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n')
                    last=json.loads(s.makefile('rb').readline())['result']
                    if want.items()<=last.items(): return last
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError): pass
            time.sleep(.01)
        raise AssertionError((want,last,output[-500:]))
    def keys(k): os.write(master,k)
    def call(*args):
        return subprocess.run([binary,*args], cwd=tmp, env=env, capture_output=True, text=True,timeout=3)
    cli.write_text(f'#!{sys.executable}\nopen("launched","w").close()\n')
    report=call('harness-doctor')
    assert report.returncode==0 and str(cli) in report.stdout and 'passive' in report.stdout,report
    assert not (home/'launched').exists()
    listing=call('harness')
    assert listing.returncode==0 and str(cli) in listing.stdout and 'ready' in listing.stdout,listing
    assert 'agy' in listing.stdout and 'not installed' in listing.stdout,listing
    assert 'already installed' in call('harness','install','claude').stdout
    assert not (home/'launched').exists()
    print('PASS passive discovery in ~/.local/bin')
    cli.write_text(f'#!{sys.executable}\n'+r'''
import os,sys,time,json
from pathlib import Path
a=sys.argv
assert 'secret' not in os.environ
assert '-p' in a and a.count('stream-json')==2 and '--include-partial-messages' in a
assert a[a.index('--permission-mode')+1]=='manual'
assert a[a.index('--permission-prompt-tool')+1]=='stdio'
with open('efforts','a') as f: print(a[a.index('--effort')+1] if '--effort' in a else '-',file=f)
def send(**d): print(json.dumps(d),flush=True)
q=json.loads(input()); text=q['message']['content']
assert q['type']=='user' and q['message']['role']=='user'
if text=='first': assert '--resume' not in a
else: assert a[a.index('--resume')+1]=='sid'
with open('calls','a') as f: print(text,file=f)
if text=='bad': print('not json');sys.exit()
if text=='big': print('x'*1100000);sys.exit()
if text=='lost':
    if not os.fork(): time.sleep(12)
    sys.exit(1)
send(type='system',subtype='init',session_id='sid',permissionMode='auto' if text=='unsafe' else 'default')
if text=='changed':send(type='system',subtype='status',permissionMode='bypassPermissions')
if text=='streamerror':send(type='stream_event',event=dict(type='error',error={'message':'sensitive'}))
if text=='oversize':send(type='control_request',request_id='long',request=dict(subtype='can_use_tool',tool_name='Read',input={'file_path':'x'*17000}))
if text=='foreign':send(type='assistant',session_id='other',message=dict(content=[]))
if text=='hang':
    if not os.fork():
        os.setsid();Path('pid').write_text(str(os.getpid()))
    time.sleep(20)
thinking=[]
if text=='first':
    # Thinking streams before the text, then arrives whole in the message.
    for part in ('weigh it\n','then act'):
        send(type='stream_event',event=dict(type='content_block_delta',index=0,delta=dict(type='thinking_delta',thinking=part)))
    thinking=[dict(type='thinking',thinking='weigh it\nthen act',signature='sig')]
send(type='stream_event',event=dict(type='content_block_delta',delta=dict(type='text_delta',text='streamed')))
send(type='assistant',message=dict(content=thinking+[dict(type='text',text='streamed'),dict(type='tool_use',name='Read',id='u1',input={})]))
send(type='user',message=dict(content=[dict(type='tool_result',tool_use_id='u1')]))
if text in ('review','allow','duplicate','cancel'):
    data={'file_path':'abc','note':'Z'*1800+'TAILMARK'}
    def ask():send(type='control_request',request_id='ask',request=dict(subtype='can_use_tool',tool_name='Read',input=data,tool_use_id='u1',description='check'))
    ask()
    if text=='duplicate': ask()
    if text=='cancel':
        while not Path('cancel').exists():time.sleep(.01)
        send(type='control_cancel_request',request_id='ask')
        time.sleep(.2)
    else:
        r=json.loads(input())
        expected=dict(behavior='allow',updatedInput=data) if text=='allow' else dict(behavior='deny',message='Declined by user')
        assert r==dict(type='control_response',response=dict(subtype='success',request_id='ask',response=expected))
        send(type='assistant',message=dict(content=[dict(type='text',text='decision received')]))
send(type='result',session_id='sid',subtype='success',result='streamed',usage=dict(input_tokens=4,output_tokens=8))
''')
    proc=start('claude')
    try:
        wait(route='claude');assert not (home/'calls').exists()
        keys(b'junk first\x01\x1bd\x04\r');wait(turns=1,last='completed')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        prompt,answer=db.execute('select prompt,answer from turns').fetchone()
        assert prompt=='first' and answer.count('streamed')==1 and 'Read' in answer and 'u1 done' in answer and '4 in / 8 out' in answer,answer
        assert answer.count('\u2234 weigh it\n\u2234 then act\n')==1 and answer.index('then act')<answer.index('streamed'),answer
        for n,p in enumerate(['bad','big','lost','unsafe'],2):
            keys(p.encode()+b'\r');wait(turns=n,last='failed')
        keys(b'hang\r');wait(turns=6,running=True)
        end=time.monotonic()+3
        while not (home/'pid').exists() and time.monotonic()<end: time.sleep(.01)
        keys(b'\x18x');wait(last='interrupted')
        assert not Path('/proc',(home/'pid').read_text()).exists()
        keys(b'\x18q');assert proc.wait(2)==0
        print('PASS prompt send stream tools usage malformed oversized leader loss unsafe mode interrupt detached reap')
        proc=start('claude',160);wait(turns=6,running=False)
        keys(b'next\r');wait(turns=7,last='completed')
        assert (home/'calls').read_text().splitlines()==['first','bad','big','lost','unsafe','hang','next']
        print('PASS reopen explicit resume without retry')
        keys(b'\x18q');assert proc.wait(2)==0
        proc=start('fake');wait(route='fake');keys(b'/model\r');wait(mode='Model');keys(b'login\r');wait(route='claude',mode='Insert')
        keys(b'review\r');wait(approvals=1)
        keys(b'queued\r');wait(queued=1)
        keys(b'\x18r');wait(mode='Review');keys(b'X');wait(mode='Decision');keys(b'y');wait(turns=8,last='completed',queued=1)
        keys(b'/dequeue\r');wait(draft_bytes=6,queued=0,turns=8);keys(b'\r');wait(turns=9,last='completed',queued=0)
        assert 'decision received' in db.execute("select answer from turns where prompt='review'").fetchone()[0]
        keys(b'allow\r');wait(approvals=1);keys(b'\x18r');wait(mode='Review')
        keys(b'Ay');wait(mode='Review',approvals=1,page=1)
        for i in range(2,10):
            keys(b'j');s=wait(page=i)
            if s['reviewed']:break
        wait(reviewed=True);assert shown(b'TAILMARK',output)
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=10,last='completed')
        keys(b'duplicate\r');wait(turns=11,last='failed')
        keys(b'cancel\r');wait(approvals=1);keys(b'\x18r');wait(mode='Review');(home/'cancel').touch();wait(approvals=0,mode='Insert',last='completed')
        print('PASS picker queue exact deny/allow review tail paging duplicate and cancellation')
        for n,p in enumerate(['changed','foreign','oversize','streamerror'],13):
            keys(p.encode()+b'\r');wait(turns=n,last='failed',approvals=0)
        assert b'sensitive' not in output
        print('PASS permission drift session mismatch oversized card stream error')
        keys(b'\x18q');assert proc.wait(2)==0
        # Effort: Ctrl-T steps it, Claude gets --effort, the route line names it; /effort resets it.
        env['KOYORI_SESSION']='effort'
        proc=start('claude',160);wait(route='claude',turns=0,effort=None)
        keys(b'\x14\x14');wait(effort='medium')
        keys(b'first\r');wait(turns=1,last='completed')
        assert (home/'efforts').read_text().splitlines()[-1]=='medium'
        answer=db.execute("select answer from turns where prompt='first' order by rowid desc").fetchone()[0]
        assert answer.startswith('claude \u00b7 CLI default \u00b7 manual \u00b7 medium effort\n') and answer.count('streamed')==1,answer
        efforts=['default','low','medium','high','xhigh','max']
        keys(b'/effort\r');wait(mode='Effort',menu=dict(filter='',selected='medium',rows=efforts))
        keys(b'\x1b[A\x1b[A');wait(mode='Effort',menu=dict(filter='',selected='default',rows=efforts))
        keys(b'\r');wait(mode='Insert',effort=None)
        keys(b'plain\r');wait(turns=2,last='completed')
        assert (home/'efforts').read_text().splitlines()[-1]=='-'
        answer=db.execute("select answer from turns where prompt='plain'").fetchone()[0]
        assert answer.startswith('claude \u00b7 CLI default \u00b7 manual\n'),answer
        keys(b'\x18q');assert proc.wait(2)==0
        print('PASS effort: ctrl+t and /effort, --effort only when set, named on the route line')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
    env.update(KOYORI_CONFIG=str(home/'routes.toml'),SELECTED='synthetic-only',ANTHROPIC_API_KEY='decoy',CLAUDE_CODE_OAUTH_TOKEN='decoy')
    cfg=home/'routes.toml'
    declaration="""[gateways.lab]
kind='bifrost'
base='http://127.0.0.1:7001/demo'
key={env='SELECTED'}
models={chosen={},second={}}
"""
    cfg.write_text(declaration)
    cli.write_text(f'#!{sys.executable}\n'+r'''
import os,sys,json
from pathlib import Path
a=sys.argv;e=os.environ
Path('started').touch()
assert e['ANTHROPIC_BASE_URL']=='http://127.0.0.1:7001/demo/anthropic'
assert e['ANTHROPIC_AUTH_TOKEN']=='synthetic-only' and not e['ANTHROPIC_API_KEY']
assert 'SELECTED' not in e and 'decoy' not in e.values() and 'synthetic-only' not in str(a)
assert a.count('--model')==1 and a[a.index('--model')+1]=='chosen'
assert a[a.index('--setting-sources')+1]=='' and Path.home()!=Path.cwd()
q=json.loads(input())['message']['content']
if q!='go':assert a[a.index('--resume')+1]=='routed'
else:assert '--resume' not in a
with open('routed','a') as f:print(q,file=f)
print(json.dumps(dict(type='system',subtype='init',session_id='routed',model='wrong' if q=='drift' else 'chosen',permissionMode='manual')))
if q=='leak':print(json.dumps(dict(type='assistant',message=dict(content=[dict(type='text',text=e['ANTHROPIC_AUTH_TOKEN'])]))))
print(json.dumps(dict(type='result',session_id='routed',subtype='success',result='ok')),flush=True)
''')
    env['KOYORI_SESSION']='route'
    args=['--route','lab','--model','chosen']
    output.clear();proc=start('claude',extra=args)
    try:
        wait(route='claude',turns=0)
        deadline=time.monotonic()+2
        while b'chosen' not in output and time.monotonic()<deadline:wait(route='claude')
        assert b'lab' in output and b'chosen' in output and not (home/'started').exists(),output[-900:]
        keys(b'go\r');wait(last='completed');assert (home/'routed').read_text()=='go\n'
        print('PASS explicit Claude route, model, isolated child')
    finally:
        if proc.poll() is None:keys(b'\x18q');proc.wait(3)
    for change,extra in [(declaration.replace('7001','7002'),args),(declaration,args[:-1]+['second']),(declaration,[])]:
        cfg.write_text(change)
        (home/'started').unlink(missing_ok=True)
        proc=start('claude',extra=extra)
        try:
            wait(route='claude');keys(b'blocked\r');wait(last='failed')
            assert not (home/'started').exists(),'native mismatch launched'
        finally:
            if proc.poll() is None:proc.terminate();proc.wait(2)
    print('PASS reject changed base, model or login before launch')
    for bad in (declaration.replace('bifrost','chat'),declaration.replace("key={env='SELECTED'}",''),declaration+'timeout_ms=10\n'):
        cfg.write_text(bad)
        assert 'unsupported Claude' in call('--harness','claude','--trust-workspace',*args).stderr
    cfg.write_text(declaration)
    proc=start('fake')
    try:
        wait(route='fake');keys(b'\x18m');wait(mode='Model')
        # Every harness is listed: the ones missing last, with their installers.
        # Direct first: Claude Code's login and the route as its backends.
        rows=['Direct \u00b7 default model','claude/default','claude/sonnet','claude/opus','claude/haiku','lab/chosen','lab/second',
              'CLI login \u00b7 default model','sonnet','opus','haiku','opusplan','lab / chosen','lab / second','All lab models\u2026','Fake','Connect\u2026','OpenCode','DeepSeek Harness','Codex','Antigravity']
        wait(menu=dict(filter='',selected='Fake',rows=rows))
        keys(b'\x1b[A');keys(b'\x1b[A');keys(b'\x1b[A');wait(menu=dict(filter='',selected='lab / chosen',rows=rows))
        keys(b'\x1b[B');wait(menu=dict(filter='',selected='lab / second',rows=rows))
        keys(b'\x1b[A');wait(menu=dict(filter='',selected='lab / chosen',rows=rows))
        keys(b'\r');wait(route='claude',gateway='lab / chosen',running=False,mode='Insert');assert not (home/'started').exists()
        keys(b'\x18n');wait(route='claude',gateway='lab / chosen',turns=0,tab=2);keys(b'/previous\r');wait(route='claude',tab=1)
        keys(b'again\r');wait(last='completed');assert (home/'routed').read_text()=='go\nagain\n'
        assert b'synthetic-only' not in output and 'synthetic-only' not in str(db.execute('select body from events').fetchall())
        print('PASS offline keyboard selection, per-thread isolation, matching resume')
        for turn,prompt in enumerate(['drift','leak'],6):
            keys(prompt.encode()+b'\r');wait(turns=turn,last='failed',running=False)
        assert b'synthetic-only' not in output and 'synthetic-only' not in str(db.execute('select body from events').fetchall())
        print('PASS reported model drift and echoed credential rejected')
    finally:
        if proc.poll() is None:proc.terminate();proc.wait(2)

    cli.write_text(f'#!{sys.executable}\n'+r'''
import json
from pathlib import Path
q=json.loads(input())['message']['content']
Path('trusted-call').write_text(q)
print(json.dumps(dict(type='system',subtype='init',session_id='t1',permissionMode='default')))
print(json.dumps(dict(type='result',session_id='t1',subtype='success',result='ok')),flush=True)
''')
    env.pop('KOYORI_CONFIG')
    env['KOYORI_SESSION']='trust'
    proc=start(None,trust=False)
    try:
        # Direct leads the boot order, on the installed Claude Code as its model pipe.
        wait(route='direct',trusted=False,mode='Insert')
        keys(b'hello\r');wait(mode='Confirm',ask='Trust',turns=0)
        keys(b'n');wait(mode='Insert',draft_bytes=5,turns=0);assert not (home/'trusted-call').exists()
        keys(b'\r');wait(mode='Confirm',ask='Trust');keys(b'y')
        wait(trusted=True,turns=1,last='completed',draft_bytes=0)
        assert (home/'trusted-call').read_text()=='hello'
        assert (home/'.local/state/koyori/trusted').read_text().splitlines()==[str(Path(tmp).resolve())]
        keys(b'\x03');wait(draft_bytes=0);keys(b'\x03');assert proc.wait(2)==0
        proc=start(None,trust=False);wait(route='direct',trusted=True)
        keys(b'\x03\x03');assert proc.wait(2)==0
        print('PASS Direct on an auto-detected Claude, trust asked once per folder, Ctrl-C twice quits')
    finally:
        if proc.poll() is None:proc.terminate();proc.wait(2)
