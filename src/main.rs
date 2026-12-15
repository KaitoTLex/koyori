mod agents;
mod anim;
mod art;
mod bridge;
mod catalog;
#[cfg(test)]
mod checks;
mod child;
mod config;
mod control;
mod docs;
mod fixture;
mod input;
mod loader;
mod mcp;
mod provider;
mod question;
mod review;
mod roster;
mod side;
mod wire;
use provider::Provider;
mod tabs;
mod theme;
mod ui;
mod vim;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use crossterm::{
    event::{self, Event},
    execute, terminal,
};
use engine::Store;
use input::{App, Mode};
use std::{
    env,
    io::stdout,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
macro_rules! actions {($($variant:ident=>$name:literal),*)=>{
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum Action{$($variant),*}
const ACTIONS:&[&str]=&[$($name),*];
impl Action{fn name(self)->&'static str{match self{$(Self::$variant=>$name),*}}
fn query(self)->bool{matches!(self,Self::Hello|Self::Status|Self::Actions)}}
fn lookup(name:&str)->Result<Action>{match name{"q"|"q!"|"qa"|"qa!"|"quit!"=>Ok(Action::Quit),"docs"=>Ok(Action::ToggleDocs),"subagent"|"spawn"=>Ok(Action::Dispatch),"worktrees"=>Ok(Action::Projects),"model"|"models"=>Ok(Action::PickHarness),"new"=>Ok(Action::NewTab),"exit"=>Ok(Action::Quit),"editor"=>Ok(Action::EditPrompt),"next"=>Ok(Action::NextTab),"previous"|"prev"=>Ok(Action::PrevTab),$($name=>Ok(Action::$variant),)*_=>anyhow::bail!("Unknown command · ctrl+p lists them")}}
}}
actions!(Hello=>"hello",Actions=>"actions",Status=>"status",Compose=>"compose",Append=>"append",OpenLine=>"open-line",Newline=>"newline",Send=>"send",Command=>"command",Help=>"help",Interrupt=>"interrupt",Quit=>"quit",Top=>"top",Bottom=>"bottom",Up=>"up",Down=>"down",Edit=>"edit-normal",Redo=>"edit-redo",PickHarness=>"harness",ReviewRequest=>"review",Projects=>"projects",Diff=>"diff",Worktree=>"worktree",Recover=>"recover",Files=>"files",Terminal=>"terminal",Todos=>"todos",Activity=>"activity",Inbox=>"inbox",Dequeue=>"dequeue",ToggleDocs=>"toggle-docs",
Handoff=>"handoff",NewTab=>"new-thread",NextTab=>"next-tab",PrevTab=>"previous-tab",LeftPane=>"focus-left",RightPane=>"focus-right",Above=>"focus-up",Below=>"focus-down",Vertical=>"vsplit",Horizontal=>"split",CloseView=>"close-view",Equal=>"equalize",
Commands=>"commands",Connect=>"connect",EditPrompt=>"edit-prompt",PageDown=>"page-down",PageUp=>"page-up",Trust=>"trust",
Agents=>"agents",Dispatch=>"dispatch",Permissions=>"permissions",ClearInbox=>"clear",Project=>"project",PaneLeft=>"pane-left",PaneRight=>"pane-right",PaneUp=>"pane-up",PaneDown=>"pane-down",Sidebar=>"sidebar",NextLane=>"next-lane",PrevLane=>"previous-lane",BuildLane=>"build",PlanLane=>"plan",Nuke=>"nuke",Effort=>"effort",Sessions=>"sessions");
mod files;
mod gates;
mod harness;
mod menu;
mod organize;
mod pane;
#[derive(Parser)]
#[command(
    version,
    about = "koyori · drives the agent CLIs you already have (Claude Code, Codex, Antigravity and DeepSeek Harness, found automatically)"
)]
struct Cli {
    /// Open this project directory (one per instance)
    #[arg(long)]
    project: Option<PathBuf>,
    /// Trust local Git metadata and save tracked files under refs/koyori (not secret; ignored untracked files and known sensitive names excluded)
    #[arg(long)]
    checkpoints: bool,
    /// Also persist nonignored untracked files. Audit for secrets first.
    #[arg(long, requires = "checkpoints")]
    include_untracked: bool,
    /// Harness for the first thread. Default: config `harness`, else the first ready agent in the boot order (/agents), else the offline Fake
    #[arg(long, value_enum, env = "KOYORI_HARNESS")]
    harness: Option<Provider>,
    /// Configured gateway for trusted Claude (requires a declared model)
    #[arg(long, requires = "model")]
    route: Option<String>,
    #[arg(long, requires = "route")]
    model: Option<String>,
    /// Trust this folder without asking: harness CLI, its settings, hooks and login, plus the local shell
    #[arg(long)]
    trust_workspace: bool,
    /// Let agents edit files and run commands without permission prompts (each CLI's bypass mode). Same as the `dangerously_skip_permissions` setting
    #[arg(long)]
    dangerously_skip_permissions: bool,
    // Fixed switch: ToggleTerm uses a shell. Never interpolate the reviewed values.
    #[arg(long, hide = true, requires = "trust_workspace", conflicts_with_all = ["route", "model", "project"])]
    editor_gateway: bool,
    #[arg(long, hide = true, conflicts_with = "project")]
    editor_session: bool,
    #[arg(long, env = "KOYORI_SESSION", global = true)]
    session: Option<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}
