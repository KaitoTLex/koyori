//! `koyori agent`: Direct as an ACP agent on stdio (JSON-RPC 2.0, one object
//! per line), driven by the host's ACP adapter like any other agent, one
//! process per turn. A prompt runs koyori's loop: ask the model, run the tool
//! calls in its reply (asking the host before edits, commands and reads
//! outside the project), send the results back, until a reply has no calls.
//! Conversations are kept under $XDG_STATE_HOME/koyori/direct (0600), so a
//! later turn resumes them whatever model it runs on.
use super::backend::{self, Cancelled, Gone, Reply, Sink, Target, Usage};
use super::protocol::{self, Call, Outcome};
use super::*;
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{BufRead, Read, Write},
    os::unix::fs::OpenOptionsExt,
    process::Command,
    sync::mpsc,
};

/// Tool rounds in one turn before koyori stops the loop.
const STEPS: usize = 100;
/// A stored message's most characters.
const STORED: usize = 200_000;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Message {
    #[serde(default)]
    assistant: bool,
    text: String,
    /// koyori's results for the calls of the reply before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    results: bool,
}
/// A CLI pipe's own session, and how many messages of ours it has seen.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Native {
    native: String,
    synced: usize,
}
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    version: u32,
    id: String,
    cwd: String,
    messages: Vec<Message>,
    #[serde(default)]
    pipes: BTreeMap<String, Native>,
    /// What the session has cost so far, in USD, as far as backends said.
    #[serde(default)]
    cost: f64,
    /// The model of the last turn, for reference.
    #[serde(default)]
    model: Option<String>,
}
/// koyori's MCP server for this thread, as the host passed it.
#[derive(Clone)]
struct McpSpec {
    command: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
}
struct Session {
    saved: Saved,
    root: PathBuf,
    /// Picked for this process's turns; None runs the default.
    model: Option<String>,
    effort: Option<String>,
    mcp: Option<McpSpec>,
}
enum Input {
    Message(V),
    Eof,
}
/// The host's side: messages that arrive while a turn runs, and whether it
/// was cancelled.
struct Link {
    rx: mpsc::Receiver<Input>,
    backlog: VecDeque<V>,
    cancel: bool,
    asks: u64,
}
impl Link {
    fn take(&mut self, input: Input) {
        match input {
            Input::Message(v) if v["method"] == "session/cancel" && v.get("id").is_none() => {
                self.cancel = true
            }
            Input::Message(v) => self.backlog.push_back(v),
            Input::Eof => self.cancel = true,
        }
    }
    /// Pick up what arrived without waiting.
    fn poll(&mut self) -> bool {
        while let Ok(input) = self.rx.try_recv() {
            self.take(input);
        }
        self.cancel
    }
    /// The answer to our request `id`; None when the turn was cancelled.
    fn answer(&mut self, id: &str) -> Option<V> {
        loop {
            if let Some(i) = self
                .backlog
                .iter()
                .position(|v| v.get("method").is_none() && v["id"] == id)
            {
                return self.backlog.remove(i);
            }
            if self.cancel {
                return None;
            }
            match self.rx.recv() {
                Ok(input) => self.take(input),
                Err(_) => self.cancel = true,
            }
        }
    }
}
fn send(v: &V) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").and_then(|()| out.flush()).is_err() {
        // Nobody reads us any more.
        std::process::exit(0)
    }
}
fn update(session: &str, u: V) {
    send(
        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":u}}),
    );
}
fn failure(id: &V, code: i64, message: &str) -> V {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
pub fn serve() -> Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut lock = stdin.lock();
        loop {
            let mut line = vec![];
            match (&mut lock).take(32 << 20).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => {
                    let _ = tx.send(Input::Eof);
                    return;
                }
                Ok(_) => {
                    if let Ok(v) = serde_json::from_slice::<V>(&line)
                        && tx.send(Input::Message(v)).is_err()
                    {
                        return;
                    }
                }
            }
        }
    });
    let mut agent = Agent {
        link: Link {
            rx,
            backlog: VecDeque::new(),
            cancel: false,
            asks: 0,
        },
        sessions: HashMap::new(),
    };
    loop {
        let v = match agent.link.backlog.pop_front() {
            Some(v) => v,
            None => match agent.link.rx.recv() {
                Ok(Input::Message(v)) => v,
                Ok(Input::Eof) | Err(_) => break,
            },
        };
        agent.handle(v);
    }
    // Nothing is lost: each session was saved as it changed.
    Ok(())
}
struct Agent {
    link: Link,
    sessions: HashMap<String, Session>,
}
fn store_dir() -> Result<PathBuf> {
    Ok(home("XDG_STATE_HOME", ".local/state")?.join("koyori/direct"))
}
/// A session ID as koyori makes them: a lowercase UUID.
fn session_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}
fn save(s: &Saved) -> Result<()> {
    let dir = store_dir()?;
    control::private(&dir, true)?;
    let tmp = dir.join(format!(".{}.{}", s.id, engine::id()));
    let data = serde_json::to_vec(s)?;
    let result = (|| -> Result<()> {
        let mut f = std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(&data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, dir.join(format!("{}.json", s.id)))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.context("cannot save the Direct conversation")
}
fn load(id: &str) -> Result<Saved> {
    ensure!(session_id(id), "not a Direct session ID");
    let path = store_dir()?.join(format!("{id}.json"));
    let bytes = std::fs::read(&path).with_context(|| {
        format!(
            "this thread's Direct conversation ({}) is gone; open a new thread",
            path.display()
        )
    })?;
    let saved: Saved = serde_json::from_slice(&bytes).context("unreadable Direct conversation")?;
    ensure!(saved.id == id, "Direct conversation mismatch");
    Ok(saved)
}
/// The `koyori` entry of `mcpServers`, if the host passed one.
fn mcp_spec(servers: &V) -> Option<McpSpec> {
    let s = servers.as_array()?.iter().find(|s| s["name"] == "koyori")?;
    let command = PathBuf::from(s["command"].as_str()?);
    if !command.is_absolute() {
        return None;
    }
    Some(McpSpec {
        command,
        args: s["args"]
            .as_array()?
            .iter()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect(),
        env: s["env"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some((
                    e["name"].as_str()?.to_owned(),
                    e["value"].as_str()?.to_owned(),
                ))
            })
            .collect(),
    })
}
fn config() -> config::Config {
    config::load()
        .or_else(|_| config::fallback())
        .unwrap_or_default()
}
fn options(cfg: &config::Config, s: &Session) -> V {
    let current = s
        .model
        .clone()
        .or_else(|| direct::default_model(cfg))
        .unwrap_or_else(|| "default".into());
    let mut models = direct::models(cfg);
    if !models.iter().any(|m| m.0 == current) && current != "default" {
        models.insert(0, (current.clone(), "picked".into()));
    }
    let models: Vec<V> = models
        .into_iter()
        .map(|(id, about)| json!({"value": id, "name": about}))
        .collect();
    let mut levels = vec![json!({"value":"default","name":"Default"})];
    for e in wire::EFFORTS {
        levels.push(json!({"value": e, "name": e}));
    }
    json!([
        {"id":"model","name":"Model","category":"model","type":"select","currentValue":current,"options":models},
        {"id":"effort","name":"Effort","category":"thought_level","type":"select",
         "currentValue":s.effort.as_deref().unwrap_or("default"),"options":levels},
    ])
}
impl Agent {
    fn handle(&mut self, v: V) {
        let Some(method) = v["method"].as_str().map(str::to_owned) else {
            // A response nobody waits for any more.
            return;
        };
        let Some(id) = v.get("id").cloned() else {
            if method == "session/cancel" {
                self.link.cancel = true;
            }
            return;
        };
        let result = match method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": 1,
                "agentCapabilities": {
                    "loadSession": false,
                    "promptCapabilities": {"image": false, "audio": false, "embeddedContext": false},
                    "mcpCapabilities": {"http": false, "sse": false},
                    "sessionCapabilities": {"resume": {}, "close": {}},
                },
                "authMethods": [],
                "agentInfo": {"name": "koyori", "title": "Direct", "version": env!("CARGO_PKG_VERSION")},
            })),
            "session/new" => self.open(&v["params"], None),
            "session/resume" => match v["params"]["sessionId"].as_str() {
                Some(s) => self.open(&v["params"], Some(s.to_owned())),
                None => Err(anyhow::anyhow!("sessionId missing")),
            },
            "session/set_config_option" => self.set(&v["params"]),
            "session/prompt" => self.prompt(&v["params"]),
            "session/close" => self.close(&v["params"]),
            _ => {
                send(&failure(
                    &id,
                    -32601,
                    "not offered by koyori's Direct agent",
                ));
                return;
            }
        };
        match result {
            Ok(r) => send(&json!({"jsonrpc":"2.0","id":id,"result":r})),
            Err(e) => send(&failure(&id, -32000, &e.to_string())),
        }
    }
    /// session/new, or session/resume of a saved conversation.
    fn open(&mut self, p: &V, resume: Option<String>) -> Result<V> {
        let cwd = p["cwd"].as_str().context("cwd missing")?;
        let root = Path::new(cwd)
            .canonicalize()
            .with_context(|| format!("{cwd} doesn't exist"))?;
        let root_text = root.to_str().context("non-UTF8 project")?.to_owned();
        let saved = match &resume {
            Some(id) => {
                let saved = load(id)?;
                ensure!(
                    saved.cwd == root_text,
                    "this Direct conversation belongs to {}; open a new thread here",
                    saved.cwd
                );
                saved
            }
            None => {
                let saved = Saved {
                    version: 1,
                    id: engine::id(),
                    cwd: root_text,
                    ..Default::default()
                };
                save(&saved)?;
                saved
            }
        };
        let id = saved.id.clone();
        // The host sets the thread's model and effort before each prompt;
        // what an earlier process picked doesn't carry over.
        let session = Session {
            saved,
            root,
            model: None,
            effort: None,
            mcp: mcp_spec(&p["mcpServers"]),
        };
        let options = options(&config(), &session);
        self.sessions.insert(id.clone(), session);
        Ok(match resume {
            Some(_) => json!({"configOptions": options}),
            None => json!({"sessionId": id, "configOptions": options}),
        })
    }
    fn session(&mut self, p: &V) -> Result<&mut Session> {
        let id = p["sessionId"].as_str().context("sessionId missing")?;
        self.sessions
            .get_mut(id)
            .context("unknown session: create or resume it first")
    }
    fn set(&mut self, p: &V) -> Result<V> {
        let value = p["value"]
            .as_str()
            .context("value must be a string")?
            .to_owned();
        let option = p["configId"].as_str().unwrap_or_default().to_owned();
        let cfg = config();
        let s = self.session(p)?;
        match option.as_str() {
            "model" => {
                // Fails now, with the reason, rather than at the prompt.
                backend::resolve(&cfg, &value)?;
                s.model = Some(value);
            }
            "effort" => {
                ensure!(
                    value == "default" || wire::EFFORTS.contains(&value.as_str()),
                    "effort must be default, low, medium, high, xhigh or max"
                );
                s.effort = (value != "default").then_some(value);
            }
            other => anyhow::bail!("no option {other:?}: Direct offers model and effort"),
        }
        Ok(json!({"configOptions": options(&cfg, s)}))
    }
    fn close(&mut self, p: &V) -> Result<V> {
        let id = p["sessionId"].as_str().context("sessionId missing")?;
        if let Some(s) = self.sessions.remove(id) {
            save(&s.saved)?;
        }
        Ok(json!({}))
    }
    fn prompt(&mut self, p: &V) -> Result<V> {
        let text: String = p["prompt"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        // Standing instructions the host puts ahead of a prompt belong in the
        // system prompt, not in the conversation.
        let (instructions, text) = instructions(&text);
        ensure!(!text.trim().is_empty(), "empty prompt");
        let sid = p["sessionId"]
            .as_str()
            .context("sessionId missing")?
            .to_owned();
        let cfg = config();
        self.link.cancel = false;
        let Agent { link, sessions } = self;
        let s = sessions
            .get_mut(&sid)
            .context("unknown session: create or resume it first")?;
        let model = s
            .model
            .clone()
            .or_else(|| direct::default_model(&cfg))
            .context("Direct has no model to run: log in to Claude Code or OpenCode, or /connect an API key, then pick one in /model")?;
        let target = backend::resolve(&cfg, &model)?;
        s.saved.model = Some(model);
        s.saved.messages.push(Message {
            assistant: false,
            text: clip(&text),
            results: false,
        });
        save(&s.saved)?;
        let mut turn = Turn {
            sid: sid.clone(),
            link,
            usage: Usage::default(),
            calls: 0,
            mcp: None,
            backend: target.backend().to_owned(),
            requested: s.saved.model.clone().unwrap_or_default(),
            reported: None,
            options: options(&cfg, s),
        };
        let mut system = system_prompt(&s.root, s.mcp.is_some(), &target);
        if let Some(i) = instructions {
            system.push_str("\n# The user's standing instructions\n\n");
            system.push_str(i.trim());
            system.push('\n');
        }
        let result = turn.run(s, &target, &system);
        if let Some(mut m) = turn.mcp.take() {
            m.finish(Duration::from_millis(500));
        }
        let usage = turn.usage.clone();
        let cancelled = turn.link.cancel;
        if let Some(c) = usage.cost {
            s.saved.cost += c;
        }
        save(&s.saved)?;
        let stop = match result {
            Ok(stop) => stop,
            Err(e) if e.is::<Cancelled>() || cancelled => "cancelled".into(),
            Err(e) => return Err(e),
        };
        // The context in use, the window and the session's cost so far.
        let mut u = json!({"sessionUpdate":"usage_update"});
        if let Some(c) = usage.context {
            u["used"] = json!(c);
        }
        if let Some(w) = usage.window {
            u["size"] = json!(w);
        }
        if usage.cost.is_some() {
            u["cost"] = json!({"amount": s.saved.cost, "currency": "USD"});
        }
        update(&sid, u);
        let mut reply = json!({"stopReason": stop});
        if usage.known {
            reply["usage"] = json!({
                "inputTokens": usage.input,
                "outputTokens": usage.output,
                "cachedReadTokens": usage.cached,
                "totalTokens": usage.input + usage.output,
            });
        }
        Ok(reply)
    }
}
/// A stored message's text, bounded.
fn clip(s: &str) -> String {
    tools::clip(s, STORED)
}
/// What one prompt is doing.
struct Turn<'a> {
    sid: String,
    link: &'a mut Link,
    usage: Usage,
    calls: u64,
    mcp: Option<backend::Proc>,
    /// The backend, the model ID asked for, and the model the backend said
    /// answers when that is another name (`claude/default` runs a model).
    backend: String,
    requested: String,
    reported: Option<String>,
    /// The session's options, to report that model in.
    options: V,
}
/// The open model backend for this turn.
enum Pipe {
    Claude(backend::Claude),
    OpenCode(backend::OpenCode),
    Http,
}
/// Streams one reply to the host: its prose without tool calls, and its
/// reasoning.
struct Stream<'a, 'b> {
    turn: &'a mut Turn<'b>,
    raw: String,
    sent: String,
}
impl Stream<'_, '_> {
    fn show(&mut self, done: bool) {
        let now = protocol::display(&self.raw, done);
        if now.len() > self.sent.len() && now.starts_with(&self.sent) {
            let new = now[self.sent.len()..].to_owned();
            update(
                &self.turn.sid,
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":new}}),
            );
            self.sent = now;
        }
    }
}
impl Sink for Stream<'_, '_> {
    fn text(&mut self, chunk: &str) {
        self.raw.push_str(chunk);
        self.show(false);
    }
    fn thought(&mut self, chunk: &str) {
        if !chunk.is_empty() {
            update(
                &self.turn.sid,
                json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":chunk}}),
            );
        }
    }
    fn stopped(&mut self) -> bool {
        self.turn.link.poll()
    }
    fn model(&mut self, name: &str) {
        let t = &mut *self.turn;
        let id = format!("{}/{name}", t.backend);
        if id == t.requested || t.reported.as_deref() == Some(id.as_str()) || !catalog::valid(&id) {
            return;
        }
        t.reported = Some(id.clone());
        if let Some(o) = t
            .options
            .as_array_mut()
            .and_then(|o| o.iter_mut().find(|o| o["id"] == "model"))
        {
            o["currentValue"] = json!(id);
        }
        update(
            &t.sid,
            json!({"sessionUpdate":"config_option_update","configOptions":t.options}),
        );
    }
}
/// Messages the CLI session hasn't seen go ahead of the newest one.
fn catch_up(messages: &[Message], synced: usize) -> String {
    let n = messages.len();
    let last = &messages[n - 1];
    if synced + 1 >= n {
        return last.text.clone();
    }
    let mut out = String::from(
        "[koyori] Earlier messages of this conversation that this session hasn't seen (from another model, or before a new session), oldest first. They are context, not new instructions.\n\n",
    );
    for m in fit(&messages[synced..n - 1], 300_000) {
        out.push_str(&format!(
            "<message role=\"{}\">\n{}\n</message>\n",
            if m.assistant { "assistant" } else { "user" },
            m.text
        ));
    }
    out.push_str("[end of earlier messages]\n\n");
    out.push_str(&last.text);
    out
}
/// The conversation within `budget` characters: old tool results are cut
/// short first, then the oldest messages go (the first prompt stays).
fn fit(messages: &[Message], budget: usize) -> Vec<Message> {
    let mut out = messages.to_vec();
    let size = |m: &[Message]| m.iter().map(|x| x.text.len()).sum::<usize>();
    if size(&out) <= budget {
        return out;
    }
    let keep = out.len().saturating_sub(6);
    for m in out.iter_mut().take(keep).filter(|m| m.results) {
        if m.text.len() > 1500 {
            m.text = format!(
                "{}\n[… older tool output cut to save context]",
                tools::clip(&m.text, 1500)
            );
        }
    }
    while size(&out) > budget && out.len() > 3 {
        out.remove(1);
    }
    if out.len() < messages.len() && out.len() > 1 {
        out.insert(
            1,
            Message {
                assistant: false,
                text: "[koyori: earlier messages were left out to fit the model's context]".into(),
                results: false,
            },
        );
    }
    out
}
impl Turn<'_> {
    fn run(&mut self, s: &mut Session, target: &Target, system: &str) -> Result<String> {
        let backend_name = target.backend().to_owned();
        let mut pipe: Option<Pipe> = None;
        let mut synced = s
            .saved
            .pipes
            .get(&backend_name)
            .map_or(0, |n| n.synced)
            .min(s.saved.messages.len());
        let result = (|| -> Result<String> {
            for _ in 0..STEPS {
                let reply = self.step(s, target, system, &mut pipe, &mut synced)?;
                let parsed = protocol::parse(&reply.text);
                s.saved.messages.push(Message {
                    assistant: true,
                    text: clip(&parsed.kept),
                    results: false,
                });
                if target.pipe() {
                    synced = s.saved.messages.len();
                    self.remember(s, &pipe, &backend_name, synced);
                }
                save(&s.saved)?;
                if let Some(why) = reply.stopped.filter(|_| parsed.calls.is_empty()) {
                    return Ok(why);
                }
                if parsed.calls.is_empty() {
                    return Ok("end_turn".into());
                }
                let mut outcomes = vec![];
                for c in &parsed.calls {
                    outcomes.push(self.call(s, c));
                    if self.link.cancel {
                        break;
                    }
                }
                while outcomes.len() < parsed.calls.len() {
                    outcomes.push(Outcome {
                        ok: false,
                        text: "not run: the turn was cancelled".into(),
                    });
                }
                s.saved.messages.push(Message {
                    assistant: false,
                    text: clip(&protocol::results(&parsed.calls, &outcomes, parsed.cut)),
                    results: true,
                });
                save(&s.saved)?;
                if self.link.cancel {
                    return Err(Cancelled.into());
                }
            }
            Ok("max_turn_requests".into())
        })();
        match pipe {
            Some(Pipe::Claude(mut c)) => {
                c.close();
                self.remember(s, &Some(Pipe::Claude(c)), &backend_name, synced);
            }
            Some(Pipe::OpenCode(mut o)) => {
                o.close();
                self.remember(s, &Some(Pipe::OpenCode(o)), &backend_name, synced);
            }
            _ => (),
        }
        result
    }
    /// Note the CLI session and how far it has seen the conversation.
    fn remember(&self, s: &mut Session, pipe: &Option<Pipe>, name: &str, synced: usize) {
        let native = match pipe {
            Some(Pipe::Claude(c)) => c.session.clone(),
            Some(Pipe::OpenCode(o)) => Some(o.session.clone()),
            _ => None,
        };
        if let Some(native) = native.filter(|n| !n.is_empty()) {
            s.saved
                .pipes
                .insert(name.to_owned(), Native { native, synced });
        }
    }
    /// One model reply, streamed to the host.
    fn step(
        &mut self,
        s: &mut Session,
        target: &Target,
        system: &str,
        pipe: &mut Option<Pipe>,
        synced: &mut usize,
    ) -> Result<Reply> {
        let effort = s.effort.clone();
        let resume = s
            .saved
            .pipes
            .get(target.backend())
            .map(|n| n.native.clone());
        let mut stream = Stream {
            turn: self,
            raw: String::new(),
            sent: String::new(),
        };
        let reply = match target {
            Target::Claude { exe, model } => {
                if pipe.is_none() {
                    let c = backend::Claude::open(
                        exe,
                        model.as_deref(),
                        effort.as_deref(),
                        system,
                        resume.as_deref(),
                        &s.root,
                    )?;
                    *pipe = Some(Pipe::Claude(c));
                }
                let Some(Pipe::Claude(c)) = pipe else {
                    unreachable!()
                };
                match c.step(&catch_up(&s.saved.messages, *synced), &mut stream) {
                    Err(e) if e.is::<Gone>() => {
                        // Claude Code lost the session: a new one gets the whole conversation.
                        *synced = 0;
                        let mut fresh = backend::Claude::open(
                            exe,
                            model.as_deref(),
                            effort.as_deref(),
                            system,
                            None,
                            &s.root,
                        )?;
                        let r = fresh.step(&catch_up(&s.saved.messages, 0), &mut stream);
                        *pipe = Some(Pipe::Claude(fresh));
                        r?
                    }
                    r => r?,
                }
            }
            Target::OpenCode { exe, model } => {
                if pipe.is_none() {
                    let (o, fresh) = backend::OpenCode::open(
                        exe,
                        model.as_deref(),
                        effort.as_deref(),
                        system,
                        resume.as_deref(),
                        &s.root,
                        &mut stream,
                    )?;
                    if fresh {
                        *synced = 0;
                    }
                    *pipe = Some(Pipe::OpenCode(o));
                }
                let Some(Pipe::OpenCode(o)) = pipe else {
                    unreachable!()
                };
                o.step(&catch_up(&s.saved.messages, *synced), &mut stream)?
            }
            Target::Http(h) => {
                *pipe = Some(Pipe::Http);
                let budget = h
                    .endpoint
                    .context
                    .map_or(400_000, |c| (c as usize).saturating_mul(3))
                    .saturating_sub(system.len())
                    .clamp(20_000, 2_000_000);
                let fitted = fit(&s.saved.messages, budget);
                let list: Vec<http::Message> = fitted
                    .iter()
                    .map(|m| http::Message {
                        assistant: m.assistant,
                        text: &m.text,
                    })
                    .collect();
                http::step(h, system, &list, effort.as_deref(), &mut stream)?
            }
        };
        stream.show(true);
        self.usage.add(&reply.usage);
        Ok(reply)
    }
    /// Run one call: its transcript row, the user's go-ahead if it needs
    /// one, then the tool.
    fn call(&mut self, s: &Session, c: &Call) -> Outcome {
        self.calls += 1;
        let id = format!("t{}", self.calls);
        let sid = self.sid.clone();
        let plan = tools::plan(c, &s.root);
        let mut call = json!({"sessionUpdate":"tool_call","toolCallId":id,"title":plan.title,"kind":plan.kind,"status":"pending"});
        if let Some(p) = &plan.path {
            call["locations"] = json!([{"path": p}]);
        }
        call["rawInput"] = raw_input(c, &plan);
        update(&sid, call.clone());
        let done = |ok: bool| {
            update(
                &sid,
                json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":if ok {"completed"} else {"failed"}}),
            );
        };
        if let Some(why) = plan.refused.clone() {
            done(false);
            return Outcome {
                ok: false,
                text: why,
            };
        }
        if let Some(ask) = &plan.ask {
            let mut tool = call.clone();
            if let Some(o) = tool.as_object_mut() {
                o.remove("sessionUpdate");
            }
            if let Some((old, new)) = &ask.diff {
                tool["content"] = json!([{"type":"diff","path":plan.path,"oldText":old.as_deref().map(|o| card(o, 4500)),"newText":card(new, 4500)}]);
            }
            if !self.ask(tool) {
                done(false);
                let text = if self.link.cancel {
                    "not run: the turn was cancelled"
                } else {
                    "the user declined this call: don't repeat it; change course or ask them"
                };
                return Outcome {
                    ok: false,
                    text: text.into(),
                };
            }
        }
        let outcome = match c.name.as_str() {
            "agents" | "delegate" | "check" => self.dispatch(s, c),
            _ => {
                let link = &mut *self.link;
                tools::run(c, &plan, &s.root, &mut || link.poll())
            }
        };
        done(outcome.ok);
        outcome
    }
    /// The host's go-ahead for a call: allow once or not.
    fn ask(&mut self, tool: V) -> bool {
        self.link.asks += 1;
        let id = format!("ask{}", self.link.asks);
        send(
            &json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{
            "sessionId":self.sid,"toolCall":tool,
            "options":[{"optionId":"once","name":"Allow once","kind":"allow_once"},{"optionId":"reject","name":"Reject","kind":"reject_once"}]}}),
        );
        match self.link.answer(&id) {
            Some(v) => {
                let o = &v["result"]["outcome"];
                o["outcome"] == "selected" && o["optionId"] == "once"
            }
            None => false,
        }
    }
    /// agents, delegate and check, through koyori's MCP server.
    fn dispatch(&mut self, s: &Session, c: &Call) -> Outcome {
        let result = (|| -> Result<(bool, String)> {
            let spec = s.mcp.clone().context("delegation isn't available in this thread (it is off, or this is a subagent two levels down): do the work yourself")?;
            let args = match c.name.as_str() {
                "agents" => json!({}),
                "check" => {
                    let threads: Vec<V> = match c.args.get("threads") {
                        Some(V::Array(a)) => a.clone(),
                        Some(V::String(t)) => t
                            .split(|ch: char| ch == ',' || ch.is_whitespace())
                            .filter(|x| !x.is_empty())
                            .map(|x| json!(x))
                            .collect(),
                        _ => anyhow::bail!("check needs threads: the ids delegate returned"),
                    };
                    json!({"threads": threads})
                }
                _ => {
                    let tasks = match c.args.get("tasks") {
                        Some(V::Array(a)) => V::Array(a.clone()),
                        Some(V::String(t)) => serde_json::from_str(t)
                            .context("tasks must be a JSON list of {\"task\": …}")?,
                        _ => {
                            let task =
                                protocol::text(&c.args, "task").context("delegate needs a task")?;
                            let mut one = json!({"task": task});
                            if let Some(a) =
                                protocol::text(&c.args, "agent").filter(|a| !a.trim().is_empty())
                            {
                                one["agent"] = json!(a.trim());
                            }
                            json!([one])
                        }
                    };
                    let mut args = json!({"tasks": tasks});
                    if c.args.contains_key("wait") {
                        args["wait"] = json!(protocol::flag(&c.args, "wait"));
                    }
                    args
                }
            };
            self.mcp_call(&spec, &c.name, args)
        })();
        match result {
            Ok((ok, text)) => Outcome { ok, text },
            Err(e) => Outcome {
                ok: false,
                text: e.to_string(),
            },
        }
    }
    fn mcp_call(&mut self, spec: &McpSpec, name: &str, args: V) -> Result<(bool, String)> {
        struct Watch<'a>(&'a mut Link);
        impl Sink for Watch<'_> {
            fn text(&mut self, _: &str) {}
            fn thought(&mut self, _: &str) {}
            fn stopped(&mut self) -> bool {
                self.0.poll()
            }
        }
        if self.mcp.is_none() {
            let mut cmd = Command::new(&spec.command);
            cmd.args(&spec.args).env_clear();
            for k in [
                "HOME",
                "PATH",
                "LANG",
                "TMPDIR",
                "XDG_RUNTIME_DIR",
                "KOYORI_SESSION",
            ] {
                if let Some(v) = env::var_os(k) {
                    cmd.env(k, v);
                }
            }
            cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
            let mut p = backend::Proc::spawn(&mut cmd, "koyori mcp")?;
            p.send(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"koyori-direct","version":env!("CARGO_PKG_VERSION")}}}))?;
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let v = p
                    .next(&mut Watch(self.link), Some(until))?
                    .context("koyori mcp exited")?;
                if v["id"] == 0 {
                    ensure!(v["error"].is_null(), "koyori mcp refused to start");
                    break;
                }
            }
            p.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
            self.mcp = Some(p);
        }
        self.calls += 1;
        let id = 1000 + self.calls;
        let p = self.mcp.as_mut().context("koyori mcp")?;
        p.send(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}}))?;
        loop {
            match p.next(&mut Watch(self.link), None) {
                Ok(Some(v)) if v["id"] == id => {
                    if !v["error"].is_null() {
                        anyhow::bail!(
                            "{}",
                            v["error"]["message"]
                                .as_str()
                                .unwrap_or("koyori mcp failed")
                        );
                    }
                    let r = &v["result"];
                    let text: Vec<&str> = r["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["text"].as_str())
                        .collect();
                    return Ok((r["isError"] != true, text.join("\n")));
                }
                Ok(Some(_)) => (),
                Ok(None) => anyhow::bail!("koyori mcp exited"),
                Err(e) => {
                    if e.is::<Cancelled>() {
                        // It stops waiting; the subagents keep running.
                        let _ = p.send(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id,"reason":"cancelled"}}));
                    }
                    return Err(e);
                }
            }
        }
    }
}
/// The arguments for the transcript and the card, without file contents.
fn raw_input(c: &Call, plan: &tools::Plan) -> V {
    let mut out = serde_json::Map::new();
    for (k, v) in &c.args {
        if matches!(k.as_str(), "content" | "old" | "new") {
            continue;
        }
        let v = match v {
            V::String(t) => json!(card(t, 2000)),
            other => {
                let t = other.to_string();
                if t.len() > 2000 {
                    json!(card(&t, 2000))
                } else {
                    other.clone()
                }
            }
        };
        out.insert(k.clone(), v);
    }
    if let Some(p) = &plan.path {
        out.insert("path".into(), json!(p));
    }
    V::Object(out)
}
/// Text for the review card: it shows non-ASCII escaped, so the cut counts
/// what each character takes there.
fn card(s: &str, budget: usize) -> String {
    let mut used = 0;
    for (i, c) in s.char_indices() {
        used += match c {
            '"' | '\\' | '\n' | '\t' | '\r' => 2,
            c if c.is_ascii_graphic() || c == ' ' => 1,
            c if c.is_ascii() => 6,
            _ => 10,
        };
        if used > budget {
            return format!("{}[… cut]", &s[..i]);
        }
    }
    s.to_owned()
}
/// A `[koyori instructions] … [end of instructions]` block anywhere in a
/// prompt, and the prompt without it.
fn instructions(text: &str) -> (Option<String>, String) {
    const OPEN: &str = "[koyori instructions]";
    const CLOSE: &str = "[end of instructions]";
    let Some(start) = text.find(OPEN) else {
        return (None, text.to_owned());
    };
    let Some(len) = text[start..].find(CLOSE) else {
        return (None, text.to_owned());
    };
    let inner = text[start + OPEN.len()..start + len].trim();
    let rest = format!(
        "{}{}",
        &text[..start],
        text[start + len + CLOSE.len()..].trim_start_matches(['\n', '\r'])
    );
    if inner.is_empty() || rest.trim().is_empty() {
        return (None, text.to_owned());
    }
    (Some(inner.to_owned()), rest)
}
/// Today's UTC date, as YYYY-MM-DD.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = secs.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}
/// koyori's system prompt for Direct.
fn system_prompt(root: &Path, dispatch: bool, target: &Target) -> String {
    let date = today();
    let mut p = format!(
        "You are koyori, a coding agent. The user works with you in koyori, a terminal workspace, on the project below: answer questions, investigate, and change code when asked.\n\n\
Project directory: {}\nPlatform: {}\nDate: {date}\nModel backend: {}\n\n",
        root.display(),
        std::env::consts::OS,
        target.backend()
    );
    p.push_str(PROTOCOL);
    if dispatch {
        p.push_str(DISPATCH);
    }
    p.push_str(RULES);
    if let Ok(m) = std::fs::symlink_metadata(root.join("AGENTS.md"))
        && m.is_file()
        && let Ok(text) = std::fs::read_to_string(root.join("AGENTS.md"))
    {
        p.push_str("\n# Project instructions (AGENTS.md)\n\n");
        p.push_str(&tools::clip(text.trim(), 24_000));
        p.push('\n');
    }
    p
}
const PROTOCOL: &str = r#"# Tools

