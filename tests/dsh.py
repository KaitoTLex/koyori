"""Offline DeepSeek Harness (dsh --profile acp) adapter: a fake ACP server in ~/.local/bin, driven through a PTY.
With no Claude Code, Codex or Antigravity installed, dsh is the harness koyori starts on."""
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
def update(**u):send(method='session/update',params=dict(sessionId='d1',update=u))
# Models and reasoning effort are config options, as in the official dsh-acp server.
MODELS=[dict(group='deepseek-official',name='DeepSeek',options=[dict(value='deepseek-official/deepseek-v4-pro',name='V4 Pro'),dict(value='deepseek-official/deepseek-v4-flash',name='V4 Flash')])]
def options(model='deepseek-official/deepseek-v4-pro',effort='high'):
    return [dict(id='model',name='Model',category='model',type='select',currentValue=model,options=MODELS),
        dict(id='reasoning_effort',name='Reasoning',type='select',currentValue=effort,options=[dict(value=v,name=v.title()) for v in ('off','high','max')])]
def main():
    log('starts',' '.join(sys.argv[1:]))
    assert sys.argv[1:]==['--profile','acp'],sys.argv
    assert 'secret' not in os.environ and os.environ.get('DEEPSEEK_API_KEY')=='sk-test-deepseek',dict(os.environ)
    q=read();p=q['params']
    assert q['id']==0 and q['method']=='initialize' and p['protocolVersion']==1 and p['clientInfo']['name']=='koyori',q
    send(id=0,result=dict(protocolVersion=1,agentCapabilities=dict(loadSession=False,sessionCapabilities=dict(list={},resume={},close={}))))
    q=read();how=q['method'];cwd=os.getcwd()
    (k,)=q['params'].pop('mcpServers')
    assert k['name']=='koyori' and k['args']==['mcp'],k
    if how=='session/new':
        assert q['params']==dict(cwd=cwd),q
        send(id=q['id'],result=dict(sessionId='d1',configOptions=options()))
    else:
        # Resumed without replaying history; no session/load.
        assert how=='session/resume' and q['params']==dict(sessionId='d1',cwd=cwd),q
        send(id=q['id'],result=dict(configOptions=options()))
    log('sessions',how)
    q=read()
    while q['method']=='session/set_config_option':
        p=q['params'];assert p['sessionId']=='d1' and p['configId'] in ('model','reasoning_effort'),q
        log('options',p['configId']+'='+p['value'])
        send(id=q['id'],result=dict(configOptions=options()))
        q=read()
    rid=q['id']
    assert q['method']=='session/prompt' and q['params']['sessionId']=='d1',q
    text=q['params']['prompt'][0]['text'];log('calls',text)
    def done():send(id=rid,result=dict(stopReason='end_turn'))
    if text=='nokey':
        send(id=rid,error=dict(code=-32000,message='No API key configured for provider deepseek-official'))
        return
    if text=='edit':
        send(id='perm-1',method='session/request_permission',params=dict(sessionId='d1',
            toolCall=dict(toolCallId='w1',title='Write notes.md',kind='edit',locations=[dict(path=cwd+'/notes.md')]),
            options=[dict(optionId='once',name='Allow once',kind='allow_once'),dict(optionId='no',name='Reject',kind='reject_once')]))
        r=read();assert r['id']=='perm-1' and r['result']['outcome']['outcome']=='selected',r
        log('decisions',r['result']['outcome']['optionId'])
        update(sessionUpdate='tool_call',toolCallId='w1',title='Write notes.md',kind='edit',status='pending',locations=[dict(path='notes.md')])
        update(sessionUpdate='tool_call_update',toolCallId='w1',status='completed')
    update(sessionUpdate='agent_thought_chunk',content=dict(type='text',text='thinking'))
    update(sessionUpdate='agent_message_chunk',content=dict(type='text',text='DeepSeek '))
    update(sessionUpdate='agent_message_chunk',content=dict(type='text',text='says hi'))
    done()
    # The turn ends by closing the session, so dsh saves it.
    q=read();assert q['method']=='session/close' and q['params']==dict(sessionId='d1'),q
    log('closes','d1');send(id=q['id'],result={})
