//! Claude stream-json, Codex's app-server (codex.rs), and ACP for OpenCode,
//! DeepSeek Harness and Antigravity (acp.rs). One process per user prompt,
//! never a shell.
mod acp;
mod codex;
use super::*;
pub use acp::identity as acp_identity;
use child::Pipes;
pub use codex::identity as codex_identity;
use serde_json::{Value as V, json};
use std::collections::{HashSet, VecDeque};
use std::process::Command;
pub struct Request {
    name: String,
    tool_id: Option<String>,
    pub id: String,
    pub detail: String,
    pub allow: bool,
    input: V,
    /// ACP only: the JSON-RPC id to answer and the offered (optionId, kind) pairs.
    rpc: Option<V>,
    options: Vec<(String, String)>,
    /// Questions for the user rather than a permission: answered on the
    /// question card, never allowed or skipped.
    pub sheet: Option<question::Sheet>,
}

impl Request {
    /// One line for the banner: tool name and its main target, ASCII only.
    pub fn summary(&self) -> String {
        if let Some(s) = &self.sheet {
            return format!("Question · {}", s.headline());
        }
        let target = [
            "command",
            "file_path",
            "notebook_path",
            "path",
            "pattern",
            "url",
        ]
        .iter()
        .find_map(|k| self.input[*k].as_str())
        .unwrap_or_default();
        let target: String = target
            .chars()
            .map(|c| if c.is_ascii_graphic() { c } else { ' ' })
            .take(120)
            .collect();
        format!("{} {}", self.name, target.trim())
    }
}
/// How a turn launches its agent, beyond the prompt.
#[derive(Clone, Default)]
pub struct Launch {
    /// Harness model ID, e.g. Claude's `--model`; None keeps the CLI default.
    pub model: Option<String>,
    /// Run without permission prompts (the CLI's own bypass mode).
    pub skip: bool,
    /// koyori's `delegate` MCP server for this thread, when enabled.
    pub mcp: Option<Mcp>,
    /// The thread's project root; the agent runs there.
    pub cwd: PathBuf,
    /// Plan lane: read and plan only; edits and commands are declined.
    pub plan: bool,
    /// The thread that dispatched this subagent, on its first turn.
    pub subagent: Option<usize>,
    /// One of EFFORTS; None leaves it to the CLI.
    pub effort: Option<String>,
    /// The thread's koyori session, the agent's KOYORI_SESSION.
    pub session: String,
    /// Context from the thread this one continues (a switch to a harness
    /// that can't resume its session), sent ahead of the first prompt.
    pub handoff: Option<String>,
    /// What the thread's turns have cost so far, in USD.
    pub spent: f64,
    /// The user's standing instructions (instructions.rs): the whole block,
    /// from its INSTRUCTIONS_START line to its INSTRUCTIONS_END line and a
    /// blank line, sent ahead of everything else in every prompt.
    pub instructions: Option<String>,
}
/// The first and last line of the instructions block (`Launch::instructions`)
/// a prompt starts with when the user set any: the first line begins with
/// this marker, the block ends with a line that is exactly the end marker,
/// then one blank line. A harness that takes them as its system prompt uses
/// `Launch::instructions` and `Launch::body` instead of `Launch::prompt`.
pub const INSTRUCTIONS_START: &str = "[koyori instructions]";
pub const INSTRUCTIONS_END: &str = "[end of instructions]";
/// Effort levels, lowest first, as Claude Code's `--effort` takes them. Codex
/// and Antigravity get the nearest level the model offers.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The level after `now` (or before it): the CLI default, low … max, around.
pub fn next_effort(now: Option<&str>, back: bool) -> Option<String> {
    let all: Vec<Option<&str>> = std::iter::once(None)
        .chain(EFFORTS.iter().map(|e| Some(*e)))
        .collect();
    let n = all.len();
    let i = all.iter().position(|e| *e == now).unwrap_or(0);
    all[(i + if back { n - 1 } else { 1 }) % n].map(str::to_owned)
}
/// Where an effort name sits on one scale, whatever a harness calls it.
fn rank(name: &str) -> Option<u8> {
    let key: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match key.as_str() {
        "none" | "off" => 0,
        "minimal" | "min" => 1,
        "low" => 2,
        "medium" | "med" => 3,
        "high" => 4,
        "xhigh" | "extrahigh" | "veryhigh" => 5,
        "max" | "maximum" => 6,
        _ => return None,
    })
}
/// Of the levels a harness offers, (value, name) lowest first, the value
/// nearest to `want`; a tie takes the lower level. Names it can't place are
/// taken in order.
pub(crate) fn nearest(want: &str, offered: &[(String, String)]) -> Option<String> {
    let goal = rank(want)?;
    let ranked: Vec<(&String, u8)> = offered
        .iter()
        .filter_map(|(value, name)| {
            let first = name.split_whitespace().next().unwrap_or_default();
            Some((
                value,
                rank(value).or_else(|| rank(name)).or_else(|| rank(first))?,
            ))
        })
        .collect();
    if let Some((value, _)) = ranked.iter().min_by_key(|(_, r)| (r.abs_diff(goal), *r)) {
        return Some((*value).clone());
    }
    let i = EFFORTS.iter().position(|e| *e == want)?;
    let n = offered.len();
    (n > 0).then(|| offered[(i * (n - 1) + 2) / 4].0.clone())
}
/// A route line, `HARNESS · MODEL · MODE[ · LEVEL effort]`: each turn's
/// first line, and for ACP agents a second one naming the model that ran.
pub fn route_line(line: &str) -> bool {
    let Some((harness, rest)) = line.split_once(" · ") else {
        return false;
    };
    let rest = rest
        .strip_suffix(" effort")
        .and_then(|r| r.rsplit_once(" · "))
        .filter(|(_, e)| EFFORTS.contains(e))
        .map_or(rest, |(head, _)| head);
    Provider::named(harness).is_some_and(|p| p != Provider::Fake)
        && rest
            .rsplit_once(" · ")
            .is_some_and(|(_, mode)| matches!(mode, "manual" | "skip permissions" | "plan"))
}
/// Sent ahead of a Plan-lane prompt, never stored as the user's words.
pub const PLAN_NOTE: &str = "[koyori plan mode] Investigate as needed, then reply with a concise numbered plan. Do not edit files or run commands that change anything: such requests are declined automatically.\n\n";
impl Launch {
    /// The prompt as sent to the agent: the user's instructions, then
    /// everything else (`body`).
    pub fn prompt(&self, text: &str) -> String {
        let mut out = self.instructions.clone().unwrap_or_default();
        out.push_str(&self.body(text));
        out
    }
    /// The prompt without the instructions block: a subagent's brief, a
    /// switch's carried context, the Plan note, then `text`.
    pub fn body(&self, text: &str) -> String {
        let mut out = String::new();
        if let Some(n) = self.subagent {
            out.push_str(&format!("[koyori subagent of thread #{n}] Work on the task below by yourself, then finish with a short report: what you did, what you found, and anything left open.\n\n"));
        }
        if let Some(h) = &self.handoff {
            out.push_str(h);
        }
        if self.plan {
            out.push_str(PLAN_NOTE);
        }
        out.push_str(text);
        out
    }
    /// The route line's tail: the mode, then the effort when one was asked for.
    pub(super) fn mode(&self) -> String {
        let mode = match (self.skip, self.plan) {
            (_, true) => "plan",
            (true, _) => "skip permissions",
            _ => "manual",
        };
        match &self.effort {
            Some(e) => format!("{mode} · {e} effort"),
            None => mode.into(),
        }
    }
    /// Run in the thread's folder (the process cwd when unset).
    pub fn place(&self, cmd: &mut Command) {
        if !self.cwd.as_os_str().is_empty() {
            cmd.current_dir(&self.cwd);
        }
    }
    pub fn folder(&self) -> Result<String> {
        let cwd = if self.cwd.as_os_str().is_empty() {
            env::current_dir()?
        } else {
            self.cwd.clone()
        };
        Ok(cwd.to_str().context("non UTF8 project")?.to_owned())
    }
}
#[derive(Clone)]
pub struct Mcp {
    pub exe: PathBuf,
    pub env: Vec<(String, String)>,
}
impl Mcp {
    /// The config in a private runtime file, keeping the token out of argv.
    pub fn file(&self, config: &V) -> Result<PathBuf> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let thread = self
            .env
            .iter()
            .find(|(k, _)| k == "KOYORI_MCP_THREAD")
            .map(|(_, v)| v.as_str())
            .filter(|t| t.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            .context("thread")?;
        let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR")?)
            .join("koyori");
        control::private(&dir, false)?;
        let path = dir.join(format!("mcp-{thread}.json"));
        let _ = std::fs::remove_file(&path);
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?
            .write_all(config.to_string().as_bytes())?;
        Ok(path)
    }
}
/// Telemetry for one turn: what the harness reports plus a live speed estimate.
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Stats {
    pub model: Option<String>,
    pub input: u64,
    pub output: u64,
    pub cache: u64,
    pub cost: Option<f64>,
    /// Tokens in context at the end of the turn, and the model's window.
    pub context: Option<u64>,
    pub window: Option<u64>,
    /// Output tokens per second, as reported or estimated.
    pub rate: Option<f64>,
    #[serde(skip)]
    pub chars: usize,
    #[serde(skip)]
    pub first: Option<Instant>,
}
impl Stats {
    /// Fold a finished turn into thread totals; context and speed are the latest.
    pub fn add(&mut self, t: &Stats) {
        self.input += t.input;
        self.output += t.output;
        self.cache += t.cache;
        if let Some(c) = t.cost {
            self.cost = Some(self.cost.unwrap_or(0.0) + c);
        }
        if t.model.is_some() {
            self.model.clone_from(&t.model);
        }
        if t.context.is_some() {
            self.context = t.context;
        }
        if t.window.is_some() {
            self.window = t.window;
        }
        if t.rate.is_some() {
            self.rate = t.rate;
        }
    }
    /// Count streamed text for a live tokens/s estimate (about 4 bytes a token).
    pub fn stream(&mut self, text: &str) {
        let now = Instant::now();
        let first = *self.first.get_or_insert(now);
        self.chars += text.len();
        let secs = now.duration_since(first).as_secs_f64();
        if secs > 0.5 {
            self.rate = Some(self.chars as f64 / 4.0 / secs);
        }
    }
}
pub struct Run {
    pub monitor: gates::Monitor,
    pub stats: Stats,
    /// The harness's own subagents (Claude's Task tool): id, what, finished.
    pub natives: Vec<(String, String, bool)>,
    skip: bool,
    /// Skipping prompts for an agent with no bypass mode: koyori allows for it.
    auto: bool,
    plan: bool,
    pub requests: VecDeque<Request>,
    seen: HashSet<String>,
    tools: HashSet<String>,
    io: Pipes,
    key: String,
    native: Option<String>,
    expected: Option<String>,
    token: Option<String>,
    ready: bool,
    partial: String,
    last: String,
    /// Reasoning not yet recorded (its last line may be incomplete), and the
    /// part of Claude's thinking block already streamed.
    thought: String,
    thinking: String,
    items: usize,
    acp: Option<acp::Acp>,
    codex: Option<codex::Codex>,
}
/// Answer lines holding the agent's reasoning start with this; the transcript
/// shows them apart from text and tool calls.
pub const THOUGHT: &str = "\u{2234} ";
fn contains_key(v: &V, key: &str) -> bool {
    match v {
        V::String(s) => s.contains(key),
        V::Array(a) => a.iter().any(|v| contains_key(v, key)),
        V::Object(o) => o
            .iter()
            .any(|(k, v)| k.contains(key) || contains_key(v, key)),
        _ => false,
    }
}
fn id(v: &V) -> Result<&str> {
    v.as_str()
        .filter(|s| engine::valid_protocol_id(s))
        .context("invalid protocol ID")
}
pub fn identity(
    o: &provider::Options,
    gateway: Option<&provider::Gateway>,
) -> Result<(PathBuf, String)> {
    let path = o.discover()?.canonicalize()?;
    let executable = path.to_str().context("non UTF8 path")?;
    let key = match gateway {
        Some(g) => json!(["claude", executable, g.name, g.model, g.identity]),
        None => json!(["claude", executable, o.model]),
    };
    Ok((path, key.to_string()))
}
/// Tools koyori's MCP server offers; pre-approved since they only reach koyori.
const MCP_TOOLS: &str = "mcp__koyori__delegate,mcp__koyori__agents,mcp__koyori__check,mcp__koyori__propose_todo,mcp__koyori__decision";
/// One printable line for transcript tool rows.
pub(crate) fn oneline(s: &str, n: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(n)
        .collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}
