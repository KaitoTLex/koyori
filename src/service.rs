//! The background service, as opencode's: one process per user owns every
//! session, thread and agent, and each `koyori` in a terminal is a window
//! onto it. The window's client forwards its keys over a private Unix socket
//! and writes the frames the service draws for it; quitting a window leaves
//! the work running. `--standalone` keeps the single-process koyori.
//!
//! `$XDG_RUNTIME_DIR/koyori/service/` (0700) holds the socket `tui.sock`
//! (0600, peer UID checked) and `lock`, held by the service for its life.
//! Sessions keep their own control sockets beside it, so `koyori status`,
//! `ls`, `tail` and the agents' MCP server work as before.
use super::*;
use crossterm::event::Event;
use host::{Host, Io, Launch, WinId, Window};
use ratatui::{
    backend::{ClearType, CrosstermBackend, WindowSize},
    buffer::Cell,
    layout::{Position, Size},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{OpenOptionsExt, PermissionsExt},
            net::UnixStream as StdStream,
            process::CommandExt,
        },
    },
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
};

/// Client and service speak the same frames; a mismatch is refused.
const PROTOCOL: u32 = 1;
const JSON: u8 = 0;
const OUTPUT: u8 = 1;
const LIMIT: usize = 16 << 20;
/// Variables that describe the terminal a client runs in. The service has
/// none: each window brings its own (theme::Profile), so the service drops
/// those of the shell that started it.
pub const TERMINAL_VARS: &[&str] = &[
    "NVIM",
    "VIM_TERMINAL",
    "TMUX",
    "TMUX_PANE",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "KITTY_WINDOW_ID",
    "TERM_PROGRAM",
    "COLORTERM",
    "COLORFGBG",
    "NO_COLOR",
    "WINDOWID",
    "KOYORI_SESSION",
    "KOYORI_HARNESS",
    "KOYORI_EDITOR_TOKEN",
    "KOYORI_EDITOR_SESSION",
    "KOYORI_EDITOR_GATEWAY",
    "KOYORI_EDITOR_WINDOW",
];

/// This build: a service started from another binary is replaced when idle.
pub fn build() -> String {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata("/proc/self/exe");
    let (ino, mtime) = meta.map_or((0, 0), |m| (m.ino(), m.mtime()));
    format!("{}+{ino:x}.{mtime:x}", env!("CARGO_PKG_VERSION"))
}
fn dir(base: &Path) -> PathBuf {
    base.join("service")
}
fn socket(base: &Path) -> PathBuf {
    dir(base).join("tui.sock")
}
pub fn log(state: &Path) -> PathBuf {
    state.join("service.log")
}

/// A window asking in: where it was launched, its terminal and size.
#[derive(Serialize, Deserialize, Debug)]
struct Attach {
    protocol: u32,
    build: String,
    launch: Launch,
    profile: theme::Profile,
    size: (u16, u16),
    /// Coming back after the service restarted: any build will do.
    reconnect: bool,
    /// A koyori.nvim float's launch.
    editor: Option<host::Editor>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum ToService {
    Attach(Box<Attach>),
    Event {
        event: Event,
    },
    /// The job a window's terminal ran.
    Done {
        ok: bool,
        message: String,
    },
    Status {
        protocol: u32,
    },
    Stop {
        protocol: u32,
        force: bool,
        restart: bool,
    },
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum FromService {
    Welcome {
        session: String,
        build: String,
    },
    Refuse {
        message: String,
        /// Another build answers: the client may replace an idle service.
        mismatch: bool,
        running: usize,
    },
    /// The window shows another session now, in this project: where a
    /// reconnect takes it back to.
    Session {
        name: String,
        project: PathBuf,
    },
    Job {
        job: input::Outside,
    },
    Exit {
        message: String,
        code: i32,
        /// The service is restarting: come back.
        reconnect: bool,
    },
    Reply {
        value: Value,
    },
}
enum Frame {
    Json(FromService),
    Output(Vec<u8>),
}
fn encode(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 5);
    v.push(kind);
    v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    v.extend_from_slice(payload);
    v
}
fn json_frame<T: Serialize>(msg: &T) -> Vec<u8> {
    // Every message is plain data; failing to encode one is a bug.
    encode(JSON, &serde_json::to_vec(msg).expect("encodable message"))
}
async fn read_frame<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    r.read_exact(&mut head).await?;
    let len = u32::from_be_bytes(head[1..].try_into()?) as usize;
    ensure!(len <= LIMIT, "frame too large");
    let mut payload = vec![0; len];
    r.read_exact(&mut payload).await?;
    Ok((head[0], payload))
}

