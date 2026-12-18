"""Prompt-first keys, menus, /connect and trust over a controlling PTY.
Offline: private HOME and XDG dirs, PATH without a harness. Run: python3 -B prompt.py /abs/koyori
A lone legacy ESC is always followed by a wait on its visible effect, else the next write turns it into Alt+key."""
import os,sys,socket,termios,fcntl,struct,select,time,subprocess,json,sqlite3,tempfile,tomllib,re,codecs,threading
from contextlib import contextmanager
from pathlib import Path
BIN=os.path.abspath(sys.argv[1])
SECRET='sk-or-v1-'+'c4n4ry'*6
LEGACY=dict(esc=b'\x1b',nl=b'\n',ab=b'\x1bb',af=b'\x1bf',**{c:bytes([ord(c)&31]) for c in 'abcdefknpuwx'})
CSIU=dict(esc=b'\x1b[27;1u',nl=b'\x1b[13;2u',ab=b'\x1b[98;3u',af=b'\x1b[102;3u',**{c:b'\x1b[%d;5u'%ord(c) for c in 'abcdefknpuwx'})
UP,DOWN,PGUP,PGDN=b'\x1b[A',b'\x1b[B',b'\x1b[5~',b'\x1b[6~'
CLAUDE=f'#!{sys.executable}\n'+r'''
import json
from pathlib import Path
q=json.loads(input())['message']['content']
Path('called').write_text(q)
print(json.dumps(dict(type='system',subtype='init',session_id='t1',permissionMode='default')))
print(json.dumps(dict(type='result',session_id='t1',subtype='success',result='ok')),flush=True)
'''

class Screen:
    """Enough VT100 for ratatui's diffs (cursor moves, text, clears): unchanged cells are never rewritten."""
    def __init__(s,rows,cols):s.rows,s.cols,s.rest,s.r,s.c,s.dec=rows,cols,'',0,0,codecs.getincrementaldecoder('utf-8')('replace');s.wipe()
    def wipe(s):s.grid=[[' ']*s.cols for _ in range(s.rows)]
    def feed(s,data):
        text=s.rest+s.dec.decode(data);cut=text.rfind('\x1b');s.rest=''
        if cut>=0 and not re.match(r'\x1b(\[[0-?]*[ -/]*[@-~]|[^\[])',text[cut:]):text,s.rest=text[:cut],text[cut:]
        for m in re.finditer(r'\x1b\[([0-?]*)[ -/]*([@-~])|\x1b[^\[]|([^\x1b]+)',text):
            if m[3]:
                for ch in m[3]:
                    if ch>=' ' and s.r<s.rows and s.c<s.cols:s.grid[s.r][s.c]=ch;s.c+=1
            elif m[2]=='H':s.r,s.c=[int(x or 1)-1 for x in (m[1]+';').split(';')[:2]]
            elif m[2]=='J' or m[1]=='?1049':s.wipe()
    def __contains__(s,text):return any(text in ''.join(l) for l in s.grid)

