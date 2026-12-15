"""Offline Antigravity (agy acp) adapter: a fake ACP agent in ~/.local/bin, driven through a PTY."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

# One process per prompt. Its stderr goes to /dev/null, so failures land in fake.log.
FAKE = r'''
import os,sys,json,time,traceback
from pathlib import Path
def log(name,text):
    with open(name,'a') as f:print(text,file=f)
def send(**d):print(json.dumps(dict(jsonrpc='2.0',**d)),flush=True)
def read():
    line=sys.stdin.readline();assert line,'EOF'
    v=json.loads(line);assert v.pop('jsonrpc')=='2.0',v
    return v
def update(**u):send(method='session/update',params=dict(sessionId='s1',update=u))
# A thinking level koyori maps its effort onto: only low and high.
OPTIONS=[dict(id='mode',name='Mode',category='mode',type='select',currentValue='ask',options=[dict(value='ask',name='Ask')]),
    dict(id='think',name='Thinking',category='thought_level',type='select',currentValue='low',options=[dict(value='low',name='Low'),dict(value='high',name='High')])]
# koyori offers its own MCP server (the delegate tool) and nothing else.
def servers(s):
    (k,)=s
    return k['name']=='koyori' and k['args']==['mcp'] and sorted(e['name'] for e in k['env'])==['KOYORI_MCP_SOCKET','KOYORI_MCP_THREAD','KOYORI_MCP_TOKEN']
def main():
    log('starts',' '.join(sys.argv[1:]))
    assert sys.argv[1:]==['acp','--disable-telemetry'],sys.argv
    assert 'secret' not in os.environ and Path(os.environ['HOME']).resolve()==Path.cwd().resolve()
    q=read();p=q['params']
    assert q['id']==0 and q['method']=='initialize' and p['protocolVersion']==1,q
    assert p['clientCapabilities']==dict(fs=dict(readTextFile=False,writeTextFile=False),terminal=False) and p['clientInfo']['name']=='koyori',p
    send(id=0,result=dict(protocolVersion=1,agentCapabilities=dict(loadSession=True)))
    q=read();how=q['method'];cwd=os.getcwd()
    if how=='session/new' and q['params']['mcpServers']==[]:
        # koyori asking for the model list: a bare session, no prompt.
        log('lists',cwd)
        send(id=q['id'],result=dict(sessionId='s9',models=dict(currentModelId='gem-pro',availableModels=[dict(modelId='gem-pro',name='Pro'),dict(modelId='gem-flash',name='Flash')])))
        return
    if how=='session/new':
        assert servers(q['params'].pop('mcpServers')) and q['params']==dict(cwd=cwd),q
        send(id=q['id'],result=dict(sessionId='s1',configOptions=OPTIONS))
    else:
        assert how=='session/load' and servers(q['params'].pop('mcpServers')) and q['params']==dict(sessionId='s1',cwd=cwd),q
        update(sessionUpdate='agent_message_chunk',content=dict(type='text',text='REPLAYED'))
        send(id=q['id'],result=dict(configOptions=OPTIONS))
    q=read();rid=q['id']
    if q['method']=='session/set_config_option':
        assert q['params']==dict(sessionId='s1',configId='think',value=q['params']['value']),q
        log('efforts',q['params']['value'])
        send(id=rid,result=dict(configOptions=OPTIONS))
        q=read();rid=q['id']
    assert q['method']=='session/prompt' and q['params']['sessionId']=='s1' and len(q['params']['prompt'])==1,q
    block=q['params']['prompt'][0];text=block['text'];assert block['type']=='text',block
    log('calls',text);log('sessions',how)
    def done():send(id=rid,result=dict(stopReason='end_turn'))
    if text=='ask':
        send(id='perm-1',method='session/request_permission',params=dict(sessionId='s1',
            toolCall=dict(toolCallId='t2',title='Edit foo.rs',kind='edit',locations=[dict(path='foo.rs')],rawInput=dict(path='foo.rs',new_string='Z'*1800+'TAILMARK')),
            options=[dict(optionId='yes',name='Allow',kind='allow_once'),dict(optionId='always',name='Always',kind='allow_always'),dict(optionId='no',name='Reject',kind='reject_once')]))
        r=read()
        assert set(r)=={'id','result'} and r['id']=='perm-1' and r['result']['outcome']['outcome']=='selected',r
        log('options',r['result']['outcome']['optionId']);done()
    elif text=='fs':
        send(id=99,method='fs/read_text_file',params=dict(sessionId='s1',path='/etc/hostname'))
        r=read()
        assert r['id']==99 and 'result' not in r and r['error']['code']==-32601,r
        log('fs',r['error']['code']);done()
    elif text=='hang':
        kid=os.fork()
        if not kid:time.sleep(30);os._exit(0)
        Path('pid.tmp').write_text(f'{os.getpid()} {kid}');os.rename('pid.tmp','pid')
        time.sleep(30)
    elif text=='autherr':send(id=rid,error=dict(code=-32000,message='Authentication required'))
    else:
        update(sessionUpdate='agent_thought_chunk',content=dict(type='text',text='Read foo first'))
        update(sessionUpdate='agent_message_chunk',content=dict(type='text',text='Hello '))
        update(sessionUpdate='agent_message_chunk',content=dict(type='text',text='world'))
        update(sessionUpdate='plan',entries=[dict(content='Look',priority='high',status='in_progress')])
        update(sessionUpdate='tool_call',toolCallId='t1',title='Read foo.rs',kind='read',status='pending',locations=[dict(path='foo.rs')])
        update(sessionUpdate='tool_call_update',toolCallId='t1',status='completed')
        done()
try:main()
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='acp', secret='canary')
    cli = home/'.local/bin/agy'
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
        end=time.monotonic()+5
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
    def shown(word):  # a card row may end inside the word: allow cursor moves and colors
        return lambda out: re.search(rb'(?:\x1b\[[0-9;?]*[A-Za-z])*'.join(re.escape(bytes([c])) for c in word),out)
    def call(*args):
        return subprocess.run([binary,*args],cwd=tmp,env=env,capture_output=True,text=True,timeout=3)
    def gone(pid):
        end=time.monotonic()+3
        while Path('/proc',pid).exists() and time.monotonic()<end: time.sleep(.01)
        return not Path('/proc',pid).exists()
    listing=call('harness')
    rows={l.split()[0]:l for l in listing.stdout.splitlines() if l.strip()}
    assert listing.returncode==0 and str(cli) in rows['agy'] and rows['agy'].endswith('ready') and 'not installed' in rows['claude'],listing
    assert not (home/'starts').exists()
    print('PASS passive agy discovery in ~/.local/bin, claude not installed')
    proc=start(45)
    try:
        wait(b'Antigravity',route='agy',trusted=False,mode='Insert',turns=0)
        keys(b'hi\r');wait(mode='Confirm',ask='Trust',turns=0);assert not (home/'starts').exists()
        keys(b'y');wait(trusted=True,turns=1,last='completed',plan=1,mode='Insert')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        def turns(): return db.execute('select prompt,answer,state from turns order by ordinal').fetchall()
        [(prompt,answer,state)]=turns()
        assert answer.startswith('agy · ') and 'Hello world' in answer and 'Read foo.rs' in answer and 't1 done' in answer,answer
        assert '\n\u2234 Read foo first\nHello world' in answer,answer
        assert db.execute("select title,state from cards where kind='Plan'").fetchall()==[('Look','in_progress')]
        assert fake('calls')==['hi'] and fake('sessions')==['session/new'],fake('calls')
        print('PASS auto-detected agy, trust asked once, new session, streamed text, tool and plan mirrored')
        keys(b'ask\r');wait(b'Approval needed',approvals=1,running=True)
        keys(b'\x18r');wait(mode='Review',approvals=1,page=1,reviewed=False)
        keys(b'Ay')  # ignored until the whole request was shown
        for i in range(2,10):
            keys(b'j');s=wait(mode='Review',approvals=1,page=i)
            if s['reviewed']:break
        wait(shown(b'TAILMARK'),mode='Review',approvals=1,reviewed=True);assert fake('options')==[]
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=2,last='completed',approvals=0,mode='Insert')
        assert fake('options')==['yes'],fake('options')
        keys(b'ask\r');wait(approvals=1,running=True);keys(b'\x18r');wait(mode='Review')
        keys(b'X');wait(mode='Decision');keys(b'y');wait(turns=3,last='completed',approvals=0,mode='Insert')
        assert fake('options')==['yes','no'],fake('options')
        allowed,declined=[a for p,a,s in turns() if p=='ask']
        assert 'Edit foo.rs' in allowed and 'Allowed once ask1' in allowed and 'Declined ask1' in declined,(allowed,declined)
        assert fake('sessions')==['session/new']+['session/load']*2 and not any('REPLAYED' in a for p,a,s in turns())
        print('PASS loaded session without replay, approval card allow once and reject once (never always)')
        keys(b'fs\r');wait(turns=4,last='completed');assert fake('fs')==['-32601']
        print('PASS unoffered client method answered -32601')
        keys(b'hang\r');wait(turns=5,running=True)
        end=time.monotonic()+5
        while not (home/'pid').exists() and time.monotonic()<end: time.sleep(.01)
        assert (home/'pid').exists(),fake('fake.log')
        pids=(home/'pid').read_text().split();assert len(pids)==2 and all(Path('/proc',p).exists() for p in pids),pids
        keys(b'\x03');wait(turns=5,last='interrupted',running=False)
        assert all(gone(p) for p in pids),pids
        keys(b'autherr\r');wait(turns=6,last='failed',running=False)
        prompt,answer,state=turns()[-1]
        assert prompt=='autherr' and 'Authentication required' in answer and 'agy login' in answer,answer
        print('PASS Ctrl-C kills the agent process group, auth error fails the turn with a login hint')
        keys(b'\x18q');assert proc.wait(2)==0
        drain();output.clear()
        proc=start(160);wait(b'Antigravity',route='agy',trusted=True,turns=6,running=False,mode='Insert')
        keys(b'again\r');wait(turns=7,last='completed')
        prompt,answer,state=turns()[-1]
        assert prompt=='again' and 'Hello world' in answer and not any('REPLAYED' in a for p,a,s in turns()),answer
        assert fake('calls')==['hi','ask','ask','fs','hang','autherr','again'],fake('calls')
        assert fake('sessions')==['session/new']+['session/load']*6,fake('sessions')
        print('PASS reopen remembers trust and turns, resumes with session/load')
        keys(b'\x14'*5);wait(effort='max')
        keys(b'deep\r');wait(turns=8,last='completed')
        assert fake('efforts')==['high'],fake('efforts')
        prompt,answer,state=turns()[-1]
        assert answer.startswith('agy \u00b7 default \u00b7 manual \u00b7 max effort\n') and '(effort max not offered; using high)' in answer and 'Hello world' in answer,answer
        keys(b'\x14');wait(effort=None)
        print('PASS effort: the nearest thinking level is set before the prompt, and noted')
        keys(b'/model\r');s=wait(b'Google login',mode='Model')
        s=wait(b'gem-flash',mode='Model')
        assert {'gem-pro','gem-flash'}<=set(s['menu']['rows']),s['menu']
        assert 'Google login \u00b7 default model' in s['menu']['rows'] and 'Fake' in s['menu']['rows'],s['menu']
        assert s['menu']['selected']=='Google login \u00b7 default model',s['menu']
        keys(b'fake');wait(mode='Model',menu=dict(filter='fake',selected='Fake',rows=['Fake']))
        keys(b'\r');wait(route='fake',mode='Insert')
        keys(b'\x03\x03');assert proc.wait(2)==0
        assert fake('starts')==['acp --disable-telemetry']*(8+len(fake('lists'))) and len(fake('lists'))==1 and not (home/'fake.log').exists(),(fake('starts'),fake('fake.log'))
        print('PASS model menu lists Antigravity, switch to Fake, Ctrl-C twice quits')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
