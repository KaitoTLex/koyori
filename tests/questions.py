"""Offline: an agent's questions on the question card. Claude Code's
AskUserQuestion and Codex's request_user_input, from fakes in ~/.local/bin,
driven through a PTY."""
import os, re, sys, subprocess, tempfile, json, socket, select, time, sqlite3, termios, fcntl, struct
from pathlib import Path

COMMON = r'''
import os,sys,json,time,traceback
from pathlib import Path
def send(**d):print(json.dumps(d),flush=True)
def log(name,text):
    with open(name,'a') as f:print(text,file=f)
'''
CLAUDE = COMMON + r'''
def main():
    a=sys.argv
    mode=a[a.index('--permission-mode')+1]
    q=json.loads(input());word=q['message']['content'].split()[-1]
    log('calls',f'{word} {mode}')
    send(type='system',subtype='init',session_id='sid',permissionMode='default' if mode=='manual' else mode)
    asked=[dict(question='Which color?',header='Color',multiSelect=False,
                options=[dict(label='Pink',description='warm'),dict(label='Purple',description='cool')]),
           dict(question='Which parts?',header='Parts',multiSelect=True,
                options=[dict(label='Intro',description='first'),dict(label='Outro',description='last')])]
    data=dict(questions=asked) if word!='malformed' else dict(questions='none')
    send(type='assistant',message=dict(content=[dict(type='tool_use',name='AskUserQuestion',id='t1',input=data)]))
    send(type='control_request',request_id='q1',request=dict(subtype='can_use_tool',tool_name='AskUserQuestion',
         display_name='AskUserQuestion',input=data,tool_use_id='t1',requires_user_interaction=True))
    if word=='cancel':
        while not Path('cancel').exists():time.sleep(.01)
        send(type='control_cancel_request',request_id='q1')
        time.sleep(.2)
    else:
        r=json.loads(input())
        assert r['type']=='control_response' and r['response']['request_id']=='q1',r
        log('replies',json.dumps(r['response']['response'],sort_keys=True))
    send(type='user',message=dict(content=[dict(type='tool_result',tool_use_id='t1',content='ok')]))
    send(type='assistant',message=dict(content=[dict(type='text',text='thanks')]))
    send(type='result',session_id='sid',subtype='success',result='thanks',usage=dict(input_tokens=1,output_tokens=1))
try:main()
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
CODEX = COMMON + r'''
def read():
    line=sys.stdin.readline();assert line,'EOF'
    return json.loads(line)
def note(method,**p):send(method=method,params=dict(threadId='thr-1',**p))
def main():
    cwd=os.getcwd()
    q=read();assert q['method']=='initialize',q
    send(id=0,result=dict(userAgent='codex_cli_rs/0.174.0'))
    assert read()=={'method':'initialized'}
    q=read();assert q['method']=='account/read',q
    send(id=1,result=dict(account=dict(type='chatgpt',email='me@example.com',planType='plus'),userId='u1',requiresOpenaiAuth=True))
    q=read();p=q['params']
    log('features',json.dumps(p['config']['features.default_mode_request_user_input']))
    thread=dict(id='thr-1',sessionId='thr-1',preview='',ephemeral=False,modelProvider='openai',model='gpt-fake',
                createdAt=1,updatedAt=1,status=dict(type='idle'),path=None,cwd=cwd,cliVersion='0.174.0',source='appServer',turns=[])
    send(id=2,result=dict(thread=thread,model='gpt-fake',modelProvider='openai',cwd=cwd,approvalPolicy='on-request',
                          approvalsReviewer='user',sandbox=dict(type='readOnly',networkAccess=False),reasoningEffort=None))
    q=read();assert q['method']=='turn/start',q
    word=q['params']['input'][0]['text'].split()[-1];log('calls',word)
    turn='turn-'+word;started=dict(id=turn,items=[],status='inProgress',error=None)
    send(id=q['id'],result=dict(turn=started))
    note('turn/started',turn=started)
    asked=[dict(id='db',header='Database',question='Which one?',isOther=True,isSecret=False,
                options=[dict(label='Postgres (Recommended)',description='robust'),dict(label='SQLite',description='simple')]),
           dict(id='key',header='Key',question='Your API key?',isOther=False,isSecret=True,options=None)]
    send(id=7,method='item/tool/requestUserInput',params=dict(threadId='thr-1',turnId=turn,itemId='call-1',
         questions=[] if word=='empty' else asked,isBlocking=False,autoResolutionMs=None))
    r=read();assert r['id']==7,r
    log('replies',json.dumps(r.get('result',r.get('error')),sort_keys=True))
    note('serverRequest/resolved',requestId=7)
    note('item/agentMessage/delta',turnId=turn,itemId='m1',delta='thanks')
    note('turn/completed',turn=dict(started,status='completed'))
