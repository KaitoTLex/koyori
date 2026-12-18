"""Raw PTY colors, scoped palette control, and isolated editor integration."""
import fcntl, json, os, re, select, socket, struct, subprocess, sys, tempfile, termios, threading, time
from pathlib import Path

BIN = os.path.abspath(sys.argv[1])
ROOT = Path(__file__).resolve().parents[1]
# koyori asks a terminal known to answer for its background and text, then
# device attributes, whose reply ends the wait (src/probe.rs).
QUERY = b'\x1b]11;?\x1b\\\x1b]10;?\x1b\\\x1b[c'
# kitty with Shigure's colors answering.
SHIGURE = b'\x1b]11;rgb:1d1d/1a1a/1b1b\x1b\\\x1b]10;rgb:dbdb/d1d1/caca\x1b\\\x1b[?62;52c'


def run(home, width, kind):
    cfg = home/'test.toml'
    # Ctrl-X v and Visual need the opt-in Vim editor; keep it in every rewrite.
    vim = 'vim=true\n' if kind == 'editor' else ''
    cfg.write_text(vim+'mono=false'+('\ntheme="terminal"' if kind == 'terminal' else ''))
    env = dict(HOME=str(home), XDG_RUNTIME_DIR=str(home), XDG_STATE_HOME=str(home),
               KOYORI_CONFIG=str(cfg), TERM='xterm-256color', KOYORI_SESSION='test')
    cmd = [BIN, '--standalone']
    if kind == 'float':
        env.update(ROOT=str(ROOT), BIN=BIN, PATH=os.environ['PATH'], SHELL='/bin/sh', COLORTERM='truecolor', KOYORI_HARNESS='fake')
        cmd = [sys.argv[2], '-u', 'NONE', '-i', 'NONE', '-n', '--cmd', 'set shortmess+=I', '-c', 'luafile '+str(ROOT/'tests/float.lua')]
        width += 2
    if kind == 'editor':
        env['NVIM'] = 'fixture'
    if kind == 'mono':
        env['NO_COLOR'] = '1'
    if kind == 'truecolor':
        env['COLORTERM'] = 'truecolor'
    if kind == 'probed':
        env['TERM'] = 'xterm-kitty'
    if kind in ('wave', 'lotus'):
        env['TERM'] = 'dumb'
        env['COLORFGBG'] = '0;15' if kind == 'lotus' else '15;0'
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 48, width, 0, 0))

    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen(cmd, cwd=home, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    out = bytearray()
    stop = threading.Event()

    def drain():
        # A full repaint can exceed the PTY buffer; keep reading so koyori never
        # blocks on its terminal while a query waits for an answer.
        answered = False
        while not stop.is_set():
            if select.select([master], [], [], 0.05)[0]:
                try:
                    out.extend(os.read(master, 65536))
                except OSError:
                    return
            # A terminal that answers, typed to before it does.
            if kind == 'probed' and not answered and QUERY in out:
                os.write(master, b'abc'+SHIGURE)
                answered = True
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()

    def rpc(action='status', **args):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(str(home/'koyori/test.sock'))
            s.sendall(json.dumps(dict(v=1, id='x', action=action, args=args)).encode()+b'\n')
            return json.loads(s.makefile('rb').readline())

    def wait(keys=b'', color=b'', **want):
        if keys:
            os.write(master, keys)
        deadline = time.monotonic()+5
        last = None
        while time.monotonic() < deadline:
            assert p.poll() is None, out[-600:]
            try:
                last = rpc()['result']
                if want.items() <= last.items() and color in out:
                    return last
            except (FileNotFoundError, ConnectionRefusedError):
                pass
            time.sleep(.015)
        raise AssertionError((want, last, color, out[-400:]))

    try:
        if kind == 'float':
            wait(mode='Insert', embedded=True, theme='editor', route='fake', color=b'38;2;18;52;86')
            wait(b'abcdef', mode='Insert', draft_bytes=6)
            wait(b'\x1b[15~', mode='Insert', draft_bytes=6, color=b'38;2;101;67;33')
            wait(b'\x1b[17~', mode='Insert', draft_bytes=6, color=b'38;2;13;119;153')
            wait(b'!', draft_bytes=7)
            print('PASS float', width-2, 'resolved linked highlights, ColorScheme, setup RGB, literal input')
            return
        status = wait(mode='Insert', color=b'Fake')
        roles = {f'base{i:02X}': f'#{i:02x}4455' for i in range(16)}
        scope = dict(instance=status['instance'], editor='fixture')
        if kind == 'editor':
            wait(b'\x1b[200~'+b'x\n'*45+b'end\x1b[201~', draft_bytes=93)
            wait(b'\r', running=True)
            # With $NVIM set koyori keeps to Vim's keys: Esc to Normal on the
            # prompt, Esc again to reading; Ctrl-X is Vim's in Insert.
            wait(b'\x1b', mode='Edit')
            wait(b'\x1b', mode='Normal')
            wait(b' x', last='interrupted')
            wait(b'k', scroll=1)
            wait(b'i\x1b[200~1\n2\n3\n4\nabcdef\x1b[201~', draft_bytes=14, draft_top=1)
            wait(b'\x1b', mode='Edit')
            saved = wait(b'0vl', mode='Visual')
            keep = {k: saved[k] for k in ('mode', 'anchor', 'caret', 'draft_bytes', 'scroll', 'draft_top')}
            assert keep['scroll'] == 1 and keep['draft_top'] == 1
            result = rpc('palette', **scope, base16=roles)
            assert result['ok'], result
            wait(theme='editor', color=b'38;2;13;68;85', **keep)
            for wrong in [dict(instance='stale'), dict(editor='other'), dict(base16=roles | {'base0D':'bad'})]:
                assert not rpc('palette', **(scope | dict(base16=roles) | wrong))['ok']
            wait(theme='editor', palette_revision=1, **keep)
            cfg.write_text(vim+'[base16]\n'+''.join(f'{k}="{v[:3]}3344"\n' for k,v in roles.items()))
            before = wait(theme='base16', color=b'38;2;13;51;68', **keep)
            assert rpc('palette', **scope, base16=roles | {'base00':'default', 'base0D':'773355'})['ok']
            wait(theme='base16', palette_revision=2, **keep)
            cfg.write_text(vim+'[base16]\nbase00="bad"')
            wait(config_error=True, generation=before['generation'], **keep)
            cfg.write_text(vim)
            wait(config_error=False, theme='editor', color=b'38;2;119;51;85', **keep)
            assert rpc('palette', **scope, detach=True)['ok']
            wait(theme='koyori', **keep)
        else:
            assert not rpc('palette', **scope, base16=roles)['ok']
            assert status['theme'] == ('koyori' if kind in ('truecolor', 'probed') else kind), status
            if kind == 'mono':
                assert not re.search(rb'\x1b\[[0-9;]*[34]8;[25];[0-9;]*m', out)
            # The prompt's panel sits a step above the raised surface (236,
            # #2B2231), as opencode's, and ends in a half-cell edge of it.
            if kind == 'terminal':
                assert re.search(rb'38;5;4[;m]', out) and b'48;5;237' in out, out[-900:]
            # Hakui Koyori's pink and plum surfaces by default.
            if kind == 'koyori':
                assert re.search(rb'38;5;212[;m]', out) and b'48;5;237' in out, out[-900:]
                assert b'38;5;237;49m\xe2\x96\x80' in out, out[-900:]
            # COLORTERM names a terminal that answers: koyori asked, got no
            # answer within its second, and kept its own surfaces.
            if kind == 'truecolor':
                assert b'38;2;255;149;200' in out and b'48;2;53;45;59' in out, out[-900:]
                assert out.count(QUERY) == 1 and status['canvas'] is None, status
            # kitty answered with Shigure's background, which koyori's plum
            # sits too near: the panels are placed from it, and the keys typed
            # before the answer came reach the prompt.
            if kind == 'probed':
                wait(canvas='#1d1a1b', draft_bytes=3, color=b'48;2;66;65;65')
                assert out.count(QUERY) == 1, out[-900:]
                # The left pane, on the raised surface, shows at full width.
                assert width < 100 or b'48;2;47;45;45' in out, out[-900:]
            if kind not in ('truecolor', 'probed'):
                assert QUERY not in out
            if kind in ('wave', 'lotus'):
                canvas = b'48;2;31;31;40' if kind == 'wave' else b'48;2;242;236;188'
                wait(color=canvas)
                wait(b'test\r', running=True)
                wait(last='completed', color=b'Completed')
        assert b'\x1b]' not in out.replace(QUERY, b'')
        print('PASS', width, kind)
    finally:
        p.terminate()
        p.wait(timeout=3)
        stop.set()
        reader.join(2)
        os.close(master)
        os.close(slave)


for width in (45, 160):
    for kind in ('editor', 'koyori', 'truecolor', 'probed', 'terminal', 'mono', 'lotus', 'wave') + (('float',) if len(sys.argv)>2 else ()):
        with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
            run(Path(tmp), width, kind)
