//! Agent Client Protocol (JSON-RPC 2.0, one object per line) for Antigravity
//! (`agy acp`) and DeepSeek Harness (`dsh --profile acp`). Like the Claude
//! adapter, one process per prompt: initialize, resume or load the thread's
//! session or create one, prompt, stream updates, and close the session when
//! the agent offers that. koyori offers no filesystem or terminal methods; the
//! agent asks before acting and each request is answered once with one of the
//! options it offered.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Init,
    Session,
    Model,
    Effort,
    Prompt,
    Close,
}
pub struct Acp {
    phase: Phase,
    next: u64,
    cwd: String,
    prompt: String,
    asks: u64,
    plans: u64,
    model: Option<String>,
    servers: V,
    /// The effort asked for, and the session's config options as last reported.
    effort: Option<String>,
    options: V,
    /// Antigravity or DeepSeek Harness.
    harness: Provider,
    /// The agent offers `session/close`: the turn ends by closing the session.
    close: bool,
}
/// How each ACP agent starts: its arguments, and the flag that skips its
/// permission prompts (DeepSeek Harness has none: koyori answers for it).
fn launch_args(p: Provider) -> (&'static [&'static str], Option<&'static str>) {
    match p {
        Provider::Dsh => (&["--profile", "acp"], None),
        _ => (
            &["acp", "--disable-telemetry"],
            Some("--dangerously-skip-permissions"),
        ),
    }
}
/// Where to sign in when the agent reports an authentication problem.
fn login_hint(p: Provider) -> &'static str {
    match p {
        Provider::Dsh => " · set DEEPSEEK_API_KEY, or save a key with `dsh web` in a terminal",
        _ => " · run `agy login` in a terminal",
    }
}
/// A `select` config option and its (value, name) choices.
fn select(options: &V, pick: impl Fn(&V) -> bool) -> Option<(String, Vec<(String, String)>)> {
    let o = options
        .as_array()?
        .iter()
        .find(|o| o["type"] == "select" && pick(o))?;
    let id = o["id"]
        .as_str()
        .filter(|i| !i.is_empty() && i.len() <= 128)?;
    // A flat list of values, or groups of them.
    let values: Vec<(String, String)> = o["options"]
        .as_array()?
        .iter()
        .flat_map(|x| match x["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![x],
        })
        .take(32)
        .filter_map(|x| {
            let value = x["value"].as_str().filter(|v| v.len() <= 128)?;
            Some((value.to_owned(), plain(&x["name"], 40)))
        })
        .collect();
    (!values.is_empty()).then(|| (id.to_owned(), values))
}
/// The session's reasoning level selector (DeepSeek Harness calls it
/// `reasoning_effort`).
fn thought_level(options: &V) -> Option<(String, Vec<(String, String)>)> {
    select(options, |o| {
        o["category"] == "thought_level" || o["id"] == "reasoning_effort"
    })
}
/// The session's model selector, for agents that offer models as an option.
fn model_option(options: &V) -> Option<(String, Vec<(String, String)>)> {
    select(options, |o| o["category"] == "model")
}
/// The model that selector has chosen.
fn current_model(options: &V) -> Option<&str> {
    options
        .as_array()?
        .iter()
        .find(|o| o["type"] == "select" && o["category"] == "model")?["currentValue"]
        .as_str()
}
/// The ACP agent's executable and the session identity pinned to a thread.
pub fn identity(p: Provider) -> Result<(PathBuf, String)> {
    let path = harness::find(p.name(), None)
        .with_context(|| format!("{} missing · /connect installs it", p.label()))?
        .canonicalize()?;
    let key = json!([p.name(), path.to_str().context("non UTF8 path")?]).to_string();
    Ok((path, key))
}
/// Allowing needs an allow-once option; edits and commands wait for an approved plan.
pub(super) fn allowed(r: &Request, blocked: bool) -> bool {
    r.options.iter().any(|o| o.1 == "allow_once")
        && !(blocked && matches!(r.name.as_str(), "edit" | "delete" | "move" | "execute"))
}
/// ASCII cells only, so the review card cannot hide content.
fn ascii(v: &V) -> Result<String> {
    let mut out = String::new();
    for c in v.to_string().chars() {
        ensure!(out.len() < 16384, "oversized approval");
        if c.is_ascii_graphic() || c == ' ' {
            out.push(c)
        } else {
            out.extend(c.escape_unicode())
        }
    }
    Ok(out)
}
/// One printable line, bounded.
fn plain(v: &V, n: usize) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(n)
        .collect()
}
/// A tool line's label, "Read src/side.rs" or "Run cargo test": the verb for
/// its kind, unless the agent's title already starts with a capitalized word.
fn tool_label(kind: &str, title: &str) -> String {
    let verb = match kind {
        "read" => "Read",
        "edit" => "Edit",
        "delete" => "Delete",
        "move" => "Move",
        "search" => "Search",
        "execute" => "Run",
        "think" => "Think",
        "fetch" => "Fetch",
        _ => "Call",
    };
    match title.chars().next() {
        None => verb.into(),
        Some(c) if c.is_uppercase() => title.into(),
        Some(_) => format!("{verb} {title}"),
    }
}
fn tool_id(v: &V) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
        .take(64)
        .collect()
}
impl Run {
    pub fn start_acp(
        db: &mut Store,
        rules: gates::Rules,
        launch: &Launch,
        harness: Provider,
    ) -> Result<Self> {
        let monitor = gates::Monitor::new(rules, db)?;
        db.record(
            "route",
            &format!(
                "{} · {} · {}\n",
                harness.name(),
                launch.model.as_deref().unwrap_or("default"),
                launch.mode()
            ),
        )?;
        let (path, key) = identity(harness)?;
        let native = db.native(&key)?;
        let mut cmd = Command::new(env::current_exe()?);
        launch.place(&mut cmd);
        let (args, bypass) = launch_args(harness);
        cmd.args(["--trust-workspace", "--turn-worker"])
            .arg(path)
            .env_clear()
            .args(args);
        let skip = launch.skip && !launch.plan;
        if let Some(flag) = bypass.filter(|_| skip) {
            cmd.arg(flag);
        }
        // DeepSeek Harness reads its key and its home from the environment.
        if harness == Provider::Dsh {
            for k in ["DEEPSEEK_API_KEY", "DSH_HOME"] {
                if let Some(v) = env::var_os(k) {
                    cmd.env(k, v);
                }
            }
        }
        let servers = match &launch.mcp {
            Some(m) => json!([{"name":"koyori","command":m.exe,"args":["mcp"],
                "env":m.env.iter().map(|(k, v)| json!({"name":k,"value":v})).collect::<Vec<_>>()}]),
            None => json!([]),
        };
        let mut io = Pipes::spawn(&mut cmd, None, &launch.session)?;
        io.send(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{
            "protocolVersion":1,
            "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},
            "clientInfo":{"name":"koyori","version":env!("CARGO_PKG_VERSION")}}}))?;
        let cwd = launch.folder()?;
        let prompt = launch.prompt(&db.history().last().context("no turn")?.prompt);
        Ok(Self {
            monitor,
            stats: Stats::default(),
            natives: vec![],
            skip,
            auto: skip && bypass.is_none(),
            plan: launch.plan,
            io,
            key,
            native,
            expected: None,
            token: None,
            ready: false,
            partial: String::new(),
            last: String::new(),
            thought: String::new(),
            thinking: String::new(),
            items: 0,
            requests: Default::default(),
            seen: Default::default(),
            tools: Default::default(),
            acp: Some(Acp {
                phase: Phase::Init,
                next: 0,
                cwd,
                prompt,
                asks: 0,
                plans: 0,
                model: launch.model.clone(),
                servers,
                effort: launch
                    .effort
                    .clone()
                    .filter(|e| EFFORTS.contains(&e.as_str())),
                options: V::Null,
                harness,
                close: false,
            }),
            codex: None,
        })
    }
    /// Close the session when the agent offers it, so it saves the turn
    /// before the process goes; then the turn is done.
    fn close(&mut self, db: &mut Store) -> Result<bool> {
        if self.acp().close {
            let session = self.native.clone();
            self.call("session/close", json!({"sessionId":session}))?;
            self.acp().phase = Phase::Close;
            return Ok(false);
        }
        self.finish(db)
    }
    fn finish(&mut self, db: &mut Store) -> Result<bool> {
        let tail = self.partial.len().saturating_sub(2048);
        let start = (tail..=self.partial.len())
            .find(|i| self.partial.is_char_boundary(*i))
            .unwrap_or(tail);
        db.record("closing", &self.partial[start..])?;
        if self.monitor.detect(db, None)? {
            return Ok(false);
        }
        self.save_stats(db)?;
        Ok(true)
    }
    /// Select the thread's model: through `session/set_model` when the agent
    /// lists models, or its model config option. False when not offered.
    fn pick_model(&mut self, session: &V) -> Result<bool> {
        let Some(want) = self.acp().model.clone() else {
            return Ok(false);
        };
        let listed = session["models"]["availableModels"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["modelId"] == want.as_str()));
        let id = self.native.clone();
        if listed {
            self.call("session/set_model", json!({"sessionId":id,"modelId":want}))?;
        } else if let Some((option, _)) = model_option(&self.acp().options)
            .filter(|(_, values)| values.iter().any(|v| v.0 == want))
        {
            self.call(
                "session/set_config_option",
                json!({"sessionId":id,"configId":option,"value":want}),
            )?;
        } else {
            return Ok(false);
        }
        self.stats.model = Some(want);
        self.acp().phase = Phase::Model;
        Ok(true)
    }
    /// Set the reasoning level when one was asked for and the agent offers
    /// one, then prompt.
    fn effort(&mut self, db: &mut Store) -> Result<()> {
        let Some(want) = self.acp().effort.clone() else {
            return self.prompt();
        };
        let level = thought_level(&self.acp().options);
        let chosen = level
            .as_ref()
            .and_then(|(id, values)| Some((id, nearest(&want, values)?)));
        let Some((id, value)) = chosen else {
            self.emit(
                db,
                "item.delta",
                &format!("(effort {want} not offered; using the default)\n"),
            )?;
            return self.prompt();
        };
        if !value.eq_ignore_ascii_case(&want) {
            self.emit(
                db,
                "item.delta",
                &format!(
                    "(effort {want} not offered; using {})\n",
                    plain(&json!(value), 40)
                ),
            )?;
        }
        let session = self.native.clone();
        let id = id.clone();
        self.call(
            "session/set_config_option",
            json!({"sessionId":session,"configId":id,"value":value}),
        )?;
        self.acp().phase = Phase::Effort;
        Ok(())
    }
    fn prompt(&mut self) -> Result<()> {
        let prompt = self.acp().prompt.clone();
        let session = self.native.clone();
        self.call(
            "session/prompt",
            json!({"sessionId":session,"prompt":[{"type":"text","text":prompt}]}),
        )?;
        self.acp().phase = Phase::Prompt;
        Ok(())
    }
    fn acp(&mut self) -> &mut Acp {
        self.acp.as_mut().expect("ACP run")
    }
    fn call(&mut self, method: &str, params: V) -> Result<()> {
        let a = self.acp();
        a.next += 1;
        let id = a.next;
        self.io
            .send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
    }
    pub(super) fn answer_acp(&mut self, allow: bool) -> Result<()> {
        let r = self.requests.front().context("no request")?;
        let option = if allow {
            r.options.iter().find(|o| o.1 == "allow_once")
        } else {
            r.options
                .iter()
                .find(|o| o.1 == "reject_once")
                .or_else(|| r.options.iter().find(|o| o.1 == "reject_always"))
        };
        let outcome = match option {
            Some((id, _)) => json!({"outcome":"selected","optionId":id}),
            None if allow => anyhow::bail!("no allow-once option offered"),
            None => json!({"outcome":"cancelled"}),
        };
        let reply = json!({"jsonrpc":"2.0","id":r.rpc,"result":{"outcome":outcome}});
        if allow {
            self.monitor.remember(&r.id, &r.name, &r.input);
        }
        self.io.send(reply)?;
        self.requests.pop_front();
        Ok(())
    }
    /// Record pending reasoning, then pending text (only one is ever pending).
    fn flush(&mut self, db: &mut Store, chunk: &mut String) -> Result<()> {
        self.think(db, true)?;
        if !chunk.is_empty() {
            self.emit(db, "item.delta", chunk)?;
            chunk.clear();
        }
        Ok(())
    }
    pub(super) fn poll_acp(&mut self, db: &mut Store) -> Result<bool> {
        let mut chunk = String::new();
        for v in self.io.poll()? {
            ensure!(v["jsonrpc"] == "2.0", "invalid ACP frame");
            let phase = self.acp().phase;
            if phase == Phase::Prompt
                && let Some(s) = v["params"]["sessionId"].as_str()
            {
                ensure!(Some(s) == self.native.as_deref(), "wrong session");
            }
            match (v["method"].as_str(), v.get("id")) {
                (None, Some(answer)) => {
                    ensure!(
                        answer.as_u64() == Some(self.acp().next),
                        "unexpected ACP response"
                    );
                    if !v["error"].is_null() {
                        let message = plain(&v["error"]["message"], 300);
                        // A level the agent turned down: the turn goes on without it.
                        if phase == Phase::Effort {
                            self.emit(db, "item.delta", &format!("(effort not set: {message})\n"))?;
                            self.prompt()?;
                            continue;
                        }
                        // The answer is in; a session that won't close stays the agent's business.
                        if phase == Phase::Close {
                            return self.finish(db);
                        }
                        let lower = message.to_lowercase();
                        let hint = if ["auth", "api key", "credential", "401"]
                            .iter()
                            .any(|k| lower.contains(k))
                        {
                            login_hint(self.acp().harness)
                        } else {
                            ""
                        };
                        anyhow::bail!("{message}{hint}");
                    }
                    let r = &v["result"];
                    if r["configOptions"].is_array() {
                        self.acp().options = r["configOptions"].clone();
                    }
                    match phase {
                        Phase::Init => {
                            ensure!(r["protocolVersion"] == 1, "unsupported ACP version");
                            let cwd = self.acp().cwd.clone();
                            let servers = self.acp().servers.clone();
                            let caps = &r["agentCapabilities"];
                            self.acp().close = caps["sessionCapabilities"]["close"].is_object();
                            match self.native.clone() {
                                Some(s) => {
                                    // Resume when offered: neither replays the history koyori has.
                                    let method =
                                        if caps["sessionCapabilities"]["resume"].is_object() {
                                            "session/resume"
                                        } else {
                                            ensure!(
                                                caps["loadSession"] == true,
                                                "{} can't resume this thread; open a new one",
                                                self.acp().harness.label()
                                            );
                                            "session/load"
                                        };
                                    self.call(
                                        method,
                                        json!({"sessionId":s,"cwd":cwd,"mcpServers":servers}),
                                    )?
                                }
                                None => self
                                    .call("session/new", json!({"cwd":cwd,"mcpServers":servers}))?,
                            }
                            self.acp().phase = Phase::Session;
                        }
                        Phase::Session => {
                            if self.native.is_none() {
                                let s = id(&r["sessionId"])?.to_owned();
                                db.record("native", &format!("{}\n{s}", self.key))?;
                                self.native = Some(s);
                            }
                            self.ready = true;
                            let options = self.acp().options.clone();
                            let option = model_option(&options);
                            self.stats.model = r["models"]["currentModelId"]
                                .as_str()
                                .or_else(|| current_model(&options))
                                .map(|m| plain(&json!(m), 80));
                            // Remember what the agent offers for the model pickers.
                            let mut list: Vec<(String, String)> = r["models"]["availableModels"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .take(200)
                                .filter_map(|m| {
                                    Some((m["modelId"].as_str()?.to_owned(), plain(&m["name"], 60)))
                                })
                                .collect();
                            if list.is_empty() {
                                list = option.map(|(_, values)| values).unwrap_or_default();
                            }
                            if !list.is_empty() {
                                let _ = catalog::remember(self.acp().harness.name(), &list);
                            }
                            // A requested model applies when the agent offers it.
                            if self.pick_model(r)? {
                                continue;
                            }
                            if let Some(m) = self.acp().model.clone() {
                                self.emit(
                                    db,
                                    "item.delta",
                                    &format!("(model {m} not offered; using the default)\n"),
                                )?;
                            }
                            self.effort(db)?;
                        }
                        Phase::Model => self.effort(db)?,
                        Phase::Effort => self.prompt()?,
                        Phase::Prompt => {
                            self.flush(db, &mut chunk)?;
                            ensure!(self.requests.is_empty(), "unresolved approval");
                            let reason = r["stopReason"].as_str().context("invalid ACP result")?;
                            match reason {
                                "refusal" => {
                                    self.emit(db, "item.delta", "\n(declined by the agent)")?
                                }
                                "max_tokens" | "max_turn_requests" => {
                                    self.emit(db, "item.delta", &format!("\n(stopped: {reason})"))?
                                }
                                _ => (),
                            }
                            if self.close(db)? {
                                return Ok(true);
                            }
                            if self.acp().phase == Phase::Close {
                                continue;
                            }
                            return Ok(false);
                        }
                        Phase::Close => return self.finish(db),
                    }
                }
                (Some("session/update"), None) => {
                    let u = &v["params"]["update"];
                    // Options can change with the model; the latest list counts.
                    if u["sessionUpdate"] == "config_option_update"
                        && u["configOptions"].is_array()
                        && (self.native.is_none()
                            || v["params"]["sessionId"].as_str() == self.native.as_deref())
                    {
                        self.acp().options = u["configOptions"].clone();
                        continue;
                    }
                    // A loaded session replays its history first; only this turn counts.
                    if phase != Phase::Prompt {
                        continue;
                    }
                    match u["sessionUpdate"].as_str() {
                        Some("agent_message_chunk") if u["content"]["type"] == "text" => {
                            let text = u["content"]["text"].as_str().context("invalid text")?;
                            self.think(db, true)?;
                            chunk.push_str(text);
                            self.partial.push_str(text);
                            self.stats.stream(text);
                            ensure!(self.partial.len() <= 262144, "answer limit");
                        }
                        Some("agent_thought_chunk") if u["content"]["type"] == "text" => {
                            let text = u["content"]["text"].as_str().context("invalid text")?;
                            if !chunk.is_empty() {
                                self.emit(db, "item.delta", &chunk)?;
                                chunk.clear();
                            }
                            self.thought.push_str(text);
                            ensure!(self.thought.len() <= 262144, "answer limit");
                        }
                        Some("tool_call") => {
                            self.flush(db, &mut chunk)?;
                            let key = tool_id(&u["toolCallId"]);
                            ensure!(self.tools.len() < 4096, "too many tool calls");
                            if key.is_empty() || !self.tools.insert(key.clone()) {
                                continue;
                            }
                            let title = plain(&u["title"], 160);
                            let mut fact = json!({"name":plain(&u["kind"], 32),"id":key});
                            match u["locations"][0]["path"].as_str() {
                                Some(p) if p.len() <= 2048 => fact["target"] = json!(p),
                                _ if !title.is_empty() => fact["target"] = json!(title),
                                _ => (),
                            }
                            db.record("observation", &fact.to_string())?;
                            let label = tool_label(u["kind"].as_str().unwrap_or_default(), &title);
                            self.emit(db, "tool", &format!("\nTool {label} {key}\n"))?;
                        }
                        Some("tool_call_update") => {
                            let key = tool_id(&u["toolCallId"]);
                            if let Some(status @ ("completed" | "failed")) = u["status"].as_str()
                                && self.tools.contains(&key)
                            {
                                self.flush(db, &mut chunk)?;
                                let failed = status == "failed";
                                db.record(
                                    "observation",
                                    &json!({"id":key,"failed":failed}).to_string(),
                                )?;
                                self.emit(
                                    db,
                                    "tool",
                                    &format!(
                                        "\nTool {key} {}\n",
                                        if failed { "failed" } else { "done" }
                                    ),
                                )?;
                            }
                        }
                        Some("plan") => {
                            // Mirrored like Claude's TodoWrite, only when every entry is well formed.
                            let todos: Vec<V> = u["entries"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|e| {
                                    let content = e["content"].as_str().filter(|s| {
                                        !s.trim().is_empty()
                                            && s.len() <= 512
                                            && !s.chars().any(char::is_control)
                                    })?;
                                    let status = e["status"].as_str().filter(|s| {
                                        matches!(*s, "pending" | "in_progress" | "completed")
                                    })?;
                                    Some(json!({"content":content,"status":status}))
                                })
                                .collect();
                            let count = u["entries"].as_array().map_or(0, Vec::len);
                            if !todos.is_empty() && todos.len() == count && count <= 100 {
                                self.acp().plans += 1;
                                let id = format!("plan{}", self.acp().plans);
                                db.record(
                                    "observation",
                                    &json!({"name":"TodoWrite","id":id,"todos":todos}).to_string(),
                                )?;
                            }
                        }
                        _ => (),
                    }
                }
                (Some("session/request_permission"), Some(rpc)) => {
                    self.flush(db, &mut chunk)?;
                    ensure!(rpc.is_u64() || rpc.is_string(), "invalid ACP id");
                    let rpc = rpc.clone();
                    let p = &v["params"];
                    let tool = &p["toolCall"];
                    let kind = tool["kind"]
                        .as_str()
                        .filter(|k| {
                            matches!(
                                *k,
                                "read"
                                    | "edit"
                                    | "delete"
                                    | "move"
                                    | "search"
                                    | "execute"
                                    | "think"
                                    | "fetch"
                                    | "switch_mode"
                            )
                        })
                        .unwrap_or("other");
                    let options: Vec<(String, String)> = p["options"]
                        .as_array()
                        .context("invalid permission request")?
                        .iter()
                        .filter_map(|o| {
                            Some((
                                o["optionId"].as_str()?.to_owned(),
                                o["kind"].as_str()?.to_owned(),
                            ))
                        })
                        .take(8)
                        .collect();
                    ensure!(!options.is_empty(), "permission request without options");
                    self.acp().asks += 1;
                    let rid = format!("ask{}", self.acp().asks);
                    ensure!(
                        self.requests.len() < 16 && self.acp().asks < 256,
                        "too many approvals"
                    );
                    let title = plain(&tool["title"], 160);
                    let path = tool["locations"][0]["path"].as_str().unwrap_or("?");
                    // Map onto the tool names the gate rules know.
                    let (gate, input) = match kind {
                        "edit" | "delete" | "move" => ("Edit", json!({"file_path":path})),
                        "execute" => (
                            "Bash",
                            json!({"command":tool["rawInput"]["command"].as_str().unwrap_or(&title)}),
                        ),
                        _ => (kind, json!({"title":title})),
                    };
                    let flags = self.monitor.check(db, gate, &rid, &input, true)?;
                    let mut detail = ascii(p)?;
                    if !flags.is_empty() {
                        detail = format!("Gate: {flags} | {detail}");
                    }
                    let label = if title.is_empty() { kind } else { &title };
                    self.emit(
                        db,
                        "approval",
                        &format!("\nApproval {rid} · {label} · :review\n"),
                    )?;
                    self.requests.push_back(Request {
                        name: kind.into(),
                        tool_id: None,
                        id: rid,
                        detail,
                        allow: false,
                        input,
                        rpc: Some(rpc),
                        options,
                        sheet: None,
                    });
                    self.refresh(db)?;
                }
                (Some(_), Some(rpc)) => {
                    // No client filesystem or terminal is offered.
                    let reply = json!({"jsonrpc":"2.0","id":rpc,"error":{"code":-32601,"message":"not offered by koyori"}});
                    self.io.send(reply)?;
                }
                _ => (),
            }
        }
        // Whole reasoning lines now; a partial one waits for the rest.
        self.think(db, false)?;
        if !chunk.is_empty() {
            self.emit(db, "item.delta", &chunk)?;
        }
        Ok(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thought_level_options() {
        let flat = json!([
            {"id":"model","category":"model","type":"select","currentValue":"a","options":[{"value":"a","name":"A"}]},
            {"id":"think","category":"thought_level","type":"select","currentValue":"low",
             "options":[{"value":"low","name":"Low"},{"value":"high","name":"High"}]}
        ]);
        let (id, values) = thought_level(&flat).unwrap();
        assert_eq!(id, "think");
        assert_eq!(nearest("max", &values).as_deref(), Some("high"));
        let grouped = json!([{"id":"t","category":"thought_level","type":"select","currentValue":"x",
            "options":[{"group":"g","name":"G","options":[{"value":"x","name":"Minimal"},{"value":"y","name":"Medium"}]}]}]);
        let (_, values) = thought_level(&grouped).unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(nearest("low", &values).as_deref(), Some("x"));
        assert!(
            thought_level(
                &json!([{"id":"b","category":"thought_level","type":"boolean","currentValue":true}])
            )
            .is_none()
        );
        assert!(thought_level(&V::Null).is_none());
    }
    #[test]
    fn tool_labels() {
        assert_eq!(tool_label("read", "src/side.rs"), "Read src/side.rs");
        assert_eq!(tool_label("execute", "cargo test"), "Run cargo test");
        assert_eq!(tool_label("edit", "Write notes.md"), "Write notes.md");
        assert_eq!(tool_label("other", ""), "Call");
    }
}
