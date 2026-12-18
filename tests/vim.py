"""Inside Vim (here Vim's :terminal, $VIM_TERMINAL): Vim editing by default and
prompt keys that keep to Vim's. Controlling PTY, offline Fake harness."""
import fcntl, json, os, select, socket, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path


def run(home, env_extra, config=''):
    env = dict(HOME=str(home), XDG_RUNTIME_DIR=str(home), XDG_STATE_HOME=str(home),
               XDG_CONFIG_HOME=str(home/'cfg'), TERM='xterm-256color', KOYORI_SESSION='vim',
               KOYORI_HARNESS='fake', **env_extra)
    (home/'cfg/koyori').mkdir(parents=True, exist_ok=True)
    (home/'cfg/koyori/config.toml').write_text(config)
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 40, 120, 0, 0))
    def child():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    p = subprocess.Popen([os.path.abspath(sys.argv[1]), '--standalone'], cwd=home, env=env,
                         stdin=slave, stdout=slave, stderr=slave, preexec_fn=child)
    out = bytearray()
    def wait(keys=b'', text=b'', **want):
        if keys:
            os.write(master, keys)
        deadline = time.monotonic()+4
        last = None
        while time.monotonic() < deadline:
            while select.select([master], [], [], 0)[0]:
                out.extend(os.read(master, 65536))
            if p.poll() is not None:
                return None
            try:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(1)
                    s.connect(str(home/'koyori/vim.sock'))
                    s.sendall(b'{"v":1,"id":"v","action":"status","args":{}}\n')
                    last = json.loads(s.makefile('rb').readline())['result']
                if want.items() <= last.items() and text in out:
                    return last
            except (FileNotFoundError, ConnectionRefusedError, TimeoutError):
                pass
            time.sleep(.015)
        raise AssertionError((keys, want, last, out[-300:]))
    return p, wait


with tempfile.TemporaryDirectory(dir=os.getenv('KOYORI_TEST_TMP')) as tmp:
    home = Path(tmp)
    p, wait = run(home, dict(VIM_TERMINAL='901'))
    try:
        wait(mode='Insert', vim='i', route='fake')
        wait(b'hello there world', draft_bytes=17, caret=17)
        # Readline keys, Ctrl-T (Vim's indent), Ctrl-P and the Ctrl-X leader (Vim's
        # completion keys) do nothing in Insert; Vim's Ctrl-W still erases a word.
        wait(b'\x01\x05\x02\x06\x0b\x04', draft_bytes=17, caret=17, mode='Insert')
        s = wait(mode='Insert')
        # Ctrl-T, Ctrl-P, then Ctrl-X n: only the n is typed.
        wait(b'\x14\x10\x18n', mode='Insert', draft_bytes=18, tab=s['tab'], effort=None)
        wait(b'\x17', draft_bytes=12)
        print('PASS Insert keeps to Vim keys: no readline moves, Ctrl-T, Ctrl-P or Ctrl-X leader; Ctrl-W erases')
        # Esc: Normal on the prompt; Vim motions; koyori's own keys where Vim has none.
        wait(b'\x1b', mode='Edit', draft_bytes=12)
        wait(b'0', caret=0)
        wait(b'\x14', effort='low')
        wait(b'\t', lane='plan', mode='Edit')
        wait(b' m', mode='Model')
        wait(b'\x1b', mode='Edit')
        wait(b'\x1b', mode='Normal', draft_bytes=12)
        wait(b'i', mode='Insert')
        print('PASS Esc to Normal on the prompt, Esc again to read; Space leads from Normal')
        # Ctrl-C leaves Insert as in Vim: nothing is cleared and nothing quits.
        wait(b'\x03', mode='Edit', draft_bytes=12, text=b'')
        wait(b'\x03', text=b':q and press Enter', mode='Edit')
        wait(b'\x03', mode='Edit')
        assert p.poll() is None
        wait(b'\x1b', mode='Normal')
        wait(b'i\r', turns=1, draft_bytes=0)
        wait(last='completed', running=False)
        print('PASS Ctrl-C leaves Insert and never clears or quits; Enter sends from Insert')
        wait(b'\x1b', mode='Edit')
        wait(b':', mode='Command')
        wait(b'q\r')
        assert p.wait(3) == 0
        print('PASS :q quits')
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
    # An explicit vim = false keeps koyori's own keys even inside Vim.
    p, wait = run(home, dict(NVIM='fixture'), 'vim = false\n')
    try:
        wait(mode='Insert')
        wait(b'abc\x01', caret=0, draft_bytes=3)
        wait(b'\x03', draft_bytes=0, text=b'Cleared')
        wait(b'\x1b', mode='Normal')
        print('PASS vim = false keeps the readline prompt inside Neovim')
    finally:
        p.kill()
        p.wait()
    # $NVIM reaches everything started from a Neovim terminal: a tmux or zellij
    # server and its panes, an agent's shell. Naming an editor that is not an
    # ancestor (a stranger process), koyori keeps its own keys (Ctrl-A moves to
    # the start); naming one that is (this test), Vim's (Ctrl-A does nothing).
    stranger = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])
    try:
        for editor, inside in ((stranger.pid, False), (os.getpid(), True)):
            p, wait = run(home, dict(NVIM=f'/run/user/{os.getuid()}/nvim.{editor}.0'))
            try:
                wait(mode='Insert')
                wait(b'abc\x01', caret=3 if inside else 0, draft_bytes=3)
            finally:
                p.kill()
                p.wait()
        print('PASS $NVIM counts only when the editor it names is an ancestor')
    finally:
        stranger.kill()
        stranger.wait()
