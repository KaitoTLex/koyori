"""The background service: `koyori` in any folder is a window onto one
process per user, as opencode's TUIs share its service. Windows in two repos
reach each other's sessions, quitting a window leaves work running, windows
on one session keep their own views, the window's terminal runs $EDITOR, and
`koyori service` restarts and stops it. Offline: a fake claude.
Run: python3 -B service.py /abs/koyori"""
import fcntl, json, os, select, struct, subprocess, sys, tempfile, termios, threading, time
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
# Prompts starting with "slow" run until a "<prompt>.go" file appears.
CLAUDE = f'#!{sys.executable}\n' + r'''
import json, os, sys, time
from pathlib import Path
text = json.loads(input())['message']['content']
def send(**d): print(json.dumps(d), flush=True)
a = sys.argv
native = a[a.index('--resume')+1] if '--resume' in a else 's-' + text.replace(' ', '-')
send(type='system', subtype='init', session_id=native, permissionMode='default')
while text.startswith('slow') and not Path(text + '.go').exists(): time.sleep(.02)
send(type='assistant', message=dict(content=[dict(type='text', text='done ' + text)]))
send(type='result', session_id=native, subtype='success', result='ok')
'''
# $EDITOR for Ctrl-X e: replaces the prompt file.
EDITOR = '#!/bin/sh\nprintf "from the editor" > "$1"\n'
# A window asks a terminal known to answer for its colors (src/probe.rs).
QUERY = b'\x1b]11;?\x1b\\\x1b]10;?\x1b\\\x1b[c'
SHIGURE = b'\x1b]11;rgb:1d1d/1a1a/1b1b\x1b\\\x1b]10;rgb:dbdb/d1d1/caca\x1b\\\x1b[?62;52c'


