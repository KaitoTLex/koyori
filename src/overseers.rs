//! The overseers board: every project's orchestrator in one place, across
//! every session open in this koyori, as T3 Code's sidebar lists every
//! project. Write to one orchestrator or several at once without moving the
//! window; jump in, review a request, stop one, or open another folder as a
//! new session with its own orchestrator. A project's orchestrator is the
//! first thread the user started in it (#1 in a session's own project); the
//! agents it dispatches are its subagents.
use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicode_width::UnicodeWidthStr;

/// An orchestrator's state, as the board and `koyori overseers` name it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Idle,
    Working,
    /// An approval waits for the user.
    Review,
    /// The agent asked the user a question.
    Question,
    Failed,
    Interrupted,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Review => "needs review",
            Self::Question => "asks a question",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }
    fn color(self) -> usize {
        match self {
            Self::Idle => 4,
            Self::Working => theme::BUILD,
            Self::Review | Self::Question => 10,
            Self::Failed => 8,
            Self::Interrupted => 3,
        }
    }
}
/// A subagent under an orchestrator.
#[derive(Clone, Debug)]
pub struct Child {
    pub thread: String,
    pub tab: usize,
    pub agent: String,
    /// queued, running, done, failed or stopped.
    pub state: &'static str,
    pub approvals: usize,
    pub task: String,
}
/// One project's orchestrator in one session.
#[derive(Clone, Debug)]
pub struct Row {
    pub session: String,
    pub thread: String,
    pub tab: usize,
    pub project: PathBuf,
    /// The session's own project (its thread #1's).
    pub home: bool,
    pub state: State,
    pub harness: Provider,
    pub model: String,
    pub agent: String,
    pub effort: Option<String>,
    pub lane: input::Lane,
    pub trusted: bool,
    /// Why a prompt can't go out: "not installed", "not trusted".
    pub problem: Option<&'static str>,
    pub turns: usize,
    pub turn: Option<String>,
    pub last: Option<String>,
    /// Its latest event, in milliseconds since the epoch.
    pub at: Option<i64>,
    /// While a turn runs: when it started.
    pub started: Option<Instant>,
    /// Typed prompts held for /dequeue, and prompts from here or `action
    /// prompt` that go out by themselves after the running turn.
    pub queued: usize,
    pub waiting: usize,
    pub approvals: usize,
    /// The request the user is asked about, if any.
    pub ask: Option<String>,
    pub children: Vec<Child>,
    /// The latest prompt and the end of its answer.
    pub prompt: String,
    pub answer: String,
    /// Which instructions go ahead of its prompts: "shared + project".
    pub instructions: Option<String>,
}
/// Subagents by state, and how many wait for the user.
#[derive(Clone, Copy, Default, Debug, PartialEq, serde::Serialize)]
pub struct Counts {
    pub running: usize,
    pub queued: usize,
    pub done: usize,
    pub failed: usize,
    pub stopped: usize,
    pub asking: usize,
}
impl Counts {
    /// "2 running · 1 queued · 3 done", what there is.
    fn describe(&self) -> String {
        [
            (self.running, "running"),
            (self.queued, "queued"),
            (self.done, "done"),
            (self.failed, "failed"),
            (self.stopped, "stopped"),
            (self.asking, "need you"),
        ]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect::<Vec<_>>()
        .join(" · ")
    }
}
impl Row {
    fn key(&self) -> (String, String) {
        (self.session.clone(), self.thread.clone())
    }
    pub fn counts(&self) -> Counts {
        let n = |s: &str| self.children.iter().filter(|c| c.state == s).count();
        Counts {
            running: n("running"),
            queued: n("queued"),
            done: n("done"),
            failed: n("failed"),
            stopped: n("stopped"),
            asking: self.children.iter().filter(|c| c.approvals > 0).count(),
        }
    }
    /// Its line in `koyori overseers` and the `overseers` query. Prompts,
    /// answers and tasks only with `content` (remote_prompt).
    pub fn json(&self, content: bool) -> Value {
        let children: Vec<Value> = self
            .children
            .iter()
            .map(|c| {
                let mut v = json!({"thread":c.thread,"tab":c.tab,"agent":c.agent,"state":c.state,"approvals":c.approvals});
                if content {
                    v["task"] = json!(c.task);
                }
                v
            })
            .collect();
        let mut v = json!({
            "session": self.session,
            "thread": self.thread,
            "tab": self.tab,
            "project": self.project,
            "home": self.home,
            "state": self.state,
            "harness": self.harness.name(),
            "model": self.model,
            "agent": self.agent,
            "effort": self.effort,
            "lane": self.lane,
            "trusted": self.trusted,
            "problem": self.problem,
            "turns": self.turns,
            "turn": self.turn,
            "last": self.last,
            "at": self.at,
            "queued": self.queued,
            "waiting": self.waiting,
            "approvals": self.approvals,
            "subagents": self.counts(),
            "children": children,
            "instructions": self.instructions,
        });
        if content {
            v["prompt"] = json!(self.prompt);
            v["answer"] = json!(self.answer);
            v["ask"] = json!(self.ask);
        }
        v
    }
}
/// A session in the database that no window has open: offered to reopen.
#[derive(Clone, Debug)]
pub struct Recent {
    pub session: String,
    pub project: PathBuf,
    pub title: String,
    pub at: i64,
    /// Open in another koyori (a standalone one).
    pub elsewhere: bool,
    /// Its project is in the trusted list.
    pub trusted: bool,
}
/// Where a command goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub session: String,
    /// None: a recent session's orchestrator, once it is open.
    pub thread: Option<String>,
    pub tab: usize,
}
/// What the board asks the host to do (host::Host::oversee).
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Send `text` to each target's orchestrator, after trusting `trust`.
    Prompt {
        targets: Vec<Target>,
        text: String,
        trust: Vec<PathBuf>,
    },
    /// Stop a target's turn and its subagents.
    Interrupt(Target),
    /// Take the window to a target's thread, reviewing its request.
    Go { target: Target, review: bool },
    /// Open a folder as a new session.
    Open(PathBuf),
}
/// The folder picker: a typed path and the folders matching it.
#[derive(Default)]
pub struct Picker {
    pub path: String,
    pub dirs: Vec<String>,
    pub choice: usize,
}
#[derive(Default)]
pub enum Stage {
    #[default]
    List,
    /// Writing in the prompt box.
    Write,
    /// Picking a folder to open as a new session.
    Open(Picker),
    /// Asking to trust these folders before sending there.
    Trust(Vec<PathBuf>),
}
/// One window's board: what it shows (set by the host before each draw),
/// where its cursor is, the marked rows and the prompt being written.
pub struct Board {
    pub rows: Vec<Row>,
    pub recent: Vec<Recent>,
    /// The host refreshes `recent` from the database when set, or when the
    /// number of open sessions differs from `seen`.
    pub stale: bool,
    pub seen: usize,
    pub cursor: usize,
    /// The row under the cursor, kept as rows come and go.
    key: Option<(String, String)>,
    /// A session to put the cursor on once its row shows.
    pub select: Option<String>,
    pub marked: BTreeSet<(String, String)>,
    pub stage: Stage,
    pub draft: vim::Vim,
    pub notice: String,
    pub command: Option<Command>,
    /// Where Esc returns.
    pub back: Mode,
    /// The list's first visible row, as last drawn.
    top: usize,
}
fn fresh() -> vim::Vim {
    let mut v = vim::Vim::default();
    v.key('i');
    v
}
impl Default for Board {
    fn default() -> Self {
        Self {
            rows: vec![],
            recent: vec![],
            stale: true,
            seen: 0,
            cursor: 0,
            key: None,
            select: None,
            marked: BTreeSet::new(),
            stage: Stage::List,
            draft: fresh(),
            notice: String::new(),
            command: None,
            back: Mode::Normal,
            top: 0,
        }
    }
}
/// What the cursor is on.
pub enum Item<'a> {
    Live(&'a Row),
    Recent(&'a Recent),
}
/// `~/x` as `$HOME/x`.
fn expand(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home("HOME", "")
            .map(|h| h.join(rest.trim_start_matches('/')))
            .unwrap_or_default(),
        _ => PathBuf::from(path),
    }
}
impl Picker {
    fn new(start: &Path) -> Self {
        let mut p = Self {
            path: format!("{}/", harness::short(start).trim_end_matches('/')),
            ..Default::default()
        };
        p.scan();
        p
    }
    /// The folders in the typed path's parent whose names start with what
    /// follows its last slash; hidden ones only when asked for.
    fn scan(&mut self) {
        self.choice = 0;
        let (parent, prefix) = match self.path.rfind('/') {
            Some(i) => (&self.path[..=i], &self.path[i + 1..]),
            None => ("./", self.path.as_str()),
        };
        let lower = prefix.to_lowercase();
        let mut dirs: Vec<String> = std::fs::read_dir(expand(parent))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                (!n.starts_with('.') || prefix.starts_with('.'))
                    && n.to_lowercase().starts_with(&lower)
            })
            .filter(|n| expand(&format!("{parent}{n}")).is_dir())
            .take(500)
            .collect();
        dirs.sort_by_key(|n| n.to_lowercase());
        self.dirs = dirs;
    }
    fn parent(&self) -> &str {
        self.path.rfind('/').map_or("", |i| &self.path[..=i])
    }
    /// The highlighted folder, as a path.
    fn chosen(&self) -> Option<String> {
        self.dirs
            .get(self.choice)
            .map(|d| format!("{}{d}/", self.parent()))
    }
}
impl Board {
    /// Opened from `back`: the recent sessions are looked up again.
    pub fn open(&mut self, back: Mode) {
        self.back = back;
        self.stage = Stage::List;
        self.stale = true;
        self.notice.clear();
    }
    /// The orchestrators as they are now; the cursor stays on its row.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        if let Some(name) = &self.select
            && let Some(i) = self.rows.iter().position(|r| &r.session == name)
        {
            self.cursor = i;
            self.select = None;
        } else if let Some(k) = &self.key
            && let Some(i) = self.rows.iter().position(|r| &r.key() == k)
        {
            self.cursor = i;
        }
        let live: BTreeSet<(String, String)> = self.rows.iter().map(Row::key).collect();
        self.marked.retain(|k| live.contains(k));
        self.cursor = self.cursor.min(self.len().saturating_sub(1));
        self.key = self.rows.get(self.cursor).map(Row::key);
    }
    fn len(&self) -> usize {
        self.rows.len() + self.recent.len()
    }
    pub fn item(&self) -> Option<Item<'_>> {
        match self.rows.get(self.cursor) {
            Some(r) => Some(Item::Live(r)),
            None => self
                .recent
                .get(self.cursor - self.rows.len())
                .map(Item::Recent),
        }
    }
    fn go(&mut self, to: usize) {
        self.cursor = to.min(self.len().saturating_sub(1));
        self.key = self.rows.get(self.cursor).map(Row::key);
    }
    /// The orchestrators a prompt goes to: the marked ones, else the one
    /// under the cursor (a recent session's, once opened).
    fn targets(&self) -> Vec<Target> {
        if !self.marked.is_empty() {
            return self
                .rows
                .iter()
                .filter(|r| self.marked.contains(&r.key()))
                .map(|r| Target {
                    session: r.session.clone(),
                    thread: Some(r.thread.clone()),
                    tab: r.tab,
                })
                .collect();
        }
        match self.item() {
            Some(Item::Live(r)) => vec![Target {
                session: r.session.clone(),
                thread: Some(r.thread.clone()),
                tab: r.tab,
            }],
            Some(Item::Recent(r)) if !r.elsewhere => vec![Target {
                session: r.session.clone(),
                thread: None,
                tab: 1,
            }],
            _ => vec![],
        }
    }
    /// "koyori #1", "3 orchestrators".
    fn to(&self) -> String {
        let t = self.targets();
        match t.as_slice() {
            [] => "nobody".into(),
            [one] => format!("{} #{}", one.session, one.tab),
            many => format!("{} orchestrators", many.len()),
        }
    }
    /// For `status`: the stage, the row under the cursor and the marks.
    pub fn status(&self) -> Value {
        let stage = match &self.stage {
            Stage::List => "list",
            Stage::Write => "write",
            Stage::Open(_) => "open",
            Stage::Trust(_) => "trust",
        };
        let selected = match self.item() {
            Some(Item::Live(r)) => Some(format!("{} #{}", r.session, r.tab)),
            Some(Item::Recent(r)) => Some(r.session.clone()),
            None => None,
        };
        json!({
            "stage": stage,
            "selected": selected,
            "rows": self.rows.iter().map(|r| format!("{} #{}", r.session, r.tab)).collect::<Vec<_>>(),
            "recent": self.recent.iter().map(|r| &r.session).collect::<Vec<_>>(),
            "marked": self.marked.iter().map(|k| k.0.clone()).collect::<Vec<_>>(),
            "draft_bytes": self.draft.text().len(),
            "path": match &self.stage { Stage::Open(p) => Some(&p.path), _ => None },
            "notice": self.notice,
        })
    }
    /// Focus left the window or it was resized: questions are asked again.
    pub fn blur(&mut self) {
        if matches!(self.stage, Stage::Trust(_)) {
            self.stage = Stage::Write;
        }
    }
    pub fn paste(&mut self, s: &str) {
        match &mut self.stage {
            Stage::Write => {
                if self.draft.paste(s) == vim::Intent::Limit {
                    self.notice = "Edit limit · 64 KiB".into();
                }
            }
            Stage::Open(p) => {
                p.path
                    .extend(s.chars().filter(|c| !c.is_control()).take(1024));
                p.scan();
            }
            _ => (),
        }
    }
    /// A key while writing: the prompt's editing keys.
    fn write_key(&mut self, k: KeyEvent) {
        use vim::Caret;
        let m = k.modifiers;
        let (ctrl, alt) = (m.contains(M::CONTROL), m.contains(M::ALT));
        // Shift-, Alt- or Ctrl-Enter, or Ctrl-J where modified Enter collapses.
        if (k.code == Enter && !m.is_empty()) || (ctrl && k.code == Char('j')) {
            if self.draft.key('\n') == vim::Intent::Limit {
                self.notice = "Edit limit · 64 KiB".into();
            }
            return;
        }
        let caret = match k.code {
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
            Char(c) if (m - M::SHIFT).is_empty() && !c.is_control() => {
                if self.draft.key(c) == vim::Intent::Limit {
                    self.notice = "Edit limit · 64 KiB".into();
                }
                return;
            }
            Up => Caret::Up,
            Down => Caret::Down,
            Left => Caret::Left,
            Right => Caret::Right,
            Home => Caret::Home,
            End => Caret::End,
            Delete => Caret::Delete,
            Backspace => Caret::Backspace,
            _ => return,
        };
        self.draft.caret(caret);
    }
    /// Send what is written to the targets; folders not trusted yet are
    /// asked about first.
    fn send(&mut self) {
        let text = self.draft.text().to_owned();
        if text.trim().is_empty() {
            self.notice = "Write something first".into();
            return;
        }
        let targets = self.targets();
        if targets.is_empty() {
            self.notice = "No orchestrator here · n opens a folder".into();
            return;
        }
        let mut trust: Vec<PathBuf> = vec![];
        for t in &targets {
            // A recent session's agents run where it was: trusted first.
            if let Some(r) = self
                .recent
                .iter()
                .find(|r| t.thread.is_none() && r.session == t.session && !r.trusted)
                && !trust.contains(&r.project)
            {
                trust.push(r.project.clone());
            }
            let row = self
                .rows
                .iter()
                .find(|r| r.session == t.session && Some(&r.thread) == t.thread.as_ref());
            if let Some(r) = row {
                if r.problem == Some("not installed") {
                    self.notice = format!(
                        "{} #{}: {} isn't installed · o goes there, /model picks another",
                        r.session,
                        r.tab,
                        r.harness.label()
                    );
                    return;
                }
                if r.problem == Some("not trusted") && !trust.contains(&r.project) {
                    trust.push(r.project.clone());
                }
            }
        }
        if !trust.is_empty() && !matches!(self.stage, Stage::Trust(_)) {
            self.stage = Stage::Trust(trust);
            return;
        }
        self.command = Some(Command::Prompt {
            targets,
            text,
            trust,
        });
        self.draft = fresh();
        self.stage = Stage::List;
    }
}
impl App {
    /// The window shows the overseers board, or a menu opened from it.
    pub fn board_shown(&self) -> bool {
        self.mode == Mode::Overseers
            || (self.mode == Mode::Menu && self.previous == Mode::Overseers)
    }
    /// A prompt from the overseers board or `action prompt`, as if typed in
    /// this thread but never a command or a dispatch: it starts a turn when
    /// the thread is idle, else it waits, and goes out by itself once the
    /// running turn completes (`drain`). With a control request's receipt
    /// (session, request ID, canonical request), kept with the turn's start
    /// or the wait. Errors carry a control error code and a message.
    pub fn remote(
        &mut self,
        db: &mut Store,
        cfg: &config::Config,
        text: &str,
        receipt: Option<(&str, &str, &str)>,
    ) -> std::result::Result<Value, (&'static str, String)> {
        if self.route != Provider::Fake {
            if !self.route.ready(cfg) {
                return Err(("unavailable", input::unready(self.route)));
            }
            if self.options.is_none() {
                return Err((
                    "forbidden",
                    format!(
                        "{} isn't trusted yet · trust it from the overseers board or by sending there once",
                        harness::short(&self.project)
                    ),
                ));
            }
        }
        let storage = |e: anyhow::Error| ("storage", e.to_string());
        if self.run.is_some() || db.live() {
            if self.waiting.len() >= 8 {
                return Err(("busy", "8 prompts already wait for this thread".into()));
            }
            self.waiting.push_back(text.to_owned());
            let v = json!({"state":"queued","thread":db.thread,"waiting":self.waiting.len(),"seq":db.seq().map_err(storage)?});
            return match receipt {
                None => Ok(v),
                Some((session, request, canonical)) => {
                    match db.keep(session, request, canonical, &v) {
                        Ok(Some(kept)) => Ok(kept),
                        Ok(None) => {
                            self.waiting.pop_back();
                            Err(("stale", "another request has this ID".into()))
                        }
                        Err(e) => {
                            self.waiting.pop_back();
                            Err(storage(e))
                        }
                    }
                }
            };
        }
        if db.held().unwrap_or(true) {
            return Err((
                "busy",
                "a gate holds this thread · review it in the inbox".into(),
            ));
        }
        match self.begin_turn(db, text, cfg, receipt) {
            Ok(Some(kept)) => Ok(kept),
            Ok(None) => Ok(json!({
                "state": "sent",
                "thread": db.thread,
                "turn": db.history().last().map(|t| &t.id),
                "seq": db.seq().map_err(storage)?,
            })),
            Err(e) => Err(storage(e)),
        }
    }
    /// After a turn: a prompt that waited (`remote`) goes out once the turn
    /// completed. After a failed, interrupted or blocked one, or with a gate
    /// holding the thread, the waiting prompts are held in the queue for
    /// /dequeue instead, as typed ones are. True when something changed.
    pub fn drain(&mut self, db: &mut Store, cfg: &config::Config) -> bool {
        if self.waiting.is_empty() || self.run.is_some() || db.live() {
            return false;
        }
        let last = db.history().last().map(|t| t.state.clone());
        if last.as_deref() == Some("completed") && !db.held().unwrap_or(true) {
            let text = self.waiting.pop_front().unwrap_or_default();
            if let Err(e) = self.start(db, &text, cfg) {
                self.queue.push_front(text);
                self.notice = format!("{e} · the prompt is held · /dequeue");
            }
            return true;
        }
        let n = self.waiting.len();
        while let Some(t) = self.waiting.pop_front() {
            if self.queue.len() < 8 {
                self.queue.push_back(t);
            }
        }
        self.notice = format!(
            "{n} prompt{} sent from elsewhere held after the turn {} · /dequeue",
            if n == 1 { "" } else { "s" },
            last.as_deref().unwrap_or("ended")
        );
        true
    }
    /// The board's keys (see docs/keys.md#overseers-board).
    pub fn overseers_key(&mut self, k: KeyEvent, cfg: &config::Config) -> Result<()> {
        let b = &mut self.overseers;
        b.notice.clear();
        let ctrl = k.modifiers.contains(M::CONTROL);
        match &mut b.stage {
            Stage::Write => {
                match k.code {
                    Esc => b.stage = Stage::List,
                    Char('c') if ctrl => {
                        if b.draft.text().is_empty() {
                            b.stage = Stage::List;
                        } else {
                            b.draft = fresh();
                        }
                    }
                    Enter if k.modifiers.is_empty() => b.send(),
                    _ => b.write_key(k),
                }
                return Ok(());
            }
            Stage::Trust(_) => {
                match k.code {
                    Char('y') => b.send(),
                    Char('n') | Esc => b.stage = Stage::Write,
                    Char('c') if ctrl => b.stage = Stage::Write,
                    _ => (),
                }
                return Ok(());
            }
            Stage::Open(p) => {
                let n = p.dirs.len();
                match k.code {
                    Esc => b.stage = Stage::List,
                    Char('c') if ctrl => b.stage = Stage::List,
                    Up => p.choice = p.choice.saturating_sub(1),
                    Char('p' | 'k') if ctrl => p.choice = p.choice.saturating_sub(1),
                    Down => p.choice = (p.choice + 1).min(n.saturating_sub(1)),
                    Char('n' | 'j') if ctrl => p.choice = (p.choice + 1).min(n.saturating_sub(1)),
                    Tab => {
                        if let Some(c) = p.chosen() {
                            p.path = c;
                            p.scan();
                        }
                    }
                    Backspace => {
                        p.path.pop();
                        p.scan();
                    }
                    Char('u') if ctrl => {
                        p.path.clear();
                        p.scan();
                    }
                    Enter => {
                        let typed = expand(p.path.trim());
                        let path = if typed.is_dir() && (p.path.ends_with('/') || p.dirs.is_empty())
                        {
                            Some(typed)
                        } else if let Some(c) = p.chosen() {
                            Some(expand(&c))
                        } else if typed.is_dir() {
                            Some(typed)
                        } else {
                            None
                        };
                        match path {
                            Some(path) => {
                                b.command = Some(Command::Open(path));
                                b.stage = Stage::List;
                            }
                            None => b.notice = format!("No folder {}", p.path),
                        }
                    }
                    Char(c) if !ctrl && !c.is_control() && p.path.len() < 4096 => {
                        p.path.push(c);
                        p.scan();
                    }
                    _ => (),
                }
                return Ok(());
            }
            Stage::List => (),
        }
        let n = b.len();
        match k.code {
            Esc | Char('q') => {
                self.mode = b.back;
                if self.mode == Mode::Draft {
                    self.focus_composer();
                }
            }
            Char('c') if ctrl => {
                self.mode = b.back;
                if self.mode == Mode::Draft {
                    self.focus_composer();
                }
            }
            Char('j') | Down => b.go(b.cursor + 1),
            Char('n') if ctrl => b.go(b.cursor + 1),
            Char('k') | Up => b.go(b.cursor.saturating_sub(1)),
            Char('p') if ctrl => b.go(b.cursor.saturating_sub(1)),
            Char('g') | Home => b.go(0),
            Char('G') | End => b.go(n.saturating_sub(1)),
            Char(' ') => match b.item() {
                Some(Item::Live(r)) => {
                    let key = r.key();
                    if !b.marked.remove(&key) {
                        b.marked.insert(key);
                    }
                    b.go(b.cursor + 1);
                }
                Some(Item::Recent(_)) => b.notice = "Open it first: o".into(),
                None => (),
            },
            Char('*') => {
                if b.marked.len() == b.rows.len() {
                    b.marked.clear();
                } else {
                    b.marked = b.rows.iter().map(Row::key).collect();
                }
            }
            Enter | Char('i' | 'a') if !ctrl => {
                if b.targets().is_empty() {
                    b.notice = match b.item() {
                        Some(Item::Recent(_)) => "Open in another koyori".into(),
                        _ => "No orchestrator here · n opens a folder".into(),
                    };
                } else {
                    b.stage = Stage::Write;
                }
            }
            Char('o' | 'l') | Right => match b.item() {
                Some(Item::Live(r)) => {
                    b.command = Some(Command::Go {
                        target: Target {
                            session: r.session.clone(),
                            thread: Some(r.thread.clone()),
                            tab: r.tab,
                        },
                        review: false,
                    })
                }
                Some(Item::Recent(r)) if !r.elsewhere => {
                    b.command = Some(Command::Go {
                        target: Target {
                            session: r.session.clone(),
                            thread: None,
                            tab: 1,
                        },
                        review: false,
                    })
                }
                Some(Item::Recent(r)) => {
                    b.notice = format!("{} is open in another koyori", r.session)
                }
                None => (),
            },
            // The orchestrator's request, else the first of its subagents'.
            Char('r') => match b.item() {
                Some(Item::Live(r)) if r.approvals > 0 => {
                    b.command = Some(Command::Go {
                        target: Target {
                            session: r.session.clone(),
                            thread: Some(r.thread.clone()),
                            tab: r.tab,
                        },
                        review: true,
                    })
                }
                Some(Item::Live(r)) => match r.children.iter().find(|c| c.approvals > 0) {
                    Some(c) => {
                        b.command = Some(Command::Go {
                            target: Target {
                                session: r.session.clone(),
                                thread: Some(c.thread.clone()),
                                tab: c.tab,
                            },
                            review: true,
                        })
                    }
                    None => b.notice = "Nothing waits for review".into(),
                },
                _ => b.notice = "Nothing waits for review".into(),
            },
            Char('x') => match b.item() {
                Some(Item::Live(r))
                    if r.started.is_some()
                        || r.waiting > 0
                        || r.children
                            .iter()
                            .any(|c| matches!(c.state, "running" | "queued")) =>
                {
                    b.command = Some(Command::Interrupt(Target {
                        session: r.session.clone(),
                        thread: Some(r.thread.clone()),
                        tab: r.tab,
                    }))
                }
                Some(Item::Live(r)) => b.notice = format!("{} #{} isn't working", r.session, r.tab),
                _ => (),
            },
            Char('n' | '+') => {
                let start = match b.item() {
                    Some(Item::Live(r)) => r.project.parent().map(Path::to_owned),
                    Some(Item::Recent(r)) => r.project.parent().map(Path::to_owned),
                    None => None,
                }
                .or_else(|| home("HOME", "").ok())
                .unwrap_or_else(|| PathBuf::from("/"));
                b.stage = Stage::Open(Picker::new(&start));
            }
            Char('I') => {
                let project = match b.item() {
                    Some(Item::Live(r)) => r.project.clone(),
                    Some(Item::Recent(r)) => r.project.clone(),
                    None => self.project.clone(),
                };
                self.menu =
                    menu::Menu::instructions(cfg, &project, instructions::Role::Orchestrator);
                self.previous = Mode::Overseers;
                self.mode = Mode::Menu;
            }
            _ => (),
        }
        Ok(())
    }
}

