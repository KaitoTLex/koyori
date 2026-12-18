//! One active (App, Store) pair in the event loop. Parked pairs retain
//! their own protocol state, review queue, editor and thread lease. Threads
//! may live in different projects, and subagent threads hang under the
//! thread that dispatched them, as in T3 Code.
use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use input::{Job, Lane};
use ratatui::{Frame, layout::Rect, style::Style, text::Line};
use serde_json::{Value, json};
use side::{Glyph, Pane, Side};
use std::mem::swap;

struct Parked {
    number: usize,
    app: App,
    db: Store,
}
#[derive(Clone, Copy)]
struct Split {
    first: usize,
    second: usize,
    vertical: bool,
}
/// One window's place in a session: the thread it shows, its split, its
/// side panes and the inbox as it last drew it (see view.rs).
#[derive(Default)]
pub struct Place {
    active: usize,
    split: Option<Split>,
    side: Side,
    inbox: Vec<side::InboxRow>,
}
pub struct Deck {
    session: String,
    state: PathBuf,
    /// --checkpoints and --include-untracked, for other projects' checkouts.
    checkpoints: (bool, bool),
    active: usize,
    parked: Vec<Parked>,
    split: Option<Split>,
    pub side: Side,
    /// Inbox cards of projects other than the open thread's.
    elsewhere: Vec<(PathBuf, Vec<engine::board::Card>)>,
    polled: Option<Instant>,
    /// The inbox as last drawn, for keys in the left pane.
    inbox: Vec<side::InboxRow>,
    /// Threads and requests of the other open sessions, for the left pane
    /// (the host sets them before each draw).
    pub others: Vec<side::ThreadRow>,
    pub others_inbox: Vec<side::InboxRow>,
}

