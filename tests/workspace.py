"""Only disposable repositories. Run with an absolute Koyori binary."""
from pathlib import Path
import os, sys, tempfile, subprocess, termios, struct, fcntl, time, select, json, socket
BIN = os.path.abspath(sys.argv[1])

def exercise(home, width):
    root = home/'repo'
    root.mkdir()
    env = dict(HOME=str(home), XDG_RUNTIME_DIR=str(home), XDG_STATE_HOME=str(home/'state'), XDG_CONFIG_HOME=str(home/'config'), XDG_DATA_HOME=str(home/'data'), XDG_CACHE_HOME=str(home/'cache'), TERM='xterm-256color', PATH=os.environ['PATH'], GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', KOYORI_HARNESS='fake')
    def git(*args, cwd=root):
        return subprocess.check_output(['git',*args],cwd=cwd,env=env).decode().strip()
    git('init','-q','-b','main')
    f=root/'notes'
    f.write_text('base\n');git('add','notes');git('-c','user.name=test','-c','user.email=test@example.invalid','commit','-qm','seed')
    f.write_text('staged\n');git('add','notes');f.write_text('personal\n')
    (root/'link').symlink_to('notes');(root/'.env').write_text('excluded');(root/'.git/info/exclude').write_text('ignored\n');(root/'ignored').write_text('ignored')
    index=root/'.git/index';original=index.read_bytes()
    master,slave=os.openpty()
    fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
    def child():
        os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    def start(path=root,session='repo',extra=('--include-untracked',)):return subprocess.Popen([BIN,'--standalone','--project',str(path),'--session',session,'--checkpoints',*extra],cwd=home,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    proc=start();out=bytearray()
    def send(b):os.write(master,b)
    def wait(**expected):
        end=time.monotonic()+7;status=None
        while time.monotonic()<end:
            while select.select([master],[],[],0)[0]:out.extend(os.read(master,65536))
            assert proc.poll() is None,out[-700:]
            try:
                with socket.socket(socket.AF_UNIX) as c:
                    c.settimeout(2);c.connect(str(home/'koyori/repo.sock'));c.sendall(b'{"v":1,"id":"test","action":"status","args":{}}\n'); status=json.loads(c.makefile('rb').readline())['result']
                if expected.items()<=status.items():return status
            except (FileNotFoundError,ConnectionRefusedError,TimeoutError):pass
            time.sleep(.02)
        raise AssertionError((expected,status,out[-700:]))
    try:
        wait(mode='Insert');send(b'test\r');live=wait(running=True);f.write_text('during\n');wait(last='completed',checkpoint='ready')
        ref='refs/koyori/'+live['thread']+'/'+live['turn']
        assert git('show',ref+'/before:work/notes')=='personal'
        assert git('show',ref+'/after:work/notes')=='during'
        assert git('show',ref+'/before:index/notes')=='staged'
        assert git('show',ref+'/before:work/link')=='notes'
        assert git('ls-tree','--name-only',ref+'/before:work').splitlines()==['link','notes']
        assert index.read_bytes()==original
        print('PASS capture',width,flush=True)
        send(b'\x1b');wait(mode='Normal');out.clear();send(b' g');wait(mode='Diff');wait(mode='Diff')
        assert b'personal' in out and b'during' in out and b'staged' not in out,out[-900:]
        send(b'3');wait(scope=3);wait(scope=3);assert b'staged' in out,out[-900:]
        send(b'2');wait(scope=2);send(b'4');wait(scope=4);send(b'\x1b');wait(mode='Normal')
        send(b':projects\r');wait(mode='Projects');wait(mode='Projects');assert b'repo' in out
        assert index.read_bytes()==original
        print('PASS scopes and projects',width,flush=True)
        send(b'\x1b');wait(mode='Normal');send(b':recover\r');wait(mode='Fork');wait(mode='Fork');send(b'\r');wait(mode='Normal')
        send(b':recover\r');wait(mode='Fork');f.write_text('concurrent\n');send(b'y');wait(mode='Normal');assert f.read_text()=='concurrent\n'
        assert git('worktree','list','--porcelain').count('worktree ')==1
        f.write_text('during\n');send(b':recover\r');wait(mode='Fork');wait(mode='Fork');send(b'y');wait(mode='Projects')
        def trees():return [Path(s[9:]) for s in git('worktree','list','--porcelain').splitlines() if s.startswith('worktree ')]
        _,fork=trees();assert (fork/'notes').read_text()=='personal\n' and os.readlink(fork/'link')=='notes'
        assert git('show',':notes',cwd=fork)=='staged' and not (fork/'.env').exists()
        assert f.read_text()=='during\n' and index.read_bytes()==original
        send(b'\x1b');wait(mode='Normal');send(b':worktree\r');wait(mode='Fork');wait(mode='Fork');send(b'y');wait(mode='Projects')
        new=next(t for t in trees() if t not in (root,fork));assert (new/'notes').read_text()=='base\n' and not (new/'link').exists()
        assert index.read_bytes()==original
        print('PASS cancel, stale refusal, isolated recovery, clean worktree',width,flush=True)
        if width==160:return
        primary=slave
        master2,slave=os.openpty()
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
        other=start(session='other');assert other.wait(4)!=0
        other=start(new,'second')
        try:
            end=time.monotonic()+4
            while time.monotonic()<end and not (home/'koyori/second.sock').exists():time.sleep(.01)
            assert other.poll() is None and (home/'koyori/second.sock').exists()
        finally:other.terminate();other.wait(4);os.close(slave);os.close(master2);slave=primary
        send(b'\x1b');wait(mode='Normal');send(b' q');assert proc.wait(4)==0
        proc=start();wait(mode='Insert',checkpoint='ready');send(b'crash\r');wait(running=True);proc.kill();proc.wait()
        proc=start();wait(last='interrupted',checkpoint='incomplete',mode='Insert',draft_bytes=0);send(b'\x03\x03');assert proc.wait(4)==0
        assert index.read_bytes()==original
        print('PASS ownership, linked worktree, restart and interrupted capture')
        unborn=home/'unborn';unborn.mkdir();git('init','-q',cwd=unborn);(unborn/'file').write_text('not consented')
        proc=start(unborn,extra=());wait(mode='Insert');send(b'empty\r');s=wait(last='completed',checkpoint='ready')
        assert not (unborn/'.git/index').exists() and not git('ls-tree','-r','refs/koyori/'+s['thread']+'/'+s['turn']+'/before',cwd=unborn)
        send(b'\x1b');wait(mode='Normal');send(b' q');assert proc.wait(4)==0
        print('PASS unborn, absent index, untracked opt-out')
        git('add','-N','file',cwd=unborn);prior=(unborn/'.git/index').read_bytes()
        proc=start(unborn);wait(mode='Insert');send(b'intent\r');wait(last='blocked',checkpoint='failed');assert prior==(unborn/'.git/index').read_bytes()
        print('PASS intent-to-add refusal')
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
        os.close(master);os.close(slave)
for w in (45,160):
    with tempfile.TemporaryDirectory() as d:exercise(Path(d),w)