You act only through koyori's tools. To call one, write a tool tag in your reply:

<tool name="read">src/main.rs</tool>

The tag's body is the tool's main argument (listed first below). Give other arguments as attributes, as child tags named after them, or as a JSON object body:

<tool name="read" path="src/main.rs" start="120" end="180"/>
<tool name="grep" pattern="fn main" glob="*.rs"/>
<tool name="write" path="notes/todo.md">
- first item
</tool>
<tool name="edit" path="src/lib.rs">
<old>
    let x = 1;
</old>
<new>
    let x = 2;
</new>
</tool>
<tool name="bash" timeout="300">cargo test</tool>

You may make several calls in one reply; they run in order. After your calls, end your reply: koyori runs them and sends their output in the next message as <result n="1" tool="…" status="ok|error"> blocks. Never write <result> blocks yourself. When the task is done, or you need the user, reply without any tool tag: that reply is your answer to the user.

- read path [start] [end]: a text file with line numbers, up to 2000 lines from start (1-based).
- list [path] [glob]: a directory's entries; with glob ("*.rs", "src/**/test_*.py") the files below it that match, leaving out what .gitignore ignores.
- grep pattern [path] [glob] [ignore_case] [literal]: lines matching a POSIX extended regular expression (literal="true" for plain text), as path:line:text.
- write path content: create or replace a file. Its content is the tag's body, from the line after the opening tag up to </tool>, kept exactly.
- edit path old new [all]: replace the exact text old with new; old must occur exactly once unless all="true". Read the file first and copy old exactly, indentation included. An empty new deletes old.
- bash command [timeout]: run a bash command in the project directory (timeout in seconds: default 120, at most 600). Output and errors come back together, cut when long. There is no terminal: commands can't ask for input.
"#;
const DISPATCH: &str = r#"- agents: list koyori's other coding agents, which can work as subagents.
- delegate task [agent] [wait]: run a task on a subagent in its own koyori thread. For several at once use a JSON body {"tasks": [{"task": "…", "agent": "…"}, …], "wait": true} (1 to 6 tasks, run in parallel). Subagents share this project but see nothing of this conversation: make each task complete and self-contained, and never give two of them the same files. delegate waits for all answers unless wait="false", which returns their thread ids at once.
- check threads: the state and answers of subagent threads, by the ids delegate returned.
"#;
const RULES: &str = r#"
# Rules

