"""Controlling PTY, real M1 Fake, socket metadata and persisted prompt."""
import fcntl, json, os, select, socket, sqlite3, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path


def run(home, width, enhanced):
    env = dict(HOME=str(home), XDG_RUNTIME_DIR=str(home), XDG_STATE_HOME=str(home),
               XDG_CONFIG_HOME=str(home/'cfg'), TERM='xterm-256color', KOYORI_SESSION='vim')
    # The full Vim composer is opt-in; this suite exercises it.
    (home/'cfg/koyori').mkdir(parents=True)
    (home/'cfg/koyori/config.toml').write_text('vim = true\n')
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 48, width, 0, 0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen([os.path.abspath(sys.argv[1]), '--standalone'], cwd=home, env=env,
                         stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    out = bytearray()
    def wait(**want):
        deadline = time.monotonic()+3
        last = None
        while time.monotonic()<deadline:
            while select.select([master], [], [], 0)[0]:
                out.extend(os.read(master, 65536))
            assert p.poll() is None, out[-400:]
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori/vim.sock'))
                    s.sendall(b'{"v":1,"id":"v","action":"status","args":{}}\n')
                    last = json.loads(s.makefile('rb').readline())['result']
                if want.items() <= last.items():
                    while select.select([master], [], [], 0)[0]:
                        out.extend(os.read(master, 65536))
                    return
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError):
                pass
            time.sleep(.015)
        raise AssertionError((want, last, out[-300:]))
    def keys(text, **want):
        def encode(c):
            if not enhanced:
                return c.encode()
            if c in '\x18\x12':
                return f'\x1b[{ord(c)+96};5u'.encode()
            return f'\x1b[{ord(c)};1u'.encode()
        os.write(master, b''.join(map(encode, text)))
        wait(**want)
    try:
        wait(mode='Insert', width=width)
        keys('one two three', mode='Insert', draft_bytes=13)
        keys('\x18v', mode='Edit', caret=12)
        keys('0"adw', draft_bytes=9)
        keys('.', draft_bytes=5)
        keys('u', draft_bytes=9)
        keys('\x12', draft_bytes=5)
        keys('"aP', draft_bytes=9)
        keys('d', mode='Operator')
        keys('\x1b', mode='Edit')
        keys('A!', mode='Insert', draft_bytes=10)
        # Esc leaves Insert for Normal on the prompt; Esc again goes to reading.
        keys('\x1b', mode='Edit', draft_bytes=10)
        keys('\x1b', mode='Normal', turns=0)
        keys(' v', mode='Edit')
        keys('.', draft_bytes=11)
        keys('A\r', turns=1, draft_bytes=0, running=True)
        keys('scratch\r', turns=1, draft_bytes=7)
        keys('\x18vu', mode='Edit', draft_bytes=0)
        keys('i', mode='Insert')
        with sqlite3.connect(home/'koyori/state.db') as db:
            prompts = db.execute('select prompt from turns').fetchall()
            assert prompts == [('two three!!',)], prompts
        wait(running=False)
        keys('界e\u0301', draft_bytes=6)
        payload = '\nfirst\nsecond\nthird\nfourth\nfifth\nlast'
        os.write(master, b'\x1b[200~'+payload.encode()+b'\x1b[201~')
        wait(draft_bytes=6+len(payload), draft_top=3)
        keys('\x18vgg0', mode='Edit', caret=0, draft_top=0)
        out.clear()
        keys('vl', mode='Visual', anchor=0, caret=3)
        assert b'48;5;238' in out and '界'.encode() in out, out[-500:]
        keys('\x1b', mode='Edit', anchor=None)
        keys('0Vj', mode='Visual Line', anchor=0, caret=7)
        keys('d', mode='Edit', draft_bytes=len(payload)-7)
        keys('u', draft_bytes=6+len(payload))
        keys('/third\r', mode='Edit', draft_top=1, caret=20)
        keys('G', draft_top=3)
        keys('gg', draft_top=0)
        keys('d\r', mode='Edit', turns=1)
        keys('\x18ss', turns=2, draft_bytes=0)
        with sqlite3.connect(home/'koyori/state.db') as db:
            assert ('界e\u0301'+payload,) in db.execute('select prompt from turns').fetchall()
        wait(running=False)
        keys('work\x18v0"ayiwA\x12a', mode='Insert', draft_bytes=8)
        keys('\x12\r!', turns=2, draft_bytes=9)
        keys('\x18\r?', turns=2, draft_bytes=10)
        keys('\x18v0D', draft_bytes=0)
        os.write(master, b'\x1b[200~/quit\x1b[201~')
        wait(mode='Edit', draft_bytes=5)
        keys('A\r', turns=3, draft_bytes=0)
        with sqlite3.connect(home/'koyori/state.db') as db:
            assert ('/quit',) in db.execute('select prompt from turns').fetchall()
        print('PASS composer', width, 'CSI-u' if enhanced else 'legacy')
    finally:
        if p.poll() is None:
            p.kill()
        p.wait(timeout=2)
        os.close(master)
        os.close(slave)


for width in [45, 160]:
    for enhanced in [False, True]:
        with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
            run(Path(tmp), width, enhanced)