/// Where a window's frames are drawn: crossterm's escape sequences into a
/// buffer, at the size its client reports; nothing asks a terminal.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);
impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub struct Backend {
    out: CrosstermBackend<Sink>,
    size: Size,
    cursor: Position,
}
impl ratatui::backend::Backend for Backend {
    type Error = io::Error;
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.out.draw(content)
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.out.hide_cursor()
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.out.show_cursor()
    }
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let p = position.into();
        self.cursor = p;
        self.out.set_cursor_position(p)
    }
    fn clear(&mut self) -> io::Result<()> {
        self.out.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.out.clear_region(clear_type)
    }
    fn size(&self) -> io::Result<Size> {
        Ok(self.size)
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: self.size,
            pixels: Size::default(),
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        ratatui::backend::Backend::flush(&mut self.out)
    }
}
/// A service window's terminal: frames out to its client, jobs too.
pub struct Remote {
    terminal: ratatui::Terminal<Backend>,
    sink: Sink,
    tx: mpsc::Sender<Frame>,
    /// A frame didn't fit its client's queue: the screen there is behind.
    behind: bool,
}
impl Remote {
    fn new(size: (u16, u16), tx: mpsc::Sender<Frame>) -> Result<Self> {
        let sink = Sink::default();
        let backend = Backend {
            out: CrosstermBackend::new(sink.clone()),
            size: Size::new(size.0, size.1),
            cursor: Position::ORIGIN,
        };
        Ok(Self {
            terminal: ratatui::Terminal::new(backend)?,
            sink,
            tx,
            behind: false,
        })
    }
    /// Where the next frame is drawn: all of it if the client fell behind.
    pub fn terminal(&mut self) -> &mut ratatui::Terminal<Backend> {
        if std::mem::take(&mut self.behind) {
            self.terminal.swap_buffers();
        }
        &mut self.terminal
    }
    /// Send what the last draw wrote. A frame that doesn't fit a slow
    /// client's queue is dropped, and the next draw repaints everything.
    pub fn flush(&mut self) -> bool {
        let bytes = std::mem::take(&mut *self.sink.0.lock().unwrap_or_else(|e| e.into_inner()));
        if !bytes.is_empty() && self.tx.try_send(Frame::Output(bytes)).is_err() {
            self.behind = true;
        }
        self.behind
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.terminal.backend_mut().size = Size::new(cols, rows);
    }
    /// The client's screen was cleared (a job ran in it): draw all of it.
    fn repaint(&mut self) {
        self.terminal.swap_buffers();
    }
    /// Messages are never dropped: one that doesn't fit waits for room.
    fn send(&self, msg: FromService) {
        if let Err(mpsc::error::TrySendError::Full(frame)) = self.tx.try_send(Frame::Json(msg)) {
            let tx = self.tx.clone();
            tokio::spawn(async move {
                let _ = tx.send(frame).await;
            });
        }
    }
    fn closed(&self) -> bool {
        self.tx.is_closed()
    }
}