class Window:
    """One `koyori` in a PTY: a client of the service. `answer` is what its
    terminal replies when asked for its colors."""
    def __init__(self, home, env, folder, width=150, args=(), answer=None):
        self.home, self.env, self.folder, self.answer = home, env, folder, answer
        self.master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 40, width, 0, 0))
        def child():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        self.p = subprocess.Popen([BIN, '--trust-workspace', '--harness', 'claude', *args], cwd=folder,
                                  env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
        os.close(slave)
        self.screen = Screen(40, width)
        self.out = bytearray()
        threading.Thread(target=self.drain, daemon=True).start()

    def drain(self):
        while True:
            if select.select([self.master], [], [], .05)[0]:
                try:
                    b = os.read(self.master, 65536)
                except OSError:
                    return
                if not b:
                    return
                self.out.extend(b)
                self.screen.feed(b)
                if self.answer and QUERY in self.out:
                    os.write(self.master, self.answer)
                    self.answer = None

    def keys(self, data):
        os.write(self.master, data)

    def text(self):
        return '\n'.join(map(''.join, self.screen.grid))

    def see(self, *texts, gone=(), keys=b'', t=8):
        if keys:
            self.keys(keys)
        end = time.monotonic() + t
        while time.monotonic() < end:
            if all(x in self.screen for x in texts) and not any(x in self.screen for x in gone):
                return
            time.sleep(.02)
        raise AssertionError((texts, gone, self.text()))

    def done(self, t=5):
        code = self.p.wait(t)
        time.sleep(.1)
        return code, bytes(self.out).decode(errors='replace')


def cli(env, *args, cwd=None):
    r = subprocess.run([BIN, *args], env=env, cwd=cwd, capture_output=True, timeout=15,
                       stdin=subprocess.DEVNULL)
    return r.returncode, r.stdout.decode(), r.stderr.decode()


def status(env, session):
    code, out, _ = cli(env, '--session', session, 'status')
    return json.loads(out) if code == 0 else None


def until(test, what, t=8):
    end = time.monotonic() + t
    last = None
    while time.monotonic() < end:
        last = test()
        if last:
            return last
        time.sleep(.05)
    raise AssertionError((what, last))


def service(home):
    (home/'bin').mkdir()
    (home/'bin/claude').write_text(CLAUDE)
    (home/'bin/claude').chmod(0o755)
    (home/'bin/edit').write_text(EDITOR)
    (home/'bin/edit').chmod(0o755)
    alpha, beta = home/'alpha', home/'beta'
    alpha.mkdir()
    beta.mkdir()
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=f"{home/'bin'}:/usr/bin:/bin",
               EDITOR=str(home/'bin/edit'))
    for name in ('CONFIG_HOME', 'STATE_HOME', 'RUNTIME_DIR', 'CACHE_HOME', 'DATA_HOME'):
        (home/name).mkdir(mode=0o700)
        env['XDG_'+name] = str(home/name)
    windows = []
    try:
        a = Window(home, env, alpha)
        windows.append(a)
        a.see('Ask anything')
        s = until(lambda: json.loads(cli(env, 'service', 'status')[1]), 'service status')
        assert s['running'] and s['windows'] == 1 and [x['session'] for x in s['sessions']] == ['alpha'], s
        assert s['pid'] != a.p.pid, s
        print('PASS koyori starts the background service and attaches to it')

        b = Window(home, env, beta)
        windows.append(b)
        b.see('Ask anything')
        s = json.loads(cli(env, 'service', 'status')[1])
        assert s['windows'] == 2 and sorted(x['session'] for x in s['sessions']) == ['alpha', 'beta'], s
        listed = json.loads(cli(env, 'ls')[1])
        assert sorted(x['session'] for x in listed) == ['alpha', 'beta'] and len({x['instance'] for x in listed}) == 1, listed
        assert status(env, 'alpha')['service'] is True
        print('PASS a window in another repo joins the same service; ls sees both sessions')

        # A window in a terminal that tells its colors (kitty with Shigure's)
        # gets its panels placed from them; the service draws the others with
        # their own.
        c = Window(home, dict(env, TERM='xterm-kitty'), beta, answer=SHIGURE)
        windows.append(c)
        c.see('Ask anything')
        until(lambda: b'48;2;66;65;65' in c.out, 'the prompt a step from the told background')
        b.see('Ask anything', keys=b'x\x7f')
        assert c.out.count(QUERY) == 1 and QUERY not in b.out, (c.out[-300:], b.out[-300:])
        assert b'48;5;237' in b.out and b'48;2;66;65;65' not in b.out, b.out[-600:]
        c.keys(b'\x1b')
        time.sleep(.3)
        c.keys(b' q')
        assert c.done()[0] == 0
        windows.remove(c)
        print('PASS a window asks its terminal for its colors; each window is drawn with its own')

        # Quitting a window never stops work: no question, the turn goes on.
        a.see('slow one', keys=b'slow one\r')
        until(lambda: (status(env, 'alpha') or {}).get('running'), 'alpha running')
        a.keys(b'\x1b')
        time.sleep(.3)
        a.keys(b' q')
        code, out = a.done()
        assert code == 0 and 'Continue  koyori --session alpha' in out and 'keeps working in the background' in out, out
        windows.remove(a)
        s = json.loads(cli(env, 'service', 'status')[1])
        alpha_row = next(x for x in s['sessions'] if x['session'] == 'alpha')
        assert alpha_row['running'] == 1 and alpha_row['windows'] == 0 and s['turns'] == 1, s
        print('PASS quitting a window detaches it; its turn keeps running in the service')

        # From beta's window every repo is in one place: /sessions has alpha open
        # here, and the left pane lists alpha's running thread under its project.
        b.see('the one you leave keeps running', keys=b'\x18S')
        b.see('alpha', keys=b'alpha')
        assert 'in another koyori' not in b.screen, b.text()
        b.see('alpha #1 slow', keys=b'\x1b')
        rows = [l for l in b.text().splitlines() if 'alpha #1 slow' in l]
        assert rows and 'beta' in b.screen, b.text()
        print('PASS another repo\'s session is open here and its threads show in the left pane')
        # Enter on alpha's row takes the window there, live.
        b.keys(b'\x18h')
        time.sleep(.3)
        b.see('slow one', 'Session alpha', keys=b'j\r')
        (alpha/'slow one.go').touch()
        b.see('done slow one')
        assert status(env, 'alpha')['last'] == 'completed'
        print('PASS one window reaches the other repo\'s session and watches its turn finish')

        # A second window on alpha keeps its own prompt and thread.
        a = Window(home, env, alpha)
        windows.append(a)
        a.see('done slow one')
        a.see('draft from a', keys=b'draft from a')
        b.keys(b'x')
        b.see('done slow one')
        time.sleep(.3)
        assert 'draft from a' not in b.screen, b.text()
        b.see('Ask anything', gone=('done slow one',), keys=b'\x15\x18n')
        a.see('done slow one', 'draft from a')
        print('PASS two windows on one session keep their own draft and thread')

        # The window's own terminal runs $EDITOR on its prompt.
        a.keys(b'\x15')
        a.see('from the editor', keys=b'\x18e')
        b.keys(b'y')
        time.sleep(.3)
        assert 'from the editor' not in b.screen, b.text()
        print('PASS $EDITOR runs in the window\'s terminal and returns to its prompt')

        # A restart reconnects both windows to their sessions.
        code, out, err = cli(env, 'service', 'restart', '--yes')
        assert code == 0 and json.loads(out)['running'], (out, err)
        a.see('done slow one', t=20)
        s = until(lambda: (lambda s: s if s.get('windows') == 2 else None)(json.loads(cli(env, 'service', 'status')[1])),
                  'windows back', t=20)
        assert sorted(x['session'] for x in s['sessions'] if x['windows']) == ['alpha'], s
        a.see('reconnected', keys=b'\x15reconnected')
        print('PASS a restart brings the windows back to their sessions')

        # Stopping asks first while turns run, then ends every window.
        b.see('slow two', keys=b'slow two\r')
        until(lambda: json.loads(cli(env, 'service', 'status')[1])['turns'] == 1, 'turn running')
        code, out, err = cli(env, 'service', 'stop')
        assert code == 4 and '1 turns are running' in err, (code, out, err)
        code, out, err = cli(env, 'service', 'stop', '--yes')
        assert code == 0 and json.loads(out) == {'running': False}, (out, err)
        for w in (a, b):
            code, out = w.done()
            assert code == 0 and 'koyori service stopped' in out, out
        windows.clear()
        print('PASS koyori service stop asks while turns run, then ends the windows')
    finally:
        cli(env, 'service', 'stop', '--yes')
        for w in windows:
            if w.p.poll() is None:
                w.p.kill()
                w.p.wait()


with tempfile.TemporaryDirectory() as d:
    service(Path(d))
