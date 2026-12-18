"""The overseers board: every project's orchestrator across the koyori
service in one view (Ctrl-X O), prompted without moving the window, one or
several at once, a prompt for a busy one waiting and going out when its turn
ends; jump, review, stop, a folder opened as a new session and a recent
session reopened. The same from a script: `koyori overseers`, the opt-in
`action prompt` with receipts and `action answer`. Offline: a fake claude.
Run: python3 -B overseers.py /abs/koyori"""
import fcntl, json, os, select, struct, subprocess, sys, tempfile, termios, threading, time
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
# "slow X" runs until "slow-X.go" appears in its folder; "ask" asks to edit first.
CLAUDE = f'#!{sys.executable}\n' + r'''
import hashlib, json, sys, time
from pathlib import Path
text = json.loads(input())['message']['content']
with open('calls', 'a') as f: print(json.dumps(text), file=f)
def send(**d): print(json.dumps(d), flush=True)
a = sys.argv
native = a[a.index('--resume')+1] if '--resume' in a else 's-' + hashlib.sha1(text.encode()).hexdigest()[:12]
send(type='system', subtype='init', session_id=native, permissionMode='default')
if text.startswith('ask'):
    send(type='control_request', request_id='r1', request=dict(subtype='can_use_tool', tool_name='Edit', input={'file_path': 'x.rs'}, tool_use_id='t1'))
    input()
while text.startswith('slow') and not Path(text.replace(' ', '-') + '.go').exists(): time.sleep(.02)
send(type='assistant', message=dict(content=[dict(type='text', text='done ' + text)]))
send(type='result', session_id=native, subtype='success', result='done ' + text)
'''