try:main()
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='dsh', DEEPSEEK_API_KEY='sk-test-deepseek', secret='canary')
    cli = home/'.local/bin/dsh'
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
    def call(*args):
        return subprocess.run([binary,*args],cwd=tmp,env=env,capture_output=True,text=True,timeout=3)
    listing=call('harness')
    rows={l.split()[0]:l for l in listing.stdout.splitlines() if l.strip()}
    assert listing.returncode==0 and str(cli) in rows['dsh'] and rows['dsh'].endswith('ready'),listing
    assert all('not installed' in rows[h] for h in ('claude','codex','agy')),listing
    assert not (home/'starts').exists()
    print('PASS passive dsh discovery in ~/.local/bin')
    proc=start(45)
    try:
        # Nothing else installed: DeepSeek Harness, not the offline Fake.
        wait(b'DeepSeek',route='dsh',agent='dsh',trusted=False,mode='Insert',turns=0)
        keys(b'hi\r');wait(mode='Confirm',ask='Trust',turns=0);assert not (home/'starts').exists()
        keys(b'y');wait(trusted=True,turns=1,last='completed',mode='Insert')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        def turns(): return db.execute('select prompt,answer,state from turns order by ordinal').fetchall()
        [(prompt,answer,state)]=turns()
        assert answer.startswith('dsh \u00b7 default \u00b7 manual\n') and answer.count('DeepSeek says hi')==1,answer
        assert '\n\u2234 thinking\nDeepSeek says hi' in answer,answer
        assert fake('sessions')==['session/new'] and fake('closes')==['d1'] and fake('options')==[],(fake('sessions'),fake('options'))
        print('PASS the fallback harness: trust asked once, new session, streamed text, closed after the turn')
        keys(b'edit\r');wait(b'Approval needed',approvals=1,running=True)
        keys(b'\x18r');wait(mode='Review',approvals=1)
        s=wait(mode='Review')
        while not s['reviewed']:
            keys(b'j');s=wait(mode='Review',page=s['page']+1)
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=2,last='completed',approvals=0,mode='Insert')
        assert fake('decisions')==['once'] and fake('sessions')==['session/new','session/resume'],(fake('decisions'),fake('sessions'))
        answer=turns()[-1][1];assert 'Write notes.md' in answer and 'Allowed once ask1' in answer and 'REPLAY' not in answer,answer
        print('PASS session/resume on later turns, approval card allow once')
        keys(b'\x14'*5);wait(effort='max')
        keys(b'think\r');wait(turns=3,last='completed')
        assert fake('options')==['reasoning_effort=max'],fake('options')
        answer=turns()[-1][1];assert answer.startswith('dsh \u00b7 default \u00b7 manual \u00b7 max effort\n') and 'not offered' not in answer,answer
        keys(b'\x14\x14');wait(effort='low')
        keys(b'quick\r');wait(turns=4,last='completed')
        answer=turns()[-1][1];assert fake('options')[-1]=='reasoning_effort=off' and '(effort low not offered; using off)' in answer,(fake('options'),answer)
        keys(b'\x14'*5);wait(effort=None)
        print('PASS effort through the reasoning_effort option, nearest level noted')
        # Models the agent offered on earlier turns are in the model menu.
        keys(b'/model\r');s=wait(b'DeepSeek',mode='Model')
        assert {'deepseek-official/deepseek-v4-pro','deepseek-official/deepseek-v4-flash'}<=set(s['menu']['rows']),s['menu']
        flash='deepseek-official/deepseek-v4-flash'
        keys(flash.encode());wait(mode='Model',menu=dict(filter=flash,selected=flash,rows=[flash]))
        keys(b'\r');wait(route='dsh',model='deepseek-official/deepseek-v4-flash',mode='Insert')
        keys(b'flash\r');wait(turns=5,last='completed')
        assert fake('options')[-1]=='model=deepseek-official/deepseek-v4-flash',fake('options')
        answer=turns()[-1][1];assert answer.startswith('dsh \u00b7 deepseek-official/deepseek-v4-flash \u00b7 manual\n'),answer
        print('PASS models offered as a config option: listed in /model, selected with set_config_option')
        keys(b'/permissions\r');wait(mode='Confirm',ask='Skip');keys(b'y');wait(skip=True,mode='Insert')
        keys(b'edit\r');wait(turns=6,last='completed',approvals=0)
        assert fake('decisions')==['once','once'],fake('decisions')
        answer=turns()[-1][1];assert 'Allowed once ask1 \u00b7 skipping prompts' in answer,answer
        keys(b'/permissions\r');wait(skip=False)
        print('PASS skipping prompts: koyori allows for dsh, which has no bypass mode')
        keys(b'nokey\r');wait(turns=7,last='failed',running=False)
        answer=turns()[-1][1];assert 'No API key configured' in answer and 'DEEPSEEK_API_KEY' in answer,answer
        print('PASS a missing key fails the turn with a hint')
        keys(b'\x03\x03');assert proc.wait(2)==0
        assert fake('calls')==['hi','edit','think','quick','flash','edit','nokey'],fake('calls')
        assert fake('starts')==['--profile acp']*7 and not (home/'fake.log').exists(),(fake('starts'),fake('fake.log'))
        assert fake('closes')==['d1']*6,fake('closes')
        print('PASS one process per prompt, Ctrl-C twice quits')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
