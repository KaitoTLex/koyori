"""Outer PTY. Arguments: binary, nvim, optional real toggleterm runtime."""
import os, sys, time, select, subprocess, termios, struct, fcntl, json, socket, tempfile, shutil
from pathlib import Path

def both(env,home):
    """A terminal window in the float's project joins its session in the same
    koyori service: Neovim and the terminal show the same sessions."""
    env=dict(env);env.pop('NVIM',None)
    master,slave=os.openpty()
    fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',40,150,0,0))
    def child():
        os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    term=subprocess.Popen([env['BIN']],cwd=home,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    out=bytearray()
    def service():
        r=subprocess.run([env['BIN'],'service','status'],env=env,capture_output=True,timeout=5,stdin=subprocess.DEVNULL)
        return json.loads(r.stdout)
    try:
        end=time.monotonic()+8
        while True:
            while select.select([master],[],[],0)[0]:out.extend(os.read(master,65536))
            s=service()
            shared=[x for x in s.get('sessions',[]) if x['session']==home.name]
            if shared and shared[0]['windows']==2 and b'Ask anything' in out:break
            assert time.monotonic()<end and term.poll() is None,(s,out[-600:])
            time.sleep(.05)
        assert len(s['sessions'])==1 and s['windows']==2,s
        os.write(master,b'\x1b');time.sleep(.3);os.write(master,b' q')
        assert term.wait(timeout=5)==0
        while select.select([master],[],[],.1)[0]:out.extend(os.read(master,65536))
        assert b'Continue  koyori --session '+home.name.encode() in out,out[-400:]
        assert service()['windows']==1
        print('PASS a terminal window joins the Neovim float\'s session in one koyori service')
    finally:
        if term.poll() is None:term.kill();term.wait()
        os.close(master);os.close(slave)
def run(home,width,phase=None):
    (home/'report').unlink(missing_ok=True)
    env=dict(HOME=str(home),PATH=os.environ['PATH'],TERM='xterm-256color',COLORTERM='truecolor',
        SHELL=shutil.which('bash'), ROOT=str(Path(__file__).resolve().parents[1]),BIN=os.path.abspath(sys.argv[1]))
    for var in ('CACHE_HOME','CONFIG_HOME','DATA_HOME','STATE_HOME','RUNTIME_DIR'):
        env['XDG_'+var]=str(home)
    if len(sys.argv)>3:env['TOGGLE']=sys.argv[3]
    durable=os.getenv('DRAFT_TEST')
    if durable:
        for name in ('CONFIG_HOME','STATE_HOME'):
            directory=home.parent/name
            (directory/'koyori').mkdir(mode=0o700,parents=True,exist_ok=True)
            env['XDG_'+name]=str(directory)
        (home.parent/'CONFIG_HOME/koyori/gates.toml').write_text(f'[projects."{home}"]\ndurable_drafts=true\n')
    env['PLUGIN']=str(Path(env['BIN']).parents[1]/'share/koyori/koyori.nvim') if os.getenv('PACKAGED') else env['ROOT']+'/koyori.nvim'
    env['KOYORI_CONFIG']=str(home/'launch.toml')
    # Plain launches would auto-detect a claude on PATH; named sessions must stay Fake without help.
    Path(env['KOYORI_CONFIG']).write_text(("" if phase else "harness='fake'\n")+"[gateways.lab]\nkind='messages'\nbase='http://127.0.0.1:1'\nkey={env='ABSENT'}\nmodels={exact={}}\n")
    src=home/'sample.txt';src.write_text('alpha beta\nsecond\n')
    (home/'dirty.txt').write_text('disk\n')
    (home/'other.txt').write_text('one\ntwo\n')
    if os.getenv('NAMED_CLAUDE'):
        stub=home/'.local/bin/claude';stub.parent.mkdir(parents=True,exist_ok=True)
        stub.write_text('#!/bin/sh\ntouch started\n');stub.chmod(0o700)
    master,slave=os.openpty()
    def resize(cols):fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack('HHHH',48,cols+2,0,0))
    resize(width)
    def child():
        os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
    p=subprocess.Popen([sys.argv[2],'-u','NONE','-i','NONE','-n','--cmd','set shortmess+=I','-c',"lua dofile(vim.env.ROOT..'/tests/embedded.lua')"],
        cwd=home,env=env,stdin=slave,stdout=slave,stderr=slave,preexec_fn=child)
    out=bytearray()
    def wait(keys=b'',parent=None,color=b'',timeout=5,**want):
        if keys:os.write(master,keys)
        end=time.monotonic()+timeout
        status=report={}
        while time.monotonic()<end:
            while select.select([master],[],[],0)[0]:out.extend(os.read(master,65536))
            assert p.poll() is None,out[-900:]
            try:
                report=json.loads((home/'report').read_text())
                if want:
                    with socket.socket(socket.AF_UNIX) as sock:
                        sock.settimeout(1);sock.connect(str(next((home/'koyori').glob('*.sock'))))
                        sock.sendall(b'{"v":1,"id":"test","action":"status","args":{}}\n')
                        status=json.loads(sock.makefile('rb').readline())['result']
                    if not phase:assert status['turns']==0
                if want.items()<=status.items() and (parent or {}).items()<=report.items() and color in out:return status
            except (OSError,StopIteration,json.JSONDecodeError):pass
            time.sleep(.015)
        import re
        trace=re.sub(rb'\x1b\[[?0-9; ]*[a-zA-Z]|\x1b\(B',b'',out).replace(b'\r\n',b' ')
        raise AssertionError((keys,want,parent,report,{k:status.get(k) for k in want},trace[-1300:]))
    # Inside Neovim koyori edits the prompt with Vim keys: Esc goes to Normal on
    # the prompt (Edit), Esc again to reading mode, and Ctrl-X is Vim's in Insert.
    try:
        wait(parent={'name':'sample.txt'})
        t={'mode':'t','toggle':'TOGGLE' in env,'space':''}
        n={'name':'sample.txt','mode':'n'}
        if phase:
            fresh=phase=='new'
            trusted=os.getenv('NAMED_CLAUDE')
            command=b':KoyoriNew daily\r' if fresh else b':KoyoriReopen daily\r'
            if trusted:
                command=command[:-1]+b' lab exact\r'
                wait(command,color=b'rust once');wait(b'\r',parent=n)
                assert not list((home/'koyori').glob('*.sock'))
                out.clear();wait(command,color=b'rust once')
                s=wait(b't',parent=t,session='daily',route='claude',mode='Insert',theme='editor',width=width,turns=0,draft_bytes=0)
                if not fresh:assert s['thread']==phase['thread'] and s['instance']!=phase['instance']
                wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
                os.write(master,b':qa!\r');assert p.wait(timeout=4)==0
                assert not (home/'started').exists()
                return s
            s=wait(command,parent=t,session='daily',route='fake',mode='Insert',theme='editor',width=width,
                   turns=0 if fresh else 1,running=False,draft_bytes=5 if durable and not fresh else 0,queued=0)
            if fresh:
                wait(b'first\r',turns=1,running=False,last='completed')
                if durable: wait(b'later',draft_bytes=5)
                wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal')
            else:
                assert s['thread']==phase['thread'] and s['instance']!=phase['instance']
                wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
                wait(b' oa',parent=t,turns=1,draft_bytes=12 if durable else 7)
                wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal')
            wait(b' slop',parent=n)
            os.write(master,b':qa!\r');assert p.wait(timeout=4)==0
            end=time.monotonic()+4
            while (home/'koyori/daily.sock').exists():
                assert time.monotonic()<end
                time.sleep(.02)
            return s
        if os.getenv('REVIEW'):
            command=b':KoyoriClaude lab exact\r'
            wait(command,color=b'rust once')
            wait(b'\r',parent=n)
            assert not list((home/'koyori').glob('*.sock'))
            out.clear();wait(command,color=b'rust once')
            wait(b't',parent=t,route='claude',mode='Insert',theme='editor',draft_bytes=0)
            wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
            wait(b':silent cd ..\r',parent={'cwd':str(home.parent),'mode':'n'})
            wait(b' oa',color=b'project changed')
            wait(parent=n,draft_bytes=0)
            print('PASS review cancel/accept and cwd refusal',width, t['toggle'])
            return
        wait(b' oa',parent=t,route='fake',mode='Insert',theme='editor',width=width,draft_bytes=7)
        wait(b' ',draft_bytes=8,timeout=.65)
        wait(b'slop',draft_bytes=12)
        wait(b'\x0c',parent=dict(t,parent=True),draft_bytes=12)
        wait(b'\x1b[15~',draft_bytes=12,color=b'38;2;101;67;33')
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal')
        wait(b' slop',parent=n)
        wait(b' slop',parent=t,mode='Normal',draft_bytes=12)
        wait(b'\x1c\x0e',parent={'mode':'nt'})
        wait(b'i',parent=t)
        wait(b' e',parent={'prompt':True,'mode':'n'})
        wait(b'gg0dGiupdated\x1b:w\r',parent=t,draft_bytes=7)
        wait(b'\x1b',mode='Edit');wait(b' e',parent={'prompt':True,'mode':'n'})
        wait(b':q!\r',parent=t,draft_bytes=7)
        wait(b'\x1b',mode='Normal')
        wait(b' slop',parent=n)
        wait(b'viw oa',parent=t,draft_bytes=14)
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
        wait(b'goo',parent=t,draft_bytes=25)
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
        wait(b'0goiw',parent=t,draft_bytes=31)
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
        wait(b'0viwgo',parent=t,draft_bytes=37)
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
        wait(b' oe',color=b'Insert context')
        wait(b'1\r',parent=t,draft_bytes=44)
        wait(b'\x1b',mode='Edit');wait(b'\x1b',mode='Normal');wait(b' slop',parent=n)
        wait(b'\x1b[17~',parent=t,mode='Insert')
        wait(b'\x1b',mode='Edit');wait(b' e',parent={'prompt':True,'mode':'n'})
        wait(b':call writefile(getline(1,"$"),"context")\r:q!\r',parent=t)
        ctx=(home/'context').read_text()
        for text in ('alpha beta','fixture diagnosis','fixture item','sample.txt','second'): assert text in ctx,ctx
        src.write_text('refreshed contents\n');(home/'dirty.txt').write_text('changed outside\n')
        wait(parent={'first':'refreshed contents','dirty':'unsaved','conflict':True})
        wait(b'\x1b',mode='Normal')
        wait(b':open other.txt:2\r',parent={'name':'other.txt','line':2})
        resize(160 if width==45 else 45)
        wait(b' slop',parent=t,width=160 if width==45 else 45)
        wait(b' slop',parent={'name':'other.txt','mode':'n'})
        if not os.getenv('PACKAGED'):both(env,home)
        os.write(master,b':qa!\r');p.wait(timeout=4)
        print('PASS outer PTY',width,'toggleterm 101' if 'TOGGLE' in env else 'native float')
    finally:
        if p.poll() is None:p.terminate();p.wait(timeout=4)
        os.close(master);os.close(slave)
        # The floats were windows onto the koyori service, which outlives them.
        subprocess.run([env['BIN'],'service','stop','--yes'],env=env,stdin=subprocess.DEVNULL,capture_output=True,timeout=15)
for w in (45,160):
    with tempfile.TemporaryDirectory(prefix='e') as d:
        if os.getenv('REOPEN'):
            home=Path(d)
            if os.getenv('DRAFT_TEST'):
                home=home/'work'; home.mkdir(mode=0o700)
            run(home,w,run(home,w,'new'))
            print('PASS named restart',w,'ToggleTerm 101' if len(sys.argv)>3 else 'native')
        else:run(Path(d),w)