try:main()
except BaseException:
    with open('fake.log','a') as f:traceback.print_exc(file=f)
    raise
'''
binary = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, XDG_RUNTIME_DIR=tmp, PATH=tmp, TERM='xterm', KOYORI_SESSION='ask', CODEX_HOME=tmp+'/codex-home')
    bin_dir = home/'.local/bin'
    bin_dir.mkdir(parents=True)
    for name, script in (('claude', CLAUDE), ('codex', CODEX)):
        (bin_dir/name).write_text(f'#!{sys.executable}\n'+script)
        (bin_dir/name).chmod(0o700)
    master,slave=os.openpty()
    def setup():
        os.setsid()
        fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start(harness,*extra):
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,100,0,0))
        return subprocess.Popen([binary,'--standalone','--harness',harness,'--trust-workspace',*extra],cwd=tmp,env=env,
                                stdin=slave,stdout=slave,stderr=slave,preexec_fn=setup)
    output=bytearray()
    def fake(name):
        p=home/name
        return p.read_text().splitlines() if p.exists() else []
    def status():
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(str(home/'koyori'/(env['KOYORI_SESSION']+'.sock')))
            s.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n')
            return json.loads(s.makefile('rb').readline())['result']
    def until(test, text=b''):
        # Text on screen: cursor moves and colors may sit between its characters.
        pattern=rb'(?:\x1b\[[0-9;?]*[A-Za-z])*'.join(re.escape(bytes([c])) for c in text)
        end=time.monotonic()+5
        last=None
        while time.monotonic()<end:
            while select.select([master],[],[],0)[0]: output.extend(os.read(master,65536))
            assert proc.poll() is None,(output[-500:],fake('fake.log'))
            try:
                last=status()
                if re.search(pattern,output) and test(last): return last
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError): pass
            time.sleep(.01)
        raise AssertionError((text,last,output[-800:],fake('fake.log')))
    def wait(text=b'',**want): return until(lambda s: want.items()<=s.items(),text)
    def card(**want): return until(lambda s: s['mode']=='Question' and s['question'] and want.items()<=s['question'].items())
    def keys(k): os.write(master,k)
    def turns(): return sqlite3.connect(home/'.local/state/koyori/state.db').execute('select prompt,answer,state from turns order by ordinal').fetchall()
    proc=start('claude')
    try:
        wait(route='claude',turns=0,mode='Insert')
        keys(b'answer\r');wait(b'Claude Code asks',approvals=1,running=True)
        keys(b'\x18r');card(at=0,of=2,row=0,typing=False,confirm=None,answered=[False,False])
        # 2 picks Purple and moves on; Space toggles, j moves; Enter on Other types.
        keys(b'2');card(at=1,answered=[True,False])
        keys(b' ');card(at=1,answered=[True,True])
        keys(b'j');card(row=1);keys(b' ');keys(b'j');card(row=2)
        keys(b'\r');card(typing=True);keys(b'Credits\r');card(typing=False,confirm=True)
        keys(b'y');wait(turns=1,last='completed',approvals=0,mode='Insert')
        [reply]=fake('replies')
        assert json.loads(reply)=={'behavior':'allow','updatedInput':{'answers':{'Which color?':'Purple','Which parts?':'Intro, Outro, Credits'},
            'questions':json.loads(reply)['updatedInput']['questions']}},reply
        assert [q['question'] for q in json.loads(reply)['updatedInput']['questions']]==['Which color?','Which parts?'],reply
        answer=turns()[-1][1]
        assert 'Question q1 \u00b7 Color: Which color? (+1 more) \u00b7 :review' in answer,answer
        assert 'Answered q1 \u00b7 Color: Purple \u00b7 Parts: Intro, Outro, Credits' in answer and 'thanks' in answer,answer
        print('PASS AskUserQuestion: card, digits, toggles, typed answer, send confirmation, answers by question text')
        # Plan lane: the question still reaches the user; Esc keeps the answers; X declines.
        keys(b'\t');wait(lane='plan')
        keys(b'decline\r');wait(approvals=1,running=True)
        keys(b'\x18r');card(at=0);keys(b'1');card(at=1,answered=[True,False])
        keys(b'\x1b');wait(mode='Insert',approvals=1)
        keys(b'\x18r');card(at=1,answered=[True,False],confirm=None)
        keys(b'X');card(confirm=False)
        keys(b'n');card(confirm=None);keys(b'X');card(confirm=False)
        keys(b'y');wait(turns=2,last='completed',approvals=0)
        assert json.loads(fake('replies')[-1])=={'behavior':'deny','message':'The user declined to answer.'},fake('replies')
        assert 'Declined q1' in turns()[-1][1] and 'Declined in plan mode' not in turns()[-1][1],turns()[-1][1]
        keys(b'\x1b[Z');wait(lane='build')
        print('PASS the Plan lane leaves questions to the user; Esc keeps answers; X then y declines')
        keys(b'cancel\r');wait(approvals=1,running=True)
        keys(b'\x18r');card(at=0);(home/'cancel').touch()
        wait(turns=3,last='completed',approvals=0,mode='Insert')
        keys(b'malformed\r');wait(approvals=1,running=True)
        keys(b'\x18r');wait(mode='Review');keys(b'X');wait(mode='Decision');keys(b'y')
        wait(turns=4,last='completed',approvals=0)
        assert json.loads(fake('replies')[-1])=={'behavior':'deny','message':'Declined by user'},fake('replies')
        print('PASS a cancelled question closes its card; a malformed one stays an approval that can only be declined')
        keys(b'\x18q');assert proc.wait(2)==0
        env['KOYORI_SESSION']='skip'
        proc=start('claude','--dangerously-skip-permissions')
        wait(route='claude',turns=0,mode='Insert')
        keys(b'answer\r');wait(approvals=1,running=True)
        keys(b'\x18r');card(at=0);keys(b'1');card(at=1);keys(b'1');card(at=1,answered=[True,True])
        keys(b'\r');card(confirm=True);keys(b'y');wait(turns=1,last='completed',approvals=0)
        assert fake('calls')[-1]=='answer bypassPermissions',fake('calls')
        assert json.loads(fake('replies')[-1])['updatedInput']['answers']=={'Which color?':'Pink','Which parts?':'Intro'},fake('replies')
        keys(b'\x18q');assert proc.wait(2)==0
        print('PASS skipping permission prompts still asks the questions')
        env['KOYORI_SESSION']='codex'
        proc=start('codex')
        wait(route='codex',turns=0,mode='Insert')
        keys(b'ask\r');wait(b'Codex asks',approvals=1,running=True)
        keys(b'\x18r');card(at=0,of=2)
        keys(b'\r');card(at=1,row=0,answered=[True,False])
        keys(b'\r');card(typing=True);keys(b'sk-123\r');card(confirm=True)
        keys(b'y');wait(turns=1,last='completed',approvals=0,mode='Insert')
        assert json.loads(fake('replies')[-1])=={'answers':{'db':{'answers':['Postgres (Recommended)']},'key':{'answers':['user_note: sk-123']}}},fake('replies')
        answer=turns()[-1][1]
        assert 'Question ask1 \u00b7 Database: Which one? (+1 more) \u00b7 :review' in answer,answer
        assert 'Answered ask1 \u00b7 Database: Postgres (Recommended) \u00b7 Key: (hidden)' in answer,answer
        events=str(sqlite3.connect(home/'.local/state/koyori/state.db').execute('select body from events').fetchall())
        assert b'sk-123' not in output and 'sk-123' not in events and 'sk-123' not in answer
        keys(b'nope\r');wait(approvals=1,running=True)
        keys(b'\x18r');card(at=0);keys(b'X');card(confirm=False);keys(b'y')
        wait(turns=2,last='completed',approvals=0)
        assert json.loads(fake('replies')[-1])=={'answers':{}},fake('replies')
        keys(b'empty\r');wait(turns=3,last='completed',approvals=0)
        assert json.loads(fake('replies')[-1])['code']==-32602,fake('replies')
        assert fake('features')==['true']*3,fake('features')
        keys(b'\x18q');assert proc.wait(2)==0
        assert fake('calls')==['answer manual','decline manual','cancel manual','malformed manual','answer bypassPermissions','ask','nope','empty'],fake('calls')
        assert not (home/'fake.log').exists(),fake('fake.log')
        print('PASS request_user_input: answers by id, a typed answer as a note, secrets stay off screen and out of history, decline, unshowable refused')
    finally:
        if proc.poll() is None: proc.terminate();proc.wait(2)
