//! Agent Client Protocol (JSON-RPC 2.0, one object per line) for `agy acp`.
//! Like the Claude adapter, one process per prompt: initialize, load the
//! thread's session or create one, prompt, stream updates. koyori offers no
//! filesystem or terminal methods; the agent asks before acting and each
//! request is answered once with one of the options it offered.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Init,
    Session,
    Model,
    Prompt,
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
}
/// Antigravity's executable and the session identity pinned to a thread.
pub fn identity() -> Result<(PathBuf, String)> {
    let path = harness::find("agy", None)
        .context("Antigravity missing · /connect installs it")?
        .canonicalize()?;
    let key = json!(["agy", path.to_str().context("non UTF8 path")?]).to_string();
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
fn tool_id(v: &V) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
        .take(64)
        .collect()
}
impl Run {
    pub fn start_acp(db: &mut Store, rules: gates::Rules, launch: &Launch) -> Result<Self> {
        let monitor = gates::Monitor::new(rules, db)?;
        db.record(
            "route",
            &format!(
                "agy · {} · {}\n",
                launch.model.as_deref().unwrap_or("default"),
                launch.mode()
            ),
        )?;
        let (path, key) = identity()?;
        let native = db.native(&key)?;
        let mut cmd = Command::new(env::current_exe()?);
        launch.place(&mut cmd);
        cmd.args(["--trust-workspace", "--turn-worker"])
            .arg(path)
            .env_clear()
            .args(["acp", "--disable-telemetry"]);
        if launch.skip && !launch.plan {
            cmd.arg("--dangerously-skip-permissions");
        }
        let servers = match &launch.mcp {
            Some(m) => json!([{"name":"koyori","command":m.exe,"args":["mcp"],
                "env":m.env.iter().map(|(k, v)| json!({"name":k,"value":v})).collect::<Vec<_>>()}]),
            None => json!([]),
        };
        let mut io = Pipes::spawn(&mut cmd, None)?;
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
            skip: launch.skip && !launch.plan,
            plan: launch.plan,
            io,
            key,
            native,
            expected: None,
            token: None,
            ready: false,
            partial: String::new(),
            last: String::new(),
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
            }),
            codex: None,
        })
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
    fn flush(&mut self, db: &mut Store, chunk: &mut String) -> Result<()> {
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
                        let hint = if message.to_lowercase().contains("auth") {
                            " · run `agy login` in a terminal"
                        } else {
                            ""
                        };
                        anyhow::bail!("{message}{hint}");
                    }
                    let r = &v["result"];
                    match phase {
                        Phase::Init => {
                            ensure!(r["protocolVersion"] == 1, "unsupported ACP version");
                            let cwd = self.acp().cwd.clone();
                            let servers = self.acp().servers.clone();
                            match self.native.clone() {
                                Some(s) => {
                                    ensure!(
                                        r["agentCapabilities"]["loadSession"] == true,
                                        "Antigravity can't resume this thread; open a new one"
                                    );
                                    self.call(
                                        "session/load",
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
                            self.stats.model = r["models"]["currentModelId"]
                                .as_str()
                                .map(|m| plain(&json!(m), 80));
                            // Remember what the agent offers for the model pickers.
                            if let Some(models) = r["models"]["availableModels"].as_array() {
                                let list: Vec<(String, String)> = models
                                    .iter()
                                    .take(200)
                                    .filter_map(|m| {
                                        Some((
                                            m["modelId"].as_str()?.to_owned(),
                                            plain(&m["name"], 60),
                                        ))
                                    })
                                    .collect();
                                let _ = catalog::remember("agy", &list);
                            }
                            // A requested model applies when the agent offers it.
                            let want = self.acp().model.clone();
                            let offered = want.as_deref().is_some_and(|m| {
                                r["models"]["availableModels"]
                                    .as_array()
                                    .is_some_and(|a| a.iter().any(|x| x["modelId"] == m))
                            });
                            if offered {
                                let session = self.native.clone();
                                self.call(
                                    "session/set_model",
                                    json!({"sessionId":session,"modelId":want}),
                                )?;
                                self.stats.model = want;
                                self.acp().phase = Phase::Model;
                                continue;
                            }
                            if let Some(m) = want {
                                self.emit(
                                    db,
                                    "item.delta",
                                    &format!("(model {m} not offered; using the default)\n"),
                                )?;
                            }
                            self.prompt()?;
                        }
                        Phase::Model => self.prompt()?,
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
                            let tail = self.partial.len().saturating_sub(2048);
                            let start = (tail..=self.partial.len())
                                .find(|i| self.partial.is_char_boundary(*i))
                                .unwrap_or(tail);
                            db.record("closing", &self.partial[start..])?;
                            if self.monitor.detect(db, None)? {
                                return Ok(false);
                            }
                            self.save_stats(db)?;
                            return Ok(true);
                        }
                    }
                }
                (Some("session/update"), None) => {
                    // A loaded session replays its history first; only this turn counts.
                    if phase != Phase::Prompt {
                        continue;
                    }
                    let u = &v["params"]["update"];
                    match u["sessionUpdate"].as_str() {
                        Some("agent_message_chunk") if u["content"]["type"] == "text" => {
                            let text = u["content"]["text"].as_str().context("invalid text")?;
                            chunk.push_str(text);
                            self.partial.push_str(text);
                            self.stats.stream(text);
                            ensure!(self.partial.len() <= 262144, "answer limit");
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
                            self.emit(db, "tool", &format!("\nTool {title} {key}\n"))?;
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
        self.flush(db, &mut chunk)?;
        Ok(false)
    }
}