class Window:
    """One `koyori` in a PTY: a window onto the service."""
    def __init__(self, env, folder, width=160, args=()):
        self.master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 44, width, 0, 0))
        def child():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        self.p = subprocess.Popen([BIN, '--trust-workspace', '--harness', 'claude', *args], cwd=folder,
                                  env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
        os.close(slave)
        self.screen = Screen(44, width)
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
                self.screen.feed(b)

    def keys(self, data):
        os.write(self.master, data)

    def text(self):
        return '\n'.join(map(''.join, self.screen.grid))

    def see(self, *texts, keys=b'', t=8):
        if keys:
            self.keys(keys)
        end = time.monotonic() + t
        while time.monotonic() < end:
            if all(x in self.screen for x in texts):
                return
            time.sleep(.02)
        raise AssertionError((texts, self.text()))


def cli(env, *args):
    r = subprocess.run([BIN, *args], env=env, capture_output=True, timeout=15, stdin=subprocess.DEVNULL)
    return r.returncode, r.stdout.decode(), r.stderr.decode()


def status(env, session):
    code, out, _ = cli(env, '--session', session, 'status')
    return json.loads(out) if code == 0 else {}


def until(test, what, t=10):
    end = time.monotonic() + t
    last = None
    while time.monotonic() < end:
        last = test()
        if last:
            return last
        time.sleep(.05)
    raise AssertionError((what, last))


def board(env, session):
    return status(env, session).get('overseers') or {}


def calls(folder):
    p = folder/'calls'
    return [json.loads(l) for l in p.read_text().splitlines()] if p.exists() else []


def overseers(home):
    (home/'bin').mkdir()
    (home/'bin/claude').write_text(CLAUDE)
    (home/'bin/claude').chmod(0o755)
    for f in ('alpha', 'beta', 'gamma'):
        (home/f).mkdir()
    alpha, beta, gamma = (home/'alpha').resolve(), (home/'beta').resolve(), (home/'gamma').resolve()
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=f"{home/'bin'}:/usr/bin:/bin")
    for name in ('CONFIG_HOME', 'STATE_HOME', 'RUNTIME_DIR', 'CACHE_HOME', 'DATA_HOME'):
        (home/name).mkdir(mode=0o700)
        env['XDG_'+name] = str(home/name)
    config = home/'CONFIG_HOME/koyori/config.toml'
    config.parent.mkdir(parents=True)
    # The fixture is Claude Code: sessions the board opens would otherwise
    # get the boot order's first, Direct.
    config.write_text('harness = "claude"\n')
    windows = []
    try:
        a = Window(env, alpha)
        windows.append(a)
        a.see('Ask anything')
        a.see('Overseers · 1 project', 'alpha #1', keys=b'\x18O')
        b = until(lambda: board(env, 'alpha'), 'board open')
        assert status(env, 'alpha')['mode'] == 'Overseers' and b['rows'] == ['alpha #1'] and b['stage'] == 'list', b
        print('PASS Ctrl-X O opens the board on this session\'s orchestrator')

        # n opens a folder as a new session with its orchestrator.
        a.keys(b'n')
        until(lambda: board(env, 'alpha').get('stage') == 'open', 'folder picker')
        a.see('Open a folder', 'alpha/', 'beta/')
        a.keys(b'\x15' + f'{beta}/'.encode())
        until(lambda: board(env, 'alpha').get('path') == f'{beta}/', 'typed path')
        a.keys(b'\r')
        b = until(lambda: (lambda b: b if b.get('rows') == ['alpha #1', 'beta #1'] else None)(board(env, 'alpha')), 'beta opened')
        assert b['selected'] == 'beta #1' and 'Opened beta' in b['notice'], b
        s = json.loads(cli(env, 'service', 'status')[1])
        assert sorted(x['session'] for x in s['sessions']) == ['alpha', 'beta'], s
        a.see('not trusted')
        print('PASS n opens a folder as a new session; its row shows and is selected')

        # Writing to it asks to trust the folder first, then sends.
        a.keys(b'i')
        until(lambda: board(env, 'alpha').get('stage') == 'write', 'writing')
        a.keys(b'slow beta')
        until(lambda: board(env, 'alpha').get('draft_bytes') == 9, 'typed')
        a.see('Trust this folder and send?', keys=b'\r')
        a.keys(b'y')
        until(lambda: status(env, 'beta').get('running'), 'beta working')
        assert str(beta) in (home/'STATE_HOME/koyori/trusted').read_text().splitlines()
        a.see('Sent to beta #1', 'working')
        print('PASS a folder not trusted yet is asked about once, then the prompt goes to its orchestrator')

        # While it works the next prompt waits, and goes out by itself after.
        a.keys(b'iafter beta\r')
        until(lambda: status(env, 'beta').get('waiting') == 1, 'waiting')
        a.see('waits for the turn in beta #1', '1 waiting')
        (beta/'slow-beta.go').touch()
        until(lambda: (lambda s: s.get('turns') == 2 and s.get('last') == 'completed' and s.get('waiting') == 0)(status(env, 'beta')), 'drained')
        assert calls(beta) == ['slow beta', 'after beta'], calls(beta)
        print('PASS a prompt for a busy orchestrator waits and goes out when its turn completes')

        # Marked rows get one prompt each.
        a.keys(b'g  ')
        until(lambda: board(env, 'alpha').get('marked') == ['alpha', 'beta'], 'marked')
        a.see('To 2 orchestrators')
        a.keys(b'iboth of you\r')
        until(lambda: status(env, 'alpha').get('last') == 'completed' and status(env, 'beta').get('turns') == 3
              and status(env, 'beta').get('last') == 'completed', 'both answered')
        assert calls(alpha) == ['both of you'] and calls(beta)[-1] == 'both of you'
        a.see('Sent to alpha #1, beta #1')
        print('PASS space marks rows; one prompt goes to every marked orchestrator')

        # A script lists them; contents only with remote_prompt.
        code, out, err = cli(env, 'overseers')
        rows = json.loads(out)
        assert code == 0 and [(r['session'], r['tab'], r['state'], r['harness']) for r in rows] == [
            ('alpha', 1, 'idle', 'claude'), ('beta', 1, 'idle', 'claude')], (out, err)
        assert rows[1]['turns'] == 3 and rows[1]['trusted'] and rows[0]['project'] == str(alpha) and 'prompt' not in rows[1], rows
        assert rows[0]['subagents'] == dict(running=0, queued=0, done=0, failed=0, stopped=0, asking=0), rows[0]
        code, out, err = cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"from a script"}', '--id', 's1')
        assert code == 4 and json.loads(err)['code'] == 'forbidden', (code, out, err)
        config.write_text('harness = "claude"\nremote_prompt = true\n')
        until(lambda: status(env, 'beta').get('remote_prompt'), 'remote_prompt on')
        print('PASS koyori overseers lists every orchestrator; prompting from a script is opt-in')

        code, out, err = cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"from a script"}', '--id', 's1')
        sent = json.loads(out)
        assert code == 0 and sent['state'] == 'sent' and sent['turn'], (code, out, err)
        assert cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"from a script"}', '--id', 's1')[1] == out
        code, _, err = cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"other"}', '--id', 's1')
        assert code == 4 and json.loads(err)['code'] == 'stale', err
        until(lambda: status(env, 'beta').get('turns') == 4 and status(env, 'beta').get('last') == 'completed', 'script turn')
        answer = json.loads(cli(env, '--session', 'beta', 'action', 'answer', '{}')[1])
        assert answer['prompt'] == 'from a script' and answer['answer'] == 'done from a script' and answer['turn'] == sent['turn'], answer
        # Busy: the next waits, with its own receipt.
        assert json.loads(cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"slow script"}', '--id', 's2')[1])['state'] == 'sent'
        until(lambda: status(env, 'beta').get('running'), 'slow script running')
        code, out, err = cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"queued script"}', '--id', 's3')
        assert code == 0 and json.loads(out)['state'] == 'queued' and json.loads(out)['waiting'] == 1, (out, err)
        assert cli(env, '--session', 'beta', 'action', 'prompt', '{"text":"queued script"}', '--id', 's3')[1] == out
        (beta/'slow-script.go').touch()
        until(lambda: status(env, 'beta').get('turns') == 6 and status(env, 'beta').get('last') == 'completed', 'drained script')
        answer = json.loads(cli(env, '--session', 'beta', 'action', 'answer', '{}')[1])
        assert answer['prompt'] == 'queued script' and answer['answer'] == 'done queued script', answer
        rows = json.loads(cli(env, 'overseers')[1])
        assert rows[1]['prompt'] == 'queued script' and rows[1]['answer'] == 'done queued script', rows[1]
        print('PASS action prompt sends or queues with receipts; action answer and the listing read the answers')

        # x stops a working orchestrator; r reviews what it asks.
        a.keys(b'*')
        until(lambda: board(env, 'alpha').get('marked') == [], 'unmarked')
        a.keys(b'gislow alpha\r')
        until(lambda: status(env, 'alpha').get('running'), 'alpha working')
        a.keys(b'x')
        until(lambda: status(env, 'alpha').get('last') == 'interrupted', 'stopped')
        a.see('Stopped alpha #1')
        a.keys(b'iask once\r')
        until(lambda: status(env, 'alpha').get('approvals') == 1, 'asks')
        a.see('needs review')
        a.keys(b'r')
        until(lambda: status(env, 'alpha').get('mode') == 'Review', 'review card')
        a.keys(b'X')
        until(lambda: status(env, 'alpha').get('mode') == 'Decision', 'decision')
        a.keys(b'y')
        until(lambda: status(env, 'alpha').get('last') == 'completed' and status(env, 'alpha').get('approvals') == 0, 'declined')
        print('PASS x stops a row\'s orchestrator; r opens its review card')

        # o takes the window to a row's thread, in its session.
        a.keys(b'\x18O')
        until(lambda: board(env, 'alpha').get('stage') == 'list', 'board again')
        a.keys(b'j')
        until(lambda: board(env, 'alpha').get('selected') == 'beta #1', 'on beta')
        a.keys(b'o')
        until(lambda: next(x['windows'] for x in json.loads(cli(env, 'service', 'status')[1])['sessions'] if x['session'] == 'beta') == 1, 'window on beta')
        a.see('done queued script')
        print('PASS o takes the window to the row\'s session and thread')

        # A session no window has open is offered as recent: writing to it
        # opens it in the service, after trusting its folder.
        g = Window(env, gamma, args=('--standalone',))
        g.see('Ask anything')
        g.keys(b'\x1b')
        time.sleep(.3)
        g.keys(b' q')
        assert g.p.wait(5) == 0
        a.keys(b'\x18O')
        b = until(lambda: (lambda b: b if b.get('recent') == ['gamma'] else None)(board(env, 'beta')), 'recent gamma')
        a.see('Recent · not open', 'gamma')
        a.keys(b'G')
        until(lambda: board(env, 'beta').get('selected') == 'gamma', 'on gamma')
        a.keys(b'ihello gamma\r')
        a.see('Trust this folder and send?')
        a.keys(b'y')
        until(lambda: status(env, 'gamma').get('last') == 'completed', 'gamma answered')
        assert calls(gamma) == ['hello gamma']
        b = until(lambda: (lambda b: b if b.get('rows') == ['beta #1', 'alpha #1', 'gamma #1'] else None)(board(env, 'beta')), 'gamma open')
        assert b['recent'] == [], b
        print('PASS a recent session is offered; writing to it opens it in the service and sends')

        # A window at 45 columns has the board too.
        n = Window(env, alpha, width=45)
        windows.append(n)
        n.see('Ask anything')
        n.see('Overseers · 3 projects', 'alpha #1', 'gamma #1', 'enter write', keys=b'\x18O')
        print('PASS the board at 45 columns')
    finally:
        cli(env, 'service', 'stop', '--yes')
        for w in windows:
            if w.p.poll() is None:
                w.p.kill()
                w.p.wait()


with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as d:
    overseers(Path(d))
