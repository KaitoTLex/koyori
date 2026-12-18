"""Instructions: the user's standing texts in koyori's config folder, sent
ahead of every prompt in a delimited block (orchestrators get theirs, the
agents they dispatch theirs, each with the project's additions), edited
from /instructions in $EDITOR. Offline: a fake claude that records what it
was sent.
Run: python3 -B instructions.py /abs/koyori"""
import fcntl, json, os, select, socket, sqlite3, struct, subprocess, sys, tempfile, termios, threading, time
from contextlib import contextmanager
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
CLAUDE = f'#!{sys.executable}\n' + r'''
import hashlib, json, sys
text = json.loads(input())['message']['content']
with open('calls.jsonl', 'a') as f: print(json.dumps(text), file=f)
def send(**d): print(json.dumps(d), flush=True)
a = sys.argv
native = a[a.index('--resume')+1] if '--resume' in a else 's-' + hashlib.sha1(text.encode()).hexdigest()[:12]
send(type='system', subtype='init', session_id=native, permissionMode='default')
send(type='assistant', message=dict(content=[dict(type='text', text='done ' + text.rsplit('\n', 1)[-1])]))
send(type='result', session_id=native, subtype='success', result='done ' + text.rsplit('\n', 1)[-1])
'''
# $EDITOR: appends a line, changes nothing, or fails, as $HOME/editor-mode says.
EDITOR = '''#!/bin/sh
mode=
[ -f "$HOME/editor-mode" ] && read -r mode < "$HOME/editor-mode"
case "$mode" in
  keep) exit 0 ;;
  fail) exit 1 ;;
  *) printf 'Run make test before you finish.\\n' >> "$1" ;;
esac
'''
ROSTER = '[[agents]]\nname = "lead"\nharness = "claude"\n[[agents]]\nname = "helper"\nharness = "claude"\n'


@contextmanager
def launch(home, width=160):
    root = home/'demo'
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=f"{home/'bin'}:/usr/bin:/bin", KOYORI_SESSION='demo',
               EDITOR=str(home/'bin/edit'))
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
    sock = home/'RUNTIME_DIR/koyori/demo.sock'
    def rpc(action='status', **a):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(3)
            s.connect(str(sock))
            s.sendall(json.dumps(dict(v=1, id='t', action=action, args=a)).encode()+b'\n')
            return json.loads(s.makefile('rb').readline())
    def wait(keys=b'', *texts, test=None, t=8, **want):
        if keys:
            os.write(master, keys)
        end = time.monotonic()+t
        last = None
        while time.monotonic() < end:
            assert p.poll() is None, 'koyori exited'
            try:
                last = rpc()['result']
            except (FileNotFoundError, ConnectionRefusedError, KeyError):
                time.sleep(.02)
                continue
            if all(x in screen for x in texts) and want.items() <= last.items() and (test is None or test(last)):
                return last
            time.sleep(.02)
        raise AssertionError((want, texts, last, '\n'.join(map(''.join, screen.grid))))
    try:
        wait(mode='Insert')
        yield wait, screen
        wait(b'\x1b', mode='Normal')
        os.write(master, b' q')
        assert p.wait(3) == 0
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
        stop.set()
        reader.join(2)
        os.close(master)
        os.close(slave)


