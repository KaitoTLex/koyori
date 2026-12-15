"""Sessions: the /sessions list, switching live, sessions open side by side in
one koyori (in the same project too), each answering on its own socket and
running in the background. Offline: a fake claude.
Run: python3 -B sessions.py /abs/koyori"""
import fcntl, json, os, select, socket, struct, subprocess, sys, tempfile, termios, threading, time
from contextlib import contextmanager
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
# Prompts starting with "slow" run until a "<prompt>.go" file appears.
CLAUDE = f'#!{sys.executable}\n' + r'''
import json, os, sys, time
from pathlib import Path
text = json.loads(input())['message']['content']
with open('calls', 'a') as f: print(os.environ.get('KOYORI_SESSION'), text, file=f)
def send(**d): print(json.dumps(d), flush=True)
a = sys.argv
native = a[a.index('--resume')+1] if '--resume' in a else 's-' + text.replace(' ', '-')
send(type='system', subtype='init', session_id=native, permissionMode='default')
while text.startswith('slow') and not Path(text + '.go').exists(): time.sleep(.02)
send(type='assistant', message=dict(content=[dict(type='text', text='done ' + text)]))
send(type='result', session_id=native, subtype='success', result='ok')
'''


class Koyori:
    def __init__(self, home, session, master, p, screen, env):
        self.home, self.session, self.master, self.p, self.screen, self.env = home, session, master, p, screen, env

    def keys(self, data):
        os.write(self.master, data)

    def rpc(self, session=None, action='status', **a):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(3)
            s.connect(str(self.home/'RUNTIME_DIR/koyori'/f'{session or self.session}.sock'))
            s.sendall(json.dumps(dict(v=1, id='t', action=action, args=a)).encode()+b'\n')
            return json.loads(s.makefile('rb').readline())

    def wait(self, keys=b'', *texts, at=None, test=None, t=6, **want):
        """Send keys, then wait until session `at` (default: this launch's)
        reports `want` and the screen shows `texts`."""
        if keys:
            self.keys(keys)
        end = time.monotonic()+t
        last = None
        while time.monotonic() < end:
            assert self.p.poll() is None, 'koyori exited'
            try:
                last = self.rpc(at)['result']
            except (FileNotFoundError, ConnectionRefusedError, KeyError):
                time.sleep(.02)
                continue
            if all(x in self.screen for x in texts) and want.items() <= last.items() and (test is None or test(last)):
                return last
            time.sleep(.02)
        raise AssertionError((want, texts, last, '\n'.join(map(''.join, self.screen.grid))))

    def quit(self, at=None):
        self.wait(b'\x1b', at=at, mode='Normal')
        self.keys(b' q')
        assert self.p.wait(3) == 0