@contextmanager
def launch(home,width,K):
    (home/'project').mkdir(exist_ok=True);rows=48 if width>50 else 20
    env=dict(HOME=str(home),PATH=str(home),TERM='xterm-256color',KOYORI_SESSION='prompt',XDG_RUNTIME_DIR=str(home),**{f'XDG_{n}_HOME':str(home/n.lower()) for n in ('CONFIG','STATE','CACHE','DATA')})
    master,slave=os.openpty();original=termios.tcgetattr(slave)
    fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',rows,width,0,0))
    def child():os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    proc=subprocess.Popen([BIN,'--standalone'],cwd=home/'project',env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    screen,seen,sock=Screen(rows,width),bytearray(),home/'koyori/prompt.sock'
    stop=threading.Event()
    def drain():
        # Keep reading so a large repaint never blocks koyori while a query waits.
        while not stop.is_set():
            if select.select([master],[],[],0.05)[0]:
                try:b=os.read(master,65536)
                except OSError:return
                screen.feed(b);seen.extend(b)
    reader=threading.Thread(target=drain,daemon=True);reader.start()
    def status():
        with socket.socket(socket.AF_UNIX) as c:
            c.settimeout(1);c.connect(str(sock));c.sendall(b'{"v":1,"id":"x","action":"status","args":{}}\n');return json.loads(c.makefile('rb').readline())['result']
    def w(keys=b'',*texts,test=None,t=5,**want):
        if keys:os.write(master,keys)
        end=time.monotonic()+t;last=None
        while time.monotonic()<end:
            assert proc.poll() is None,bytes(seen[-600:])
            try:last=status()
            except (FileNotFoundError,ConnectionRefusedError):pass
            if last and all(x in screen for x in texts) and want.items()<=last.items() and (test is None or test(last)):return last
            time.sleep(.012)
        raise AssertionError((want,texts,last,'\n'.join(map(''.join,screen.grid))))
    def quit():
        w(K['c'],'Press Ctrl-C again to quit',draft_bytes=0)
        os.write(master,K['c']);assert proc.wait(3)==0 and not sock.exists() and termios.tcgetattr(slave)==original
    try:yield w,quit,screen,seen
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
        stop.set();reader.join(2)
        os.close(master);os.close(slave)

def exercise(home,width,K):
    page=(48 if width>50 else 20)-7;half=page//2;near=lambda n:lambda s:abs(s['scroll']-n)<=2;gone=lambda x:lambda s:x not in screen
    sent=[];db=lambda:[p for p, in sqlite3.connect(home/'state/koyori/state.db').execute('select prompt from turns order by ordinal')]
    def send(keys,text,**more):
        w(keys,draft_bytes=len(text),**more);sent.append(text);w(b'\r',turns=len(sent),last='completed',running=False,draft_bytes=0,mode='Insert',t=8)
    with launch(home,width,K) as (w,quit,screen,seen):
        w(b'','koyori','Fake harness','Ask anything','ctrl+p commands',mode='Insert',route='fake',trusted=False,gateway=None,turns=0,draft_bytes=0,width=width)
        assert not any(old in screen or old.encode() in seen for old in ('Gates unavailable','supervised','Space ? help','Work /'))
        send(b'hello world'+K['a']+b'X'+K['e']+b'Y','Xhello worldY')
        send(b'one two three'+K['w']+K['w']+b'four','one four')
        send(b'first'+K['nl']+b'second'+K['u']+b'third','first\nthird')
        send(b'alpha beta gamma'+K['ab']+K['ab']+b'X','alpha Xbeta gamma')
        send(b'keep this cut'+K['a']+K['af']+K['af']+K['k']+b' end','keep this end')  # Alt-F stops at the end of the word, as in readline
        send(b'abcd'+K['b']+K['b']+K['d']+K['f']+b'Z','abdZ')
        for keys,n in [(b'wip',3),(UP,4),(UP,13),(DOWN,4),(DOWN,3)]:w(keys,draft_bytes=n)
        w(K['c'],'Cleared',draft_bytes=0,turns=len(sent));send(UP,'wip')
        assert db()==sent
        print('PASS',width,'editing keys, history, Ctrl-C clear and recall')
        w(b'/mo','/model',draft_bytes=3);w(b'\t',draft_bytes=6)
        w(b'\r',mode='Model',test=lambda s:s['menu']['selected']=='Fake' and 'Fake' in s['menu']['rows']);w(K['esc'],mode='Insert',draft_bytes=0)
        w(b'/'+K['n']+K['n']+K['p']+b'\r',mode='Model',draft_bytes=0);w(K['esc'],mode='Insert')
        w(b'/he','/help',draft_bytes=3);w(K['esc'],mode='Insert',draft_bytes=3,test=gone('/help'))
        w(b'X',draft_bytes=4,mode='Insert');w(K['u'],draft_bytes=0)
        w(b'/help\r','Reading (after esc)',mode='Help');w(b'q',mode='Insert',draft_bytes=0)
        w(b'/zzz\r','Unknown command',mode='Insert',draft_bytes=4,turns=len(sent),running=False);w(K['u'],draft_bytes=0)
        send(b'\x1b[200~/help\x1b[201~','/help');send(UP,'/help')
        print('PASS',width,'slash popup, model menu, help, unknown command, pasted and recalled text never runs')
        w(K['p'],mode='Commands')
        w(b'conn',test=lambda s:s['menu']['filter']=='conn' and s['menu']['selected']=='/connect')
        w(b'\r',mode='Connect',test=lambda s:{'Codex','OpenRouter'}<=set(s['menu']['rows']))
        w(b'openrouter',menu=dict(filter='openrouter',selected='OpenRouter',rows=['OpenRouter']))
        w(b'\r','anthropic/claude-sonnet-4.5',mode='Connect',form=dict(provider='openrouter',step=0))
        w(b'\r','API key is required',mode='Connect',form=dict(provider='openrouter',step=0))
        w(b'\x1b[200~'+SECRET.encode()+b'\x1b[201~','\u2022'*24,form=dict(provider='openrouter',step=0),draft_bytes=0)
        w(b'\r',form=dict(provider='openrouter',step=1));w(b'\x1b[Z',form=dict(provider='openrouter',step=0))
        g=w(b'\r',form=dict(provider='openrouter',step=1))['generation']
        w(b'\r','Connected OpenRouter',mode='Insert',route='fake',gateway=None,test=lambda s:'form' not in s)
        w(config_error=False,test=lambda s:s['generation']>g)
        conn,key=home/'config/koyori/connections.toml',home/'state/koyori/keys/openrouter'
        text=conn.read_text();route=tomllib.loads(text)['gateways']['openrouter']
        assert '[gateways.openrouter]' in text and route['kind']=='openrouter' and route['key']=={'file':str(key)} and SECRET not in text,text
        assert 'anthropic/claude-sonnet-4.5' in route['models'] and 'base' not in route,route
        assert key.stat().st_mode&0o777==0o600 and key.parent.stat().st_mode&0o777==0o700 and key.read_text()==SECRET
        w(K['x']+b'c','connected',mode='Connect');w(b'codex',menu=dict(filter='codex',selected='Codex',rows=['Codex']))
        # Codex is the fourth CLI: OpenCode, DeepSeek Harness, Claude Code, Codex.
        w(b'\r','Install Codex?',mode='Confirm',ask='Install(3)');w(b'n',mode='Insert',draft_bytes=0)
        print('PASS',width,'palette, connect form, key file, install confirm')
        big=b'scroll\n'*60+b'end'
        w(b'\x1b[200~'+big+b'\x1b[201~',draft_bytes=len(big));sent.append(big.decode())
        w(b'\r','ctrl+c interrupt',running=True,turns=len(sent))
        w(K['c'],'Interrupted',last='interrupted',running=False,turns=len(sent),draft_bytes=0)
        assert db()==sent
        w(PGUP,test=near(page));w(PGDN,scroll=0)
        w(K['esc'],'NORMAL',mode='Normal')
        w(b' ','Switch harness or model','New thread',mode='Normal');w(K['esc'],mode='Normal',test=gone('Switch harness or model'))
        w(b'nk',scroll=1,tabs=1,mode='Normal')
        w(b'k',scroll=2);w(K['u'],test=near(2+half));w(K['d'],scroll=2);w(K['b'],test=near(2+page));w(K['f'],scroll=2)
        w(b'j',scroll=1);w(b'G',scroll=0)
        top=w(b'gg',test=lambda s:half<s['scroll']<10**6)['scroll'];w(b'i',mode='Insert',scroll=top)
        w(K['esc'],mode='Normal');w(b'\r',mode='Insert',turns=len(sent))
        # Any other key disarms a first Ctrl-C: after arm, type, clear, quit() must still need two presses.
        w(K['c'],'Press Ctrl-C again to quit',draft_bytes=0);w(b'abc',draft_bytes=3)
        w(K['c'],'Cleared',draft_bytes=0)
        quit();assert SECRET.encode() not in seen
        print('PASS',width,'interrupt, which-key, reading keys, Ctrl-C twice quits')

def trust(home,width,K):
    cli=home/'.local/bin/claude';cli.parent.mkdir(parents=True);cli.write_text(CLAUDE);cli.chmod(0o700)
    with launch(home,width,K) as (w,quit,screen,seen):
        # Direct leads the boot order, on the installed Claude Code as its model pipe.
        w(b'','Direct','claude/default',route='direct',trusted=False,mode='Insert',turns=0)
        w(b'hi\r','Trust this folder?',mode='Confirm',ask='Trust',turns=0)
        w(K['esc'],mode='Insert',draft_bytes=2,turns=0);w(b'\r',mode='Confirm',ask='Trust');w(b'n',mode='Insert',draft_bytes=2,turns=0)
        w(b'\r',mode='Confirm',ask='Trust');assert not (home/'project/called').exists()
        w(b'y',trusted=True,turns=1,last='completed',draft_bytes=0,mode='Insert',t=8)
        trusted=home/'state/koyori/trusted'
        assert (home/'project/called').read_text()=='hi' and trusted.stat().st_mode&0o777==0o600
        assert trusted.read_text().splitlines()==[str((home/'project').resolve())]
        quit()
    with launch(home,width,K) as (w,quit,screen,seen):
        w(route='direct',trusted=True,turns=1);quit()
    print('PASS',width,'Direct on an auto-detected Claude asks trust once per folder')

for width in (160,45):
    for K in (LEGACY,CSIU):
        print('--',width,'CSI-u' if K is CSIU else 'legacy')
        with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:exercise(Path(tmp),width,K)
        with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:trust(Path(tmp),width,K)
with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp,launch(Path(tmp),45,LEGACY) as (w,quit,screen,seen):
    w(b'/mo','Switch harness',draft_bytes=3);w(LEGACY['esc'],mode='Insert',draft_bytes=3,test=lambda s:'Switch harness' not in screen)
    w(LEGACY['u'],draft_bytes=0)
    w(b'/mo\t',draft_bytes=6)  # the popup hidden with Esc comes back once the prompt changes
    w(LEGACY['u'],draft_bytes=0);quit()
    print('PASS Esc hides the slash popup for that text only')
