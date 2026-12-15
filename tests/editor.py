"""Real child, private editor capability; no parent commands."""
import os, json, socket, time, tempfile, termios, fcntl, subprocess, sys
from pathlib import Path

with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    master, slave = os.openpty()
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    token = 'ab'*32
    p = subprocess.Popen([sys.argv[1], '--standalone', '--session','test'], stdin=slave,stdout=slave,stderr=slave,
        cwd=d, preexec_fn=child, env=dict(HOME=d,XDG_RUNTIME_DIR=d,NVIM='fixture',KOYORI_EDITOR_TOKEN=token,TERM='xterm'))
    def rpc(action, **args):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(2)
            s.connect(d+'/koyori/test.sock')
            s.sendall(json.dumps(dict(v=1,id='test',action=action,args=args)).encode()+b'\n')
            return json.loads(s.makefile('rb').readline())
    try:
        for _ in range(150):
            if (root/'koyori/test.sock').exists(): break
            time.sleep(.02)
        h = rpc('hello',versions=[1])['result']
        assert 'editor-v1' in h['features'], h
        def op(kind, **kw):
            scope=dict(instance=h['instance'],editor=token)
            return rpc('editor',**(scope|dict(bridge=dict(op=kind,**kw))))
        assert not op('poll')['ok']
        assert not op('attach',version=2,migrated=True)['ok']
        assert op('attach',version=1,migrated=True)['ok']
        for wrong in [dict(editor='cd'*32),dict(instance='x')]:
            assert not rpc('editor', **(dict(instance=h['instance'],editor=token,bridge=dict(op='poll'))|wrong))['ok']
        thread=rpc('status')['result']['thread']
        for kind in ('send','approve','shell','ex','quit'):
            assert not op(kind)['ok']
        assert not op('insert',thread='bad',text='oops')['ok']
        assert op('insert',thread=thread,text='/quit\n:send')['ok']
        s=rpc('status')['result']
        assert s['draft_bytes']==11 and s['turns']==0,s
        def event(keys):
            os.write(master,keys)
            for _ in range(50):
                e=op('poll')['result'].get('event')
                if e: return e
                time.sleep(.01)
            raise AssertionError(keys)
        # With $NVIM koyori keeps to Vim's keys: Esc to Normal on the prompt,
        # then Space e (Ctrl-X is Vim's in Insert). Separate writes, so Esc
        # and Space never arrive as Alt-Space.
        def edit_in_parent():
            os.write(master,b'\x1b');time.sleep(.08)
            return event(b' e')
        e=edit_in_parent()
        assert e['text']=='/quit\n:send'
        assert not op('save',id='bogus',text='oops')['ok']
        os.write(master,b'ax');time.sleep(.08)
        assert not op('save',id=e['id'],text='oops')['ok']
        e=edit_in_parent()
        assert op('save',id=e['id'],text='edited')['ok']
        assert not op('save',id=e['id'],text='replay')['ok']
        assert rpc('status')['result']['draft_bytes']==6
        e=edit_in_parent()
        os.write(master,b'ax\x7f')
        time.sleep(.12)
        assert rpc('status')['result']['draft_bytes']==6
        assert not op('save',id=e['id'],text='obsolete')['ok']
        os.write(master,b'\x1b');time.sleep(.08)
        assert event(b' slop')['kind']=='hide'
        (root/'foo').write_text('first\nsecond\n')
        (root/'link').symlink_to('foo')
        for path in ('link','../foo','/foo','.env','foo|q'):
            os.write(master,b':open '+path.encode()+b':1\r');time.sleep(.08)
            assert not op('poll')['result'].get('event')
        e=event(b':open foo:2\r')
        assert e['path']=='foo' and e['line']==2
        print('PASS handshake, scope, literal draft only, stale edit, hide, paths')
    finally:
        p.terminate(); p.wait(timeout=3)