@contextmanager
def launch(home, session, project='demo', width=160):
    root = home/project
    root.mkdir(exist_ok=True)
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=str(home/'bin'), KOYORI_SESSION=session)
    for name in ('CONFIG_HOME', 'STATE_HOME', 'RUNTIME_DIR', 'CACHE_HOME', 'DATA_HOME'):
        (home/name).mkdir(mode=0o700, exist_ok=True)
        env['XDG_'+name] = str(home/name)
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 48, width, 0, 0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen([BIN, '--standalone', '--trust-workspace', '--harness', 'claude'], cwd=root, env=env,
                         stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    screen = Screen(48, width)
    stop = threading.Event()
    def drain():
        while not stop.is_set():
            if select.select([master], [], [], 0.05)[0]:
                try:
                    screen.feed(os.read(master, 65536))
                except OSError:
                    return
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    k = Koyori(home, session, master, p, screen, env)
    try:
        k.wait(mode='Insert')
        yield k
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
        stop.set()
        reader.join(2)
        os.close(master)
        os.close(slave)


def sessions(home):
    (home/'bin').mkdir()
    (home/'bin/claude').write_text(CLAUDE)
    (home/'bin/claude').chmod(0o755)
    root = home/'demo'
    with launch(home, 'one') as k:
        k.wait(b'slow one\r', running=True)
        # Ctrl-X S lists the sessions; a new name is offered, and Enter switches to it live.
        k.wait(b'\x18S', 'the one you leave keeps running', mode='Sessions', test=lambda s: s['menu']['rows'] == ['one'])
        k.wait(b'two', test=lambda s: s['menu']['rows'] == ['New session two'])
        s = k.wait(b'\r', 'Session two', at='two', session='two', turns=0, mode='Insert')
        assert s['sessions'] == ['two', 'one'] and s['project'] == str(root), s
        print('PASS a new session opens live from the list, in the same project')
        # one keeps running behind two and answers on its own socket.
        o = k.rpc('one')['result']
        assert o['session'] == 'one' and o['running'] and o['sessions'] == ['two', 'one'], o
        k.wait(b'', '1 working in one', at='two')
        out = subprocess.run([BIN, 'ls'], env=k.env, capture_output=True, timeout=5)
        listed = json.loads(out.stdout)
        assert sorted(x['session'] for x in listed) == ['one', 'two'] and len({x['instance'] for x in listed}) == 1, listed
        k.wait(b'quick two\r', at='two', last='completed', turns=1)
        (root/'slow one.go').touch()
        k.wait(b'', 'one #1 completed', at='two')
        assert k.rpc('one')['result']['last'] == 'completed'
        calls = (root/'calls').read_text().splitlines()
        assert calls == ['one slow one', 'two quick two'], calls
        print('PASS the session left behind keeps running and finishes; each agent gets its own KOYORI_SESSION')
        # The list has the session on screen first, then one, open.
        k.wait(b'\x18S', 'open', at='two', mode='Sessions', test=lambda s: s['menu']['rows'] == ['two', 'one'])
        k.wait(b'one', at='two', test=lambda s: s['menu']['selected'] == 'one')
        k.wait(b'\x1b', at='two', mode='Insert')
        # one's finished turn is in the project's inbox, named; Enter on it goes there.
        k.wait(b'\x18h', 'finished · one #1', at='two', mode='Normal')
        s = k.wait(b'\r', 'Session one', at='one', session='one', turns=1)
        assert s['sessions'] == ['one', 'two'], s
        print('PASS another session\'s finished turn is in the inbox; Enter there switches back as it was')
        # A session another koyori holds is marked, and switching to it is refused.
        with launch(home, 'three', project='other') as other:
            k.wait(b'\x18S', 'in another koyori', at='one', mode='Sessions')
            k.wait(b'three\r', 'three is open in another koyori', at='one', session='one', mode='Insert')
            other.quit()
        print('PASS a session open in another koyori is marked and not taken')
        # Quitting asks while another session works, and counts it.
        k.wait(b'\x18S', mode='Sessions', at='one')
        k.wait(b'two\r', at='two', session='two', mode='Insert')
        k.wait(b'slow two\r', at='two', running=True)
        k.wait(b'\x18S', mode='Sessions', at='two')
        k.wait(b'one\r', at='one', session='one', mode='Insert')
        k.wait(b'\x1b', at='one', mode='Normal')
        k.wait(b' q', 'That includes 1 other open session', 'Stops 1 running turns', at='one', mode='Confirm')
        k.wait(b'n', at='one', mode='Normal')
        (root/'slow two.go').touch()
        k.wait(at='two', last='completed', turns=2)
        k.quit(at='one')
        print('PASS quitting counts the other sessions\' running turns')
    # Reopened, a session brings back its threads, and the list has every session.
    with launch(home, 'two') as k:
        k.wait(session='two', turns=2)
        k.wait(b'\x18S', mode='Sessions', test=lambda s: s['menu']['rows'][0] == 'two' and set(s['menu']['rows']) == {'one', 'two', 'three'})
        print('PASS a reopened session has its turns; the list keeps every session')
        # three's thread 1 is in another project: it opens there, and files and the shell follow.
        k.wait(b'three\r', 'Session three', at='three', session='three', project=str(home/'other'))
        assert os.readlink(f'/proc/{k.p.pid}/cwd') == str(home/'other')
        k.quit(at='three')
    print('PASS a session opens in its own project, and the working directory follows')


with tempfile.TemporaryDirectory() as d:
    sessions(Path(d))
