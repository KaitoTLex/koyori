"""Switching harnesses and models with confidence: OpenCode, DeepSeek Harness
and Claude Code installed (fakes), OpenCode picked with KOYORI_HARNESS (Direct
would lead the boot order). A model
change within a harness applies to the next turn of the same thread; a
switch the thread's CLI session can't follow opens a new thread that carries
the conversation's recent turns ahead of its first prompt. Roster agents on
OpenCode take @agent work with their model. Offline.
Run: python3 -B switch.py /abs/koyori"""
import fcntl, json, os, select, socket, struct, subprocess, sys, tempfile, termios, threading, time
from contextlib import contextmanager
from pathlib import Path
from organize import Screen

BIN = os.path.abspath(sys.argv[1])
CLAUDE = f'#!{sys.executable}\n' + r'''
import json, sys
from pathlib import Path
a = sys.argv
text = json.loads(input())['message']['content']
calls = Path('claude.calls')
n = len(calls.read_text().splitlines()) if calls.exists() else 0
native = a[a.index('--resume')+1] if '--resume' in a else f'cs-{n}'
model = a[a.index('--model')+1] if '--model' in a else None
with calls.open('a') as f: print(json.dumps(dict(text=text, model=model, resume='--resume' in a)), file=f)
def send(**d): print(json.dumps(d), flush=True)
send(type='system', subtype='init', session_id=native, permissionMode='default', model=model or 'claude-default')
said = 'claude says ' + text.strip().split('\n')[-1]
send(type='assistant', message=dict(content=[dict(type='text', text=said)]))
send(type='result', session_id=native, subtype='success', result=said, usage=dict(input_tokens=10, output_tokens=5))
'''
# OpenCode's and DeepSeek Harness's ACP servers in one: models are a config
# option, sessions remember theirs across processes, as the real ones do.
ACP = f'#!{sys.executable}\n' + r'''
import json, os, sys, traceback
from pathlib import Path
NAME = Path(sys.argv[0]).name
MODELS = dict(opencode=['anthropic/claude-sonnet-5-5', 'bifrost/anthropic/claude-sonnet-5-5', 'bifrost/openai/gpt-6.2-sol'],
              dsh=['deepseek-official/deepseek-v4-pro', 'deepseek-official/deepseek-v4-flash'])[NAME]
def send(**d): print(json.dumps(dict(jsonrpc='2.0', **d)), flush=True)
def read():
    line = sys.stdin.readline(); assert line, 'EOF'
    v = json.loads(line); assert v.pop('jsonrpc') == '2.0', v
    return v
def main():
    if sys.argv[1:] == ['models', '--standalone']:
        print('\n'.join(MODELS)); return
    assert sys.argv[1:] == (['acp'] if NAME == 'opencode' else ['--profile', 'acp']), sys.argv
    read(); send(id=0, result=dict(protocolVersion=1, agentCapabilities=dict(loadSession=True, sessionCapabilities=dict(resume={}, close={}))))
    q = read()
    store = Path(NAME + '.sessions')
    sessions = json.loads(store.read_text()) if store.exists() else {}
    if q['method'] == 'session/new':
        sid = f'{NAME}-{len(sessions) + 1}'
        sessions[sid] = MODELS[0]
    else:
        assert q['method'] == 'session/resume' and q['params']['sessionId'] in sessions, q
        sid = q['params']['sessionId']
    store.write_text(json.dumps(sessions))
    def options():
        return [dict(id='model', name='Model', category='model', type='select', currentValue=sessions[sid],
                     options=[dict(value=m, name=m.upper()) for m in MODELS])]
    send(id=q['id'], result=dict(sessionId=sid, configOptions=options()) if q['method'] == 'session/new' else dict(configOptions=options()))
    q = read()
    while q['method'] == 'session/set_config_option':
        assert q['params']['configId'] == 'model' and q['params']['value'] in MODELS, q
        sessions[sid] = q['params']['value']
        store.write_text(json.dumps(sessions))
        send(id=q['id'], result=dict(configOptions=options()))
        q = read()
    assert q['method'] == 'session/prompt' and q['params']['sessionId'] == sid, q
    text = q['params']['prompt'][0]['text']
    with open(NAME + '.calls', 'a') as f: print(json.dumps(dict(text=text, session=sid, model=sessions[sid])), file=f)
    said = f'{NAME} says ' + text.strip().split('\n')[-1]
    send(method='session/update', params=dict(sessionId=sid, update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text=said))))
    send(id=q['id'], result=dict(stopReason='end_turn'))
    q = read(); assert q['method'] == 'session/close', q
    send(id=q['id'], result={})
try: main()
except BaseException:
    with open('fake.log', 'a') as f: traceback.print_exc(file=f)
    raise
'''