fn tokens(v: &V) -> String {
    v.as_u64().map_or("?".into(), |n| n.to_string())
}
impl Run {
    pub fn refresh(&mut self, db: &Store) -> Result<()> {
        let blocked = self.plan || (self.monitor.rules.plan_first && !db.granted()?);
        for req in &mut self.requests {
            req.allow = if req.sheet.is_some() {
                false
            } else if req.rpc.is_some() {
                acp::allowed(req, blocked)
            } else {
                match req.name.as_str() {
                    "Read" | "Glob" | "Grep" => true,
                    "Edit" | "Write" | "Bash" | "NotebookEdit" => !blocked,
                    _ => false,
                }
            };
        }
        Ok(())
    }
    pub fn start(
        o: &provider::Options,
        gateway: Option<&provider::Gateway>,
        db: &mut Store,
        rules: gates::Rules,
        launch: &Launch,
    ) -> Result<Self> {
        let monitor = gates::Monitor::new(rules, db)?;
        let mut o = o.clone();
        if launch.model.is_some() {
            o.model.clone_from(&launch.model);
        }
        let o = &o;
        db.record(
            "route",
            &format!(
                "claude · {} · {}\n",
                gateway.map_or_else(
                    || o.model.clone().unwrap_or_else(|| "CLI default".into()),
                    provider::Gateway::label
                ),
                launch.mode()
            ),
        )?;
        let (path, key) = identity(o, gateway)?;
        let native = db.native(&key)?;
        let mut cmd = Command::new(env::current_exe()?);
        launch.place(&mut cmd);
        cmd.args(["--trust-workspace", "--turn-worker"]).arg(path);
        cmd.env_clear()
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
                "--permission-mode",
                if launch.skip && !launch.plan {
                    "bypassPermissions"
                } else {
                    "manual"
                },
                "--permission-prompts",
                "host",
                "--permission-prompt-tool",
                "stdio",
                "--strict-mcp-config",
                "--setting-sources",
                if gateway.is_some() { "" } else { "user" },
            ]);
        let mut token = None;
        if let Some(g) = gateway {
            let mut settings = g.settings()?;
            let auth = settings
                .env
                .remove("ANTHROPIC_AUTH_TOKEN")
                .context("gateway token missing")?;
            cmd.env("ANTHROPIC_AUTH_TOKEN", &auth);
            token = Some(auth);
            cmd.args(settings.args).envs(settings.env);
        } else if let Some(m) = &o.model {
            cmd.arg("--model").arg(m);
        }
        if let Some(e) = launch.effort.as_deref().filter(|e| EFFORTS.contains(e)) {
            cmd.arg("--effort").arg(e);
        }
        if let Some(s) = &native {
            cmd.arg("--resume").arg(id(&json!(s))?);
        }
        if let Some(mcp) = &launch.mcp {
            // Claude's stream carries propose_todo and decision calls to koyori.
            let mut env: serde_json::Map<String, V> =
                mcp.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            env.insert("KOYORI_MCP_NOTES".into(), json!("1"));
            let servers =
                json!({"mcpServers":{"koyori":{"command":mcp.exe,"args":["mcp"],"env":env}}});
            cmd.arg("--mcp-config")
                .arg(mcp.file(&servers)?)
                .arg("--allowedTools")
                .arg(MCP_TOOLS)
                .env("MCP_TOOL_TIMEOUT", "3600000");
        }
        let mut io = Pipes::spawn(&mut cmd, gateway, &launch.session)?;
        io.send(json!({"type":"user","message":{"role":"user","content":launch.prompt(&db.history().last().unwrap().prompt)},"parent_tool_use_id":null,"session_id":""}))?;
        Ok(Self {
            monitor,
            stats: Stats::default(),
            natives: vec![],
            skip: launch.skip && !launch.plan,
            auto: false,
            plan: launch.plan,
            io,
            key,
            native,
            expected: gateway.map(|g| g.model.clone()),
            token,
            ready: false,
            partial: String::new(),
            last: String::new(),
            thought: String::new(),
            thinking: String::new(),
            items: 0,
            requests: Default::default(),
            seen: Default::default(),
            tools: Default::default(),
            acp: None,
            codex: None,
        })
    }
    pub fn answer(&mut self, target: &str, allow: bool) -> Result<()> {
        let r = self.requests.front().context("no request")?;
        ensure!(
            target == r.id && (!allow || r.allow),
            "stale or restricted request"
        );
        if r.sheet.is_some() {
            return self.settle(false);
        }
        if self.acp.is_some() {
            return self.answer_acp(allow);
        }
        if self.codex.is_some() {
            return self.answer_codex(allow);
        }
        let response = if allow {
            if let Some(id) = &r.tool_id {
                self.monitor.remember(id, &r.name, &r.input);
            }
            json!({"behavior":"allow","updatedInput":r.input})
        } else {
            json!({"behavior":"deny","message":"Declined by user"})
        };
        self.io.send(json!({"type":"control_response","response":{"subtype":"success","request_id":target,"response":response}}))?;
        self.requests.pop_front();
        Ok(())
    }
    /// Send the answers on the front question card; the line to record.
    pub fn reply(&mut self, target: &str) -> Result<String> {
        let r = self.requests.front().context("no request")?;
        let sheet = r
            .sheet
            .as_ref()
            .filter(|_| r.id == target)
            .context("stale request")?;
        ensure!(sheet.missing().is_none(), "Answer every question first");
        let line = sheet.record();
        self.settle(true)?;
        Ok(line)
    }
    /// Answer the front question card: the answers, or that the user declined.
    fn settle(&mut self, send: bool) -> Result<()> {
        let r = self.requests.front().context("no request")?;
        let sheet = r.sheet.as_ref().context("not a question")?;
        let message = if self.codex.is_some() {
            // An empty map is what Codex makes of a refusal too.
            let result = if send {
                sheet.codex_answers()
            } else {
                json!({"answers":{}})
            };
            json!({"id":r.rpc,"result":result})
        } else {
            ensure!(self.acp.is_none(), "not a question");
            let response = if send {
                let mut input = r.input.clone();
                input["answers"] = sheet.claude_answers();
                json!({"behavior":"allow","updatedInput":input})
            } else {
                json!({"behavior":"deny","message":"The user declined to answer."})
            };
            json!({"type":"control_response","response":{"subtype":"success","request_id":r.id,"response":response}})
        };
        self.io.send(message)?;
        self.requests.pop_front();
        Ok(())
    }
    pub fn poll(&mut self, db: &mut Store) -> Result<bool> {
        let done = self.poll_any(db)?;
        // Plan lane: anything that would change files or run commands is
        // declined; questions wait for the user.
        while self.plan
            && !done
            && let Some(r) = self
                .requests
                .front()
                .filter(|r| !r.allow && r.sheet.is_none())
        {
            let (id, what) = (r.id.clone(), r.summary());
            self.answer(&id, false)?;
            db.record("approval", &format!("\nDeclined in plan mode · {what}\n"))?;
        }
        // Skipping prompts: what the gates let through is allowed at once.
        while self.auto
            && !done
            && let Some(r) = self.requests.front().filter(|r| r.allow)
        {
            let id = r.id.clone();
            self.answer(&id, true)?;
            db.record(
                "approval",
                &format!("\nAllowed once {id} · skipping prompts\n"),
            )?;
        }
        Ok(done)
    }
    fn poll_any(&mut self, db: &mut Store) -> Result<bool> {
        if self.monitor.budget(db, None)? {
            return Ok(false);
        }
        if self.acp.is_some() {
            return self.poll_acp(db);
        }
        if self.codex.is_some() {
            return self.poll_codex(db);
        }
        let mut chunk = String::new();
        for v in self.io.poll()? {
            if let Some(token) = &self.token {
                ensure!(
                    !contains_key(&v, token),
                    "sensitive gateway output rejected"
                );
            }
            let kind = v["type"].as_str().context("invalid Claude frame")?;
            if !v["session_id"].is_null() {
                let s = id(&v["session_id"])?;
                ensure!(
                    self.native.as_deref().is_none_or(|n| n == s),
                    "wrong session"
                )
            }
            if kind == "system" && v["subtype"] == "init" {
                if let Some(expected) = &self.expected {
                    ensure!(v["model"] == *expected, "Claude model mismatch");
                }
                ensure!(
                    !self.ready && self.mode_ok(&v["permissionMode"]),
                    "unsafe or missing permission mode"
                );
                self.stats.model = v["model"].as_str().map(str::to_owned);
                let s = id(&v["session_id"])?;
                self.native = Some(s.into());
                self.ready = true;
                db.record("native", &format!("{}\n{s}", self.key))?;
                continue;
            }
            if kind == "system" {
                ensure!(
                    v["permissionMode"].is_null() || self.mode_ok(&v["permissionMode"]),
                    "unsafe permission change"
                );
                continue;
            }
            ensure!(self.ready, "missing Claude init");
            if kind == "stream_event" {
                ensure!(
                    v["event"]["type"].is_string()
                        && v["event"]["type"] != "error"
                        && v["event"]["error"].is_null(),
                    "Claude stream error"
                );
            }
            if kind == "stream_event" && v["event"]["delta"]["type"] == "thinking_delta" {
                let text = v["event"]["delta"]["thinking"]
                    .as_str()
                    .context("invalid thinking")?;
                if !chunk.is_empty() {
                    self.emit(db, "item.delta", &chunk)?;
                    chunk.clear()
                }
                self.thought.push_str(text);
                self.thinking.push_str(text);
                ensure!(self.thinking.len() <= 262144, "answer limit");
                continue;
            }
            if kind == "stream_event" && v["event"]["delta"]["type"] == "text_delta" {
                let text = v["event"]["delta"]["text"]
                    .as_str()
                    .context("invalid text")?;
                self.think(db, true)?;
                chunk.push_str(text);
                self.partial.push_str(text);
                self.stats.stream(text);
                ensure!(self.partial.len() <= 262144, "answer limit");
                continue;
            }
            self.think(db, true)?;
            if !chunk.is_empty() {
                self.emit(db, "item.delta", &chunk)?;
                chunk.clear()
            }
            match kind {
                "control_request" => {
                    let rid = id(&v["request_id"])?;
                    let q = &v["request"];
                    ensure!(
                        q["subtype"] == "can_use_tool" && q["input"].is_object(),
                        "unsupported control request"
                    );
                    let name = id(&q["tool_name"])?;
                    // ASCII cells only: no bidi, control or zero-width content can hide input.
                    let mut detail = String::new();
                    for c in v.to_string().chars() {
                        ensure!(detail.len() < 16384, "oversized approval");
                        if c.is_ascii_graphic() || c == ' ' {
                            detail.push(c)
                        } else {
                            detail.extend(c.escape_unicode())
                        }
                    }
                    ensure!(
                        detail.len() <= 16384
                            && self.requests.len() < 16
                            && self.seen.len() < 256
                            && self.seen.insert(rid.into()),
                        "oversize or duplicate approval"
                    );
                    // Asked even when prompts are skipped; a malformed one stays an approval.
                    let sheet = (name == "AskUserQuestion")
                        .then(|| question::Sheet::from_claude(&q["input"]))
                        .flatten();
                    if let Some(sheet) = sheet {
                        self.emit(
                            db,
                            "approval",
                            &format!("\nQuestion {rid} · {} · :review\n", sheet.headline()),
                        )?;
                        self.requests.push_back(Request {
                            name: name.into(),
                            tool_id: None,
                            id: rid.into(),
                            detail,
                            allow: false,
                            input: q["input"].clone(),
                            rpc: None,
                            options: vec![],
                            sheet: Some(sheet),
                        });
                        continue;
                    }
                    self.emit(
                        db,
                        "approval",
                        &format!("\nApproval {rid} · {name} · :review\n"),
                    )?;
                    let flags = self.monitor.check(db, name, rid, &q["input"], true)?;
                    if !flags.is_empty() {
                        detail = format!("Gate: {flags} | {detail}");
                    }
                    self.requests.push_back(Request {
                        name: name.into(),
                        tool_id: q["tool_use_id"].as_str().map(str::to_owned),
                        id: rid.into(),
                        detail,
                        allow: false,
                        input: q["input"].clone(),
                        rpc: None,
                        options: vec![],
                        sheet: None,
                    });
                    self.refresh(db)?;
                }
                "control_cancel_request" => {
                    let rid = id(&v["request_id"])?;
                    self.requests.retain(|r| r.id != rid);
                }
                "assistant" | "user" => {
                    ensure!(v["error"].is_null(), "Claude assistant error");
                    let mut full = String::new();
                    for b in v["message"]["content"]
                        .as_array()
                        .context("invalid message")?
                    {
                        match b["type"].as_str() {
                            Some("text") if kind == "assistant" => {
                                full.push_str(b["text"].as_str().context("invalid text")?)
                            }
                            // What the deltas did not already carry.
                            Some("thinking") if kind == "assistant" => {
                                let all = b["thinking"].as_str().unwrap_or_default();
                                let streamed = std::mem::take(&mut self.thinking);
                                let rest = match all.strip_prefix(streamed.as_str()) {
                                    Some(rest) => rest,
                                    None if streamed.is_empty() => all,
                                    None => "",
                                };
                                self.thought.push_str(rest);
                                self.think(db, true)?;
                            }
                            Some("tool_use") if kind == "assistant" => {
                                let name = id(&b["name"])?;
                                let key = id(&b["id"])?;
                                if !self.tools.insert(key.to_owned()) {
                                    continue;
                                }
                                let input = &b["input"];
                                self.monitor.check(db, name, key, input, false)?;
                                self.refresh(db)?;
                                let mut fact = json!({"name":name,"id":key});
                                match name {
                                    "Task" | "Agent" if self.natives.len() < 64 => {
                                        let what = input["description"]
                                            .as_str()
                                            .or(input["subagent_type"].as_str())
                                            .unwrap_or("subagent");
                                        self.natives.push((
                                            key.to_owned(),
                                            oneline(what, 60),
                                            false,
                                        ));
                                        fact["target"] = json!(oneline(what, 60));
                                    }
                                    "TodoWrite" => fact["todos"] = input["todos"].clone(),
                                    "koyori_propose_todo" | "mcp__koyori__propose_todo" => {
                                        fact["title"] = input["title"].clone()
                                    }
                                    "Edit" | "Write" | "Read" | "MultiEdit" | "Bash" => {
                                        let field = if name == "Bash" {
                                            "command"
                                        } else {
                                            "file_path"
                                        };
                                        if let Some(s) =
                                            input[field].as_str().filter(|s| s.len() <= 2048)
                                        {
                                            fact["target"] = json!(s);
                                        }
                                    }
                                    _ => (),
                                }
                                // A malformed proposal is the agent's problem, not a failed turn.
                                let proposal = name.ends_with("propose_todo");
                                let titled = fact["title"].as_str().is_some_and(|t| {
                                    !t.trim().is_empty()
                                        && t.len() <= 512
                                        && !t.chars().any(char::is_control)
                                });
                                if fact.to_string().len() <= 65536 && (!proposal || titled) {
                                    db.record("observation", &fact.to_string())?;
                                }
                                let target = fact["target"]
                                    .as_str()
                                    .map(|t| format!(" {}", oneline(t, 96)))
                                    .unwrap_or_default();
                                self.emit(
                                    db,
                                    "tool",
                                    &format!(
                                        "\nTool {}{target} {}\n",
                                        id(&b["name"])?,
                                        id(&b["id"])?
                                    ),
                                )?;
                            }
                            Some("tool_result") if kind == "user" => {
                                let key = id(&b["tool_use_id"])?;
                                if let Some(n) = self.natives.iter_mut().find(|n| n.0 == key) {
                                    n.2 = true;
                                }
                                if self.monitor.detect(db, Some(key))? {
                                    return Ok(false);
                                }
                                if self.tools.contains(key) && b["is_error"].is_boolean() {
                                    db.record(
                                        "observation",
                                        &json!({"id":key,"failed":b["is_error"]}).to_string(),
                                    )?;
                                }
                                self.emit(
                                    db,
                                    "tool",
                                    &format!(
                                        "\nTool {} {}\n",
                                        id(&b["tool_use_id"])?,
                                        if b["is_error"] == true {
                                            "failed"
                                        } else {
                                            "done"
                                        }
                                    ),
                                )?;
                            }
                            _ => (),
                        }
                    }
                    if !full.is_empty() {
                        self.complete_text(db, full)?
                    }
                }
                "result" => {
                    ensure!(self.requests.is_empty(), "unresolved approval");
                    ensure!(
                        v["subtype"] == "success"
                            && matches!(v["is_error"], V::Null | V::Bool(false)),
                        "Claude result error; check login or limits"
                    );
                    id(&v["session_id"])?;
                    if let Some(s) = v["result"].as_str()
                        && !s.is_empty()
                        && s != self.last
                    {
                        self.complete_text(db, s.into())?
                    }
                    if let Some(note) = v["result"].as_str() {
                        db.record("closing", &note.chars().take(2048).collect::<String>())?;
                    }
                    let u = &v["usage"];
                    if self.monitor.detect(db, None)? || self.monitor.budget(db, Some(u))? {
                        return Ok(false);
                    }
                    self.emit(
                        db,
                        "usage",
                        &format!(
                            "\n{} in / {} out",
                            tokens(&u["input_tokens"]),
                            tokens(&u["output_tokens"])
                        ),
                    )?;
                    self.claude_stats(&v);
                    self.save_stats(db)?;
                    return Ok(true);
                }
                "stream_event" | "rate_limit_event" | "tool_progress" | "tool_use_summary"
                | "auth_status" => (),
                _ => anyhow::bail!("unsupported Claude protocol"),
            }
        }
        self.think(db, false)?;
        if !chunk.is_empty() {
            self.emit(db, "item.delta", &chunk)?
        }
        Ok(false)
    }
    /// Manual ("default") always; bypass only when this turn asked for it.
    fn mode_ok(&self, mode: &V) -> bool {
        matches!(mode.as_str(), Some("manual" | "default"))
            || (self.skip && mode == "bypassPermissions")
    }
    fn claude_stats(&mut self, v: &V) {
        let u = &v["usage"];
        let n = |x: &V| x.as_u64().unwrap_or(0);
        let s = &mut self.stats;
        s.input = n(&u["input_tokens"]);
        s.output = n(&u["output_tokens"]);
        s.cache = n(&u["cache_read_input_tokens"]) + n(&u["cache_creation_input_tokens"]);
        s.cost = v["total_cost_usd"]
            .as_f64()
            .filter(|c| c.is_finite() && *c >= 0.0);
        s.context = Some(s.input + s.cache + s.output);
        if let Some(window) = v["modelUsage"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(|m| m["contextWindow"].as_u64())
            .max()
        {
            s.window = Some(window);
        }
        if let Some(ms) = v["duration_api_ms"].as_u64().filter(|ms| *ms > 0)
            && s.output > 0
        {
            s.rate = Some(s.output as f64 * 1000.0 / ms as f64);
        }
    }
    /// One `stats` event per finished turn; reloaded to total a thread.
    fn save_stats(&mut self, db: &mut Store) -> Result<()> {
        db.record("stats", &serde_json::to_string(&self.stats)?)
    }
    fn complete_text(&mut self, db: &mut Store, full: String) -> Result<()> {
        let partial = std::mem::take(&mut self.partial);
        let rest = full.strip_prefix(&partial).unwrap_or(&full);
        if !rest.is_empty() {
            self.emit(db, "item.delta", rest)?
        }
        self.last = full;
        Ok(())
    }
    /// Record buffered reasoning: whole lines, or all of it when `end` is set,
    /// as `∴ ` lines after a blank line. Callers flush reasoning before text
    /// or a tool line and text before reasoning, so the order holds.
    fn think(&mut self, db: &mut Store, end: bool) -> Result<()> {
        let cut = if end {
            self.thought.len()
        } else {
            self.thought.rfind('\n').map_or(0, |i| i + 1)
        };
        if cut == 0 {
            return Ok(());
        }
        let lines: String = self.thought[..cut]
            .lines()
            .map(|l| l.trim_end().replace("**", ""))
            .filter(|l| !l.trim().is_empty())
            .map(|l| format!("{THOUGHT}{}\n", oneline(&l, 4000)))
            .collect();
        self.thought.drain(..cut);
        if lines.is_empty() {
            return Ok(());
        }
        let answer = &db.history().last().context("no turn")?.answer;
        let lead = if answer.ends_with('\n') { "\n" } else { "\n\n" };
        self.emit(db, "item.delta", &format!("{lead}{lines}"))
    }
    fn emit(&mut self, db: &mut Store, kind: &str, text: &str) -> Result<()> {
        self.items += 1;
        ensure!(
            self.items <= 4096 && db.history().last().unwrap().answer.len() + text.len() <= 262144,
            "answer limit"
        );
        db.record(kind, text)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn levels(names: &[&str]) -> Vec<(String, String)> {
        names
            .iter()
            .map(|n| (n.to_lowercase(), (*n).to_owned()))
            .collect()
    }
    #[test]
    fn effort_cycles_through_the_default() {
        let mut at = None;
        let mut seen = vec![];
        for _ in 0..6 {
            at = next_effort(at.as_deref(), false);
            seen.push(at.clone().unwrap_or_default());
        }
        assert_eq!(seen, ["low", "medium", "high", "xhigh", "max", ""]);
        assert_eq!(next_effort(None, true).as_deref(), Some("max"));
        assert_eq!(next_effort(Some("low"), true), None);
        assert_eq!(next_effort(Some("bogus"), false).as_deref(), Some("low"));
    }
    #[test]
    fn nearest_offered_effort() {
        let codex = levels(&["minimal", "low", "medium", "high", "xhigh"]);
        assert_eq!(nearest("max", &codex).as_deref(), Some("xhigh"));
        assert_eq!(nearest("medium", &codex).as_deref(), Some("medium"));
        let gemini = levels(&["Low", "High"]);
        assert_eq!(nearest("xhigh", &gemini).as_deref(), Some("high"));
        // A tie goes to the lower level.
        assert_eq!(nearest("medium", &gemini).as_deref(), Some("low"));
        // Names it can't place go by position, lowest first.
        let odd = vec![
            ("t1".to_owned(), "Fast".to_owned()),
            ("t2".to_owned(), "Deep".to_owned()),
            ("t3".to_owned(), "Deepest".to_owned()),
        ];
        assert_eq!(nearest("low", &odd).as_deref(), Some("t1"));
        assert_eq!(nearest("high", &odd).as_deref(), Some("t2"));
        assert_eq!(nearest("max", &odd).as_deref(), Some("t3"));
        let named = vec![("v2".to_owned(), "High (slower)".to_owned())];
        assert_eq!(nearest("low", &named).as_deref(), Some("v2"));
        assert_eq!(nearest("high", &[]), None);
    }
    #[test]
    fn route_line_names_the_effort() {
        let mut launch = Launch::default();
        assert_eq!(launch.mode(), "manual");
        launch.effort = Some("high".into());
        launch.plan = true;
        assert_eq!(launch.mode(), "plan · high effort");
    }
    #[test]
    fn route_lines() {
        assert!(route_line("opencode · default · manual"));
        assert!(route_line(
            "opencode · bifrost/anthropic/claude-sonnet-5-5 · plan · max effort"
        ));
        assert!(route_line("claude · lab / x-ai/grok · skip permissions"));
        assert!(route_line("direct · claude/default · manual"));
        assert!(!route_line("fake · default · manual"));
        assert!(!route_line("gemini · default · manual"));
        assert!(!route_line("opencode · default · fast"));
        assert!(!route_line("Approval ask1 · edit · :review"));
    }
    #[test]
    fn handoff_goes_ahead_of_the_prompt() {
        let mut launch = Launch {
            handoff: Some("[koyori handoff] …\n[end of handoff]\n\n".into()),
            plan: true,
            subagent: Some(1),
            ..Default::default()
        };
        let sent = launch.prompt("go on");
        let at = |s: &str| sent.find(s).unwrap();
        assert!(at("[koyori subagent") < at("[koyori handoff]"));
        assert!(at("[end of handoff]") < at(PLAN_NOTE) && sent.ends_with("go on"));
        // The user's instructions go ahead of everything else.
        let block = format!(
            "{INSTRUCTIONS_START} …\n\n## For every orchestrator\nbe brief\n{INSTRUCTIONS_END}\n\n"
        );
        launch.instructions = Some(block.clone());
        let sent = launch.prompt("go on");
        assert_eq!(sent, format!("{block}{}", launch.body("go on")));
        assert!(
            sent.starts_with(INSTRUCTIONS_START)
                && launch.body("go on").starts_with("[koyori subagent")
        );
    }
}
