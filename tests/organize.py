"""Offline M4: literal input in a fresh controlling PTY per launch."""
import codecs, fcntl, json, os, re, select, struct, subprocess, sys, tempfile, termios, threading, time
from contextlib import contextmanager
from pathlib import Path


class Screen:
    """Enough VT100 for ratatui's diffs, which skip unchanged cells: text is
    found on screen even when the raw output writes it in pieces."""
    def __init__(s, rows, cols):
        s.rows, s.cols, s.rest, s.r, s.c = rows, cols, '', 0, 0
        s.dec = codecs.getincrementaldecoder('utf-8')('replace')
        s.wipe()
    def wipe(s): s.grid = [[' ']*s.cols for _ in range(s.rows)]
    def feed(s, data):
        text = s.rest+s.dec.decode(data); cut = text.rfind('\x1b'); s.rest = ''
        if cut >= 0 and not re.match(r'\x1b(\[[0-?]*[ -/]*[@-~]|[^\[])', text[cut:]): text, s.rest = text[:cut], text[cut:]
        for m in re.finditer(r'\x1b\[([0-?]*)[ -/]*([@-~])|\x1b[^\[]|([^\x1b]+)', text):
            if m[3]:
                for ch in m[3]:
                    if ch >= ' ' and s.r < s.rows and s.c < s.cols: s.grid[s.r][s.c] = ch; s.c += 1
            elif m[2] == 'H': s.r, s.c = [int(x or 1)-1 for x in (m[1]+';').split(';')[:2]]
            elif m[2] == 'J' or m[1] == '?1049': s.wipe()
    def __contains__(s, text): return any(text in ''.join(l) for l in s.grid)

binary = Path(sys.argv[1]).resolve()

