"""Two independent turns, same request id. Private controlling PTYs only."""
import fcntl, json, os, select, socket, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path

binary = os.path.abspath(sys.argv[1])
fixture = f'#!{sys.executable}\n' + r'''
import json, os, time
from pathlib import Path
text=json.loads(input())['message']['content']
assert os.environ['KOYORI_SESSION']=='tabs'
with open('calls','a') as f: print(text,file=f)
def send(**kw): print(json.dumps(kw), flush=True)
send(type='system',subtype='init',session_id=text,permissionMode='default')
if not os.fork():
    os.setsid()
    Path(text).write_text(str(os.getpid()))
    os.close(1)
    time.sleep(30)
    os._exit(0)
if text=='closed':
    os.close(1)
    Path('closed-ready').touch()
    time.sleep(30)
send(type='control_request',request_id='same',request=dict(subtype='can_use_tool',tool_name='Read',input={'file_path':text}))
reply=json.loads(input())['response']['response']['behavior']
Path(text+'.reply').write_text(reply)
while not Path('finish').exists(): time.sleep(.01)
send(type='result',session_id=text,subtype='success',result='done')
'''

def setup():
    os.setsid()
    fcntl.ioctl(0,termios.TIOCSCTTY,0)

def run(home,width,reopen=False):
    env=dict(HOME=str(home),PATH=str(home),XDG_RUNTIME_DIR=str(home),TERM='xterm',KOYORI_SESSION='tabs')
    master,slave=os.openpty()
    fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',48,width,0,0))
    p=subprocess.Popen([binary,'--standalone','--trust-workspace','--harness','claude'],env=env,cwd=home,stdin=slave,stdout=slave,stderr=slave,preexec_fn=setup)
    output=bytearray()
    def wait(**want):
        end=time.monotonic()+4
        last=None
        while time.monotonic()<end:
            while select.select([master],[],[],0)[0]: output.extend(os.read(master,65536))
            assert p.poll() is None,output[-400:]
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori/tabs.sock'))
                    s.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n')
                    last=json.loads(s.makefile('rb').readline())['result']
                    if want.items()<=last.items(): return last
            except (FileNotFoundError,ConnectionRefusedError,TimeoutError): pass
            time.sleep(.01)
        raise AssertionError((want,last,output[-300:]))
    def keys(data): os.write(master,data)
    def alive(name): return Path('/proc',(home/name).read_text()).exists()
    try:
        first=wait(mode='Insert')['thread']
        if reopen:
            wait(last='interrupted',tabs=3)
            keys(b'\x1b');wait(mode='Normal');keys(b'gT');wait(tab=3,last='failed')
            keys(b'gT'); wait(tab=2,last='completed')
            keys(b':handoff\r'); draft=wait(tab=4,turns=0,mode='Insert',route='fake')
            assert draft['draft_bytes']>10
            keys(b'edited');wait(draft_bytes=draft['draft_bytes']+6,turns=0)
            keys(b'\x1b');wait(mode='Normal');keys(b'gTgT');wait(tab=2,draft_bytes=0)
            keys(b' q'); assert p.wait(3)==0
            return
        keys(b'one\r');wait(approvals=1)
        keys(b'first\x1b');wait(mode='Normal')
        keys(b'\x17v');second=wait(tab=2,draft_bytes=0,visible=2 if width==160 else 1)['thread']
        assert first!=second
        keys(b'itwo\r');wait(approvals=1,pending_total=2)
        def query(*args,code=0):
            r=subprocess.run([binary,*args],cwd=home,env=env,capture_output=True,timeout=3)
            assert r.returncode==code,r
            return json.loads(r.stderr if code else r.stdout)
        cards=query('inbox')['items']
        assert {c['thread'] for c in cards if c['kind']=='Approval'}=={first,second}
        for action in ['approve','decline','focus','shell','send','queue','toggle-docs','next-tab']:
            query('action',action,json.dumps({'thread':first}),code=4)
        wait(thread=second,pending_total=2)
        contender=subprocess.run([binary,'--standalone','--session','other'],env=env,cwd=home,capture_output=True,timeout=3)
        assert contender.returncode and b'checkout already in use' in contender.stderr
        keys(b'zz\x1b');wait(mode='Normal');keys(b'\x17h');wait(thread=first,draft_bytes=5)
        keys(b'gt');wait(thread=second,draft_bytes=2)
        keys(b' r');wait(mode='Review');keys(b'X');wait(mode='Decision');keys(b'y');wait(pending_total=1)
        keys(b'gT');wait(thread=first,approvals=1)
        keys(b' r');wait(mode='Review');keys(b'X');wait(mode='Decision')
        keys(b'\x1b[O');wait(mode='Normal');keys(b'\x1b[I')
        (home/'finish').touch()
        wait(thread=first,approvals=1,notifications=1)
        keys(b'gt');wait(last='completed',notifications=0)
        assert (home/'two.reply').read_text()=='deny' and not (home/'one.reply').exists()
        assert alive('one') and not alive('two')
        keys(b'gT');wait(thread=first,approvals=1)
        keys(b'\x17c');wait(thread=second,visible=1,pending_total=1)
        keys(b' q');wait(mode='Confirm');keys(b'n');wait(mode='Normal')
        keys(b'gT');wait(thread=first,approvals=1)
        keys(b' n');wait(tab=3);keys(b'iclosed\r');wait(last='failed',pending_total=1)
        assert alive('one') and not alive('closed')
        keys(b'\x1b');wait(mode='Normal');keys(b'gt');wait(thread=first,approvals=1)
        keys(b' x');wait(last='interrupted');assert not alive('one')
        keys(b' q');assert p.wait(3)==0
    finally:
        if p.poll() is None: p.terminate();p.wait(3)
        os.close(master);os.close(slave)

for width in (45,160):
    with tempfile.TemporaryDirectory() as tmp:
        home=Path(tmp)
        cli=home/'.local/bin/claude';cli.parent.mkdir(parents=True)
        cli.write_text(fixture);cli.chmod(0o700)
        run(home,width);run(home,width,True)
        assert (home/'calls').read_text().splitlines()==['one','two','closed']
        print('PASS',width,'split, drafts, concurrent review, detached cleanup, restart without retry')