/// What the connections tell the event loop.
enum Incoming {
    Attach {
        id: WinId,
        attach: Box<Attach>,
        out: mpsc::Sender<Frame>,
    },
    Event {
        id: WinId,
        event: Event,
    },
    Done {
        id: WinId,
        ok: bool,
        message: String,
    },
    Closed {
        id: WinId,
    },
    Status {
        reply: oneshot::Sender<Value>,
    },
    Stop {
        force: bool,
        restart: bool,
        reply: oneshot::Sender<Value>,
    },
}
static NEXT: AtomicU64 = AtomicU64::new(1);
async fn accept(listener: UnixListener, tx: mpsc::Sender<Incoming>) {
    while let Ok((stream, _)) = listener.accept().await {
        let tx = tx.clone();
        tokio::spawn(async move {
            if let Err(e) = connection(stream, tx).await {
                eprintln!("koyori service: connection: {e}");
            }
        });
    }
}
async fn connection(stream: UnixStream, tx: mpsc::Sender<Incoming>) -> Result<()> {
    ensure!(
        stream.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "peer uid"
    );
    let (mut rd, mut wr) = stream.into_split();
    // `ensure` probes by connecting alone: nothing to say then.
    let Ok(Ok((kind, payload))) =
        tokio::time::timeout(Duration::from_secs(5), read_frame(&mut rd)).await
    else {
        return Ok(());
    };
    ensure!(kind == JSON, "expected hello");
    let hello: ToService = serde_json::from_slice(&payload)?;
    let refuse = |message: String| FromService::Refuse {
        message,
        mismatch: false,
        running: 0,
    };
    match hello {
        ToService::Status { protocol } | ToService::Stop { protocol, .. }
            if protocol != PROTOCOL =>
        {
            wr.write_all(&json_frame(&refuse(
                "koyori service protocol differs".into(),
            )))
            .await?;
        }
        ToService::Status { .. } => {
            let (reply, rx) = oneshot::channel();
            tx.send(Incoming::Status { reply }).await?;
            let value = rx.await?;
            wr.write_all(&json_frame(&FromService::Reply { value }))
                .await?;
        }
        ToService::Stop { force, restart, .. } => {
            let (reply, rx) = oneshot::channel();
            tx.send(Incoming::Stop {
                force,
                restart,
                reply,
            })
            .await?;
            let value = rx.await?;
            wr.write_all(&json_frame(&FromService::Reply { value }))
                .await?;
        }
        ToService::Attach(attach) => {
            let (protocol, theirs, reconnect) =
                (attach.protocol, attach.build.clone(), attach.reconnect);
            if protocol != PROTOCOL {
                wr.write_all(&json_frame(&refuse(
                    "koyori service speaks another protocol · koyori service restart".into(),
                )))
                .await?;
                return Ok(());
            }
            if theirs != build() && !reconnect {
                let (reply, rx) = oneshot::channel();
                tx.send(Incoming::Status { reply }).await?;
                let running = rx.await?["turns"].as_u64().unwrap_or(0) as usize;
                wr.write_all(&json_frame(&FromService::Refuse {
                    message: "koyori service runs another build".into(),
                    mismatch: true,
                    running,
                }))
                .await?;
                return Ok(());
            }
            let id = NEXT.fetch_add(1, Relaxed);
            let (out, mut frames) = mpsc::channel::<Frame>(512);
            tx.send(Incoming::Attach { id, attach, out }).await?;
            let writer = tokio::spawn(async move {
                while let Some(f) = frames.recv().await {
                    let bytes = match f {
                        Frame::Json(m) => json_frame(&m),
                        Frame::Output(b) => encode(OUTPUT, &b),
                    };
                    if wr.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
            });
            loop {
                let Ok((JSON, payload)) = read_frame(&mut rd).await else {
                    break;
                };
                let Ok(msg) = serde_json::from_slice::<ToService>(&payload) else {
                    break;
                };
                let m = match msg {
                    ToService::Event { event } => Incoming::Event { id, event },
                    ToService::Done { ok, message } => Incoming::Done { id, ok, message },
                    _ => break,
                };
                if tx.send(m).await.is_err() {
                    break;
                }
            }
            let _ = tx.send(Incoming::Closed { id }).await;
            writer.abort();
        }
        ToService::Event { .. } | ToService::Done { .. } => (),
    }
    Ok(())
}

impl Host {
    fn window(&self, id: WinId) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id && !w.gone)
    }
    fn remote(&mut self, w: usize) -> Option<&mut Remote> {
        match &mut self.windows[w].io {
            Io::Remote(r) => Some(r),
            Io::Local(_) => None,
        }
    }
    /// Quit in a service window: the window goes, the work stays.
    pub fn quit_window(&mut self, w: usize) {
        let session = self.windows[w].session.clone();
        let message = match self.find(&session) {
            Some(s) => {
                let o = &self.sessions[s];
                let running = o.deck.summary(&o.app, &o.db, false).0;
                let all = self.running();
                let mut m = String::new();
                if all > 0 {
                    m.push_str(&format!(
                        "koyori keeps working in the background · {all} turn{} running{}\n",
                        if all == 1 { "" } else { "s" },
                        if running > 0 {
                            format!(" ({running} in {session})")
                        } else {
                            String::new()
                        }
                    ));
                }
                m.push_str(&format!("Continue  koyori --session {session}"));
                m
            }
            None => String::new(),
        };
        if let Some(r) = self.remote(w) {
            r.send(FromService::Exit {
                message,
                code: 0,
                reconnect: false,
            });
        }
        self.detach(w);
    }
    fn status(&self) -> Value {
        let sessions: Vec<Value> = self
            .sessions
            .iter()
            .map(|o| {
                let (running, approvals, _) = o.deck.summary(&o.app, &o.db, false);
                json!({
                    "session": o.name,
                    "project": o.app.project,
                    "running": running,
                    "approvals": approvals,
                    "windows": self.windows.iter().filter(|w| !w.gone && w.session == o.name).count(),
                })
            })
            .collect();
        json!({
            "running": true,
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "build": build(),
            "instance": self.instance,
            "turns": self.running(),
            "windows": self.windows.iter().filter(|w| !w.gone).count(),
            "sessions": sessions,
        })
    }
    async fn incoming(&mut self, m: Incoming) -> Result<()> {
        match m {
            Incoming::Attach { id, attach, out } => {
                let Attach {
                    launch,
                    profile,
                    size,
                    editor,
                    ..
                } = *attach;
                let taken = editor.as_ref().is_some_and(|e| {
                    self.windows
                        .iter()
                        .any(|w| !w.gone && w.key.as_deref() == Some(e.window.as_str()))
                });
                let opened = if taken {
                    Err(anyhow::anyhow!("window in use"))
                } else if launch.cwd.is_dir() {
                    self.open(&launch, editor.as_ref().and_then(host::Editor::named))
                        .await
                } else {
                    Err(anyhow::anyhow!("No folder {}", launch.cwd.display()))
                };
                let s = match opened {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = out.try_send(Frame::Json(FromService::Refuse {
                            message: e.to_string(),
                            mismatch: false,
                            running: 0,
                        }));
                        return Ok(());
                    }
                };
                let remote = Remote::new(size, out)?;
                let mut win = Window::new(Io::Remote(remote), profile, size, launch);
                win.id = id;
                if let Some(e) = &editor {
                    win = win.with_bridge(Some(e.window.clone()), e.token.clone());
                    if e.owns() {
                        self.sessions[s].owner = Some(id);
                    }
                }
                self.add(win, s);
                let w = self.windows.len() - 1;
                let session = self.sessions[s].name.clone();
                if let Some(r) = self.remote(w) {
                    r.send(FromService::Welcome {
                        session,
                        build: build(),
                    });
                }
            }
            Incoming::Event { id, event } => {
                let Some(w) = self.window(id) else {
                    return Ok(());
                };
                if self.windows[w].outside.is_some() {
                    return Ok(());
                }
                let before = self.windows[w].session.clone();
                self.event(w, event).await?;
                if let Some(job) = self.after(w)? {
                    if let Some(r) = self.remote(w) {
                        r.send(FromService::Job { job: job.clone() });
                    }
                    self.windows[w].outside = Some(job);
                }
                let now = self.windows[w].session.clone();
                if now != before
                    && let Some(s) = self.find(&now)
                {
                    let project = self.sessions[s].app.project.clone();
                    if let Some(r) = self.remote(w) {
                        r.send(FromService::Session { name: now, project });
                    }
                }
            }
            Incoming::Done { id, ok, message } => {
                let Some(w) = self.window(id) else {
                    return Ok(());
                };
                if let Some(job) = self.windows[w].outside.take() {
                    let result = if ok {
                        Ok(message)
                    } else {
                        Err(anyhow::anyhow!(message))
                    };
                    self.finished(w, job, result);
                }
                if let Some(r) = self.remote(w) {
                    r.repaint();
                }
            }
            Incoming::Closed { id } => {
                if let Some(w) = self.window(id) {
                    self.detach(w);
                }
            }
            Incoming::Status { reply } => {
                let _ = reply.send(self.status());
            }
            Incoming::Stop {
                force,
                restart,
                reply,
            } => {
                let turns = self.running();
                if turns > 0 && !force {
                    let _ = reply.send(json!({"stopped": false, "turns": turns}));
                    return Ok(());
                }
                for w in 0..self.windows.len() {
                    if let Some(r) = self.remote(w) {
                        r.send(FromService::Exit {
                            message: if restart {
                                String::new()
                            } else {
                                "koyori service stopped".into()
                            },
                            code: 0,
                            reconnect: restart,
                        });
                    }
                }
                let _ = reply.send(json!({"stopped": true, "turns": turns}));
                self.exit = true;
            }
        }
        Ok(())
    }
    /// The service's loop: windows come and go, sessions keep working.
    async fn run_service(&mut self, mut incoming: mpsc::Receiver<Incoming>) -> Result<()> {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut hup = signal(SignalKind::hangup())?;
        while !self.exit {
            if let Err(e) = self.step() {
                eprintln!("koyori service: {e:#}");
            }
            while let Ok(m) = incoming.try_recv() {
                if let Err(e) = self.incoming(m).await {
                    eprintln!("koyori service: {e:#}");
                }
            }
            for w in 0..self.windows.len() {
                if self.remote(w).is_some_and(|r| r.closed()) {
                    self.detach(w);
                }
            }
            self.windows.retain(|w| !w.gone);
            if self.exit {
                break;
            }
            // Idle with nobody looking: wake for clients, not frames.
            let idle = self.windows.is_empty() && self.running() == 0;
            let nap = Duration::from_millis(if idle { 250 } else { 16 });
            tokio::select! {
                m = incoming.recv() => if let Some(m) = m && let Err(e) = self.incoming(m).await {
                    eprintln!("koyori service: {e:#}");
                },
                _ = tokio::time::sleep(nap) => (),
                _ = term.recv() => self.exit = true,
                _ = interrupt.recv() => self.exit = true,
                // No terminal to lose: the windows' clients have theirs.
                _ = hup.recv() => (),
            }
        }
        for w in 0..self.windows.len() {
            if let Some(r) = self.remote(w)
                && !r.closed()
            {
                r.send(FromService::Exit {
                    message: "koyori service stopped".into(),
                    code: 0,
                    reconnect: false,
                });
            }
        }
        // Give the writers a moment to deliver the goodbyes.
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.stop()
    }
}

