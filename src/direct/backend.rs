//! Where Direct's completions come from. A model ID is BACKEND/MODEL:
//! `claude/…` and `opencode/…` run the installed CLI as a plain model pipe
//! (its tools, agent loop and system prompt off; it keeps its own login),
//! and any other backend is an HTTP route (http.rs). Each pipe lives for one
//! turn: one process, one more user message per step of the loop.
use super::*;
use serde_json::{Value as V, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
};

#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub cost: Option<f64>,
    /// Tokens in context after this step, and the model's window.
    pub context: Option<u64>,
    pub window: Option<u64>,
    /// The backend reported token counts.
    pub known: bool,
}
impl Usage {
    pub fn add(&mut self, u: &Usage) {
        self.input += u.input;
        self.output += u.output;
        self.cached += u.cached;
        if let Some(c) = u.cost {
            self.cost = Some(self.cost.unwrap_or(0.0) + c);
        }
        if u.context.is_some() {
            self.context = u.context;
        }
        if u.window.is_some() {
            self.window = u.window;
        }
        self.known |= u.known;
    }
}
pub struct Reply {
    pub text: String,
    pub usage: Usage,
    /// Why the model stopped, when it wasn't the end of its answer.
    pub stopped: Option<String>,
}
/// Streams a reply while it arrives.
pub trait Sink {
    fn text(&mut self, chunk: &str);
    fn thought(&mut self, chunk: &str);
    /// The turn was cancelled: stop now.
    fn stopped(&mut self) -> bool;
    /// The model the backend says is answering.
    fn model(&mut self, _name: &str) {}
}
/// The turn was cancelled while a backend answered.
#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}
impl std::error::Error for Cancelled {}
/// A resumed CLI session that its CLI no longer has: start a new one.
#[derive(Debug)]
pub struct Gone;
impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the CLI session is gone")
    }
}
impl std::error::Error for Gone {}

