//! One Linux child group per turn. No reader or writer can block the UI.
use super::*;
use serde_json::Value;
use std::{
    io::{ErrorKind, Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Child, Command, Stdio},
};
const FRAME: usize = 1024 * 1024;
pub struct Pipes {
    cancel: Option<std::os::unix::net::UnixStream>,
    child: Child,
    rx: Vec<u8>,
    tx: Vec<u8>,
    left: usize,
    start: Instant,
}
pub fn nonblocking(pipe: &impl AsRawFd) -> Result<()> {
    let fd = pipe.as_raw_fd();
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        ensure!(
            flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0,
            "pipe setup"
        );
    }
    Ok(())
}
impl Pipes {
    pub fn spawn(
        cmd: &mut Command,
        gateway: Option<&provider::Gateway>,
        session: &str,
    ) -> Result<Self> {
        cmd.env("KOYORI_SESSION", session);
        for k in [
            "HOME",
            "PATH",
            "LANG",
            "NIX_LD",
            "NIX_LD_LIBRARY_PATH",
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "TMPDIR",
        ] {
            if let Some(v) = env::var_os(k) {
                cmd.env(k, v);
            }
        }
        if let Some(g) = gateway {
            let root = home("XDG_STATE_HOME", ".local/state")?.join("koyori/claude");
            control::private(&root, true)?;
            let dir = root.join(&g.identity);
            control::private(&dir, true)?;
            for key in [
                "HOME",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "XDG_STATE_HOME",
                "XDG_CACHE_HOME",
                "XDG_RUNTIME_DIR",
                "TMPDIR",
            ] {
                cmd.env(key, &dir);
            }
            cmd.env("CLAUDE_CONFIG_DIR", dir.join(".claude"));
        }
        // The supervisor inherits protocol pipes and a private lifetime socket
        // on fd 2. The CLI never inherits the lifetime socket.
        let (cancel, watch) = std::os::unix::net::UnixStream::pair()?;
        let child = cmd
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(std::os::fd::OwnedFd::from(watch)))
            .spawn()
            .context("CLI launch failed; check permissions and Nix loader")?;
        let p = Self {
            cancel: Some(cancel),
            child,
            rx: vec![],
            tx: vec![],
            left: 16 * FRAME,
            start: Instant::now(),
        };
        nonblocking(p.child.stdout.as_ref().unwrap())?;
        nonblocking(p.child.stdin.as_ref().unwrap())?;
        Ok(p)
    }
    pub fn send(&mut self, v: Value) -> Result<()> {
        let data = serde_json::to_vec(&v)?;
        ensure!(self.tx.len() + data.len() < FRAME, "input limit");
        self.tx.extend(data);
        self.tx.push(b'\n');
        Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        if !self.tx.is_empty() {
            match self.child.stdin.as_mut().unwrap().write(&self.tx) {
                Ok(n) => {
                    self.tx.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(_) => anyhow::bail!("child input closed"),
            }
        }
        Ok(())
    }
    pub fn poll(&mut self) -> Result<Vec<Value>> {
        ensure!(
            self.start.elapsed() < Duration::from_secs(1800),
            "turn timeout"
        );
        self.flush()?;
        let mut buf = [0; 65536];
        let eof = match self.child.stdout.as_mut().unwrap().read(&mut buf) {
            Ok(n) => {
                ensure!(n <= self.left, "stream limit");
                self.left -= n;
                self.rx.extend(&buf[..n]);
                n == 0
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => unsafe {
                // A grandchild can hold stdout open even after the CLI dies.
                let mut status: libc::siginfo_t = std::mem::zeroed();
                ensure!(
                    libc::waitid(
                        libc::P_PID,
                        self.child.id(),
                        &mut status,
                        libc::WEXITED | libc::WNOWAIT | libc::WNOHANG
                    ) == 0,
                    "waitid failed"
                );
                status.si_pid() != 0
            },
            Err(_) => anyhow::bail!("child read failed"),
        };
        let mut out = vec![];
        let mut offset = 0;
        for line in self.rx.split_inclusive(|b| *b == b'\n').take(128) {
            ensure!(line.len() <= FRAME, "frame limit");
            if !line.ends_with(b"\n") {
                break;
            }
            offset += line.len();
            out.push(serde_json::from_slice(line).context("invalid CLI JSON")?);
        }
        self.rx.drain(..offset);
        ensure!(!eof || !out.is_empty(), "child closed before completion");
        Ok(out)
    }
}
impl Drop for Pipes {
    fn drop(&mut self) {
        self.cancel.take();
        let _ = self.child.wait();
    }
}
pub fn supervise() -> Result<()> {
    ensure!(
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } == 0,
        "cannot supervise"
    );
    let mut args = env::args_os().skip(3);
    let mut cmd = Command::new(args.next().context("missing executable")?);
    cmd.args(args).stderr(Stdio::null());
    let parent = std::process::id() as i32;
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() < 0
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) < 0
                || libc::getppid() != parent
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut cli = cmd.spawn()?;
    // Do not mask protocol EOF or a broken input pipe if the CLI stays alive.
    unsafe {
        libc::close(0);
        libc::close(1);
    }
    supervise_one(&mut cli, 2);
    Ok(())
}
// Only called by a dedicated single-child subreaper, never the TUI.
pub fn supervise_one(child: &mut Child, fd: i32) {
    let mut watch = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe {
        let mut status: libc::siginfo_t = std::mem::zeroed();
        while libc::poll(&mut watch, 1, 25) == 0
            && libc::waitid(
                libc::P_PID,
                child.id(),
                &mut status,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) == 0
            && status.si_pid() == 0
        {}
    }
    // Keep leader unreaped until killpg. The PTY has its own subreaper.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.wait();
    // Subreaper also inherits grandchildren that changed process groups.
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        let kids = std::fs::read_to_string("/proc/thread-self/children").unwrap_or_default();
        if kids.trim().is_empty() {
            break;
        }
        for pid in kids
            .split_whitespace()
            .filter_map(|x| x.parse::<i32>().ok())
            .filter(|p| *p > 1)
        {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG);
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
