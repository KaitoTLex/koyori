"""Optional real tmux smoke, isolated server with no user config."""
import os, subprocess as sp, tempfile, shutil, sys, time, json
from pathlib import Path

binary=os.path.abspath(sys.argv[1])
tmux=shutil.which('tmux')
assert tmux, 'tmux required for this optional suite'
with tempfile.TemporaryDirectory() as root:
    env=dict(HOME=root,XDG_RUNTIME_DIR=root,PATH=os.environ['PATH'],TERM='xterm',SHELL=shutil.which('bash'),KOYORI_HARNESS='fake')
    def run(*args,check=True):
        return sp.run(args,cwd=root,env=env,timeout=5,check=check,capture_output=True,text=True)
    def mux(*args,check=True):
        return run(tmux,'-f','/dev/null','-S',root+'/test.sock',*args,check=check)
    def wait(**expected):
        until=time.monotonic()+5
        last=None
        while time.monotonic()<until:
            r=run(binary,'status','--session','mux',check=False)
            if not r.returncode:
                last=json.loads(r.stdout)
                if expected.items()<=last.items():return
            time.sleep(.03)
        raise AssertionError((expected,last,mux('capture-pane','-p',check=False)))
    try:
        mux('new-session','-d','-x','45','-y','22',binary,'--standalone','--session','mux')
        wait(width=45,multiplexers=['tmux'],mode='Insert',route='fake')
        mux('send-keys','Escape');wait(mode='Normal')
        mux('send-keys','-l',' a');wait(mode='Activity')
        assert 'Catch-up' in mux('capture-pane','-p').stdout
        mux('send-keys','Escape');wait(mode='Normal')
        mux('resize-window','-x','160','-y','48');wait(width=160)
        mux('send-keys','-l',' q')
        until=time.monotonic()+4
        while time.monotonic()<until and Path(root,'koyori/mux.sock').exists():time.sleep(.03)
        assert not Path(root,'koyori/mux.sock').exists()
        print('PASS',run(tmux,'-V').stdout.strip(),'private server 45 Catch-up -> 160 exit')
    finally:
        mux('kill-server',check=False)
