//! Agent Client Protocol (JSON-RPC 2.0, one object per line) for Antigravity
//! (`agy acp`), DeepSeek Harness (`dsh --profile acp`) and OpenCode
//! (`opencode acp`). Like the Claude adapter, one process per prompt:
//! initialize, resume or load the thread's session or create one, prompt,
//! stream updates, and close the session when the agent offers that. koyori
//! offers no filesystem or terminal methods; the agent asks before acting and
//! each request is answered once with one of the options it offered.
use super::*;
use std::collections::HashMap;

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
    /// Antigravity, DeepSeek Harness or OpenCode.
    harness: Provider,
    /// The agent offers `session/close`: the turn ends by closing the session.
    close: bool,
    /// The route line's mode, for the line naming the model that ran.
    mode: String,
    /// The thread's cost so far: OpenCode reports the session's in total.
    spent: f64,
    /// Tool calls announced by name only, drawn once their input arrives.
    waiting: HashMap<String, V>,
}
/// How each ACP agent starts: its arguments, and the flag that skips its
/// permission prompts (DeepSeek Harness and OpenCode have none over ACP:
/// koyori answers for them).
fn launch_args(p: Provider) -> (&'static [&'static str], Option<&'static str>) {
    match p {
        Provider::Dsh => (&["--profile", "acp"], None),
        Provider::OpenCode => (&["acp"], None),
        // koyori's own agent: koyori answers its requests when prompts are skipped.
        Provider::Direct => (&["agent"], None),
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
        // `opencode acp` runs a private server, which never loads the keys
        // `opencode service set env` gave OpenCode's own background service.
        Provider::OpenCode => {
            " · run `opencode auth login` in a terminal, or export the provider's key (e.g. BIFROST_API_KEY) where koyori starts, then `koyori service restart`; keys set with `opencode service set env` don't reach `opencode acp`"
        }
        // Direct's own errors say which login or key to fix.
        Provider::Direct => "",
        _ => " · run `agy login` in a terminal",
    }
}
/// OpenCode's inline config for a turn that doesn't skip prompts: the user's
/// own `OPENCODE_CONFIG_CONTENT`, if any, then rules that make file edits
/// and shell commands ask. OpenCode loads it above the user's and project
/// config files and takes the last matching rule, so these win over a
/// blanket allow; rules set for one agent and approvals saved as "always"
/// still apply.
fn opencode_asks(own: Option<&str>) -> Result<String> {
    let mut doc = match own.filter(|c| !c.trim().is_empty()) {
        Some(c) => serde_json::from_str::<V>(c)
            .ok()
            .filter(|d| d.is_object() && (d["permissions"].is_null() || d["permissions"].is_array()))
            .context("OPENCODE_CONFIG_CONTENT isn't a JSON object koyori can add its ask rules to · unset it, or skip permission prompts")?,
        None => json!({}),
    };
    let mut rules = doc["permissions"].as_array().cloned().unwrap_or_default();
    for action in ["edit", "shell"] {
        rules.push(json!({"action":action,"resource":"*","effect":"ask"}));
    }
    doc["permissions"] = json!(rules);
    Ok(doc.to_string())
}
/// A `select` config option and up to `limit` of its (value, name) choices.
fn select(
    options: &V,
    limit: usize,
    pick: impl Fn(&V) -> bool,
) -> Option<(String, Vec<(String, String)>)> {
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
        .take(limit)
        .filter_map(|x| {
            let value = x["value"].as_str().filter(|v| v.len() <= 128)?;
            Some((value.to_owned(), plain(&x["name"], 60)))
        })
        .collect();
    (!values.is_empty()).then(|| (id.to_owned(), values))
}
/// The session's reasoning level selector (DeepSeek Harness calls it
/// `reasoning_effort`, OpenCode `effort`: the variants of its model).
fn thought_level(options: &V) -> Option<(String, Vec<(String, String)>)> {
    select(options, 32, |o| {
        o["category"] == "thought_level" || o["id"] == "reasoning_effort"
    })
}
/// The session's model selector, for agents that offer models as an option.
/// OpenCode lists every model of every configured provider there.
fn model_option(options: &V) -> Option<(String, Vec<(String, String)>)> {
    select(options, catalog::MODELS, |o| o["category"] == "model")
}
/// OpenCode announces a tool call by its tool's name before the input
/// arrives (a shell's command, a file's path); such a call is drawn once an
/// update brings them.
fn bare(u: &V) -> bool {
    u["name"]
        .as_str()
        .is_some_and(|n| u["title"].as_str() == Some(n))
        && (u["kind"] == "execute" || u["locations"].as_array().is_none_or(Vec::is_empty))
}
/// What a tool call acts on: its title, or for a call titled by its tool's
/// name, its first location, relative to the project when inside it.
fn tool_target(u: &V, cwd: &str) -> String {
    let title = plain(&u["title"], 160);
    let named = u["name"].as_str().is_some_and(|n| n == title);
    match u["locations"][0]["path"].as_str() {
        Some(p) if named => {
            let p = p
                .strip_prefix(cwd)
                .and_then(|r| r.strip_prefix('/'))
                .unwrap_or(p);
            plain(&json!(p), 160)
        }
        _ => title,
    }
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
/// Direct is koyori itself; its conversations live in koyori's state, so its
/// key names no executable and a rebuild keeps the thread.
pub fn identity(p: Provider) -> Result<(PathBuf, String)> {
    if p == Provider::Direct {
        return Ok((env::current_exe()?, json!(["direct"]).to_string()));
    }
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
        // DeepSeek Harness reads its key and home from the environment,
        // OpenCode its config and the provider keys its config names.
        cmd.envs(harness.passed_env());
        // OpenCode allows everything its config doesn't restrict. Unless the
        // turn skips prompts, its edits and commands must ask, so they reach
        // the review card and the Plan lane can decline them.
        if harness == Provider::OpenCode && !skip {
            let own = env::var("OPENCODE_CONFIG_CONTENT").ok();
            cmd.env("OPENCODE_CONFIG_CONTENT", opencode_asks(own.as_deref())?);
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
                mode: launch.mode(),
                spent: launch.spent,
                waiting: HashMap::new(),
            }),
            codex: None,
        })
    }
    /// A second route line once the session says which model runs: the
    /// model behind "default", or the default behind a model not offered.
    /// The transcript's footer takes the last route line.
    fn ran(&mut self, db: &mut Store, model: &str) -> Result<()> {
        let a = self.acp();
        let line = format!("{} · {} · {}\n", a.harness.name(), model, a.mode);
        let answer = &db.history().last().context("no turn")?.answer;
        let lead = if answer.ends_with('\n') { "" } else { "\n" };
        self.emit(db, "route", &format!("{lead}{line}"))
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
    /// lists models, or its model config option; a resumed session may have
    /// it already. False when not offered.
    fn pick_model(&mut self, session: &V) -> Result<bool> {
        let Some(want) = self.acp().model.clone() else {
            return Ok(false);
        };
        let options = self.acp().options.clone();
        let current = session["models"]["currentModelId"]
            .as_str()
            .or_else(|| current_model(&options))
            == Some(want.as_str());
        let listed = session["models"]["availableModels"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["modelId"] == want.as_str()));
        let id = self.native.clone();
        if current {
            // Nothing to send; the effort follows.
        } else if listed {
            self.call("session/set_model", json!({"sessionId":id,"modelId":want}))?;
            self.acp().phase = Phase::Model;
        } else if let Some((option, _)) = model_option(&options).filter(|(_, values)| {
            // Direct takes any BACKEND/MODEL and says why when it can't.
            self.acp
                .as_ref()
                .is_some_and(|a| a.harness == Provider::Direct)
                || values.iter().any(|v| v.0 == want)
        }) {
            self.call(
                "session/set_config_option",
                json!({"sessionId":id,"configId":option,"value":want}),
            )?;
            self.acp().phase = Phase::Model;
        } else {
            return Ok(false);
        }
        self.stats.model = Some(want);
        Ok(true)
    }
    /// Token use from the prompt's reply, when the agent reports it.
    fn usage(&mut self, db: &mut Store, u: &V) -> Result<()> {
        let (Some(input), Some(output)) = (u["inputTokens"].as_u64(), u["outputTokens"].as_u64())
        else {
            return Ok(());
        };
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        self.stats.input = input;
        self.stats.output = output;
        self.stats.cache = n("cachedReadTokens") + n("cachedWriteTokens");
        self.emit(db, "usage", &format!("\n{input} in / {output} out"))
    }
    /// The `Tool …` line for a call, and its observation.
    fn tool_line(&mut self, db: &mut Store, key: String, u: &V) -> Result<()> {
        ensure!(self.tools.len() < 4096, "too many tool calls");
        if key.is_empty() || !self.tools.insert(key.clone()) {
            return Ok(());
        }
        let target = tool_target(u, &self.acp().cwd);
        let mut fact = json!({"name":plain(&u["kind"], 32),"id":key});
        match u["locations"][0]["path"].as_str() {
            Some(p) if p.len() <= 2048 => fact["target"] = json!(p),
            _ if !target.is_empty() => fact["target"] = json!(target),
            _ => (),
        }
        db.record("observation", &fact.to_string())?;
        let label = tool_label(u["kind"].as_str().unwrap_or_default(), &target);
        self.emit(db, "tool", &format!("\nTool {label} {key}\n"))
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
                                .take(catalog::MODELS)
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
                            // A requested model applies when the agent offers it;
                            // otherwise the footer names the one that runs.
                            if self.pick_model(r)? {
                                if self.acp().phase == Phase::Model {
                                    continue;
                                }
                            } else if let Some(m) = self.acp().model.clone() {
                                let now = self.stats.model.clone();
                                self.ran(db, now.as_deref().unwrap_or("default"))?;
                                self.emit(
                                    db,
                                    "item.delta",
                                    &format!(
                                        "(model {m} not offered; using {})\n",
                                        now.as_deref().unwrap_or("the default")
                                    ),
                                )?;
                            } else if let Some(m) = self.stats.model.clone() {
                                self.ran(db, &m)?;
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
                            self.usage(db, &r["usage"])?;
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
                        // Direct names the model that answers once its backend says.
                        if phase == Phase::Prompt
                            && self.acp().harness == Provider::Direct
                            && let Some(m) =
                                current_model(&u["configOptions"]).map(|m| plain(&json!(m), 80))
                            && self.stats.model.as_deref() != Some(m.as_str())
                        {
                            self.flush(db, &mut chunk)?;
                            self.ran(db, &m)?;
                            self.stats.model = Some(m);
                        }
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
                            let key = tool_id(&u["toolCallId"]);
                            if bare(u) {
                                let a = self.acp();
                                if !key.is_empty() && a.waiting.len() < 4096 {
                                    a.waiting.insert(key, u.clone());
                                }
                                continue;
                            }
                            self.flush(db, &mut chunk)?;
                            self.tool_line(db, key, u)?;
                        }
                        Some("tool_call_update") => {
                            let key = tool_id(&u["toolCallId"]);
                            // A call announced by name alone is drawn with the
                            // first update that says more, or when it ends.
                            if let Some(mut call) = self.acp().waiting.remove(&key) {
                                for (k, x) in u.as_object().into_iter().flatten() {
                                    if !x.is_null() {
                                        call[k] = x.clone();
                                    }
                                }
                                if bare(&call)
                                    && !matches!(u["status"].as_str(), Some("completed" | "failed"))
                                {
                                    self.acp().waiting.insert(key, call);
                                    continue;
                                }
                                self.flush(db, &mut chunk)?;
                                self.tool_line(db, key.clone(), &call)?;
                            }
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
                        // The context in use and the model's window; the cost is
                        // the session's so far, so this turn's share is the rest.
                        Some("usage_update") => {
                            if let Some(used) = u["used"].as_u64() {
                                self.stats.context = Some(used);
                            }
                            if let Some(size) = u["size"].as_u64().filter(|s| *s > 0) {
                                self.stats.window = Some(size);
                            }
                            if u["cost"]["currency"] == "USD"
                                && let Some(total) = u["cost"]["amount"]
                                    .as_f64()
                                    .filter(|c| c.is_finite() && *c >= 0.0)
                            {
                                let spent = self.acp().spent;
                                self.stats.cost = Some((total - spent).max(0.0));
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
                    // OpenCode previews an edit as the whole file before and
                    // after; the call's own input, which the card shows, says
                    // what changes.
                    let mut shown = p.clone();
                    if self.acp().harness == Provider::OpenCode && tool["rawInput"].is_object() {
                        for c in shown["toolCall"]["content"]
                            .as_array_mut()
                            .into_iter()
                            .flatten()
                            .filter(|c| c["type"] == "diff")
                        {
                            for k in ["oldText", "newText"] {
                                if let Some(n) = c[k].as_str().map(|s| s.chars().count()) {
                                    c[k] = json!(format!("({n} characters)"));
                                }
                            }
                        }
                    }
                    let mut detail = ascii(&shown)?;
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
    #[test]
    fn opencode_tool_calls() {
        // Announced by the tool's name; drawn once the input says more.
        let first = json!({"name":"read","title":"read","kind":"read","locations":[]});
        assert!(bare(&first));
        let shell =
            json!({"name":"shell","title":"shell","kind":"execute","locations":[{"path":"/p"}]});
        assert!(bare(&shell));
        let read = json!({"name":"read","title":"read","kind":"read","locations":[{"path":"/p/src/a.rs"}]});
        assert!(!bare(&read));
        assert_eq!(tool_target(&read, "/p"), "src/a.rs");
        assert_eq!(
            tool_target(
                &json!({"name":"read","title":"read","locations":[{"path":"/q/b.rs"}]}),
                "/p"
            ),
            "/q/b.rs"
        );
        let run = json!({"name":"shell","title":"cargo test","kind":"execute","locations":[{"path":"/p"}]});
        assert!(!bare(&run));
        assert_eq!(tool_target(&run, "/p"), "cargo test");
        // Other agents send no name: as before.
        let agy = json!({"title":"Read foo.rs","kind":"read","locations":[{"path":"foo.rs"}]});
        assert!(!bare(&agy) && tool_target(&agy, "/p") == "Read foo.rs");
    }
    #[test]
    fn opencode_asks_before_edits_and_commands() {
        let asks = json!([{"action":"edit","resource":"*","effect":"ask"},{"action":"shell","resource":"*","effect":"ask"}]);
        let plain: V = serde_json::from_str(&opencode_asks(None).unwrap()).unwrap();
        assert_eq!(plain, json!({"permissions":asks}));
        assert_eq!(
            opencode_asks(Some(" ")).unwrap(),
            opencode_asks(None).unwrap()
        );
        // The user's own inline config stays, its rules first: koyori's come last and win.
        let own = r#"{"model":"bifrost/x","permissions":[{"action":"read","resource":"*.pem","effect":"deny"}]}"#;
        let merged: V = serde_json::from_str(&opencode_asks(Some(own)).unwrap()).unwrap();
        assert_eq!(merged["model"], "bifrost/x");
        assert_eq!(merged["permissions"][0]["effect"], "deny");
        assert_eq!(
            merged["permissions"].as_array().unwrap()[1..],
            asks.as_array().unwrap()[..]
        );
        for bad in ["{oops", "[1]", r#"{"permissions":{"edit":"allow"}}"#] {
            assert!(opencode_asks(Some(bad)).is_err(), "{bad}");
        }
    }
    #[test]
    fn model_options_keep_every_model() {
        let models: Vec<V> = (0..400)
            .map(|i| json!({"value":format!("p/m{i}"),"name":format!("M{i}")}))
            .collect();
        let options = json!([{"id":"model","category":"model","type":"select","currentValue":"p/m0","options":models},
            {"id":"effort","category":"thought_level","type":"select","currentValue":"default",
             "options":[{"value":"high","name":"High"},{"value":"max","name":"Max"},{"value":"default","name":"Default"}]}]);
        let (id, values) = model_option(&options).unwrap();
        assert_eq!((id.as_str(), values.len()), ("model", 400));
        assert_eq!(current_model(&options), Some("p/m0"));
        // OpenCode's variants: "default" has no rank and is never picked for a level.
        let (id, values) = thought_level(&options).unwrap();
        assert_eq!(id, "effort");
        assert_eq!(nearest("xhigh", &values).as_deref(), Some("high"));
        assert_eq!(nearest("low", &values).as_deref(), Some("high"));
    }
}