#[derive(Subcommand)]
enum HarnessCmd {
    /// Show which harness CLIs were found (config path, ~/.local/bin, known dirs, PATH)
    List,
    /// Run a harness's official installer after confirmation
    Install {
        name: String,
        /// Skip the confirmation prompt
        #[arg(long)]
        yes: bool,
    },
}
#[derive(Subcommand)]
enum Cmd {
    /// Inspect decoded keys without starting a session
    Keys,
    /// Find or install harness CLIs (claude, agy, codex, dsh, opencode)
    Harness {
        #[command(subcommand)]
        cmd: Option<HarnessCmd>,
    },
    /// Passive Claude discovery only (no launch or gateway probes)
    HarnessDoctor,
    /// List route models (15-minute metadata cache)
    Models {
        route: Option<String>,
    },
    /// Show configured gateways without network or key access
    Routes {
        route: Option<String>,
    },
    /// Probe configured gateway catalogs and health via GET
    Doctor {
        route: Option<String>,
    },
    Hello,
    Ls,
    Tail {
        #[arg(long)]
        after: Option<String>,
        #[arg(long)]
        thread: Option<String>,
    },
    Status {
        #[arg(long)]
        thread: Option<String>,
    },
    Inbox {
        #[arg(long)]
        cursor: Option<String>,
    },
    Actions,
    Action {
        #[arg(long)]
        id: Option<String>,
        name: String,
        #[arg(default_value = "{}")]
        args: String,
    },
}
fn home(key: &str, suffix: &str) -> Result<PathBuf> {
    if let Some(path) = env::var_os(key) {
        let p = PathBuf::from(path);
        ensure!(p.is_absolute(), "relative XDG path");
        Ok(p)
    } else {
        Ok(PathBuf::from(env::var_os("HOME").context("HOME unset")?).join(suffix))
    }
}
struct Restore;
/// Kitty's keyboard protocol keeps Shift/Ctrl/Alt-Enter apart from Enter.
static KITTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Terminals known to speak it (others ignore the request, but stay out of
/// Neovim and multiplexers, which own the outer keyboard).
fn kitty_keys() -> bool {
    env::var_os("NVIM").is_none()
        && theme::wrappers().is_empty()
        && (env::var_os("KITTY_WINDOW_ID").is_some()
            || env::var("TERM").is_ok_and(|t| {
                ["kitty", "foot", "ghostty", "alacritty"]
                    .iter()
                    .any(|n| t.contains(n))
            })
            || env::var("TERM_PROGRAM").is_ok_and(|p| matches!(p.as_str(), "WezTerm" | "ghostty")))
}
fn enter_tui() -> std::io::Result<()> {
    execute!(
        stdout(),
        terminal::EnterAlternateScreen,
        terminal::Clear(terminal::ClearType::All),
        event::EnableBracketedPaste,
        event::EnableFocusChange
    )?;
    if KITTY.load(std::sync::atomic::Ordering::Relaxed) {
        execute!(
            stdout(),
            event::PushKeyboardEnhancementFlags(
                event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            )
        )?;
    }
    Ok(())
}
fn leave_tui() {
    if KITTY.load(std::sync::atomic::Ordering::Relaxed) {
        let _ = execute!(stdout(), event::PopKeyboardEnhancementFlags);
    }
    let _ = execute!(
        stdout(),
        event::DisableFocusChange,
        event::DisableBracketedPaste,
        crossterm::cursor::Show,
        terminal::LeaveAlternateScreen
    );
    let _ = terminal::disable_raw_mode();
}
impl Drop for Restore {
    fn drop(&mut self) {
        leave_tui()
    }
}
/// The terminal on stdin was closed (e.g. the parent editor quit).
fn hung_up() -> bool {
    let mut fd = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut fd, 1, 0) } > 0;
    ready && fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}
