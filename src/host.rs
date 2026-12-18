//! The event loop: every open session, and the windows looking at them. A
//! standalone koyori has one window, its own terminal; the service has one
//! per attached client (service.rs). A session is a set of threads; each
//! window shows one of them with its own view of it (view.rs), so several
//! windows can work in one session as opencode's TUIs share a server.
use super::*;
use crossterm::event::Event;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use tokio::sync::mpsc;
use view::{Seat, View};

pub type WinId = u64;
static SERVICE: AtomicBool = AtomicBool::new(false);
/// This process is the background service: quitting a window detaches it,
/// and work goes on.
pub fn service() -> bool {
    SERVICE.load(Relaxed)
}
/// How a window opens its session: the folder it was launched in, the
/// session name and the launch flags. A service client sends its own.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Launch {
    /// Canonical project folder.
    pub cwd: PathBuf,
    /// --session; None takes the folder's name.
    pub session: Option<String>,
    pub harness: Option<String>,
    pub route: Option<String>,
    pub model: Option<String>,
    pub trust: bool,
    pub skip: bool,
    pub checkpoints: bool,
    pub untracked: bool,
}
impl Launch {
    pub fn harness(&self) -> Result<Option<Provider>> {
        self.harness
            .as_deref()
            .map(|h| {
                <Provider as clap::ValueEnum>::from_str(h, true)
                    .map_err(|_| anyhow::anyhow!("unknown harness {h}"))
            })
            .transpose()
    }
    /// The session it names, else the folder's name.
    pub fn name(&self) -> String {
        self.session.clone().unwrap_or_else(|| {
            self.cwd
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
    }
}
/// A koyori.nvim float's launch: its window handle, its parent editor's
/// bridge capability, and for named or gateway launches the session it
/// owns. Read from the launch's environment and validated by the client.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Editor {
    pub window: String,
    pub token: Option<String>,
    /// --editor-session: Some(reopen).
    pub named: Option<bool>,
    /// --editor-gateway: a trusted Claude route for this window only.
    pub gateway: bool,
}
impl Editor {
    /// A named session's launch, bound to its window's handle.
    pub fn named(&self) -> Option<(bool, String)> {
        self.named.map(|reopen| (reopen, self.window.clone()))
    }
    /// The session is this window's own: closed when it goes.
    pub fn owns(&self) -> bool {
        self.named.is_some() || self.gateway
    }
}
/// A session open in this process: its threads keep running whether or
/// not a window shows them, and its socket answers for it.
pub struct Open {
    pub name: String,
    _guard: control::Guard,
    rx: mpsc::Receiver<control::Mail>,
    pub app: App,
    pub db: Store,
    pub deck: tabs::Deck,
    /// Its open thread finished a turn while no window showed it.
    unread: bool,
    /// The window whose view is in `app` and `deck`.
    resident: Option<WinId>,
    /// Views a window left behind when it went away, for the next to take up.
    adoptable: bool,
    /// --dangerously-skip-permissions from a window that opened it.
    pub skip: bool,
    /// A Neovim editor session: bound to the launch that pinned it.
    pub pinned: bool,
    /// The Neovim window a named or gateway launch opened it for: no other
    /// window enters it, and it closes when that window goes.
    pub owner: Option<WinId>,
}
/// Where a window's frames go and its keys come from.
pub enum Io {
    /// This process's own terminal (standalone).
    Local(Box<ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>>),
    /// A service client (service.rs).
    Remote(service::Remote),
}
/// Its view of a session it isn't resident in.
#[derive(Default)]
struct Stored {
    place: tabs::Place,
    views: HashMap<String, View>,
}
pub struct Window {
    pub id: WinId,
    /// A Neovim float's handle (KOYORI_EDITOR_WINDOW): its plugin's
    /// `hello`, palette and bridge requests name it (see `control`).
    pub key: Option<String>,
    /// The session it shows.
    pub session: String,
    pub io: Io,
    pub profile: theme::Profile,
    pub size: (u16, u16),
    pub focused: bool,
    pub dirty: bool,
    /// Its terminal's state while not in a session's active App.
    seat: Option<Seat>,
    stored: HashMap<String, Stored>,
    pub launch: Launch,
    /// A job running in its terminal ($EDITOR, an installer).
    pub outside: Option<input::Outside>,
    /// Detached: removed at the end of the loop.
    pub gone: bool,
}
impl Window {
    pub fn new(io: Io, profile: theme::Profile, size: (u16, u16), launch: Launch) -> Self {
        let seat = Seat {
            embedded: profile.nvim,
            in_vim: profile.inside_vim(),
            width: size.0,
            height: size.1,
            ..Default::default()
        };
        Self {
            id: 0,
            key: None,
            session: String::new(),
            io,
            profile,
            size,
            focused: true,
            dirty: true,
            seat: Some(seat),
            stored: HashMap::new(),
            launch,
            outside: None,
            gone: false,
        }
    }
    /// A Neovim float: its handle and its parent editor's bridge capability.
    pub fn with_bridge(mut self, key: Option<String>, token: Option<String>) -> Self {
        self.key = key;
        if let Some(seat) = &mut self.seat {
            seat.bridge = bridge::Bridge::new(token);
        }
        self
    }
}
/// The loaded config, and the variants windows in other terminals need:
/// Vim editing and colors follow each window's terminal (config::load_for),
/// and a session opened with --dangerously-skip-permissions skips prompts.
struct Configs {
    service: bool,
    /// --dangerously-skip-permissions of a standalone launch.
    skip_flag: bool,
    base: config::Config,
    variants: HashMap<(bool, bool, bool), config::Config>,
    error: String,
    generation: u64,
}
type Key = (bool, bool, bool);
const BASE: Key = (false, false, false);
impl Configs {
    fn key(&self, p: &theme::Profile, skip: bool) -> Key {
        if self.service {
            (p.inside_vim(), p.no_color, skip)
        } else {
            BASE
        }
    }
    fn load(&self) -> Result<config::Config> {
        let mut c = if self.service {
            config::load_for(&theme::Profile::default())?
        } else {
            config::load()?
        };
        c.skip_flag = self.skip_flag;
        Ok(c)
    }
    /// Reload; true when it changed (or failed), with whether keys changed.
    fn reload(&mut self) -> Result<(bool, bool)> {
        match self.load() {
            Ok(candidate) => {
                if self.base != candidate || !self.error.is_empty() {
                    let keys = self.base.keys != candidate.keys;
                    self.generation += 1;
                    self.error.clear();
                    self.base = candidate;
                    self.variants.clear();
                    return Ok((true, keys));
                }
                Ok((false, false))
            }
            Err(e) => {
                self.error = e.to_string();
                if self.base.keys.is_empty() {
                    self.base = config::fallback()?;
                }
                Ok((true, false))
            }
        }
    }
    fn get(&mut self, key: Key) -> &config::Config {
        if key == BASE {
            return &self.base;
        }
        self.variants.entry(key).or_insert_with(|| {
            let p = theme::Profile {
                nvim: key.0,
                no_color: key.1,
                ..Default::default()
            };
            let mut c = config::load_for(&p)
                .or_else(|_| config::fallback_for(&p))
                .unwrap_or_default();
            c.skip_flag = key.2;
            c
        })
    }
}
pub struct Host {
    pub sessions: Vec<Open>,
    pub windows: Vec<Window>,
    next: WinId,
    pub state: PathBuf,
    /// $XDG_RUNTIME_DIR/koyori: the sessions' sockets.
    pub base: PathBuf,
    pub instance: String,
    configs: Configs,
    tick: Instant,
    frame: Instant,
    reload: Instant,
    reload_now: bool,
    pub exit: bool,
}
/// A session name: 1 to 48 of `A-Za-z0-9._-`, not `.` or `..`.
pub fn valid_session(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
/// A chord (`g`, `gt`) past its time is dropped; which-key waits. True while
/// the first second runs, which redraws for the popup.
fn expire(app: &mut App) -> bool {
    let Some(start) = app.since else {
        return false;
    };
    // Leader menus stay open like which-key; short Vim chords (g, gt) expire.
    if !app.pending.starts_with(' ') && start.elapsed() >= Duration::from_millis(900) {
        app.cancel()
    }
    start.elapsed() < Duration::from_millis(1000)
}
fn paint<B>(
    t: &mut ratatui::Terminal<B>,
    deck: &mut tabs::Deck,
    app: &mut App,
    db: &Store,
    cfg: &config::Config,
) -> Result<()>
where
    B: ratatui::backend::Backend,
    B::Error: Send + Sync + 'static,
{
    t.draw(|f| deck.draw(f, app, db, cfg))
        .map_err(anyhow::Error::from)?;
    Ok(())
}
impl Host {
    pub fn new(state: PathBuf, base: PathBuf, instance: String, service: bool, skip: bool) -> Self {
        SERVICE.store(service, Relaxed);
        let now = Instant::now();
        let mut configs = Configs {
            service,
            skip_flag: skip,
            base: config::Config::default(),
            variants: HashMap::new(),
            error: String::new(),
            generation: 0,
        };
        let _ = configs.reload();
        Self {
            sessions: vec![],
            windows: vec![],
            next: 1,
            state,
            base,
            instance,
            configs,
            tick: now,
            frame: now,
            reload: now,
            reload_now: false,
            exit: false,
        }
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        self.sessions.iter().position(|o| o.name == name)
    }
    fn of(&self, w: usize) -> Option<usize> {
        self.find(&self.windows[w].session)
    }
    pub fn add(&mut self, mut w: Window, session: usize) -> WinId {
        w.id = self.next;
        self.next += 1;
        w.session = self.sessions[session].name.clone();
        let id = w.id;
        self.windows.push(w);
        id
    }
    /// The session `l` names, opened if it isn't yet (a launch's first, or
    /// an attaching window's). `named` binds a Neovim editor session.
    pub async fn open(&mut self, l: &Launch, named: Option<(bool, String)>) -> Result<usize> {
        let cwd = &l.cwd;
        let session = l.name();
        ensure!(valid_session(&session), "choose a valid --session");
        if let Some(i) = self.find(&session) {
            let o = &mut self.sessions[i];
            ensure!(
                named.is_none() && !o.pinned && o.owner.is_none(),
                "{session} belongs to a Neovim session"
            );
            o.skip |= l.skip;
            if l.trust {
                // A window trusting its folder trusts that folder's threads.
                let claude = self.configs.base.claude.clone();
                o.deck.each(&mut o.app, &o.db, |_, a| {
                    if a.project == *cwd {
                        a.options.get_or_insert_with(|| claude.clone());
                    }
                });
            }
            return Ok(i);
        }
        // The session's lock refuses one another koyori holds.
        let (guard, rx) = control::listen(self.base.join(format!("{session}.sock"))).await?;
        let key = (false, false, l.skip || self.configs.skip_flag);
        let boot = self
            .configs
            .get(if self.configs.service { key } else { BASE });
        let gateway = match (&l.route, &l.model) {
            (Some(name), Some(model)) => Some(provider::Gateway::select(boot, name, model)?),
            _ => None,
        };
        let harness = l.harness()?;
        let trusted = l.trust || (named.is_none() && harness::trusted(&self.state, cwd));
        let options = trusted.then(|| boot.claude.clone());
        // The roster's first ready agent, unless a harness was asked for.
        let first = roster::ready(boot).into_iter().next().map(|(_, a)| a);
        let provider = match harness {
            _ if gateway.is_some() => Provider::Claude,
            Some(p) => p,
            None if named.is_some() => Provider::Fake,
            None => match boot.harness {
                Some(p) => p,
                None => first
                    .as_ref()
                    .map_or(Provider::Fake, roster::Agent::provider),
            },
        };
        let pinned = named.is_some();
        // A harness asked for runs as the roster's agent for it, if any.
        let first = first.filter(|a| a.provider() == provider).or_else(|| {
            roster::ready(boot)
                .into_iter()
                .map(|(_, a)| a)
                .find(|a| a.provider() == provider)
        });
        let route = match (&named, &options) {
            (Some(_), Some(o)) => wire::identity(o, gateway.as_ref())?.1,
            _ => "fake".into(),
        };
        let mut db = Store::open_session(
            &self.state,
            cwd.to_str().context("non-UTF8 project")?,
            &session,
            named.as_ref().map(|(reopen, _)| (*reopen, route.as_str())),
        )?;
        db.attach(&self.state, cwd, l.checkpoints, l.untracked)?;
        let mut app = App {
            rules: gates::Rules::load(cwd)?,
            route: provider,
            gateway: gateway.clone(),
            options,
            state: self.state.clone(),
            project: cwd.clone(),
            session: session.clone(),
            ..Default::default()
        };
        if let Some(a) =
            first.filter(|a| a.provider() == provider && app.gateway.is_none() && !pinned)
        {
            app.assign(&a, boot);
        }
        app.load(&db, boot)?;
        // An explicit harness or route wins over the thread's saved one.
        if harness.is_some() || pinned || l.route.is_some() {
            let saved = (app.route, app.gateway.clone());
            app.route = provider;
            app.gateway = gateway;
            if saved != (app.route, app.gateway.clone()) {
                app.agent.clear();
                app.model = None;
            }
        }
        app.refresh_skip(boot);
        if app.rules.durable_drafts {
            ensure!(
                !self.state.canonicalize()?.starts_with(cwd),
                "keep draft storage outside project"
            );
        }
        app.recover_work(&db)?;
        app.focus_composer();
        let deck = tabs::Deck::open(&session, &app, &db, boot, (l.checkpoints, l.untracked))?;
        self.sessions.push(Open {
            name: session,
            _guard: guard,
            rx,
            app,
            db,
            deck,
            unread: false,
            resident: None,
            adoptable: true,
            skip: l.skip,
            pinned,
            owner: None,
        });
        Ok(self.sessions.len() - 1)
    }
    /// Session `name` from /sessions, opened beside window `w`'s as a launch
    /// with `--session name` would: its thread 1 in its own project (the
    /// window's thread's for a new session), then its other threads.
    async fn open_listed(&mut self, name: &str, w: usize) -> Result<usize> {
        ensure!(valid_session(name), "choose a valid session name");
        ensure!(
            !control::elsewhere(name),
            "{name} is open in another koyori"
        );
        let here = self.of(w).context("window without a session")?;
        let launch = self.windows[w].launch.clone();
        let (here_project, here_trusted, homes) = {
            let o = &self.sessions[here];
            let homes =
                o.db.sessions()?
                    .into_iter()
                    .find(|s| s.name == name)
                    .map(|s| s.homes)
                    .unwrap_or_default();
            (o.app.project.clone(), o.app.options.is_some(), homes)
        };
        let skip = self.sessions[here].skip;
        let project = homes
            .iter()
            .map(PathBuf::from)
            .find(|p| *p == here_project)
            .or_else(|| homes.iter().map(PathBuf::from).find(|p| p.is_dir()))
            .unwrap_or_else(|| here_project.clone());
        let (guard, rx) = control::listen(self.base.join(format!("{name}.sock"))).await?;
        let mut store = Store::open(
            &self.state,
            project.to_str().context("non-UTF8 project")?,
            name,
        )?;
        let checkpoints = (launch.checkpoints, launch.untracked);
        store.attach(&self.state, &project, checkpoints.0, checkpoints.1)?;
        let key = (false, false, skip || self.configs.skip_flag);
        let cfg = self
            .configs
            .get(if self.configs.service { key } else { BASE });
        let first = roster::ready(cfg).into_iter().next().map(|(_, a)| a);
        let route = launch.harness()?.or(cfg.harness).unwrap_or_else(|| {
            first
                .as_ref()
                .map_or(Provider::Fake, roster::Agent::provider)
        });
        // Trust is per folder: saved, or given to the window's own folder.
        let trusted =
            harness::trusted(&self.state, &project) || (here_trusted && here_project == project);
        let mut app = App {
            rules: gates::Rules::load(&project)?,
            route,
            options: trusted.then(|| cfg.claude.clone()),
            state: self.state.clone(),
            project: project.clone(),
            session: name.to_owned(),
            vim: cfg.vim,
            ..Default::default()
        };
        let first = first.filter(|a| a.provider() == route).or_else(|| {
            roster::ready(cfg)
                .into_iter()
                .map(|(_, a)| a)
                .find(|a| a.provider() == route)
        });
        if let Some(a) = first {
            app.assign(&a, cfg);
        }
        app.load(&store, cfg)?;
        app.refresh_skip(cfg);
        if app.rules.durable_drafts {
            ensure!(
                !self.state.canonicalize()?.starts_with(&project),
                "keep draft storage outside project"
            );
        }
        app.recover_work(&store)?;
        app.focus_composer();
        let deck = tabs::Deck::open(name, &app, &store, cfg, checkpoints)?;
        self.sessions.push(Open {
            name: name.to_owned(),
            _guard: guard,
            rx,
            app,
            db: store,
            deck,
            unread: false,
            resident: None,
            adoptable: true,
            skip,
            pinned: false,
            owner: None,
        });
        Ok(self.sessions.len() - 1)
    }
    /// Window `w`'s views leave session `s` for its store; the threads keep
    /// a fresh view until the next window comes.
    fn unseat(&mut self, s: usize) {
        let o = &mut self.sessions[s];
        let Some(id) = o.resident.take() else {
            return;
        };
        let mut seat = Seat::default();
        seat.swap(&mut o.app);
        let Some(w) = self.windows.iter_mut().find(|w| w.id == id && !w.gone) else {
            return;
        };
        w.seat = Some(seat);
        let mut views = HashMap::new();
        o.deck.each(&mut o.app, &o.db, |thread, app| {
            let mut v = View::fresh();
            v.swap(app);
            views.insert(thread.to_owned(), v);
        });
        let place = o.deck.take_place();
        w.stored.insert(o.name.clone(), Stored { place, views });
    }
    /// Make window `w` resident in session `s`: its views and terminal in,
    /// whoever was there out.
    fn seat(&mut self, s: usize, w: usize) {
        let id = self.windows[w].id;
        if self.sessions[s].resident == Some(id) {
            return;
        }
        self.unseat(s);
        let win = &mut self.windows[w];
        let o = &mut self.sessions[s];
        if let Some(Stored { place, mut views }) = win.stored.remove(&o.name) {
            o.deck.put_place(place, &mut o.app, &mut o.db);
            o.deck.each(&mut o.app, &o.db, |thread, app| {
                if let Some(mut v) = views.remove(thread) {
                    v.swap(app)
                }
            });
        }
        // Otherwise it takes up what the last window left, or fresh views.
        o.adoptable = false;
        if let Some(mut seat) = win.seat.take() {
            seat.swap(&mut o.app);
        }
        o.resident = Some(id);
        o.unread = false;
        // A card whose request was answered in another window is gone.
        if matches!(o.app.mode, Mode::Review | Mode::Question) && o.app.front().is_none() {
            o.app.mode = Mode::Normal;
        }
        expire(&mut o.app);
    }
    /// A window went away: the sessions it was in keep its views for the
    /// next window to take up.
    pub fn detach(&mut self, w: usize) {
        let id = self.windows[w].id;
        for o in &mut self.sessions {
            if o.resident == Some(id) {
                let mut seat = Seat::default();
                seat.swap(&mut o.app);
                o.resident = None;
                o.adoptable = true;
            }
        }
        self.windows[w].gone = true;
        // A prompt or instructions it was editing have nobody to come back to.
        if let Some(
            input::Outside::Editor(path) | input::Outside::Instructions { file: path, .. },
        ) = self.windows[w].outside.take()
        {
            let _ = std::fs::remove_file(path);
        }
        // A Neovim window's own sessions end with it, as its child process
        // did: their turns stop, their sockets and locks go.
        let mut i = 0;
        while i < self.sessions.len() {
            if self.sessions[i].owner == Some(id) {
                let mut o = self.sessions.remove(i);
                if let Err(e) = o.deck.stop(&mut o.app, &mut o.db) {
                    eprintln!("koyori: closing {}: {e:#}", o.name);
                }
            } else {
                i += 1;
            }
        }
    }
    /// The open sessions for window `w`'s screen and /sessions: its own
    /// first, then the others with their running turns and approvals. When
    /// its own has nothing to say, the first of them that needs a look does.
    fn list_sessions(&self, s: usize, id: WinId) -> (Vec<(String, usize, usize)>, String) {
        let mut list = vec![(self.sessions[s].name.clone(), 0, 0)];
        let mut attention = String::new();
        for (i, o) in self.sessions.iter().enumerate() {
            // Another Neovim window's own sessions aren't this window's to see.
            if i == s || o.owner.is_some_and(|x| x != id) {
                continue;
            }
            let (running, approvals, needs) = o.deck.summary(&o.app, &o.db, o.unread);
            list.push((o.name.clone(), running, approvals));
            if attention.is_empty()
                && let Some(a) = needs
            {
                attention = a;
            }
        }
        (list, attention)
    }
    /// Session names for `status`: those on screen first, then the others.
    fn names(&self) -> serde_json::Value {
        let mut names: Vec<&str> = vec![];
        for w in self.windows.iter().filter(|w| !w.gone) {
            if !names.contains(&w.session.as_str()) {
                names.push(&w.session);
            }
        }
        for o in &self.sessions {
            if !names.contains(&o.name.as_str()) {
                names.push(&o.name);
            }
        }
        serde_json::json!(names)
    }
    fn viewed(&self, s: usize) -> bool {
        let name = &self.sessions[s].name;
        self.windows.iter().any(|w| !w.gone && &w.session == name)
    }
    fn touch(&mut self, s: usize) {
        let name = self.sessions[s].name.clone();
        for w in &mut self.windows {
            if w.session == name {
                w.dirty = true;
            }
        }
    }
    fn touch_all(&mut self) {
        for w in &mut self.windows {
            w.dirty = true;
        }
    }
    fn reload_config(&mut self, now: Instant) {
        self.reload = now + Duration::from_millis(200);
        match self.configs.reload() {
            Ok((true, keys)) => {
                if keys {
                    for o in &mut self.sessions {
                        o.app.cancel();
                    }
                }
                self.touch_all();
            }
            Ok((false, _)) => (),
            Err(e) => {
                for o in &mut self.sessions {
                    o.app.notice = e.to_string();
                }
            }
        }
    }
    /// Windows showing the overseers board see every session: they redraw
    /// when any changes.
    fn touch_boards(&mut self) {
        for w in &mut self.windows {
            if let Some(o) = self.sessions.iter().find(|o| o.name == w.session)
                && o.resident == Some(w.id)
                && o.app.board_shown()
            {
                w.dirty = true;
            }
        }
    }
    fn advance(&mut self, now: Instant) -> Result<()> {
        let tick = now >= self.tick;
        let mut boards = false;
        for s in 0..self.sessions.len() {
            let viewed = self.viewed(s);
            let key = (
                false,
                false,
                self.sessions[s].skip || self.configs.skip_flag,
            );
            let key = if self.configs.service { key } else { BASE };
            let cfg = self.configs.get(key);
            let o = &mut self.sessions[s];
            let before = o.deck.summary(&o.app, &o.db, o.unread);
            let live = o.db.live();
            let changed = match o.deck.advance(&mut o.app, &mut o.db, tick, cfg) {
                Ok(changed) => changed,
                // A storage failure in the session on screen stops a
                // standalone koyori as before; the service keeps the rest.
                Err(e) if viewed && !service() => return Err(e),
                Err(e) => {
                    o.app.notice = format!("{}: {e}", o.name);
                    true
                }
            };
            if !viewed {
                // Sessions in the background keep working; only what they report redraws.
                o.unread |= live && !o.db.live();
                boards |= changed;
                if before != o.deck.summary(&o.app, &o.db, o.unread) {
                    self.touch_all();
                }
            } else if changed {
                boards = true;
                self.touch(s);
            }
        }
        if boards {
            self.touch_boards();
        }
        if tick {
            self.tick = now + Duration::from_millis(120);
        }
        Ok(())
    }
    fn animate(&mut self) {
        // The overseers board shows every session's work.
        let moving = self.sessions.iter().any(|o| o.deck.animating(&o.db));
        for w in &mut self.windows {
            if let Some(o) = self.sessions.iter().find(|o| o.name == w.session)
                && (o.deck.animating(&o.db)
                    || (moving && o.resident == Some(w.id) && o.app.board_shown()))
            {
                w.dirty = true;
            }
        }
    }
    /// Every project's orchestrator for window `w`'s overseers board: its
    /// own session's first, then the others by name, as the left pane
    /// leaves out a Neovim window's own sessions.
    fn overseer_rows(&self, s: usize, id: WinId) -> Vec<overseers::Row> {
        let mut order: Vec<usize> = (0..self.sessions.len()).filter(|i| *i != s).collect();
        order.sort_by(|a, b| self.sessions[*a].name.cmp(&self.sessions[*b].name));
        order.insert(0, s);
        let mut rows = vec![];
        for i in order {
            let o = &self.sessions[i];
            if i != s && (o.pinned || o.owner.is_some_and(|x| x != id)) {
                continue;
            }
            rows.extend(o.deck.overseers(&o.app, &o.db, &o.name, &self.configs.base));
        }
        rows
    }
    /// Sessions in the database no window has open, latest first, for the
    /// board's Recent section.
    fn recent(&self, s: usize) -> Vec<overseers::Recent> {
        let open: Vec<&str> = self.sessions.iter().map(|o| o.name.as_str()).collect();
        let rows = self.sessions[s].db.sessions().unwrap_or_default();
        rows.into_iter()
            .filter(|r| !open.contains(&r.name.as_str()))
            .filter_map(|r| {
                let project = PathBuf::from(r.homes.first().or(r.projects.first())?);
                project.is_dir().then(|| overseers::Recent {
                    elsewhere: control::elsewhere(&r.name),
                    trusted: harness::trusted(&self.state, &project),
                    session: r.name,
                    project,
                    title: r.title,
                    at: r.at,
                })
            })
            .take(12)
            .collect()
    }
    /// Make window `w` the one being served: resident in its session, its
    /// terminal's colors and config. Returns its session and config key.
    fn enter(&mut self, w: usize) -> Option<(usize, Key)> {
        let s = self.of(w)?;
        self.seat(s, w);
        let win = &self.windows[w];
        theme::use_profile(&win.profile);
        let key = self.configs.key(
            &win.profile,
            self.sessions[s].skip || self.configs.skip_flag,
        );
        let o = &mut self.sessions[s];
        o.app.width = win.size.0;
        o.app.height = win.size.1;
        o.app.generation = self.configs.generation;
        o.app.config_error.clone_from(&self.configs.error);
        Some((s, key))
    }
    fn render(&mut self, w: usize) -> Result<()> {
        if let Io::Local(_) = &self.windows[w].io {
            let (cols, rows) = crossterm::terminal::size()?;
            self.windows[w].size = (cols, rows);
        }
        let Some((s, key)) = self.enter(w) else {
            return Ok(());
        };
        let id = self.windows[w].id;
        let (list, attention) = self.list_sessions(s, id);
        // Every other open session's threads and requests, for the left pane:
        // all repos from one place. A Neovim-pinned session stays its own.
        let mut rows = vec![];
        let mut asks = vec![];
        for (i, o) in self.sessions.iter().enumerate() {
            if i == s || o.pinned || o.owner.is_some_and(|x| x != id) {
                continue;
            }
            let mut r = o.deck.rows(&o.app, &o.db);
            for t in &mut r {
                t.session = Some(o.name.clone());
                t.active = false;
            }
            rows.extend(r);
            asks.extend(o.deck.asks(&o.app, &o.name));
        }
        self.sessions[s].deck.others = rows;
        self.sessions[s].deck.others_inbox = asks;
        // The overseers board, and a menu opened over it, show every project.
        if self.sessions[s].app.board_shown() {
            let rows = self.overseer_rows(s, id);
            let count = self.sessions.len();
            let stale = {
                let b = &self.sessions[s].app.overseers;
                b.stale || b.seen != count
            };
            let recent = stale.then(|| self.recent(s));
            let b = &mut self.sessions[s].app.overseers;
            if let Some(r) = recent {
                b.recent = r;
                b.stale = false;
                b.seen = count;
            }
            b.set_rows(rows);
        }
        let others_here = self
            .windows
            .iter()
            .enumerate()
            .any(|(i, x)| i != w && !x.gone && x.session == self.windows[w].session);
        let cfg = self.configs.get(key);
        let win = &mut self.windows[w];
        let o = &mut self.sessions[s];
        o.app.vim = cfg.vim;
        o.app.board.refresh(&o.db)?;
        win.dirty = false;
        // Docs run beside the build: in their lane, or in the side pane.
        if (o.app.lane == input::Lane::Docs || o.app.docs_beside) && win.focused {
            let preset = cfg.docs.as_ref().filter(|_| o.app.config_error.is_empty());
            match o.app.docs.sync(&o.db, preset) {
                Ok(more) => win.dirty = more,
                Err(e) => {
                    o.app.docs.stop();
                    o.app.notice = e.to_string();
                }
            }
        } else if o.app.docs.session.is_some() && !others_here {
            o.app.docs.suspend();
        }
        o.app.checkpoint.clone_from(&o.db.checkpoint);
        o.app.refresh_skip(cfg);
        o.deck.describe(&mut o.app, win.size.1);
        o.app.sessions = list;
        if o.app.attention.is_empty() {
            o.app.attention = attention;
        }
        match &mut win.io {
            Io::Local(t) => paint(t, &mut o.deck, &mut o.app, &o.db, cfg)?,
            Io::Remote(r) => {
                if win.outside.is_none() {
                    paint(r.terminal(), &mut o.deck, &mut o.app, &o.db, cfg)?;
                    // A client behind gets the whole screen at the next chance.
                    win.dirty |= r.flush();
                }
            }
        }
        Ok(())
    }
    fn render_all(&mut self) -> Result<()> {
        for w in 0..self.windows.len() {
            if self.windows[w].dirty && !self.windows[w].gone {
                self.render(w)?;
            }
        }
        Ok(())
    }
    /// Each session's socket answers for that session; a Neovim window's own
    /// requests (its `hello`, palette and bridge) answer for that window,
    /// in whichever session it shows now.
    fn control(&mut self) -> Result<()> {
        let names = self.names();
        let mut mail = vec![];
        for s in 0..self.sessions.len() {
            for _ in 0..32 {
                match self.sessions[s].rx.try_recv() {
                    Ok(m) => mail.push((s, m)),
                    Err(_) => break,
                }
            }
        }
        for (s, (req, reply)) in mail {
            if reply.is_closed() {
                continue;
            }
            let window = req.addressed().and_then(|k| {
                self.windows
                    .iter()
                    .position(|w| !w.gone && w.key.as_deref() == Some(k))
            });
            let (s, instance) = match window {
                Some(w) => {
                    let Some(at) = self.of(w) else {
                        continue;
                    };
                    self.seat(at, w);
                    (at, self.windows[w].key.clone().unwrap_or_default())
                }
                None => (s, self.instance.clone()),
            };
            let resident = self.sessions[s].resident;
            let win = self.windows.iter().find(|w| Some(w.id) == resident);
            let height = win.map_or(self.sessions[s].app.height, |w| w.size.1);
            let skip = self.sessions[s].skip || self.configs.skip_flag;
            let key = match win {
                Some(w) => {
                    theme::use_profile(&w.profile);
                    self.configs.key(&w.profile, skip)
                }
                None if self.configs.service => (false, false, skip),
                None => BASE,
            };
            let cfg = self.configs.get(key);
            let o = &mut self.sessions[s];
            let was = o.db.live();
            let revision = o.app.editor.revision;
            let mut response = control::route(
                req,
                &mut o.app,
                cfg,
                &mut o.db,
                &o.name,
                &instance,
                &mut o.deck,
            );
            let mut changed = response["result"].get("state").is_some();
            if response["result"].get("draft_bytes").is_some() {
                o.deck.describe(&mut o.app, height);
                let r = &mut response["result"];
                r["background"] = o.deck.status();
                r["tab"] = o.app.tab.into();
                r["tabs"] = o.app.tabs.into();
                r["visible"] = o.app.visible.into();
                r["pending_total"] = o.app.total_pending.into();
                r["notifications"] = o.app.notifications.into();
                r["sessions"] = names.clone();
                r["service"] = service().into();
            }
            o.app.sync_work(&mut o.db)?;
            let _ = reply.send(response);
            changed |= was != o.db.live() || revision != o.app.editor.revision;
            if changed {
                self.touch(s);
                self.touch_boards();
            }
        }
        Ok(())
    }
    /// One input event for window `w`.
    pub async fn event(&mut self, w: usize, event: Event) -> Result<()> {
        let Some((s, key)) = self.enter(w) else {
            return Ok(());
        };
        let cfg = self.configs.get(key);
        let win = &mut self.windows[w];
        let o = &mut self.sessions[s];
        o.app.vim = cfg.vim;
        win.dirty = true;
        match event {
            Event::Key(k) => {
                let result = match o.deck.side_key(k, &mut o.app, &mut o.db) {
                    Ok(true) => Ok(()),
                    Ok(false) => o.app.key(k, cfg, &mut o.db),
                    Err(e) => Err(e),
                };
                // A slash command can change the composer and switch focus.
                o.app.sync_work(&mut o.db)?;
                if let Err(e) = result.and_then(|_| o.deck.apply(&mut o.app, &mut o.db, cfg)) {
                    o.app.notice = e.to_string()
                }
            }
            Event::Paste(text) => o.app.paste(text),
            Event::FocusGained => win.focused = true,
            change @ (Event::FocusLost | Event::Resize(..)) => {
                if let Event::Resize(cols, rows) = change {
                    win.size = (cols, rows);
                    o.app.width = cols;
                    o.app.height = rows;
                    if let Io::Remote(r) = &mut win.io {
                        r.resize(cols, rows);
                    }
                } else {
                    win.focused = false;
                    o.app.docs.suspend();
                }
                o.app.docs.confirm = false;
                o.app.board.confirm = None;
                o.app.overseers.blur();
                o.app.cancel();
                o.app.card.visible = false;
                if o.app.mode == Mode::Confirm {
                    o.app.after_trust = None;
                    o.app.close_confirm();
                } else if matches!(o.app.mode, Mode::Fork | Mode::Review | Mode::Decision(_)) {
                    o.app.mode = o.app.previous
                } else if o.app.mode == Mode::Question {
                    // The answers stay; a confirmation is asked again.
                    o.app.card.confirm = None
                }
            }
            _ => (),
        }
        o.app.sync_work(&mut o.db)?;
        if o.app.reload {
            o.app.reload = false;
            self.reload_now = true;
        }
        self.touch(s);
        if let Some(command) = self.sessions[s].app.overseers.command.take() {
            self.oversee(w, s, command).await;
        }
        if let Some(name) = self.sessions[s].app.switch.take() {
            let to = self.sessions[s].app.switch_to.take();
            self.switch(w, s, name, to).await;
        }
        Ok(())
    }
    /// What window `w`'s overseers board asked for (overseers::Command); `s`
    /// is the window's session.
    async fn oversee(&mut self, w: usize, s: usize, command: overseers::Command) {
        use overseers::Command;
        let notice = match command {
            Command::Prompt {
                targets,
                text,
                trust,
            } => self.prompt_all(w, targets, &text, &trust).await,
            Command::Interrupt(t) => match self.find(&t.session) {
                Some(i) => {
                    let o = &mut self.sessions[i];
                    let thread = t.thread.clone().unwrap_or_default();
                    match o.deck.interrupt(&mut o.app, &mut o.db, &thread) {
                        Ok(_) => format!("Stopped {} #{} and its subagents", t.session, t.tab),
                        Err(e) => e.to_string(),
                    }
                }
                None => format!("{} isn't open", t.session),
            },
            Command::Go { target, review } => {
                self.go(w, s, target, review).await;
                return;
            }
            Command::Open(path) => self
                .open_folder(w, &path)
                .await
                .unwrap_or_else(|e| e.to_string()),
        };
        if let Some(i) = self.of(w) {
            self.sessions[i].app.overseers.notice = notice;
        }
        self.touch_all();
    }
    /// Send `text` to each target's orchestrator, opening the sessions not
    /// open yet and trusting `trust` first. Says what happened.
    async fn prompt_all(
        &mut self,
        w: usize,
        targets: Vec<overseers::Target>,
        text: &str,
        trust: &[PathBuf],
    ) -> String {
        let mut failed = vec![];
        for p in trust {
            match harness::trust(&self.state, p) {
                Ok(()) => {
                    let claude = self.configs.base.claude.clone();
                    for o in &mut self.sessions {
                        o.deck.each(&mut o.app, &o.db, |_, a| {
                            if a.project == *p {
                                a.options.get_or_insert_with(|| claude.clone());
                            }
                        });
                    }
                }
                Err(e) => failed.push(format!("{}: {e}", harness::short(p))),
            }
        }
        let (mut sent, mut queued) = (vec![], vec![]);
        for t in targets {
            let name = match &t.thread {
                Some(_) => format!("{} #{}", t.session, t.tab),
                None => t.session.clone(),
            };
            let i = match self.find(&t.session) {
                Some(i) => i,
                None => match self.open_listed(&t.session, w).await {
                    Ok(i) => i,
                    Err(e) => {
                        failed.push(format!("{name}: {e}"));
                        continue;
                    }
                },
            };
            let key = (
                false,
                false,
                self.sessions[i].skip || self.configs.skip_flag,
            );
            let key = if self.configs.service { key } else { BASE };
            let cfg = self.configs.get(key);
            let o = &mut self.sessions[i];
            let thread = t
                .thread
                .clone()
                .unwrap_or_else(|| o.deck.orchestrator(&o.app, &o.db));
            match o
                .deck
                .submit(&mut o.app, &mut o.db, cfg, &thread, text, None)
            {
                Ok(v) if v["state"] == "queued" => queued.push(name),
                Ok(_) => sent.push(name),
                Err((_, m)) => failed.push(format!("{name}: {m}")),
            }
        }
        let mut said = vec![];
        if !sent.is_empty() {
            said.push(format!("Sent to {}", sent.join(", ")));
        }
        if !queued.is_empty() {
            said.push(format!("waits for the turn in {}", queued.join(", ")));
        }
        said.extend(failed);
        said.join(" · ")
    }
    /// Take window `w` from session `s` to `target`'s thread, reviewing its
    /// request; the board closes as it goes.
    async fn go(&mut self, w: usize, s: usize, target: overseers::Target, review: bool) {
        {
            let a = &mut self.sessions[s].app;
            a.mode = a.overseers.back;
            if a.mode == Mode::Draft {
                a.focus_composer();
            }
        }
        if target.session == self.sessions[s].name {
            let o = &mut self.sessions[s];
            if o.deck.open_thread(target.tab, &mut o.app, &mut o.db)
                && review
                && o.app.front().is_some()
            {
                o.app.mode = Mode::Normal;
                let cfg = config::Config::default();
                if let Err(e) = o.app.dispatch(Action::ReviewRequest, &cfg, &mut o.db) {
                    o.app.notice = e.to_string();
                }
            }
        } else {
            self.switch(w, s, target.session, Some((target.tab, review)))
                .await;
        }
        self.touch_all();
    }
    /// Open `path` as a new session, as `koyori` launched there would, and
    /// put the board's cursor on it.
    async fn open_folder(&mut self, w: usize, path: &Path) -> Result<String> {
        let root = path
            .canonicalize()
            .with_context(|| format!("No folder {}", path.display()))?;
        ensure!(root.is_dir(), "{} isn't a folder", root.display());
        let select = |host: &mut Self, name: String| {
            if let Some(i) = host.of(w) {
                let b = &mut host.sessions[i].app.overseers;
                b.select = Some(name);
                b.stale = true;
            }
        };
        if let Some(name) = self
            .sessions
            .iter()
            .find(|o| o.deck.project(&o.app, &o.db).as_ref() == Some(&root))
            .map(|o| o.name.clone())
        {
            select(self, name.clone());
            return Ok(format!("{name} is open here"));
        }
        let name = self.fresh_name(&root)?;
        let launch = Launch {
            cwd: root.clone(),
            session: Some(name.clone()),
            checkpoints: self.windows[w].launch.checkpoints,
            untracked: self.windows[w].launch.untracked,
            ..Default::default()
        };
        let i = self.open(&launch, None).await?;
        let trusted = self.sessions[i].app.options.is_some();
        select(self, name.clone());
        Ok(format!(
            "Opened {name} · {}{}",
            harness::short(&root),
            if trusted || self.sessions[i].app.route == Provider::Fake {
                ""
            } else {
                " · sending there asks to trust it"
            }
        ))
    }
    /// A session name for a folder: its own name, made valid, with `-2`,
    /// `-3`… where another project's session has it.
    fn fresh_name(&self, root: &Path) -> Result<String> {
        let base: String = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .take(40)
            .collect();
        let base = if valid_session(&base) {
            base
        } else {
            "project".into()
        };
        let known = match self.sessions.first() {
            Some(o) => o.db.sessions()?,
            None => vec![],
        };
        for n in 1..100 {
            let name = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            if !valid_session(&name) || self.find(&name).is_some() || control::elsewhere(&name) {
                continue;
            }
            match known.iter().find(|s| s.name == name) {
                Some(s) if !s.homes.iter().any(|p| Path::new(p) == root) => continue,
                _ => return Ok(name),
            }
        }
        anyhow::bail!("No free session name for {}", root.display())
    }
    /// Window `w` moves from session `s` to session `name`, live: to thread
    /// `to.0` there if given, reviewing its request if `to.1`.
    async fn switch(&mut self, w: usize, s: usize, name: String, to: Option<(usize, bool)>) {
        let id = self.windows[w].id;
        let found = if self.sessions[s].pinned {
            Err(anyhow::anyhow!(
                "This koyori belongs to a Neovim session; use :KoyoriReopen"
            ))
        } else if name == self.sessions[s].name {
            Ok(None)
        } else if let Some(i) = self.find(&name) {
            if self.sessions[i].owner.is_some_and(|o| o != id) {
                Err(anyhow::anyhow!("{name} belongs to a Neovim window"))
            } else {
                Ok(Some(i))
            }
        } else {
            self.open_listed(&name, w).await.map(Some)
        };
        let i = match found {
            Err(e) => {
                self.sessions[s].app.notice = e.to_string();
                return;
            }
            Ok(None) => {
                self.sessions[s].app.notice = format!("Already in {name}");
                return;
            }
            Ok(Some(i)) => i,
        };
        // These belong to the window, not a session.
        self.sessions[s].app.bridge.invalidate_edit();
        let (shown, folded) = {
            let o = &mut self.sessions[s];
            let side = &mut o.deck.side;
            if side.focus != side::Pane::Center {
                side.focus = side::Pane::Center;
                o.app.mode = side.back;
            }
            (side.shown, side.folded.clone())
        };
        // As when the terminal loses focus.
        self.sessions[s].app.docs.suspend();
        let left = {
            let o = &self.sessions[s];
            (o.name.clone(), o.deck.summary(&o.app, &o.db, false).0)
        };
        self.unseat(s);
        self.windows[w].session = name.clone();
        self.seat(i, w);
        let o = &mut self.sessions[i];
        // The panes stay as the user set them; focus leaves them.
        o.deck.side.shown = shown;
        o.deck.side.folded = folded;
        o.app.notice = if left.1 > 0 {
            format!("Session {name} · {} keeps running", left.0)
        } else {
            format!("Session {name}")
        };
        if let Some((n, review)) = to
            && o.deck.open_thread(n, &mut o.app, &mut o.db)
            && review
            && o.app.front().is_some()
        {
            o.app.mode = Mode::Normal;
            let cfg = config::Config::default();
            if let Err(e) = o.app.dispatch(Action::ReviewRequest, &cfg, &mut o.db) {
                o.app.notice = e.to_string();
            }
        }
        // Files, the shell and diffs take the thread's project anyway; a
        // standalone koyori also moves its working directory there.
        if !service()
            && !o.app.project.as_os_str().is_empty()
            && env::current_dir().ok().as_ref() != Some(&o.app.project)
            && let Err(e) = env::set_current_dir(&o.app.project)
        {
            o.app.notice = format!("{}: {e}", o.app.project.display());
        }
        self.touch_all();
    }
    /// What happens after window `w`'s event: a job for its terminal, or quit.
    /// Returns the job for a local window to run itself.
    pub fn after(&mut self, w: usize) -> Result<Option<input::Outside>> {
        let Some(s) = self.of(w) else {
            return Ok(None);
        };
        let o = &mut self.sessions[s];
        if let Some(job) = o.app.suspend.take() {
            match o.app.begin_outside(job) {
                Ok(job) => return Ok(Some(job)),
                Err(e) => o.app.notice = e.to_string(),
            }
        }
        if o.app.exit {
            o.app.exit = false;
            if service() {
                self.quit_window(w);
            } else {
                self.exit = true;
            }
        }
        Ok(None)
    }
    /// The job a window's terminal ran came back.
    pub fn finished(&mut self, w: usize, job: input::Outside, result: Result<String>) {
        let Some((s, _)) = self.enter(w) else {
            return;
        };
        let o = &mut self.sessions[s];
        if let Err(e) = o.app.end_outside(job, result) {
            o.app.notice = e.to_string();
        }
        let _ = o.app.sync_work(&mut o.db);
        self.windows[w].dirty = true;
    }
    /// Expire chords of the windows resident in their sessions.
    fn chords(&mut self) {
        for w in &mut self.windows {
            if let Some(o) = self.sessions.iter_mut().find(|o| o.name == w.session)
                && o.resident == Some(w.id)
                && expire(&mut o.app)
            {
                w.dirty = true;
            }
        }
    }
    /// Everything stops: each session's turns, shells and Docs.
    pub fn stop(&mut self) -> Result<()> {
        let mut stopped = Ok(());
        for o in &mut self.sessions {
            stopped = stopped.and(o.deck.stop(&mut o.app, &mut o.db));
        }
        stopped
    }
    /// Running turns in every open session.
    pub fn running(&self) -> usize {
        self.sessions
            .iter()
            .map(|o| o.deck.summary(&o.app, &o.db, false).0)
            .sum()
    }
    /// One pass of the loop, without waiting: config, work, frames, sockets.
    pub fn step(&mut self) -> Result<()> {
        let now = Instant::now();
        if std::mem::take(&mut self.reload_now) || now >= self.reload {
            self.reload_config(now);
        }
        self.chords();
        self.advance(now)?;
        // opencode's animations step every 40 ms at the fastest (the scanner).
        if now >= self.frame {
            self.frame = now + Duration::from_millis(40);
            self.animate();
        }
        self.render_all()?;
        self.control()?;
        Ok(())
    }
    /// The loop of a standalone koyori: its own terminal is window 0, and
    /// `typed` what it was sent while it answered for its colors (probe.rs).
    pub async fn run_local(&mut self, typed: Vec<Event>) -> Result<()> {
        use crossterm::event;
        let mut typed = std::collections::VecDeque::from(typed);
        use tokio::signal::unix::{SignalKind, signal};
        let mut hup = signal(SignalKind::hangup())?;
        let mut term = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        // crossterm 0.29 spins forever reading a terminal that has gone away, so the
        // select! below would never see SIGHUP. Leave anyway after a grace period.
        for kind in [SignalKind::hangup(), SignalKind::terminate()] {
            let mut stop = signal(kind)?;
            tokio::spawn(async move {
                stop.recv().await;
                tokio::time::sleep(Duration::from_secs(5)).await;
                std::process::exit(129);
            });
        }
        let watch_tty = unsafe { libc::isatty(0) } == 1;
        while !self.exit {
            self.step()?;
            for _ in 0..64 {
                if watch_tty && hung_up() {
                    self.exit = true;
                    break;
                }
                let e = match typed.pop_front() {
                    Some(e) => e,
                    None if event::poll(Duration::ZERO)? => event::read()?,
                    None => break,
                };
                self.event(0, e).await?;
                if let Some(job) = self.after(0)? {
                    let result = {
                        let Some(s) = self.of(0) else { break };
                        let project = self.sessions[s].app.project.clone();
                        let Io::Local(screen) = &mut self.windows[0].io else {
                            break;
                        };
                        outside(screen, || job.run(&project))
                    };
                    self.finished(0, job, result);
                    // Ctrl-C inside the editor or installer also reached this process
                    // group; a fresh listener ignores it instead of quitting.
                    interrupt = signal(SignalKind::interrupt())?;
                    break;
                }
                // Keys after a config write wait for the reload at the loop's top.
                if self.exit || self.reload_now {
                    break;
                }
            }
            tokio::select! {_=hup.recv()=>break,_=term.recv()=>break,_=interrupt.recv()=>break,_=tokio::time::sleep(Duration::from_millis(16))=>()}
        }
        self.stop()
    }
}
