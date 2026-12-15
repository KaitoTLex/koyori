"""Offline Codex (codex app-server) adapter: a fake app-server in ~/.local/bin, driven through a PTY."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

# One process per prompt. Its stderr goes to /dev/null, so failures land in fake.log.
FAKE = r'''
import os,sys,json,time,traceback
from pathlib import Path
def log(name,text):
    with open(name,'a') as f:print(text,file=f)
def send(**d):print(json.dumps(d),flush=True)
def note(method,**p):send(method=method,params=dict(threadId='thr-1',**p))
def read(eof=False):
    line=sys.stdin.readline()
    if not line and eof:sys.exit(0)
    assert line,'EOF'
    v=json.loads(line);assert 'jsonrpc' not in v,v
    return v
def tokens(i,c,o,t):return dict(inputTokens=i,cachedInputTokens=c,cacheWriteInputTokens=0,outputTokens=o,reasoningOutputTokens=0,totalTokens=t)
def usage(turn,total,last,window):note('thread/tokenUsage/updated',turnId=turn,tokenUsage=dict(total=total,last=last,modelContextWindow=window))
def main():
    log('starts',' '.join(sys.argv[1:]))
    assert sys.argv[1:]==['app-server'],sys.argv
    home=os.environ['HOME'];cwd=os.getcwd()
    assert 'secret' not in os.environ and Path(home).resolve()==Path(cwd).resolve(),dict(os.environ)
    assert os.environ['CODEX_HOME']==home+'/codex-home',dict(os.environ)
    q=read();p=q['params']
    if 'optOutNotificationMethods' not in p['capabilities']:
        # koyori asking for the model list, paged; no thread or turn.
        send(id=0,result=dict(userAgent='codex_cli_rs/0.174.0'))
        assert read()=={'method':'initialized'}
        q=read();assert q=={'id':1,'method':'model/list','params':{'includeHidden':False}},q
        send(id=1,result=dict(data=[dict(id='a',model='gpt-x',displayName='GPT X')],nextCursor='c2'))
        q=read();assert q['params']['cursor']=='c2',q
        log('lists',cwd)
        send(id=2,result=dict(data=[dict(id='b',model='gpt-x-mini',displayName='Mini')],nextCursor=None));return
    assert q['id']==0 and q['method']=='initialize' and p['clientInfo']['name']=='koyori' and p['clientInfo']['version'],q
    assert p['capabilities']['experimentalApi'] is False and 'item/commandExecution/outputDelta' in p['capabilities']['optOutNotificationMethods'],p
    send(id=0,result=dict(userAgent='codex_cli_rs/0.174.0',codexHome=home+'/codex-home',platformFamily='unix',platformOs='linux'))
    q=read();assert q=={'method':'initialized'},q
    q=read();assert q=={'id':1,'method':'account/read','params':{'refreshToken':False}},q
    if Path('loggedout').exists():
        send(id=1,result=dict(account=None,userId=None,requiresOpenaiAuth=True))
        log('sessions','loggedout');read(eof=True);raise AssertionError('used while signed out')
    send(id=1,result=dict(account=dict(type='chatgpt',email='me@example.com',planType='plus',workspaceName=None),userId='u1',requiresOpenaiAuth=True))
    q=read();how=q['method']
    # koyori's own MCP server (the delegate tool) rides along in the thread config,
    # with the feature that lets Codex ask questions outside its Plan mode.
    config=q['params'].pop('config')
    assert config['features.default_mode_request_user_input'] is True,config
    k=config['mcp_servers']['koyori']
    assert k['args']==['mcp'] and sorted(k['env'])==['KOYORI_MCP_SOCKET','KOYORI_MCP_THREAD','KOYORI_MCP_TOKEN'] and k['default_tools_approval_mode']=='approve',k
    policy=dict(cwd=cwd,approvalPolicy='on-request',approvalsReviewer='user',sandbox='read-only')
    if how=='thread/start':assert q['id']==2 and q['params']==policy,q
    else:assert q['id']==2 and how=='thread/resume' and q['params']==dict(policy,threadId='thr-1',excludeTurns=True),q
    if Path('norollout').exists():
        send(id=2,error=dict(code=-32600,message='no rollout found for thread id thr-1'))
        log('sessions','norollout');read(eof=True);raise AssertionError('used without a rollout')
    unsafe=Path('unsafe').exists()
    thread=dict(id='thr-1',sessionId='thr-1',forkedFromId=None,parentThreadId=None,preview='',ephemeral=False,modelProvider='openai',model='gpt-fake',createdAt=1,updatedAt=1,status=dict(type='idle'),path=None,cwd=cwd,cliVersion='0.174.0',source='appServer',turns=[])
    send(id=2,result=dict(thread=thread,model='gpt-fake',modelProvider='openai',serviceTier=None,disabledPluginIds=[],cwd=cwd,instructionSources=[],
        approvalPolicy='never' if unsafe else 'on-request',approvalsReviewer='user',
        sandbox=dict(type='dangerFullAccess') if unsafe else dict(type='readOnly',networkAccess=False),reasoningEffort=None))
    # Resuming replays the restored usage of earlier turns.
    if how=='thread/resume':usage('turn-old',tokens(250,90,50,300),tokens(150,50,30,180),200000)
    if unsafe:log('sessions','unsafe');read(eof=True);raise AssertionError('used with an unsafe policy')
    q=read();n=3
    # With an effort set, koyori first reads which levels the thread's model offers.
    while q['method']=='model/list':
        assert q['id']==n and q['params']['includeHidden'] is True,q
        if 'cursor' not in q['params']:
            send(id=n,result=dict(data=[dict(id='o',model='other',displayName='Other',supportedReasoningEfforts=[])],nextCursor='p2'))
        else:
            assert q['params']['cursor']=='p2',q
            levels=[dict(reasoningEffort=e,description=e) for e in ('low','medium','high')]
            send(id=n,result=dict(data=[dict(id='f',model='gpt-fake',displayName='Fake',supportedReasoningEfforts=levels)],nextCursor=None))
        q=read();n+=1
    rid=q['id'];p=q['params']
    assert rid==n and q['method']=='turn/start' and set(p)<={'threadId','input','effort'} and p['threadId']=='thr-1',q
    assert ('effort' in p)==(n==5),q
    log('efforts',p.get('effort','-'))
    [block]=p['input'];text=block['text']
    assert block==dict(type='text',text=text,text_elements=[]),block
    log('calls',text);log('sessions',how)
    if text=='badturn':send(id=rid,error=dict(code=-32600,message='invalid request: model unavailable'));read(eof=True);return
    turn='turn-%d'%len(Path('calls').read_text().splitlines())
    started=dict(id=turn,items=[],status='inProgress',error=None)
    send(id=rid,result=dict(turn=started))
    note('turn/started',turn=started)
    if text=='crash':sys.exit(0)
    user=dict(type='userMessage',id='u-'+turn,clientId=None,content=[block])
    note('item/started',turnId=turn,startedAtMs=0,item=user)
    note('item/completed',turnId=turn,completedAtMs=0,item=user)
    def done(status='completed',error=None):note('turn/completed',turn=dict(started,status=status,error=error))
    if text=='hi':
        note('item/completed',turnId=turn,completedAtMs=0,item=dict(type='reasoning',id='r1',summary=['**Look around**\n\nList the files'],content=['raw']))
        note('item/agentMessage/delta',turnId=turn,itemId='m1',delta='Hello ')
        note('item/agentMessage/delta',turnId=turn,itemId='m1',delta='world')
        note('turn/plan/updated',turnId=turn,explanation=None,plan=[dict(step='Look',status='inProgress')])
        item=dict(type='commandExecution',id='c1',command='ls -la',cwd=cwd,processId=None,source='agent',status='inProgress',commandActions=[],aggregatedOutput=None,exitCode=None,durationMs=None)
        note('item/started',turnId=turn,startedAtMs=1,item=item)
        note('item/completed',turnId=turn,completedAtMs=2,item=dict(item,status='completed',exitCode=0,aggregatedOutput='total 0'))
        usage(turn,tokens(100,40,20,120),tokens(100,40,20,120),200000)
        usage(turn,tokens(250,90,50,300),tokens(150,50,30,180),200000)
        note('item/completed',turnId=turn,completedAtMs=3,item=dict(type='agentMessage',id='m1',text='Hello world',phase='final_answer'))
        done()
    elif text=='again':
        # Rate limits re-send the restored usage before the first sample lands.
        usage(turn,tokens(250,90,50,300),tokens(150,50,30,180),200000)
        usage(turn,tokens(330,110,65,395),tokens(80,20,15,95),272000)
        note('item/completed',turnId=turn,completedAtMs=1,item=dict(type='agentMessage',id='m2',text='Hello again',phase='final_answer'))
        done()
    elif text=='ask':
        change=dict(path=cwd+'/foo.rs',kind=dict(type='update',move_path=None),diff='Z'*1800+'TAILMARK')
        item=dict(type='fileChange',id='f1',changes=[change],status='inProgress')
        note('item/started',turnId=turn,startedAtMs=1,item=item)
        send(id=7,method='item/fileChange/requestApproval',params=dict(threadId='thr-1',turnId=turn,itemId='f1',startedAtMs=1,reason=None,grantRoot=None))
        r=read();assert set(r)=={'id','result'} and r['id']==7 and set(r['result'])=={'decision'},r
        decision=r['result']['decision'];log('decisions',decision)
        note('serverRequest/resolved',requestId=7)
        note('item/completed',turnId=turn,completedAtMs=2,item=dict(item,status='completed' if decision=='accept' else 'declined'))
        done()
    elif text=='run':
        send(id='req-9',method='item/commandExecution/requestApproval',params=dict(threadId='thr-1',turnId=turn,itemId='c2',startedAtMs=1,kind='command',environmentId=None,reason='needs write access',command='cargo test',cwd=cwd,commandActions=[]))
        r=read();assert r=={'id':'req-9','result':{'decision':'accept'}},r
        log('decisions','run '+r['result']['decision']);done()
    elif text=='stale':
        send(id=8,method='item/commandExecution/requestApproval',params=dict(threadId='thr-1',turnId=turn,itemId='c3',startedAtMs=1,kind='command',command='rm -rf build',cwd=cwd))
        while not Path('resolve').exists():time.sleep(.01)
        note('serverRequest/resolved',requestId=8);done()
    elif text=='unexpected':
        # Questions koyori can't show (none here) are refused; tests/questions.py answers real ones.
        send(id=99,method='item/tool/requestUserInput',params=dict(threadId='thr-1',turnId=turn,itemId='u1',questions=[],isBlocking=True,autoResolutionMs=None))
        r=read();assert r['id']==99 and 'result' not in r and r['error']['code']==-32602,r
        log('rejected',r['error']['code'])
        send(id=100,method='mcpServer/elicitation/request',params=dict(threadId='thr-1',turnId=turn,serverName='x',environmentId=None,mode='url',_meta=None,message='m',url='https://example.com',elicitationId='e'))
        r=read();assert r['id']==100 and 'result' not in r and r['error']['code']==-32601,r
        log('rejected',r['error']['code'])
        send(method='warning',params=dict(threadId=None,message='careful'))
        send(method='item/agentMessage/delta',params=dict(threadId='thr-sub',turnId='t-sub',itemId='mx',delta='SUBAGENT'))
        send(method='brand/new',params=dict(threadId='thr-1'))
        note('item/agentMessage/delta',turnId=turn,itemId='m3',delta='still here')
        done()
    elif text=='hang':
        kid=os.fork()
        if not kid:time.sleep(30);os._exit(0)
        Path('pid.tmp').write_text(f'{os.getpid()} {kid}');os.rename('pid.tmp','pid')
        time.sleep(30)
    elif text=='expired':
        error=dict(message='Your access token could not be refreshed. Please log out and sign in again.',codexErrorInfo='unauthorized',additionalDetails=None)
        note('error',error=error,willRetry=False,turnId=turn)
        done('failed',error)
    else:
        note('item/agentMessage/delta',turnId=turn,itemId='m9',delta='ok')
        done()
try:main()
except SystemExit:raise
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='codex', KOYORI_HARNESS='codex', CODEX_HOME=tmp+'/codex-home', secret='canary')
    cli = home/'.local/bin/codex'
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
    def review():  # page through the whole request
        s=wait(mode='Review')
        while not s['reviewed']:
            keys(b'j');s=wait(mode='Review',page=s['page']+1)
        return s
    def call(*args):
        return subprocess.run([binary,*args],cwd=tmp,env=env,capture_output=True,text=True,timeout=3)
    def gone(pid):
        end=time.monotonic()+3
        while Path('/proc',pid).exists() and time.monotonic()<end: time.sleep(.01)
        return not Path('/proc',pid).exists()
    listing=call('harness')
    rows={l.split()[0]:l for l in listing.stdout.splitlines() if l.strip()}
    assert listing.returncode==0 and str(cli) in rows['codex'] and rows['codex'].endswith('ready'),listing
    assert 'not installed' in rows['claude'] and 'not installed' in rows['agy'],listing
    assert not (home/'starts').exists()
    print('PASS passive codex discovery in ~/.local/bin')
    proc=start(45)
    try:
        wait(b'Codex',route='codex',trusted=False,mode='Insert',turns=0)
        keys(b'hi\r');wait(mode='Confirm',ask='Trust',turns=0);assert not (home/'starts').exists()
        keys(b'y');wait(trusted=True,turns=1,last='completed',plan=1,mode='Insert')
        db=sqlite3.connect(home/'.local/state/koyori/state.db')
        def turns(): return db.execute('select prompt,answer,state from turns order by ordinal').fetchall()
        def stats(): return [json.loads(b) for (b,) in db.execute("select body from events where kind='stats' order by seq")]
        def picked(s,*k): return {x:s[x] for x in k}
        [(prompt,answer,state)]=turns()
        assert answer.startswith('codex · default · manual\n') and answer.count('Hello world')==1,answer
        assert '\u2234 Look around\n\u2234 List the files\nHello world' in answer and 'raw' not in answer,answer
        assert 'Tool Run ls -la' in answer and 'c1 done' in answer and '160 in / 50 out' in answer,answer
        assert db.execute("select title,state from cards where kind='Plan'").fetchall()==[('Look','in_progress')]
        [s]=stats()
        assert picked(s,'model','input','output','cache','cost','context','window')==dict(model='gpt-fake',input=160,output=50,cache=90,cost=None,context=180,window=200000),s
        assert fake('calls')==['hi'] and fake('sessions')==['thread/start'],(fake('calls'),fake('sessions'))
        print('PASS trust asked once, new thread, streamed text, tool, plan, usage line and stats event')
        keys(b'again\r');wait(turns=2,last='completed')
        prompt,answer,state=turns()[-1]
        assert answer.count('Hello again')==1 and '60 in / 15 out' in answer,answer
        assert picked(stats()[-1],'model','input','output','cache','context','window')==dict(model='gpt-fake',input=60,output=15,cache=20,context=95,window=272000),stats()
        assert fake('sessions')==['thread/start','thread/resume'],fake('sessions')
        print('PASS second prompt resumes thr-1; usage counts this turn only, final text without deltas')
        keys(b'ask\r');wait(b'Approval needed',approvals=1,running=True)
        keys(b'\x18r');wait(mode='Review',approvals=1,page=1,reviewed=False)
        keys(b'Ay')  # ignored until the whole request was shown
        for i in range(2,10):
            keys(b'j');s=wait(mode='Review',approvals=1,page=i)
            if s['reviewed']:break
        wait(shown(b'TAILMARK'),mode='Review',approvals=1,reviewed=True);assert fake('decisions')==[]
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=3,last='completed',approvals=0,mode='Insert')
        assert fake('decisions')==['accept'],fake('decisions')
        keys(b'ask\r');wait(approvals=1,running=True);keys(b'\x18r');wait(mode='Review')
        keys(b'X');wait(mode='Decision');keys(b'y');wait(turns=4,last='completed',approvals=0,mode='Insert')
        assert fake('decisions')==['accept','decline'],fake('decisions')
        allowed,declined=[a for p,a,s in turns() if p=='ask']
        assert 'Approval ask1 · Edit foo.rs' in allowed and 'Allowed once ask1' in allowed and 'f1 done' in allowed,allowed
        assert 'Declined ask1' in declined and 'f1 declined' in declined,declined
        keys(b'run\r');wait(approvals=1,running=True);keys(b'\x18r');review()
        keys(b'A');wait(mode='Decision');keys(b'y');wait(turns=5,last='completed',approvals=0,mode='Insert')
        assert fake('decisions')==['accept','decline','run accept'],fake('decisions')
        assert 'Approval ask1 · Run cargo test' in turns()[-1][1],turns()[-1][1]
        print('PASS file change accept and decline, command accept, never accept-for-session')
        keys(b'stale\r');wait(approvals=1,running=True)
        (home/'resolve').touch();wait(turns=6,last='completed',approvals=0,running=False)
        keys(b'unexpected\r');wait(turns=7,last='completed');assert fake('rejected')==['-32602','-32601'],fake('rejected')
        answer=turns()[-1][1];assert 'still here' in answer and 'SUBAGENT' not in answer,answer
        print('PASS request resolved by Codex leaves the queue; unoffered requests get -32601, unshowable questions -32602, other threads ignored')
        keys(b'hang\r');wait(turns=8,running=True)
        end=time.monotonic()+5
        while not (home/'pid').exists() and time.monotonic()<end: time.sleep(.01)
        assert (home/'pid').exists(),fake('fake.log')
        pids=(home/'pid').read_text().split();assert len(pids)==2 and all(Path('/proc',p).exists() for p in pids),pids
        keys(b'\x03');wait(turns=8,last='interrupted',running=False)
        assert all(gone(p) for p in pids),pids
        keys(b'expired\r');wait(turns=9,last='failed',running=False)
        answer=turns()[-1][1];assert 'access token could not be refreshed' in answer and 'codex login' in answer,answer
        (home/'loggedout').touch();keys(b'nologin\r');wait(turns=10,last='failed',running=False);(home/'loggedout').unlink()
        answer=turns()[-1][1];assert 'not signed in' in answer and 'codex login' in answer,answer
        print('PASS Ctrl-C kills the process group; expired and missing login fail the turn with a codex login hint')
        keys(b'crash\r');wait(turns=11,last='failed',running=False)
        assert 'Codex exited before the turn finished' in turns()[-1][1],turns()[-1][1]
        keys(b'badturn\r');wait(turns=12,last='failed',running=False)
        answer=turns()[-1][1];assert 'model unavailable' in answer and 'codex login' not in answer,answer
        (home/'unsafe').touch();keys(b'loose\r');wait(turns=13,last='failed',running=False);(home/'unsafe').unlink()
        assert 'unsafe Codex approval or sandbox policy' in turns()[-1][1],turns()[-1][1]
        (home/'norollout').touch();keys(b'gone\r');wait(turns=14,last='failed',running=False);(home/'norollout').unlink()
        answer=turns()[-1][1];assert 'no rollout found for thread id thr-1' in answer and 'open a new thread' in answer,answer
        print('PASS early exit, JSON-RPC errors and a looser policy than requested fail the turn; a failed resume suggests a new thread')
        keys(b'\x18q');assert proc.wait(2)==0
        drain();output.clear()
        proc=start(160);wait(b'Codex',route='codex',trusted=True,turns=14,running=False,mode='Insert')
        keys(b'final\r');wait(turns=15,last='completed')
        assert 'ok' in turns()[-1][1] and len(stats())==8,(turns()[-1],stats())
        assert fake('sessions')==['thread/start']+['thread/resume']*8+['loggedout']+['thread/resume']*2+['unsafe','norollout','thread/resume'],fake('sessions')
        keys(b'\x03\x03');assert proc.wait(2)==0
        print('PASS reopen remembers trust and resumes the Codex thread, Ctrl-C twice quits')
        env['KOYORI_SESSION']='fresh';drain();output.clear()
        proc=start(45);wait(b'Codex',route='codex',trusted=True,turns=0,mode='Insert')
        keys(b'badturn\r');wait(turns=1,last='failed',running=False)
        keys(b'first\r');wait(turns=2,last='completed')
        keys(b'next\r');wait(turns=3,last='completed')
        assert fake('sessions')[-3:]==['thread/start','thread/start','thread/resume'],fake('sessions')
        keys(b'\x14'*5);wait(effort='max')
        keys(b'deep\r');wait(turns=4,last='completed')
        assert fake('efforts')[-1]=='high',fake('efforts')
        answer=db.execute("select answer from turns where prompt='deep'").fetchone()[0]
        assert answer.startswith('codex \u00b7 default \u00b7 manual \u00b7 max effort\n') and '(effort max not offered; using high)' in answer,answer
        keys(b'\x14');wait(effort=None)
        print('PASS effort: model/list paged for the model\'s levels, the nearest sent with turn/start')
        keys(b'/model\r');s=wait(b'gpt-x-mini',mode='Model')
        assert {'gpt-x','gpt-x-mini'}<=set(s['menu']['rows']),s['menu']
        keys(b'\x1b');wait(mode='Insert')
        keys(b'\x03\x03');assert proc.wait(2)==0
        assert fake('calls')==['hi','again','ask','ask','run','stale','unexpected','hang','expired','crash','badturn','final','badturn','first','next','deep'],fake('calls')
        assert fake('starts')==['app-server']*20 and len(fake('lists'))==1 and not (home/'fake.log').exists(),(fake('starts'),fake('fake.log'))
        print('PASS a new thread is pinned only after a turn stored its input: a failed turn/start leaves it unpinned')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
