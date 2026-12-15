"""Run with Python 3 and the absolute binary path. Only Unix sockets."""
import os,re,sys,socket,termios,fcntl,struct,select,time,subprocess,json,sqlite3,tempfile,signal
from pathlib import Path
BIN=os.path.abspath(sys.argv[1])

def exercise(home,width,enhanced):
    env=dict(HOME=str(home),TERM='xterm-256color',XDG_RUNTIME_DIR=str(home),XDG_STATE_HOME=str(home/'state'),XDG_CONFIG_HOME=str(home/'config'),KOYORI_SESSION='demo',KOYORI_CONFIG=str(home/'colors.toml'))
    config=home/'colors.toml'
    config.write_text('')
    (home/'config/koyori').mkdir(parents=True)
    (home/'config/koyori/config.toml').write_text('remote_interrupt=true')
    sock=home/'koyori/demo.sock' 
    state=home/'state/koyori/state.db'
    master,slave=os.openpty()
    original=termios.tcgetattr(slave)
    def resize(w):fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',48 if w>50 else 20,w,0,0))
    resize(width)
    def child():
        os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start():return subprocess.Popen([BIN,'--standalone'],cwd=home,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    output=bytearray()
    def drain():
        while select.select([master],[],[],0)[0]:output.extend(os.read(master,65536))
    def rpc(action='status',args=None,v=1,raw=None):
        with socket.socket(socket.AF_UNIX) as c:
            c.settimeout(1);c.connect(str(sock));c.sendall(raw or json.dumps(dict(v=v,id='x',action=action,args=args or {})).encode()+b'\n');return json.loads(c.makefile('rb').readline())
    def wait(**expected):
        until=time.monotonic()+4;last=None
        while time.monotonic()<until:
            drain();assert proc.poll() is None,output[-500:]
            try:last=rpc()['result']
            except (FileNotFoundError,ConnectionRefusedError,TimeoutError):pass
            if last and expected.items()<=last.items():return last
            time.sleep(.012)
        raise AssertionError((last,expected,output[-500:]))
    def send(data):os.write(master,data)
    def cli(*args):return subprocess.run([BIN,*args],env=env,cwd=home,capture_output=True,timeout=2)
    proc=start()
    try:
        initial=wait(mode='Insert',width=width,theme='koyori',route='fake');drain()
        assert re.search(rb'koyo.{0,40}ri',output) and b'Fake' in output
        assert sock.stat().st_mode & 0o777 == 0o600 and state.stat().st_mode & 0o777 == 0o600
        assert not cli('status').returncode and cli().returncode
        assert rpc(v=2)['error']['code']=='version_mismatch'
        assert rpc('hello',{'versions':[1]})['result']['session']=='demo'
        assert rpc('bogus')['error']['code']=='unknown_action'
        assert rpc('quit')['error']['code']=='forbidden'
        for bad in [b'{\n',b'\xff\n',b'{"id":"x","id":"y","action":"quit","args":{},"v":1}\n']:
            assert not rpc(raw=bad)['ok']
        send(b'\x1b[27;1u' if enhanced else b'\x1b');wait(mode='Normal')
        send(b'\x1b[105;1u' if enhanced else b'i');wait(mode='Insert')
        send(b'hello world');wait(draft_bytes=11)
        send(b'\x1b[13;2u' if enhanced else b'\n');wait(draft_bytes=12)
        send(b'\x1b[200~pasted\ntext\x1b[201~');wait(draft_bytes=23)
        config.write_text('[base16]\n'+''.join(f'base{i:02X}="#{i:02x}4455"\n' for i in range(16)))
        before=wait(theme='base16',draft_bytes=23);config.write_text('[base16]\nbase00="bad"')
        wait(theme='base16',generation=before['generation'],config_error=True,draft_bytes=23)
        config.write_text('');wait(theme='koyori',config_error=False)
        send(b'\r');wait(running=True);wait(running=False,turns=1,draft_bytes=0);drain()
        db=sqlite3.connect(state);assert db.execute('pragma journal_mode').fetchone()==('wal',)
        assert db.execute('select prompt from turns').fetchone()==('hello world\npasted\ntext',)
        assert db.execute("select count(*) from events where kind='item.delta'").fetchone()[0]>1
        send(b'\x1b');wait(mode='Normal');send(b':compose\r');wait(mode='Insert');send(b'\x1b');wait(mode='Normal')
        resize(45 if width>50 else 160);wait(width=45 if width>50 else 160)
        send(b'gg');wait(scroll=0)
        send(b'iinterrupt me\r');live=wait(running=True)
        assert rpc('interrupt',dict(thread=live['thread'],turn='bad'))['error']['code']=='stale'
        assert rpc('interrupt',dict(thread=live['thread'],turn=live['turn']))['ok']
        wait(last='interrupted');send(b'\x1b');wait(mode='Normal')
        send(b' q');assert proc.wait(2)==0 and not sock.exists() and termios.tcgetattr(slave)==original
        proc=start();wait(turns=2,thread=initial['thread'],mode='Insert');send(b'again\r');wait(running=True);proc.kill();proc.wait(2)
        termios.tcsetattr(slave,termios.TCSANOW,original)
        proc=start();wait(turns=3,running=False,last='interrupted');send(b'another\r');wait(running=True);send(b'\x18q');wait(mode='Confirm',ask='Quit');send(b'y');assert proc.wait(2)==0 and not sock.exists()
        print('PASS',width,'CSI-u' if enhanced else 'legacy', 'replay, crash, cleanup')
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
        os.close(master);os.close(slave)
for width in (160,45):
    for enhanced in (False,True):
        with tempfile.TemporaryDirectory(dir=os.getenv("KOYORI_TEST_TMP")) as tmp:exercise(Path(tmp),width,enhanced)