pub enum Target {
    Claude { exe: PathBuf, model: Option<String> },
    OpenCode { exe: PathBuf, model: Option<String> },
    Http(http::Target),
}
impl Target {
    /// The backend's name: the part before the first slash of a model ID.
    pub fn backend(&self) -> &str {
        match self {
            Self::Claude { .. } => "claude",
            Self::OpenCode { .. } => "opencode",
            Self::Http(h) => &h.name,
        }
    }
    /// A CLI pipe keeps its own session across turns.
    pub fn pipe(&self) -> bool {
        !matches!(self, Self::Http(_))
    }
}
fn known_backends(cfg: &config::Config) -> String {
    let names: Vec<String> = direct::backends(cfg).into_iter().map(|b| b.name).collect();
    if names.is_empty() {
        "none is set up: log in to Claude Code or OpenCode, or /connect an API key".into()
    } else {
        format!("available here: {}", names.join(", "))
    }
}
/// The backend and model a Direct model ID names.
pub fn resolve(cfg: &config::Config, id: &str) -> Result<Target> {
    let Some((backend, model)) = id
        .split_once('/')
        .filter(|(b, m)| !b.is_empty() && !m.is_empty())
    else {
        anyhow::bail!(
            "{id:?} isn't a Direct model: use BACKEND/MODEL such as claude/sonnet, opencode/PROVIDER/MODEL or ROUTE/MODEL (/model lists them; {})",
            known_backends(cfg)
        );
    };
    ensure!(catalog::valid(id), "{id:?} isn't a valid model ID");
    let model = (model != "default").then(|| model.to_owned());
    match backend {
        "claude" => Ok(Target::Claude {
            exe: direct::claude_path(cfg).context(
                "Claude Code isn't installed · /connect installs it, or pick another Direct model",
            )?,
            model,
        }),
        "opencode" => Ok(Target::OpenCode {
            exe: harness::find("opencode", None).context(
                "OpenCode isn't installed · /connect installs it, or pick another Direct model",
            )?,
            model,
        }),
        name => {
            let model = model.with_context(|| format!("{id}: name a model of {name}"))?;
            let endpoint = match cfg.gateways.get(name) {
                Some(route) => route.endpoint(name, &model)?,
                None => {
                    let e = direct::ENV.iter().find(|e| e.name == name);
                    let route = direct::env_route(cfg, name).with_context(|| match e {
                        Some(e) => format!("{name} needs {} in koyori's environment (then `koyori service restart` from that shell), or /connect it", e.var),
                        None => format!("no Direct backend named {name} · {}", known_backends(cfg)),
                    })?;
                    let mut endpoint = route.endpoint(name, &model)?;
                    // A provider key from the environment is an API key, not a gateway token.
                    if name == "anthropic" {
                        endpoint.bearer = false;
                    }
                    endpoint
                }
            };
            Ok(Target::Http(http::Target {
                name: name.to_owned(),
                model,
                endpoint,
            }))
        }
    }
}
/// The variables every CLI pipe gets: what it needs to find its own login.
fn base_env(cmd: &mut Command) {
    cmd.env_clear();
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
}
/// A child speaking newline-delimited JSON: its lines arrive on a channel,
/// so the loop can watch for a cancelled turn meanwhile.
pub struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: mpsc::Receiver<Vec<u8>>,
    err: Arc<Mutex<Vec<u8>>>,
    what: &'static str,
}
impl Proc {
    pub fn spawn(cmd: &mut Command, what: &'static str) -> Result<Self> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("could not start {what}"))?;
        let stdout = child.stdout.take().context("stdout")?;
        let stderr = child.stderr.take().context("stderr")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut line = vec![];
                match (&mut r).take(8 << 20).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let err = Arc::new(Mutex::new(vec![]));
        let sink = err.clone();
        std::thread::spawn(move || {
            let mut r = stderr;
            let mut buf = [0u8; 4096];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut e = sink.lock().unwrap_or_else(|p| p.into_inner());
                e.extend_from_slice(&buf[..n]);
                let len = e.len();
                if len > 8192 {
                    e.drain(..len - 8192);
                }
            }
        });
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            rx,
            err,
            what,
        })
    }
    pub fn send(&mut self, v: &V) -> Result<()> {
        let stdin = self.stdin.as_mut().context("input closed")?;
        writeln!(stdin, "{v}")
            .and_then(|()| stdin.flush())
            .map_err(|_| anyhow::anyhow!("{} stopped reading{}", self.what, self.tail()))
    }
    /// The next JSON line; None when the output ended.
    pub fn next(&mut self, sink: &mut dyn Sink, until: Option<Instant>) -> Result<Option<V>> {
        loop {
            if sink.stopped() {
                return Err(Cancelled.into());
            }
            if until.is_some_and(|t| Instant::now() > t) {
                anyhow::bail!("{} didn't answer in time{}", self.what, self.tail());
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    if line.trim_ascii().is_empty() {
                        continue;
                    }
                    match serde_json::from_slice(&line) {
                        Ok(v) => return Ok(Some(v)),
                        // Stray non-JSON output: not protocol.
                        Err(_) => continue,
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    }
    /// The last line the child wrote to stderr, for errors.
    pub fn tail(&self) -> String {
        // Give the reader a moment to collect what the child said on its way out.
        std::thread::sleep(Duration::from_millis(30));
        let e = self.err.lock().unwrap_or_else(|p| p.into_inner());
        let text = String::from_utf8_lossy(&e);
        match text.lines().rev().find(|l| !l.trim().is_empty()) {
            Some(l) => format!(": {}", wire::oneline(l.trim(), 300)),
            None => String::new(),
        }
    }
    /// Close its input and give it a moment to finish, then stop it.
    pub fn finish(&mut self, grace: Duration) {
        self.stdin.take();
        let until = Instant::now() + grace;
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for Proc {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// Errors that mean "sign in": the CLI's login or the provider's key.
fn auth(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "login",
        "log in",
        "logged in",
        "api key",
        "apikey",
        "authenticat",
        "unauthorized",
        "401",
        "oauth",
        "credential",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// Claude Code as a model pipe: `claude -p` over stream-json with no tools,
/// no MCP servers, no settings or slash commands, and koyori's system prompt.
pub struct Claude {
    p: Proc,
    pub session: Option<String>,
    resumed: bool,
    started: bool,
    /// Claude reports the session's cost so far after each step.
    spent: f64,
}
impl Claude {
    pub fn open(
        exe: &Path,
        model: Option<&str>,
        effort: Option<&str>,
        system: &str,
        resume: Option<&str>,
        cwd: &Path,
    ) -> Result<Self> {
        let mut cmd = Command::new(exe);
        base_env(&mut cmd);
        if let Some(v) = env::var_os("CLAUDE_CONFIG_DIR") {
            cmd.env("CLAUDE_CONFIG_DIR", v);
        }
        cmd.current_dir(cwd)
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .args([
                "-p",
                "--verbose",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--tools",
                "",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--disable-slash-commands",
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
                // koyori's prompt as it is now, also in a resumed session.
                "--system-prompt-snapshot",
                "off",
                "--system-prompt",
            ])
            .arg(system);
        if let Some(m) = model {
            cmd.arg("--model").arg(m);
        }
        if let Some(e) = effort.filter(|e| wire::EFFORTS.contains(e)) {
            cmd.arg("--effort").arg(e);
        }
        if let Some(s) = resume {
            cmd.arg("--resume").arg(s);
        }
        Ok(Self {
            p: Proc::spawn(&mut cmd, "Claude Code")?,
            session: resume.map(str::to_owned),
            resumed: resume.is_some(),
            started: false,
            spent: 0.0,
        })
    }
    pub fn step(&mut self, text: &str, sink: &mut dyn Sink) -> Result<Reply> {
        self.p.send(&json!({"type":"user","message":{"role":"user","content":text},"parent_tool_use_id":null,"session_id":""}))?;
        let mut streamed = String::new();
        let mut usage = Usage::default();
        loop {
            let Some(v) = self.p.next(sink, None)? else {
                if self.resumed && !self.started {
                    return Err(Gone.into());
                }
                let tail = self.p.tail();
                if auth(&tail) {
                    anyhow::bail!(
                        "Claude Code isn't signed in{tail} · run `claude` in a terminal and log in; Direct uses Claude Code's own login"
                    );
                }
                anyhow::bail!("Claude Code exited before answering{tail}");
            };
            match v["type"].as_str().unwrap_or_default() {
                "system" if v["subtype"] == "init" => {
                    // Direct's guarantee: the CLI offers the model no tools of its own.
                    if let Some(tools) = v["tools"].as_array().filter(|t| !t.is_empty()) {
                        let names: Vec<String> = tools
                            .iter()
                            .take(8)
                            .map(|t| wire::oneline(t.as_str().unwrap_or("?"), 40))
                            .collect();
                        anyhow::bail!(
                            "Claude Code still offered tools ({}); Direct runs it only without any",
                            names.join(", ")
                        );
                    }
                    if let Some(servers) = v["mcp_servers"].as_array().filter(|s| !s.is_empty()) {
                        anyhow::bail!(
                            "Claude Code loaded {} MCP server(s); Direct runs it only without any",
                            servers.len()
                        );
                    }
                    self.started = true;
                    if let Some(s) = v["session_id"]
                        .as_str()
                        .filter(|s| engine::valid_protocol_id(s))
                    {
                        self.session = Some(s.to_owned());
                    }
                    if let Some(m) = v["model"].as_str().filter(|m| catalog::valid(m)) {
                        sink.model(m);
                    }
                }
                "stream_event" => {
                    let d = &v["event"]["delta"];
                    match d["type"].as_str() {
                        Some("text_delta") => {
                            let t = d["text"].as_str().unwrap_or_default();
                            streamed.push_str(t);
                            sink.text(t);
                        }
                        Some("thinking_delta") => {
                            sink.thought(d["thinking"].as_str().unwrap_or_default())
                        }
                        _ => (),
                    }
                    if v["event"]["type"] == "error" {
                        anyhow::bail!(
                            "Claude Code: {}",
                            wire::oneline(
                                v["event"]["error"]["message"]
                                    .as_str()
                                    .unwrap_or("stream error"),
                                300
                            )
                        );
                    }
                }
                "assistant" => {
                    self.started = true;
                    let mut full = String::new();
                    for b in v["message"]["content"].as_array().into_iter().flatten() {
                        match b["type"].as_str() {
                            Some("text") => full.push_str(b["text"].as_str().unwrap_or_default()),
                            Some("tool_use") => anyhow::bail!(
                                "Claude Code tried to use its tool {}; Direct runs it without tools",
                                wire::oneline(b["name"].as_str().unwrap_or("?"), 40)
                            ),
                            _ => (),
                        }
                    }
                    if let Some(rest) = full
                        .strip_prefix(streamed.as_str())
                        .filter(|r| !r.is_empty())
                    {
                        sink.text(rest);
                        streamed = full;
                    } else if streamed.is_empty() && !full.is_empty() {
                        sink.text(&full);
                        streamed = full;
                    }
                }
                "result" => {
                    let said = v["result"].as_str().unwrap_or_default();
                    if v["is_error"] == true || v["subtype"] != "success" {
                        let what = if said.is_empty() {
                            v["subtype"].as_str().unwrap_or("error").to_owned()
                        } else {
                            wire::oneline(said, 300)
                        };
                        if self.resumed
                            && !self.started
                            && what.to_lowercase().contains("no conversation found")
                        {
                            return Err(Gone.into());
                        }
                        if auth(&what) {
                            anyhow::bail!(
                                "Claude Code isn't signed in ({what}) · run `claude` in a terminal and log in; Direct uses Claude Code's own login"
                            );
                        }
                        anyhow::bail!("Claude Code: {what}");
                    }
                    if let Some(rest) = said
                        .strip_prefix(streamed.as_str())
                        .filter(|r| !r.is_empty())
                    {
                        sink.text(rest);
                        streamed = said.to_owned();
                    } else if streamed.is_empty() {
                        sink.text(said);
                        streamed = said.to_owned();
                    }
                    let u = &v["usage"];
                    let n = |x: &V| x.as_u64().unwrap_or(0);
                    usage.input = n(&u["input_tokens"]);
                    usage.output = n(&u["output_tokens"]);
                    usage.cached =
                        n(&u["cache_read_input_tokens"]) + n(&u["cache_creation_input_tokens"]);
                    usage.known = u.is_object();
                    usage.context = Some(usage.input + usage.cached + usage.output);
                    usage.window = v["modelUsage"]
                        .as_object()
                        .into_iter()
                        .flat_map(|m| m.values())
                        .filter_map(|m| m["contextWindow"].as_u64())
                        .max();
                    if let Some(total) = v["total_cost_usd"]
                        .as_f64()
                        .filter(|c| c.is_finite() && *c >= 0.0)
                    {
                        let step = if total >= self.spent {
                            total - self.spent
                        } else {
                            total
                        };
                        self.spent = total;
                        usage.cost = Some(step);
                    }
                    return Ok(Reply {
                        text: streamed,
                        usage,
                        stopped: None,
                    });
                }
                "control_request" => {
                    // Nothing should ask with no tools; refuse whatever does.
                    let id = v["request_id"].clone();
                    self.p.send(&json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{"behavior":"deny","message":"koyori's Direct agent runs Claude Code without tools"}}}))?;
                }
                _ => (),
            }
        }
    }
    pub fn close(&mut self) {
        self.p.finish(Duration::from_secs(5));
    }
}

/// OpenCode's agent that Direct selects: koyori's system prompt, and a rule
/// that denies every action, so OpenCode removes all of its tools from the
/// model's list (a wholly denied tool isn't offered).
pub const OPENCODE_AGENT: &str = "koyori-direct";
/// The inline config for an OpenCode pipe: the user's own, plus that agent
/// as the default and no title agent (no extra request per session).
pub fn opencode_config(own: Option<&str>, system: &str) -> Result<String> {
    let mut doc = match own.filter(|c| !c.trim().is_empty()) {
        Some(c) => serde_json::from_str::<V>(c)
            .ok()
            .filter(|d| d.is_object() && (d["agents"].is_null() || d["agents"].is_object()))
            .context("OPENCODE_CONFIG_CONTENT isn't a JSON object koyori can add its agent to · unset it to use OpenCode models in Direct")?,
        None => json!({}),
    };
    if doc["agents"].is_null() {
        doc["agents"] = json!({});
    }
    doc["agents"][OPENCODE_AGENT] = json!({
        "system": system,
        "mode": "primary",
        "description": "koyori Direct: koyori's own agent loop; OpenCode only supplies the model",
        "permissions": [{"action":"*","resource":"*","effect":"deny"}],
    });
    doc["agents"]["title"] = json!({"disabled": true});
    doc["default_agent"] = json!(OPENCODE_AGENT);
    Ok(doc.to_string())
}
/// OpenCode as a model pipe: `opencode acp` with koyori's agent, which has
/// no tools, as the session's mode.
pub struct OpenCode {
    p: Proc,
    next: u64,
    pub session: String,
    options: V,
    /// The session's cost so far, as OpenCode reports it.
    spent: Option<f64>,
}
/// A `select` option: its id, current value and (value, name) choices.
type Select = (String, String, Vec<(String, String)>);
/// The first `select` option `pick` takes.
fn select(options: &V, pick: impl Fn(&V) -> bool) -> Option<Select> {
    let o = options
        .as_array()?
        .iter()
        .find(|o| o["type"] == "select" && pick(o))?;
    let values = o["options"]
        .as_array()?
        .iter()
        .flat_map(|x| match x["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![x],
        })
        .filter_map(|x| {
            Some((
                x["value"].as_str()?.to_owned(),
                x["name"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect();
    Some((
        o["id"].as_str()?.to_owned(),
        o["currentValue"].as_str().unwrap_or_default().to_owned(),
        values,
    ))
}
impl OpenCode {
    /// Start `opencode acp`, then resume `resume` or create a session, and
    /// select koyori's agent, the model and the effort. The bool says the
    /// session is new (a resumed one that OpenCode lost is replaced).
    pub fn open(
        exe: &Path,
        model: Option<&str>,
        effort: Option<&str>,
        system: &str,
        resume: Option<&str>,
        cwd: &Path,
        sink: &mut dyn Sink,
    ) -> Result<(Self, bool)> {
        let mut cmd = Command::new(exe);
        base_env(&mut cmd);
        cmd.current_dir(cwd)
            .envs(Provider::OpenCode.passed_env())
            .arg("acp");
        let own = env::var("OPENCODE_CONFIG_CONTENT").ok();
        cmd.env(
            "OPENCODE_CONFIG_CONTENT",
            opencode_config(own.as_deref(), system)?,
        );
        let mut me = Self {
            p: Proc::spawn(&mut cmd, "OpenCode")?,
            next: 0,
            session: String::new(),
            options: V::Null,
            spent: None,
        };
        let init = me.call(
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},"clientInfo":{"name":"koyori-direct","version":env!("CARGO_PKG_VERSION")}}),
            sink,
        )?;
        ensure!(
            init["protocolVersion"] == 1,
            "OpenCode speaks another ACP version"
        );
        let folder = cwd.to_str().context("non-UTF8 project")?;
        let mut fresh = true;
        if let Some(s) = resume {
            match me.call(
                "session/resume",
                json!({"sessionId":s,"cwd":folder,"mcpServers":[]}),
                sink,
            ) {
                Ok(r) => {
                    me.session = s.to_owned();
                    me.options = r["configOptions"].clone();
                    fresh = false;
                }
                Err(e) if e.is::<Cancelled>() => return Err(e),
                Err(_) => (),
            }
        }
        if fresh {
            let r = me.call("session/new", json!({"cwd":folder,"mcpServers":[]}), sink)?;
            me.session = r["sessionId"]
                .as_str()
                .filter(|s| engine::valid_protocol_id(s))
                .context("OpenCode sent no session ID")?
                .to_owned();
            me.options = r["configOptions"].clone();
        }
        // Never run on another agent: OpenCode's own have tools.
        let (mode, current, modes) = select(&me.options, |o| o["category"] == "mode")
            .context("OpenCode offers no agent choice; Direct can't run it without tools")?;
        if current != OPENCODE_AGENT {
            ensure!(
                modes.iter().any(|m| m.0 == OPENCODE_AGENT),
                "OpenCode didn't load koyori's tool-less agent (is OPENCODE_CONFIG_CONTENT overridden?); Direct won't run its default agent"
            );
            me.set(&mode, OPENCODE_AGENT, sink)?;
            let now = select(&me.options, |o| o["category"] == "mode").map(|m| m.1);
            ensure!(
                now.as_deref() == Some(OPENCODE_AGENT),
                "OpenCode didn't switch to koyori's tool-less agent"
            );
        }
        if let Some(m) = model {
            let (id, current, models) = select(&me.options, |o| o["category"] == "model")
                .context("OpenCode offers no model choice")?;
            if current != m {
                ensure!(
                    models.iter().any(|x| x.0 == m),
                    "OpenCode doesn't offer the model {m} · `opencode models` lists them, /model too"
                );
                me.set(&id, m, sink)?;
            }
        }
        if let Some(want) = effort
            && let Some((id, current, levels)) =
                select(&me.options, |o| o["category"] == "thought_level")
            && let Some(value) = wire::nearest(want, &levels)
            && value != current
        {
            // A level it turns down leaves the model's default.
            let _ = me.set(&id, &value, sink);
        }
        Ok((me, fresh))
    }
    fn set(&mut self, id: &str, value: &str, sink: &mut dyn Sink) -> Result<()> {
        let session = self.session.clone();
        let r = self.call(
            "session/set_config_option",
            json!({"sessionId":session,"configId":id,"value":value}),
            sink,
        )?;
        if r["configOptions"].is_array() {
            self.options = r["configOptions"].clone();
        }
        Ok(())
    }
    /// One request; notifications meanwhile only update the options.
    fn call(&mut self, method: &str, params: V, sink: &mut dyn Sink) -> Result<V> {
        self.next += 1;
        let id = self.next;
        self.p
            .send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            let Some(v) = self.p.next(sink, Some(until))? else {
                let tail = self.p.tail();
                anyhow::bail!("OpenCode exited{tail}");
            };
            if v.get("method").is_some() {
                self.notice(&v)?;
                continue;
            }
            if v["id"] != id {
                continue;
            }
            if !v["error"].is_null() {
                anyhow::bail!("{}", error_text(&v["error"]));
            }
            return Ok(v["result"].clone());
        }
    }
    /// A message from OpenCode that isn't the answer awaited.
    fn notice(&mut self, v: &V) -> Result<()> {
        let method = v["method"].as_str().unwrap_or_default();
        if method == "session/update" {
            let u = &v["params"]["update"];
            if u["sessionUpdate"] == "config_option_update" && u["configOptions"].is_array() {
                self.options = u["configOptions"].clone();
            }
            return Ok(());
        }
        if let Some(id) = v.get("id") {
            // No client methods are offered; a permission request means a tool ran.
            let reply = if method == "session/request_permission" {
                json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}})
            } else {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"not offered by koyori"}})
            };
            self.p.send(&reply)?;
            if method == "session/request_permission" {
                anyhow::bail!(
                    "OpenCode asked to run a tool; Direct runs it without any and stopped"
                );
            }
        }
        Ok(())
    }
    pub fn step(&mut self, text: &str, sink: &mut dyn Sink) -> Result<Reply> {
        self.next += 1;
        let id = self.next;
        let session = self.session.clone();
        self.p.send(&json!({"jsonrpc":"2.0","id":id,"method":"session/prompt","params":{"sessionId":session,"prompt":[{"type":"text","text":text}]}}))?;
        let mut out = String::new();
        let mut usage = Usage::default();
        if let Some(m) = select(&self.options, |o| o["category"] == "model")
            .map(|m| m.1)
            .filter(|m| catalog::valid(m))
        {
            sink.model(&m);
        }
        loop {
            let v = match self.p.next(sink, None) {
                Ok(Some(v)) => v,
                Ok(None) => {
                    let tail = self.p.tail();
                    anyhow::bail!("OpenCode exited before answering{tail}");
                }
                Err(e) => {
                    if e.is::<Cancelled>() {
                        let _ = self.p.send(&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.session}}));
                    }
                    return Err(e);
                }
            };
            if v["method"] == "session/update" {
                let u = &v["params"]["update"];
                match u["sessionUpdate"].as_str().unwrap_or_default() {
                    "agent_message_chunk" if u["content"]["type"] == "text" => {
                        let t = u["content"]["text"].as_str().unwrap_or_default();
                        out.push_str(t);
                        sink.text(t);
                    }
                    "agent_thought_chunk" if u["content"]["type"] == "text" => {
                        sink.thought(u["content"]["text"].as_str().unwrap_or_default());
                    }
                    "tool_call" | "tool_call_update" => anyhow::bail!(
                        "OpenCode started a tool call ({}); Direct runs it without tools and stopped",
                        wire::oneline(u["title"].as_str().unwrap_or("?"), 60)
                    ),
                    "usage_update" => {
                        usage.context = u["used"].as_u64();
                        usage.window = u["size"].as_u64().filter(|s| *s > 0);
                        if u["cost"]["currency"] == "USD"
                            && let Some(total) = u["cost"]["amount"]
                                .as_f64()
                                .filter(|c| c.is_finite() && *c >= 0.0)
                        {
                            usage.cost = Some(match self.spent {
                                Some(before) if total >= before => total - before,
                                _ => total,
                            });
                            self.spent = Some(total);
                        }
                    }
                    _ => self.notice(&v)?,
                }
                continue;
            }
            if v.get("method").is_some() {
                self.notice(&v)?;
                continue;
            }
            if v["id"] != id {
                continue;
            }
            if !v["error"].is_null() {
                let text = error_text(&v["error"]);
                if auth(&text) {
                    anyhow::bail!(
                        "OpenCode: {text} · run `opencode auth login` in a terminal, or export the provider's key where koyori starts"
                    );
                }
                anyhow::bail!("OpenCode: {text}");
            }
            let r = &v["result"];
            let u = &r["usage"];
            if let (Some(i), Some(o)) = (u["inputTokens"].as_u64(), u["outputTokens"].as_u64()) {
                usage.input = i;
                usage.output = o;
                usage.cached = u["cachedReadTokens"].as_u64().unwrap_or(0)
                    + u["cachedWriteTokens"].as_u64().unwrap_or(0);
                usage.known = true;
            }
            let stopped = match r["stopReason"].as_str() {
                Some("end_turn") | None => None,
                Some("cancelled") => return Err(Cancelled.into()),
                Some(other) => Some(other.to_owned()),
            };
            return Ok(Reply {
                text: out,
                usage,
                stopped,
            });
        }
    }
    /// Close the session so OpenCode saves it, then stop.
    pub fn close(&mut self) {
        struct Quiet;
        impl Sink for Quiet {
            fn text(&mut self, _: &str) {}
            fn thought(&mut self, _: &str) {}
            fn stopped(&mut self) -> bool {
                false
            }
        }
        self.next += 1;
        let id = self.next;
        let session = self.session.clone();
        if self
            .p
            .send(&json!({"jsonrpc":"2.0","id":id,"method":"session/close","params":{"sessionId":session}}))
            .is_ok()
        {
            let until = Instant::now() + Duration::from_secs(5);
            while let Ok(Some(v)) = self.p.next(&mut Quiet, Some(until)) {
                if v["id"] == id {
                    break;
                }
            }
        }
        self.p.finish(Duration::from_secs(2));
    }
}
fn error_text(e: &V) -> String {
    let message = e["message"].as_str().unwrap_or("error");
    let detail = e["data"]["message"]
        .as_str()
        .or_else(|| e["data"].as_str())
        .filter(|d| !message.contains(d));
    match detail {
        Some(d) => wire::oneline(&format!("{message}: {d}"), 400),
        None => wire::oneline(message, 400),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opencode_agent_has_no_tools() {
        let doc: V = serde_json::from_str(&opencode_config(None, "SYS").unwrap()).unwrap();
        let a = &doc["agents"][OPENCODE_AGENT];
        assert_eq!(a["system"], "SYS");
        assert_eq!(
            a["permissions"],
            json!([{"action":"*","resource":"*","effect":"deny"}])
        );
        assert_eq!(
            (
                doc["default_agent"].as_str(),
                doc["agents"]["title"]["disabled"].as_bool()
            ),
            (Some(OPENCODE_AGENT), Some(true))
        );
        // The user's inline config stays.
        let own = r#"{"model":"bifrost/x","agents":{"mine":{"system":"y"}},"permissions":[{"action":"read","resource":"*.pem","effect":"deny"}]}"#;
        let doc: V = serde_json::from_str(&opencode_config(Some(own), "SYS").unwrap()).unwrap();
        assert_eq!(
            (
                doc["model"].as_str(),
                doc["agents"]["mine"]["system"].as_str()
            ),
            (Some("bifrost/x"), Some("y"))
        );
        assert!(doc["permissions"].is_array() && doc["agents"][OPENCODE_AGENT].is_object());
        for bad in ["{oops", "[1]", r#"{"agents":[1]}"#] {
            assert!(opencode_config(Some(bad), "S").is_err(), "{bad}");
        }
    }
    #[test]
    fn model_ids_name_a_backend() {
        let cfg = config::parse("[gateways.lab]\nkind='chat'\nbase='http://127.0.0.1:9'\nmodels={m1={}}\n[gateways.old]\nkind='responses'\nbase='http://127.0.0.1:9'\n").unwrap();
        let Target::Http(t) = resolve(&cfg, "lab/vendor/m1").unwrap() else {
            panic!("lab is a route")
        };
        assert_eq!(
            (t.name.as_str(), t.model.as_str(), t.endpoint.url.as_str()),
            ("lab", "vendor/m1", "http://127.0.0.1:9/chat/completions")
        );
        let err = |id: &str| {
            resolve(&cfg, id)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default()
        };
        assert!(err("sonnet").contains("BACKEND/MODEL"));
        assert!(err("old/x").contains("Responses"));
        assert!(!err("lab/default").is_empty());
        assert!(err("nowhere/x").contains("no Direct backend named nowhere"));
    }
}
