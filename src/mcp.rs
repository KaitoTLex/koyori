//! `koyori mcp`: the stdio MCP server koyori attaches to the agents it runs
//! (JSON-RPC 2.0, one object per line). It relays roster, delegation and
//! result requests to the running instance's control socket for one parent
//! thread and its capability token. Plain threads, no runtime: a reader feeds
//! stdin lines through a channel so a long wait still sees cancellation and EOF.
use super::*;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt},
            net::UnixStream,
        },
    },
    sync::mpsc,
};
const LINE: u64 = 1 << 20;
const WAIT: Duration = Duration::from_secs(6);
const PATIENCE: Duration = Duration::from_secs(50 * 60);
const TASKS: usize = 6;
const ANSWER: usize = 12000;
const TOTAL: usize = 48000;
const CUT: &str = "[truncated]";
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const TOOLS: [&str; 5] = ["agents", "delegate", "check", "propose_todo", "decision"];
/// propose_todo and decision only reach koyori through Claude Code's stream,
/// so the server offers them only when the launch says it records them.
fn notes() -> bool {
    env::var_os("KOYORI_MCP_NOTES").is_some_and(|v| v == "1")
}
fn offered(name: &str) -> bool {
    TOOLS.contains(&name) && (notes() || !matches!(name, "propose_todo" | "decision"))
}
const GUIDE: &str = "koyori can run other coding agents as subagents in this project. Delegate independent subtasks that can run in parallel, such as separate investigations, reviews or changes to different files, and keep tightly coupled work yourself. Each subagent starts with no context from this conversation, so give every task a complete, self-contained description: the goal, relevant paths and facts, constraints, and what to report back. agents lists who is available; delegate waits for all answers unless wait=false, after which check reads them.";
enum Input {
    Line(Vec<u8>),
    Oversized,
}
enum Next {
    Message(Value),
    Idle,
    Eof,
}
enum Fault {
    Down,
    Unsafe,
    /// No complete reply: the request may still have taken effect.
    Lost,
    Odd,
    Refused(String, String),
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Down => f.write_str("koyori is not running"),
            Self::Unsafe => f.write_str("koyori's control socket failed its ownership check"),
            Self::Lost => f.write_str(
                "koyori did not answer in time; the request may still have taken effect",
            ),
            Self::Odd => f.write_str("koyori sent a reply this server does not understand"),
            Self::Refused(code, message) => f.write_str(&explain(code, message)),
        }
    }
}
/// Readable text for a control error code; koyori's message when it adds something.
fn explain(code: &str, message: &str) -> String {
    let known = match code {
        "forbidden" => Some("delegation is not allowed here: bad token or nesting limit"),
        "not_found" => Some("no such thread for this parent"),
        "busy" => Some("too many threads or subagents; try later"),
        "unknown_agent" => Some("unknown agent; call agents for the roster names"),
        "no_agent" => Some("no enabled agent is available"),
        "invalid_args" => Some("koyori rejected the arguments"),
        _ => None,
    };
    let extra = !message.is_empty() && message != code;
    match known {
        Some(text) if extra => format!("{text} ({message})"),
        Some(text) => text.into(),
        None if extra => format!("{code}: {message}"),
        None => code.into(),
    }
}
/// The control socket, the parent thread and its capability.
struct Link {
    socket: PathBuf,
    thread: String,
    token: String,
}
impl Link {
    fn from_env() -> Result<Self> {
        let var = |key: &str| {
            env::var(key)
                .ok()
                .with_context(|| format!("{key} is missing"))
        };
        let socket = PathBuf::from(var("KOYORI_MCP_SOCKET")?);
        ensure!(
            socket.is_absolute() && socket.as_os_str().len() < 108,
            "KOYORI_MCP_SOCKET must be an absolute socket path"
        );
        let thread = var("KOYORI_MCP_THREAD")?;
        ensure!(uuid(&thread), "KOYORI_MCP_THREAD must be a lowercase UUID");
        let token = var("KOYORI_MCP_TOKEN")?;
        ensure!(
            hex(&token, 64),
            "KOYORI_MCP_TOKEN must be 64 lowercase hex characters"
        );
        Ok(Self {
            socket,
            thread,
            token,
        })
    }
    /// One request per connection, with the socket checks of `control::call`.
    fn call(&self, action: &str, mut args: Value) -> Result<Value, Fault> {
        args["token"] = self.token.as_str().into();
        let id = engine::id().replace('-', "");
        let line = format!(
            "{{\"v\":1,\"id\":\"{id}\",\"action\":{},\"args\":{args}}}\n",
            json!(action)
        );
        let uid = unsafe { libc::geteuid() };
        let m = self.socket.symlink_metadata().map_err(|_| Fault::Down)?;
        if !(m.file_type().is_socket() && m.uid() == uid && m.mode() & 0o777 == 0o600) {
            return Err(Fault::Unsafe);
        }
        let s = connect(&self.socket).map_err(|_| Fault::Down)?;
        if peer(&s) != Some(uid) {
            return Err(Fault::Unsafe);
        }
        (&s).write_all(line.as_bytes()).map_err(|_| Fault::Lost)?;
        let mut reply = vec![];
        BufReader::new((&s).take(LINE))
            .read_until(b'\n', &mut reply)
            .map_err(|_| Fault::Lost)?;
        if !reply.ends_with(b"\n") {
            return Err(Fault::Lost);
        }
        let mut v: Value = serde_json::from_slice(&reply).map_err(|_| Fault::Odd)?;
        if v["v"] != 1 || v["id"] != id.as_str() {
            return Err(Fault::Odd);
        }
        let code = plain(&v["error"]["code"], 64);
        match v["ok"].as_bool() {
            Some(true) if v["result"].is_object() => Ok(v["result"].take()),
            Some(false) if !code.is_empty() => {
                Err(Fault::Refused(code, plain(&v["error"]["message"], 400)))
            }
            _ => Err(Fault::Odd),
        }
    }
    fn result(&self, thread: &str) -> Result<Kid, Fault> {
        let r = self.call("result", json!({"thread": thread}))?;
        let mut kid = Kid::read(&r)
            .filter(|k| k.thread == thread)
            .ok_or(Fault::Odd)?;
        kid.fetched = true;
        Ok(kid)
    }
}
/// A stream with 6 s timeouts. Set before connecting, SO_SNDTIMEO also bounds
/// a connect that waits for room in a full listen backlog.
fn connect(path: &Path) -> std::io::Result<UnixStream> {
    let name = path.as_os_str().as_bytes();
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if name.len() >= addr.sun_path.len() {
        return Err(ErrorKind::InvalidInput.into());
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dst, src) in addr.sun_path.iter_mut().zip(name) {
        *dst = libc::c_char::from_ne_bytes([*src]);
    }
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let s = unsafe { UnixStream::from_raw_fd(fd) };
    s.set_read_timeout(Some(WAIT))?;
    s.set_write_timeout(Some(WAIT))?;
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    if unsafe { libc::connect(fd, std::ptr::from_ref(&addr).cast(), len) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(s)
}
fn peer(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let ok = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::from_mut(&mut cred).cast(),
            &mut len,
        )
    } == 0;
    ok.then_some(cred.uid)
}
/// One subagent thread as last reported by koyori.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kid {
    thread: String,
    tab: Option<u64>,
    agent: String,
    state: String,
    answer: String,
    error: Option<String>,
    approvals: u64,
    /// Read through `result`, so answer and error are current.
    fetched: bool,
    /// Lost to a control error.
    fault: bool,
}
impl Kid {
    fn read(v: &Value) -> Option<Self> {
        let state = plain(&v["state"], 32);
        if state.is_empty() {
            return None;
        }
        Some(Self {
            thread: v["thread"].as_str().filter(|t| uuid(t))?.into(),
            tab: v["tab"].as_u64(),
            agent: plain(&v["agent"], 64),
            state,
            answer: v["answer"].as_str().unwrap_or_default().into(),
            error: v["error"]
                .as_str()
                .filter(|e| !e.trim().is_empty())
                .map(str::to_owned),
            approvals: v["approvals"].as_u64().unwrap_or(0),
            ..Self::default()
        })
    }
    fn lost(thread: &str, f: &Fault) -> Self {
        let mut kid = Self {
            thread: thread.into(),
            ..Self::default()
        };
        kid.lose(f);
        kid
    }
    fn lose(&mut self, f: &Fault) {
        self.state = "unknown".into();
        self.error = Some(f.to_string());
        self.fetched = true;
        self.fault = true;
    }
    /// Anything but queued or running ends a wait, even a state this server does not know.
    fn done(&self) -> bool {
        !matches!(self.state.as_str(), "queued" | "running")
    }
    fn settled(&self) -> bool {
        self.fetched && self.done()
    }
    fn head(&self) -> String {
        let agent = if self.agent.is_empty() {
            "?"
        } else {
            self.agent.as_str()
        };
        match self.tab {
            Some(tab) => format!("## #{tab} {agent} · {}", self.state),
            None => format!("## {} · {}", self.thread, self.state),
        }
    }
    fn notes(&self) -> String {
        let mut notes = vec![];
        if let Some(e) = &self.error {
            notes.push(format!("Error: {}", clip(e.trim(), 2000)));
        }
        if !self.done() && self.approvals > 0 {
            notes.push("Paused, waiting for the user's approval in koyori.".into());
        }
        if !self.settled() {
            notes.push(format!(
                "Thread {}: call check with this id for its answer.",
                self.thread
            ));
        } else if self.answer.trim().is_empty() && self.error.is_none() {
            notes.push("(no answer)".into());
        }
        notes.join("\n")
    }
}
struct Server {
    link: Link,
    rx: mpsc::Receiver<Input>,
    /// Requests that arrived during a wait, answered after it in order.
    backlog: VecDeque<Value>,
}
impl Server {
    /// The next message, answering unparsable lines on the way.
    fn receive(&self, until: Option<Instant>) -> Next {
        loop {
            let input = match until {
                None => self.rx.recv().ok(),
                Some(t) => match self
                    .rx
                    .recv_timeout(t.saturating_duration_since(Instant::now()))
                {
                    Err(mpsc::RecvTimeoutError::Timeout) => return Next::Idle,
                    r => r.ok(),
                },
            };
            match input {
                None => return Next::Eof,
                Some(Input::Oversized) => send(failure(Value::Null, -32600, "Request too large")),
                Some(Input::Line(line)) if line.trim_ascii().is_empty() => (),
                Some(Input::Line(line)) => match serde_json::from_slice(&line) {
                    Ok(v) => return Next::Message(v),
                    Err(_) => send(failure(Value::Null, -32700, "Parse error")),
                },
            }
        }
    }
    fn handle(&mut self, v: Value) {
        let id = v
            .get("id")
            .filter(|id| id.is_string() || id.is_number())
            .cloned();
        match (v["method"].as_str(), id) {
            // Notifications get no reply, and this server sends no requests to be answered.
            (Some(_), None) if v.get("id").is_none() => (),
            (None, Some(_)) if v.get("result").is_some() || v.get("error").is_some() => (),
            (Some(method), Some(id)) if v["jsonrpc"] == "2.0" => {
                self.request(method, id, &v["params"])
            }
            (_, id) => send(failure(id.unwrap_or_default(), -32600, "Invalid Request")),
        }
    }
    fn request(&mut self, method: &str, id: Value, params: &Value) {
        let result = match method {
            "initialize" => initialize(params),
            "ping" => json!({}),
            "tools/list" => {
                let all = tools();
                let list: Vec<&Value> = all
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|t| offered(t["name"].as_str().unwrap_or_default()))
                    .collect();
                json!({ "tools": list })
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                if !offered(name) {
                    let message = format!("Unknown tool: {}", plain(&params["name"], 64));
                    return send(failure(id, -32602, &message));
                }
                match self.call(&id, name, params) {
                    Some(result) => result,
                    None => return,
                }
            }
            _ => return send(failure(id, -32601, "Method not found")),
        };
        send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }
    /// A tools/call result; None when the client cancelled the request.
    fn call(&mut self, id: &Value, name: &str, params: &Value) -> Option<Value> {
        let empty = json!({});
        let args = match &params["arguments"] {
            Value::Null => &empty,
            args => args,
        };
        let outcome = match name {
            "agents" => self.agents(args),
            "delegate" => self.delegate(id, &params["_meta"]["progressToken"], args)?,
            "check" => self.check(args),
            "propose_todo" => only(args, &["title"])
                .and_then(|()| bounded(&args["title"], 256, true, "title"))
                .map(|_| "Proposed; the user will review it in koyori's inbox.".to_owned()),
            _ => only(args, &["choice", "reason"])
                .and_then(|()| bounded(&args["choice"], 1024, false, "choice"))
                .and_then(|_| bounded(&args["reason"], 1024, false, "reason"))
                .map(|_| "Recorded.".to_owned()),
        };
        let (text, failed) = match outcome {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        let mut result = json!({"content": [{"type": "text", "text": text}]});
        if failed {
            result["isError"] = true.into();
        }
        Some(result)
    }
    fn agents(&self, args: &Value) -> Result<String, String> {
        only(args, &[])?;
        let r = self
            .link
            .call("agents", json!({"thread": self.link.thread}))
            .map_err(|f| f.to_string())?;
        roster(&r).ok_or_else(|| Fault::Odd.to_string())
    }
    /// Start the tasks and, unless wait=false, wait for them; None when cancelled.
    fn delegate(
        &mut self,
        id: &Value,
        token: &Value,
        args: &Value,
    ) -> Option<Result<String, String>> {
        let (tasks, wait) = match plan(args) {
            Ok(plan) => plan,
            Err(e) => return Some(Err(e)),
        };
        let started = self
            .link
            .call(
                "delegate",
                json!({"thread": self.link.thread, "tasks": tasks}),
            )
            .and_then(|r| children(&r).ok_or(Fault::Odd));
        let mut kids = match started {
            Ok(kids) => kids,
            Err(f) => return Some(Err(f.to_string())),
        };
        let footer = if !wait {
            "Started: call check with these thread ids for their answers."
        } else if self.wait(id, token, &mut kids)? {
            ""
        } else {
            "Stopped waiting after 50 minutes: call check later with the thread ids above."
        };
        let text = render(&kids, footer);
        Some(if kids.iter().any(|k| k.fault) {
            Err(text)
        } else {
            Ok(text)
        })
    }
    /// Poll unfinished subagents until all are done (true) or patience runs
    /// out (false); None when the client cancels request `id`.
    fn wait(&mut self, id: &Value, token: &Value, kids: &mut [Kid]) -> Option<bool> {
        let start = Instant::now();
        let mut shown = 0;
        loop {
            for kid in kids.iter_mut().filter(|k| !k.settled()) {
                match self.link.result(&kid.thread) {
                    Ok(fresh) => *kid = fresh,
                    Err(Fault::Refused(code, _)) if code == "busy" => (),
                    Err(Fault::Lost) => (),
                    Err(f) => kid.lose(&f),
                }
            }
            let settled = kids.iter().filter(|k| k.settled()).count();
            if settled != shown && !token.is_null() {
                progress(token, settled, kids);
            }
            shown = settled;
            if settled == kids.len() {
                return Some(true);
            }
            if start.elapsed() >= PATIENCE {
                return Some(false);
            }
            let until = Instant::now() + pause(start.elapsed());
            loop {
                match self.receive(Some(until)) {
                    Next::Idle => break,
                    Next::Eof => std::process::exit(0),
                    Next::Message(v) => {
                        if self.interrupts(v, id) {
                            return None;
                        }
                    }
                }
            }
        }
    }
    /// A message that arrived while waiting on request `id`: true if it cancels
    /// that request. Pings are answered now, other requests wait their turn.
    fn interrupts(&mut self, v: Value, id: &Value) -> bool {
        if v.get("id").is_none() && v["method"] == "notifications/cancelled" {
            let target = &v["params"]["requestId"];
            if target == id {
                return true;
            }
            self.backlog.retain(|r| r.get("id") != Some(target));
        } else if v["method"] == "ping" {
            self.handle(v);
        } else {
            self.backlog.push_back(v);
        }
        false
    }
    fn check(&self, args: &Value) -> Result<String, String> {
        let mut kids = vec![];
        for thread in threads(args)? {
            kids.push(match self.link.result(&thread) {
                Ok(kid) => kid,
                Err(f @ (Fault::Down | Fault::Unsafe)) => return Err(f.to_string()),
                Err(f) => Kid::lost(&thread, &f),
            });
        }
        let text = render(&kids, "");
        if kids.iter().any(|k| k.fault) {
            Err(text)
        } else {
            Ok(text)
        }
    }
}
pub fn serve() -> Result<()> {
    let link = match Link::from_env() {
        Ok(link) => link,
        Err(e) => {
            eprintln!("koyori mcp: {e}");
            std::process::exit(2)
        }
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || lines(&tx));
    let mut server = Server {
        link,
        rx,
        backlog: VecDeque::new(),
    };
    loop {
        let v = match server.backlog.pop_front() {
            Some(v) => v,
            None => match server.receive(None) {
                Next::Message(v) => v,
                Next::Idle => continue,
                Next::Eof => return Ok(()),
            },
        };
        server.handle(v);
    }
}
/// Stdin lines of at most 1 MiB including LF; the channel closes at EOF.
fn lines(tx: &mpsc::Sender<Input>) {
    let mut stdin = std::io::stdin().lock();
    loop {
        let mut line = vec![];
        if !matches!((&mut stdin).take(LINE).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            return;
        }
        let input = if line.len() as u64 == LINE && !line.ends_with(b"\n") {
            loop {
                line.clear();
                match (&mut stdin).take(LINE).read_until(b'\n', &mut line) {
                    Ok(n) if n > 0 && !line.ends_with(b"\n") => (),
                    _ => break,
                }
            }
            Input::Oversized
        } else {
            Input::Line(line)
        };
        if tx.send(input).is_err() {
            return;
        }
    }
}
fn send(v: Value) {
    let mut out = stdout().lock();
    if writeln!(out, "{v}").and_then(|()| out.flush()).is_err() {
        // Nobody reads the replies any more.
        std::process::exit(0)
    }
}
fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
fn progress(token: &Value, settled: usize, kids: &[Kid]) {
    let total = kids.len();
    let mut message = format!("{settled}/{total} subagents finished");
    let asking = kids.iter().filter(|k| !k.done() && k.approvals > 0).count();
    if asking > 0 {
        message += &format!("; {asking} waiting for the user's approval in koyori");
    }
    let params =
        json!({"progressToken": token, "progress": settled, "total": total, "message": message});
    send(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": params}));
}
/// Between polls: 1 s, then 2 s after the first minute.
fn pause(waited: Duration) -> Duration {
    if waited < Duration::from_secs(60) {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(2)
    }
}
fn initialize(params: &Value) -> Value {
    json!({
        "protocolVersion": version(params["protocolVersion"].as_str().unwrap_or_default()),
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": "koyori", "version": env!("CARGO_PKG_VERSION")},
        "instructions": GUIDE,
    })
}
fn version(asked: &str) -> &'static str {
    VERSIONS
        .into_iter()
        .find(|v| *v == asked)
        .unwrap_or(VERSIONS[0])
}
fn tools() -> Value {
    json!([
        {
            "name": "agents",
            "description": "List the agents koyori can run as subagents (roster name, harness, model and whether each is ready) and how many subagents run at a time. Pass a roster name as agent in delegate to choose one.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "delegate",
            "description": "Run 1 to 6 tasks in parallel, each as a new koyori subagent thread driven by another coding agent (see agents). Use it for independent subtasks that can proceed at the same time, such as separate investigations, reviews or changes to different files; keep tightly coupled work yourself. Subagents share this project directory but start with no context from this conversation, so make every task a complete, self-contained brief: the goal, relevant paths and facts, constraints and exactly what to report back. Never give two subagents the same files to edit. By default this blocks until every subagent finishes and returns all answers; with wait=false it returns their thread ids at once so you can keep working and read the answers later with check.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tasks": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": TASKS,
                        "description": "One entry per subagent; all start at once.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "task": {"type": "string", "minLength": 1, "maxLength": 8000, "description": "Complete, self-contained instructions. The subagent sees nothing else from this conversation."},
                                "agent": {"type": "string", "description": "Roster name from agents, such as \"codex\". Omit it to use the next free subagent."}
                            },
                            "required": ["task"],
                            "additionalProperties": false
                        }
                    },
                    "wait": {"type": "boolean", "default": true, "description": "true (default): block until every subagent finishes and return all answers. false: return the thread ids at once and read the answers later with check."}
                },
                "required": ["tasks"],
                "additionalProperties": false
            }
        },
        {
            "name": "check",
            "description": "Read the state of subagent threads started by delegate, with the answer of each one that has finished. Returns at once; call it again later for any that are still running.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "threads": {"type": "array", "minItems": 1, "maxItems": TASKS, "items": {"type": "string"}, "description": "Thread ids returned by delegate."}
                },
                "required": ["threads"],
                "additionalProperties": false
            }
        },
        {
            "name": "propose_todo",
            "description": "Propose a follow-up todo for the user. It lands in koyori's inbox, where the user accepts or dismisses it; nothing runs automatically.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {"type": "string", "minLength": 1, "maxLength": 256, "description": "One-line title, specific enough to act on later."}
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "decision",
            "description": "Record a notable decision you made, the choice and the reason, in koyori's activity log so the user can review it and veto it if needed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "choice": {"type": "string", "minLength": 1, "maxLength": 1024, "description": "What you decided."},
                    "reason": {"type": "string", "minLength": 1, "maxLength": 1024, "description": "Why, in a sentence or two."}
                },
                "required": ["choice", "reason"],
                "additionalProperties": false
            }
        }
    ])
}
/// No keys beyond `keys`: a misspelled option must not be silently ignored.
fn only(v: &Value, keys: &[&str]) -> Result<(), String> {
    let map = v.as_object().ok_or("arguments must be an object")?;
    match map.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("unexpected argument {k:?}")),
        None => Ok(()),
    }
}
/// A nonblank string of at most `max` characters, on one line if `line`.
fn bounded<'a>(v: &'a Value, max: usize, line: bool, what: &str) -> Result<&'a str, String> {
    v.as_str()
        .filter(|s| {
            !s.trim().is_empty()
                && s.chars().count() <= max
                && !(line && s.chars().any(char::is_control))
        })
        .ok_or_else(|| {
            let kind = if line { "one line" } else { "nonblank text" };
            format!("{what} must be {kind} of 1 to {max} characters")
        })
}
/// delegate's arguments: the tasks for koyori and whether to wait.
fn plan(args: &Value) -> Result<(Vec<Value>, bool), String> {
    only(args, &["tasks", "wait"])?;
    let wait = match &args["wait"] {
        Value::Null => true,
        Value::Bool(wait) => *wait,
        _ => return Err("wait must be true or false".into()),
    };
    let list = args["tasks"]
        .as_array()
        .filter(|l| (1..=TASKS).contains(&l.len()))
        .ok_or("tasks must be a list of 1 to 6 objects like {\"task\": \"...\"}")?;
    let mut tasks = vec![];
    for (i, t) in list.iter().enumerate() {
        only(t, &["task", "agent"]).map_err(|e| format!("tasks[{i}]: {e}"))?;
        let task = bounded(&t["task"], 8000, false, &format!("tasks[{i}].task"))?;
        let mut task = json!({"task": task});
        // koyori rejects nulls in args: leave the agent out instead.
        if !t["agent"].is_null() {
            let agent = bounded(&t["agent"], 64, true, &format!("tasks[{i}].agent"))?;
            task["agent"] = agent.trim().into();
        }
        tasks.push(task);
    }
    Ok((tasks, wait))
}
/// check's arguments: distinct thread ids.
fn threads(args: &Value) -> Result<Vec<String>, String> {
    only(args, &["threads"])?;
    let list = args["threads"]
        .as_array()
        .filter(|l| (1..=TASKS).contains(&l.len()))
        .ok_or("threads must be a list of 1 to 6 thread ids returned by delegate")?;
    let mut ids: Vec<String> = vec![];
    for (i, t) in list.iter().enumerate() {
        let t = t
            .as_str()
            .filter(|t| uuid(t))
            .ok_or_else(|| format!("threads[{i}] is not a thread id returned by delegate"))?;
        if !ids.iter().any(|x| x == t) {
            ids.push(t.into());
        }
    }
    Ok(ids)
}
fn children(r: &Value) -> Option<Vec<Kid>> {
    let list = r["children"]
        .as_array()
        .filter(|l| (1..=TASKS).contains(&l.len()))?;
    list.iter().map(Kid::read).collect()
}
fn roster(r: &Value) -> Option<String> {
    let mut lines = vec![];
    for (i, a) in r["agents"].as_array()?.iter().enumerate() {
        let field = |key: &str, n| Some(plain(&a[key], n)).filter(|s| !s.is_empty());
        let label = field("label", 64).or_else(|| field("harness", 64));
        let model = field("model", 80).unwrap_or_else(|| "default".into());
        let route = field("route", 64)
            .map(|r| format!(" via {r}"))
            .unwrap_or_default();
        let note = field("note", 160).unwrap_or_else(|| {
            let state = match (a["enabled"] == false, a["available"] == false) {
                (true, _) => "disabled",
                (_, true) => "unavailable",
                _ => "ready",
            };
            state.into()
        });
        lines.push(format!(
            "{}. {} — {} · {model}{route} — {note}",
            a["slot"].as_u64().unwrap_or(i as u64 + 1),
            field("name", 64).unwrap_or_else(|| "?".into()),
            label.unwrap_or_else(|| "?".into()),
        ));
    }
    if lines.is_empty() {
        lines.push("No agents are configured.".into());
    }
    if let Some(n) = r["max_subagents"].as_u64() {
        lines.push(format!("Subagents run {n} at a time."));
    }
    if r["can_delegate"] == false {
        let depth = match r["depth"].as_u64() {
            Some(d) if d > 0 => format!(" (nesting depth {d})"),
            _ => String::new(),
        };
        lines.push(format!(
            "Delegation is not available from this thread{depth}; do the work yourself."
        ));
    }
    Some(lines.join("\n"))
}
/// One section per subagent; the answers share what the headings and notes leave of the budget.
fn render(kids: &[Kid], footer: &str) -> String {
    let parts: Vec<(String, String)> = kids.iter().map(|k| (k.head(), k.notes())).collect();
    let answers: Vec<&str> = kids.iter().map(|k| k.answer.trim()).collect();
    let fixed: usize = parts
        .iter()
        .map(|(head, notes)| head.chars().count() + notes.chars().count() + 4)
        .sum();
    let lens: Vec<usize> = answers.iter().map(|a| a.chars().count()).collect();
    let limits = shares(&lens, TOTAL.saturating_sub(fixed + footer.chars().count()));
    let mut out = String::new();
    for (((head, notes), answer), limit) in parts.iter().zip(answers).zip(limits) {
        out += head;
        out.push('\n');
        for part in [clip(answer, limit).as_str(), notes.as_str()] {
            if !part.is_empty() {
                out += part;
                out.push('\n');
            }
        }
        out.push('\n');
    }
    out += footer;
    clip(out.trim_end(), TOTAL)
}
/// Split `budget` chars over answers of these lengths, at most ANSWER each;
/// short answers go first, so long ones get what the short ones leave.
fn shares(lens: &[usize], budget: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by_key(|&i| lens[i]);
    let mut left = budget;
    let mut out = vec![0; lens.len()];
    for (k, &i) in order.iter().enumerate() {
        out[i] = lens[i].min(ANSWER).min(left / (lens.len() - k));
        left -= out[i];
    }
    out
}
/// At most `max` chars: the start and the larger end, the cut marked.
fn clip(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.into();
    }
    let mark = format!("\n{CUT}\n");
    let keep = max.saturating_sub(mark.len());
    if keep == 0 {
        return CUT.into();
    }
    let head = keep / 4;
    let at = |k: usize| s.char_indices().nth(k).map_or(s.len(), |(i, _)| i);
    format!("{}{mark}{}", &s[..at(head)], &s[at(n - (keep - head))..])
}
/// One printable line, bounded.
fn plain(v: &Value, n: usize) -> String {
    let s: String = v
        .as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(n)
        .collect();
    s.trim().into()
}
/// A lowercase hyphenated UUID, as koyori names threads.
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "0f6f1c2e-5b1d-4c2e-9f7a-0123456789ab";
    fn kid(tab: u64, state: &str, answer: &str) -> Kid {
        Kid {
            thread: A.into(),
            tab: Some(tab),
            agent: "codex".into(),
            state: state.into(),
            answer: answer.into(),
            fetched: true,
            ..Kid::default()
        }
    }
    #[test]
    fn identifiers() {
        assert!(uuid(A));
        for bad in [
            "",
            "11111111-2222-4333-8444-55555555555",
            "11111111-2222-4333-8444-5555555555555",
            "11111111-2222-4333-8444-55555555555A",
            "11111111-2222-4333-8444-55555555555g",
            "11111111222224333-8444-555555555555-",
            "../11111-2222-4333-8444-555555555555",
        ] {
            assert!(!uuid(bad), "{bad}");
        }
        assert!(hex(&"0123456789abcdef".repeat(4), 64));
        assert!(!hex(&"0123456789ABCDEF".repeat(4), 64));
        assert!(!hex(&"0".repeat(63), 64));
        assert!(!hex(&"g".repeat(64), 64));
    }
    #[test]
    fn negotiates_versions() {
        for v in VERSIONS {
            assert_eq!(version(v), v);
        }
        assert_eq!(version("2099-01-01"), "2025-06-18");
        assert_eq!(version(""), "2025-06-18");
        let init = initialize(&json!({"protocolVersion": "2024-11-05"}));
        assert_eq!(init["protocolVersion"], "2024-11-05");
        assert_eq!(
            init["capabilities"],
            json!({"tools": {"listChanged": false}})
        );
        assert_eq!(init["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    }
    #[test]
    fn lists_tools() {
        let tools = tools();
        let tools = tools.as_array().unwrap();
        let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, TOOLS);
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert_eq!(t["inputSchema"]["additionalProperties"], false);
            assert!(t["description"].as_str().unwrap().len() > 80);
        }
    }
    #[test]
    fn validates_arguments() {
        let (tasks, wait) = plan(
            &json!({"tasks": [{"task": "a", "agent": " codex "}, {"task": "b", "agent": null}]}),
        )
        .unwrap();
        assert_eq!(
            tasks,
            [json!({"task": "a", "agent": "codex"}), json!({"task": "b"})]
        );
        assert!(wait);
        assert!(
            !plan(&json!({"tasks": [{"task": "a"}], "wait": false}))
                .unwrap()
                .1
        );
        assert!(plan(&json!({"tasks": [{"task": "é".repeat(8000)}]})).is_ok());
        for bad in [
            json!(null),
            json!({}),
            json!({"tasks": []}),
            json!({"tasks": vec![json!({"task": "a"}); 7]}),
            json!({"tasks": "a"}),
            json!({"tasks": [{"task": "x".repeat(8001)}]}),
            json!({"tasks": [{"task": " \n"}]}),
            json!({"tasks": [{"task": "a", "model": "x"}]}),
            json!({"tasks": [{"task": "a", "agent": ""}]}),
            json!({"tasks": [{"task": "a", "agent": "co\ndex"}]}),
            json!({"tasks": [{"task": "a"}], "wait": "no"}),
            json!({"tasks": [{"task": "a"}], "verbose": true}),
        ] {
            assert!(plan(&bad).is_err(), "{bad}");
        }
        assert_eq!(threads(&json!({"threads": [A, A]})).unwrap(), [A]);
        for bad in [
            json!({"threads": []}),
            json!({"threads": [A.to_uppercase()]}),
            json!({"threads": [3]}),
            json!({"threads": vec![A; 7]}),
            json!({"thread": [A]}),
        ] {
            assert!(threads(&bad).is_err(), "{bad}");
        }
        assert!(bounded(&json!("Fix the parser"), 256, true, "title").is_ok());
        assert!(bounded(&json!("a\nb"), 1024, false, "reason").is_ok());
        for bad in [json!("a\nb"), json!("x".repeat(257)), json!(" "), json!(5)] {
            assert!(bounded(&bad, 256, true, "title").is_err(), "{bad}");
        }
        assert_eq!(only(&json!({}), &[]), Ok(()));
        assert!(only(&json!({"x": 1}), &[]).is_err());
    }
    #[test]
    fn explains_errors() {
        assert_eq!(
            explain("forbidden", "forbidden"),
            "delegation is not allowed here: bad token or nesting limit"
        );
        assert_eq!(
            explain("busy", ""),
            "too many threads or subagents; try later"
        );
        assert_eq!(
            explain("no_agent", "no_agent"),
            "no enabled agent is available"
        );
        assert_eq!(
            explain("unknown_agent", "gpt"),
            "unknown agent; call agents for the roster names (gpt)"
        );
        assert_eq!(explain("storage", "disk full"), "storage: disk full");
        assert_eq!(explain("stale", "stale"), "stale");
        assert_eq!(Fault::Down.to_string(), "koyori is not running");
    }
    #[test]
    fn reads_children() {
        assert!(Kid::read(&json!({"thread": "x", "state": "running"})).is_none());
        assert!(Kid::read(&json!({"thread": A})).is_none());
        let k = Kid::read(
            &json!({"thread": A, "tab": 3, "agent": "codex", "state": "completed",
            "answer": "ok", "error": null, "approvals": 0}),
        )
        .unwrap();
        assert!(k.done() && !k.fetched && k.error.is_none() && k.tab == Some(3));
        assert!(
            Kid::read(&json!({"thread": A, "state": "blocked"}))
                .unwrap()
                .done()
        );
        assert!(
            !Kid::read(&json!({"thread": A, "state": "queued"}))
                .unwrap()
                .done()
        );
        assert!(children(&json!({"children": []})).is_none());
        assert!(children(&json!({"children": [{"thread": A, "state": "running"}, {}]})).is_none());
        assert_eq!(pause(Duration::from_secs(59)), Duration::from_secs(1));
        assert_eq!(pause(Duration::from_secs(60)), Duration::from_secs(2));
    }
    #[test]
    fn clips_text() {
        assert_eq!(clip("short", 10), "short");
        let long = format!("HEAD{}TAIL", "é".repeat(20000));
        let c = clip(&long, ANSWER);
        assert_eq!(c.chars().count(), ANSWER);
        assert!(c.starts_with("HEAD") && c.ends_with("TAIL") && c.contains(CUT));
        assert_eq!(clip(&long, 5), CUT);
        assert_eq!(shares(&[10, 50000, 20], 30000), [10, 12000, 20]);
        assert_eq!(shares(&[50000; 6], TOTAL), [8000; 6]);
        assert_eq!(shares(&[50000, 50000], 10000), [5000, 5000]);
    }
    #[test]
    fn renders_sections() {
        let mut failed = kid(4, "failed", "partial\n");
        failed.agent = "claude".into();
        failed.error = Some("boom".into());
        let mut asking = kid(5, "running", "");
        asking.approvals = 1;
        let fresh = Kid::read(&json!({"thread": A, "tab": 6, "agent": "agy", "state": "queued"}));
        let text = render(
            &[
                kid(3, "completed", "\nAnswer A\n"),
                failed,
                asking,
                fresh.unwrap(),
            ],
            "",
        );
        assert_eq!(
            text,
            format!(
                "## #3 codex · completed\nAnswer A\n\n## #4 claude · failed\npartial\nError: boom\n\n\
                 ## #5 codex · running\nPaused, waiting for the user's approval in koyori.\n\
                 Thread {A}: call check with this id for its answer.\n\n\
                 ## #6 agy · queued\nThread {A}: call check with this id for its answer."
            )
        );
        let lost = render(&[Kid::lost(A, &Fault::Down)], "");
        assert_eq!(
            lost,
            format!("## {A} · unknown\nError: koyori is not running")
        );
        let empty = render(&[kid(1, "completed", " ")], "Footer.");
        assert_eq!(empty, "## #1 codex · completed\n(no answer)\n\nFooter.");
        let one = render(&[kid(1, "completed", &"y".repeat(50000))], "");
        assert_eq!(
            one.chars().count(),
            "## #1 codex · completed\n".chars().count() + ANSWER
        );
        let many: Vec<Kid> = (1..=6)
            .map(|i| kid(i, "completed", &"x".repeat(50000)))
            .collect();
        let text = render(&many, "");
        assert!(text.chars().count() <= TOTAL);
        assert_eq!(text.matches(CUT).count(), 6);
        for i in 1..=6 {
            assert!(text.contains(&format!("## #{i} codex · completed\n")));
        }
    }
    #[test]
    fn renders_roster() {
        let r = json!({"agents": [
            {"slot": 1, "name": "claude", "harness": "claude", "label": "Claude Code", "model": "sonnet",
             "route": null, "enabled": true, "available": true, "note": "ready"},
            {"slot": 2, "name": "codex", "harness": "codex", "label": "Codex", "model": null,
             "route": "openrouter", "enabled": true, "available": false, "note": "not\ninstalled"},
            {"slot": 3, "name": "agy", "harness": "agy", "label": "Antigravity", "model": null,
             "route": null, "enabled": false, "available": true}
        ], "max_subagents": 3, "depth": 0, "can_delegate": true});
        assert_eq!(
            roster(&r).unwrap(),
            "1. claude — Claude Code · sonnet — ready\n\
             2. codex — Codex · default via openrouter — not installed\n\
             3. agy — Antigravity · default — disabled\n\
             Subagents run 3 at a time."
        );
        let r = json!({"agents": [], "max_subagents": 2, "depth": 1, "can_delegate": false});
        assert_eq!(
            roster(&r).unwrap(),
            "No agents are configured.\nSubagents run 2 at a time.\n\
             Delegation is not available from this thread (nesting depth 1); do the work yourself."
        );
        assert!(roster(&json!({})).is_none());
    }
}
