use super::*;
mod stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::ErrorKind,
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
    time::timeout,
};
const LIMIT: u64 = 1048576;
const WAIT: Duration = Duration::from_secs(5);
/// koyori's own executable, the directory of its sessions' sockets and a
/// capability token, handed to agents as the `koyori` MCP server (see mcp.rs).
static MCP: std::sync::OnceLock<(PathBuf, PathBuf, String)> = std::sync::OnceLock::new();
pub fn arm(socket: &Path) -> Result<()> {
    let token = format!("{}{}", engine::id(), engine::id()).replace('-', "");
    ensure!(token.len() == 64, "token");
    let base = socket.parent().context("socket directory")?.to_path_buf();
    let _ = MCP.set((env::current_exe()?, base, token));
    Ok(())
}
/// The MCP server for a turn in `thread` of `session`, through that session's
/// socket, unless delegation is off or too deep.
pub fn delegate(
    cfg: &config::Config,
    session: &str,
    thread: &str,
    depth: usize,
) -> Option<wire::Mcp> {
    let (exe, base, token) = MCP.get().filter(|_| cfg.delegate && depth < 2)?;
    let socket = base.join(format!("{session}.sock"));
    Some(wire::Mcp {
        exe: exe.clone(),
        env: vec![
            ("KOYORI_MCP_SOCKET".into(), socket.to_str()?.to_owned()),
            ("KOYORI_MCP_THREAD".into(), thread.to_owned()),
            ("KOYORI_MCP_TOKEN".into(), token.clone()),
        ],
    })
}
/// Another koyori holds this session (see `listen`).
pub fn elsewhere(session: &str) -> bool {
    MCP.get().is_some_and(|(_, base, _)| {
        File::options()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(base.join(format!("{session}.lock")))
            .is_ok_and(|f| f.try_lock().is_err())
    })
}
fn token_ok(t: Option<&str>) -> bool {
    MCP.get().zip(t).is_some_and(|((_, _, mine), t)| {
        t.len() == mine.len()
            && t.bytes()
                .zip(mine.bytes())
                .fold(0, |acc, (a, b)| acc | (a ^ b))
                == 0
    })
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Task {
    task: String,
    agent: Option<String>,
}
fn uid() -> u32 {
    unsafe { libc::geteuid() }
}
pub fn private(dir: &Path, create: bool) -> Result<()> {
    ensure!(dir.is_absolute(), "expected absolute XDG directory");
    if create {
        fs::create_dir_all(dir)?
    }
    let m = dir.symlink_metadata()?;
    ensure!(
        m.is_dir() && m.uid() == uid() && m.mode() & 0o777 == 0o700,
        "expected private 0700 directory: {}",
        dir.display()
    );
    Ok(())
}
pub struct Guard {
    path: PathBuf,
    ino: u64,
    _lock: File,
}
impl Drop for Guard {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.ino() == self.ino)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct Args {
    instance: Option<String>,
    editor: Option<String>,
    bridge: Option<bridge::Op>,
    base16: Option<theme::Roles>,
    detach: Option<bool>,
    versions: Option<Vec<u32>>,
    thread: Option<String>,
    turn: Option<String>,
    title: Option<String>,
    after: Option<String>,
    cursor: Option<String>,
    token: Option<String>,
    tasks: Option<Vec<Task>>,
    /// `hello` from a Neovim plugin: the window it launched.
    window: Option<String>,
    /// `prompt`: what to send.
    text: Option<String>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Request {
    v: u32,
    id: String,
    action: String,
    args: Args,
}
impl Request {
    /// The window an editor request is for: `hello` names it, `palette` and
    /// `editor` carry it as their instance (see host::Host::control).
    pub fn addressed(&self) -> Option<&str> {
        match self.action.as_str() {
            "hello" => self.args.window.as_deref(),
            "palette" | "editor" => self.args.instance.as_deref(),
            _ => None,
        }
    }
}
pub type Mail = (Request, oneshot::Sender<Value>);
fn error(id: &str, code: &str) -> Value {
    json!({"v":1,"id":id,"ok":false,"error":{"code":code,"message":code,"retryable":false,"details":{"supported":[1]}}})
}
#[derive(Clone, Copy)]
enum Access {
    /// Agents in koyori's own threads, holding the instance's MCP token.
    Agent,
    Read,
    Conditional,
    Editor,
    Local,
    Unsupported,
}
fn access(name: &str) -> Option<(Access, &'static str)> {
    use Access::*;
    Some(match name {
        "tail" => (Read, "thread?:id after?:decimal"),
        "todo-add" => (Conditional, "thread:id title:string[1..256]"),
        "palette" => (Editor, "instance editor (base16|detach)"),
        "editor" => (Editor, "instance editor bridge"),
        "approve" | "decline" | "reply" | "shell" | "focus" | "queue" => (Local, "-"),
        "steer" | "set-agent" | "set-model" => (Unsupported, "-"),
        "agents" => (Agent, "token thread:id"),
        "delegate" => (Agent, "token thread:id tasks:{task,agent?}[1..6]"),
        "result" => (Agent, "token thread:id"),
        // Locally the overseers board; remotely the session's orchestrators.
        "overseers" => (Read, ""),
        "prompt" => (Conditional, "text:string[1..65536] thread?:id"),
        "answer" => (Conditional, "thread?:id turn?:id"),
        _ => match lookup(name).ok()? {
            Action::Hello => (Read, "versions:u32[] window?:id"),
            Action::Status => (Read, "thread?:id"),
            Action::Inbox => (Read, "cursor?:opaque"),
            Action::Actions => (Read, ""),
            Action::Interrupt => (Conditional, "thread:id turn:id"),
            _ => (Local, "-"),
        },
    })
}
fn registry() -> Value {
    let mut map = json!({});
    for &name in ACTIONS.iter().chain(
        [
            "tail",
            "todo-add",
            "palette",
            "editor",
            "approve",
            "decline",
            "reply",
            "shell",
            "focus",
            "queue",
            "steer",
            "set-agent",
            "set-model",
            "agents",
            "delegate",
            "result",
            "prompt",
            "answer",
        ]
        .iter(),
    ) {
        let (access, args) = access(name).unwrap();
        let remote = match access {
            Access::Read => "query",
            Access::Local => "local_only",
            Access::Editor => "embedded",
            Access::Unsupported => "unsupported",
            Access::Conditional => "opt_in",
            Access::Agent => "token",
        };
        map[name] = json!({"remote":remote,"args":args});
    }
    map
}
fn fingerprint() -> String {
    digest(&registry())
}
fn digest(value: &Value) -> String {
    let hash = value
        .to_string()
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(1099511628211)
        });
    format!("fnv1a:{hash:016x}")
}
pub fn route(
    r: Request,
    a: &mut App,
    c: &config::Config,
    db: &mut Store,
    session: &str,
    instance: &str,
    deck: &mut tabs::Deck,
) -> Value {
    let fail = |code| error(&r.id, code);
    let args = &r.args;
    if args.cursor.is_some() && r.action != "inbox" || args.window.is_some() && r.action != "hello"
    {
        return fail("invalid_args");
    }
    if matches!(access(&r.action), Some((Access::Agent, _))) {
        return agent_call(&r, a, c, db, deck);
    }
    if args.token.is_some() || args.tasks.is_some() {
        return fail("invalid_args");
    }
    match access(&r.action) {
        None => return fail("unknown_action"),
        Some((Access::Local, _)) => return fail("forbidden"),
        Some((Access::Unsupported, _)) => return fail("unsupported"),
        _ => (),
    }
    if args.title.is_some() && r.action != "todo-add" {
        return fail("invalid_args");
    }
    if args.after.is_some() && r.action != "tail" {
        return fail("invalid_args");
    }
    if args.text.is_some() && r.action != "prompt" {
        return fail("invalid_args");
    }
    if matches!(r.action.as_str(), "overseers" | "prompt" | "answer") {
        if args.instance.is_some()
            || args.editor.is_some()
            || args.bridge.is_some()
            || args.base16.is_some()
            || args.detach.is_some()
        {
            return fail("invalid_args");
        }
        return overseer_call(&r, a, c, db, session, instance, deck);
    }
    let args = r.args.clone();
    if r.action == "editor" {
        if !a.embedded
            || !a.bridge.enabled()
            || args.editor != a.bridge.token
            || args.instance.as_deref() != Some(instance)
        {
            return fail("forbidden");
        }
        if args.thread.is_some()
            || args.turn.is_some()
            || args.versions.is_some()
            || args.base16.is_some()
            || args.detach.is_some()
        {
            return fail("invalid_args");
        }
        let Some(op) = args.bridge else {
            return fail("invalid_args");
        };
        return match a.editor_op(op, &db.thread) {
            Ok(result) => json!({"v":1,"id":r.id,"ok":true,"result":result}),
            Err(code) => fail(code),
        };
    }
    if args.bridge.is_some() {
        return fail("invalid_args");
    }
    if r.action == "palette" {
        if !a.embedded {
            return fail("forbidden");
        }
        if args.instance.as_deref() != Some(instance) {
            return fail("stale");
        }
        let Some(owner) = args.editor else {
            return fail("invalid_args");
        };
        if !(1..=96).contains(&owner.len())
            || !owner.bytes().all(|b| b.is_ascii_graphic())
            || args.versions.is_some()
            || args.thread.is_some()
            || args.turn.is_some()
        {
            return fail("invalid_args");
        }
        if a.editor.owner.as_ref().is_some_and(|old| old != &owner) {
            return fail("stale");
        }
        match (args.base16, args.detach) {
            (Some(map), None) => {
                let Ok(colors) = theme::parse(&map, true) else {
                    return fail("invalid_palette");
                };
                a.editor.snapshot = Some(colors);
                a.editor.owner = Some(owner);
            }
            (None, Some(true)) if a.editor.owner.is_some() => {
                a.editor.snapshot = None;
                a.editor.owner = None;
            }
            _ => return fail("invalid_args"),
        }
        a.editor.revision += 1;
        return json!({"v":1,"id":r.id,"ok":true,"result":{"revision":a.editor.revision}});
    }
    if args.instance.is_some()
        || args.editor.is_some()
        || args.base16.is_some()
        || args.detach.is_some()
    {
        return fail("invalid_args");
    }
    if r.action == "tail" {
        return stream::page(&r, db, deck, session);
    }
    let ok = |result: Value| json!({"v":1,"id":r.id,"ok":true,"result":result});
    if matches!(r.action.as_str(), "interrupt" | "todo-add")
        || (r.action == "status" && args.thread.is_some())
    {
        use engine::control::Mutation;
        if args.versions.is_some() {
            return fail("invalid_args");
        }
        let Some(id) = args.thread.as_deref() else {
            return fail("invalid_args");
        };
        let (app, target) = if id == db.thread {
            (&*a, db)
        } else if let Some(t) = deck.target(id) {
            t
        } else {
            return fail("not_found");
        };
        let fields = (r.action.as_str(), args.turn, args.title);
        let op = match fields {
            ("status", None, None) => {
                return ok(
                    json!({"thread":id,"running":target.live(),"turn":target.history().last().map(|t|&t.id),"last":target.history().last().map(|t|&t.state),"queued":app.queue.len(),"route":app.route.name(),"approvals":app.approvals(),"held":target.held().ok()}),
                );
            }
            ("interrupt", Some(ref turn), None)
                if c.remote_interrupt && app.route == Provider::Fake && app.run.is_none() =>
            {
                Mutation::Interrupt(turn)
            }
            ("todo-add", None, Some(ref title)) if c.remote_todo => {
                if title.trim().is_empty()
                    || title.len() > 256
                    || title.chars().any(char::is_control)
                {
                    return fail("invalid_args");
                }
                Mutation::Add(title)
            }
            ("interrupt", Some(_), None) | ("todo-add", None, Some(_)) => return fail("forbidden"),
            _ => return fail("invalid_args"),
        };
        if !a.config_error.is_empty() {
            return fail("forbidden");
        }
        return match target.mutate(session, &r.id, op) {
            Ok(Some(v)) => ok(v),
            Ok(None) => fail("stale"),
            Err(_) => fail("storage"),
        };
    }
    let Ok(act) = lookup(&r.action) else {
        return fail("unknown_action");
    };
    if args.versions.is_some() && act != Action::Hello
        || (args.thread.is_some() || args.turn.is_some()) && act != Action::Interrupt
    {
        return fail("invalid_args");
    }
    let mut result = match act {
        Action::Hello => {
            if !args.versions.is_some_and(|x| x.contains(&1)) {
                return fail("version_mismatch");
            }
            let mut features = vec!["fake", "tail", "receipts", "thread-status", "overseers"];
            if c.remote_prompt && a.config_error.is_empty() {
                features.push("prompt");
            }
            if a.embedded {
                if a.bridge.enabled() {
                    features.push("editor-v1")
                }
                features.push("palette")
            }
            json!({"version":1,"session":session,"instance":instance,"schema":1,"features":features,"seq":db.seq().ok(),"registry":fingerprint()})
        }
        Action::Actions => registry(),
        Action::Inbox => {
            let mut items = deck.requests(a, db);
            let approvals = items.len();
            items.extend(a.board.data.inbox.iter().map(|c|json!({"id":c.id.to_string(),"session":c.session,"kind":c.kind,"rev":c.rev.to_string(),"review":"local only","allowed":[]})));
            let key = digest(&json!([instance, items]));
            let start = if let Some(cursor) = args.cursor {
                let Some(offset) = cursor
                    .strip_prefix(&format!("{key}/"))
                    .and_then(|x| x.parse::<usize>().ok())
                    .filter(|n| *n < items.len() && n.is_multiple_of(100))
                else {
                    return fail("cursor_invalid");
                };
                offset
            } else {
                0
            };
            let end = (start + 100).min(items.len());
            let next = (end < items.len()).then(|| format!("{key}/{end}"));
            json!({"approvals":approvals,"items":items[start..end],"next":next})
        }
        Action::Status => {
            json!({"session":session,"instance":instance,"thread":db.thread,"scope":a.scope,"checkpoint":db.checkpoint,"turns":db.history().len(),"turn":db.history().last().map(|t|&t.id),"last":db.history().last().map(|t|&t.state),"seq":db.seq().ok(),"running":db.live(),"mode":a.label(),"scroll":a.scroll,"draft_bytes":a.draft.text().len(),"draft_top":a.draft_top,"caret":a.draft.cursor(),"anchor":a.draft.anchor(),"vim":a.draft.mode().code(),"width":a.width,"embedded":a.embedded,"theme":theme::resolve(c,&a.editor).0,"palette_revision":a.editor.revision,"generation":a.generation,"config_error":!a.config_error.is_empty(),"route":a.route.name(),"lane":a.lane,"agent":a.agent,"skip":a.skip,"panes":a.panes,"model":a.model,"effort":a.effort,"queued":a.queue.len(),"todos":a.board.data.mine.len(),"filtered":a.board.filtered(),"latest_activity":a.board.data.activity.first().map(|c|&c.title),"plan":a.board.data.plan.len(),"linked":a.board.data.linked(),"inbox":a.board.data.inbox.len()+a.approvals(),"unseen":a.board.data.unseen,"approvals":a.approvals(),"page":a.card.page+1,"reviewed":a.card.reviewed})
        }

        _ => return fail("forbidden"),
    };
    if act == Action::Status {
        result["multiplexers"] = json!(theme::wrappers());
        // The terminal's background as it said (probe.rs), if asked.
        result["canvas"] = json!(
            theme::profile()
                .canvas
                .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
        );
        result["layout"] = json!(if a.width < 60 {
            "phone"
        } else if a.visible > 1 {
            "split"
        } else {
            "single"
        });
        result["held"] = json!(db.held().ok());
        result["question"] = a.question_status();
        result["remote_todo"] = json!(c.remote_todo && a.config_error.is_empty());
        result["remote_interrupt"] = json!(
            c.remote_interrupt
                && a.config_error.is_empty()
                && a.route == Provider::Fake
                && a.run.is_none()
        );
        result["trusted"] = json!(a.options.is_some());
        result["remote_prompt"] = json!(c.remote_prompt && a.config_error.is_empty());
        // Which of the user's instructions go ahead of this thread's prompts.
        result["instructions"] = instructions::dir(c).map_or(Value::Null, |d| {
            instructions::summary(&d, instructions::Role::of(a.depth), &a.project)
        });
        result["waiting"] = json!(a.waiting.len());
        if a.board_shown() {
            result["overseers"] = a.overseers.status();
        }
        result["gateway"] = json!(a.gateway.as_ref().map(provider::Gateway::label));
        // The model the prompt names, and a switch's context still to send.
        result["running_model"] = json!(a.running_model());
        result["handoff"] = json!(
            a.handoff
                .as_ref()
                .filter(|_| matches!(db.native_key(), Ok(None)))
                .map(|h| &h.from)
        );
        result["notice"] = json!(a.notice);
        result["ask"] = json!((a.mode == Mode::Confirm).then(|| format!("{:?}", a.ask)));
        if a.mode == Mode::Menu {
            let rows = a.menu.rows();
            result["menu"] = json!({
                "filter": a.menu.filter,
                "selected": a.menu.cursor().and_then(|i| rows.get(i)).map(|r| &r.label),
                "rows": rows.iter().filter(|r| !r.section).map(|r| &r.label).collect::<Vec<_>>(),
            });
        }
        if a.mode == Mode::Form {
            result["form"] = json!({"provider": a.form.spec().id, "step": a.form.step});
        }
        result["project"] = json!(a.project);
        result["busy"] = json!(a.other_running + usize::from(db.live()));
        result["docs_count"] = json!(a.docs.journal.count);
        result["docs_active"] = json!(a.docs.session.is_some());
        result["docs_pid"] = json!(a.docs.session.as_ref().map(fixture::Session::id));
        result["docs_used"] = json!(a.docs.usage.0);
        result["docs_updates"] = json!(a.docs.usage.2);
    }
    json!({"v":1,"id":r.id,"ok":true,"result":result})
}
/// An error with a message of its own.
fn error_with(id: &str, code: &str, message: &str) -> Value {
    let mut e = error(id, code);
    e["error"]["message"] = json!(message);
    e
}
/// The overseers' actions: `overseers` lists this session's orchestrators
/// (their prompts and answers only with `remote_prompt`); with
/// `remote_prompt`, `prompt` sends to one and `answer` reads its turns.
fn overseer_call(
    r: &Request,
    a: &mut App,
    c: &config::Config,
    db: &mut Store,
    session: &str,
    instance: &str,
    deck: &mut tabs::Deck,
) -> Value {
    use engine::control::Prior;
    let fail = |code| error(&r.id, code);
    let ok = |result: Value| json!({"v":1,"id":r.id,"ok":true,"result":result});
    let args = &r.args;
    if args.versions.is_some() {
        return fail("invalid_args");
    }
    let allowed = c.remote_prompt && a.config_error.is_empty();
    match r.action.as_str() {
        "overseers" => {
            if args.thread.is_some() || args.turn.is_some() {
                return fail("invalid_args");
            }
            let rows: Vec<Value> = deck
                .overseers(a, db, session, c)
                .iter()
                .map(|row| {
                    let mut v = row.json(allowed);
                    v["instance"] = json!(instance);
                    v
                })
                .collect();
            ok(json!({
                "session": session,
                "instance": instance,
                "project": deck.project(a, db),
                "remote_prompt": allowed,
                "orchestrators": rows,
            }))
        }
        "prompt" => {
            if !allowed {
                return fail("forbidden");
            }
            let Some(text) = args.text.as_deref() else {
                return fail("invalid_args");
            };
            if args.turn.is_some()
                || text.trim().is_empty()
                || text.len() > 65536
                || text.contains('\0')
            {
                return fail("invalid_args");
            }
            let thread = args
                .thread
                .clone()
                .unwrap_or_else(|| deck.orchestrator(a, db));
            let canonical = json!(["prompt", thread, text]).to_string();
            match db.prior(session, &r.id, &canonical) {
                Ok(Prior::Same(v)) => return ok(v),
                Ok(Prior::Other) => return fail("stale"),
                Ok(Prior::None) => (),
                Err(_) => return fail("storage"),
            }
            match deck.submit(a, db, c, &thread, text, Some((session, &r.id, &canonical))) {
                Ok(v) => ok(v),
                Err((code, message)) => error_with(&r.id, code, &message),
            }
        }
        _ => {
            if !allowed {
                return fail("forbidden");
            }
            let thread = args
                .thread
                .clone()
                .unwrap_or_else(|| deck.orchestrator(a, db));
            match deck.answer_of(a, db, &thread, args.turn.as_deref()) {
                Some(v) => ok(v),
                None => fail("not_found"),
            }
        }
    }
}
/// The `koyori` MCP server's calls: list agents, start subagents, read results.
fn agent_call(
    r: &Request,
    a: &mut App,
    c: &config::Config,
    db: &mut Store,
    deck: &mut tabs::Deck,
) -> Value {
    let fail = |code| error(&r.id, code);
    let ok = |result: Value| json!({"v":1,"id":r.id,"ok":true,"result":result});
    let args = &r.args;
    if !token_ok(args.token.as_deref()) || !a.config_error.is_empty() {
        return fail("forbidden");
    }
    if args.instance.is_some()
        || args.editor.is_some()
        || args.bridge.is_some()
        || args.base16.is_some()
        || args.detach.is_some()
        || args.versions.is_some()
        || args.turn.is_some()
        || args.title.is_some()
        || args.after.is_some()
        || (args.tasks.is_some() != (r.action == "delegate"))
    {
        return fail("invalid_args");
    }
    let Some(thread) = args.thread.as_deref() else {
        return fail("invalid_args");
    };
    match r.action.as_str() {
        "agents" => {
            let agents: Vec<Value> = roster::roster(c)
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    let problem = x.problem(c);
                    json!({"slot":i+1,"name":x.name,"harness":x.harness,"label":x.provider().label(),
                        "model":x.model,"route":x.route,"enabled":x.enabled,
                        "available":problem.is_none(),"note":problem.unwrap_or("ready")})
                })
                .collect();
            let depth = deck.depth(thread, a, db);
            ok(
                json!({"agents":agents,"max_subagents":c.max_subagents,"depth":depth,
                "can_delegate":c.delegate && depth.is_some_and(|d| d < 2)}),
            )
        }
        "delegate" => {
            let tasks = args.tasks.clone().unwrap_or_default();
            if tasks.is_empty()
                || tasks.len() > 6
                || tasks.iter().any(|t| {
                    t.task.trim().is_empty()
                        || t.task.chars().count() > 8000
                        || t.agent
                            .as_ref()
                            .is_some_and(|n| n.is_empty() || n.len() > 24)
                })
            {
                return fail("invalid_args");
            }
            let tasks: Vec<(Option<String>, String)> =
                tasks.into_iter().map(|t| (t.agent, t.task)).collect();
            match deck.delegate(a, db, c, thread, &tasks) {
                Ok(v) => ok(v),
                Err(code) => fail(code),
            }
        }
        _ => match deck.result(a, db, thread) {
            Some(v) => ok(v),
            None => fail("not_found"),
        },
    }
}
async fn peer(mut s: UnixStream, tx: mpsc::Sender<Mail>) -> Result<()> {
    ensure!(s.peer_cred()?.uid() == uid(), "peer uid");
    let mut line = vec![];
    let mut reader = BufReader::new((&mut s).take(LIMIT));
    timeout(WAIT, reader.read_until(b'\n', &mut line)).await??;
    let reply = match serde_json::from_slice::<Request>(&line) {
        Ok(r)
            if line.ends_with(b"\n")
                && (1..=96).contains(&r.id.len())
                && r.id.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            if r.v != 1 {
                error(&r.id, "version_mismatch")
            } else {
                if !valid(&line) {
                    error(&r.id, "invalid_args")
                } else {
                    return stream::serve(s, tx, r).await;
                }
            }
        }
        _ => {
            let v = serde_json::from_slice::<Value>(&line).unwrap_or_default();
            let id = v["id"]
                .as_str()
                .filter(|id| id.len() <= 96 && id.bytes().all(|b| b.is_ascii_graphic()))
                .unwrap_or("");
            let code = match v["action"].as_str().and_then(access) {
                Some((Access::Local, _)) => "forbidden",
                Some((Access::Unsupported, _)) => "unsupported",
                _ => "invalid_args",
            };
            error(id, code)
        }
    };
    timeout(WAIT, s.write_all(format!("{reply}\n").as_bytes())).await??;
    Ok(())
}
pub async fn listen(path: PathBuf) -> Result<(Guard, mpsc::Receiver<Mail>)> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path.with_extension("lock"))?;
    lock.try_lock()
        .context("session in use; choose --session")?;
    if let Ok(m) = path.symlink_metadata() {
        ensure!(
            m.file_type().is_socket() && m.uid() == uid(),
            "unsafe socket"
        );
        ensure!(
            matches!(timeout(Duration::from_millis(300),UnixStream::connect(&path)).await,Ok(Err(e)) if e.kind()==ErrorKind::ConnectionRefused),
            "socket busy"
        );
        ensure!(path.symlink_metadata()?.ino() == m.ino(), "socket replaced");
        fs::remove_file(&path)?
    }
    let listener = UnixListener::bind(&path)?;
    let guard = Guard {
        ino: path.symlink_metadata()?.ino(),
        path,
        _lock: lock,
    };
    fs::set_permissions(&guard.path, fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel(32);
    tokio::spawn(async move {
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(32));
        while let Ok(p) = permits.clone().acquire_owned().await {
            if let Ok((s, _)) = listener.accept().await {
                let t = tx.clone();
                tokio::spawn(async move {
                    let _permit = p;
                    let _ = peer(s, t).await;
                });
            }
        }
    });
    Ok((guard, rx))
}
fn valid(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).is_ok_and(|v| {
        v["args"]
            .as_object()
            .is_some_and(|m| m.values().all(|x| !x.is_null()))
    })
}
pub async fn call(path: &Path, name: &str, args: &str, id: String) -> Result<Value> {
    let m = path.symlink_metadata()?;
    ensure!(
        m.file_type().is_socket() && m.uid() == uid() && m.mode() & 0o777 == 0o600,
        "unsafe socket"
    );
    let mut s = timeout(WAIT, UnixStream::connect(path)).await??;
    ensure!(s.peer_cred()?.uid() == uid(), "wrong uid");
    let req = format!(
        "{{\"v\":1,\"id\":{},\"action\":{},\"args\":{args}}}\n",
        json!(id),
        json!(name)
    );
    if req.len() > LIMIT as usize
        || args.contains('\n')
        || !valid(req.as_bytes())
        || !(1..=96).contains(&id.len())
        || !id.bytes().all(|b| b.is_ascii_graphic())
    {
        return Ok(error(&id, "invalid_args"));
    }
    timeout(WAIT, s.write_all(req.as_bytes())).await??;
    let mut reader = BufReader::new(s);
    loop {
        let mut line = vec![];
        let wait = if name == "tail" {
            Duration::from_secs(22)
        } else {
            Duration::from_secs(6)
        };
        let read = timeout(wait, (&mut reader).take(LIMIT).read_until(b'\n', &mut line)).await;
        if !matches!(read, Ok(Ok(_))) || !line.ends_with(b"\n") {
            return Ok(error(&id, "outcome_unknown"));
        }
        let v: Value = serde_json::from_slice(&line)?;
        ensure!(v["id"] == id && v["v"] == 1, "wrong reply");
        if name != "tail" || v["ok"] != true || v["result"]["kind"] == "end" {
            return Ok(v);
        }
        use std::io::Write;
        writeln!(stdout(), "{}", v["result"])?;
    }
}
/// `koyori overseers`: every open session's orchestrators, as one JSON
/// array; each session answers for its own on its socket.
pub async fn overseers(base: &Path) -> Result<()> {
    let mut rows: Vec<Value> = vec![];
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "sock") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        match timeout(WAIT, call(&path, "overseers", "{}", engine::id())).await {
            Ok(Ok(v)) if v["ok"] == true && v["result"]["session"] == name => {
                if let Some(list) = v["result"]["orchestrators"].as_array() {
                    rows.extend(list.iter().cloned());
                }
            }
            _ => eprintln!("{}", json!({"code":"unavailable","session":name})),
        }
    }
    rows.sort_by(|a, b| {
        (a["session"].as_str(), a["tab"].as_u64()).cmp(&(b["session"].as_str(), b["tab"].as_u64()))
    });
    println!("{}", json!(rows));
    Ok(())
}
pub async fn list(base: &Path) -> Result<()> {
    let mut rows = vec![];
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "sock") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        match timeout(WAIT, call(&path, "status", "{}", engine::id())).await {
            Ok(Ok(v)) if v["ok"] == true && v["result"]["session"] == name => {
                let r = &v["result"];
                rows.push(json!({"session":name,"instance":r["instance"],"project":r["project"],"busy":r["busy"]}));
            }
            _ => eprintln!("{}", json!({"code":"unavailable","session":name})),
        }
    }
    println!("{}", json!(rows));
    Ok(())
}