/// Hand the terminal to an external program (editor, installer), then redraw.
fn outside(
    screen: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
    app: &mut App,
    job: input::Suspend,
) {
    leave_tui();
    let result = app.run_outside(job);
    let _ = terminal::enable_raw_mode();
    let _ = enter_tui();
    // Not screen.clear(): it asks the terminal for the cursor position and can
    // stall for seconds. Blank the diff base so the next draw repaints all.
    screen.swap_buffers();
    if let Err(e) = result {
        app.notice = e.to_string();
    }
}
fn main() -> Result<()> {
    if env::args_os().skip(1).eq(["mcp"]) {
        return mcp::serve();
    }
    if env::args_os()
        .skip(1)
        .take(2)
        .eq(["--trust-workspace", "--turn-worker"])
    {
        return child::supervise();
    }
    if env::args_os().skip(1).eq(["--docs-fixture"]) {
        fixture::run()
    }
    // Before starting runtime threads, restrict every state and socket creation.
    unsafe {
        libc::umask(0o077);
    }
    if env::args_os()
        .skip(1)
        .eq(["--trust-workspace", "--pty-worker"])
    {
        return pane::supervise();
    }
    // Strip the launch capability before spawning threads or subprocesses.
    let token = env::var("KOYORI_EDITOR_TOKEN").ok();
    let selection = env::var("KOYORI_EDITOR_GATEWAY").ok();
    let binding = env::var("KOYORI_EDITOR_SESSION").ok();
    unsafe {
        env::remove_var("KOYORI_EDITOR_SESSION");
        env::remove_var("KOYORI_EDITOR_TOKEN");
        env::remove_var("KOYORI_EDITOR_GATEWAY");
    }
    let mut cli = Cli::parse();
    if cli.editor_gateway {
        ensure!(
            cli.cmd.is_none()
                && cli.harness == Some(Provider::Claude)
                && token
                    .as_ref()
                    .is_some_and(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())),
            "expected Claude editor launch"
        );
        let (root, route, model): (String, String, String) =
            serde_json::from_str(&selection.context("missing editor selection")?)?;
        ensure!(
            env::current_dir()?.canonicalize()?.to_str() == Some(&root),
            "editor project changed"
        );
        cli.route = Some(route);
        cli.model = Some(model);
    }
    let named = if cli.editor_session {
        let (session, root, reopen, nonce): (String, String, bool, String) =
            serde_json::from_str(&binding.context("missing editor session")?)?;
        ensure!(
            cli.cmd.is_none()
                && cli.trust_workspace == cli.editor_gateway
                && cli.session.as_ref() == Some(&session)
                && !session.starts_with('-')
                && env::current_dir()?.canonicalize()?.to_str() == Some(&root)
                && token
                    .as_ref()
                    .is_some_and(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
                && nonce.len() == 32
                && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid editor launch"
        );
        Some((reopen, nonce))
    } else {
        None
    };
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(run(token, cli, named))
}
/// A session name: 1 to 48 of `A-Za-z0-9._-`, not `.` or `..`.
fn valid_session(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
/// A session open behind the one on screen: its turns keep running and its
/// socket answers for it.
struct Open {
    name: String,
    _guard: control::Guard,
    rx: tokio::sync::mpsc::Receiver<control::Mail>,
    app: App,
    db: Store,
    deck: tabs::Deck,
    /// Its open thread finished a turn while it was in the background.
    unread: bool,
}
/// Open session `name` beside the one on screen, as a launch with
/// `--session name` would: its thread 1 in its own project (the open
/// thread's for a new session), then its other threads.
async fn open_session(
    name: &str,
    here: &App,
    db: &Store,
    cfg: &config::Config,
    base: &Path,
    checkpoints: (bool, bool),
    harness: Option<Provider>,
) -> Result<Open> {
    ensure!(valid_session(name), "choose a valid session name");
    ensure!(
        !control::elsewhere(name),
        "{name} is open in another koyori"
    );
    let homes = db
        .sessions()?
        .into_iter()
        .find(|s| s.name == name)
        .map(|s| s.homes)
        .unwrap_or_default();
    let project = homes
        .iter()
        .map(PathBuf::from)
        .find(|p| *p == here.project)
        .or_else(|| homes.iter().map(PathBuf::from).find(|p| p.is_dir()))
        .unwrap_or_else(|| here.project.clone());
    let (guard, rx) = control::listen(base.join(format!("{name}.sock"))).await?;
    let mut store = Store::open(
        &here.state,
        project.to_str().context("non-UTF8 project")?,
        name,
    )?;
    store.attach(&here.state, &project, checkpoints.0, checkpoints.1)?;
    let first = roster::ready(cfg).into_iter().next().map(|(_, a)| a);
    let route = harness.or(cfg.harness).unwrap_or_else(|| {
        first
            .as_ref()
            .map_or(Provider::Fake, roster::Agent::provider)
    });
    // Trust is per folder: saved, or given to this launch's own folder.
    let trusted = harness::trusted(&here.state, &project)
        || (here.options.is_some() && here.project == project);
    let mut app = App {
        rules: gates::Rules::load(&project)?,
        route,
        options: trusted.then(|| cfg.claude.clone()),
        embedded: here.embedded,
        in_vim: here.in_vim,
        state: here.state.clone(),
        project: project.clone(),
        session: name.to_owned(),
        vim: cfg.vim,
        ..Default::default()
    };
    if let Some(a) = first.filter(|a| a.provider() == route) {
        app.assign(&a, cfg);
    }
    app.load(&store, cfg)?;
    app.refresh_skip(cfg);
    if app.rules.durable_drafts {
        ensure!(
            !here.state.canonicalize()?.starts_with(&project),
            "keep draft storage outside project"
        );
    }
    app.recover_work(&store)?;
    app.focus_composer();
    let deck = tabs::Deck::open(name, &app, &store, cfg, checkpoints)?;
    Ok(Open {
        name: name.to_owned(),
        _guard: guard,
        rx,
        app,
        db: store,
        deck,
        unread: false,
    })
}
/// The open sessions for the screen and /sessions: this one first, then the
/// others with their running turns and approvals. When this one has nothing
/// to say, the first of them that needs a look does, in the status row.
fn list_sessions(app: &mut App, here: &str, others: &[Open]) {
    app.sessions = vec![(here.to_owned(), 0, 0)];
    for o in others {
        let (running, approvals, attention) = o.deck.summary(&o.app, &o.db, o.unread);
        app.sessions.push((o.name.clone(), running, approvals));
        if app.attention.is_empty()
            && let Some(a) = attention
        {
            app.attention = a;
        }
    }
}
async fn run(token: Option<String>, cli: Cli, named: Option<(bool, String)>) -> Result<()> {
    let gateway = if let (Some(name), Some(model)) = (&cli.route, &cli.model) {
        ensure!(
            cli.cmd.is_none() && cli.harness.unwrap_or(Provider::Claude) == Provider::Claude,
            "a gateway route runs through Claude Code"
        );
        Some(provider::Gateway::select(&config::load()?, name, model)?)
    } else {
        None
    };
    if matches!(cli.cmd, Some(Cmd::Keys)) {
        return config::tester();
    }
    if let Some(p) = cli.project {
        env::set_current_dir(p.canonicalize()?)?;
    }
    if matches!(cli.cmd, Some(Cmd::HarnessDoctor)) {
        return config::load()?.claude.doctor();
    }
    if let Some(Cmd::Harness { cmd }) = &cli.cmd {
        let cfg = config::load()?;
        return match cmd {
            None | Some(HarnessCmd::List) => harness::list(&cfg),
            Some(HarnessCmd::Install { name, yes }) => harness::install_cli(&cfg, name, *yes),
        };
    }
    // Neovim-pinned sessions keep their launch route; trust comes only from their flags.
    ensure!(
        !cli.editor_session
            || match cli.harness.unwrap_or_default() {
                Provider::Fake => true,
                Provider::Claude => cli.trust_workspace,
                Provider::Agy | Provider::Codex | Provider::Dsh => false,
            },
        "editor sessions run Fake, or Claude with --trust-workspace"
    );
    if let Some(Cmd::Routes { route } | Cmd::Doctor { route } | Cmd::Models { route }) = &cli.cmd {
        let config = config::load()?;
        let mut routes = config.gateways;
        if matches!(cli.cmd, Some(Cmd::Doctor { route: None })) && routes.is_empty() {
            return config.claude.doctor();
        }
        if let Some(name) = route {
            ensure!(routes.contains_key(name), "unknown route");
            routes.retain(|n, _| n == name);
        }
        let mut report = std::collections::BTreeMap::new();
        for (name, r) in routes {
            let value = if matches!(cli.cmd, Some(Cmd::Doctor { .. })) {
                r.doctor(&name)?
            } else if matches!(cli.cmd, Some(Cmd::Models { .. })) {
                r.catalog(
                    &name,
                    &home("XDG_CACHE_HOME", ".cache")?.join("koyori/catalogs"),
                )?
            } else {
                r.summary()
            };
            report.insert(name, value);
        }
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }
    let cwd = env::current_dir()?.canonicalize()?;
    let mut session = cli.session.unwrap_or_else(|| {
        cwd.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    ensure!(valid_session(&session), "choose a valid --session");
    let runtime =
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR required")?);
    control::private(&runtime, false)?;
    let base = runtime.join("koyori");
    if matches!(cli.cmd, Some(Cmd::Ls)) && !base.try_exists()? {
        println!("[]");
        return Ok(());
    }
    control::private(&base, cli.cmd.is_none())?;
    let path = base.join(format!("{session}.sock"));
    if let Some(cmd) = cli.cmd {
        let mut request = engine::id();
        let (name, args) = match cmd {
            Cmd::Keys
            | Cmd::HarnessDoctor
            | Cmd::Harness { .. }
            | Cmd::Routes { .. }
            | Cmd::Doctor { .. }
            | Cmd::Models { .. } => {
                unreachable!()
            }
            Cmd::Ls => return control::list(&base).await,
            Cmd::Tail { thread, after } => {
                let mut args = serde_json::json!({});
                if let Some(t) = thread {
                    args["thread"] = t.into()
                }
                if let Some(n) = after {
                    args["after"] = n.into()
                }
                ("tail".into(), args.to_string())
            }
            Cmd::Hello => ("hello".into(), r#"{"versions":[1]}"#.into()),
            Cmd::Status { thread } => (
                "status".into(),
                thread.map_or_else(
                    || "{}".into(),
                    |t| serde_json::json!({"thread":t}).to_string(),
                ),
            ),
            Cmd::Inbox { cursor } => (
                "inbox".into(),
                cursor.map_or_else(
                    || "{}".into(),
                    |s| serde_json::json!({"cursor":s}).to_string(),
                ),
            ),
            Cmd::Actions => ("actions".into(), "{}".into()),
            Cmd::Action { name, args, id } => {
                if let Some(i) = id {
                    request = i
                };
                (name, args)
            }
        };
        let v = control::call(&path, &name, &args, request)
            .await
            .unwrap_or_else(|_| {
                eprintln!("{{\"code\":\"unavailable\"}}");
                std::process::exit(3)
            });
        if v["ok"] != true {
            eprintln!("{}", v["error"]);
            std::process::exit(match v["error"]["code"].as_str() {
                Some("version_mismatch" | "invalid_args") => 2,
                Some("outcome_unknown") => 5,
                _ => 4,
            })
        }
        println!("{}", v["result"]);
        return Ok(());
    }
    let (mut guard, mut rx) = control::listen(path.clone()).await?;
    control::arm(&path)?;
    let instance = named
        .as_ref()
        .map_or_else(engine::id, |(_, nonce)| nonce.clone());
    let state = home("XDG_STATE_HOME", ".local/state")?.join("koyori");
    control::private(&state, true)?;
    let mut boot = config::load().unwrap_or_default();
    boot.skip_flag = cli.dangerously_skip_permissions;
    let trusted = cli.trust_workspace || (named.is_none() && harness::trusted(&state, &cwd));
    let options = if trusted {
        Some(config::load()?.claude)
    } else {
        None
    };
    // The roster's first ready agent, unless a harness was asked for.
    let first = roster::ready(&boot).into_iter().next().map(|(_, a)| a);
    let provider = match cli.harness {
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
    let route = match (&named, &options) {
        (Some(_), Some(o)) => wire::identity(o, gateway.as_ref())?.1,
        _ => "fake".into(),
    };
    let mut db = Store::open_session(
        &state,
        cwd.to_str().context("non-UTF8 project")?,
        &session,
        named.map(|(reopen, _)| (reopen, route.as_str())),
    )?;
    db.attach(&state, &cwd, cli.checkpoints, cli.include_untracked)?;
    let mut app = App {
        rules: gates::Rules::load(&cwd)?,
        route: provider,
        gateway: gateway.clone(),
        options,
        embedded: env::var_os("NVIM").is_some(),
        in_vim: config::inside_vim(),
        bridge: bridge::Bridge::new(token),
        state: state.clone(),
        project: cwd.clone(),
        session: session.clone(),
        ..Default::default()
    };
    if let Some(a) = first.filter(|a| a.provider() == provider && app.gateway.is_none() && !pinned)
    {
        app.assign(&a, &boot);
    }
    app.load(&db, &boot)?;
    // An explicit harness or route wins over the thread's saved one.
    if cli.harness.is_some() || pinned || cli.route.is_some() {
        let saved = (app.route, app.gateway.clone());
        app.route = provider;
        app.gateway = gateway;
        if saved != (app.route, app.gateway.clone()) {
            app.agent.clear();
            app.model = None;
        }
    }
    app.refresh_skip(&boot);
    if app.rules.durable_drafts {
        ensure!(
            !state.canonicalize()?.starts_with(&cwd),
            "keep draft storage outside project"
        );
    }
    app.recover_work(&db)?;
    app.focus_composer();
    let mut deck = tabs::Deck::open(
        &session,
        &app,
        &db,
        &boot,
        (cli.checkpoints, cli.include_untracked),
    )?;
    // Sessions opened from /sessions, behind the one on screen.
    let mut others: Vec<Open> = vec![];
    let checkpoints = (cli.checkpoints, cli.include_untracked);
    let mut cfg = config::Config::default();
    let mut reload = Instant::now();
    let mut tick = reload;
    let mut frame = reload;
    use tokio::signal::unix::{SignalKind, signal};
    let mut hup = signal(SignalKind::hangup())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    terminal::enable_raw_mode()?;
    KITTY.store(kitty_keys(), std::sync::atomic::Ordering::Relaxed);
    let _restore = Restore;
    enter_tui()?;
    let mut screen = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout()))?;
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
    let mut dirty = true;
    let mut focused = true;
    while !app.exit {
        let now = Instant::now();
        // The Agents screen's own writes apply before the next key, not up to 200 ms later.
        if std::mem::take(&mut app.reload) || now >= reload {
            reload = now + Duration::from_millis(200);
            match config::load() {
                Ok(mut candidate) => {
                    candidate.skip_flag = cli.dangerously_skip_permissions;
                    if cfg != candidate || !app.config_error.is_empty() {
                        if cfg.keys != candidate.keys {
                            app.cancel();
                        }
                        app.generation += 1;
                        app.config_error.clear();
                        cfg = candidate;
                        dirty = true
                    }
                }
                Err(e) => {
                    app.config_error = e.to_string();
                    if cfg.keys.is_empty() {
                        cfg = config::fallback()?
                    }
                    dirty = true
                }
            }
        }
        if let Some(start) = app.since {
            // Leader menus stay open like which-key; short Vim chords (g, gt) expire.
            if !app.pending.starts_with(' ') && start.elapsed() >= Duration::from_millis(900) {
                app.cancel()
            }
            dirty |= start.elapsed() < Duration::from_millis(1000)
        }
        dirty |= deck.advance(&mut app, &mut db, now >= tick, &cfg)?;
        // opencode's animations step every 40 ms at the fastest (the scanner).
        if now >= frame {
            frame = now + Duration::from_millis(40);
            dirty |= deck.animating(&db);
        }
        // Sessions in the background keep working; only what they report redraws.
        for o in &mut others {
            let before = o.deck.summary(&o.app, &o.db, o.unread);
            let live = o.db.live();
            if let Err(e) = o.deck.advance(&mut o.app, &mut o.db, now >= tick, &cfg) {
                app.notice = format!("{}: {e}", o.name);
            }
            o.unread |= live && !o.db.live();
            dirty |= before != o.deck.summary(&o.app, &o.db, o.unread);
        }
        if now >= tick {
            tick = now + Duration::from_millis(120);
        }
        if dirty {
            app.board.refresh(&db)?;
            // Docs run beside the build: in their lane, or in the side pane.
            if (app.lane == input::Lane::Docs || app.docs_beside) && focused {
                let preset = cfg.docs.as_ref().filter(|_| app.config_error.is_empty());
                match app.docs.sync(&db, preset) {
                    Ok(more) => dirty = more,
                    Err(e) => {
                        app.docs.stop();
                        app.notice = e.to_string();
                        dirty = false;
                    }
                }
            } else {
                if app.docs.session.is_some() {
                    app.docs.suspend();
                }
                dirty = false;
            }
            app.checkpoint.clone_from(&db.checkpoint);
            app.refresh_skip(&cfg);
            let (w, h) = terminal::size()?;
            app.width = w;
            deck.describe(&mut app, h);
            list_sessions(&mut app, &session, &others);
            screen.draw(|f| deck.draw(f, &mut app, &db, &cfg))?;
        }
        let names: Vec<&str> = std::iter::once(session.as_str())
            .chain(others.iter().map(|o| o.name.as_str()))
            .collect();
        let names = serde_json::json!(names);
        for _ in 0..32 {
            let Ok((req, reply)) = rx.try_recv() else {
                break;
            };
            let was = db.live();
            let revision = app.editor.revision;
            if reply.is_closed() {
                continue;
            }
            let mut response =
                control::route(req, &mut app, &cfg, &mut db, &session, &instance, &mut deck);
            dirty |= response["result"].get("state").is_some();
            if response["result"].get("draft_bytes").is_some() {
                let r = &mut response["result"];
                r["background"] = deck.status();
                r["tab"] = app.tab.into();
                r["tabs"] = app.tabs.into();
                r["visible"] = app.visible.into();
                r["pending_total"] = app.total_pending.into();
                r["notifications"] = app.notifications.into();
                r["sessions"] = names.clone();
            }
            app.sync_work(&mut db)?;
            let _ = reply.send(response);
            dirty |= was != db.live() || revision != app.editor.revision;
        }
        // Each session's socket answers for that session.
        for o in &mut others {
            for _ in 0..32 {
                let Ok((req, reply)) = o.rx.try_recv() else {
                    break;
                };
                if reply.is_closed() {
                    continue;
                }
                let was = o.db.live();
                let mut response = control::route(
                    req,
                    &mut o.app,
                    &cfg,
                    &mut o.db,
                    &o.name,
                    &instance,
                    &mut o.deck,
                );
                if response["result"].get("draft_bytes").is_some() {
                    o.deck.describe(&mut o.app, screen.size()?.height);
                    let r = &mut response["result"];
                    r["background"] = o.deck.status();
                    r["tab"] = o.app.tab.into();
                    r["tabs"] = o.app.tabs.into();
                    r["visible"] = o.app.visible.into();
                    r["pending_total"] = o.app.total_pending.into();
                    r["notifications"] = o.app.notifications.into();
                    r["sessions"] = names.clone();
                }
                o.app.sync_work(&mut o.db)?;
                let _ = reply.send(response);
                dirty |= was != o.db.live();
            }
        }
        for _ in 0..64 {
            if watch_tty && hung_up() {
                app.exit = true;
                break;
            }
            if !event::poll(Duration::ZERO)? {
                break;
            }
            dirty = true;
            match event::read()? {
                Event::Key(k) => {
                    let result = match deck.side_key(k, &mut app, &mut db) {
                        Ok(true) => Ok(()),
                        Ok(false) => app.key(k, &cfg, &mut db),
                        Err(e) => Err(e),
                    };
                    // A slash command can change the composer and switch focus.
                    app.sync_work(&mut db)?;
                    if let Err(e) = result.and_then(|_| deck.apply(&mut app, &mut db, &cfg)) {
                        app.notice = e.to_string()
                    }
                    if let Some(name) = app.switch.take() {
                        let found = if pinned {
                            Err(anyhow::anyhow!(
                                "This koyori belongs to a Neovim session; use :KoyoriReopen"
                            ))
                        } else if name == session {
                            Ok(None)
                        } else if let Some(i) = others.iter().position(|o| o.name == name) {
                            Ok(Some(i))
                        } else {
                            let harness = cli.harness;
                            open_session(&name, &app, &db, &cfg, &base, checkpoints, harness)
                                .await
                                .map(|o| {
                                    others.push(o);
                                    Some(others.len() - 1)
                                })
                        };
                        match found {
                            Err(e) => app.notice = e.to_string(),
                            Ok(None) => app.notice = format!("Already in {session}"),
                            Ok(Some(i)) => {
                                use std::mem::swap;
                                let o = &mut others[i];
                                // These belong to the terminal, not a session (as in Deck::focus).
                                app.bridge.invalidate_edit();
                                swap(&mut app, &mut o.app);
                                swap(&mut app.editor, &mut o.app.editor);
                                swap(&mut app.bridge, &mut o.app.bridge);
                                swap(&mut app.generation, &mut o.app.generation);
                                swap(&mut app.config_error, &mut o.app.config_error);
                                swap(&mut app.width, &mut o.app.width);
                                swap(&mut db, &mut o.db);
                                swap(&mut deck, &mut o.deck);
                                swap(&mut rx, &mut o.rx);
                                swap(&mut guard, &mut o._guard);
                                swap(&mut session, &mut o.name);
                                o.unread = false;
                                // The panes stay as the user set them; focus leaves them.
                                deck.side.shown = o.deck.side.shown;
                                deck.side.folded.clone_from(&o.deck.side.folded);
                                if o.deck.side.focus != side::Pane::Center {
                                    o.deck.side.focus = side::Pane::Center;
                                    o.app.mode = o.deck.side.back;
                                }
                                // As when the terminal loses focus.
                                o.app.docs.suspend();
                                let running = o.deck.summary(&o.app, &o.db, false).0;
                                app.notice = if running > 0 {
                                    format!("Session {session} · {} keeps running", o.name)
                                } else {
                                    format!("Session {session}")
                                };
                                // Files, the shell and diffs follow the open thread's project.
                                if !app.project.as_os_str().is_empty()
                                    && env::current_dir().ok().as_ref() != Some(&app.project)
                                    && let Err(e) = env::set_current_dir(&app.project)
                                {
                                    app.notice = format!("{}: {e}", app.project.display());
                                }
                            }
                        }
                    }
                    deck.describe(&mut app, screen.size()?.height);
                    list_sessions(&mut app, &session, &others);
                }
                Event::Paste(s) => app.paste(s),
                Event::FocusGained => focused = true,
                change @ (Event::FocusLost | Event::Resize(..)) => {
                    if change == Event::FocusLost {
                        focused = false;
                        app.docs.suspend();
                    }
                    app.docs.confirm = false;
                    app.board.confirm = None;
                    app.cancel();
                    app.card.visible = false;
                    if app.mode == Mode::Confirm {
                        app.after_trust = None;
                        app.close_confirm();
                    } else if matches!(app.mode, Mode::Fork | Mode::Review | Mode::Decision(_)) {
                        app.mode = app.previous
                    } else if app.mode == Mode::Question {
                        // The answers stay; a confirmation is asked again.
                        app.card.confirm = None
                    }
                }
                _ => (),
            }
            app.sync_work(&mut db)?;
            if let Some(job) = app.suspend.take() {
                outside(&mut screen, &mut app, job);
                app.sync_work(&mut db)?;
                // Ctrl-C inside the editor or installer also reached this process
                // group; a fresh listener ignores it instead of quitting.
                interrupt = signal(SignalKind::interrupt())?;
                break;
            }
            // Keys after a config write wait for the reload at the loop's top.
            if app.exit || app.reload {
                break;
            }
        }
        tokio::select! {_=hup.recv()=>break,_=term.recv()=>break,_=interrupt.recv()=>break,_=tokio::time::sleep(Duration::from_millis(16))=>()}
    }
    let mut stopped = deck.stop(&mut app, &mut db);
    for o in &mut others {
        stopped = stopped.and(o.deck.stop(&mut o.app, &mut o.db));
    }
    stopped
}
