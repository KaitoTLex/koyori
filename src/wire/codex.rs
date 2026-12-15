//! Codex `app-server`: JSON-RPC 2.0 without the `jsonrpc` member, one object
//! per line. Like the other adapters, one process per prompt: initialize, check
//! the login, start the thread's Codex thread or resume it, start a turn and
//! stream its events. Without skip the thread runs `on-request` in a read-only
//! sandbox, so every file change and every command that needs more than read
//! access comes back as an approval request, answered once: accept or decline.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Init,
    Account,
    Thread,
    /// Reading `model/list` for the efforts the thread's model offers (page).
    Efforts(u8),
    Turn,
}
/// Codex token counts; input includes the cached part.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Tokens {
    input: u64,
    cached: u64,
    output: u64,
}
impl Tokens {
    fn of(v: &V) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        Self {
            input: n("inputTokens"),
            cached: n("cachedInputTokens"),
            output: n("outputTokens"),
        }
    }
    fn minus(self, o: Self) -> Self {
        Self {
            input: self.input.saturating_sub(o.input),
            cached: self.cached.saturating_sub(o.cached),
            output: self.output.saturating_sub(o.output),
        }
    }
}
pub struct Codex {
    phase: Phase,
    next: u64,
    cwd: PathBuf,
    prompt: String,
    /// Settings shared by `thread/start` and `thread/resume`.
    thread: V,
    /// The Codex thread in use; pinned as `native` once it can be resumed.
    id: Option<String>,
    turn: Option<String>,
    asks: u64,
    plans: u64,
    /// Proposed changes by item: approval requests carry only the item ID.
    changes: HashMap<String, V>,
    /// The agent message being streamed and where its text starts in `partial`.
    message: Option<(String, usize)>,
    /// Thread totals before this turn; Codex reports cumulative usage.
    base: Option<Tokens>,
    usage: bool,
    failure: Option<String>,
    /// The effort asked for; the turn gets the nearest the model offers.
    effort: Option<String>,
}
/// Streams koyori doesn't show; they would only count against the stream limit.
const QUIET: [&str; 9] = [
    "item/commandExecution/outputDelta",
    "item/commandExecution/terminalInteraction",
    "item/fileChange/outputDelta",
    "item/reasoning/summaryTextDelta",
    "item/reasoning/summaryPartAdded",
    "item/reasoning/textDelta",
    "item/plan/delta",
    "turn/diff/updated",
    "account/rateLimits/updated",
];
/// The feature that lets Codex ask questions outside its Plan mode.
const QUESTIONS: &str = "features.default_mode_request_user_input";
/// Codex gives MCP servers a short environment allowlist; koyori's needs its own.
const FORWARD: [&str; 8] = [
    "KOYORI_SESSION",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "NIX_LD",
    "NIX_LD_LIBRARY_PATH",
];
/// Codex's executable and the session identity pinned to a thread.
pub fn identity() -> Result<(PathBuf, String)> {
    let path = harness::find("codex", None)
        .context("Codex missing · /connect installs it")?
        .canonicalize()?;
    let key = json!(["codex", path.to_str().context("non UTF8 path")?]).to_string();
    Ok((path, key))
}
/// Where the turn runs: the thread's project root, else the process cwd.
fn workdir(launch: &Launch) -> Result<PathBuf> {
    Ok(if launch.cwd.as_os_str().is_empty() {
        env::current_dir()?
    } else {
        launch.cwd.clone()
    })
}
/// The `codex` arguments and the `thread/start` / `thread/resume` settings.
/// Read-only has no writable roots, so with `on-request` every patch asks and a
/// command asks before it leaves the sandbox; `user` keeps Codex's automatic
/// reviewer out of it.
fn settings(launch: &Launch, cwd: &str) -> Result<(Vec<String>, V)> {
    let mut thread = if launch.skip && !launch.plan {
        json!({"cwd":cwd,"approvalPolicy":"never","sandbox":"danger-full-access"})
    } else {
        json!({"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":"read-only"})
    };
    if let Some(m) = &launch.model {
        thread["model"] = json!(m);
    }
    // Outside its Plan mode Codex offers request_user_input only with this
    // feature; the dotted key leaves the user's other features as they are.
    thread["config"] = json!({ QUESTIONS: true });
    if let Some(m) = &launch.mcp {
        let env: serde_json::Map<String, V> =
            m.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        // Thread config goes over stdin, keeping the server's env out of argv.
        thread["config"]["mcp_servers"] = json!({"koyori":{
            "command":m.exe.to_str().context("non UTF8 koyori path")?,
            "args":["mcp"],"env":env,"env_vars":FORWARD,
            "tool_timeout_sec":3600,"default_tools_approval_mode":"approve"}});
    }
    Ok((vec!["app-server".into()], thread))
}
/// A short readable error; sign-in problems point at `codex login`.
fn failure(e: &V, fallback: &str) -> String {
    let message = plain(
        e["message"]
            .as_str()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(fallback),
        300,
    );
    let lower = message.to_lowercase();
    let login = e["codexErrorInfo"] == "unauthorized"
        || [
            "auth",
            "log in",
            "login",
            "logged",
            "sign in",
            "signed in",
            "api key",
            "401",
        ]
        .iter()
        .any(|k| lower.contains(k));
    if login {
        format!("{message} · run `codex login` in a terminal")
    } else {
        message
    }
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
fn plain(s: &str, n: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(n)
        .collect()
}
fn clean(v: &V) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
        .take(64)
        .collect()
}
/// Paths inside the project as gates see them, relative to its root.
fn relative(root: &Path, p: &str) -> String {
    Path::new(p)
        .strip_prefix(root)
        .ok()
        .filter(|r| !r.as_os_str().is_empty())
        .map_or_else(|| p.to_owned(), |r| r.to_string_lossy().into_owned())
}
impl Run {
    pub fn start_codex(db: &mut Store, rules: gates::Rules, launch: &Launch) -> Result<Self> {
        let monitor = gates::Monitor::new(rules, db)?;
        db.record(
            "route",
            &format!(
                "codex · {} · {}\n",
                launch.model.as_deref().unwrap_or("default"),
                launch.mode()
            ),
        )?;
        let (path, key) = identity()?;
        let native = db.native(&key)?;
        let cwd = workdir(launch)?;
        let (args, thread) = settings(launch, cwd.to_str().context("non UTF8 project")?)?;
        let mut cmd = Command::new(env::current_exe()?);
        cmd.args(["--trust-workspace", "--turn-worker"])
            .arg(path)
            .env_clear()
            .args(args)
            .current_dir(&cwd);
        // A custom Codex home holds the login and config.
        if let Some(home) = env::var_os("CODEX_HOME") {
            cmd.env("CODEX_HOME", home);
        }
        let mut io = Pipes::spawn(&mut cmd, None, &launch.session)?;
        io.send(json!({"id":0,"method":"initialize","params":{
            "clientInfo":{"name":"koyori","title":"koyori","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":false,"optOutNotificationMethods":QUIET}}}))?;
        let prompt = launch.prompt(&db.history().last().context("no turn")?.prompt);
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
            acp: None,
            codex: Some(Codex {
                phase: Phase::Init,
                next: 0,
                cwd,
                prompt,
                thread,
                id: None,
                turn: None,
                asks: 0,
                plans: 0,
                changes: HashMap::new(),
                message: None,
                base: None,
                usage: false,
                failure: None,
                effort: launch
                    .effort
                    .clone()
                    .filter(|e| EFFORTS.contains(&e.as_str())),
            }),
        })
    }
    /// Start the turn, at the effort chosen for it.
    fn codex_turn(&mut self, effort: Option<String>) -> Result<()> {
        let c = self.codex();
        let t = c.id.clone().context("no Codex thread")?;
        let text = std::mem::take(&mut c.prompt);
        let mut params =
            json!({"threadId":t,"input":[{"type":"text","text":text,"text_elements":[]}]});
        if let Some(e) = effort {
            params["effort"] = json!(e);
        }
        self.codex_call("turn/start", params)?;
        self.codex().phase = Phase::Turn;
        Ok(())
    }
    /// A `model/list` page: start the turn at the effort nearest to the one
    /// asked for that the thread's model offers, or read the next page.
    fn codex_efforts(&mut self, db: &mut Store, page: &V, n: u8) -> Result<()> {
        let want = self.codex().effort.clone().context("no effort")?;
        let model = self.stats.model.clone().unwrap_or_default();
        let listed = page["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["model"] == model.as_str() || m["id"] == model.as_str());
        let chosen = match listed {
            Some(m) => {
                let offered: Vec<(String, String)> = m["supportedReasoningEfforts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(16)
                    .filter_map(|o| {
                        let e = clean(&o["reasoningEffort"]);
                        (!e.is_empty()).then(|| (e.clone(), e))
                    })
                    .collect();
                nearest(&want, &offered)
            }
            None if !page["nextCursor"].is_null() && n < 5 => {
                let cursor = page["nextCursor"].clone();
                self.codex_call("model/list", json!({"includeHidden":true,"cursor":cursor}))?;
                self.codex().phase = Phase::Efforts(n + 1);
                return Ok(());
            }
            // A model Codex doesn't list: its levels end at xhigh.
            None => Some(if want == "max" {
                "xhigh".into()
            } else {
                want.clone()
            }),
        };
        if chosen.as_deref() != Some(want.as_str()) {
            let using = chosen.as_deref().unwrap_or("the default");
            self.emit(
                db,
                "item.delta",
                &format!("(effort {want} not offered; using {using})\n"),
            )?;
        }
        self.codex_turn(chosen)
    }
    fn codex(&mut self) -> &mut Codex {
        self.codex.as_mut().expect("Codex run")
    }
    fn codex_call(&mut self, method: &str, params: V) -> Result<()> {
        let c = self.codex();
        c.next += 1;
        let id = c.next;
        self.io
            .send(json!({"id":id,"method":method,"params":params}))
    }
    pub(super) fn answer_codex(&mut self, allow: bool) -> Result<()> {
        let r = self.requests.front().context("no request")?;
        let kind = if allow { "allow_once" } else { "reject_once" };
        let (decision, _) = r
            .options
            .iter()
            .find(|o| o.1 == kind)
            .context("decision not offered")?;
        self.io
            .send(json!({"id":r.rpc,"result":{"decision":decision}}))?;
        if allow {
            self.monitor.remember(&r.id, &r.name, &r.input);
        }
        self.requests.pop_front();
        Ok(())
    }
    /// Codex can resume a thread only after a turn stored its input, so a new
    /// thread is pinned once the turn shows progress.
    fn codex_pin(&mut self, db: &mut Store) -> Result<()> {
        if self.native.is_none()
            && let Some(t) = self.codex().id.clone()
        {
            db.record("native", &format!("{}\n{t}", self.key))?;
            self.native = Some(t);
        }
        Ok(())
    }
    fn codex_flush(&mut self, db: &mut Store, chunk: &mut String) -> Result<()> {
        if !chunk.is_empty() {
            self.emit(db, "item.delta", chunk)?;
            chunk.clear();
        }
        Ok(())
    }
    pub(super) fn poll_codex(&mut self, db: &mut Store) -> Result<bool> {
        let frames = match self.io.poll() {
            Err(e) if e.to_string() == "child closed before completion" => {
                anyhow::bail!("Codex exited before the turn finished")
            }
            frames => frames?,
        };
        let mut chunk = String::new();
        for v in frames {
            ensure!(
                v.is_object() && v.get("jsonrpc").is_none_or(|j| j == "2.0"),
                "invalid Codex frame"
            );
            match (v["method"].as_str(), v.get("id")) {
                (None, Some(answer)) => {
                    ensure!(
                        answer.as_u64() == Some(self.codex().next),
                        "unexpected Codex response"
                    );
                    if !v["error"].is_null() {
                        // Without the model list, effort falls back to the plain levels.
                        if matches!(self.codex().phase, Phase::Efforts(_)) {
                            self.codex_efforts(db, &json!({}), u8::MAX)?;
                            continue;
                        }
                        let mut message = failure(&v["error"], "Codex request failed");
                        if self.codex().phase == Phase::Thread && self.native.is_some() {
                            message.push_str(" · if this persists, open a new thread");
                        }
                        anyhow::bail!(message);
                    }
                    self.codex_reply(db, &v["result"])?;
                }
                (Some(method), Some(rpc)) => {
                    self.codex_flush(db, &mut chunk)?;
                    self.codex_request(db, method, rpc, &v["params"])?;
                }
                (Some(method), None) => {
                    if let Some(done) = self.codex_note(db, method, &v["params"], &mut chunk)? {
                        return Ok(done);
                    }
                }
                _ => (),
            }
        }
        self.codex_flush(db, &mut chunk)?;
        Ok(false)
    }
    fn codex_reply(&mut self, db: &mut Store, r: &V) -> Result<()> {
        match self.codex().phase {
            Phase::Init => {
                ensure!(r.is_object(), "invalid Codex initialize result");
                self.io.send(json!({"method":"initialized"}))?;
                self.codex_call("account/read", json!({"refreshToken":false}))?;
                self.codex().phase = Phase::Account;
            }
            Phase::Account => {
                ensure!(
                    r["requiresOpenaiAuth"].is_boolean(),
                    "invalid Codex account"
                );
                ensure!(
                    r["requiresOpenaiAuth"] == false || r["account"].is_object(),
                    "Codex is not signed in · run `codex login` in a terminal"
                );
                let mut params = self.codex().thread.clone();
                let method = match &self.native {
                    Some(t) => {
                        params["threadId"] = json!(t);
                        params["excludeTurns"] = json!(true);
                        "thread/resume"
                    }
                    None => "thread/start",
                };
                self.codex_call(method, params)?;
                self.codex().phase = Phase::Thread;
            }
            Phase::Thread => {
                let t = id(&r["thread"]["id"])?.to_owned();
                ensure!(
                    self.native.as_ref().is_none_or(|n| *n == t),
                    "wrong Codex thread"
                );
                // Like Claude's permission mode: never run looser than asked.
                ensure!(
                    self.skip
                        || (r["approvalPolicy"] == "on-request"
                            && r["approvalsReviewer"] == "user"
                            && r["sandbox"]["type"] == "readOnly"),
                    "unsafe Codex approval or sandbox policy"
                );
                self.codex().id = Some(t);
                self.ready = true;
                self.stats.model = r["model"].as_str().map(|m| plain(m, 80));
                if self.codex().effort.is_some() {
                    // Levels differ by model; ask which this one offers.
                    self.codex_call("model/list", json!({"includeHidden":true}))?;
                    self.codex().phase = Phase::Efforts(1);
                } else {
                    self.codex_turn(None)?;
                }
            }
            Phase::Efforts(n) => self.codex_efforts(db, r, n)?,
            Phase::Turn => {
                let t = id(&r["turn"]["id"])?.to_owned();
                let c = self.codex();
                ensure!(c.turn.as_ref().is_none_or(|k| *k == t), "wrong Codex turn");
                c.turn = Some(t);
            }
        }
        Ok(())
    }
    /// Server requests: command and file change approvals go to the review
    /// queue, questions to the question card.
    fn codex_request(&mut self, db: &mut Store, method: &str, rpc: &V, p: &V) -> Result<()> {
        ensure!(
            rpc.is_i64() || rpc.is_u64() || rpc.as_str().is_some_and(|s| s.len() <= 200),
            "invalid Codex request ID"
        );
        let edit = match method {
            "item/fileChange/requestApproval" => true,
            "item/commandExecution/requestApproval" => false,
            "item/tool/requestUserInput" => return self.codex_question(db, rpc, p),
            _ => {
                // No elicitation, permission grants or client tools are offered.
                let reply =
                    json!({"id":rpc,"error":{"code":-32601,"message":"not offered by koyori"}});
                return self.io.send(reply);
            }
        };
        self.codex().asks += 1;
        let rid = format!("ask{}", self.codex().asks);
        ensure!(
            self.requests.len() < 16 && self.codex().asks < 256,
            "too many approvals"
        );
        let item = clean(&p["itemId"]);
        let mut shown = p.clone();
        let mut options = vec![("decline".to_owned(), "reject_once".to_owned())];
        let (name, input, label, flags, detail) = if edit {
            let root = self.codex().cwd.clone();
            let changes = self.codex().changes.get(&item).cloned().unwrap_or_default();
            let paths: Vec<String> = changes
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["path"].as_str())
                .map(|path| relative(&root, path))
                .collect();
            // Allow only a change the card can show.
            if !paths.is_empty() {
                shown["changes"] = changes;
                options.insert(0, ("accept".into(), "allow_once".into()));
            }
            let detail = ascii(&shown)?;
            let mut flags: Vec<String> = vec![];
            for path in &paths {
                let found =
                    self.monitor
                        .check(db, "Edit", &rid, &json!({"file_path":path}), true)?;
                for f in found.split(" + ").filter(|f| !f.is_empty()) {
                    if !flags.iter().any(|x| x == f) {
                        flags.push(f.into())
                    }
                }
            }
            let label = match paths.len() {
                0 => "Edit".into(),
                1 => format!("Edit {}", paths[0]),
                n => format!("Edit {} +{}", paths[0], n - 1),
            };
            let first = paths.into_iter().next();
            let input = json!({"file_path":first});
            ("edit", input, label, flags.join(" + "), detail)
        } else {
            let command = match p["command"].as_str() {
                Some(c) => c.to_owned(),
                None => format!(
                    "network access to {}",
                    p["networkApprovalContext"]["host"].as_str().unwrap_or("?")
                ),
            };
            let detail = ascii(&shown)?;
            let flags = self
                .monitor
                .check(db, "Bash", &rid, &json!({"command":command}), true)?;
            options.insert(0, ("accept".into(), "allow_once".into()));
            let label = format!("Run {command}");
            ("execute", json!({"command":command}), label, flags, detail)
        };
        let detail = if flags.is_empty() {
            detail
        } else {
            format!("Gate: {flags} | {detail}")
        };
        self.emit(
            db,
            "approval",
            &format!("\nApproval {rid} · {} · :review\n", plain(&label, 160)),
        )?;
        self.requests.push_back(Request {
            name: name.into(),
            tool_id: Some(item),
            id: rid,
            detail,
            allow: false,
            input,
            rpc: Some(rpc.clone()),
            options,
            sheet: None,
        });
        self.refresh(db)
    }
    /// request_user_input: the question card, answered once with what the
    /// user picked or typed. Questions it can't show are refused, which
    /// Codex takes as no answers.
    fn codex_question(&mut self, db: &mut Store, rpc: &V, p: &V) -> Result<()> {
        let Some(sheet) = question::Sheet::from_codex(p) else {
            let reply =
                json!({"id":rpc,"error":{"code":-32602,"message":"questions koyori can't show"}});
            return self.io.send(reply);
        };
        self.codex().asks += 1;
        let rid = format!("ask{}", self.codex().asks);
        ensure!(
            self.requests.len() < 16 && self.codex().asks < 256,
            "too many approvals"
        );
        let detail = ascii(p)?;
        self.emit(
            db,
            "approval",
            &format!("\nQuestion {rid} · {} · :review\n", sheet.headline()),
        )?;
        self.requests.push_back(Request {
            name: "question".into(),
            tool_id: None,
            id: rid,
            detail,
            allow: false,
            input: V::Null,
            rpc: Some(rpc.clone()),
            options: vec![],
            sheet: Some(sheet),
        });
        Ok(())
    }
    /// Notifications; `Some` ends this poll with the turn's outcome.
    fn codex_note(
        &mut self,
        db: &mut Store,
        method: &str,
        p: &V,
        chunk: &mut String,
    ) -> Result<Option<bool>> {
        let item = &p["item"];
        // Codex's sub-agents may ask too, so these apply to every thread.
        match method {
            "serverRequest/resolved" => {
                self.requests
                    .retain(|r| r.rpc.as_ref() != Some(&p["requestId"]));
            }
            "item/started" if item["type"] == "fileChange" => {
                let c = self.codex();
                ensure!(c.changes.len() < 256, "too many file changes");
                c.changes
                    .insert(clean(&item["id"]), item["changes"].clone());
            }
            "item/fileChange/patchUpdated" => {
                let key = clean(&p["itemId"]);
                ensure!(
                    !self
                        .requests
                        .iter()
                        .any(|r| r.tool_id.as_deref() == Some(key.as_str())),
                    "file change edited while awaiting approval"
                );
                if let Some(c) = self.codex().changes.get_mut(&key) {
                    *c = p["changes"].clone();
                }
            }
            "item/completed" => {
                self.codex().changes.remove(&clean(&item["id"]));
            }
            _ => (),
        }
        let mine = self.codex.as_ref().and_then(|c| c.id.as_deref());
        if mine.is_none() || p["threadId"].as_str() != mine {
            return Ok(None);
        }
        match method {
            "item/agentMessage/delta" => {
                self.codex_pin(db)?;
                let text = p["delta"].as_str().context("invalid text")?;
                let key = clean(&p["itemId"]);
                ensure!(self.seen.len() < 4096, "too many messages");
                self.seen.insert(key.clone());
                self.codex_text(key, text, chunk)?;
            }
            "item/started" => self.codex_tool(db, item, chunk)?,
            // The turn's user message completes first, once its input is stored.
            "item/completed" => {
                self.codex_pin(db)?;
                self.codex_item(db, item, chunk)?
            }
            "turn/plan/updated" => self.codex_plan(db, p)?,
            "thread/tokenUsage/updated" => self.codex_usage(p),
            "turn/started" => {
                let t = id(&p["turn"]["id"])?.to_owned();
                self.codex().turn.get_or_insert(t);
            }
            "model/rerouted" => self.stats.model = p["toModel"].as_str().map(|m| plain(m, 80)),
            "error" if p["willRetry"] != true => {
                self.codex().failure = Some(failure(&p["error"], "Codex error"));
            }
            "turn/completed" => return self.codex_end(db, &p["turn"], chunk).map(Some),
            _ => (),
        }
        Ok(None)
    }
    /// Agent text; each new message starts on a new line.
    fn codex_text(&mut self, key: String, text: &str, chunk: &mut String) -> Result<()> {
        if self.codex().message.as_ref().is_none_or(|m| m.0 != key) {
            if !self.partial.is_empty() && !self.partial.ends_with('\n') {
                chunk.push('\n');
                self.partial.push('\n');
            }
            let at = self.partial.len();
            self.codex().message = Some((key, at));
        }
        chunk.push_str(text);
        self.partial.push_str(text);
        self.stats.stream(text);
        ensure!(self.partial.len() <= 262144, "answer limit");
        Ok(())
    }
    fn codex_tool(&mut self, db: &mut Store, item: &V, chunk: &mut String) -> Result<()> {
        let key = clean(&item["id"]);
        let root = self.codex().cwd.clone();
        let text = |k: &str| item[k].as_str().unwrap_or_default().to_owned();
        let (name, title, target) = match item["type"].as_str() {
            Some("commandExecution") => ("command", "Run", text("command")),
            Some("fileChange") => {
                let changes = item["changes"].as_array().map_or(0, Vec::len);
                let first = item["changes"][0]["path"].as_str().unwrap_or_default();
                let more = if changes > 1 {
                    format!(" +{}", changes - 1)
                } else {
                    String::new()
                };
                ("edit", "Edit", format!("{}{more}", relative(&root, first)))
            }
            Some("mcpToolCall") => (
                "mcp",
                "Call",
                format!("{}.{}", text("server"), text("tool")),
            ),
            Some("dynamicToolCall") => ("tool", "Call", text("tool")),
            Some("webSearch") => ("search", "Search", text("query")),
            _ => return Ok(()),
        };
        self.codex_pin(db)?;
        ensure!(self.tools.len() < 4096, "too many tool calls");
        if key.is_empty() || !self.tools.insert(key.clone()) {
            return Ok(());
        }
        self.codex_flush(db, chunk)?;
        let mut fact = json!({"name":name,"id":key});
        if !target.is_empty() && target.len() <= 2048 {
            fact["target"] = json!(target);
        }
        db.record("observation", &fact.to_string())?;
        self.emit(
            db,
            "tool",
            &format!("\nTool {title} {} {key}\n", plain(&target, 150)),
        )
    }
    fn codex_item(&mut self, db: &mut Store, item: &V, chunk: &mut String) -> Result<()> {
        let key = clean(&item["id"]);
        if item["type"] == "reasoning" {
            // The summary when Codex wrote one, else the reasoning itself.
            let parts = |k: &str| -> Vec<String> {
                item[k]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            };
            let mut text = parts("summary");
            if text.is_empty() {
                text = parts("content");
            }
            let text = text.join("\n\n");
            if !text.trim().is_empty() {
                self.codex_flush(db, chunk)?;
                ensure!(text.len() <= 262144, "answer limit");
                self.thought.push_str(&text);
                self.think(db, true)?;
            }
            return Ok(());
        }
        if item["type"] == "agentMessage" {
            // The final text; send what the deltas missed.
            let full = item["text"].as_str().unwrap_or_default();
            let at = match self.codex.as_ref().and_then(|c| c.message.as_ref()) {
                Some((m, at)) if *m == key => Some(*at),
                _ => None,
            };
            let rest = match at {
                Some(at) => full.strip_prefix(&self.partial[at..]),
                None if self.seen.contains(&key) => None,
                None => Some(full),
            }
            .filter(|r| !r.is_empty())
            .map(str::to_owned);
            if let Some(rest) = rest {
                self.codex_text(key, &rest, chunk)?;
            }
            self.codex().message = None;
            return Ok(());
        }
        let word = match item["status"].as_str() {
            Some("completed") => "done",
            Some("declined") => "declined",
            Some("failed") => "failed",
            _ => return Ok(()),
        };
        if self.tools.contains(&key) {
            self.codex_flush(db, chunk)?;
            db.record(
                "observation",
                &json!({"id":key,"failed":word != "done"}).to_string(),
            )?;
            self.emit(db, "tool", &format!("\nTool {key} {word}\n"))?;
        }
        Ok(())
    }
    /// Mirrored like Claude's TodoWrite, only when every step is well formed.
    fn codex_plan(&mut self, db: &mut Store, p: &V) -> Result<()> {
        let todos: Vec<V> = p["plan"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let content = e["step"].as_str().filter(|s| {
                    !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
                })?;
                let status = match e["status"].as_str()? {
                    "pending" => "pending",
                    "inProgress" => "in_progress",
                    "completed" => "completed",
                    _ => return None,
                };
                Some(json!({"content":content,"status":status}))
            })
            .collect();
        let count = p["plan"].as_array().map_or(0, Vec::len);
        if !todos.is_empty() && todos.len() == count && count <= 100 {
            self.codex().plans += 1;
            let id = format!("plan{}", self.codex().plans);
            db.record(
                "observation",
                &json!({"name":"TodoWrite","id":id,"todos":todos}).to_string(),
            )?;
        }
        Ok(())
    }
    /// This turn's share of the thread's cumulative usage.
    fn codex_usage(&mut self, p: &V) {
        let u = &p["tokenUsage"];
        let total = Tokens::of(&u["total"]);
        let c = self.codex();
        if c.turn.is_none() || p["turnId"].as_str() != c.turn.as_deref() {
            // Usage restored on resume: the baseline.
            if !c.usage {
                c.base = Some(total);
            }
            return;
        }
        let base = *c.base.get_or_insert(total.minus(Tokens::of(&u["last"])));
        c.usage = true;
        let d = total.minus(base);
        let s = &mut self.stats;
        s.input = d.input.saturating_sub(d.cached);
        s.cache = d.cached;
        s.output = d.output;
        s.context = u["last"]["totalTokens"].as_u64().or(s.context);
        s.window = u["modelContextWindow"].as_u64().or(s.window);
    }
    fn codex_end(&mut self, db: &mut Store, turn: &V, chunk: &mut String) -> Result<bool> {
        let t = id(&turn["id"])?;
        ensure!(
            self.codex().turn.as_deref().is_none_or(|k| k == t),
            "wrong Codex turn"
        );
        self.codex_flush(db, chunk)?;
        match turn["status"].as_str() {
            Some("completed") => (),
            status => {
                let fallback = if status == Some("interrupted") {
                    "Codex stopped the turn"
                } else {
                    "Codex turn failed"
                };
                let message = if turn["error"].is_object() {
                    failure(&turn["error"], fallback)
                } else {
                    self.codex()
                        .failure
                        .take()
                        .unwrap_or_else(|| fallback.into())
                };
                anyhow::bail!(message)
            }
        }
        self.codex_pin(db)?;
        ensure!(self.requests.is_empty(), "unresolved approval");
        let tail = self.partial.len().saturating_sub(2048);
        let start = (tail..=self.partial.len())
            .find(|i| self.partial.is_char_boundary(*i))
            .unwrap_or(tail);
        db.record("closing", &self.partial[start..])?;
        let usage = self
            .codex()
            .usage
            .then(|| json!({"input_tokens":self.stats.input,"output_tokens":self.stats.output}));
        if self.monitor.detect(db, None)? || self.monitor.budget(db, usage.as_ref())? {
            return Ok(false);
        }
        if usage.is_some() {
            let line = format!("\n{} in / {} out", self.stats.input, self.stats.output);
            self.emit(db, "usage", &line)?;
        }
        self.save_stats(db)?;
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_turns_ask_in_a_read_only_sandbox() {
        let (args, thread) = settings(&Launch::default(), "/p").unwrap();
        assert_eq!(args, ["app-server"]);
        assert_eq!(
            thread,
            json!({"cwd":"/p","approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":"read-only",
                "config":{"features.default_mode_request_user_input":true}})
        );
    }
    #[test]
    fn skip_model_and_mcp() {
        let launch = Launch {
            model: Some("gpt-test".into()),
            skip: true,
            mcp: Some(Mcp {
                exe: "/nix/store/x-koyori/bin/koyori".into(),
                env: vec![("KOYORI_TOKEN".into(), "s3cret \"q\" 'x'".into())],
            }),
            cwd: "/srv/repo".into(),
            ..Default::default()
        };
        let (args, thread) = settings(&launch, "/srv/repo").unwrap();
        assert_eq!(args, ["app-server"]);
        assert_eq!(
            thread,
            json!({"cwd":"/srv/repo","approvalPolicy":"never","sandbox":"danger-full-access",
                "model":"gpt-test","config":{"features.default_mode_request_user_input":true,"mcp_servers":{"koyori":{
                "command":"/nix/store/x-koyori/bin/koyori","args":["mcp"],
                "env":{"KOYORI_TOKEN":"s3cret \"q\" 'x'"},"env_vars":FORWARD,
                "tool_timeout_sec":3600,"default_tools_approval_mode":"approve"}}}})
        );
        let manual = Launch {
            skip: false,
            ..launch
        };
        let (_, thread) = settings(&manual, "/srv/repo").unwrap();
        assert_eq!(thread["approvalPolicy"], "on-request");
        assert_eq!(thread["sandbox"], "read-only");
        assert_eq!(thread["model"], "gpt-test");
        assert_eq!(
            thread["config"]["mcp_servers"]["koyori"]["args"],
            json!(["mcp"])
        );
    }
    #[test]
    fn workdir_prefers_the_thread_root() {
        let launch = Launch {
            cwd: "/srv/repo".into(),
            ..Default::default()
        };
        assert_eq!(workdir(&launch).unwrap(), Path::new("/srv/repo"));
        assert_eq!(
            workdir(&Launch::default()).unwrap(),
            env::current_dir().unwrap()
        );
    }
    #[test]
    fn errors_point_at_login() {
        let hint = " · run `codex login` in a terminal";
        assert_eq!(
            failure(&json!({"message":"Not logged in"}), "x"),
            format!("Not logged in{hint}")
        );
        assert_eq!(
            failure(
                &json!({"message":"stream closed","codexErrorInfo":"unauthorized"}),
                "x"
            ),
            format!("stream closed{hint}")
        );
        assert_eq!(
            failure(&json!({"message":"context window exceeded"}), "x"),
            "context window exceeded"
        );
        assert_eq!(failure(&V::Null, "Codex turn failed"), "Codex turn failed");
        assert_eq!(failure(&json!({"message":"a\nb"}), "x"), "a b");
    }
    #[test]
    fn usage_counts_this_turn_only() {
        let t = |input, cached, output| Tokens {
            input,
            cached,
            output,
        };
        let total =
            Tokens::of(&json!({"inputTokens":330,"cachedInputTokens":110,"outputTokens":65}));
        assert_eq!(total.minus(t(250, 90, 50)), t(80, 20, 15));
        assert_eq!(t(1, 0, 0).minus(t(2, 0, 0)), t(0, 0, 0));
    }
    #[test]
    fn gate_paths_are_project_relative() {
        let root = Path::new("/srv/repo");
        assert_eq!(relative(root, "/srv/repo/src/a.rs"), "src/a.rs");
        assert_eq!(relative(root, "/etc/hosts"), "/etc/hosts");
        assert_eq!(relative(root, "/srv/repo"), "/srv/repo");
        assert_eq!(relative(root, "/srv/repository/a"), "/srv/repository/a");
    }
}
