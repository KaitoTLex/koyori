"""Offline pane integration: python3 tests/panes.py /absolute/bin/koyori"""
import fcntl, json, os, select, socket, struct, subprocess, sys, tempfile, termios, time
import shutil
from pathlib import Path

binary = Path(sys.argv[1]).resolve()


def exercise(home, width, enhanced, trusted):
    root = home / 'demo'
    docs = root / 'docs'
    docs.mkdir(parents=True)
    (docs / 'sample.txt').write_text('READY_LINE\n' + 'line\n'*70 + 'END_LINE')
    (home / 'outside').write_text('OUTSIDE')
    (root / 'escape').symlink_to(home / 'outside')
    (root / 'backdoor').symlink_to(home)
    (root / '.env').write_text('HIDDEN')
    (root / 'private.key').write_text('HIDDEN')
    (root / 'binary').write_bytes(b'\x00BINARY_LEAK')
    (root / 'large').write_bytes(b'Z'*131073)
    os.link(home / 'outside',root / 'hardlink')
    os.mkfifo(root / 'blocked')
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=os.environ['PATH'], KOYORI_HARNESS='fake')
    for name in ('CONFIG_HOME','STATE_HOME','RUNTIME_DIR','CACHE_HOME','DATA_HOME'):
        (home/name).mkdir(mode=0o700)
        env['XDG_'+name] = str(home/name)
    sock = home / 'RUNTIME_DIR/koyori/demo.sock'
    shell = home/'bash'
    marker = home/'started'
    shell.write_text(f'''#!{sys.executable}
import os,subprocess
assert os.isatty(0) and os.tcgetpgrp(0)==os.getpgrp()
assert 'FAKE_TOKEN' not in os.environ
assert os.environ['KOYORI_SESSION']=='demo'
p=subprocess.Popen(['{shutil.which('sleep')}','120'],start_new_session=True)
with open('{marker}','w') as f: print(os.getpid(),p.pid,file=f)
os.execv('{shutil.which('bash')}',['bash','--norc','--noprofile','-i'])
''')
    shell.chmod(0o700)
    env.update(SHELL=str(shell),FAKE_TOKEN='synthetic')
    master, slave = os.openpty()
    def resize(w):
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH',48,w,0,0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    resize(width)
    args = [binary, '--standalone'] + (['--trust-workspace'] if trusted else [])
    proc = subprocess.Popen(args, cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    out = bytearray()
    def rpc(action='status'):
        with socket.socket(socket.AF_UNIX) as c:
            c.settimeout(1)
            c.connect(str(sock))
            c.sendall(json.dumps(dict(v=1,id='x',action=action,args={})).encode()+b'\n')
            return json.loads(c.makefile('rb').readline())
    def wait(text=b'', **expected):
        until = time.monotonic()+3
        last = None
        while time.monotonic()<until:
            while select.select([master],[],[],0)[0]:
                out.extend(os.read(master,65536))
            assert proc.poll() is None, out[-400:]
            try:
                last=rpc()['result']
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError):
                continue
            if text in out and expected.items() <= last.items():
                assert last['turns']==0
                return
            time.sleep(.01)
        raise AssertionError((last,text,expected,out[-400:]))
    def send(data):
        os.write(master,data)
    try:
        wait(mode='Insert')
        send(b'draft\x18f')
        wait(mode='Files',draft_bytes=5)
        assert not any(s in out for s in (b'escape',b'backdoor',b'blocked',b'.env',b'private.key',b'hardlink'))
        send(b'j\r')
        wait(b'Binary', mode='Files')
        assert b'BINARY_LEAK' not in out
        send(b'j\r')
        wait(b'128',mode='Files')
        docs.rename(root/'orig')
        docs.symlink_to(home)
        send(b'g\r')
        wait(b'symbolic',mode='Files')
        docs.unlink()
        (root/'orig').rename(docs)
        send(b'h\rfsmpl\r\r')
        wait(b'READY_LINE',mode='Preview')
        send(b'G')
        wait(b'END_LINE')
        send(b'@')
        wait(mode='Insert', draft_bytes=len('draft@docs/sample.txt '))
        send(b'\x1b')
        wait(mode='Normal')
        assert not rpc('terminal')['ok']
        send(b' \x1b[116;1u' if enhanced else b' t')
        wait(mode='Terminal')
        assert not marker.exists()
        send(b'\r')
        wait(mode='Terminal')
        assert not marker.exists()
        send(b'+')
        if not trusted:
            wait(b'Trust this folder', mode='Confirm', ask='Trust')
            send(b'n')
            wait(mode='Terminal', trusted=False)
            assert not marker.exists()
        else:
            wait(mode='Capture')
            send(b"printf 'OK_%s\\n' first; stty size|tr ' ' x\r")
            wait(b'OK_first')
            wait(f'44x{width}'.encode())
            send(b"printf '\\033]52;c;bad\\007SAFE_%s\\n' second\r")
            wait(b'SAFE_second')
            assert b'\x1b]52' not in out
            send(b"printf '%090dTAIL_%s\\n' 0 word\r")
            wait(b'TAIL_word')
            send(b'\x1b[200~touch BAD\n\x1b[201~')
            wait(b'rejected')
            send(b'\x1d.')
            wait(mode='Terminal')
            send(b'gG\x1b')
            wait(mode='Normal')
            other=160 if width==45 else 45
            resize(other)
            wait(width=other)
            send(b' t\r')
            wait(mode='Capture')
            send(b"stty size|tr ' ' x\r")
            wait(f'44x{other}'.encode())
            assert not (root/'BAD').exists()
            assert not rpc('terminal')['ok']
            if enhanced:
                send(b'exit\r')
                wait(b'exited',mode='Terminal')
                assert all(not Path('/proc',pid).exists() for pid in marker.read_text().split())
                send(b'+')
                wait(mode='Capture')
                send(b"printf 'NEW_%s\\n' job\r")
                wait(b'NEW_job')
            send(b'\x1d.')
            wait(mode='Terminal')
            if enhanced:
                send(b'xny')
                wait(mode='Terminal')
                send(b'xy')
                wait(mode='Terminal')
        send(b'\x1b')
        wait(mode='Normal')
        send(b' q')
        assert proc.wait(2)==0
        if trusted:
            assert all(not Path('/proc',pid).exists() for pid in marker.read_text().split())
        print('PASS panes',width,enhanced,trusted)
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(2)
        os.close(master)
        os.close(slave)


for width in (45,160):
    for enhanced in (False,True):
        for trust in (False,True):
            with tempfile.TemporaryDirectory() as tmp:
                exercise(Path(tmp),width,enhanced,trust)
