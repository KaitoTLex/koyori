"""Offline OpenCode (opencode acp) adapter: a fake of OpenCode's ACP server and
of `opencode models` in ~/.local/bin, driven through a PTY. KOYORI_HARNESS
picks OpenCode; Direct, which would run on it, leads the default boot order."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

# One process per prompt. Its stderr goes to /dev/null, so failures land in fake.log.
FAKE = r'''
import os,sys,json,traceback
from pathlib import Path
def log(name,text):
    with open(name,'a') as f:print(text,file=f)
def send(**d):print(json.dumps(dict(jsonrpc='2.0',**d)),flush=True)
def read():
    line=sys.stdin.readline();assert line,'EOF'
    v=json.loads(line);assert v.pop('jsonrpc')=='2.0',v
    return v
def update(**u):send(method='session/update',params=dict(sessionId='ses_1',update=u))
# As OpenCode: every model of every provider in one flat option, more than
# koyori's effort list keeps; effort is the model's variants.
MODELS=['anthropic/claude-sonnet-5-5','bifrost/anthropic/claude-sonnet-5-5']+[f'openrouter/vendor/model-{i:02}' for i in range(40)]+['openrouter/~anthropic/claude-opus-latest']
VARIANTS={'anthropic/claude-sonnet-5-5':['high','max'],'openrouter/~anthropic/claude-opus-latest':['low','medium','high']}
def state():
    p=Path('model.json')
    return json.loads(p.read_text()) if p.exists() else dict(model=MODELS[0],effort='default')
def options():
    s=state();out=[dict(id='model',name='Model',category='model',type='select',currentValue=s['model'],
        options=[dict(value=m,name=m.split('/')[0].title()+' / '+m.split('/')[-1]) for m in MODELS])]
    if s['model'] in VARIANTS:
        out.append(dict(id='effort',name='Effort',category='thought_level',type='select',currentValue=s['effort'],
            options=[dict(value=v,name=v.title()) for v in VARIANTS[s['model']]+['default']]))
    out.append(dict(id='mode',name='Session Mode',category='mode',type='select',currentValue='build',options=[dict(value='build',name='Build')]))
    return out
def env():
    e=os.environ
    assert e.get('OPENCODE_CONFIG')=='/run/opencode.json' and e.get('BIFROST_API_KEY')=='bf-test',dict(e)
    assert 'secret' not in e and 'OPENCODE_SESSION_ID' not in e and 'OPENCODE_TERMINAL' not in e,dict(e)
    # The inline config: the user's own rules, then koyori's ask rules unless prompts are skipped.
    log('content',e.get('OPENCODE_CONFIG_CONTENT','-'))
def models():
    log('lists',' '.join(sys.argv[1:]));env()
    print('\n'.join(sorted(MODELS+['opencode/big-pickle'])))
def main():
    log('starts',' '.join(sys.argv[1:]))
    if sys.argv[1:]==['models','--standalone']:return models()
    assert sys.argv[1:]==['acp'],sys.argv
    env()
    q=read();p=q['params']
    assert q['id']==0 and q['method']=='initialize' and p['protocolVersion']==1 and p['clientInfo']['name']=='koyori',q
    assert p['clientCapabilities']==dict(fs=dict(readTextFile=False,writeTextFile=False),terminal=False),p
    send(id=0,result=dict(protocolVersion=1,agentCapabilities=dict(loadSession=True,mcpCapabilities=dict(http=True,sse=False),
        sessionCapabilities=dict(additionalDirectories={},close={},delete={},fork={},list={},resume={})),
        authMethods=[dict(id='opencode-login',name='Login with opencode')],agentInfo=dict(name='OpenCode',version='2.4.3')))
    q=read();how=q['method'];cwd=os.getcwd()
    (k,)=q['params'].pop('mcpServers')
    assert k['name']=='koyori' and k['args']==['mcp'] and 'type' not in k,k
    if how=='session/new':
        assert q['params']==dict(cwd=cwd),q
        send(id=q['id'],result=dict(sessionId='ses_1',configOptions=options()))
    else:
        # Resumed: no history replay, no session/load.
        assert how=='session/resume' and q['params']==dict(sessionId='ses_1',cwd=cwd),q
        send(id=q['id'],result=dict(configOptions=options()))
    update(sessionUpdate='available_commands_update',availableCommands=[dict(name='compact',description='Compact the session')])
    log('sessions',how)
    q=read()
    while q['method']=='session/set_config_option':
        p=q['params'];s=state();assert p['sessionId']=='ses_1',q
        if p['configId']=='model':
            if p['value'] not in MODELS:
                send(id=q['id'],error=dict(code=-32602,message='model not found: '+p['value']));return
            s=dict(model=p['value'],effort='default')
        else:
            assert p['configId']=='effort' and p['value'] in VARIANTS.get(s['model'],[])+['default'],q
            s['effort']=p['value']
        Path('model.json').write_text(json.dumps(s))
        log('options',p['configId']+'='+p['value'])
        send(id=q['id'],result=dict(configOptions=options()))
        q=read()
    rid=q['id']
    assert q['method']=='session/prompt' and q['params']['sessionId']=='ses_1' and len(q['params']['prompt'])==1,q
    text=q['params']['prompt'][0]['text'];log('calls',text.split('\n')[0])
    def ask(tool):
        send(id='perm',method='session/request_permission',params=dict(sessionId='ses_1',toolCall=tool,
            options=[dict(optionId='once',kind='allow_once',name='Allow once'),dict(optionId='always',kind='allow_always',name='Always allow'),dict(optionId='reject',kind='reject_once',name='Reject')]))
        r=read();assert r['id']=='perm' and set(r)=={'id','result'} and r['result']['outcome']['outcome']=='selected',r
        log('decisions',r['result']['outcome']['optionId'])
    if text.endswith('autherr'):
        send(id=rid,error=dict(code=-32000,message='provider authentication required'));return
    if text.endswith('edit'):
        # Full-file previews, as OpenCode sends: far over the card's limit.
        ask(dict(toolCallId='e1',name='edit',title='src/big.rs',kind='edit',status='pending',locations=[dict(path=cwd+'/src/big.rs')],
            rawInput=dict(filePath='src/big.rs',oldString='old',newString='NEWTEXT'),
            content=[dict(type='diff',path=cwd+'/src/big.rs',oldText='x'*20000,newText='y'*20000)]))
    if text.endswith('run'):
        ask(dict(toolCallId='r1',name='shell',title='rm -rf build',kind='execute',status='pending',locations=[dict(path=cwd)],rawInput=dict(command='rm -rf build',cwd=cwd)))
    update(sessionUpdate='agent_thought_chunk',messageId='m1:reasoning:0',content=dict(type='text',text='Reading foo'))
    update(sessionUpdate='agent_message_chunk',messageId='m1',content=dict(type='text',text='Hello from '))
    update(sessionUpdate='agent_message_chunk',messageId='m1',content=dict(type='text',text='OpenCode'))
    # Announced by name alone, then with its input.
    update(sessionUpdate='tool_call',toolCallId='t1',name='read',title='read',kind='read',status='pending',locations=[],rawInput={})
    update(sessionUpdate='tool_call_update',toolCallId='t1',status='in_progress',kind='read',title='read',locations=[dict(path=cwd+'/src/foo.rs')],rawInput=dict(path='src/foo.rs'))
    update(sessionUpdate='tool_call_update',toolCallId='t1',status='completed',content=[])
    update(sessionUpdate='tool_call',toolCallId='t2',name='shell',title='shell',kind='execute',status='pending',locations=[dict(path=cwd)],rawInput=dict(cwd=cwd))
    update(sessionUpdate='tool_call_update',toolCallId='t2',status='in_progress',kind='execute',title='cargo test',locations=[dict(path=cwd)],rawInput=dict(command='cargo test',cwd=cwd))
    update(sessionUpdate='tool_call_update',toolCallId='t2',status='failed',content=[])
    # The session's cost so far: 0.5 a turn.
    n=len(Path('calls').read_text().splitlines())
    update(sessionUpdate='usage_update',used=1200,size=200000,cost=dict(amount=0.5*n,currency='USD'))
    send(id=rid,result=dict(stopReason='end_turn',usage=dict(inputTokens=1000,outputTokens=200,totalTokens=1250,cachedReadTokens=50)))
    q=read();assert q['method']=='session/close' and q['params']==dict(sessionId='ses_1'),q
    log('closes','ses_1');send(id=q['id'],result={})
try:main()
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    own = json.dumps(dict(permissions=[dict(action='read',resource='*.pem',effect='deny')]))
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='oc', secret='canary', OPENCODE_CONFIG_CONTENT=own,
               OPENCODE_CONFIG='/run/opencode.json', BIFROST_API_KEY='bf-test', OPENCODE_SESSION_ID='ses_outer', OPENCODE_TERMINAL='1',
               KOYORI_HARNESS='opencode')
    cli = home/'.local/bin/opencode'
    cli.parent.mkdir(parents=True)
    cli.write_text(f'#!{sys.executable}\n'+FAKE)
    cli.chmod(0o700)
    master,slave=os.openpty()
    def setup():
        os.setsid()
        fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start(width):
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
        return subprocess.Popen([binary,'--standalone'],cwd=tmp,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=setup)
    output=bytearray()
    def drain():
        while select.select([master],[],[],0)[0]: output.extend(os.read(master,65536))
    def fake(name):
        p=home/name
        return p.read_text().splitlines() if p.exists() else []
    def wait(text=b'',**want):
        end=time.monotonic()+6
        last=None
        while time.monotonic()<end:
            drain()
            assert proc.poll() is None,(output[-500:],fake('fake.log'))
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori'/(env['KOYORI_SESSION']+'.sock')))
                    s.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n')
                    last=json.loads(s.makefile('rb').readline())['result']
                    if (text(output) if callable(text) else text in output) and want.items()<=last.items(): return last
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError): pass
            time.sleep(.01)
        raise AssertionError((want,text,last,output[-500:],fake('fake.log')))
    def keys(k): os.write(master,k)
    def call(*args):
        return subprocess.run([binary,*args],cwd=tmp,env=env,capture_output=True,text=True,timeout=3)
    def review():  # page through the whole request
        s=wait(mode='Review')
        while not s['reviewed']:
            keys(b'j');s=wait(mode='Review',page=s['page']+1)
        return s
    listing=call('harness')
    lines=[l for l in listing.stdout.splitlines() if l.strip()]
    assert listing.returncode==0 and [l.split()[0] for l in lines]==['direct','opencode','dsh','claude','codex','agy'],listing
    assert lines[0].endswith('opencode  ready') and str(cli) in lines[1] and lines[1].endswith('ready') and all('not installed' in l for l in lines[2:]),listing
    assert not (home/'starts').exists()
    print('PASS passive discovery: Direct on OpenCode first, then OpenCode, ready')
    proc=start(60)
    try:
        # KOYORI_HARNESS picks OpenCode, as the roster's opencode agent.
        wait(b'OpenCode',route='opencode',agent='opencode',trusted=False,mode='Insert',turns=0)
        keys(b'hi\r');wait(mode='Confirm',ask='Trust',turns=0);assert not (home/'starts').exists()
        keys(b'y');wait(trusted=True,turns=1,last='completed',mode='Insert')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        def turns(): return db.execute('select prompt,answer,state from turns order by ordinal').fetchall()
        def stats(): return [json.loads(b) for (b,) in db.execute("select body from events where kind='stats' order by seq")]
        [(prompt,answer,state)]=turns()
        lines=answer.split('\n')
        assert lines[0]=='opencode \u00b7 default \u00b7 manual' and lines[1]=='opencode \u00b7 anthropic/claude-sonnet-5-5 \u00b7 manual',answer
        assert '\u2234 Reading foo\nHello from OpenCode' in answer and answer.count('Hello from OpenCode')==1,answer
        assert 'Tool Read src/foo.rs t1\n' in answer and 'Tool t1 done' in answer,answer
        assert 'Tool Run cargo test t2\n' in answer and 'Tool t2 failed' in answer and 'Read read' not in answer,answer
        assert answer.endswith('\n1000 in / 200 out'),answer
        [s]=stats()
        assert (s['model'],s['input'],s['output'],s['cache'],s['context'],s['window'],s['cost'])==('anthropic/claude-sonnet-5-5',1000,200,50,1200,200000,0.5),s
        assert fake('sessions')==['session/new'] and fake('closes')==['ses_1'] and fake('options')==[],(fake('sessions'),fake('options'))
        # OpenCode allows everything by default: koyori's inline rules make edits and commands ask.
        asks=json.loads(own)['permissions']+[dict(action=a,resource='*',effect='ask') for a in ('edit','shell')]
        assert [json.loads(c) for c in fake('content')]==[dict(permissions=asks)],fake('content')
        print('PASS new session, streamed text and reasoning, tool rows once their input arrives, usage, cost, the model that ran')
        keys(b'edit\r');wait(b'Approval needed',approvals=1,running=True)
        keys(b'\x18r');review()
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=2,last='completed',approvals=0,mode='Insert')
        keys(b'run\r');wait(approvals=1,running=True);keys(b'\x18r');review()
        keys(b'X');wait(mode='Decision');keys(b'y');wait(turns=3,last='completed',approvals=0,mode='Insert')
        assert fake('decisions')==['once','reject'] and fake('sessions')==['session/new']+['session/resume']*2,(fake('decisions'),fake('sessions'))
        edit,run=turns()[1][1],turns()[2][1]
        assert 'Approval ask1 \u00b7 src/big.rs' in edit and 'Allowed once ask1' in edit and 'Declined ask1' in run,(edit,run)
        print('PASS session/resume, permission requests on the review card: allow once, reject once; full-file previews fit the card')
        keys(b'\x14'*5);wait(effort='max')
        keys(b'deep\r');wait(turns=4,last='completed')
        assert fake('options')==['effort=max'],fake('options')
        answer=turns()[-1][1];assert answer.startswith('opencode \u00b7 default \u00b7 manual \u00b7 max effort\n') and 'not offered' not in answer,answer
        print('PASS effort: the model\'s variant set with session/set_config_option')
        # /model lists what `opencode models` lists (a private server, not the user's service).
        keys(b'/model\r');s=wait(b'OpenCode',mode='Model')
        opus='openrouter/~anthropic/claude-opus-latest'
        rows=s['menu']['rows']
        assert s['menu']['selected']=='config \u00b7 default model' and rows.index('Direct \u00b7 default model')<rows.index('config \u00b7 default model'),s['menu']
        end=time.monotonic()+6
        while not {opus,'opencode/big-pickle','bifrost/anthropic/claude-sonnet-5-5'}<=set(s['menu']['rows']):
            assert time.monotonic()<end,s['menu'];s=wait(mode='Model')
        assert fake('lists')==['models --standalone'],fake('lists')
        # Direct lists it too, through its OpenCode pipe.
        keys(opus.encode());wait(mode='Model',menu=dict(filter=opus,selected=opus,rows=[opus,'opencode/'+opus]))
        keys(b'\r');wait(route='opencode',model=opus,running_model=opus,mode='Insert',notice=f'Using OpenCode \u00b7 {opus} from the next turn')
        keys(b'next\r');wait(turns=5,last='completed')
        # Effort max: this model stops at high.
        assert fake('options')[1:]==[f'model={opus}','effort=high'],fake('options')
        answer=turns()[-1][1]
        assert answer.startswith(f'opencode \u00b7 {opus} \u00b7 manual \u00b7 max effort\n') and '(effort max not offered; using high)' in answer,answer
        keys(b'again\r');wait(turns=6,last='completed')
        assert fake('options')[3:]==['effort=high'],fake('options')
        print('PASS a model beyond the first 32 is listed and set; a resumed session keeps it')
        # A model OpenCode doesn't offer: the default runs, and the turn says which.
        keys(b'\x14');wait(effort=None)
        keys(b'/model\r');wait(mode='Model')
        keys(b'made/up-model');wait(mode='Model',menu=dict(filter='made/up-model',selected='Use made/up-model',rows=['Use made/up-model']))
        keys(b'\r');wait(model='made/up-model',mode='Insert')
        keys(b'what\r');wait(turns=7,last='completed')
        answer=turns()[-1][1];lines=answer.split('\n')
        assert lines[:2]==['opencode \u00b7 made/up-model \u00b7 manual',f'opencode \u00b7 {opus} \u00b7 manual'] and f'(model made/up-model not offered; using {opus})' in answer,answer
        print('PASS an unoffered model: a note and a route line name the model that ran')
        keys(b'/permissions\r');wait(mode='Confirm',ask='Skip');keys(b'y');wait(skip=True,mode='Insert')
        n=len(fake('content'))
        keys(b'edit\r');wait(turns=8,last='completed',approvals=0)
        assert fake('decisions')[-1]=='once',fake('decisions')
        assert 'Allowed once ask1 \u00b7 skipping prompts' in turns()[-1][1],turns()[-1][1]
        # Skipping prompts leaves OpenCode's own rules as they are.
        assert fake('content')[n:]==[own],fake('content')[n:]
        keys(b'\t');wait(lane='plan')
        keys(b'run\r');wait(turns=9,last='completed',approvals=0)
        assert fake('decisions')[-1]=='reject' and 'Declined in plan mode' in turns()[-1][1],(fake('decisions'),turns()[-1][1])
        # The Plan lane never skips: the ask rules are back.
        assert json.loads(fake('content')[-1])==dict(permissions=asks),fake('content')[-1]
        assert fake('calls')[-1]=='[koyori plan mode] Investigate as needed, then reply with a concise numbered plan. Do not edit files or run commands that change anything: such requests are declined automatically.',fake('calls')
        keys(b'\t\t');wait(lane='build')
        keys(b'/permissions\r');wait(skip=False)
        print('PASS skipping prompts: koyori allows once for OpenCode; the Plan lane declines and never skips')
        keys(b'autherr\r');wait(turns=10,last='failed',running=False)
        answer=turns()[-1][1];assert 'OpenCode: provider authentication required' in answer and 'opencode auth login' in answer,answer
        print('PASS an authentication error fails the turn with the login hint')
        keys(b'\x18q');assert proc.wait(3)==0
        drain();output.clear()
        proc=start(160);wait(b'OpenCode',route='opencode',model='made/up-model',trusted=True,turns=10,mode='Insert')
        keys(b'/model\r');wait(mode='Model')
        label='config \u00b7 default model'
        keys(label.encode());wait(mode='Model',menu=dict(filter=label,selected=label,rows=[label]))
        keys(b'\r');wait(model=None,running_model='default model',mode='Insert',notice='Using OpenCode \u00b7 default model from the next turn')
        # The session keeps the model it had: the footer says so.
        keys(b'back\r');wait(turns=11,last='completed',running_model=opus)
        assert fake('sessions')==['session/new']+['session/resume']*10,fake('sessions')
        assert turns()[-1][1].startswith(f'opencode \u00b7 default \u00b7 manual\nopencode \u00b7 {opus} \u00b7 manual\n'),turns()[-1][1]
        print('PASS reopened: the thread keeps its harness and model, resumes its session')
        keys(b'\x03\x03');assert proc.wait(3)==0
        assert not (home/'fake.log').exists(),fake('fake.log')
        assert fake('starts').count('acp')==11 and len(fake('closes'))==10,(fake('starts'),fake('closes'))
        print('PASS one process per prompt, Ctrl-C twice quits')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
