"""Exercise the installed client and owner on an isolated controlling PTY."""
import fcntl, json, os, select, socket, struct, subprocess as sp, sys, tempfile, termios, time
from pathlib import Path

binary = os.path.abspath(sys.argv[1])
def setup():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)

with tempfile.TemporaryDirectory() as root:
    home = Path(root)
    env = dict(HOME=root, PATH=root, XDG_RUNTIME_DIR=root, TERM='xterm', TMUX='fixture', ZELLIJ='0')
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 20, 45, 0, 0))
    sock = home/'koyori/demo.sock'
    def start():
        return sp.Popen([binary, '--standalone', '--session', 'demo'], cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=setup)
    def cli(*args, code=0):
        r = sp.run([binary, *args, '--session', 'demo'], cwd=root, env=env, capture_output=True, timeout=4)
        assert r.returncode == code, (args, r)
        return json.loads(r.stderr if code else r.stdout)
    output = bytearray()
    def wait(**want):
        until = time.monotonic()+4
        last = None
        while time.monotonic()<until:
            while select.select([master], [], [], 0)[0]: output.extend(os.read(master,65536))
            assert proc.poll() is None, output[-400:]
            if sock.exists():
                last = cli('status')
                if want.items() <= last.items(): return last
            time.sleep(.02)
        raise AssertionError((want,last))
    def keys(b): os.write(master,b)
    proc=start()
    try:
        first=wait(width=45,mode='Insert')['thread']
        hello=cli('hello')
        assert hello['registry'] and hello['session']=='demo'
        assert cli('ls')[0]['instance']==hello['instance']
        assert cli('inbox')['items']==[]
        assert cli('actions')['send']['remote']=='local_only'
        assert cli('action','approve','{}',code=4)['code']=='forbidden'
        assert cli('action','shell','{}',code=4)['code']=='forbidden'
        assert cli('action','set-model','{}',code=4)['code']=='unsupported'
        assert cli('action','send','{"text":"never submit"}',code=4)['code']=='forbidden'
        assert cli('action','todo-add','{"title":"missing thread"}',code=2)['code']=='invalid_args'
        assert cli('action','status','{"thread":"a","thread":"b"}',code=2)['code']=='invalid_args'
        assert cli('inbox','--cursor','invalid',code=4)['code']=='cursor_invalid'
        print('PASS discovery and authority')
        def add(title='prepare', code=0):
            return cli('action','todo-add',json.dumps(dict(thread=first,title=title)),'--id','retry',code=code)
        assert add(code=4)['code']=='forbidden'
        cfg=home/'.config/koyori/config.toml'; cfg.parent.mkdir(parents=True)
        gen=cli('status')['generation']
        cfg.write_text('remote_todo=true\nremote_interrupt=true\n'); wait(generation=gen+1)
        keys(b'a'*180+b'\r'); live=wait(running=True)
        keys(b'\x1b');wait(mode='Normal');keys(b' n');second=wait(tab=2)['thread']
        keys(b'i'+b'b'*180+b'\r');wait(tab=2,running=True)
        def stop(): return cli('action','interrupt',json.dumps(dict(thread=first,turn=live['turn'])),'--id','stop')
        receipt=stop(); assert stop()==receipt
        assert cli('status','--thread',first)['last']=='interrupted'
        wait(thread=second,running=True)
        saved=add();assert saved==add() and add('different',4)['code']=='stale'
        wait(todos=1); proc.terminate();proc.wait(4);proc=start(); wait(tab=1,todos=1,mode='Insert')
        assert saved==add() and receipt==stop()
        print('PASS explicit parked mutation, opt-in, conflict, durable retries')
        assert cli('tail','--after','9999999',code=4)['code']=='cursor_invalid'
        tail=sp.Popen([binary,'tail','--session','demo','--after','0','--thread',first],env=env,cwd=root,stdout=sp.PIPE,bufsize=0)
        def read():
            assert select.select([tail.stdout],[],[],4)[0]
            return json.loads(tail.stdout.readline())
        try:
            ready=read();assert ready['kind']=='ready'
            keys(b'secret-draft\r');wait(running=True)
            seq=0
            while True:
                row=read();assert row['kind']=='event' and row['event']['thread']==first
                assert 'secret' not in str(row) and 'body' not in row['event']
                assert int(row['seq'])>seq;seq=int(row['seq'])
                if seq>int(ready['seq']): break
        finally:
            tail.terminate();tail.wait(4)
        print('PASS replay to live, thread scope, sanitized rows')
        for payload in (b'{', b'\xff\n', b'{"id":"a","v":1,"action":"status","args":{"thread":null}}\n', b'{"id":"a","v":1,"action":"status","args":{},"args":{}}\n', b'x'*1048576):
            with socket.socket(socket.AF_UNIX) as s:
                s.settimeout(3); s.connect(str(sock)); s.sendall(payload);s.shutdown(socket.SHUT_WR)
                assert not json.loads(s.makefile('rb').readline())['ok']
        for _ in range(48):
            with socket.socket(socket.AF_UNIX) as s:
                s.connect(str(sock));s.sendall(b'{"v":1,"action":"tail","id":"z","args":{}}\n')
        wait(thread=first)
        print('PASS malformed, partial EOF, disconnect churn')
        sockets=[]
        for i in range(17):
            s=socket.socket(socket.AF_UNIX);sockets.append(s);s.settimeout(3);s.connect(str(sock));s.sendall(b'{"v":1,"action":"tail","id":"z","args":{}}\n')
            result=json.loads(s.makefile('rb').readline());assert result['ok']==(i<16), (i,result)
        assert result['error']['code']=='busy'
        wait(thread=first)
        for s in sockets: s.close()
        print('PASS bounded subscribers, reserved capacity')
        status=cli('status'); assert status['multiplexers']==['tmux','zellij'] and status['layout']=='phone'
        keys(b'\x1b');wait(mode='Normal');keys(b' a'); wait(mode='Activity')
        # Status can report Activity before the redraw is drained from the PTY.
        until=time.monotonic()+3
        while b'Catch-up' not in output and time.monotonic()<until:
            if select.select([master],[],[],.05)[0]: output.extend(os.read(master,65536))
        assert b'Catch-up' in output
        print('PASS wrapper environment hints and 45-column digest')
    finally:
        if proc.poll() is None: proc.terminate(); proc.wait(4)
        os.close(master); os.close(slave)