def instructions(home):
    (home/'bin').mkdir()
    for name, text in (('claude', CLAUDE), ('edit', EDITOR)):
        (home/'bin'/name).write_text(text)
        (home/'bin'/name).chmod(0o700)
    (home/'demo').mkdir()
    root = (home/'demo').resolve()
    config = home/'CONFIG_HOME/koyori'
    config.mkdir(parents=True)
    (config/'config.toml').write_text(ROSTER)
    folder = config/'instructions'
    calls = root/'calls.jsonl'
    def sent():
        return [json.loads(l) for l in calls.read_text().splitlines()] if calls.exists() else []
    db = lambda: sqlite3.connect(home/'STATE_HOME/koyori/state.db')
    with launch(home) as (w, screen):
        s = w(instructions=dict(role='orchestrator', texts=[], chars=0))
        # The picker lists the four texts with what each sends now.
        s = w(b'\x18I', mode='Instructions')
        assert s['menu']['rows'] == ['Every orchestrator', 'Every dispatched agent', "This project's orchestrator", "This project's agents"], s['menu']
        w(b'', 'not set', 'This project')
        # Enter edits one in $EDITOR, starting from a template of comments.
        w(b"project's orch", test=lambda s: s['menu']['selected'] == "This project's orchestrator")
        w(b'\r', "This project's orchestrator: saved", mode='Insert')
        [own] = list(folder.glob('projects/*/orchestrator.md'))
        assert own.parent.name.startswith('demo-') and (own.parent/'path').read_text() == f'{root}\n', own
        text = own.read_text()
        assert text.startswith('<!--') and '[koyori instructions]' in text and text.endswith('-->\nRun make test before you finish.\n'), text
        print('PASS /instructions lists the four texts; $EDITOR writes one from its template, in the config folder')
        (folder/'orchestrators.md').write_text('<!-- a secret comment -->\nPlan first. Delegate independent parts.\n')
        w(b'hello\r', 'done hello', last='completed', turns=1)
        [first] = sent()
        assert first.startswith('[koyori instructions] Standing instructions from the user, set in koyori for every orchestrator and for this project.'), first
        assert '\n## For every orchestrator\nPlan first. Delegate independent parts.\n' in first, first
        assert first.endswith(f"\n## For this project's orchestrator ({root})\nRun make test before you finish.\n[end of instructions]\n\nhello"), first
        assert 'secret comment' not in first
        [(prompt, answer)] = db().execute('select prompt,answer from turns').fetchall()
        assert prompt == 'hello' and '(instructions for every orchestrator and this project went ahead of this prompt)' in answer, answer
        w(b'', 'instructions for every orchestrator and this project went ahead', '✎ instructions shared + project')
        assert 'Plan first' not in screen
        s = w(test=lambda s: [t['text'] for t in s['instructions']['texts']] == ['orchestrators', 'project'])
        assert s['instructions']['chars'] == len('Plan first. Delegate independent parts.') + len('Run make test before you finish.'), s['instructions']
        print('PASS the block goes ahead of the prompt; the turn keeps the prompt and a note; status and the right pane name the texts')
        w(b'again\r', 'done again', last='completed', turns=2)
        assert sent()[1].startswith('[koyori instructions]') and sent()[1].endswith('[end of instructions]\n\nagain')
        (folder/'orchestrators.md').write_text('Answer in French.\n')
        w(b'third\r', 'done third', last='completed', turns=3)
        assert 'Answer in French.' in sent()[2] and 'Plan first' not in sent()[2]
        print('PASS every prompt carries the block, read again each time')
        # Dispatched agents get theirs, ahead of their task, not the orchestrators'.
        (folder/'agents.md').write_text('<!-- for subagents -->\nReport what you changed.\n')
        w(b'@helper count to three\r', test=lambda s: [b['job'] for b in s['background']] == ['done'], t=12)
        [task] = [c for c in sent() if c.endswith('count to three')]
        assert task.startswith('[koyori instructions] Standing instructions from the user, set in koyori for every dispatched agent.'), task
        assert '\n## For every dispatched agent\nReport what you changed.\n[end of instructions]\n\n[koyori subagent of thread #1]' in task, task
        assert 'French' not in task and 'make test' not in task
        print('PASS a subagent gets the agents text ahead of its brief and task, not the orchestrators\'')
        # An edit that changes nothing writes nothing; a failed editor keeps the file.
        (home/'editor-mode').write_text('keep')
        w(b'\x18I', mode='Instructions')
        w(b"project's agents", test=lambda s: s['menu']['selected'] == "This project's agents")
        w(b'\r', "This project's agents: unchanged", mode='Insert')
        assert not list(folder.glob('projects/*/agents.md'))
        (home/'editor-mode').write_text('fail')
        w(b'\x18I', mode='Instructions')
        w(b'dispatched', test=lambda s: s['menu']['selected'] == 'Every dispatched agent')
        w(b'\r', mode='Insert', test=lambda s: s['notice'].endswith('exited with exit status: 1; instructions unchanged'))
        assert (folder/'agents.md').read_text() == '<!-- for subagents -->\nReport what you changed.\n'
        print('PASS an unchanged edit writes nothing; a failed editor leaves the text alone')
        # Only comments: nothing is sent from that file.
        (folder/'orchestrators.md').write_text('<!-- nothing yet -->\n\n')
        w(test=lambda s: [t['text'] for t in s['instructions']['texts']] == ['project'])
        w(b'fourth\r', 'done fourth', last='completed', turns=4)
        assert sent()[-1].startswith("[koyori instructions] Standing instructions from the user, set in koyori for this project's orchestrator.") and '## For every orchestrator' not in sent()[-1]
        print('PASS a file with nothing but comments sends nothing')
        # instructions_dir moves the folder, from any config layer.
        other = home/'elsewhere'
        other.mkdir()
        (other/'orchestrators.md').write_text('From elsewhere.\n')
        g = w()['generation']
        (config/'override.toml').write_text(f'instructions_dir = "{other}"\n')
        s = w(test=lambda s: s['generation'] > g and [t['text'] for t in s['instructions']['texts']] == ['orchestrators'])
        assert s['instructions']['texts'][0]['path'] == str(other/'orchestrators.md'), s['instructions']
        print('PASS instructions_dir moves the folder')


with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as d:
    instructions(Path(d))