@contextmanager
def launch(home, width, project='demo', session='one', claude=False):
    root = home/project
    root.mkdir(exist_ok=True)
    env = dict(HOME=str(home), TERM='xterm', PATH=str(home), KOYORI_SESSION=session)
    if not claude:
        env['KOYORI_HARNESS'] = 'fake'
    for name in ('CONFIG_HOME','STATE_HOME','RUNTIME_DIR','CACHE_HOME','DATA_HOME'):
        (home/name).mkdir(mode=0o700, exist_ok=True)
        env['XDG_'+name] = str(home/name)
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH',48,width,0,0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    args = [binary, '--standalone'] + (['--trust-workspace','--harness','claude'] if claude else [])
    p = subprocess.Popen(args,cwd=root,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    out = bytearray()
    screen = Screen(48, width)
    stop = threading.Event()
    def drain():
        # Keep reading so a large repaint never blocks koyori while a query waits.
        while not stop.is_set():
            if select.select([master],[],[],0.05)[0]:
                try: b = os.read(master,65536)
                except OSError: return
                out.extend(b)
                screen.feed(b)
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    def wait(keys=b'', text=b'', **expected):
        if keys:
            out.clear()
            os.write(master,keys)
        end = time.monotonic()+3
        last = None
        while time.monotonic()<end:
            assert p.poll() is None, out[-400:]
            r = subprocess.run([binary,'status'],env=env,cwd=root,capture_output=True,timeout=2)
            if not r.returncode:
                last = json.loads(r.stdout)
                if (text in out or text.decode() in screen) and expected.items() <= last.items():
                    return last
            time.sleep(.02)
        raise AssertionError((last,text,expected,out[-400:]))
    try:
        wait(mode='Insert')
        yield wait
        wait(b'\x1b', mode='Normal')
        os.write(master,b' q')
        assert p.wait(3)==0
    finally:
        if p.poll() is None:
            p.kill(); p.wait()
        stop.set(); reader.join(2)
        os.close(master); os.close(slave)

def mine(home,width):
    with launch(home,width) as w:
        w(b'\x18o', b'Mine', mode='Todos')
        w(b'+first\r',b'first',todos=1)
        w(b'eRevised\rturgent\rs3',b'blocked',todos=1,turns=0)
        w(b'+second\rKx',b'done',todos=2)
        w(b'\x1b',mode='Insert')
    with launch(home,width,session='two') as w:
        w(b'/todos\r',b'urgent',todos=2,turns=0,linked=0)
        w(b'L\r',b'two',linked=1)
        w(b'\x1b',mode='Todos')
        w(b'\x1b',mode='Insert')
    with launch(home,width,project='other') as w:
        w(todos=0,inbox=0,turns=0,unseen=0)
    print(width,'Mine, reopen, link, isolation OK')

def agent(home,width):
    cli=home/'claude'
    cli.write_text(f'''#!{sys.executable}
import json,sys,time,pathlib
base=pathlib.Path(__file__).parent
assert json.loads(input())['message']['content']=='observe'
with (base/'calls').open('a') as f: print('call',file=f)
def send(**v): print(json.dumps(v),flush=True)
send(type='system',subtype='init',session_id='sid',permissionMode='manual')
send(type='control_request',request_id='ask',request=dict(subtype='can_use_tool',tool_name='Read',input=dict(file_path='foo.rs')))
def tool(name,id,**data): return dict(type='tool_use',name=name,id=id,input=data)
send(type='assistant',message=dict(content=[dict(type='text',text='not a proposal: accept me'),tool('TodoWrite','a',todos=[dict(content='Look',status='pending')]),tool('koyori_propose_todo','b',title='Investigate'),tool('koyori_propose_todo','c',title='RejectMe')]))
while not (base/'go').exists(): time.sleep(.01)
send(type='control_cancel_request',request_id='ask')
send(type='assistant',message=dict(content=[tool('TodoWrite','d',todos=[dict(content='Look',status='completed')]),tool('Bash','e',command='cargo test'),tool('Edit','f',file_path='foo.rs')]))
send(type='user',message=dict(content=[dict(type='tool_result',tool_use_id='e',is_error=True)]))
send(type='result',subtype='success',session_id='sid',result='closingnote')
''')
    cli.chmod(0o700)
    with launch(home,width,claude=True) as w:
        assert not (home/'calls').exists()
        w(b'observe\r',running=True,plan=1,todos=0,inbox=3)
        w(b'\x18i',b'Approval',mode='Inbox',inbox=3)
        w(text=b'review')
        w(b'A',inbox=3,approvals=1)
        w(b'\x1b',mode='Insert')
        w(b'\x18o2',b'Look',mode='Plan')
        w(b'xp',todos=1,linked=1)
        (home/'go').touch()
        w(text=b'completed',last='completed',inbox=3)
        w(b'\x1b',mode='Insert')
        w(b'\x18i',b'Investigate',mode='Inbox')
        w(b'A\r',b'Investigate',mode='Detail',todos=1)
        w(b'A',mode='Inbox',todos=2,inbox=2)
        w(b'\r',b'RejectMe',mode='Detail')
        w(b'X',inbox=1,todos=2)
        w(b'\r',b'closingnote',mode='Detail')
        w(text=b'failed'); w(text=b'foo.rs'); w(text=b'unknown')
        w(b'm',inbox=0)
        w(b'\x1b',mode='Insert'); w(b'\x1b',mode='Normal')
    with launch(home,width,claude=True) as w:
        w(b'\x18a',b'completed',mode='Activity',inbox=0,todos=2,plan=1)
        w(b'ffoo.rs\r',filtered=1)
        w(b'c',filtered=0)
        w(b'm',unseen=0)
        w(b'\x1b',mode='Insert')
    with launch(home,width,session='two') as w:
        w(plan=0,todos=2,linked=0,unseen=0)
    assert (home/'calls').read_text()=='call\n'
    print(width,'live Claude fixture, proposals, review, activity OK')

for width in ((45,160) if __name__=='__main__' else ()):
    with tempfile.TemporaryDirectory() as tmp:
        agent(Path(tmp),width)
    with tempfile.TemporaryDirectory() as tmp:
        mine(Path(tmp),width)