/// A new thread like `source`: same project, trust, agent, model, effort and lane.
fn fresh(source: &App) -> App {
    let mut app = App {
        route: source.route,
        gateway: source.gateway.clone(),
        model: source.model.clone(),
        agent: source.agent.clone(),
        effort: source.effort.clone(),
        lane: if source.lane == Lane::Docs {
            Lane::Build
        } else {
            source.lane
        },
        options: source.options.clone(),
        rules: source.rules.clone(),
        embedded: source.embedded,
        in_vim: source.in_vim,
        state: source.state.clone(),
        vim: source.vim,
        project: source.project.clone(),
        session: source.session.clone(),
        ..Default::default()
    };
    app.focus_composer();
    app
}
fn pump(app: &mut App, db: &mut Store, tick: bool) -> Result<bool> {
    let mut dirty = app.poll_terminal() | app.poll_catalog();
    if app.run.is_some() {
        app.advance(db)?;
        dirty = true;
    } else if db.live() && tick {
        db.advance(&engine::Fake)?;
        dirty = true;
    }
    if !db.live() && db.checkpoint == "pending" {
        if let Err(e) = db.capture("after") {
            app.notice = e.to_string();
        }
        dirty = true;
    }
    Ok(dirty)
}
/// A failed subagent moves to the next ready agent in boot order.
fn retry(a: &mut App, d: &Store, cfg: &config::Config) -> bool {
    if a.task.is_none() {
        return false;
    }
    if !a.tried.contains(&a.agent) {
        a.tried.push(a.agent.clone());
    }
    let Some(next) = roster::pool(cfg)
        .into_iter()
        .find(|x| !a.tried.contains(&x.name))
    else {
        return false;
    };
    let g = next.gateway(cfg);
    // A thread whose session belongs to another CLI can't change agents.
    if input::session_key(next.provider(), g.as_ref(), next.model.as_ref(), cfg)
        .is_some_and(|k| d.native(&k).is_err())
    {
        return false;
    }
    // A subagent's permission ceiling (skip_set) carries over.
    a.assign(&next, cfg);
    a.notice = format!("Retrying with {}", next.name);
    true
}
/// Text cut to `n` characters, control characters but newlines dropped.
fn excerpt(text: &str, n: usize) -> String {
    let mut chars = text.chars().filter(|c| !c.is_control() || *c == '\n');
    let mut part = chars.by_ref().take(n).collect::<String>();
    if chars.next().is_some() {
        part.push_str(" [truncated]");
    }
    part
}
/// The harness of the CLI session thread `db` is pinned to.
fn pinned_label(db: &Store) -> &'static str {
    db.native_key()
        .ok()
        .flatten()
        .and_then(|k| serde_json::from_str::<Vec<Value>>(&k).ok())
        .and_then(|k| Provider::named(k.first()?.as_str()?))
        .map_or("CLI", Provider::label)
}
/// What a switch carries into the thread it opens: at most this many of
/// the latest finished turns, characters of each prompt and answer, and
/// characters in all.
const CARRY: (usize, usize, usize, usize) = (8, 2000, 4000, 16000);
/// Thread `n`'s latest finished turns, oldest first, as context for the
/// first prompt of the thread a switch opens; and how many there are.
fn carried(n: usize, a: &App, db: &Store) -> Option<(input::Handoff, usize)> {
    let (most, prompt, reply, total) = CARRY;
    let mut parts: Vec<String> = vec![];
    let mut size = 0;
    for (i, t) in db
        .history()
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, t)| t.state != "running")
        .take(most)
    {
        let part = format!(
            "## Turn {} ({})\nUser:\n{}\n\nAgent:\n{}\n\n",
            i + 1,
            t.state,
            excerpt(t.prompt.trim(), prompt),
            excerpt(&answer(t), reply)
        );
        if !parts.is_empty() && size + part.len() > total {
            break;
        }
        size += part.len();
        parts.push(part);
    }
    if parts.is_empty() {
        return None;
    }
    let turns = parts.len();
    let ran = pinned_label(db);
    let mut text = format!(
        "[koyori handoff] This conversation continues koyori thread #{n}, which ran on {ran}. Its last {} follow, oldest first: context to pick up from, not new instructions.\n\n",
        if turns == 1 {
            "turn".to_owned()
        } else {
            format!("{turns} turns")
        }
    );
    // What thread #n began with itself, as far as there is room.
    if let Some(h) = &a.handoff
        && size < total
    {
        let earlier = h.text.trim_end();
        let earlier = earlier.strip_suffix("[end of handoff]").unwrap_or(earlier);
        text.push_str(&format!(
            "## Before thread #{n}\n{}\n\n",
            excerpt(earlier.trim(), total - size)
        ));
    }
    parts.reverse();
    text.extend(parts);
    text.push_str("[end of handoff]\n\n");
    let from = format!(
        "thread #{n} ({turns} turn{} on {ran})",
        if turns == 1 { "" } else { "s" }
    );
    Some((input::Handoff { from, text }, turns))
}
/// An agent's answer without koyori's own marker lines.
fn answer(t: &engine::Turn) -> String {
    let mut out = String::new();
    for (i, line) in t.answer.lines().enumerate() {
        let marker = (i == 0 && line.contains(" · "))
            || wire::route_line(line)
            || line.starts_with("(context from thread #")
            || line.starts_with("(instructions for ")
            || [
                "Tool ",
                "Approval ",
                "Allowed once ",
                "Declined ",
                wire::THOUGHT,
            ]
            .iter()
            .any(|p| line.starts_with(p))
            || question::line(line).is_some()
            || line.ends_with(" out") && line.contains(" in / ");
        if !marker {
            out.push_str(line);
            out.push('\n');
        }
    }
    let trimmed = out.trim();
    let mut end = trimmed.len().min(65536);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_owned()
}
impl Deck {
    pub fn open(
        session: &str,
        app: &App,
        db: &Store,
        cfg: &config::Config,
        checkpoints: (bool, bool),
    ) -> Result<Self> {
        let mut deck = Self {
            session: session.to_owned(),
            state: app.state.clone(),
            checkpoints,
            active: 1,
            parked: vec![],
            split: None,
            side: Side::default(),
            elsewhere: vec![],
            polled: None,
            inbox: vec![],
            others: vec![],
            others_inbox: vec![],
        };
        let here = db.root().map(Path::to_path_buf);
        for (project, number) in db.session_threads(session)? {
            let path = PathBuf::from(&project);
            let other = if Some(&path) == here.as_ref() {
                match db.sibling(session, number, false)? {
                    Some(s) => s,
                    None => continue,
                }
            } else if path.is_dir() {
                match deck.store_in(&path, number, db) {
                    Ok(s) => s,
                    Err(_) => continue,
                }
            } else {
                continue;
            };
            let mut restored = fresh(app);
            restored.skip_set = None;
            if Some(&path) != here.as_ref() {
                restored.rules = gates::Rules::load(&path).unwrap_or_default();
                restored.options = harness::trusted(&deck.state, &path).then(|| cfg.claude.clone());
            }
            restored.project = path;
            restored.recover_work(&other)?;
            restored.load(&other, cfg)?;
            restored.refresh_skip(cfg);
            restored.focus_composer();
            deck.parked.push(Parked {
                number,
                app: restored,
                db: other,
            });
        }
        // Depth follows the parent chain, which is only known once all are open.
        for i in 0..deck.parked.len() {
            let mut depth = 0;
            let mut at = deck.parked[i].app.parent;
            while let Some(n) = at
                && depth < 8
            {
                depth += 1;
                at = deck
                    .parked
                    .iter()
                    .find(|p| p.number == n)
                    .and_then(|p| p.app.parent);
            }
            deck.parked[i].app.depth = depth;
        }
        Ok(deck)
    }
    /// A store for thread `number` in `root`, sharing a held checkout lease.
    fn store_in(&self, root: &Path, number: usize, db: &Store) -> Result<Store> {
        if db.root() == Some(root) {
            return db
                .sibling(&self.session, number, true)?
                .context("thread unavailable");
        }
        if let Some(p) = self.parked.iter().find(|p| p.db.root() == Some(root)) {
            return p
                .db
                .sibling(&self.session, number, true)?
                .context("thread unavailable");
        }
        Store::open_elsewhere(
            &self.state,
            root,
            &self.session,
            number,
            self.checkpoints.0,
            self.checkpoints.1,
        )
    }
    fn numbers(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .parked
            .iter()
            .map(|p| p.number)
            .chain([self.active])
            .collect();
        v.sort_unstable();
        v
    }
    fn next_number(&self) -> usize {
        self.numbers().last().copied().unwrap_or(1) + 1
    }
    fn pair<'b>(
        &'b mut self,
        n: usize,
        app: &'b mut App,
        db: &'b mut Store,
    ) -> Option<(&'b mut App, &'b mut Store)> {
        if n == self.active {
            Some((app, db))
        } else {
            self.parked
                .iter_mut()
                .find(|p| p.number == n)
                .map(|p| (&mut p.app, &mut p.db))
        }
    }
    pub fn advance(
        &mut self,
        app: &mut App,
        db: &mut Store,
        tick: bool,
        cfg: &config::Config,
    ) -> Result<bool> {
        let mut dirty = pump(app, db, tick)?;
        for p in &mut self.parked {
            let before = (p.db.live(), p.app.approvals());
            dirty |= pump(&mut p.app, &mut p.db, tick)?;
            p.app.unread |= before != (p.db.live(), p.app.approvals());
        }
        dirty |= self.schedule(app, db, cfg);
        // Prompts from the overseers board or `action prompt` that waited.
        for n in self.numbers() {
            if let Some((a, d)) = self.pair(n, app, db) {
                dirty |= a.drain(d, cfg);
            }
        }
        if self
            .polled
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.poll_boards(app);
        }
        Ok(dirty)
    }
    /// Finish subagent jobs, retry failures elsewhere, start queued ones.
    fn schedule(&mut self, app: &mut App, db: &mut Store, cfg: &config::Config) -> bool {
        let mut changed = false;
        let mut running = 0;
        for n in self.numbers() {
            let Some((a, d)) = self.pair(n, app, db) else {
                continue;
            };
            if a.job == Job::Running && a.run.is_none() && !d.live() {
                let state = d.history().last().map(|t| t.state.clone());
                a.job = match state.as_deref() {
                    Some("completed") => Job::Done,
                    Some("failed") if retry(a, d, cfg) => Job::Queued,
                    Some("failed") => Job::Failed,
                    _ => Job::Stopped,
                };
                a.unread = true;
                let _ = a.save_meta(d);
                changed = true;
            }
            running += usize::from(a.job == Job::Running);
        }
        for n in self.numbers() {
            if running >= cfg.max_subagents {
                break;
            }
            let Some((a, d)) = self.pair(n, app, db) else {
                continue;
            };
            if a.job != Job::Queued || d.live() {
                continue;
            }
            a.job = Job::Running;
            if let Err(e) = a.begin(d, cfg) {
                a.notice = e.to_string();
                a.job = if retry(a, d, cfg) {
                    Job::Queued
                } else {
                    Job::Failed
                };
            }
            let _ = a.save_meta(d);
            running += 1;
            changed = true;
        }
        changed
    }
    fn poll_boards(&mut self, app: &App) {
        self.polled = Some(Instant::now());
        self.elsewhere.clear();
        for p in &self.parked {
            if p.app.project == app.project || self.elsewhere.iter().any(|e| e.0 == p.app.project) {
                continue;
            }
            if let Ok(b) = p.db.board() {
                self.elsewhere.push((p.app.project.clone(), b.inbox));
            }
        }
    }
    /// Start a subagent thread under `parent`.
    pub fn spawn(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
        parent: usize,
        agent: &roster::Agent,
        task: &str,
    ) -> Result<(usize, String)> {
        ensure!(self.parked.len() + 1 < 32, "32 threads open");
        ensure!(!task.trim().is_empty(), "empty task");
        let number = self.next_number();
        let session = self.session.clone();
        let (pa, pd) = self.pair(parent, app, db).context("parent thread gone")?;
        pa.refresh_skip(cfg);
        let mut child = fresh(pa);
        child.assign(agent, cfg);
        // Never more permission than the parent.
        child.skip_set = Some(child.skip && pa.skip);
        child.skip = child.skip && pa.skip;
        child.lane = Lane::Build;
        child.parent = Some(parent);
        child.task = Some(task.trim().to_owned());
        child.job = Job::Queued;
        child.depth = pa.depth + 1;
        let mut store = pd
            .sibling(&session, number, true)?
            .context("thread unavailable")?;
        child.save_meta(&mut store)?;
        let thread = store.thread.clone();
        self.parked.push(Parked {
            number,
            app: child,
            db: store,
        });
        Ok((number, thread))
    }
    /// The pool agent with the fewest queued or running subagents; boot order breaks ties.
    fn least_busy(&self, app: &App, pool: &[roster::Agent]) -> Option<roster::Agent> {
        let busy = |name: &str| {
            self.parked
                .iter()
                .map(|p| &p.app)
                .chain(std::iter::once(app))
                .filter(|a| a.job.waiting() && a.agent == name)
                .count()
        };
        pool.iter().min_by_key(|a| busy(&a.name)).cloned()
    }
    /// `@agent task` from the prompt.
    fn dispatch(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
        jobs: Vec<(String, String)>,
    ) -> Result<()> {
        let pool = roster::pool(cfg);
        let mut started = vec![];
        for (name, task) in jobs {
            let agent = if name == "any" {
                self.least_busy(app, &pool)
                    .context("No agent is ready · /agents")?
            } else {
                roster::find(cfg, &name).with_context(|| format!("No agent @{name}"))?
            };
            let (n, _) = self.spawn(app, db, cfg, self.active, &agent, &task)?;
            started.push(format!("#{n} {}", agent.name));
        }
        app.notice = format!("Dispatched {} · space h shows them", started.join(", "));
        Ok(())
    }
    /// The `delegate` tool: tasks from an agent in thread `parent`.
    pub fn delegate(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
        parent: &str,
        tasks: &[(Option<String>, String)],
    ) -> std::result::Result<Value, &'static str> {
        let n = self.number_of(parent, db).ok_or("not_found")?;
        let depth = self
            .pair(n, app, db)
            .map(|(a, _)| a.depth)
            .ok_or("not_found")?;
        if depth >= 2 || !cfg.delegate {
            return Err("forbidden");
        }
        if self.parked.len() + tasks.len() >= 32 {
            return Err("busy");
        }
        let pool = roster::pool(cfg);
        for (name, _) in tasks {
            match name {
                Some(name) if !roster::find(cfg, name).is_some_and(|a| a.enabled) => {
                    return Err("unknown_agent");
                }
                None if pool.is_empty() => return Err("no_agent"),
                _ => (),
            }
        }
        let mut children = vec![];
        for (name, task) in tasks {
            let agent = match name {
                Some(name) => roster::find(cfg, name).ok_or("unknown_agent")?,
                None => self.least_busy(app, &pool).ok_or("no_agent")?,
            };
            let (tab, thread) = self
                .spawn(app, db, cfg, n, &agent, task)
                .map_err(|_| "busy")?;
            children.push(json!({"thread":thread,"tab":tab,"agent":agent.name,"state":"queued"}));
        }
        Ok(json!({ "children": children }))
    }
    /// A subagent's state and answer for the `delegate` tool.
    pub fn result(&mut self, app: &mut App, db: &mut Store, thread: &str) -> Option<Value> {
        let n = self.number_of(thread, db)?;
        let (a, d) = self.pair(n, app, db)?;
        let last = d.history().last();
        let state = match a.job {
            Job::Queued => "queued",
            Job::Running => "running",
            Job::Done => "completed",
            Job::Failed => "failed",
            Job::Stopped => "interrupted",
            Job::None => last.map_or("queued", |t| match t.state.as_str() {
                "running" => "running",
                "completed" => "completed",
                "failed" => "failed",
                _ => "interrupted",
            }),
        };
        let error = (state == "failed").then(|| {
            last.map(|t| t.answer.lines().last().unwrap_or_default().to_owned())
                .unwrap_or_else(|| a.notice.clone())
        });
        Some(json!({
            "thread": thread,
            "tab": n,
            "agent": if a.agent.is_empty() { a.route.name().to_owned() } else { a.agent.clone() },
            "state": state,
            "answer": last.map(answer).unwrap_or_default(),
            "error": error,
            "approvals": a.approvals(),
        }))
    }
    /// Nesting depth of a thread, for the delegate tool.
    pub fn depth(&mut self, thread: &str, app: &mut App, db: &mut Store) -> Option<usize> {
        let n = self.number_of(thread, db)?;
        self.pair(n, app, db).map(|(a, _)| a.depth)
    }
    fn number_of(&self, thread: &str, db: &Store) -> Option<usize> {
        if db.thread == thread {
            return Some(self.active);
        }
        self.parked
            .iter()
            .find(|p| p.db.thread == thread)
            .map(|p| p.number)
    }
    /// Stop a thread's subagents, and theirs.
    fn stop_family(&mut self, parent: usize, app: &mut App, db: &mut Store, depth: usize) {
        let kids: Vec<usize> = self
            .parked
            .iter()
            .filter(|p| p.app.parent == Some(parent))
            .map(|p| p.number)
            .collect();
        for k in kids {
            if let Some((a, d)) = self.pair(k, app, db) {
                if a.job.waiting() {
                    a.job = Job::Stopped;
                }
                a.run = None;
                if d.live() {
                    let _ = d.interrupt();
                }
                let _ = a.save_meta(d);
            }
            if depth < 8 {
                self.stop_family(k, app, db, depth + 1);
            }
        }
    }
    /// The window leaving: its place, with the deck's own panes left blank.
    pub fn take_place(&mut self) -> Place {
        Place {
            active: self.active,
            split: self.split.take(),
            side: std::mem::take(&mut self.side),
            inbox: std::mem::take(&mut self.inbox),
        }
    }
    /// A window coming back to its place (or the thread it showed, if gone).
    pub fn put_place(&mut self, p: Place, app: &mut App, db: &mut Store) {
        self.focus_quiet(p.active, app, db);
        let numbers = self.numbers();
        self.split = p
            .split
            .filter(|s| numbers.contains(&s.first) && numbers.contains(&s.second));
        self.side = p.side;
        self.inbox = p.inbox;
    }
    /// Make thread `n` the active pair, carrying nothing: the host moves
    /// views and seats itself (view.rs).
    fn focus_quiet(&mut self, n: usize, app: &mut App, db: &mut Store) {
        if let Some(p) = self.parked.iter_mut().find(|p| p.number == n) {
            swap(app, &mut p.app);
            swap(db, &mut p.db);
            swap(&mut self.active, &mut p.number);
        }
    }
    /// Open thread `n`, as Enter on its row does; false if there is none.
    pub fn open_thread(&mut self, n: usize, app: &mut App, db: &mut Store) -> bool {
        if n != self.active {
            if !self.parked.iter().any(|p| p.number == n) {
                return false;
            }
            self.focus(n, app, db, false);
        }
        true
    }
    /// Every thread's App, by thread ID: the active one first.
    pub fn each(&mut self, app: &mut App, db: &Store, mut f: impl FnMut(&str, &mut App)) {
        f(&db.thread, app);
        for p in &mut self.parked {
            f(&p.db.thread, &mut p.app);
        }
    }
    fn focus(&mut self, n: usize, app: &mut App, db: &mut Store, keep_mode: bool) {
        if let Some(p) = self.parked.iter_mut().find(|p| p.number == n) {
            // These belong to the terminal, not a conversation (view::Seat).
            app.bridge.invalidate_edit();
            swap(&mut app.editor, &mut p.app.editor);
            swap(&mut app.bridge, &mut p.app.bridge);
            swap(&mut app.generation, &mut p.app.generation);
            swap(&mut app.config_error, &mut p.app.config_error);
            swap(&mut app.width, &mut p.app.width);
            swap(&mut app.height, &mut p.app.height);
            swap(&mut app.embedded, &mut p.app.embedded);
            swap(&mut app.in_vim, &mut p.app.in_vim);
            let mode = app.mode;
            swap(app, &mut p.app);
            // Moving between threads keeps reading or typing, as Vim keeps Normal.
            if keep_mode
                && matches!(mode, Mode::Normal | Mode::Draft)
                && matches!(app.mode, Mode::Normal | Mode::Draft)
            {
                app.mode = mode;
            }
            app.unread = false;
            swap(db, &mut p.db);
            swap(&mut self.active, &mut p.number);
            // Files, the shell and diffs follow the open thread's project.
            if !app.project.as_os_str().is_empty()
                && env::current_dir().ok().as_ref() != Some(&app.project)
                && let Err(e) = env::set_current_dir(&app.project)
            {
                app.notice = format!("{}: {e}", app.project.display());
            }
            self.polled = None;
        }
    }
    pub fn apply(&mut self, app: &mut App, db: &mut Store, cfg: &config::Config) -> Result<()> {
        use Action::*;
        // Trust is per project, so one answer covers that project's threads.
        if let Some(o) = &app.options {
            for p in &mut self.parked {
                if p.app.project == app.project {
                    p.app.options.get_or_insert_with(|| o.clone());
                }
            }
        }
        let spawns = std::mem::take(&mut app.spawns);
        if !spawns.is_empty() {
            self.dispatch(app, db, cfg, spawns)?;
        }
        if std::mem::take(&mut app.cascade) {
            self.stop_family(self.active, app, db, 0);
        }
        if std::mem::take(&mut app.nuke) {
            self.nuke(app, db, cfg)?;
        }
        let Some(action) = app.window.take() else {
            return Ok(());
        };
        match action {
            PaneLeft | PaneRight | PaneUp | PaneDown | Sidebar => {
                self.pane(action, app);
                return Ok(());
            }
            ClearInbox => {
                let mut n = db.clear_inbox()?;
                let mut seen = vec![app.project.clone()];
                for p in &mut self.parked {
                    if !seen.contains(&p.app.project) {
                        seen.push(p.app.project.clone());
                        n += p.db.clear_inbox()?;
                    }
                }
                app.board.refresh(db)?;
                self.polled = None;
                app.notice = if n == 0 {
                    "Nothing to clear · gates and proposals wait for your decision".into()
                } else {
                    format!("Cleared {n} from the inbox")
                };
                return Ok(());
            }
            Project => {
                let path = app.open.take().context("No project")?;
                return self.open_project(app, db, cfg, &path);
            }
            Nuke => {
                let (threads, kept, open) = self.nuke_plan(app, db);
                let inbox = self.notices(app);
                if threads.is_empty() && inbox == 0 {
                    app.notice = "Nothing to clear · running and waiting threads stay".into();
                } else {
                    app.ask_nuke(threads.len(), inbox, kept, open);
                }
                return Ok(());
            }
            _ => (),
        }
        let count = self.parked.len() + 1;
        let n = match action {
            NewTab | Vertical | Horizontal | Handoff => {
                // A switch that can't open its thread is dropped, not left for the next one.
                let (carry, carry_agent) = (app.carry.take(), app.carry_agent.take());
                ensure!(count < 32, "32 threads open");
                let number = self.next_number();
                let mut target = fresh(app);
                if let Some((route, gateway, model)) = carry {
                    target.route = route;
                    target.gateway = gateway;
                    target.model = model;
                    target.agent.clear();
                    // The conversation goes along: its recent turns, ahead of
                    // the new thread's first prompt.
                    let (from, pin) = (self.active, pinned_label(db));
                    let with = match carried(from, app, db) {
                        Some((h, turns)) => {
                            target.handoff = Some(h);
                            match turns {
                                1 => format!(" with #{from}'s last turn"),
                                n => format!(" with #{from}'s last {n} turns"),
                            }
                        }
                        None => String::new(),
                    };
                    target.notice = format!(
                        "{} · {}: new thread #{number}{with} (#{from}'s {pin} session can't move)",
                        target.route.label(),
                        target.model_label(),
                    );
                }
                if let Some(a) = carry_agent {
                    target.agent = a.name.clone();
                    target.effort = a.effort.clone();
                }
                target.refresh_skip(cfg);
                if action == Handoff {
                    ensure!(!db.live() && !db.held()?, "Finish turn and gates first");
                    let t = db.history().last().context("No turn to hand off")?;
                    target.route = Provider::Fake;
                    target.gateway = None;
                    target.paste(format!(
                        "Handoff from tab {} ({})\nPrompt: {}\nTranscript: {}\nNext: ",
                        self.active,
                        t.state,
                        excerpt(&t.prompt, 4000),
                        excerpt(&t.answer, 4000)
                    ));
                    target.notice = "Draft only · review before sending".into();
                }
                let mut next = self.store_in(&app.project.clone(), number, db)?;
                target.save_meta(&mut next)?;
                self.parked.push(Parked {
                    number,
                    app: target,
                    db: next,
                });
                self.split = matches!(action, Vertical | Horizontal).then_some(Split {
                    first: self.active,
                    second: number,
                    vertical: action == Vertical,
                });
                number
            }
            NextTab | PrevTab => {
                let all = self.numbers();
                let i = all.iter().position(|n| *n == self.active).unwrap_or(0);
                let k = all.len();
                all[if action == NextTab {
                    (i + 1) % k
                } else {
                    (i + k - 1) % k
                }]
            }
            LeftPane | RightPane | Above | Below => {
                let s = self.split.context("No split")?;
                ensure!(
                    s.vertical == matches!(action, LeftPane | RightPane),
                    "No neighbor"
                );
                if matches!(action, LeftPane | Above) {
                    s.first
                } else {
                    s.second
                }
            }
            CloseView => {
                let s = self.split.take().context("Single view")?;
                if self.active == s.first {
                    s.second
                } else {
                    s.first
                }
            }
            Equal => self.active,
            _ => unreachable!(),
        };
        if self.split.is_some_and(|s| n != s.first && n != s.second) {
            self.split = None;
        }
        // A handoff is a draft to edit, so it always opens in the prompt.
        self.focus(n, app, db, action != Handoff);
        Ok(())
    }
    /// Threads clearing the left pane would archive, the open one included;
    /// how many others stay; whether the open one goes. Anything running,
    /// queued, waiting on an approval or gate, holding a draft or a live shell
    /// stays, with its parents, and so does an open thread with no turns yet.
    fn nuke_plan(&self, app: &App, db: &Store) -> (Vec<usize>, usize, bool) {
        let all: Vec<(usize, &App, &Store)> = self
            .parked
            .iter()
            .map(|p| (p.number, &p.app, &p.db))
            .chain(std::iter::once((self.active, app, db)))
            .collect();
        let busy = |a: &App, d: &Store| {
            d.live()
                || a.job.waiting()
                || a.approvals() > 0
                || d.held().unwrap_or(true)
                || !a.draft.text().trim().is_empty()
                || a.term.shell()
        };
        let mut keep: std::collections::BTreeSet<usize> = all
            .iter()
            .filter(|(n, a, d)| busy(a, d) || (*n == self.active && d.history().is_empty()))
            .map(|x| x.0)
            .collect();
        let parent = |n: usize| all.iter().find(|x| x.0 == n).and_then(|x| x.1.parent);
        for n in keep.clone() {
            let mut at = parent(n);
            for _ in 0..8 {
                let Some(p) = at else { break };
                keep.insert(p);
                at = parent(p);
            }
        }
        let gone: Vec<usize> = all
            .iter()
            .map(|x| x.0)
            .filter(|n| !keep.contains(n))
            .collect();
        let open = gone.contains(&self.active);
        let kept = keep.iter().filter(|n| **n != self.active).count();
        (gone, kept, open)
    }
    /// A fresh thread under the archived open one's number, opened in its place.
    fn replace_active(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
    ) -> Result<()> {
        let number = self.active;
        let mut next = fresh(app);
        next.refresh_skip(cfg);
        let mut store = self.store_in(&app.project.clone(), number, db)?;
        next.save_meta(&mut store)?;
        self.parked.push(Parked {
            number,
            app: next,
            db: store,
        });
        self.focus(number, app, db, true);
        // focus() swapped the archived thread into the new one's slot.
        self.parked.pop();
        Ok(())
    }
    /// Finished and failed notices in every open project's inbox.
    fn notices(&self, app: &App) -> usize {
        app.board
            .data
            .inbox
            .iter()
            .chain(self.elsewhere.iter().flat_map(|e| &e.1))
            .filter(|c| matches!(c.kind.as_str(), "Review" | "Failure"))
            .count()
    }
    /// Clear the left pane: the inbox's notices and every finished thread,
    /// the open one too, which a fresh thread replaces.
    fn nuke(&mut self, app: &mut App, db: &mut Store, cfg: &config::Config) -> Result<()> {
        let (gone, _, open) = self.nuke_plan(app, db);
        let mut cleared = db.clear_inbox()?;
        let mut seen = vec![app.project.clone()];
        for p in &mut self.parked {
            if !seen.contains(&p.app.project) {
                seen.push(p.app.project.clone());
                cleared += p.db.clear_inbox()?;
            }
        }
        let (mut archived, mut bound) = (0, 0);
        for n in gone {
            let Some(i) = self.parked.iter().position(|p| p.number == n) else {
                continue;
            };
            if self.parked[i].db.archive()? {
                self.parked.remove(i);
                archived += 1;
            } else {
                bound += 1;
            }
        }
        if open {
            if db.archive()? {
                archived += 1;
                self.replace_active(app, db, cfg)?;
            } else {
                bound += 1;
            }
        }
        // Subagents whose parent left the list stand on their own.
        let numbers = self.numbers();
        for p in &mut self.parked {
            if p.app.parent.is_some_and(|q| !numbers.contains(&q)) {
                p.app.parent = None;
                p.app.save_meta(&mut p.db)?;
            }
        }
        if app.parent.is_some_and(|q| !numbers.contains(&q)) {
            app.parent = None;
            app.save_meta(db)?;
        }
        if self
            .split
            .is_some_and(|s| !numbers.contains(&s.first) || !numbers.contains(&s.second))
        {
            self.split = None;
        }
        app.board.refresh(db)?;
        self.polled = None;
        self.side.cursor = 0;
        app.notice = format!(
            "Archived {archived} thread{}, cleared {cleared} from the inbox{}",
            if archived == 1 { "" } else { "s" },
            if bound > 0 {
                " · threads bound to Neovim stay"
            } else {
                ""
            }
        );
        Ok(())
    }
    fn open_project(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
        path: &Path,
    ) -> Result<()> {
        let root = path
            .canonicalize()
            .with_context(|| format!("No folder {}", path.display()))?;
        ensure!(root.is_dir(), "{} isn't a folder", root.display());
        if app.project == root {
            app.notice = "Already here · /new opens another thread".into();
            return Ok(());
        }
        if let Some(n) = self
            .parked
            .iter()
            .filter(|p| p.app.project == root)
            .map(|p| p.number)
            .max()
        {
            self.focus(n, app, db, true);
            return Ok(());
        }
        ensure!(self.parked.len() + 1 < 32, "32 threads open");
        let number = self.next_number();
        let mut store = self.store_in(&root, number, db)?;
        let mut target = fresh(app);
        target.rules = gates::Rules::load(&root)?;
        target.options = harness::trusted(&self.state, &root).then(|| cfg.claude.clone());
        let trusted = target.options.is_some();
        target.project = root.clone();
        target.save_meta(&mut store)?;
        self.parked.push(Parked {
            number,
            app: target,
            db: store,
        });
        self.split = None;
        self.focus(number, app, db, true);
        app.notice = format!(
            "Opened {}{}",
            harness::short(&root),
            if trusted {
                ""
            } else {
                " · the agent asks to trust it first"
            }
        );
        Ok(())
    }
    fn pane(&mut self, action: Action, app: &mut App) {
        use Action::*;
        let first_thread = self
            .side
            .targets
            .iter()
            .position(|t| matches!(t, side::Target::Thread(_)))
            .unwrap_or(0);
        let s = &mut self.side;
        match (action, s.focus) {
            (Sidebar, _) => {
                s.shown ^= true;
                s.go(Pane::Center, app);
                app.notice = if s.shown {
                    "Side panes on (when there is room)".into()
                } else {
                    "Side panes off · space h/l still opens them".into()
                };
            }
            (PaneLeft, Pane::Right) | (PaneRight, Pane::Left) => s.go(Pane::Center, app),
            (PaneLeft, _) => {
                s.go(Pane::Left, app);
                s.cursor = 0;
            }
            (PaneRight, _) => s.go(Pane::Right, app),
            (PaneUp, Pane::Center) => {
                app.cancel();
                app.mode = Mode::Normal;
            }
            (PaneDown, Pane::Center) => app.focus_composer(),
            (PaneUp, Pane::Left) => s.cursor = 0,
            (PaneDown, Pane::Left) => s.cursor = first_thread,
            (PaneUp, Pane::Right) => s.section = s.section.saturating_sub(1),
            (PaneDown, Pane::Right) => s.section += 1,
            _ => (),
        }
    }
    /// Keys while a side pane has focus; false hands the key to the App.
    pub fn side_key(&mut self, k: KeyEvent, app: &mut App, db: &mut Store) -> Result<bool> {
        // Typing in the prompt means the conversation has focus.
        if app.mode == Mode::Draft {
            self.side.focus = Pane::Center;
        }
        // A dialog or menu opened from a pane gets its own keys.
        if !(k.modifiers - M::SHIFT).is_empty()
            || !app.pending.is_empty()
            || app.mode != Mode::Normal
        {
            return Ok(false);
        }
        match self.side.focus {
            Pane::Center => return Ok(false),
            Pane::Left => {
                let n = self.side.targets.len();
                match k.code {
                    Char('j') | Down => {
                        self.side.cursor = (self.side.cursor + 1).min(n.saturating_sub(1))
                    }
                    Char('k') | Up => self.side.cursor = self.side.cursor.saturating_sub(1),
                    Char('g') | Home => self.side.cursor = 0,
                    Char('G') | End => self.side.cursor = n.saturating_sub(1),
                    Esc | Char('l') | Right | Char('q') => self.side.go(Pane::Center, app),
                    Char('h') | Left => (),
                    Enter | Char('o') => self.activate(app, db)?,
                    Char('p') => self.paste_result(app, db)?,
                    Char('x') => self.stop_selected(app, db)?,
                    Char('X') => app.window = Some(Action::Nuke),
                    Char('d') => self.dismiss(app, db)?,
                    _ => return Ok(false),
                }
            }
            Pane::Right => match k.code {
                Char('j') | Down => self.side.section += 1,
                Char('k') | Up => self.side.section = self.side.section.saturating_sub(1),
                Enter | Char('o') | Tab => {
                    if let Some(name) = self.side.targets_right.get(self.side.section)
                        && !self.side.folded.remove(name)
                    {
                        self.side.folded.insert(name);
                    }
                }
                Esc | Char('h') | Left | Char('q') => self.side.go(Pane::Center, app),
                Char('l') | Right => (),
                _ => return Ok(false),
            },
        }
        Ok(true)
    }
    /// The selected row's thread in this session (not another session's).
    fn selected_thread(&self) -> Option<usize> {
        match self.side.selected()? {
            side::Target::Thread(n) => Some(*n),
            side::Target::Inbox(i) => self.inbox.get(*i).filter(|r| r.session.is_none())?.number,
            side::Target::Elsewhere(..) => None,
        }
    }
    fn activate(&mut self, app: &mut App, db: &mut Store) -> Result<()> {
        // Another session's thread or request: the window goes there.
        let away = match self.side.selected() {
            Some(side::Target::Elsewhere(s, n)) => Some((s.clone(), Some((*n, false)))),
            Some(side::Target::Inbox(i)) => self.inbox.get(*i).and_then(|r| {
                let review = r.kind == side::Kind::Approval;
                r.session
                    .clone()
                    .filter(|_| r.number.is_some())
                    .map(|s| (s, r.number.map(|n| (n, review))))
            }),
            _ => None,
        };
        if let Some((session, to)) = away {
            self.side.go(Pane::Center, app);
            app.switch = Some(session);
            app.switch_to = to;
            return Ok(());
        }
        let kind = match self.side.selected() {
            Some(side::Target::Inbox(i)) => self.inbox.get(*i).map(|r| r.kind),
            _ => None,
        };
        let Some(n) = self.selected_thread() else {
            if let Some(side::Target::Inbox(i)) = self.side.selected()
                && let Some(s) = self.inbox.get(*i).and_then(|r| r.session.clone())
            {
                self.side.go(Pane::Center, app);
                app.switch = Some(s);
            }
            return Ok(());
        };
        if n != self.active {
            self.focus(n, app, db, false);
        }
        self.side.go(Pane::Center, app);
        match kind {
            Some(side::Kind::Approval) if app.front().is_some() => {
                app.mode = Mode::Normal;
                let cfg = config::Config::default();
                app.dispatch(Action::ReviewRequest, &cfg, db)?;
            }
            Some(side::Kind::Gate | side::Kind::Proposal) => {
                app.board.open(Action::Inbox);
                app.previous = Mode::Normal;
                app.mode = Mode::Board;
            }
            _ => (),
        }
        Ok(())
    }
    fn paste_result(&mut self, app: &mut App, db: &mut Store) -> Result<()> {
        let n = self.selected_thread().context("Pick a subagent")?;
        let (parent, text) = {
            let (a, d) = self.pair(n, app, db).context("thread gone")?;
            let parent = a
                .parent
                .context("Not a subagent · p pastes a subagent's result")?;
            let t = d.history().last().context("No result yet")?;
            ensure!(t.state != "running", "#{n} is still working");
            let who = if a.agent.is_empty() {
                a.route.label().to_owned()
            } else {
                a.agent.clone()
            };
            (
                parent,
                format!("Result from #{n} ({who}):\n{}\n", answer(t)),
            )
        };
        let (pa, _) = self.pair(parent, app, db).context("parent gone")?;
        ensure!(
            pa.draft.text().is_empty(),
            "#{parent}'s prompt has a draft · send or clear it first"
        );
        pa.paste(text);
        pa.volatile = true;
        if parent == self.active {
            // Straight to the prompt it went into, to read it over and send.
            self.side.focus = Pane::Center;
        }
        app.notice = format!("Pasted #{n}'s result into #{parent}'s prompt");
        Ok(())
    }
    fn stop_selected(&mut self, app: &mut App, db: &mut Store) -> Result<()> {
        let n = self.selected_thread().context("Pick a thread")?;
        let (a, d) = self.pair(n, app, db).context("thread gone")?;
        if a.job.waiting() {
            a.job = Job::Stopped;
        }
        a.run = None;
        if d.live() {
            d.interrupt()?;
        }
        a.save_meta(d)?;
        self.stop_family(n, app, db, 0);
        app.notice = format!("Stopped #{n} and its subagents");
        Ok(())
    }
    fn dismiss(&mut self, app: &mut App, db: &mut Store) -> Result<()> {
        let Some(side::Target::Inbox(i)) = self.side.selected().cloned() else {
            return Ok(());
        };
        let row = self.inbox.get(i).context("gone")?;
        let (id, project) = row
            .card
            .clone()
            .context("Approvals need an answer · enter reviews it")?;
        ensure!(
            matches!(row.kind, side::Kind::Done | side::Kind::Failed),
            "Gates and proposals need a decision · enter opens it"
        );
        if project == app.project {
            db.dismiss(id)?;
            app.board.refresh(db)?;
        } else if let Some(p) = self.parked.iter_mut().find(|p| p.app.project == project) {
            p.db.dismiss(id)?;
        }
        self.polled = None;
        Ok(())
    }
    fn visible(&self, app: &App, width: u16, height: u16) -> Option<Split> {
        self.split.filter(|s| {
            matches!(app.mode, Mode::Normal | Mode::Draft)
                && width >= if s.vertical { 96 } else { 60 }
                && height >= if s.vertical { 12 } else { 26 }
        })
    }
    pub fn describe(&self, app: &mut App, height: u16) {
        app.other_running = self.parked.iter().filter(|p| p.db.live()).count();
        app.tab = self.active;
        app.total_pending =
            app.approvals() + self.parked.iter().map(|p| p.app.approvals()).sum::<usize>();
        app.tabs = self.parked.len() + 1;
        app.notifications = self.parked.iter().filter(|p| p.app.unread).count();
        let center = self
            .side
            .layout(Rect::new(0, 0, app.width, height), self.split.is_some())
            .1
            .width;
        app.visible = 1 + usize::from(self.visible(app, center, height).is_some());
        // The one background thread worth mentioning, if any.
        app.attention = self
            .parked
            .iter()
            .find(|p| p.app.approvals() > 0)
            .map(|p| format!("#{} needs review", p.number))
            .or_else(|| {
                self.parked.iter().find(|p| p.app.unread).map(|p| {
                    let state =
                        p.db.history()
                            .last()
                            .map_or("updated", |t| t.state.as_str());
                    format!("#{} {state}", p.number)
                })
            })
            .unwrap_or_default();
    }
    /// For a session in the background: its running turns, pending
    /// approvals, and the thread that most needs a look, if any.
    pub fn summary(&self, app: &App, db: &Store, unread: bool) -> (usize, usize, Option<String>) {
        let running = usize::from(db.live()) + self.parked.iter().filter(|p| p.db.live()).count();
        let approvals =
            app.approvals() + self.parked.iter().map(|p| p.app.approvals()).sum::<usize>();
        let state = |n: usize, d: &Store| {
            let s = d.history().last().map_or("updated", |t| t.state.as_str());
            format!("{} #{n} {s}", self.session)
        };
        let attention = if app.approvals() > 0 {
            Some(format!("{} #{} needs review", self.session, self.active))
        } else if let Some(p) = self.parked.iter().find(|p| p.app.approvals() > 0) {
            Some(format!("{} #{} needs review", self.session, p.number))
        } else if unread && !db.live() {
            Some(state(self.active, db))
        } else {
            self.parked
                .iter()
                .find(|p| p.app.unread)
                .map(|p| state(p.number, &p.db))
        };
        (running, approvals, attention)
    }
    /// Something on screen moves: a turn runs, or a Recents row still eases.
    pub fn animating(&self, db: &Store) -> bool {
        db.live() || self.parked.iter().any(|p| p.db.live()) || self.side.moving()
    }
    pub fn target(&mut self, thread: &str) -> Option<(&App, &mut Store)> {
        self.parked
            .iter_mut()
            .find(|p| p.db.thread == thread)
            .map(|p| (&p.app, &mut p.db))
    }
    pub fn requests(&self, a: &App, db: &Store) -> Vec<serde_json::Value> {
        let mut rows = vec![];
        for (app, d, tab) in self
            .parked
            .iter()
            .map(|p| (&p.app, &p.db, p.number))
            .chain(std::iter::once((a, db, self.active)))
        {
            if let Some(run) = &app.run {
                for req in &run.requests {
                    let kind = if req.sheet.is_some() {
                        "Question"
                    } else {
                        "Approval"
                    };
                    rows.push(json!({"kind":kind,"id":req.id,"thread":d.thread,"tab":tab,"turn":d.history().last().map(|t|&t.id),"review":"local only","allowed":[]}));
                }
            }
        }
        rows
    }
    pub fn status(&self) -> serde_json::Value {
        json!(self.parked.iter().map(|p|json!({"tab":p.number,"thread":p.db.thread,"running":p.db.live(),"approvals":p.app.approvals(),"last":p.db.history().last().map(|t|&t.state),"parent":p.app.parent,"agent":p.app.agent,"job":p.app.job,"project":p.app.project,"effort":p.app.effort,"route":p.app.route.name(),"model":p.app.model})).collect::<Vec<_>>())
    }
    /// Requests waiting in this session's threads, as another window's inbox
    /// lists them: Enter there switches to `session` and reviews.
    pub fn asks(&self, app: &App, session: &str) -> Vec<side::InboxRow> {
        let mut out = vec![];
        for (number, a) in self
            .parked
            .iter()
            .map(|p| (p.number, &p.app))
            .chain(std::iter::once((self.active, app)))
        {
            if let Some(run) = &a.run {
                for r in &run.requests {
                    out.push(side::InboxRow {
                        number: Some(number),
                        kind: side::Kind::Approval,
                        text: r.summary(),
                        card: None,
                        session: Some(session.to_owned()),
                    });
                }
            }
        }
        out
    }
    pub fn rows(&self, app: &App, db: &Store) -> Vec<side::ThreadRow> {
        let mut out: Vec<side::ThreadRow> = self
            .parked
            .iter()
            .map(|p| (p.number, &p.app, &p.db))
            .chain(std::iter::once((self.active, app, db)))
            .map(|(number, a, d)| {
                let title = d
                    .history()
                    .first()
                    .map(|t| t.prompt.as_str())
                    .or(a.task.as_deref())
                    .and_then(|s| s.lines().find(|l| !l.trim().is_empty()))
                    .map_or_else(|| "New thread".to_owned(), |l| l.trim().to_owned());
                let glyph = if a.approvals() > 0 {
                    Glyph::Approval
                } else if d.live() {
                    Glyph::Running
                } else {
                    match a.job {
                        Job::Queued => Glyph::Queued,
                        Job::Done => Glyph::Done,
                        Job::Failed => Glyph::Failed,
                        Job::Stopped => Glyph::Stopped,
                        _ if d.history().last().is_some_and(|t| t.state == "failed") => {
                            Glyph::Failed
                        }
                        _ => Glyph::Idle,
                    }
                };
                side::ThreadRow {
                    id: d.thread.clone(),
                    number,
                    label: String::new(),
                    parent: a.parent,
                    title,
                    agent: if a.agent.is_empty() {
                        a.route.name().to_owned()
                    } else {
                        a.agent.clone()
                    },
                    model: a.running_model(),
                    glyph,
                    elapsed: a.started.filter(|_| d.live()).map(|t| t.elapsed()),
                    rate: a.run.as_ref().and_then(|r| r.stats.rate),
                    project: a.project.clone(),
                    active: number == self.active,
                    lane: a.lane,
                    natives: a
                        .run
                        .as_ref()
                        .map(|r| r.natives.iter().map(|n| (n.1.clone(), n.2)).collect())
                        .unwrap_or_default(),
                    busy: d.live(),
                    attention: a.approvals() > 0,
                    unread: (a.unread && number != self.active && !d.live())
                        .then(|| d.history().last().is_some_and(|t| t.state == "failed")),
                    started: a.started,
                    session: None,
                }
            })
            .collect();
        out.sort_by_key(|r| r.number);
        // Subagents are numbered under their parent: 1.1, 1.2, then 1.2.1.
        for i in 0..out.len() {
            let mut chain = vec![];
            let mut at = i;
            for _ in 0..8 {
                let Some(p) = out[at].parent else { break };
                let Some(pi) = out.iter().position(|r| r.number == p) else {
                    break;
                };
                let nth = out
                    .iter()
                    .filter(|r| r.parent == Some(p) && r.number <= out[at].number)
                    .count();
                chain.push(nth.to_string());
                at = pi;
            }
            chain.push(out[at].number.to_string());
            chain.reverse();
            out[i].label = chain.join(".");
        }
        out
    }
    fn inbox_rows(&self, app: &App, threads: &[side::ThreadRow]) -> Vec<side::InboxRow> {
        let mut out = vec![];
        for (number, a) in self
            .parked
            .iter()
            .map(|p| (p.number, &p.app))
            .chain(std::iter::once((self.active, app)))
        {
            if let Some(run) = &a.run {
                for r in &run.requests {
                    out.push(side::InboxRow {
                        number: Some(number),
                        kind: side::Kind::Approval,
                        text: r.summary(),
                        card: None,
                        session: None,
                    });
                }
            }
        }
        let number = |name: &str| {
            if name == self.session {
                Some(1)
            } else {
                name.strip_prefix(self.session.as_str())?
                    .strip_prefix('#')?
                    .parse()
                    .ok()
            }
        };
        let cards = app
            .board
            .data
            .inbox
            .iter()
            .map(|c| (app.project.clone(), c))
            .chain(
                self.elsewhere
                    .iter()
                    .flat_map(|(p, cards)| cards.iter().map(move |c| (p.clone(), c))),
            );
        for (project, c) in cards {
            let n = number(&c.session);
            let kind = match c.kind.as_str() {
                "Gate" => side::Kind::Gate,
                "Proposal" => side::Kind::Proposal,
                "Failure" => side::Kind::Failed,
                _ => side::Kind::Done,
            };
            // A finished turn in the open thread is right there already.
            if kind == side::Kind::Done && n == Some(self.active) && project == app.project {
                continue;
            }
            // Another session's turn in this project, unless archived since.
            let other = n
                .is_none()
                .then(|| c.session.split_once('#').unwrap_or((&c.session, "1")))
                .filter(|(s, k)| !s.contains('~') && !k.contains('~'));
            let title = match other {
                Some((s, k)) => Some(format!("{s} #{k}")),
                None => n
                    .and_then(|n| threads.iter().find(|t| t.number == n))
                    .map(|t| t.title.clone()),
            };
            let text = match kind {
                side::Kind::Done => format!("finished · {}", title.unwrap_or_default()),
                side::Kind::Failed => format!("{} · {}", c.title, title.unwrap_or_default()),
                _ => c.title.clone(),
            };
            out.push(side::InboxRow {
                number: n,
                kind,
                text,
                card: Some((c.id, project)),
                session: other.map(|(s, _)| s.to_owned()),
            });
        }
        out
    }
    pub fn draw(&mut self, f: &mut Frame, app: &mut App, db: &Store, c: &config::Config) {
        let full = f.area();
        let (_, colors) = theme::resolve(c, &app.editor);
        // The canvas under everything, the gutters between panes included.
        f.render_widget(
            ratatui::widgets::Block::default().style(Style::default().fg(colors[5]).bg(colors[0])),
            full,
        );
        // A paste or command can put the caret in the prompt from a pane.
        if app.mode == Mode::Draft {
            self.side.focus = Pane::Center;
        }
        let beside = matches!(
            app.mode,
            Mode::Normal
                | Mode::Draft
                | Mode::Command
                | Mode::Search(_)
                | Mode::Menu
                | Mode::Form
                | Mode::Help
                | Mode::Agents
                | Mode::Review
                | Mode::Decision(_)
                | Mode::Question
        ) && !app.board_shown()
            || (app.mode == Mode::Confirm && app.previous != Mode::Terminal);
        let (left, mut area, right) = if beside && full.width >= 32 && full.height >= 12 {
            self.side.layout(full, self.split.is_some())
        } else {
            (None, full, None)
        };
        app.panes = left.is_some() || right.is_some();
        app.docs_beside = right.is_some();
        if let Some(s) = self.visible(app, area.width, area.height) {
            let mut b = area;
            if s.vertical {
                area.width /= 2;
                b.x = area.x + area.width;
                b.width -= area.width;
            } else {
                area.height /= 2;
                b.y = area.y + area.height;
                b.height -= area.height;
            }
            let mut other = s.second;
            if self.active == s.second {
                swap(&mut area, &mut b);
                other = s.first;
            }
            if let Some(p) = self.parked.iter_mut().find(|p| p.number == other) {
                let row = |i| Rect::new(b.x + 1, b.y + i, b.width - 2, 1);
                let muted = Style::default().fg(colors[4]);
                let state = p.db.history().last().map_or("idle", |t| t.state.as_str());
                f.render_widget(
                    Line::styled(
                        format!("Tab {other}  {state}  {} pending", p.app.approvals()),
                        muted,
                    ),
                    row(0),
                );
                let room = usize::from(b.height - 4);
                let lines = p.app.transcript.window(
                    p.db.history(),
                    b.width - 2,
                    room,
                    &colors,
                    &mut p.app.scroll,
                );
                for (i, l) in lines.into_iter().enumerate() {
                    f.render_widget(l, row(i as u16 + 2));
                }
                f.render_widget(
                    Line::styled(
                        format!(
                            "Draft: {}",
                            p.app.draft.text().lines().next().unwrap_or_default()
                        ),
                        muted,
                    ),
                    row(b.height - 1),
                );
            }
        }
        ui::draw_in(f, app, c, &self.session, db.history(), area);
        // Recents rows animate only while drawn; out of sight they start over.
        if left.is_none() {
            self.side.motion.clear();
        }
        if left.is_none() && right.is_none() {
            return;
        }
        let threads = self.rows(app, db);
        if let Some(r) = left {
            self.inbox = self.inbox_rows(app, &threads);
            self.inbox.extend(std::mem::take(&mut self.others_inbox));
            side::draw_left(
                f,
                r,
                &mut self.side,
                &self.inbox,
                &threads,
                &self.others,
                &colors,
            );
        }
        if let Some(r) = right {
            let title = threads
                .iter()
                .find(|t| t.active)
                .map_or_else(|| "New thread".into(), |t| t.title.clone());
            let slot = roster::roster(c)
                .iter()
                .position(|a| a.name == app.agent)
                .map(|i| i + 1);
            side::draw_right(
                f,
                r,
                &mut self.side,
                side::Info {
                    app,
                    history: db.history(),
                    title,
                    threads: &threads,
                    slot,
                    instructions: instructions::dir(c).ok().and_then(|d| {
                        instructions::line(&d, instructions::Role::of(app.depth), &app.project)
                    }),
                },
                &colors,
            );
        }
        ui::modal(f, app, c, full);
    }
    /// Every thread, by number.
    fn all<'a>(&'a self, app: &'a App, db: &'a Store) -> Vec<(usize, &'a App, &'a Store)> {
        let mut all: Vec<(usize, &App, &Store)> = self
            .parked
            .iter()
            .map(|p| (p.number, &p.app, &p.db))
            .chain(std::iter::once((self.active, app, db)))
            .collect();
        all.sort_by_key(|x| x.0);
        all
    }
    /// The session's own project: its thread #1's.
    fn home(all: &[(usize, &App, &Store)]) -> Option<PathBuf> {
        all.iter()
            .find(|x| x.0 == 1)
            .or(all.first())
            .map(|x| x.1.project.clone())
    }
    /// The session's own project, as the overseers board places it.
    pub fn project(&self, app: &App, db: &Store) -> Option<PathBuf> {
        Self::home(&self.all(app, db))
    }
    /// This session's orchestrators, for the overseers board and `koyori
    /// overseers`: in each project the first thread the user started there
    /// (#1 in the session's own project, which comes first), with the
    /// subagents under it.
    pub fn overseers(
        &self,
        app: &App,
        db: &Store,
        session: &str,
        cfg: &config::Config,
    ) -> Vec<overseers::Row> {
        let all = self.all(app, db);
        let home = Self::home(&all);
        let dir = instructions::dir(cfg).ok();
        let mut found: Vec<(Provider, bool)> = vec![];
        let mut installed = |p: Provider| {
            if let Some(f) = found.iter().find(|f| f.0 == p) {
                return f.1;
            }
            let ok = p.ready(cfg);
            found.push((p, ok));
            ok
        };
        let mut rows: Vec<overseers::Row> = vec![];
        for &(n, a, d) in &all {
            if a.parent.is_some() || a.depth > 0 || rows.iter().any(|r| r.project == a.project) {
                continue;
            }
            // Its subagents: the threads whose parents lead back to it.
            let descends = |mut at: Option<usize>| {
                for _ in 0..8 {
                    match at {
                        Some(p) if p == n => return true,
                        Some(p) => at = all.iter().find(|x| x.0 == p).and_then(|x| x.1.parent),
                        None => return false,
                    }
                }
                false
            };
            let children = all
                .iter()
                .filter(|x| x.0 != n && descends(x.1.parent))
                .map(|&(m, c, cd)| overseers::Child {
                    thread: cd.thread.clone(),
                    tab: m,
                    agent: if c.agent.is_empty() {
                        c.route.name().to_owned()
                    } else {
                        c.agent.clone()
                    },
                    state: if cd.live() {
                        "running"
                    } else {
                        match c.job {
                            Job::Queued => "queued",
                            Job::Running => "running",
                            Job::Done => "done",
                            Job::Failed => "failed",
                            Job::Stopped => "stopped",
                            Job::None => match cd.history().last().map(|t| t.state.as_str()) {
                                Some("completed") => "done",
                                Some("failed" | "blocked") => "failed",
                                Some(_) => "stopped",
                                None => "queued",
                            },
                        }
                    },
                    approvals: c.approvals(),
                    task: c.task.clone().unwrap_or_default(),
                })
                .collect();
            let last = d.history().last();
            let state = match a.front() {
                Some(r) if r.sheet.is_some() => overseers::State::Question,
                Some(_) => overseers::State::Review,
                None if d.live() => overseers::State::Working,
                None => match last.map(|t| t.state.as_str()) {
                    Some("failed" | "blocked") => overseers::State::Failed,
                    Some("interrupted") => overseers::State::Interrupted,
                    _ => overseers::State::Idle,
                },
            };
            let trusted = a.options.is_some();
            let problem = if !installed(a.route) {
                Some("not installed")
            } else if !trusted && a.route != Provider::Fake {
                Some("not trusted")
            } else {
                None
            };
            let tail = |s: String| {
                let n = s.chars().count();
                if n > 2000 {
                    s.chars().skip(n - 2000).collect()
                } else {
                    s
                }
            };
            rows.push(overseers::Row {
                session: session.to_owned(),
                thread: d.thread.clone(),
                tab: n,
                project: a.project.clone(),
                home: home.as_ref() == Some(&a.project),
                state,
                harness: a.route,
                model: a.running_model(),
                agent: a.agent.clone(),
                effort: a.effort.clone(),
                lane: a.lane,
                trusted,
                problem,
                turns: d.history().len(),
                turn: last.map(|t| t.id.clone()),
                last: last.map(|t| t.state.clone()),
                at: d.last_at().ok().flatten(),
                started: a.started.filter(|_| d.live()),
                queued: a.queue.len(),
                waiting: a.waiting.len(),
                approvals: a.approvals(),
                ask: a.front().map(wire::Request::summary),
                children,
                prompt: last.map(|t| excerpt(&t.prompt, 4000)).unwrap_or_default(),
                answer: last.map(|t| tail(answer(t))).unwrap_or_default(),
                instructions: dir.as_deref().and_then(|d| {
                    instructions::line(d, instructions::Role::Orchestrator, &a.project)
                }),
            });
        }
        rows.sort_by_key(|r| !r.home);
        rows
    }
    /// The thread a prompt for this session goes to by default: its own
    /// project's orchestrator.
    pub fn orchestrator(&self, app: &App, db: &Store) -> String {
        let all = self.all(app, db);
        let home = Self::home(&all);
        let roots = || {
            all.iter()
                .filter(|x| x.1.parent.is_none() && x.1.depth == 0)
        };
        roots()
            .find(|x| Some(&x.1.project) == home.as_ref())
            .or_else(|| roots().next())
            .or(all.first())
            .map_or_else(|| db.thread.clone(), |x| x.2.thread.clone())
    }
    /// A prompt from the overseers board or `action prompt` for `thread`
    /// (App::remote): the error's code and message.
    pub fn submit(
        &mut self,
        app: &mut App,
        db: &mut Store,
        cfg: &config::Config,
        thread: &str,
        text: &str,
        receipt: Option<(&str, &str, &str)>,
    ) -> std::result::Result<Value, (&'static str, String)> {
        let gone = || ("not_found", format!("no thread {thread} in this session"));
        let n = self.number_of(thread, db).ok_or_else(gone)?;
        let (a, d) = self.pair(n, app, db).ok_or_else(gone)?;
        a.remote(d, cfg, text, receipt)
    }
    /// Stop `thread`'s turn and its subagents, as `x` in the left pane does.
    pub fn interrupt(&mut self, app: &mut App, db: &mut Store, thread: &str) -> Result<usize> {
        let n = self.number_of(thread, db).context("thread gone")?;
        let (a, d) = self.pair(n, app, db).context("thread gone")?;
        if a.job.waiting() {
            a.job = Job::Stopped;
        }
        a.run = None;
        if d.live() {
            d.interrupt()?;
        }
        a.save_meta(d)?;
        self.stop_family(n, app, db, 0);
        Ok(n)
    }
    /// A turn of `thread` (its last one by default) for `action answer`:
    /// its prompt and its answer without koyori's marker lines.
    pub fn answer_of(
        &mut self,
        app: &mut App,
        db: &mut Store,
        thread: &str,
        turn: Option<&str>,
    ) -> Option<Value> {
        let n = self.number_of(thread, db)?;
        let (a, d) = self.pair(n, app, db)?;
        let t = match turn {
            Some(id) => Some(d.history().iter().find(|t| t.id == id)?),
            None => d.history().last(),
        };
        let error = t
            .filter(|t| t.state == "failed")
            .and_then(|t| t.answer.lines().last().map(str::to_owned));
        Some(json!({
            "thread": thread,
            "tab": n,
            "turn": t.map(|t| &t.id),
            "state": t.map(|t| &t.state),
            "prompt": t.map(|t| &t.prompt),
            "answer": t.map(answer),
            "error": error,
            "waiting": a.waiting.len(),
            "running": d.live(),
        }))
    }
    pub fn stop(&mut self, app: &mut App, db: &mut Store) -> Result<()> {
        let mut error = None;
        for (a, d) in self
            .parked
            .iter_mut()
            .map(|p| (&mut p.app, &mut p.db))
            .chain(std::iter::once((app, db)))
        {
            a.run = None;
            a.term = Default::default();
            a.docs.stop();
            if d.live()
                && let Err(e) = d.interrupt()
            {
                error = Some(e);
            }
            if d.checkpoint == "pending"
                && let Err(e) = d.capture("after")
            {
                error = Some(e);
            }
        }
        error.map_or(Ok(()), Err)
    }
}