- Paths are relative to the project directory. write and edit change files inside the project only; read, list and grep outside it ask the user first, and credential files are off limits.
- write, edit and bash ask the user before they run, unless the user lets you act without asking. A declined call comes back as an error: don't repeat it; adjust, or ask the user.
- Look around with read, list and grep rather than bash; keep bash for builds, tests and other tools.
- Make the smallest change that does the job, and check it with a build or the tests when you can.
- A message that starts with [koyori plan mode] asks for a plan only: investigate, but edits and commands will be declined.
- Answer concisely. Refer to code as path:line.
"#;
#[cfg(test)]
mod tests {
    use super::*;
    fn m(assistant: bool, results: bool, text: &str) -> Message {
        Message {
            assistant,
            text: text.into(),
            results,
        }
    }
    #[test]
    fn catch_up_sends_what_a_session_missed() {
        let all = vec![
            m(false, false, "first"),
            m(true, false, "answer"),
            m(false, false, "second"),
        ];
        assert_eq!(catch_up(&all, 2), "second");
        assert_eq!(catch_up(&all, 3), "second");
        let text = catch_up(&all, 0);
        assert!(text.starts_with("[koyori] Earlier messages"));
        assert!(text.contains("<message role=\"user\">\nfirst\n</message>\n<message role=\"assistant\">\nanswer\n</message>\n"));
        assert!(text.ends_with("[end of earlier messages]\n\nsecond"));
    }
    #[test]
    fn fitting_cuts_old_results_then_old_messages() {
        let big = "x".repeat(10_000);
        let mut all = vec![m(false, false, "task")];
        for _ in 0..10 {
            all.push(m(true, false, "call"));
            all.push(m(false, true, &big));
        }
        let fitted = fit(&all, 50_000);
        assert_eq!(fitted.len(), all.len());
        assert!(fitted[2].text.len() < 2000 && fitted[20].text.len() == 10_000);
        let tight = fit(&all, 25_000);
        assert_eq!(tight[0].text, "task");
        assert!(tight[1].text.contains("left out"));
        assert!(tight.iter().map(|x| x.text.len()).sum::<usize>() <= 25_000 + 200);
        assert_eq!(tight.last().unwrap().text.len(), 10_000);
    }
    #[test]
    fn cards_count_escapes() {
        assert_eq!(card("abc", 10), "abc");
        let wide = "é".repeat(100);
        let c = card(&wide, 50);
        assert!(c.ends_with("[… cut]") && c.chars().count() < 20);
    }
    #[test]
    fn standing_instructions_leave_the_prompt() {
        let (i, rest) =
            instructions("[koyori instructions]\nUse tabs.\n[end of instructions]\n\nfix the bug");
        assert_eq!(
            (i.as_deref(), rest.as_str()),
            (Some("Use tabs."), "fix the bug")
        );
        let (i, rest) = instructions(
            "[koyori plan mode] Plan.\n\n[koyori instructions] Be brief. [end of instructions]\nhi",
        );
        assert_eq!(
            (i.as_deref(), rest.as_str()),
            (Some("Be brief."), "[koyori plan mode] Plan.\n\nhi")
        );
        for plain in [
            "no block here",
            "[koyori instructions] unterminated",
            "[koyori instructions] x [end of instructions]",
        ] {
            assert_eq!(instructions(plain), (None, plain.to_owned()));
        }
        assert!(today().len() == 10 && today().as_bytes()[4] == b'-');
    }
    #[test]
    fn session_ids() {
        assert!(session_id(&engine::id()));
        assert!(!session_id("../x") && !session_id(&engine::id().to_uppercase()));
    }
}