/// `koyori service run`: the service itself, in the foreground.
pub async fn serve(base: PathBuf, state: PathBuf) -> Result<()> {
    let dir = dir(&base);
    if !dir.try_exists()? {
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    control::private(&dir, false)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join("lock"))?;
    if lock.try_lock().is_err() {
        eprintln!("koyori service is already running");
        return Ok(());
    }
    // Under the lock, whatever sits at the socket path is stale.
    let path = socket(&base);
    if path.symlink_metadata().is_ok() {
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    // Nothing of the service depends on where it was started.
    if let Some(home) = env::var_os("HOME") {
        let _ = env::set_current_dir(home);
    }
    control::arm(&base.join("service.sock"))?;
    let mut host = Host::new(state, base, engine::id(), true, false);
    let (tx, rx) = mpsc::channel(256);
    tokio::spawn(accept(listener, tx));
    for kind in [
        tokio::signal::unix::SignalKind::terminate(),
        tokio::signal::unix::SignalKind::interrupt(),
    ] {
        let mut stop = tokio::signal::unix::signal(kind)?;
        tokio::spawn(async move {
            stop.recv().await;
            tokio::time::sleep(Duration::from_secs(5)).await;
            std::process::exit(129);
        });
    }
    let result = host.run_service(rx).await;
    let _ = fs::remove_file(&path);
    drop(lock);
    result
}

/// A blocking connection to the service, for the CLI and the client.
struct Conn {
    stream: StdStream,
    buf: Vec<u8>,
}
impl Conn {
    fn open(base: &Path) -> Result<Self> {
        let path = socket(base);
        let stream = StdStream::connect(&path)?;
        let cred = {
            let mut c: libc::ucred = unsafe { std::mem::zeroed() };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let r = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&raw mut c).cast(),
                    &mut len,
                )
            };
            ensure!(r == 0, "peer credentials");
            c
        };
        ensure!(cred.uid == unsafe { libc::geteuid() }, "wrong uid");
        Ok(Self {
            stream,
            buf: vec![],
        })
    }
    fn send(&mut self, msg: &ToService) -> Result<()> {
        self.stream.write_all(&json_frame(msg))?;
        Ok(())
    }
    /// A complete frame from what has arrived, if any.
    fn take(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        let len = u32::from_be_bytes(self.buf[1..5].try_into()?) as usize;
        ensure!(len <= LIMIT, "frame too large");
        if self.buf.len() < 5 + len {
            return Ok(None);
        }
        let kind = self.buf[0];
        let payload = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        Ok(Some((kind, payload)))
    }
    /// Read what is there without blocking; false at end of stream.
    fn fill(&mut self) -> Result<bool> {
        let mut chunk = [0; 65536];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Ok(false),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    /// The next message, waiting up to `wait`.
    fn recv(&mut self, wait: Duration) -> Result<FromService> {
        let end = Instant::now() + wait;
        self.stream.set_nonblocking(true)?;
        loop {
            // The reply can arrive with the end of the stream: read it first.
            let open = self.fill()?;
            if let Some((JSON, payload)) = self.take()? {
                return Ok(serde_json::from_slice(&payload)?);
            }
            ensure!(open, CLOSED);
            ensure!(Instant::now() < end, "koyori service did not answer");
            poll_fds(&[self.stream.as_raw_fd()], 50);
        }
    }
}
/// Wait until one of `fds` can be read, up to `ms`.
fn poll_fds(fds: &[i32], ms: i32) {
    let mut p: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    unsafe { libc::poll(p.as_mut_ptr(), p.len() as libc::nfds_t, ms) };
}
/// Start the service in the background unless it runs, as opencode starts
/// its own: detached from this terminal, logging to the state directory.
pub fn ensure(base: &Path, state: &Path, quiet: bool) -> Result<()> {
    if Conn::open(base).is_ok() {
        return Ok(());
    }
    if !quiet {
        eprintln!("Starting koyori service…");
    }
    let errors = File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(log(state))?;
    let mut cmd = std::process::Command::new(env::current_exe()?);
    cmd.args(["service", "run"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(errors)
        .current_dir(env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from));
    for k in TERMINAL_VARS {
        cmd.env_remove(k);
    }
    // Detach fully: a new session, and orphaned to init by a second fork,
    // so this terminal closing never reaches it.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            match libc::fork() {
                -1 => Err(io::Error::last_os_error()),
                0 => Ok(()),
                _ => libc::_exit(0),
            }
        });
    }
    cmd.spawn()?.wait()?;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if Conn::open(base).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    anyhow::bail!(
        "koyori service did not start · see {}",
        log(state).display()
    )
}
fn ask(conn: &mut Conn, msg: &ToService) -> Result<Value> {
    conn.send(msg)?;
    match conn.recv(Duration::from_secs(10))? {
        FromService::Reply { value } => Ok(value),
        FromService::Refuse { message, .. } => anyhow::bail!(message),
        _ => anyhow::bail!("unexpected answer"),
    }
}
pub fn status(base: &Path) -> Result<Value> {
    match Conn::open(base) {
        Ok(mut c) => ask(&mut c, &ToService::Status { protocol: PROTOCOL }),
        Err(_) => Ok(json!({"running": false})),
    }
}
/// Stop the service, asking first while turns run unless `yes`.
pub fn stop(base: &Path, yes: bool, restart: bool) -> Result<bool> {
    let Ok(mut c) = Conn::open(base) else {
        return Ok(true);
    };
    let mut force = yes;
    loop {
        let v = ask(
            &mut c,
            &ToService::Stop {
                protocol: PROTOCOL,
                force,
                restart,
            },
        )?;
        if v["stopped"] == true {
            break;
        }
        let turns = v["turns"].as_u64().unwrap_or(0);
        if unsafe { libc::isatty(0) } != 1 {
            eprintln!("{turns} turns are running · pass --yes to stop them");
            return Ok(false);
        }
        eprint!("Stop koyori service? It interrupts {turns} running turns [y/N] ");
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        if !line.trim().eq_ignore_ascii_case("y") {
            return Ok(false);
        }
        force = true;
        c = Conn::open(base)?;
    }
    // Gone when its lock is free.
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        let free = File::options()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(dir(base).join("lock"))
            .is_ok_and(|f| f.try_lock().is_ok());
        if free {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    anyhow::bail!("koyori service did not stop")
}

/// The overlay while the service restarts, in opencode's words.
fn reconnecting(start: Instant) {
    const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    let frame = FRAMES[(start.elapsed().as_millis() / 80) as usize % FRAMES.len()];
    let a = format!("{frame} Restarting service…");
    let b = "Your session will resume automatically.";
    let row = h / 2;
    let col = |s: &str| w.saturating_sub(s.chars().count() as u16) / 2;
    let mut out = io::stdout();
    let _ = crossterm::execute!(
        out,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
        crossterm::cursor::MoveTo(col(&a), row.saturating_sub(1)),
        crossterm::style::Print(&a),
        crossterm::cursor::MoveTo(col(b), row + 1),
        crossterm::style::Print(b),
    );
}
/// A refusal: its message, whether another build answered, its running turns.
type Refusal = (String, bool, usize);
/// Attached: the connection and the session the window shows.
type Attached = std::result::Result<(Conn, String), Refusal>;
const CLOSED: &str = "koyori service closed the connection";
/// Attach to the service as one more window. A service from before windows
/// sent their terminal's colors can't read a hello with them and hangs up:
/// say hello without, so it answers (and is replaced as any other build).
fn connect(
    base: &Path,
    launch: &Launch,
    profile: &theme::Profile,
    editor: &Option<host::Editor>,
    reconnect: bool,
) -> Result<Attached> {
    match hello(base, launch, profile, editor, reconnect) {
        Err(e) if e.to_string() == CLOSED && (profile.canvas, profile.text) != (None, None) => {
            let plain = theme::Profile {
                canvas: None,
                text: None,
                ..profile.clone()
            };
            hello(base, launch, &plain, editor, reconnect)
        }
        attached => attached,
    }
}
fn hello(
    base: &Path,
    launch: &Launch,
    profile: &theme::Profile,
    editor: &Option<host::Editor>,
    reconnect: bool,
) -> Result<Attached> {
    let mut c = Conn::open(base)?;
    let size = crossterm::terminal::size().unwrap_or((80, 24));
    c.send(&ToService::Attach(Box::new(Attach {
        protocol: PROTOCOL,
        build: build(),
        launch: launch.clone(),
        profile: profile.clone(),
        size,
        reconnect,
        editor: editor.clone(),
    })))?;
    match c.recv(Duration::from_secs(30))? {
        FromService::Welcome { session, .. } => Ok(Ok((c, session))),
        FromService::Refuse {
            message,
            mismatch,
            running,
        } => Ok(Err((message, mismatch, running))),
        _ => anyhow::bail!("unexpected answer"),
    }
}
/// `koyori` in a terminal: a window onto the service, started if needed.
/// `editor` is a koyori.nvim float's launch.
pub fn attach(
    base: &Path,
    state: &Path,
    mut launch: Launch,
    mut editor: Option<host::Editor>,
) -> Result<i32> {
    // Its terminal's colors, asked before anything else reads the terminal.
    let mut profile = theme::Profile::from_env();
    let typed = probe::fill(&mut profile);
    ensure(base, state, editor.is_some())?;
    let (mut conn, session) = match connect(base, &launch, &profile, &editor, false)? {
        Ok(c) => c,
        Err((_, true, 0)) => {
            // Another build and nothing running: replace it, as opencode does.
            eprintln!("Restarting koyori service (new version)…");
            stop(base, true, true)?;
            ensure(base, state, true)?;
            match connect(base, &launch, &profile, &editor, false)? {
                Ok(c) => c,
                Err((message, ..)) => anyhow::bail!(message),
            }
        }
        Err((_, true, running)) => {
            eprintln!(
                "koyori service runs another build with {running} running turns · koyori service restart when they finish"
            );
            match connect(base, &launch, &profile, &editor, true)? {
                Ok(c) => c,
                Err((message, ..)) => anyhow::bail!(message),
            }
        }
        Err((message, ..)) => anyhow::bail!(message),
    };
    launch.session = Some(session);
    // A named session exists from now on: coming back reopens it.
    if let Some(e) = &mut editor
        && e.named.is_some()
    {
        e.named = Some(true);
    }
    crossterm::terminal::enable_raw_mode()?;
    KITTY.store(kitty_keys(), std::sync::atomic::Ordering::Relaxed);
    let _restore = Restore;
    enter_tui()?;
    // Keys typed while the terminal answered come first.
    conn.stream.set_nonblocking(false)?;
    for event in typed {
        conn.send(&ToService::Event { event })?;
    }
    let watch_tty = unsafe { libc::isatty(0) } == 1;
    let mut stdout = io::stdout();
    loop {
        match serve_window(&mut conn, &mut stdout, &launch, watch_tty)? {
            Ended::Exit(message, code) => {
                drop(_restore);
                if !message.is_empty() {
                    println!("{message}");
                }
                return Ok(code);
            }
            Ended::Session(name, project) => {
                launch.session = Some(name);
                launch.cwd = project;
            }
            Ended::Lost => {
                let start = Instant::now();
                let mut back = None;
                while start.elapsed() < Duration::from_secs(20) {
                    reconnecting(start);
                    if ensure(base, state, true).is_ok()
                        && let Ok(Ok((c, _))) = connect(base, &launch, &profile, &editor, true)
                    {
                        back = Some(c);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
                let Some(c) = back else {
                    drop(_restore);
                    eprintln!("koyori service stopped · see {}", log(state).display());
                    return Ok(1);
                };
                conn = c;
                let _ = crossterm::execute!(
                    stdout,
                    crossterm::terminal::Clear(crossterm::terminal::ClearType::All)
                );
            }
        }
    }
}
enum Ended {
    Exit(String, i32),
    /// The window moved to this session and project; keep going.
    Session(String, PathBuf),
    /// The service went away or restarts.
    Lost,
}
/// Forward keys and draw frames until the window ends or the service goes.
fn serve_window(
    conn: &mut Conn,
    stdout: &mut io::Stdout,
    launch: &Launch,
    watch_tty: bool,
) -> Result<Ended> {
    use crossterm::event;
    conn.stream.set_nonblocking(true)?;
    loop {
        poll_fds(&[0, conn.stream.as_raw_fd()], 100);
        if watch_tty && hung_up() {
            return Ok(Ended::Exit(String::new(), 0));
        }
        // A send that fails ends the connection, but only after reading what
        // the service said last: a stop's goodbye must not look like a crash.
        let mut broken = false;
        while !broken && event::poll(Duration::ZERO)? {
            let e = event::read()?;
            conn.stream.set_nonblocking(false)?;
            broken = conn.send(&ToService::Event { event: e }).is_err();
            conn.stream.set_nonblocking(true)?;
        }
        let open = conn.fill().unwrap_or(false) && !broken;
        while let Some((kind, payload)) = conn.take()? {
            if kind == OUTPUT {
                stdout.write_all(&payload)?;
                continue;
            }
            match serde_json::from_slice::<FromService>(&payload)? {
                FromService::Job { job } => {
                    leave_tui();
                    let result = job.run(&launch.cwd);
                    crossterm::terminal::enable_raw_mode()?;
                    enter_tui()?;
                    conn.stream.set_nonblocking(false)?;
                    let (ok, message) = match result {
                        Ok(m) => (true, m),
                        Err(e) => (false, e.to_string()),
                    };
                    // If the service went meanwhile, its last word is still to read.
                    let _ = conn.send(&ToService::Done { ok, message });
                    conn.stream.set_nonblocking(true)?;
                }
                FromService::Exit {
                    message,
                    code,
                    reconnect,
                } => {
                    stdout.flush()?;
                    return Ok(if reconnect {
                        Ended::Lost
                    } else {
                        Ended::Exit(message, code)
                    });
                }
                FromService::Session { name, project } => {
                    stdout.flush()?;
                    return Ok(Ended::Session(name, project));
                }
                _ => (),
            }
        }
        stdout.flush()?;
        if !open {
            return Ok(Ended::Lost);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    fn round<T: Serialize + for<'a> Deserialize<'a> + std::fmt::Debug>(v: &T) -> T {
        let frame = json_frame(v);
        assert_eq!(frame[0], JSON);
        assert_eq!(
            u32::from_be_bytes(frame[1..5].try_into().unwrap()) as usize,
            frame.len() - 5
        );
        serde_json::from_slice(&frame[5..]).unwrap()
    }
    #[test]
    fn every_message_crosses_the_socket() {
        let events = [
            Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            Event::Key(KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE)),
            Event::Paste("two\nlines".into()),
            Event::Resize(45, 30),
            Event::FocusLost,
        ];
        for event in events {
            let ToService::Event { event: back } = round(&ToService::Event {
                event: event.clone(),
            }) else {
                panic!()
            };
            assert_eq!(back, event);
        }
        let launch = Launch {
            cwd: "/tmp/repo".into(),
            session: Some("repo".into()),
            harness: Some("claude".into()),
            trust: true,
            ..Default::default()
        };
        let ToService::Attach(back) = round(&ToService::Attach(Box::new(Attach {
            protocol: PROTOCOL,
            build: build(),
            launch,
            profile: theme::Profile::from_env(),
            size: (120, 40),
            reconnect: false,
            editor: Some(host::Editor {
                window: "ab".repeat(16),
                token: Some("cd".repeat(32)),
                named: Some(true),
                gateway: false,
            }),
        }))) else {
            panic!()
        };
        assert_eq!(back.launch.harness().unwrap(), Some(Provider::Claude));
        assert_eq!(back.size, (120, 40));
        let e = back.editor.unwrap();
        assert!(e.owns() && e.named() == Some((true, "ab".repeat(16))));
        for job in [
            input::Outside::Editor("/run/koyori/p.md".into()),
            input::Outside::Install(2),
            input::Outside::Instructions {
                file: "/run/koyori/p-instructions.md".into(),
                edit: Box::new(instructions::Edit {
                    text: instructions::Text::Project(instructions::Role::Agent, "/p/app".into()),
                    path: "/c/projects/app-12345678/agents.md".into(),
                    dir: "/c".into(),
                    before: "<!-- template -->\n".into(),
                }),
            },
        ] {
            let FromService::Job { job: back } = round(&FromService::Job { job: job.clone() })
            else {
                panic!()
            };
            assert_eq!(format!("{back:?}"), format!("{job:?}"));
        }
        round(&ToService::Done {
            ok: false,
            message: "vi exited".into(),
        });
        round(&ToService::Stop {
            protocol: PROTOCOL,
            force: true,
            restart: true,
        });
        round(&FromService::Exit {
            message: "bye".into(),
            code: 0,
            reconnect: true,
        });
        round(&FromService::Refuse {
            message: "no".into(),
            mismatch: true,
            running: 2,
        });
    }
}
