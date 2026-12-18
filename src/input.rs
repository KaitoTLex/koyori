use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyEventKind, KeyModifiers as M};
use menu::{Menu, Outcome, Pick};
use vim::{Caret, Intent, Mode as V};

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode {
    #[default]
    Normal,
    Draft,
    Command,
    Search(bool),
    Confirm,
    Menu,
    Form,
    Review,
    Decision(bool),
    /// The question card: an agent's questions for the user.
    Question,
    Help,
    Diff,
    Projects,
    Fork,
    Files,
    Board,
    Terminal,
    Agents,
    /// The overseers board: every project's orchestrator (overseers.rs).
    Overseers,
}
/// What the prompt does: build (green), plan without edits (pink), or read
/// the docs of what is being built (purple). Tab cycles.
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    #[default]
    Build,
    Plan,
    Docs,
}
impl Lane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Plan => "Plan",
            Self::Docs => "Docs",
        }
    }
    pub fn color(self) -> usize {
        match self {
            Self::Build => theme::BUILD,
            Self::Plan => theme::PLAN,
            Self::Docs => theme::DOCS,
        }
    }
    pub fn next(self, back: bool) -> Self {
        const ALL: [Lane; 3] = [Lane::Build, Lane::Plan, Lane::Docs];
        let i = ALL.iter().position(|l| *l == self).unwrap_or(0);
        ALL[(i + if back { 2 } else { 1 }) % 3]
    }
}
/// A subagent's place in the queue.
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    #[default]
    None,
    Queued,
    Running,
    Done,
    Failed,
    Stopped,
}
impl Job {
    pub fn waiting(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}
/// Thread settings kept across restarts.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Meta {
    pub agent: String,
    pub harness: String,
    pub model: Option<String>,
    pub route: Option<String>,
    /// Set by /permissions, or a subagent's ceiling; None follows the agent.
    pub skip: Option<bool>,
    pub lane: Lane,
    pub parent: Option<usize>,
    pub task: Option<String>,
    pub job: Job,
    pub tried: Vec<String>,
    pub effort: Option<String>,
    /// The context this thread was opened with by a switch (see App::handoff).
    pub handoff: Option<Handoff>,
}
/// A conversation carried into a new thread by a switch to a harness that
/// can't resume the old thread's CLI session.
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Handoff {
    /// Where it comes from, for the note in the turn: "thread #1 (3 turns on Claude Code)".
    pub from: String,
    /// The context sent ahead of the prompt.
    pub text: String,
}
/// The CLI session key a thread is pinned to for this harness, route and model.
pub fn session_key(
    p: Provider,
    g: Option<&provider::Gateway>,
    model: Option<&String>,
    cfg: &config::Config,
) -> Option<String> {
    match p {
        Provider::Fake => None,
        Provider::Claude => {
            let mut o = cfg.claude.clone();
            if model.is_some() && g.is_none() {
                o.model = model.cloned();
            }
            wire::identity(&o, g).ok().map(|k| k.1)
        }
        Provider::Agy | Provider::Dsh | Provider::OpenCode | Provider::Direct => {
            wire::acp_identity(p).ok().map(|k| k.1)
        }
        Provider::Codex => wire::codex_identity().ok().map(|k| k.1),
    }
}
/// Why a harness that isn't ready can't run, and what to do.
pub fn unready(p: Provider) -> String {
    if p == Provider::Direct {
        "Direct has no backend · log in to Claude Code or OpenCode, or /connect an API key; /model picks another harness".into()
    } else {
        format!(
            "{} isn't installed · /connect installs it, /model picks another",
            p.label()
        )
    }
}
/// Whether thread `db` already has a CLI session that can't serve this
/// harness, route and model: a switch to them continues in a new thread.
pub fn needs_thread(
    p: Provider,
    g: Option<&provider::Gateway>,
    model: Option<&String>,
    cfg: &config::Config,
    db: &Store,
) -> bool {
    session_key(p, g, model, cfg).is_some_and(|key| db.native(&key).is_err())
}
/// What a Confirm overlay asks.
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Ask {
    #[default]
    Quit,
    Trust,
    Install(usize),
    Skip,
    /// Clear the left pane: archive this many threads (the open one too when
    /// `open`) and inbox notices, keeping `kept` others.
    Nuke {
        threads: usize,
        inbox: usize,
        kept: usize,
        open: bool,
    },
}
/// Work that needs the real terminal; the main loop leaves the TUI for it.
pub enum Suspend {
    Editor,
    Install(usize),
    /// An instructions text in `$EDITOR`.
    Instructions(Box<instructions::Edit>),
}
/// A `Suspend` ready to run in a terminal: this process's own, or a
/// service window's, whose client runs it (see service.rs).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outside {
    /// `$VISUAL` or `$EDITOR` on this prompt file.
    Editor(PathBuf),
    /// The official installer of harness::KNOWN[i].
    Install(usize),
    /// `$VISUAL` or `$EDITOR` on a copy of an instructions text, saved
    /// over it afterwards (instructions::Edit).
    Instructions {
        file: PathBuf,
        edit: Box<instructions::Edit>,
    },
}
impl Outside {
    /// Run it with the terminal handed over, in `cwd`. Ok holds the notice.
    pub fn run(&self, cwd: &Path) -> Result<String> {
        match self {
            Outside::Install(i) => {
                let result = harness::KNOWN
                    .get(*i)
                    .context("unknown harness")
                    .and_then(harness::run_installer);
                match &result {
                    Ok(s) => println!("\n{s}"),
                    Err(e) => println!("\n{e}"),
                }
                println!("Press Enter to return to koyori");
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                result
            }
            Outside::Editor(path) | Outside::Instructions { file: path, .. } => {
                let editor = env::var("VISUAL")
                    .or_else(|_| env::var("EDITOR"))
                    .unwrap_or_else(|_| "vi".into());
                let mut words = editor.split_whitespace();
                let program = words.next().context("empty $EDITOR")?.to_owned();
                let mut cmd = std::process::Command::new(&program);
                if cwd.is_dir() {
                    cmd.current_dir(cwd);
                }
                let status = cmd
                    .args(words)
                    .arg(path)
                    .status()
                    .with_context(|| format!("could not start {program}"))?;
                let what = match self {
                    Outside::Editor(_) => "prompt",
                    _ => "instructions",
                };
                ensure!(
                    status.success(),
                    "{program} exited with {status}; {what} unchanged"
                );
                Ok(String::new())
            }
        }
    }
}
#[derive(Default)]
pub struct App {
    pub window: Option<Action>,
    pub tab: usize,
    pub tabs: usize,
    pub visible: usize,
    pub total_pending: usize,
    pub other_running: usize,
    pub unread: bool,
    pub notifications: usize,
    /// A background thread that needs a look, e.g. "#2 needs review".
    pub attention: String,
    pub docs: docs::View,
    pub rules: gates::Rules,
    pub board: organize::Board,
    pub term: pane::Terminal,
    pub files: files::Browser,
    pub plan: Option<engine::git::Plan>,
    pub shown: bool,
    pub scope: u8,
    pub panel: String,
    pub offset: usize,
    pub hunks: Vec<usize>,
    pub checkpoint: String,
    pub queue: std::collections::VecDeque<String>,
    /// Prompts from the overseers board or `action prompt` that came while
    /// a turn ran: unlike `queue` they go out by themselves, one after each
    /// completed turn (see `drain`).
    pub waiting: std::collections::VecDeque<String>,
    pub card: review::Card,
    pub route: Provider,
    pub gateway: Option<provider::Gateway>,
    pub options: Option<provider::Options>,
    pub run: Option<wire::Run>,
    pub editor: theme::Editor,
    pub mode: Mode,
    pub previous: Mode,
    pub draft: vim::Vim,
    pub line: String,
    pub notice: String,
    pub pending: String,
    pub since: Option<Instant>,
    pub scroll: usize,
    pub transcript: ui::transcript::View,
    pub width: u16,
    /// The window's rows (set with `width` before keys and drawing).
    pub height: u16,
    pub exit: bool,
    pub config_error: String,
    pub generation: u64,
    pub embedded: bool,
    /// Running inside Vim or Neovim (see vim_profile).
    pub in_vim: bool,
    pub bridge: bridge::Bridge,
    pub pasted: bool,
    pub volatile: bool,
    pub observed: (String, usize),
    pub draft_top: usize,
    pub center: bool,
    /// XDG state dir: trusted folders, saved keys.
    pub state: PathBuf,
    /// Mirrors config `vim`: full Vim editing in the prompt.
    pub vim: bool,
    pub ask: Ask,
    /// Where the overlay under a confirmation returns to, e.g. Terminal's caller.
    pub outer: Mode,
    pub after_trust: Option<Action>,
    pub suspend: Option<Suspend>,
    pub menu: Menu,
    pub form: menu::Form,
    pub quit_armed: Option<Instant>,
    /// Prompt history position and the unsent text it replaced.
    pub recall: Option<(usize, String)>,
    /// Drafts cleared with Ctrl-C since the last send; Up brings them back.
    pub cleared: Vec<String>,
    /// Highlighted row of the `/` completion popup.
    pub slash: usize,
    pub slash_hidden: Option<String>,
    /// Transcript rows on screen, for half-page scrolling.
    pub page: usize,
    /// Route and model for the thread a model switch is about to open.
    pub carry: Option<(Provider, Option<provider::Gateway>, Option<String>)>,
    /// Roster agent for that thread.
    pub carry_agent: Option<roster::Agent>,
    /// The recent turns of the thread a switch opened this one from, sent
    /// ahead of the prompt until this thread has a CLI session of its own.
    pub handoff: Option<Handoff>,
    pub agents: agents::Screen,
    /// Catalog being fetched for the "All models" menu.
    pub fetch: Option<catalog::Fetch>,
    /// Every gateway's full model list, streaming into the open model menu.
    pub fetches: Vec<catalog::Fetch>,
    /// A project to open a thread in (the deck does it).
    pub open: Option<PathBuf>,
    /// Roster agent running this thread, "" for a manually picked route.
    pub agent: String,
    /// Harness model ID for this thread; None keeps the CLI or gateway default.
    pub model: Option<String>,
    /// Reasoning effort for this thread's turns (one of wire::EFFORTS); None
    /// leaves it to the CLI. Ctrl-T cycles it; an agent's setting comes with it.
    pub effort: Option<String>,
    /// Run without permission prompts: the override below, else the agent's
    /// or the global `dangerously_skip_permissions` (see refresh_skip).
    pub skip: bool,
    pub skip_set: Option<bool>,
    /// Telemetry of the thread's finished turns, summed, and of the last one.
    pub totals: wire::Stats,
    pub last: wire::Stats,
    pub lane: Lane,
    /// Parent thread number, for a subagent.
    pub parent: Option<usize>,
    /// The subagent's task as dispatched.
    pub task: Option<String>,
    pub job: Job,
    /// Agents that already failed this job (fallback skips them).
    pub tried: Vec<String>,
    /// Subagent nesting: 0 for threads the user started.
    pub depth: usize,
    /// The thread's project root; its agent runs there.
    pub project: PathBuf,
    /// When the running turn started.
    pub started: Option<Instant>,
    /// Subagents to start, as (agent, task); the deck creates their threads.
    pub spawns: Vec<(String, String)>,
    /// Stop this thread's subagents too (set by an interrupt).
    pub cascade: bool,
    /// The leader was opened by Space in the prompt; a miss types it instead.
    pub spaced: bool,
    /// Highlighted row of the `@` agent popup.
    pub mention: usize,
    /// The user confirmed clearing the left pane; the deck does it.
    pub nuke: bool,
    /// koyori wrote its own config (the Agents screen): reload it before the next key.
    pub reload: bool,
    /// The session this thread belongs to: KOYORI_SESSION for its agents.
    pub session: String,
    /// A session picked in /sessions; the event loop switches to it.
    pub switch: Option<String>,
    /// With `switch`: the thread to open there, and whether to review its
    /// request (another session's row in the left pane).
    pub switch_to: Option<(usize, bool)>,
    /// Sessions open in this koyori, this one first, with their running
    /// turns and pending approvals (the event loop sets these).
    pub sessions: Vec<(String, usize, usize)>,
    /// Side panes are on screen, and the right one (the deck sets these while drawing).
    pub panes: bool,
    pub docs_beside: bool,
    /// This window's overseers board (the host fills its rows).
    pub overseers: overseers::Board,
}
impl App {
    pub fn recover_work(&mut self, db: &Store) -> Result<()> {
        if self.rules.durable_drafts
            && let Some((text, caret)) = db.work_draft()?
        {
            self.draft = vim::Vim::recovered(&text, caret).context("Invalid saved Work draft")?;
            self.observed = (text, caret);
            self.pasted = true; // recovered slash text is never a command
            self.notice = "Recovered draft · :discard clears it".into();
        }
        Ok(())
    }
    // Commit before acknowledging an editor mutation or reading another key.
    pub fn sync_work(&mut self, db: &mut Store) -> Result<()> {
        let text = self.draft.text();
        let caret = self.draft.cursor();
        if text == self.observed.0 && caret == self.observed.1 {
            return Ok(());
        }
        self.bridge.invalidate_edit();
        self.volatile |= self.run.is_some();
        if self.rules.durable_drafts && !self.volatile {
            db.save_work(text, caret)?;
        }
        self.observed.0.clear();
        self.observed.0.push_str(text);
        self.observed.1 = caret;
        Ok(())
    }
    pub fn start(&mut self, db: &mut Store, text: &str, cfg: &config::Config) -> Result<()> {
        self.begin_turn(db, text, cfg, None).map(drop)
    }
    /// Start a turn with `text`. With a control request's receipt (session,
    /// request ID, canonical request) the receipt is kept in the same
    /// transaction as the turn's start, and returned.
    pub fn begin_turn(
        &mut self,
        db: &mut Store,
        text: &str,
        cfg: &config::Config,
        receipt: Option<(&str, &str, &str)>,
    ) -> Result<Option<serde_json::Value>> {
        self.refresh_skip(cfg);
        let kept = match receipt {
            Some((session, request, canonical)) => {
                Some(db.send_receipted(text, session, request, canonical)?)
            }
            None => {
                db.send(text)?;
                None
            }
        };
        self.started = Some(Instant::now());
        let (launch, note) = self.launch(db, cfg);
        let run = match self.route {
            Provider::Fake => return Ok(kept),
            Provider::Claude => wire::Run::start(
                self.options.as_ref().context("trust required")?,
                self.gateway.as_ref(),
                db,
                self.rules.clone(),
                &launch,
            ),
            Provider::Agy | Provider::Dsh | Provider::OpenCode | Provider::Direct => {
                self.options.as_ref().context("trust required")?;
                wire::Run::start_acp(db, self.rules.clone(), &launch, self.route)
            }
            Provider::Codex => {
                self.options.as_ref().context("trust required")?;
                wire::Run::start_codex(db, self.rules.clone(), &launch)
            }
        };
        match run {
            Ok(run) => {
                self.run = Some(run);
                // Said in the turn itself: the agent got more than the prompt.
                if let Some(note) = note {
                    db.record("item.delta", &note)?;
                }
                if let Some(h) = self.handoff.as_ref().filter(|_| launch.handoff.is_some()) {
                    db.record(
                        "item.delta",
                        &format!("(context from {} went ahead of this prompt)\n", h.from),
                    )?;
                }
            }
            Err(e) => self.fail(db, e)?,
        }
        Ok(kept)
    }
    /// How this thread's next turn starts its agent, and the note its turn
    /// shows when the user's instructions go ahead of the prompt.
    fn launch(&self, db: &Store, cfg: &config::Config) -> (wire::Launch, Option<String>) {
        // The context a switch carried goes along until the thread has a
        // CLI session of its own, which then holds it.
        let fresh = || {
            session_key(self.route, self.gateway.as_ref(), self.model.as_ref(), cfg)
                .is_some_and(|key| matches!(db.native(&key), Ok(None)))
        };
        // Read at every prompt, so a change applies from the next one.
        let block = instructions::dir(cfg).ok().and_then(|d| {
            instructions::block(&d, instructions::Role::of(self.depth), &self.project)
        });
        let note = block.as_ref().map(|b| b.note.clone());
        let launch = wire::Launch {
            model: self.model.clone().filter(|_| self.gateway.is_none()),
            skip: self.skip,
            mcp: control::delegate(cfg, &self.session, &db.thread, self.depth),
            cwd: self.project.clone(),
            plan: self.lane == Lane::Plan,
            subagent: self.parent.filter(|_| db.history().len() <= 1),
            effort: self.effort.clone(),
            session: self.session.clone(),
            handoff: self
                .handoff
                .as_ref()
                .filter(|_| fresh())
                .map(|h| h.text.clone()),
            spent: self.totals.cost.unwrap_or(0.0),
            instructions: block.map(|b| b.text),
        };
        (launch, note)
    }
    pub fn meta(&self) -> Meta {
        Meta {
            agent: self.agent.clone(),
            harness: self.route.name().into(),
            model: self.model.clone(),
            route: self.gateway.as_ref().map(|g| g.name.clone()),
            skip: self.skip_set,
            lane: self.lane,
            parent: self.parent,
            task: self.task.clone(),
            job: self.job,
            tried: self.tried.clone(),
            effort: self.effort.clone(),
            handoff: self.handoff.clone(),
        }
    }
    pub fn save_meta(&self, db: &mut Store) -> Result<()> {
        db.set_meta(&serde_json::to_string(&self.meta())?)
    }
    /// Apply saved settings; a gateway that no longer exists falls back to the CLI login.
    pub fn restore(&mut self, m: Meta, cfg: &config::Config) {
        if let Some(p) = roster::provider(&m.harness) {
            self.route = p;
        }
        self.gateway = match (&m.route, &m.model) {
            (Some(r), Some(model)) => provider::Gateway::select(cfg, r, model).ok(),
            _ => None,
        };
        // A gateway's model ID means nothing to the CLI login: drop it with the route.
        self.model = m.model.filter(|_| m.route.is_none());
        self.agent = m.agent;
        self.skip_set = m.skip;
        self.lane = m.lane;
        self.parent = m.parent;
        self.task = m.task;
        self.job = m.job;
        self.tried = m.tried;
        self.effort = m.effort.filter(|e| wire::EFFORTS.contains(&e.as_str()));
        self.handoff = m.handoff.filter(|h| !h.text.is_empty());
    }
    /// Load telemetry totals and saved settings for a reopened thread.
    pub fn load(&mut self, db: &Store, cfg: &config::Config) -> Result<()> {
        if let Some(text) = db.meta()?
            && let Ok(m) = serde_json::from_str::<Meta>(&text)
        {
            self.restore(m, cfg);
        }
        for body in db.stats()? {
            if let Ok(s) = serde_json::from_str::<wire::Stats>(&body) {
                self.totals.add(&s);
                self.last = s;
            }
        }
        // A job cut off by a restart is not running any more.
        if self.job == Job::Running && !db.live() {
            self.job = Job::Stopped;
        }
        Ok(())
    }
    /// Run this thread as a roster agent.
    pub fn assign(&mut self, a: &roster::Agent, cfg: &config::Config) {
        self.agent = a.name.clone();
        self.route = a.provider();
        self.gateway = a.gateway(cfg);
        self.model = a.model.clone().filter(|_| a.route.is_none());
        self.effort = a.effort.clone();
        self.refresh_skip(cfg);
    }
    /// Step this thread's effort (Ctrl-T): the CLI default, low … max, around.
    pub fn cycle_effort(&mut self, back: bool, db: &mut Store) {
        let next = wire::next_effort(self.effort.as_deref(), back);
        self.set_effort(next, db);
    }
    pub fn set_effort(&mut self, effort: Option<String>, db: &mut Store) {
        self.effort = effort;
        self.notice = match (&self.effort, self.route) {
            (None, _) => "Effort: the CLI's default".into(),
            (Some(e), Provider::Fake) => format!("Effort: {e} · the Fake harness ignores it"),
            (Some(e), _) if db.live() => format!("Effort: {e} from the next turn"),
            (Some(e), _) => format!("Effort: {e}"),
        };
        if let Err(e) = self.save_meta(db) {
            self.notice = e.to_string();
        }
    }
    /// Whether turns skip permission prompts: this thread's override, else its
    /// agent's setting, else the global one (which --dangerously-skip-permissions sets).
    pub fn refresh_skip(&mut self, cfg: &config::Config) {
        let global = cfg.skip_all();
        self.skip = self.skip_set.unwrap_or_else(|| {
            cfg.agents
                .iter()
                .find(|a| a.name == self.agent)
                .map_or(global, |a| a.skip(global))
        });
    }
    /// The model this thread asks for, for labels.
    pub fn model_label(&self) -> String {
        if self.route == Provider::Fake {
            return "offline".into();
        }
        match (&self.gateway, &self.model) {
            (Some(g), _) => g.model.clone(),
            (None, Some(m)) => m.clone(),
            (None, None) if self.route == Provider::Direct => {
                direct::glance().0.unwrap_or_else(|| "default model".into())
            }
            (None, None) => self
                .options
                .as_ref()
                .and_then(|o| o.model.clone())
                .filter(|_| self.route == Provider::Claude)
                .unwrap_or_else(|| "default model".into()),
        }
    }
    /// The model the running turn reported; when idle, the one picked for
    /// the next turn, else the default as the last turn reported it.
    pub fn running_model(&self) -> String {
        let reported = self.run.as_ref().and_then(|r| r.stats.model.clone());
        let default =
            self.model.is_none() && self.gateway.is_none() && self.route != Provider::Fake;
        reported
            .or_else(|| self.last.model.clone().filter(|_| default))
            .unwrap_or_else(|| self.model_label())
    }
    /// Start a queued subagent job.
    pub fn begin(&mut self, db: &mut Store, cfg: &config::Config) -> Result<()> {
        let task = self.task.clone().context("no task")?;
        if self.route != Provider::Fake {
            ensure!(self.route.ready(cfg), "{}", unready(self.route));
            ensure!(self.options.is_some(), "Trust this folder first");
        }
        self.start(db, &task, cfg)
    }
    /// The `@` popup: roster agents matching what is typed.
    pub fn mentions(&self, cfg: &config::Config) -> Option<Vec<(String, String, String)>> {
        let text = self.draft.text();
        if self.mode != Mode::Draft
            || self.pasted
            || self.draft.mode() != V::Insert
            || !text.starts_with('@')
            || text.contains(char::is_whitespace)
            || self.slash_hidden.as_deref() == Some(text)
        {
            return None;
        }
        let typed = &text[1..];
        let mut rows: Vec<(String, String, String)> = vec![];
        if "any".starts_with(typed) {
            rows.push((
                "@any".into(),
                "next free agent in boot order".into(),
                String::new(),
            ));
        }
        for a in roster::roster(cfg) {
            if a.name.starts_with(typed) {
                rows.push((
                    format!("@{}", a.name),
                    a.label(),
                    a.problem(cfg).unwrap_or("ready").into(),
                ));
            }
        }
        (!rows.is_empty()).then_some(rows)
    }
    pub fn switch_lane(&mut self, back: bool, db: &mut Store) {
        self.lane = self.lane.next(back);
        if self.lane == Lane::Docs {
            self.docs.open();
        }
        if let Err(e) = self.save_meta(db) {
            self.notice = e.to_string();
        }
    }
    /// `@agent task` dispatches: one per mentioned agent and task line.
    pub fn dispatches(text: &str) -> Option<Vec<(Vec<String>, String)>> {
        if !text.starts_with('@') {
            return None;
        }
        let mut out: Vec<(Vec<String>, String)> = vec![];
        for line in text.lines() {
            let mut rest = line.trim_start();
            let mut names = vec![];
            while let Some(r) = rest.strip_prefix('@') {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                names.push(r[..end].trim_end_matches([',', ':']).to_owned());
                rest = r[end..].trim_start();
            }
            match out.last_mut() {
                Some(last) if names.is_empty() => {
                    last.1.push('\n');
                    last.1.push_str(line);
                }
                _ if names.is_empty() => return None,
                _ => out.push((names, rest.to_owned())),
            }
        }
        Some(out)
    }
    fn fail(&mut self, db: &mut Store, e: anyhow::Error) -> Result<()> {
        self.run = None;
        self.close_stale();
        db.record("error", &format!("\n{}: {e}", self.route.label()))?;
        db.record("turn.finished", "failed")
    }
    pub fn advance(&mut self, db: &mut Store) -> Result<()> {
        let result = self.run.as_mut().unwrap().poll(db);
        if self.run.as_ref().unwrap().monitor.stopped {
            self.run = None;
            self.close_stale();
            self.notice = "Gate stopped turn: Inbox".into();
            return db.interrupt();
        }
        self.close_stale();
        match result {
            Ok(true) => {
                if let Some(run) = self.run.take() {
                    self.totals.add(&run.stats);
                    self.last = run.stats;
                }
                db.record("turn.finished", "completed")?;
                if let Err(e) = db.capture("after") {
                    self.notice = e.to_string();
                    return Ok(());
                }
                if !self.queue.is_empty() {
                    self.notice = "Queue held · /dequeue to edit and send".into();
                }
                Ok(())
            }
            Ok(false) => Ok(()),
            Err(e) => self.fail(db, e),
        }
    }
    pub fn label(&self) -> &'static str {
        match self.mode {
            Mode::Normal => "Normal",
            Mode::Agents => "Agents",
            Mode::Overseers => "Overseers",
            Mode::Board => self.board.label(),
            Mode::Files => self.files.label(),
            Mode::Terminal => self.term.label(),
            Mode::Fork => "Fork",
            Mode::Diff => "Diff",
            Mode::Projects => "Projects",
            Mode::Menu => self.menu.title(),
            Mode::Form => "Connect",
            Mode::Review => "Review",
            Mode::Decision(_) => "Decision",
            Mode::Question => "Question",
            Mode::Command => "Command",
            Mode::Search(_) => "Search",
            Mode::Help => "Help",
            Mode::Confirm => "Confirm",
            Mode::Draft => match self.draft.mode() {
                V::Normal => "Edit",
                V::Insert => "Insert",
                V::Visual => "Visual",
                V::Line => "Visual Line",
                V::Operator => "Operator",
            },
        }
    }
    pub fn cancel(&mut self) {
        self.pending.clear();
        self.spaced = false;
        self.since = None;
        self.draft.cancel();
        if matches!(self.mode, Mode::Search(_)) {
            self.mode = self.previous;
        }
    }
    fn overlay(&mut self, mode: Mode) {
        self.previous = self.mode;
        self.line.clear();
        self.mode = mode;
    }
    fn handle(&mut self, intent: Intent) {
        use Intent::*;
        match intent {
            Leave => self.mode = Mode::Normal,
            ActionLine => self.overlay(Mode::Command),
            Search(back) => self.overlay(Mode::Search(back)),
            Invalid => self.notice = "Invalid edit".into(),
            Limit => self.notice = "Edit limit · 64 KiB draft".into(),
            HistoryNext | HistoryPrev => (),
            ReadClipboard => {
                self.draft.clipboard(None);
                self.notice = "Clipboard unavailable · paste directly".into();
            }
            WriteClipboard(_) | Unavailable => {
                self.notice = "Local only · clipboard unavailable".into()
            }
            Center => self.center = true,
            Handled => (),
        }
    }
    fn edit(&mut self, key: char) {
        let result = self.draft.key(key);
        self.handle(result);
    }
    /// Inside Vim or Neovim with Vim editing on (the default there): the
    /// prompt's Insert mode keeps to Vim's keys, Ctrl-C leaves Insert as in
    /// Vim and never clears or quits, and Space leads from Normal.
    pub fn vim_profile(&self) -> bool {
        self.in_vim && self.vim
    }
    /// Normal on the prompt (Vim editing), with no command pending.
    fn prompt_normal(&self) -> bool {
        self.mode == Mode::Draft && self.draft.mode() == V::Normal && !self.draft.pending()
    }
    /// Put the caret in the prompt, ready to type.
    pub fn focus_composer(&mut self) {
        self.mode = Mode::Draft;
        if self.draft.mode() != V::Insert {
            self.draft.edit_normal();
            self.edit('i');
        }
    }
    fn reset(&mut self) {
        self.bridge.invalidate_edit();
        self.volatile = false;
        self.draft = vim::Vim::new("").expect("empty draft");
        self.pasted = false;
        self.recall = None;
        self.slash_hidden = None;
        // Without Vim editing the prompt never leaves Insert, even while reading.
        if self.mode == Mode::Draft || !self.vim {
            self.edit('i');
        }
    }
    /// Replace the prompt, caret at the end.
    fn load_draft(&mut self, text: &str) {
        self.draft = vim::Vim::recovered(text, text.len()).unwrap_or_default();
        if self.draft.mode() != V::Insert && (self.mode == Mode::Draft || !self.vim) {
            self.edit('i');
        }
    }
    pub fn paste(&mut self, s: String) {
        if self.mode == Mode::Terminal {
            self.terminal_paste(s);
            return;
        }
        if self.mode == Mode::Form {
            self.form.paste(&s);
            return;
        }
        if self.mode == Mode::Question {
            self.ask_paste(&s);
            return;
        }
        if self.mode == Mode::Menu {
            self.menu.paste(&s);
            return;
        }
        if self.mode == Mode::Overseers {
            self.overseers.paste(&s);
            return;
        }
        if !matches!(self.mode, Mode::Normal | Mode::Draft) {
            return;
        }
        self.cancel();
        if self.mode == Mode::Normal {
            self.focus_composer();
        }
        let result = self.draft.paste(&s);
        self.pasted |= result == Intent::Handled;
        self.handle(result);
    }
    /// The `/` popup, while the prompt is a single slash word.
    pub fn completions(&self) -> Option<Vec<(Action, &'static str, &'static str)>> {
        let text = self.draft.text();
        if self.mode != Mode::Draft
            || self.pasted
            || self.draft.mode() != V::Insert
            || !text.starts_with('/')
            || text.contains(char::is_whitespace)
            || self.slash_hidden.as_deref() == Some(text)
        {
            return None;
        }
        Some(menu::slash(&text[1..])).filter(|l| !l.is_empty())
    }
    fn half(&self) -> usize {
        (self.page / 2).max(1)
    }
    fn scroll_by(&mut self, up: bool, n: usize) {
        self.scroll = if up {
            self.scroll.saturating_add(n)
        } else {
            self.scroll.saturating_sub(n)
        }
    }
    /// Ask before clearing the left pane (the deck counts what goes).
    pub fn ask_nuke(&mut self, threads: usize, inbox: usize, kept: usize, open: bool) {
        self.ask(Ask::Nuke {
            threads,
            inbox,
            kept,
            open,
        });
    }
    pub fn ask_trust(&mut self, after: Option<Action>) {
        self.after_trust = after;
        self.ask(Ask::Trust);
    }
    fn ask(&mut self, ask: Ask) {
        self.ask = ask;
        self.outer = self.previous;
        self.overlay(Mode::Confirm);
    }
    /// Leave a confirmation for whatever it covered.
    pub fn close_confirm(&mut self) {
        self.mode = self.previous;
        self.previous = self.outer;
    }
    /// Ctrl-C: stop the running turn, else clear the prompt, else quit on a second press.
    fn ctrl_c(&mut self, cfg: &config::Config, db: &mut Store) -> Result<()> {
        self.cancel();
        if db.live() {
            self.notice = "Interrupted".into();
            return self.dispatch(Action::Interrupt, cfg, db);
        }
        // As in Vim: Ctrl-C leaves Insert; the draft stays and nothing quits.
        if self.vim_profile() {
            if self.mode == Mode::Draft && self.draft.mode() == V::Insert {
                let result = self.draft.edit_normal();
                self.handle(result);
            } else {
                self.notice = "Type :q and press Enter to quit koyori".into();
            }
            return Ok(());
        }
        if !self.draft.text().is_empty() {
            if self.cleared.len() == 20 {
                self.cleared.remove(0);
            }
            self.cleared.push(self.draft.text().to_owned());
            self.reset();
            self.notice = "Cleared · ↑ brings it back".into();
            return Ok(());
        }
        if self
            .quit_armed
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return self.dispatch(Action::Quit, cfg, db);
        }
        self.quit_armed = Some(Instant::now());
        self.notice = "Press Ctrl-C again to quit".into();
        Ok(())
    }
    /// Up/Down past the first/last line walk sent prompts, then cleared drafts.
    fn recall(&mut self, back: bool, db: &Store) {
        let prompts: Vec<&str> = db
            .history()
            .iter()
            .map(|t| t.prompt.as_str())
            .chain(self.cleared.iter().map(String::as_str))
            .collect();
        let next = match (self.recall.as_ref().map(|r| r.0), back) {
            (None, true) if !prompts.is_empty() => Some(prompts.len() - 1),
            (None, _) => return,
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) if i + 1 < prompts.len() => Some(i + 1),
            (Some(_), false) => None,
        };
        let text = next.map(|i| prompts[i].to_owned());
        let scratch = match self.recall.take() {
            Some((_, s)) => s,
            None => self.draft.text().to_owned(),
        };
        match (next, text) {
            (Some(i), Some(t)) => {
                self.load_draft(&t);
                self.pasted = true; // a recalled prompt is text, never a command
                self.recall = Some((i, scratch));
            }
            _ => {
                self.load_draft(&scratch);
                self.pasted = false;
            }
        }
    }
    pub fn select_route(
        &mut self,
        p: Provider,
        g: Option<provider::Gateway>,
        model: Option<String>,
        cfg: &config::Config,
        db: &mut Store,
    ) -> Result<()> {
        let model = model.filter(|_| g.is_none());
        let label = match (&g, &model) {
            (Some(g), _) => format!("Claude Code · {}", g.label()),
            (None, Some(m)) => format!("{} · {m}", p.label()),
            (None, None) if p == Provider::Fake => p.label().to_owned(),
            (None, None) => format!("{} · default model", p.label()),
        };
        // A CLI session is pinned to its executable, route and model; another
        // harness can't take it over, so the conversation moves instead. That
        // includes the same harness after its executable changed (an update).
        let moves = needs_thread(p, g.as_ref(), model.as_ref(), cfg, db);
        if p == self.route && g == self.gateway && model == self.model && !moves {
            self.notice = format!("Already using {label}");
            return Ok(());
        }
        ensure!(!db.live(), "Wait for the turn to finish, or Ctrl-C");
        if moves {
            self.carry = Some((p, g, model));
            self.window = Some(Action::NewTab);
            self.notice = format!("{label} · continuing in a new thread");
        } else {
            self.route = p;
            self.gateway = g;
            self.model = model;
            self.agent.clear();
            // What the last turn reported is no longer what runs next.
            self.last.model = None;
            self.save_meta(db)?;
            self.notice = format!("Using {label} from the next turn");
        }
        Ok(())
    }
    /// A model picked in a menu: for this thread, or a roster agent.
    fn pick_model(
        &mut self,
        p: Provider,
        route: Option<String>,
        model: Option<String>,
        target: Option<usize>,
        cfg: &config::Config,
        db: &mut Store,
    ) -> Result<()> {
        if let Some(i) = target {
            self.agents.set_model(i, p, route, model)?;
            self.mode = Mode::Agents;
            return Ok(());
        }
        // A model declared a moment ago is only in the freshly loaded config.
        let fresh;
        let cfg = if route.is_some() {
            fresh = config::load()?;
            &fresh
        } else {
            cfg
        };
        let g = match (&route, &model) {
            (Some(r), Some(m)) => Some(provider::Gateway::select(cfg, r, m)?),
            _ => None,
        };
        self.select_route(p, g, model, cfg, db)
    }
    /// Rows of the open model menu that would continue in a new thread say
    /// so: those this thread's CLI session can't serve.
    fn mark_switches(&mut self, cfg: &config::Config, db: &Store) {
        let Ok(Some(pinned)) = db.native_key() else {
            return;
        };
        self.menu.pinned = true;
        // A harness's key doesn't depend on the model, except Claude Code's.
        let mut keys: Vec<(Provider, Option<String>)> = vec![];
        for item in &mut self.menu.items {
            let Pick::Model(p, route, model) = &item.pick else {
                continue;
            };
            let key = match keys.iter().find(|k| k.0 == *p && *p != Provider::Claude) {
                Some(k) => k.1.clone(),
                None => {
                    let g = match (route, model) {
                        (Some(r), Some(m)) => provider::Gateway::select(cfg, r, m).ok(),
                        _ => None,
                    };
                    let key = session_key(*p, g.as_ref(), model.as_ref(), cfg);
                    keys.push((*p, key.clone()));
                    key
                }
            };
            if key.is_some_and(|k| k != pinned) {
                if item.hint.is_empty() {
                    item.hint = "new thread".into();
                }
                if *p != Provider::Claude && !self.menu.fresh.contains(p) {
                    self.menu.fresh.push(*p);
                }
            }
        }
    }
    /// List every model each gateway offers in the open model menu.
    pub fn fetch_models(&mut self, cfg: &config::Config) {
        self.fetches = cfg
            .gateways
            .iter()
            .filter(|(_, r)| r.compatibility("claude") != "unsupported" || r.wire().is_some())
            .map(|(name, _)| catalog::Fetch::start(name))
            .collect();
        // Providers Direct reaches with keys from koyori's environment.
        for b in direct::backends(cfg) {
            if matches!(b.source, direct::Source::Env(_)) {
                self.fetches.push(catalog::Fetch::start(&b.name));
            }
        }
        // OpenCode, Codex and Antigravity list their own models; run them only
        // in a trusted folder.
        if self.options.is_some() {
            for p in [Provider::OpenCode, Provider::Codex, Provider::Agy] {
                if harness::find(p.name(), None).is_some() {
                    self.fetches
                        .push(catalog::Fetch::harness(p, self.project.clone()));
                }
            }
        }
    }
    pub fn poll_catalog(&mut self) -> bool {
        let mut changed = false;
        let mut i = 0;
        while i < self.fetches.len() {
            let Some(result) = self.fetches[i].poll() else {
                i += 1;
                continue;
            };
            let done = self.fetches.remove(i);
            changed = true;
            if self.mode == Mode::Menu
                && self.menu.kind == menu::Kind::Model
                && let Ok((rows, _)) = result
            {
                match done.harness {
                    Some(p) => {
                        if p == Provider::OpenCode {
                            self.menu.add_direct("opencode", &rows);
                        }
                        self.menu.add_harness(p, rows)
                    }
                    None => {
                        self.menu.add_direct(&done.route, &rows);
                        self.menu.add_models(&done.route, rows)
                    }
                }
            }
        }
        changed | self.poll_one()
    }
    fn poll_one(&mut self) -> bool {
        let Some(fetch) = &mut self.fetch else {
            return false;
        };
        let Some(result) = fetch.poll() else {
            return false;
        };
        let route = fetch.route.clone();
        self.fetch = None;
        if self.mode != Mode::Menu || self.menu.kind != menu::Kind::Catalog {
            return true;
        }
        let current = self
            .gateway
            .as_ref()
            .filter(|g| g.name == route)
            .map(|g| g.model.clone());
        match result {
            Ok((rows, note)) => self
                .menu
                .fill_catalog(&route, rows, &note, current.as_deref()),
            Err(e) => {
                self.menu.items = vec![menu::Item::new(
                    format!("Couldn't list {route} models"),
                    e,
                    Pick::Nothing,
                )];
                self.menu.note = format!("{route} · type a model ID to add it");
            }
        }
        true
    }
    fn open_catalog(&mut self, route: &str, target: Option<usize>) {
        let current = match target {
            Some(i) => self
                .agents
                .agents
                .get(i)
                .filter(|a| a.route.as_deref() == Some(route))
                .and_then(|a| a.model.clone()),
            None => self
                .gateway
                .as_ref()
                .filter(|g| g.name == route)
                .map(|g| g.model.clone()),
        };
        self.menu = Menu::catalog(route, target, current.as_deref());
        self.fetch = Some(catalog::Fetch::start(route));
        self.mode = Mode::Menu;
    }
    fn menu_key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        // Ctrl-D drops a declared gateway model from connections.toml.
        if k.code == Char('d') && k.modifiers == M::CONTROL {
            if let Some(Pick::Model(_, Some(route), Some(m))) =
                self.menu.current().map(|i| i.pick.clone())
            {
                catalog::undeclare(&route, &m)?;
                self.notice = format!("Removed {m} from {route}");
                let target = self.menu.target;
                if self.menu.kind == menu::Kind::Catalog {
                    self.open_catalog(&route, target);
                } else {
                    let fresh = config::load()?;
                    let agent = target.and_then(|i| self.agents.agents.get(i)).cloned();
                    let gateway = match &agent {
                        Some(a) => a.gateway(&fresh),
                        None => self.gateway.clone(),
                    };
                    let current = match &agent {
                        Some(a) => (a.provider(), a.model.clone()),
                        None => (self.route, self.model.clone()),
                    };
                    self.menu = Menu::models(
                        &fresh,
                        (current.0, gateway.as_ref(), current.1.as_deref()),
                        target,
                    );
                    if target.is_none() {
                        self.mark_switches(&fresh, db);
                    }
                }
            }
            return Ok(());
        }
        let pick = match self.menu.key(k) {
            Outcome::Stay => return Ok(()),
            Outcome::Close => {
                self.fetch = None;
                self.mode = self.previous;
                return Ok(());
            }
            Outcome::Choose(pick) => pick,
        };
        let (target, kind, custom) = (self.menu.target, self.menu.kind, self.menu.custom.clone());
        self.mode = self.previous;
        match pick {
            Pick::Action(a) => self.dispatch(a, cfg, db),
            Pick::Model(p, route, model) => {
                let _ = kind;
                if let (Some(r), Some(m)) = (&route, &model)
                    && !cfg
                        .gateways
                        .get(r)
                        .is_some_and(|g| g.declared_models().any(|d| d == m))
                {
                    catalog::declare(r, m)?;
                }
                self.fetch = None;
                self.pick_model(p, route, model, target, cfg, db)
            }
            Pick::Catalog(route) => {
                self.open_catalog(&route, target);
                Ok(())
            }
            Pick::Custom(id) => match custom {
                Some((_, Some(route))) => {
                    catalog::declare(&route, &id)?;
                    self.fetch = None;
                    self.pick_model(Provider::Claude, Some(route), Some(id), target, cfg, db)
                }
                Some((p, None)) => {
                    let p = match target {
                        Some(i) => self.agents.agents.get(i).map_or(p, roster::Agent::provider),
                        None => p,
                    };
                    self.pick_model(p, None, Some(id), target, cfg, db)
                }
                None => Ok(()),
            },
            Pick::Harness(i) => {
                let k = &harness::KNOWN[i];
                let configured = (k.name == "claude")
                    .then_some(cfg.claude.path.as_deref())
                    .flatten();
                match harness::find(k.name, configured) {
                    Some(p) if k.adapter => {
                        self.notice = format!("{} · {} · {}", k.label, harness::short(&p), k.login)
                    }
                    Some(p) => {
                        self.notice = format!(
                            "{} found at {} · koyori can't drive it yet",
                            k.label,
                            harness::short(&p)
                        )
                    }
                    None => self.ask(Ask::Install(i)),
                }
                Ok(())
            }
            Pick::Provider(i) => {
                self.form = menu::Form::new(i);
                self.overlay(Mode::Form);
                Ok(())
            }
            Pick::Mention(name) => {
                self.focus_composer();
                self.load_draft(&format!("@{name} "));
                self.pasted = false;
                self.notice = "Type the task · enter dispatches".into();
                Ok(())
            }
            Pick::Project(path) => {
                self.open = Some(path);
                self.window = Some(Action::Project);
                Ok(())
            }
            Pick::Session(name) => {
                self.switch = Some(name);
                Ok(())
            }
            Pick::NewAgent(h) => {
                self.agents.add(h)?;
                self.mode = Mode::Agents;
                Ok(())
            }
            Pick::Effort(e) => {
                self.set_effort(e, db);
                Ok(())
            }
            Pick::Instructions(text) => self.edit_instructions(text, cfg),
            Pick::Nothing => {
                self.mode = Mode::Menu;
                Ok(())
            }
        }
    }
    fn form_key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        match self.form.key(k)? {
            None => {
                self.form = Default::default();
                self.mode = self.previous;
            }
            Some(false) => (),
            Some(true) => {
                let label = self.form.spec().label;
                // On a validation error keep the form so nothing has to be retyped.
                let (name, model) = self.form.save(&self.state)?;
                self.form = Default::default();
                self.mode = self.previous;
                self.notice = format!("Connected {label} · ctrl+x m to pick it");
                if self.route == Provider::Direct {
                    // Direct reaches the route itself, as ROUTE/MODEL.
                    let fresh = config::load()?;
                    self.select_route(
                        Provider::Direct,
                        None,
                        Some(format!("{name}/{model}")),
                        &fresh,
                        db,
                    )?;
                } else if harness::find("claude", cfg.claude.path.as_deref()).is_some() {
                    let fresh = config::load()?;
                    let g = provider::Gateway::select(&fresh, &name, &model)?;
                    self.select_route(Provider::Claude, Some(g), None, &fresh, db)?;
                }
            }
        }
        Ok(())
    }
    /// What `job` runs in the terminal: the prompt goes to a private file
    /// for the editor first.
    pub fn begin_outside(&mut self, job: Suspend) -> Result<Outside> {
        let dir = || -> Result<PathBuf> {
            Ok(
                PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR")?)
                    .join("koyori"),
            )
        };
        Ok(match job {
            Suspend::Install(i) => Outside::Install(i),
            Suspend::Editor => {
                let path = dir()?.join(format!("{}-{}.md", self.session, engine::id()));
                std::fs::write(&path, self.draft.text())?;
                Outside::Editor(path)
            }
            Suspend::Instructions(edit) => {
                let file =
                    dir()?.join(format!("{}-instructions-{}.md", self.session, engine::id()));
                std::fs::write(&file, &edit.before)?;
                Outside::Instructions { file, edit }
            }
        })
    }
    /// After the terminal came back: `result` is what ran there.
    pub fn end_outside(&mut self, job: Outside, result: Result<String>) -> Result<()> {
        match job {
            Outside::Install(_) => {
                self.notice = result?;
                Ok(())
            }
            Outside::Instructions { file, edit } => {
                let text = std::fs::read_to_string(&file);
                let _ = std::fs::remove_file(&file);
                result?;
                self.notice = edit.finish(&text?)?;
                Ok(())
            }
            Outside::Editor(path) => {
                let text = std::fs::read_to_string(&path);
                let _ = std::fs::remove_file(&path);
                result?;
                let text = text?;
                let text = text.strip_suffix('\n').unwrap_or(&text);
                ensure!(text.len() <= vim::LIMIT, "Edit limit · 64 KiB draft");
                self.focus_composer();
                self.load_draft(text);
                self.pasted = true;
                Ok(())
            }
        }
    }
    pub fn dispatch(&mut self, action: Action, cfg: &config::Config, db: &mut Store) -> Result<()> {
        use Action::*;
        match action {
            NewTab | NextTab | PrevTab | LeftPane | RightPane | Above | Below | Vertical
            | Horizontal | CloseView | Equal | Handoff | PaneLeft | PaneRight | PaneUp
            | PaneDown | Sidebar | ClearInbox | Nuke => self.window = Some(action),
            ToggleDocs | BuildLane | PlanLane | NextLane | PrevLane => {
                let lane = match action {
                    ToggleDocs if self.lane == Lane::Docs => Lane::Build,
                    ToggleDocs => Lane::Docs,
                    BuildLane => Lane::Build,
                    PlanLane => Lane::Plan,
                    _ => self.lane.next(action == PrevLane),
                };
                if lane == Lane::Docs && self.lane != Lane::Docs {
                    self.docs.open();
                }
                self.lane = lane;
                self.save_meta(db)?;
                if matches!(self.mode, Mode::Normal | Mode::Draft) && !self.vim {
                    self.focus_composer();
                }
            }
            Agents => {
                self.agents = agents::Screen::open(cfg);
                self.agents.back = if self.mode == Mode::Agents {
                    Mode::Normal
                } else {
                    self.mode
                };
                self.mode = Mode::Agents;
            }
            Dispatch => {
                self.menu = Menu::dispatch(cfg);
                self.overlay(Mode::Menu)
            }
            Effort => {
                self.menu = Menu::effort(self.effort.as_deref(), self.route);
                self.overlay(Mode::Menu)
            }
            Project => {
                self.menu = Menu::projects(db, &self.project);
                self.overlay(Mode::Menu)
            }
            Sessions => {
                self.menu = Menu::sessions(&db.sessions()?, &self.sessions);
                self.overlay(Mode::Menu)
            }
            Overseers => {
                self.cancel();
                if self.mode != Mode::Overseers {
                    let back = if self.mode == Mode::Draft {
                        Mode::Draft
                    } else {
                        Mode::Normal
                    };
                    self.overseers.open(back);
                    self.mode = Mode::Overseers;
                }
            }
            Instructions => {
                self.menu =
                    Menu::instructions(cfg, &self.project, instructions::Role::of(self.depth));
                self.overlay(Mode::Menu)
            }
            Permissions => {
                if self.skip {
                    self.skip_set = Some(false);
                    self.skip = false;
                    self.save_meta(db)?;
                    self.notice = "Asking before edits and commands again".into();
                } else {
                    self.ask(Ask::Skip)
                }
            }
            Terminal => self.overlay(Mode::Terminal),
            Todos | Inbox | Activity => {
                self.board.open(action);
                self.overlay(Mode::Board)
            }
            Files => {
                self.files.refresh(&self.project)?;
                self.overlay(Mode::Files)
            }
            Worktree | Recover => {
                let plan = db.plan(action == Recover)?;
                self.panel = plan.preview.clone();
                self.offset = 0;
                self.shown = false;
                self.plan = Some(plan);
                self.overlay(Mode::Fork)
            }
            Projects | Diff => {
                ensure!(!db.live(), "busy");
                if action == Projects {
                    self.panel = db.projects()?;
                    self.offset = 0;
                    self.overlay(Mode::Projects)
                } else {
                    self.show_diff(db, 1);
                    self.overlay(Mode::Diff)
                }
            }
            Edit | Redo => {
                ensure!(
                    self.vim,
                    "Vim editing is off · add vim = true to config.toml"
                );
                self.mode = Mode::Draft;
                let result = self.draft.edit_normal();
                if action == Redo && result == Intent::Handled {
                    self.edit('\x12');
                } else {
                    self.handle(result);
                }
            }
            Compose | Append | OpenLine | Newline => {
                self.mode = Mode::Draft;
                if self.draft.mode() != V::Insert {
                    self.draft.edit_normal();
                    self.edit(match action {
                        Append => 'a',
                        OpenLine if !self.draft.text().is_empty() => 'o',
                        _ => 'i',
                    });
                }
                if action == Newline {
                    self.edit('\n');
                }
            }
            Command => self.overlay(Mode::Command),
            Help => self.overlay(Mode::Help),
            Commands => {
                let leader = if self.mode == Mode::Draft {
                    "ctrl+x"
                } else {
                    "space"
                };
                self.menu = Menu::commands(cfg, leader);
                self.overlay(Mode::Menu)
            }
            PickHarness => {
                self.menu = Menu::model(
                    cfg,
                    (self.route, self.gateway.as_ref(), self.model.as_deref()),
                );
                self.mark_switches(cfg, db);
                self.fetch_models(cfg);
                self.overlay(Mode::Menu)
            }
            Connect => {
                self.menu = Menu::connect(cfg);
                self.overlay(Mode::Menu)
            }
            EditPrompt => {
                // Inside Neovim the parent edits the prompt; never nest an editor.
                if self.embedded {
                    return self.parent_edit(db);
                }
                ensure!(
                    matches!(self.mode, Mode::Normal | Mode::Draft),
                    "Prompt only"
                );
                self.suspend = Some(Suspend::Editor);
            }
            Trust => {
                if self.options.is_some() {
                    self.notice = "This folder is trusted".into()
                } else {
                    self.ask_trust(None)
                }
            }
            PageDown => self.scroll_by(false, self.half()),
            PageUp => self.scroll_by(true, self.half()),
            ReviewRequest => {
                let r = self.front().context("no pending approval")?;
                let (target, ask) = (r.id.clone(), r.sheet.is_some());
                self.card = review::Card {
                    target,
                    ..Default::default()
                };
                self.overlay(if ask { Mode::Question } else { Mode::Review })
            }
            Dequeue => {
                ensure!(self.draft.text().is_empty(), "Keep existing draft");
                let text = self.queue.front().context("Empty queue")?;
                self.draft = vim::Vim::new(text).ok().context("Invalid draft")?;
                self.queue.pop_front();
                self.volatile = true;
                self.mode = Mode::Draft;
                self.edit('A');
                self.pasted = true;
            }
            Send => {
                if !self.draft.text().trim().is_empty() {
                    let text = self.draft.text().to_owned();
                    if self.lane == Lane::Docs {
                        self.docs.ask(db, &text)?;
                        self.reset();
                        self.scroll = 0;
                        return Ok(());
                    }
                    if !self.pasted
                        && let Some(jobs) = Self::dispatches(&text)
                    {
                        for (names, task) in &jobs {
                            ensure!(!task.trim().is_empty(), "Add the task after @{}", names[0]);
                            for n in names {
                                match roster::find(cfg, n) {
                                    Some(a) if !a.enabled => {
                                        anyhow::bail!("@{n} is off · /agents turns it on")
                                    }
                                    None if n != "any" => {
                                        anyhow::bail!("No agent @{n} · /agents lists them")
                                    }
                                    _ => (),
                                }
                            }
                        }
                        for (names, task) in jobs {
                            for n in names {
                                self.spawns.push((n, task.clone()));
                            }
                        }
                        self.reset();
                        self.scroll = 0;
                        self.cleared.clear();
                        return Ok(());
                    }
                    if self.run.is_some() {
                        ensure!(self.queue.len() < 8, "queue full");
                        self.queue.push_back(text)
                    } else {
                        if self.route != Provider::Fake {
                            ensure!(self.route.ready(cfg), "{}", unready(self.route));
                            if self.options.is_none() {
                                self.ask_trust(Some(Send));
                                return Ok(());
                            }
                        }
                        let before = db.history().len();
                        let result = self.start(db, &text, cfg);
                        // A checkpoint or adapter may fail after durable acceptance.
                        if db.history().len() != before {
                            self.observed = Default::default();
                            self.reset();
                            self.scroll = 0;
                            self.cleared.clear();
                        }
                        return result;
                    }
                    self.reset();
                    self.scroll = 0
                }
            }
            Interrupt => {
                self.run = None;
                self.cascade = true;
                if db.live() {
                    db.interrupt()?
                }
                if self.job.waiting() {
                    self.job = Job::Stopped;
                    self.save_meta(db)?;
                }
            }
            Quit => {
                // A service window only detaches: the work goes on without it.
                if !host::service()
                    && (db.live()
                        || self.other_running > 0
                        || self.sessions.iter().any(|s| s.1 > 0))
                {
                    self.ask(Ask::Quit)
                } else {
                    self.exit = true
                }
            }
            Top => self.scroll = usize::MAX,
            Bottom => self.scroll = 0,
            Up => self.scroll = self.scroll.saturating_add(1),
            Down => self.scroll = self.scroll.saturating_sub(1),
            Hello | Actions | Status => {
                self.notice = format!(
                    "{} · {} turns · {}",
                    action.name(),
                    db.history().len(),
                    db.thread
                )
            }
        }
        Ok(())
    }
    /// Full Vim editing (Edit/Visual/Operator), only with `vim = true`.
    fn vim_key(&mut self, k: KeyEvent) {
        match k.code {
            Char(c)
                if k.modifiers == M::CONTROL && matches!(c, 'd' | 'u' | 'w' | 'r' | 'j' | 'h') =>
            {
                self.edit((c as u8 & 31) as char)
            }
            Char(c) if (k.modifiers - M::SHIFT).is_empty() && !c.is_control() => self.edit(c),
            _ => self.cancel(),
        }
    }
    /// The prompt: readline/opencode editing keys, Enter sends.
    fn draft_key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        if self.draft.mode() != V::Insert || self.draft.pending() {
            // Keys Normal on the prompt has no use for keep koyori's meaning.
            if self.prompt_normal() {
                let ctrl = k.modifiers.contains(M::CONTROL);
                match k.code {
                    Tab | BackTab if !ctrl => {
                        self.switch_lane(k.code == BackTab, db);
                        return Ok(());
                    }
                    Char('t') if ctrl => {
                        self.cycle_effort(k.modifiers.contains(M::ALT), db);
                        return Ok(());
                    }
                    Char('p') if ctrl => return self.dispatch(Action::Commands, cfg, db),
                    _ => (),
                }
            }
            self.vim_key(k);
            return Ok(());
        }
        let m = k.modifiers;
        let ctrl = m.contains(M::CONTROL);
        let alt = m.contains(M::ALT);
        if let Some(list) = self.completions() {
            let n = list.len();
            let i = self.slash.min(n - 1);
            match k.code {
                Up => self.slash = (i + n - 1) % n,
                Char('p') if ctrl => self.slash = (i + n - 1) % n,
                Down => self.slash = (i + 1) % n,
                Char('n') if ctrl => self.slash = (i + 1) % n,
                Tab => self.load_draft(&format!("/{}", list[i].1)),
                Enter if m.is_empty() => {
                    self.reset();
                    return self.dispatch(list[i].0, cfg, db);
                }
                _ => return self.prompt_key(k, ctrl, alt, cfg, db),
            }
            return Ok(());
        }
        if let Some(list) = self.mentions(cfg) {
            let n = list.len();
            let i = self.mention.min(n - 1);
            match k.code {
                Up => self.mention = (i + n - 1) % n,
                Char('p') if ctrl => self.mention = (i + n - 1) % n,
                Down => self.mention = (i + 1) % n,
                Char('n') if ctrl => self.mention = (i + 1) % n,
                Tab | Enter if (m - M::SHIFT).is_empty() => {
                    self.load_draft(&format!("{} ", list[i].0));
                    self.mention = 0;
                }
                _ => return self.prompt_key(k, ctrl, alt, cfg, db),
            }
            return Ok(());
        }
        self.prompt_key(k, ctrl, alt, cfg, db)
    }
    fn prompt_key(
        &mut self,
        k: KeyEvent,
        ctrl: bool,
        alt: bool,
        cfg: &config::Config,
        db: &mut Store,
    ) -> Result<()> {
        let m = k.modifiers;
        // Inside Vim, Insert keeps Vim's keys: readline moves, Ctrl-T (Vim's
        // indent) and Ctrl-P (Vim's completion) do nothing here.
        if self.vim_profile()
            && match k.code {
                Char(c) => (ctrl && "aebfkdtp".contains(c)) || (alt && "bfd".contains(c)),
                _ => false,
            }
        {
            return Ok(());
        }
        let before = self.draft.text().len();
        let caret = match k.code {
            Enter if m.is_empty() => {
                let text = self.draft.text();
                return if !self.pasted
                    && text.starts_with('/')
                    && !text.contains(char::is_whitespace)
                {
                    let a = lookup(&text[1..])?;
                    self.reset();
                    self.dispatch(a, cfg, db)
                } else {
                    self.dispatch(Action::Send, cfg, db)
                };
            }
            // Shift-, Alt- or Ctrl-Enter, or Ctrl-J where modified Enter collapses.
            Enter => {
                self.edit('\n');
                return Ok(());
            }
            Char('j') if ctrl => {
                self.edit('\n');
                return Ok(());
            }
            Char('p') if ctrl => return self.dispatch(Action::Commands, cfg, db),
            Char('t') if ctrl => {
                self.cycle_effort(alt, db);
                return Ok(());
            }
            Tab | BackTab if !ctrl && !alt => {
                self.switch_lane(k.code == BackTab, db);
                return Ok(());
            }
            Char('r') if ctrl && self.vim => {
                self.edit('\x12');
                return Ok(());
            }
            PageUp | PageDown => {
                self.scroll_by(k.code == PageUp, self.page.max(1));
                return Ok(());
            }
            Char('a') if ctrl => Caret::Home,
            Char('e') if ctrl => Caret::End,
            Char('b') if ctrl => Caret::Left,
            Char('f') if ctrl => Caret::Right,
            Char('k') if ctrl => Caret::EraseSuffix,
            Char('d') if ctrl => Caret::Delete,
            Char('u') if ctrl => Caret::ErasePrefix,
            Char('w') if ctrl => Caret::EraseWord,
            Char('h') if ctrl => Caret::Backspace,
            Char('b') if alt => Caret::WordLeft,
            Char('f') if alt => Caret::WordRight,
            Char('d') if alt => Caret::EraseWordRight,
            Left if ctrl || alt => Caret::WordLeft,
            Right if ctrl || alt => Caret::WordRight,
            Backspace if ctrl || alt => Caret::EraseWord,
            Delete if ctrl || alt => Caret::EraseWordRight,
            Char(c) if (m - M::SHIFT).is_empty() && !c.is_control() => {
                self.edit(c);
                self.slash = 0;
                self.mention = 0;
                self.slash_hidden = None;
                return Ok(());
            }
            Up => Caret::Up,
            Down => Caret::Down,
            Left => Caret::Left,
            Right => Caret::Right,
            Home => Caret::Home,
            End => Caret::End,
            Delete => Caret::Delete,
            Backspace => Caret::Backspace,
            _ => {
                self.cancel();
                return Ok(());
            }
        };
        match self.draft.caret(caret) {
            Intent::HistoryPrev => self.recall(true, db),
            Intent::HistoryNext => self.recall(false, db),
            other => self.handle(other),
        }
        if self.slash_hidden.as_deref() != Some(self.draft.text()) {
            self.slash_hidden = None;
        }
        if self.draft.text().len() != before {
            self.slash = 0;
            // Pasted or recalled text stays literal only while it is there.
            if self.draft.text().is_empty() {
                self.pasted = false;
                self.recall = None;
            }
        }
        Ok(())
    }
    /// Reading mode: a few Vim keys besides the configurable chords.
    fn normal_key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<bool> {
        let ctrl = k.modifiers.contains(M::CONTROL);
        let page = self.page.max(1);
        if self.lane == Lane::Docs && self.docs_nav(k, db)? {
            return Ok(true);
        }
        match k.code {
            Tab | BackTab => self.switch_lane(k.code == BackTab, db),
            Char('d') if ctrl => self.dispatch(Action::PageDown, cfg, db)?,
            Char('u') if ctrl => self.dispatch(Action::PageUp, cfg, db)?,
            Char('f') if ctrl => self.scroll_by(false, page),
            Char('b') if ctrl => self.scroll_by(true, page),
            Char('p') if ctrl => self.dispatch(Action::Commands, cfg, db)?,
            Char('t') if ctrl => self.cycle_effort(k.modifiers.contains(M::ALT), db),
            Char('w' | 'x') if ctrl => {
                self.pending
                    .push_str(if k.code == Char('w') { " w" } else { " " });
                self.since = Some(Instant::now());
            }
            PageDown => self.scroll_by(false, page),
            PageUp => self.scroll_by(true, page),
            Down => self.dispatch(Action::Down, cfg, db)?,
            Up => self.dispatch(Action::Up, cfg, db)?,
            Home => self.dispatch(Action::Top, cfg, db)?,
            End => self.dispatch(Action::Bottom, cfg, db)?,
            Enter if k.modifiers.is_empty() => self.dispatch(Action::Compose, cfg, db)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn show_diff(&mut self, db: &Store, n: u8) {
        self.offset = 0;
        self.scope = n;
        self.panel = db.diff(n).unwrap_or_else(|e| format!("Unavailable: {e}"));
    }
    pub fn key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        use Mode::*;
        if k.kind != KeyEventKind::Press {
            return Ok(());
        }
        self.vim = cfg.vim;
        self.notice.clear();
        // Only a second Ctrl-C in a row quits.
        if !(k.code == Char('c') && k.modifiers.contains(M::CONTROL)) {
            self.quit_armed = None;
        }
        match self.mode {
            Agents => return self.agents_key(k, cfg, db),
            Overseers => return self.overseers_key(k, cfg),
            Terminal => return self.terminal_key(k),
            Files => return self.file_key(k),
            Menu => return self.menu_key(k, cfg, db),
            Form => return self.form_key(k, cfg, db),
            Question => return self.ask_key(k, db),
            _ => (),
        }
        if self.mode == Board {
            if self.board.key(k, db)? {
                self.mode = self.previous;
                if let Some(text) = self.board.reply.take() {
                    ensure!(
                        self.draft.text().is_empty(),
                        "Keep existing draft; empty it first"
                    );
                    self.mode = Mode::Normal;
                    self.notice = format!(
                        "{} draft only; not sent",
                        if text.starts_with("Veto") {
                            "Veto"
                        } else {
                            "Reply"
                        }
                    );
                    self.paste(text);
                    self.volatile = true;
                }
            }
            if let Some(run) = &mut self.run {
                run.refresh(db)?;
            }
            return Ok(());
        }
        let ctrl = k.modifiers.contains(M::CONTROL);
        if ctrl && k.code == Char('c') && matches!(self.mode, Normal | Draft) {
            return self.ctrl_c(cfg, db);
        }
        if k.code == Esc {
            if !self.pending.is_empty() {
                self.cancel()
            } else if self.mode == Draft
                && (self.completions().is_some() || self.mentions(cfg).is_some())
            {
                self.slash_hidden = Some(self.draft.text().to_owned());
            } else if self.mode == Draft
                && self.vim
                && self.draft.mode() == V::Insert
                && !self.draft.pending()
            {
                // Vim editing: Esc leaves Insert for Normal on the prompt; Esc
                // again goes to the transcript.
                let result = self.draft.edit_normal();
                self.handle(result);
            } else if self.mode == Draft && (self.vim || self.draft.pending()) {
                self.edit('\x1b')
            } else if self.mode == Draft {
                self.cancel();
                self.mode = Normal;
            } else if self.mode == Normal && self.lane == Lane::Docs {
                self.docs.close_preview();
            } else if self.mode == Confirm {
                self.after_trust = None;
                self.close_confirm();
            } else if self.mode != Normal {
                self.cancel();
                self.mode = self.previous;
            }
            return Ok(());
        }
        if self.mode == Fork && !matches!(k.code, Char('j' | 'k' | 'G' | 'g') | Up | Down) {
            self.mode = self.previous;
            let plan = self.plan.take().context("no preview")?;
            if self.shown && k.code == Char('y') && k.modifiers.is_empty() {
                let path = db.fork(plan)?;
                self.panel = format!(
                    "Created · open via --project\n{}\n\n{}",
                    path.display(),
                    db.projects()?
                );
                self.offset = 0;
                self.overlay(Projects);
            }
            return Ok(());
        }
        if matches!(self.mode, Diff | Projects | Fork) {
            match k.code {
                Char(c @ '1'..='4') if self.mode == Diff => self.show_diff(db, c as u8 - b'0'),
                Char('j') | Down => self.offset = self.offset.saturating_add(1),
                Char('k') | Up => self.offset = self.offset.saturating_sub(1),
                Char('g') => self.offset = 0,
                Char('G') => self.offset = usize::MAX,
                Char(']') | Enter => {
                    if let Some(i) = self.hunks.iter().find(|i| **i > self.offset) {
                        self.offset = *i
                    }
                }
                Char('[') => {
                    self.offset = self
                        .hunks
                        .iter()
                        .rev()
                        .find(|i| **i < self.offset)
                        .copied()
                        .unwrap_or(0)
                }
                _ => (),
            }
            return Ok(());
        }
        if matches!(self.mode, Review | Decision(_)) {
            return self.modal_key(k, db);
        }
        if self.mode == Confirm {
            match k.code {
                Char('y') if k.modifiers.is_empty() => {
                    self.close_confirm();
                    match self.ask {
                        Ask::Quit => {
                            if db.live() {
                                db.interrupt()?
                            }
                            self.exit = true
                        }
                        Ask::Trust => {
                            harness::trust(&self.state, &self.project.canonicalize()?)?;
                            self.options = Some(cfg.claude.clone());
                            self.notice = "Trusted this folder".into();
                            if let Some(a) = self.after_trust.take() {
                                return self.dispatch(a, cfg, db);
                            }
                        }
                        Ask::Install(i) => self.suspend = Some(Suspend::Install(i)),
                        Ask::Nuke { .. } => self.nuke = true,
                        Ask::Skip => {
                            self.skip_set = Some(true);
                            self.skip = true;
                            self.save_meta(db)?;
                            self.notice = "Skipping permission prompts in this thread".into();
                        }
                    }
                }
                Char('n') => {
                    self.after_trust = None;
                    self.close_confirm()
                }
                _ => (),
            }
            return Ok(());
        }
        if self.mode == Help {
            self.mode = self.previous;
            return Ok(());
        }
        if matches!(self.mode, Command | Search(_)) {
            match k.code {
                Backspace => {
                    self.line.pop();
                }
                Tab if self.mode == Command => {
                    if let Some(name) = ACTIONS
                        .iter()
                        .copied()
                        .chain(menu::COMMANDS.iter().map(|c| c.1))
                        .chain(["discard", "hide", "open "])
                        .find(|x| !x.is_empty() && x.starts_with(&self.line))
                    {
                        self.line = name.to_string()
                    }
                }
                Char('c') if ctrl => self.mode = self.previous,
                Char(c) if !ctrl && self.line.len() < 128 => self.line.push(c),
                Enter if k.modifiers.is_empty() => {
                    let command = self.mode == Command;
                    self.mode = self.previous;
                    if command {
                        if let Some(target) = self.line.strip_prefix("open ") {
                            let (path, line) =
                                target.rsplit_once(':').context("Expected file:line")?;
                            return self.bridge.jump(&self.project, path, line.parse()?);
                        }
                        if self.line == "discard" {
                            db.save_work("", 0)?;
                            self.observed = Default::default();
                            self.reset();
                            self.notice = "Work draft discarded".into();
                            return Ok(());
                        }
                        if self.line == "hide" {
                            return self.bridge.hide();
                        }
                        self.dispatch(lookup(self.line.trim())?, cfg, db)?
                    } else {
                        let result = self.draft.search(&self.line);
                        self.handle(result);
                    }
                }
                _ => (),
            }
            return Ok(());
        }
        // Prompt and reading mode.
        if !self.vim && self.mode == Draft && self.draft.mode() != V::Insert {
            self.focus_composer();
        }
        if self.pending.is_empty() {
            if self.mode == Draft {
                // Inside Vim, Space leads from Normal on the prompt, as a
                // mapleader would; Insert types it, and Ctrl-X is Vim's there.
                if self.vim_profile() {
                    if k.code == Char(' ') && k.modifiers.is_empty() && self.prompt_normal() {
                        self.pending.push(' ');
                        self.since = Some(Instant::now());
                        return Ok(());
                    }
                    return self.draft_key(k, cfg, db);
                }
                if ctrl && k.code == Char('x') && !self.draft.pending() {
                    self.pending.push(' ');
                    self.since = Some(Instant::now());
                    return Ok(());
                }
                // Shift+Space (when the terminal tells it apart) or Space in an
                // empty prompt opens the leader menu, as Space does while reading.
                if k.code == Char(' ')
                    && (k.modifiers == M::SHIFT
                        || (k.modifiers.is_empty() && self.draft.text().is_empty()))
                    && self.draft.mode() == V::Insert
                    && !self.draft.pending()
                {
                    self.pending.push(' ');
                    self.spaced = true;
                    self.since = Some(Instant::now());
                    return Ok(());
                }
                return self.draft_key(k, cfg, db);
            }
            if self.normal_key(k, cfg, db)? {
                return Ok(());
            }
        }
        if k.modifiers
            .intersects(M::ALT | M::SUPER | M::META | M::HYPER)
        {
            self.cancel();
            return Ok(());
        }
        if let Char(c) = k.code
            && !ctrl
        {
            self.pending.push(c)
        } else {
            self.cancel();
            return Ok(());
        }
        let reading = self.mode == Normal || self.prompt_normal();
        if self.embedded && reading && self.pending.starts_with(" s") && !self.bridge.migrated() {
            self.cancel();
            self.notice = "Reserved by parent · use Ctrl-X in the prompt".into();
        } else if self.embedded
            && reading
            && self.bridge.migrated()
            && self.pending.len() > 1
            && " slop".starts_with(&self.pending)
        {
            if self.pending == " slop" {
                self.cancel();
                return self.bridge.hide();
            }
            self.since = Some(Instant::now());
        } else if let Some(a) = cfg.keys.get(&self.pending) {
            self.cancel();
            self.dispatch(*a, cfg, db)?
        } else if cfg.keys.keys().any(|k| k.starts_with(&self.pending)) {
            self.since = Some(Instant::now())
        } else if self.spaced && self.mode == Draft {
            // Not a chord after all: type what was pressed.
            let typed = std::mem::take(&mut self.pending);
            self.cancel();
            for c in typed.chars() {
                self.edit(c);
            }
        } else {
            let lone = self.mode == Normal && self.pending.chars().count() == 1;
            self.cancel();
            self.notice = if lone {
                "i to type · Space opens the menu".into()
            } else {
                "Not bound · Ctrl-P lists commands".into()
            };
        }
        Ok(())
    }
}