use menu::ago;
/// One line of `text`: whitespace collapsed, the start (or with `tail` the
/// end) kept within `n` cells.
pub fn oneline(text: &str, n: usize, tail: bool) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !tail || flat.width() <= n {
        return ui::fit(&flat, n);
    }
    let mut out: Vec<char> = vec![];
    let mut used = 1;
    for c in flat.chars().rev() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + w > n {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out.into_iter().rev().collect()
}
/// The glyph of a row, as the left pane marks threads.
fn glyph(r: &Row) -> (&'static str, usize) {
    match r.state {
        State::Working => (
            r.started.map_or(anim::SPINNER[0], anim::spinner),
            theme::BUILD,
        ),
        State::Review | State::Question => ("⚠", 10),
        State::Failed => ("✗", 8),
        State::Interrupted => ("■", 4),
        State::Idle if r.turns == 0 => ("○", 3),
        State::Idle => ("●", theme::PRIMARY),
    }
}
/// A row's lines at `width` cells, `full` of them when there is room: the
/// orchestrator, its agent and subagents, its latest prompt, then its
/// latest answer (or what it asks).
fn row_lines(
    r: &Row,
    marked: bool,
    width: usize,
    full: usize,
    p: &theme::Palette,
    bg: ratatui::style::Color,
) -> Vec<Line<'static>> {
    let style = |i: usize| Style::default().fg(p[i]).bg(bg);
    let (mark, color) = glyph(r);
    let state = match (r.state, r.started) {
        (State::Working, Some(t)) => format!("{} {}", r.state.label(), ui::clock(t.elapsed())),
        _ => r.state.label().to_owned(),
    };
    let age =
        r.at.filter(|_| r.state != State::Working)
            .map(ago)
            .unwrap_or_default();
    let right = match (&r.problem, age.is_empty()) {
        (Some(problem), _) => format!("{state} · {problem}"),
        (None, true) => state.clone(),
        (None, false) => format!("{state} · {age}"),
    };
    let mut lines = vec![];
    let head = vec![
        Span::styled(
            if marked { "◆ " } else { "  " },
            style(theme::PRIMARY).bold(),
        ),
        Span::styled(format!("{mark} "), style(color)),
        Span::styled(format!("{} #{}", r.session, r.tab), style(5).bold()),
    ];
    let place = format!("  {}", harness::short(&r.project));
    let used = 4 + r.session.width() + 2 + r.tab.to_string().len();
    let room = width.saturating_sub(used + right.width() + 2);
    let mut spans = head;
    if room > 6 {
        spans.push(Span::styled(ui::fit(&place, room), style(4)));
    }
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    spans.push(Span::styled(
        " ".repeat(width.saturating_sub(used + right.width())),
        style(4),
    ));
    let state_color = if r.problem.is_some() {
        10
    } else {
        r.state.color()
    };
    spans.push(Span::styled(right, style(state_color)));
    lines.push(Line::from(spans));
    // Who runs it, and its subagents.
    let mut who = vec![Span::styled("    ", style(4))];
    if !r.agent.is_empty() {
        who.push(Span::styled(
            format!("@{} ", r.agent),
            style(theme::SECONDARY),
        ));
    }
    who.push(Span::styled(r.harness.label(), style(5)));
    who.push(Span::styled(format!(" · {}", r.model), style(4)));
    if let Some(e) = &r.effort {
        who.push(Span::styled(format!(" · {e}"), style(theme::SECONDARY)));
    }
    let mut tail = vec![];
    if r.waiting > 0 {
        tail.push(format!("{} waiting", r.waiting));
    }
    if r.queued > 0 {
        tail.push(format!("{} queued", r.queued));
    }
    let agents = r.counts().describe();
    if !agents.is_empty() {
        tail.push(format!("subagents {agents}"));
    }
    if let Some(i) = &r.instructions {
        tail.push(format!("✎ {i}"));
    }
    let used: usize = who.iter().map(|s| s.content.width()).sum();
    let tail = tail.join(" · ");
    if !tail.is_empty() {
        let room = width.saturating_sub(used + 3);
        if room > 8 {
            who.push(Span::styled(
                format!(" · {}", ui::fit(&tail, room)),
                style(4),
            ));
        } else {
            // Narrow: the subagents win over the model.
            who.truncate(2);
            who.push(Span::styled(
                ui::fit(&tail, width.saturating_sub(6)),
                style(4),
            ));
        }
    }
    lines.push(Line::from(who));
    if full >= 3 {
        let prompt = if r.prompt.is_empty() {
            "no prompt yet".to_owned()
        } else {
            oneline(&r.prompt, width.saturating_sub(6), false)
        };
        lines.push(Line::from(vec![
            Span::styled("    › ", style(theme::PRIMARY)),
            Span::styled(prompt, style(if r.prompt.is_empty() { 3 } else { 5 })),
        ]));
    }
    if full >= 4 {
        lines.push(match &r.ask {
            Some(a) => Line::from(vec![
                Span::styled("    ⚠ ", style(10)),
                Span::styled(oneline(a, width.saturating_sub(6), false), style(10)),
            ]),
            None if !r.answer.is_empty() => Line::from(vec![
                Span::styled("    ‹ ", style(theme::SECONDARY)),
                Span::styled(oneline(&r.answer, width.saturating_sub(6), true), style(4)),
            ]),
            None => Line::from(Span::styled("", style(4))),
        });
    }
    lines
}
/// The board over `area`: a title, the orchestrators as raised panels, the
/// recent sessions, the prompt box and the keys; `notice` is the window's
/// own (an editor's outcome, an error), shown when the board has none.
pub fn draw(
    f: &mut Frame,
    area: Rect,
    b: &mut Board,
    p: &theme::Palette,
    vimish: bool,
    notice: &str,
) {
    let notice = if b.notice.is_empty() {
        notice.to_owned()
    } else {
        b.notice.clone()
    };
    let style = |i: usize| Style::default().fg(p[i]);
    f.render_widget(Block::default().style(style(5).bg(p[0])), area);
    let (w, h) = (area.width, area.height);
    if w < 32 || h < 12 {
        f.render_widget("Resize · esc closes", area);
        return;
    }
    let x = area.x + if w > 128 { (w - 124) / 2 } else { 1 };
    let width = if w > 128 { 124 } else { w - 2 };
    let rect = |y: u16| Rect::new(x, area.y + y, width, 1);
    // Title: what needs a look, at a glance.
    let working = b.rows.iter().filter(|r| r.state == State::Working).count();
    let needs = b
        .rows
        .iter()
        .filter(|r| r.approvals > 0 || r.counts().asking > 0)
        .count();
    let mut title = vec![
        Span::styled("Overseers", style(theme::PRIMARY).bold()),
        Span::styled(
            format!(
                " · {} project{}",
                b.rows.len(),
                if b.rows.len() == 1 { "" } else { "s" }
            ),
            style(4),
        ),
    ];
    if working > 0 {
        title.push(Span::styled(
            format!(" · {working} working"),
            style(theme::BUILD),
        ));
    }
    if needs > 0 {
        title.push(Span::styled(format!(" · {needs} need you"), style(10)));
    }
    f.render_widget(Line::from(title), rect(0));
    let close = ui::hint("esc close", p, None);
    if usize::from(width) > close.width() + 40 {
        f.render_widget(close.right_aligned(), rect(0));
    }
    // The prompt box at the bottom, as the conversation's.
    let pad = if w < 44 { 1 } else { 2 };
    let inner = width - 1 - 2 * pad;
    let text_x = x + 1 + pad;
    let selected = Style::default().fg(p[5]).bg(p[2]).underlined();
    let (draft, row, col) = ui::layout(&b.draft, inner, selected);
    let count = draft
        .len()
        .clamp(1, 4)
        .min(usize::from(h.saturating_sub(14)).max(1));
    b.draft.set_rows(count);
    let first = (row + 1)
        .saturating_sub(count)
        .min(draft.len().saturating_sub(count));
    let gap = u16::from(h >= 24);
    let keys_rows: u16 = if width >= 104 { 1 } else { 2 };
    let box_h = count as u16 + 3 + gap;
    let box_y = h - keys_rows - box_h;
    let writing = matches!(b.stage, Stage::Write | Stage::Trust(_));
    let bar = if writing { p[theme::PRIMARY] } else { p[3] };
    ui::prompt_box(f, Rect::new(x, area.y + box_y, width, box_h), bar, p);
    for (i, line) in draft.into_iter().skip(first).take(count).enumerate() {
        let shown = if b.draft.text().is_empty() {
            let to = b.to();
            Line::styled(
                if writing {
                    format!("Write to {to}… enter sends")
                } else if b.len() == 0 {
                    "n opens a folder as a new session".into()
                } else {
                    format!("enter writes to {to}")
                },
                style(4),
            )
        } else {
            line
        };
        f.render_widget(
            shown,
            Rect::new(text_x, area.y + box_y + 1 + i as u16, inner, 1),
        );
    }
    if writing && matches!(b.stage, Stage::Write) {
        f.set_cursor_position((text_x + col, area.y + box_y + 1 + (row - first) as u16));
    }
    let info = vec![
        Span::styled("To ", style(4)),
        Span::styled(b.to(), style(theme::PRIMARY).bold()),
        Span::styled(
            if b.marked.is_empty() {
                String::new()
            } else {
                format!(" · {} marked", b.marked.len())
            },
            style(4),
        ),
    ];
    f.render_widget(
        Line::from(info),
        Rect::new(text_x, area.y + box_y + count as u16 + 1 + gap, inner, 1),
    );
    // The notice, right above the box.
    let list_end = box_y.saturating_sub(1 + u16::from(!notice.is_empty()));
    if !notice.is_empty() {
        f.render_widget(
            Line::styled(ui::fit(&notice, usize::from(width)), style(10)),
            rect(box_y - 1),
        );
    }
    // The orchestrators, then the recent sessions, the cursor's in view.
    let top = 2u16;
    let room = list_end.saturating_sub(top);
    let tall = usize::from(room) >= b.rows.len() * 5 + 2;
    let full = if tall {
        4
    } else if usize::from(room) >= b.rows.len() * 4 {
        3
    } else {
        2
    };
    let mut items: Vec<(Vec<Line<'static>>, bool, bool)> = vec![];
    for (i, r) in b.rows.iter().enumerate() {
        let on = i == b.cursor;
        let bg = if on { p[2] } else { p[1] };
        let lines = row_lines(
            r,
            b.marked.contains(&r.key()),
            usize::from(width) - 3,
            full,
            p,
            bg,
        );
        items.push((lines, on, true));
    }
    if !b.recent.is_empty() {
        items.push((
            vec![Line::styled(
                "Recent · not open",
                style(theme::SECONDARY).bold(),
            )],
            false,
            false,
        ));
        for (i, r) in b.recent.iter().enumerate() {
            let on = b.rows.len() + i == b.cursor;
            let bg = if on { p[2] } else { p[0] };
            let s = |c: usize| Style::default().fg(p[c]).bg(bg);
            let right = if r.elsewhere {
                "in another koyori".to_owned()
            } else if r.at > 0 {
                ago(r.at)
            } else {
                String::new()
            };
            let name = format!("  {}  ", r.session);
            let place = harness::short(&r.project);
            let rest = usize::from(width).saturating_sub(name.width() + right.width() + 2);
            let place_w = place.width().min(rest / 2);
            let title_w = rest.saturating_sub(place_w + 2);
            let mut spans = vec![
                Span::styled(name, s(5).bold()),
                Span::styled(ui::fit(&place, place_w), s(4)),
                Span::styled("  ", s(4)),
                Span::styled(ui::fit(&r.title, title_w), s(3)),
            ];
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            spans.push(Span::styled(
                " ".repeat(usize::from(width).saturating_sub(used + right.width())),
                s(4),
            ));
            spans.push(Span::styled(right, s(4)));
            items.push((vec![Line::from(spans)], on, false));
        }
    }
    // Scroll: the cursor's item whole in view.
    let heights: Vec<u16> = items
        .iter()
        .map(|(l, _, panel)| l.len() as u16 + u16::from(*panel))
        .collect();
    let at = items.iter().position(|i| i.1).unwrap_or(0);
    b.top = b.top.min(at);
    while b.top < at && heights[b.top..=at].iter().sum::<u16>() > room {
        b.top += 1;
    }
    let mut y = top;
    for ((lines, on, panel), hgt) in items.iter().zip(&heights).skip(b.top) {
        if y + lines.len() as u16 > top + room {
            break;
        }
        if *panel {
            let bg = if *on { p[2] } else { p[1] };
            let rows = lines.len() as u16;
            f.render_widget(
                Block::default().style(Style::default().bg(bg)),
                Rect::new(x, area.y + y, width, rows),
            );
            for i in 0..rows {
                f.render_widget(
                    Span::styled(
                        "┃",
                        Style::default()
                            .fg(p[if *on { theme::PRIMARY } else { 3 }])
                            .bg(bg),
                    ),
                    Rect::new(x, area.y + y + i, 1, 1),
                );
            }
            for (i, l) in lines.iter().enumerate() {
                f.render_widget(
                    l.clone(),
                    Rect::new(x + 2, area.y + y + i as u16, width - 3, 1),
                );
            }
        } else {
            for (i, l) in lines.iter().enumerate() {
                f.render_widget(l.clone(), Rect::new(x, area.y + y + i as u16, width, 1));
            }
        }
        y += hgt;
    }
    if b.len() == 0 {
        f.render_widget(Line::styled("No sessions open", style(4)), rect(top));
    }
    // The keys of the stage, one or two rows.
    let keys: [&str; 2] = match &b.stage {
        Stage::Write if vimish => ["enter send  ctrl+j newline", "esc list  ctrl+c clear"],
        Stage::Write => ["enter send  ctrl+j newline  esc list", "ctrl+c clear"],
        _ if width < 60 => [
            "space mark  enter write  o go  esc close",
            "r review  x stop  n open  I instructions",
        ],
        _ => [
            "j/k move  space mark  enter write  o go  r review",
            "x stop  n open folder  I instructions  esc close",
        ],
    };
    if keys_rows == 1 {
        f.render_widget(
            ui::hint(&format!("{}  {}", keys[0], keys[1]), p, None),
            rect(h - 1),
        );
    } else {
        f.render_widget(ui::hint(keys[0], p, None), rect(h - 2));
        f.render_widget(ui::hint(keys[1], p, None), rect(h - 1));
    }
    match &b.stage {
        Stage::Open(picker) => open_dialog(f, area, picker, &notice, p),
        Stage::Trust(folders) => trust_dialog(f, area, folders, p),
        _ => (),
    }
}
/// The folder picker, as a menu: the typed path, then matching folders.
fn open_dialog(f: &mut Frame, area: Rect, picker: &Picker, notice: &str, p: &theme::Palette) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let rows = picker.dirs.len() as u16;
    let height = (rows + 6).clamp(8, area.height.saturating_sub(4));
    let top = area.height.saturating_sub(height) / 3;
    let inner = ui::dialog(f, area, 84, top, height, style(theme::PRIMARY), style(5));
    f.render_widget(Clear, Rect::new(inner.x, inner.y, inner.width, 1));
    f.render_widget(
        Block::default().style(style(5)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    f.render_widget(
        Line::from(vec![
            Span::styled("Open a folder", style(theme::PRIMARY).bold()),
            Span::styled(" as a new session", style(4)),
        ]),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let note = if notice.is_empty() {
        "type a path · tab completes · enter opens"
    } else {
        notice
    };
    f.render_widget(
        Line::styled(
            ui::fit(note, usize::from(inner.width)),
            style(if notice.is_empty() { 4 } else { 10 }),
        ),
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
    );
    let room = usize::from(inner.width).saturating_sub(3);
    let shown: String = {
        let n = picker.path.chars().count();
        picker.path.chars().skip(n.saturating_sub(room)).collect()
    };
    f.render_widget(
        Line::from(vec![
            Span::styled("> ", style(theme::PRIMARY)),
            Span::styled(shown.clone(), style(5)),
        ]),
        Rect::new(inner.x, inner.y + 2, inner.width, 1),
    );
    f.set_cursor_position((inner.x + 2 + shown.width() as u16, inner.y + 2));
    let first = inner.y + 4;
    let room = usize::from((inner.y + inner.height).saturating_sub(first));
    let skip = (picker.choice + 1).saturating_sub(room);
    if picker.dirs.is_empty() {
        f.render_widget(
            Line::styled("No folders match", style(4)),
            Rect::new(inner.x, first, inner.width, 1),
        );
    }
    for (i, d) in picker.dirs.iter().enumerate().skip(skip).take(room) {
        let on = i == picker.choice;
        let bg = if on { p[2] } else { p[1] };
        let y = first + (i - skip) as u16;
        f.render_widget(
            Block::default().style(Style::default().bg(bg)),
            Rect::new(inner.x - 1, y, inner.width + 2, 1),
        );
        f.render_widget(
            Line::styled(
                ui::fit(&format!("{d}/"), usize::from(inner.width)),
                Style::default()
                    .fg(p[if on { theme::PRIMARY } else { 5 }])
                    .bg(bg)
                    .bold(),
            ),
            Rect::new(inner.x, y, inner.width, 1),
        );
    }
}
/// Before sending to folders not trusted yet.
fn trust_dialog(f: &mut Frame, area: Rect, folders: &[PathBuf], p: &theme::Palette) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let mut body: Vec<String> = folders.iter().map(|f| harness::short(f)).collect();
    body.push(String::new());
    body.push("Agents will run there: they read files, and edit files or run".into());
    body.push("commands when you approve them (or when their own settings allow).".into());
    let height = body.len() as u16 + 6;
    let top = area.height.saturating_sub(height + 4);
    let inner = ui::dialog(
        f,
        area,
        area.width.min(80),
        top,
        height,
        style(10),
        style(5),
    );
    f.render_widget(
        Line::styled(
            if folders.len() == 1 {
                "Trust this folder and send?"
            } else {
                "Trust these folders and send?"
            },
            style(10).bold(),
        ),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    for (i, line) in body.iter().enumerate() {
        f.render_widget(
            Line::styled(ui::fit(line, usize::from(inner.width)), style(5)),
            Rect::new(inner.x, inner.y + 2 + i as u16, inner.width, 1),
        );
    }
    f.render_widget(
        ui::hint("y trust and send  n back", p, Some(p[1])),
        Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    fn row(session: &str, tab: usize, state: State) -> Row {
        Row {
            session: session.into(),
            thread: format!("{session}-{tab}"),
            tab,
            project: format!("/code/{session}").into(),
            home: true,
            state,
            harness: Provider::Fake,
            model: "offline".into(),
            agent: "lead".into(),
            effort: None,
            lane: input::Lane::Build,
            trusted: true,
            problem: None,
            turns: 2,
            turn: Some("t".into()),
            last: Some("completed".into()),
            at: None,
            started: (state == State::Working).then(Instant::now),
            queued: 0,
            waiting: 1,
            approvals: usize::from(state == State::Review),
            ask: (state == State::Review).then(|| "Edit src/main.rs".into()),
            children: vec![
                Child {
                    thread: "c1".into(),
                    tab: 3,
                    agent: "helper".into(),
                    state: "running",
                    approvals: 0,
                    task: "count".into(),
                },
                Child {
                    thread: "c2".into(),
                    tab: 4,
                    agent: "helper".into(),
                    state: "done",
                    approvals: 0,
                    task: "sum".into(),
                },
            ],
            prompt: "fix the flaky test\nthen report".into(),
            answer: "Looked at it.\n\nThe race is in schedule().".into(),
            instructions: Some("shared + project".into()),
        }
    }
    fn key(app: &mut App, code: KeyCode) {
        app.overseers_key(
            KeyEvent::new(code, KeyModifiers::NONE),
            &config::Config::default(),
        )
        .unwrap();
    }
    fn board() -> App {
        let mut app = App {
            mode: Mode::Overseers,
            ..Default::default()
        };
        app.overseers.open(Mode::Draft);
        app.overseers.set_rows(vec![
            row("koyori", 1, State::Idle),
            row("api", 1, State::Working),
            row("web", 2, State::Review),
        ]);
        app.overseers.recent = vec![Recent {
            session: "old".into(),
            project: "/code/old".into(),
            title: "add a README".into(),
            at: 0,
            elsewhere: false,
            trusted: true,
        }];
        app
    }
    #[test]
    fn write_to_one_or_many() {
        let mut app = board();
        // Enter writes to the row under the cursor.
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.overseers.stage, Stage::Write));
        for c in "go on".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        app.overseers_key(
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
            &config::Config::default(),
        )
        .unwrap();
        key(&mut app, KeyCode::Char('x'));
        key(&mut app, KeyCode::Enter);
        let Some(Command::Prompt { targets, text, .. }) = app.overseers.command.take() else {
            panic!("no prompt")
        };
        assert_eq!(text, "go on\nx");
        assert_eq!(targets.len(), 1);
        assert_eq!((targets[0].session.as_str(), targets[0].tab), ("api", 1));
        assert!(
            matches!(app.overseers.stage, Stage::List) && app.overseers.draft.text().is_empty()
        );
        // Space marks; a prompt then goes to every marked row.
        key(&mut app, KeyCode::Char('g'));
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.overseers.marked.len(), 2);
        key(&mut app, KeyCode::Char('i'));
        for c in "status?".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        key(&mut app, KeyCode::Enter);
        let Some(Command::Prompt { targets, .. }) = app.overseers.command.take() else {
            panic!("no prompt")
        };
        let to: Vec<&str> = targets.iter().map(|t| t.session.as_str()).collect();
        assert_eq!(to, ["koyori", "web"]);
        // * marks all, again none.
        key(&mut app, KeyCode::Char('*'));
        assert_eq!(app.overseers.marked.len(), 3);
        key(&mut app, KeyCode::Char('*'));
        assert!(app.overseers.marked.is_empty());
        // The cursor stays on its row as rows come and go.
        app.overseers.go(2);
        let mut rows = app.overseers.rows.clone();
        rows.remove(0);
        app.overseers.set_rows(rows);
        assert_eq!(app.overseers.cursor, 1);
        // Esc goes back to where the board was opened from.
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Draft);
    }
    #[test]
    fn go_review_stop_and_open() {
        let mut app = board();
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char('x'));
        assert!(
            matches!(app.overseers.command.take(), Some(Command::Interrupt(t)) if t.session == "api")
        );
        key(&mut app, KeyCode::Char('r'));
        assert!(
            app.overseers.command.is_none() && app.overseers.notice == "Nothing waits for review"
        );
        // A subagent's request is reviewed in its own thread.
        let mut rows = app.overseers.rows.clone();
        rows[1].children[0].approvals = 1;
        app.overseers.set_rows(rows.clone());
        key(&mut app, KeyCode::Char('r'));
        assert!(
            matches!(app.overseers.command.take(), Some(Command::Go { review: true, target }) if target.thread.as_deref() == Some("c1") && target.tab == 3)
        );
        rows[1].children[0].approvals = 0;
        app.overseers.set_rows(rows);
        key(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char('r'));
        assert!(
            matches!(app.overseers.command.take(), Some(Command::Go { review: true, target }) if target.session == "web")
        );
        key(&mut app, KeyCode::Char('o'));
        assert!(matches!(
            app.overseers.command.take(),
            Some(Command::Go { review: false, .. })
        ));
        // A recent session: o reopens it, Enter writes to its orchestrator.
        key(&mut app, KeyCode::Char('G'));
        key(&mut app, KeyCode::Char('o'));
        assert!(
            matches!(app.overseers.command.take(), Some(Command::Go { target, .. }) if target.session == "old" && target.thread.is_none())
        );
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.overseers.notice, "Open it first: o");
        // n opens the folder picker: a typed path, folders under it.
        let dir = env::temp_dir().join(format!("koyori-board-{}", engine::id()));
        std::fs::create_dir_all(dir.join("alpha")).unwrap();
        std::fs::create_dir_all(dir.join("beta")).unwrap();
        key(&mut app, KeyCode::Char('n'));
        let Stage::Open(picker) = &mut app.overseers.stage else {
            panic!("no picker")
        };
        picker.path = format!("{}/", dir.display());
        picker.scan();
        assert_eq!(picker.dirs, ["alpha", "beta"]);
        key(&mut app, KeyCode::Char('b'));
        key(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.overseers.command.take(),
            Some(Command::Open(dir.join("beta/")))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn untrusted_folders_are_asked_about() {
        let mut app = board();
        let mut rows = app.overseers.rows.clone();
        rows[0].problem = Some("not trusted");
        app.overseers.set_rows(rows);
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Char('h'));
        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.overseers.stage, Stage::Trust(_)) && app.overseers.command.is_none());
        key(&mut app, KeyCode::Char('y'));
        let Some(Command::Prompt { trust, .. }) = app.overseers.command.take() else {
            panic!()
        };
        assert_eq!(trust, [PathBuf::from("/code/koyori")]);
    }
    #[test]
    fn drawn_wide_and_narrow() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = board();
        let p = theme::surfaces(theme::indexed(false, true));
        for (width, wants) in [
            (
                160u16,
                &[
                    "Overseers · 3 projects · 1 working · 1 need you",
                    "koyori #1",
                    "/code/koyori",
                    "@lead Fake · offline",
                    "subagents 1 running · 1 done",
                    "✎ shared + project",
                    "› fix the flaky test then report",
                    "The race is in schedule().",
                    "⚠ Edit src/main.rs",
                    "Recent · not open",
                    "add a README",
                    "enter writes to koyori #1",
                    "space mark",
                ][..],
            ),
            (
                45,
                &[
                    "Overseers · 3 projects",
                    "koyori #1",
                    "api #1",
                    "enter write",
                    "esc close",
                ][..],
            ),
        ] {
            let mut term = Terminal::new(TestBackend::new(width, 40)).unwrap();
            term.draw(|f| draw(f, f.area(), &mut app.overseers, &p, false, ""))
                .unwrap();
            let b = term.backend().buffer();
            let text: String = (0..40u16)
                .map(|y| (0..width).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n")
                .collect();
            for want in wants {
                assert!(text.contains(want), "{want}\n{text}");
            }
        }
    }
    #[test]
    fn listing_hides_content_unless_allowed() {
        let r = row("api", 1, State::Review);
        let plain = r.json(false);
        assert_eq!(plain["state"], "review");
        assert_eq!(plain["subagents"]["running"], 1);
        assert_eq!(plain["subagents"]["done"], 1);
        assert_eq!(plain["subagents"]["failed"], 0);
        assert!(plain.get("prompt").is_none() && plain["children"][0].get("task").is_none());
        let full = r.json(true);
        assert_eq!(full["prompt"], "fix the flaky test\nthen report");
        assert_eq!(full["children"][1]["task"], "sum");
        assert_eq!(oneline("a  b\nc", 10, false), "a b c");
        assert_eq!(oneline("one two three", 6, true), "…three");
    }
}