@contextmanager
def launch(home, width=160):
    root = home/'demo'
    root.mkdir(exist_ok=True)
    env = dict(HOME=str(home), TERM='xterm-256color', PATH=str(home/'bin'), KOYORI_SESSION='switch', KOYORI_HARNESS='opencode')
    for name in ('CONFIG_HOME', 'STATE_HOME', 'RUNTIME_DIR', 'CACHE_HOME', 'DATA_HOME'):
        (home/name).mkdir(mode=0o700, exist_ok=True)
        env['XDG_'+name] = str(home/name)
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 48, width, 0, 0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen([BIN, '--standalone'], cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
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
    def rpc():
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(3)
            s.connect(str(home/'RUNTIME_DIR/koyori/switch.sock'))
            s.sendall(b'{"v":1,"id":"t","action":"status","args":{}}\n')
            return json.loads(s.makefile('rb').readline())['result']
    def wait(keys=b'', *texts, test=None, t=8, **want):
        if keys:
            os.write(master, keys)
        end = time.monotonic()+t
        last = None
        while time.monotonic() < end:
            assert p.poll() is None, 'koyori exited'
            try:
                last = rpc()
            except (FileNotFoundError, ConnectionRefusedError, KeyError, TimeoutError):
                time.sleep(.02)
                continue
            if all(x in screen for x in texts) and want.items() <= last.items() and (test is None or test(last)):
                return last
            time.sleep(.02)
        raise AssertionError((want, texts, last, fake(home, 'fake.log'), '\n'.join(map(''.join, screen.grid))))
    try:
        wait(mode='Insert')
        yield wait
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


def fake(home, name):
    p = home/'demo'/name
    return p.read_text().splitlines() if p.exists() else []


def calls(home, harness):
    return [json.loads(l) for l in fake(home, harness + '.calls')]


def turns(home):
    import sqlite3
    with sqlite3.connect(home/'STATE_HOME/koyori/state.db') as db:
        return db.execute('select prompt, answer, state from turns order by ordinal').fetchall()


def pick(wait, label, **want):
    """Pick a row of the model menu by its exact label."""
    wait(b'\x18m', mode='Model')
    wait(label.encode(), test=lambda s: s['menu']['selected'] == label)
    return wait(b'\r', mode='Insert', **want)


def switching(home):
    (home/'bin').mkdir()
    for name, text in (('opencode', ACP), ('dsh', ACP), ('claude', CLAUDE)):
        (home/'bin'/name).write_text(text)
        (home/'bin'/name).chmod(0o755)
    oc_model, sol = 'bifrost/anthropic/claude-sonnet-5-5', 'bifrost/openai/gpt-6.2-sol'
    with launch(home) as wait:
        # No agents configured: KOYORI_HARNESS picks OpenCode, as the roster's opencode agent.
        wait(b'', 'OpenCode', route='opencode', agent='opencode', tab=1)
        wait(b'first question\r', mode='Confirm', ask='Trust')
        s = wait(b'y', last='completed', turns=1, running_model='anthropic/claude-sonnet-5-5')
        print('PASS OpenCode runs a new session by default; the prompt names the model it reported')
        # The picker lists every harness in boot order with its models; the
        # current row is marked, rows another harness's are marked "new thread".
        s = wait(b'\x18m', mode='Model', test=lambda s: oc_model in s['menu']['rows'])
        rows = s['menu']['rows']
        order = [rows.index(r) for r in ('config \u00b7 default model', oc_model, 'DeepSeek key \u00b7 default model', 'CLI login \u00b7 default model', 'Fake', 'Codex', 'Antigravity')]
        assert order == sorted(order) and s['menu']['selected'] == 'config \u00b7 default model', rows
        wait(b'', 'current', 'new thread')
        wait(b'\x1b', mode='Insert')
        # A model of the same harness: same thread, same session, next turn.
        s = pick(wait, oc_model, route='opencode', model=oc_model, tab=1, running_model=oc_model)
        assert s['notice'] == f'Using OpenCode \u00b7 {oc_model} from the next turn', s['notice']
        wait(b'second question\r', last='completed', turns=2)
        c = calls(home, 'opencode')
        assert [(x['session'], x['model'], x['text']) for x in c] == [('opencode-1', 'anthropic/claude-sonnet-5-5', 'first question'), ('opencode-1', oc_model, 'second question')], c
        answers = [a for _, a, _ in turns(home)]
        assert answers[0].startswith('opencode \u00b7 default \u00b7 manual\nopencode \u00b7 anthropic/claude-sonnet-5-5 \u00b7 manual\n'), answers[0]
        assert answers[1].startswith(f'opencode \u00b7 {oc_model} \u00b7 manual\n') and answers[1].count('opencode \u00b7') == 1, answers[1]
        print('PASS a model of the same harness applies to the next turn of the same session, and the turn records it')
        # Claude Code can't resume an OpenCode session: a new thread, with the conversation.
        s = pick(wait, 'sonnet', route='claude', model='sonnet', tab=2, turns=0, running_model='sonnet',
                 handoff='thread #1 (2 turns on OpenCode)')
        assert s['notice'] == "Claude Code \u00b7 sonnet: new thread #2 with #1's last 2 turns (#1's OpenCode session can't move)", s['notice']
        [one] = s['background']
        assert (one['tab'], one['route'], one['model']) == (1, 'opencode', oc_model), one
        wait(b'third question\r', last='completed', turns=1, handoff=None)
        [c] = calls(home, 'claude')
        text = c['text']
        assert text.startswith('[koyori handoff] This conversation continues koyori thread #1, which ran on OpenCode. Its last 2 turns follow, oldest first'), text
        assert text.endswith('[end of handoff]\n\nthird question') and c['model'] == 'sonnet' and not c['resume'], c
        for part in ('## Turn 1 (completed)\nUser:\nfirst question', 'opencode says first question', '## Turn 2 (completed)\nUser:\nsecond question', 'opencode says second question'):
            assert part in text, (part, text)
        assert 'opencode \u00b7' not in text and 'Tool ' not in text, text
        answer = turns(home)[-1][1]
        assert answer.startswith('claude \u00b7 sonnet \u00b7 manual\n(context from thread #1 (2 turns on OpenCode) went ahead of this prompt)\n') and 'claude says third question' in answer, answer
        wait(b'fourth question\r', last='completed', turns=2)
        c = calls(home, 'claude')[-1]
        assert c['text'] == 'fourth question' and c['resume'], c
        print('PASS a switch the session can\'t follow opens a new thread; its first prompt carries the last turns, later ones don\'t')
        # On to DeepSeek Harness: #2 is Claude's now, so #3 carries #2, and what #2 began with.
        s = pick(wait, 'DeepSeek key \u00b7 default model', route='dsh', model=None, tab=3, handoff='thread #2 (2 turns on Claude Code)')
        wait(b'fifth question\r', last='completed', turns=1)
        [c] = calls(home, 'dsh')
        text = c['text']
        assert text.startswith('[koyori handoff] This conversation continues koyori thread #2, which ran on Claude Code.') and text.endswith('fifth question'), text
        assert text.index('## Before thread #2') < text.index('first question') < text.index('## Turn 1 (completed)\nUser:\nthird question') < text.index('claude says fourth question'), text
        assert text.count('[end of handoff]') == 1, text
        # dsh's models, offered on that turn, are in the picker; one of them
        # applies in place.
        s = pick(wait, 'deepseek-official/deepseek-v4-flash', route='dsh', model='deepseek-official/deepseek-v4-flash', tab=3)
        wait(b'sixth question\r', last='completed', turns=2)
        c = calls(home, 'dsh')[-1]
        assert (c['text'], c['model'], c['session']) == ('sixth question', 'deepseek-official/deepseek-v4-flash', 'dsh-1'), c
        print('PASS DeepSeek Harness: a new thread with the context of both before it, then its own models in place')
        # Back to thread #1: still OpenCode with its model, its own session, no handoff.
        wait(b'/previous\r', tab=2, route='claude')
        wait(b'/previous\r', tab=1, route='opencode', model=oc_model, running_model=oc_model)
        wait(b'back to one\r', last='completed', turns=3)
        c = calls(home, 'opencode')[-1]
        assert (c['text'], c['session'], c['model']) == ('back to one', 'opencode-1', oc_model), c
        # Fake and back keeps the session: Fake has none to pin.
        pick(wait, 'Fake', route='fake', tab=1)
        pick(wait, 'config \u00b7 default model', route='opencode', model=None, tab=1)
        print('PASS every thread keeps its harness, model and session; Fake and back stays in the thread')
    # Roster agents on OpenCode, with a model; the Agents screen hands a thread over too.
    (home/'CONFIG_HOME/koyori').mkdir(parents=True, exist_ok=True)
    (home/'CONFIG_HOME/koyori/config.toml').write_text(f'''max_subagents = 1
[[agents]]
name = "oc"
harness = "opencode"
model = "{sol}"
[[agents]]
name = "ds"
harness = "dsh"
[[agents]]
name = "cc"
harness = "claude"
model = "opus"
''')
    with launch(home) as wait:
        s = wait(tab=1, route='opencode', test=lambda s: len(s['background']) == 2)
        assert {(b['tab'], b['route'], b['model']) for b in s['background']} == {(2, 'claude', 'sonnet'), (3, 'dsh', 'deepseek-official/deepseek-v4-flash')}, s['background']
        wait(b'@', '@oc', '@ds', '@cc')
        wait(b'\x15', draft_bytes=0)
        wait(b'@oc look around\r', test=lambda s: [b['job'] for b in s['background']][-1:] == ['done'], t=12)
        c = calls(home, 'opencode')[-1]
        assert c['model'] == sol and c['session'] == 'opencode-2' and c['text'].startswith('[koyori subagent of thread #1]') and c['text'].endswith('look around'), c
        print('PASS an OpenCode roster agent takes @agent work on its own model')
        # Enter on an agent uses it here: cc is Claude Code, so #1 moves on to a new thread.
        wait(b'\x18A', mode='Agents')
        wait(b'jj')
        s = wait(b'\r', route='claude', model='opus', agent='cc', tab=5, handoff='thread #1 (3 turns on OpenCode)')
        wait(b'over to you\r', last='completed', turns=1)
        c = calls(home, 'claude')[-1]
        assert c['model'] == 'opus' and 'back to one' in c['text'] and c['text'].endswith('over to you'), c
        print('PASS the Agents screen switches the thread the same way, with the conversation')
        # An update moves OpenCode's executable: #1's session stays with the old
        # one, the turn says so, and picking OpenCode again moves on with the context.
        moved = home/'opencode-next'
        moved.mkdir()
        (moved/'opencode').write_text(ACP)
        (moved/'opencode').chmod(0o755)
        (home/'bin/opencode').unlink()
        (home/'bin/opencode').symlink_to(moved/'opencode')
        wait(b'/next\r', tab=1, route='opencode')
        wait(b'after update\r', last='failed', turns=4)
        assert 'pick the harness again in /model to continue in a new thread' in turns(home)[-1][1], turns(home)[-1][1]
        pick(wait, 'config \u00b7 default model', route='opencode', tab=6, handoff='thread #1 (4 turns on OpenCode)')
        wait(b'carry on\r', last='completed', turns=1)
        c = calls(home, 'opencode')[-1]
        assert c['session'] == 'opencode-3' and 'back to one' in c['text'] and c['text'].endswith('carry on'), c
        print('PASS a moved executable: the turn says how to go on, and picking the harness again carries the conversation')
    assert not fake(home, 'fake.log'), fake(home, 'fake.log')


with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as d:
    switching(Path(d))
