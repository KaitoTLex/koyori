//! Single local PTY. The worker owns only this shell's descendants, never the agent.
use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use ratatui::{Frame, layout::Rect, style::Style, text::Line};
use std::{
    collections::VecDeque,
    fs::File,
    io::{ErrorKind, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
};

// Re-exec before creating runtime threads. EOF on private stdin means the UI
// closed the pane or died. stdout is the slave; no command or script channel.
pub fn supervise() -> Result<()> {
    let mut start = [0];
    std::io::stdin().read_exact(&mut start)?;
    ensure!(
        start == [1]
            && unsafe {
                libc::isatty(1) == 1 && libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) == 0
            },
        "supervisor setup"
    );
    let slave = std::io::stdout().as_fd().try_clone_to_owned()?;
    let mut cmd = Command::new(env::var_os("SHELL").context("no shell")?);
    cmd.args(["--noprofile", "--norc", "-i"])
        .stdin(slave.try_clone()?)
        .stderr(slave);
    let parent = std::process::id() as i32;
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() < 0
                || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) < 0
                || libc::getppid() != parent
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut shell = cmd.spawn()?;
    child::supervise_one(&mut shell, 0);
    Ok(())
}
use std::os::fd::AsFd;
struct Pty {
    master: File,
    worker: Child,
    size: (u16, u16),
    tx: Vec<u8>,
}
fn winsize((w, h): (u16, u16)) -> libc::winsize {
    libc::winsize {
        ws_row: h,
        ws_col: w,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}
impl Pty {
    /// A shell in `cwd`, the thread's project.
    fn start(size: (u16, u16), session: &str, cwd: &Path) -> Result<Self> {
        let shell = PathBuf::from(env::var_os("SHELL").context("Set SHELL to absolute bash path")?);
        ensure!(
            shell.is_absolute() && shell.ends_with("bash"),
            "Set SHELL to absolute bash path"
        );
        let (mut m, mut s) = (-1, -1);
        let (master, slave) = unsafe {
            ensure!(
                libc::openpty(
                    &mut m,
                    &mut s,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    &winsize(size)
                ) == 0,
                "PTY unavailable"
            );
            (File::from_raw_fd(m), File::from_raw_fd(s))
        };
        for fd in [m, s] {
            ensure!(
                unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == 0,
                "PTY setup"
            )
        }
        child::nonblocking(&master)?;
        let path = env::join_paths(
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|d| d.is_absolute()),
        )?;
        let mut worker = Command::new("/proc/self/exe");
        if !cwd.as_os_str().is_empty() {
            worker.current_dir(cwd);
        }
        let worker = worker
            .args(["--trust-workspace", "--pty-worker"])
            .env_clear()
            .env("PATH", path)
            .env("KOYORI_SESSION", session)
            .env(
                "XDG_RUNTIME_DIR",
                env::var_os("XDG_RUNTIME_DIR").context("runtime required")?,
            )
            .env("SHELL", shell)
            .env("HOME", "/nonexistent")
            .env("HISTFILE", "/dev/null")
            .env("INPUTRC", "/dev/null")
            .env("TERM", "dumb")
            .env("LANG", "C.UTF-8")
            .env("PS1", "$ ")
            .stdin(Stdio::piped())
            .stdout(slave)
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;

        let mut p = Self {
            master,
            worker,
            size,
            tx: vec![],
        };
        p.worker.stdin.as_mut().unwrap().write_all(&[1])?;
        Ok(p)
    }
    fn resize(&mut self, size: (u16, u16)) -> Result<()> {
        if size != self.size {
            ensure!(
                unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &winsize(size)) }
                    == 0,
                "Resize failed"
            );
            self.size = size;
        }
        Ok(())
    }
    fn poll(&mut self, buf: &mut [u8]) -> Result<Option<usize>> {
        if !self.tx.is_empty() {
            match self.master.write(&self.tx) {
                Ok(n) => {
                    self.tx.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
        }
        match self.master.read(buf) {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(n)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(Some(0)),
            Err(e) if e.raw_os_error() == Some(libc::EIO) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}
impl Drop for Pty {
    fn drop(&mut self) {
        self.worker.stdin.take();
        let _ = self.worker.wait();
    }
}

#[derive(Default)]
pub struct Terminal {
    pty: Option<Pty>,
    capture: bool,
    closing: bool,
    prefix: Option<Instant>,
    history: VecDeque<Vec<u8>>,
    scroll: usize,
    escape: u8,
    cr: bool,
    exited: bool,
}
impl Terminal {
    /// A local shell is still running here.
    pub fn shell(&self) -> bool {
        self.pty.is_some() && !self.exited
    }
    pub fn label(&self) -> &'static str {
        if self.capture { "Capture" } else { "Terminal" }
    }
    fn input(&mut self, data: &[u8]) -> Result<()> {
        let p = self.pty.as_mut().context("No PTY")?;
        ensure!(p.tx.len() + data.len() <= 16384, "Input full");
        p.tx.extend_from_slice(data);
        Ok(())
    }
    fn newline(&mut self) {
        if self.scroll > 0 {
            self.scroll = (self.scroll + 1).min(4999)
        }
        if self.history.len() >= 5000 {
            self.history.pop_front();
        }
        self.history.push_back(Vec::new());
    }
    // Plain text transcript, not a VT relay. Keep parser state across reads.
    fn output(&mut self, bytes: &[u8]) {
        if self.history.is_empty() {
            self.newline()
        }
        for &byte in bytes {
            self.escape = match (self.escape, byte) {
                (0, 27) => 1,
                (1, b'[') => 2,
                (1, b']' | b'P' | b'_' | b'^' | b'X') => 3,
                (1, _) => 0,
                (2, 0x40..=0x7e) => 0,
                (2, _) => 2,
                (3, 7) | (4, b'\\') => 0,
                (3, 27) => 4,
                (3 | 4, _) => 3,
                _ => {
                    if byte == b'\n' {
                        self.newline();
                        self.cr = false;
                        continue;
                    }
                    let line = self.history.back_mut().unwrap();
                    if self.cr {
                        line.clear();
                        self.cr = false
                    }
                    match byte {
                        b'\r' => self.cr = true,
                        8 => {
                            line.pop();
                        }
                        b'\t' => line.push(b' '),
                        32..=126 | 128..=255 => line.push(byte),
                        _ => (),
                    }
                    if line.len() >= 1536 {
                        self.newline()
                    }
                    0
                }
            }
        }
    }
    fn capture_key(&mut self, k: KeyEvent) -> Result<()> {
        let prefix = k.modifiers == M::CONTROL && matches!(k.code, Char('5' | ']'));
        if self.prefix.take().is_some() {
            if k.code == Char('.') && k.modifiers.is_empty() {
                self.capture = false;
                return Ok(());
            }
            self.input(&[29])?;
            if prefix {
                return Ok(());
            }
        } else if prefix {
            self.prefix = Some(Instant::now());
            return Ok(());
        }
        let mut buf = [0; 4];
        let data: &[u8] = match k.code {
            Char(c) if k.modifiers.contains(M::CONTROL) && c.is_ascii() => {
                buf[0] = match c {
                    '4'..='7' => c as u8 - b'4' + 28,
                    '?' => 127,
                    _ => c as u8 & 31,
                };
                &buf[..1]
            }
            Char(c) => c.encode_utf8(&mut buf).as_bytes(),
            Enter => b"\r",
            Esc => b"\x1b",
            Backspace => b"\x7f",
            Tab => b"\t",
            BackTab => b"\x1b[Z",
            Up => b"\x1b[A",
            Down => b"\x1b[B",
            Left => b"\x1b[D",
            Right => b"\x1b[C",
            Home => b"\x1b[H",
            End => b"\x1b[F",
            Delete => b"\x1b[3~",
            Insert => b"\x1b[2~",
            PageUp => b"\x1b[5~",
            PageDown => b"\x1b[6~",
            _ => anyhow::bail!("Unsupported key"),
        };
        if k.modifiers.contains(M::ALT) {
            self.input(&[27])?
        }
        self.input(data)
    }
}
fn size(w: u16, h: u16) -> (u16, u16) {
    (w.clamp(1, 512), h.saturating_sub(4).clamp(1, 256))
}
impl App {
    pub fn poll_terminal(&mut self) -> bool {
        let t = &mut self.term;
        if t.prefix
            .is_some_and(|s| s.elapsed() >= Duration::from_millis(900))
        {
            t.prefix = None;
            let _ = t.input(&[29]);
        }
        let Some(p) = &mut t.pty else { return false };
        let mut buf = [0; 16384];
        match p.poll(&mut buf) {
            Ok(Some(0)) => return false,
            Ok(Some(n)) => t.output(&buf[..n]),
            _ => {
                t.pty = None;
                t.exited = true;
                t.prefix = None;
                t.closing = false;
                t.capture = false;
            }
        }
        self.mode == Mode::Terminal
    }
    pub fn terminal_paste(&mut self, s: String) {
        let t = &mut self.term;
        if !t.capture {
            return;
        }
        if s.len() > 4096 || s.chars().any(char::is_control) || t.input(s.as_bytes()).is_err() {
            self.notice = "Paste rejected: single line, 4 KiB".into()
        }
    }
    pub fn terminal_key(&mut self, k: KeyEvent) -> Result<()> {
        let t = &mut self.term;
        if t.capture {
            return t.capture_key(k);
        }
        if t.closing {
            t.closing = false;
            if k.code == Char('y') && k.modifiers.is_empty() {
                t.pty = None;
                t.exited = true;
            }
            return Ok(());
        }
        if !(k.modifiers - M::SHIFT).is_empty() {
            return Ok(());
        }
        if k.code == Char('+') && t.pty.is_none() && self.options.is_none() {
            self.ask_trust(None);
            return Ok(());
        }
        // The window's size, not the process's terminal: a service has none.
        let (w, h) = (self.width, self.height);
        let dims = size(w, h);
        let page = dims.1 as usize;
        match k.code {
            Esc => self.mode = self.previous,
            Char('+') if t.pty.is_none() => {
                ensure!(w >= 32 && h >= 12, "Resize before starting");
                *t = Terminal {
                    pty: Some(Pty::start(dims, &self.session, &self.project)?),
                    capture: true,
                    ..Default::default()
                };
            }
            Enter if t.pty.is_some() => {
                t.capture = true;
                t.scroll = 0;
                t.pty.as_mut().unwrap().resize(dims)?
            }
            Char('x') if t.pty.is_some() => t.closing = true,
            Char('k') | Up => t.scroll += 1,
            Char('j') | Down => t.scroll = t.scroll.saturating_sub(1),
            PageUp => t.scroll += page,
            PageDown => t.scroll = t.scroll.saturating_sub(page),
            Char('g') | Home => t.scroll = 5000,
            Char('G') | End => t.scroll = 0,
            _ => (),
        }
        t.scroll = t.scroll.min(t.history.len().saturating_sub(page));
        Ok(())
    }
    pub fn draw_terminal(&mut self, f: &mut Frame, accent: Style, hint: Style) {
        let inbox = self.approvals() + self.board.data.inbox.len();
        let t = &mut self.term;
        let area = f.area();
        let (w, h) = (area.width, area.height);
        let dims = size(w, h);
        if w < 32 || h < 12 {
            f.render_widget(
                if t.capture {
                    "Ctrl-] . exit capture"
                } else {
                    "Resize · Esc hide"
                },
                area,
            );
            return;
        }
        let row = |y| Rect::new(0, y, w, 1);
        let state = if let Some(p) = &mut t.pty {
            if p.resize(dims).is_err() {
                self.notice = "Resize failed".into()
            }
            "running"
        } else if t.exited {
            "exited"
        } else {
            "idle"
        };
        f.render_widget(
            Line::styled(
                format!(
                    "{} · {state}{}{}",
                    t.label(),
                    if inbox > 0 {
                        format!(" · Inbox {inbox}")
                    } else {
                        String::new()
                    },
                    if t.scroll > 0 {
                        format!(" · +{}", t.scroll)
                    } else {
                        String::new()
                    }
                ),
                accent,
            ),
            row(0),
        );
        let room = dims.1 as usize;
        // Reflow only the visible tail. Browse offsets count logical lines.
        let mut rows = VecDeque::new();
        for line in t.history.iter().rev().skip(t.scroll) {
            let text: String = String::from_utf8_lossy(line)
                .chars()
                .filter(|c| {
                    !c.is_control() && !matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                .collect();
            let mut width = 0;
            let mut start = 0;
            let mut wrapped = Vec::new();
            for (i, c) in text.char_indices() {
                let cells = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
                if width + cells > w as usize {
                    wrapped.push(&text[start..i]);
                    start = i;
                    width = 0;
                }
                width += cells;
            }
            wrapped.push(&text[start..]);
            for part in wrapped.into_iter().rev().take(room - rows.len()) {
                rows.push_front(part.to_owned());
            }
            if rows.len() == room {
                break;
            }
        }
        for (i, text) in rows.into_iter().enumerate() {
            f.render_widget(Line::raw(text), row(2 + i as u16));
        }
        let keys = if t.capture {
            "Ctrl-] . leave capture"
        } else if t.closing {
            "Close PTY and jobs? y yes / n cancel"
        } else if t.pty.is_none() {
            "+ start local Bash  Esc hide"
        } else {
            "Enter capture  j/k g/G  x close  Esc hide"
        };
        f.render_widget(Line::styled(self.notice.as_str(), accent), row(h - 2));
        f.render_widget(Line::styled(keys, hint), row(h - 1));
    }
}
