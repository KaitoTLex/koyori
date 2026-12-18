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
mod direct;
mod docs;
mod fixture;
mod input;
mod instructions;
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
Agents=>"agents",Dispatch=>"dispatch",Permissions=>"permissions",ClearInbox=>"clear",Project=>"project",PaneLeft=>"pane-left",PaneRight=>"pane-right",PaneUp=>"pane-up",PaneDown=>"pane-down",Sidebar=>"sidebar",NextLane=>"next-lane",PrevLane=>"previous-lane",BuildLane=>"build",PlanLane=>"plan",Nuke=>"nuke",Effort=>"effort",Sessions=>"sessions",
Overseers=>"overseers",Instructions=>"instructions");
mod files;
mod gates;
mod harness;
mod host;
mod menu;
mod organize;
mod overseers;
mod pane;
mod probe;
mod service;
mod view;
#[derive(Parser)]
#[command(
    version,
    about = "koyori · its own agent (Direct) on the models you already have, and the agent CLIs you already have (OpenCode, DeepSeek Harness, Claude Code, Codex and Antigravity, found automatically)"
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
    /// Run in this process alone instead of attaching to the background service
    #[arg(long)]
    standalone: bool,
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
enum ServiceCmd {
    /// Start the background service unless it runs
    Start,
    /// Stop it; asks first while turns run
    Stop {
        /// Interrupt running turns without asking
        #[arg(long)]
        yes: bool,
    },
    /// Stop it, then start it again (attached windows reconnect)
    Restart {
        /// Interrupt running turns without asking
        #[arg(long)]
        yes: bool,
    },
    /// Show whether it runs, its sessions and windows (JSON)
    Status,
    /// Run the service in the foreground (`koyori` starts it in the background)
    Run,
}
#[derive(Subcommand)]
enum Cmd {
    /// Inspect decoded keys without starting a session
    Keys,
    /// Manage the background service every `koyori` window attaches to
    Service {
        #[command(subcommand)]
        cmd: ServiceCmd,
    },
    /// Find or install harness CLIs (opencode, dsh, claude, codex, agy)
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
    /// Every project's orchestrator in the open sessions: state, harness, model and subagents (JSON)
    Overseers,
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
    !theme::in_neovim()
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
fn outside<T>(
    screen: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
    run: impl FnOnce() -> T,
) -> T {
    leave_tui();
    let result = run();
    let _ = terminal::enable_raw_mode();
    let _ = enter_tui();
    // Not screen.clear(): it asks the terminal for the cursor position and can
    // stall for seconds. Blank the diff base so the next draw repaints all.
    screen.swap_buffers();
    result
}
fn main() -> Result<()> {
    if env::args_os().skip(1).eq(["mcp"]) {
        return mcp::serve();
    }
    // Direct's agent, which a turn worker starts; ACP on stdio.
    if env::args_os().skip(1).eq(["agent"]) {
        return direct::serve();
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
    // The service has no terminal of its own: each window brings its own.
    if env::args_os().skip(1).eq(["service", "run"]) {
        for k in service::TERMINAL_VARS {
            unsafe { env::remove_var(k) };
        }
    }
    // Strip the launch capability before spawning threads or subprocesses.
    let token = env::var("KOYORI_EDITOR_TOKEN").ok();
    let selection = env::var("KOYORI_EDITOR_GATEWAY").ok();
    let binding = env::var("KOYORI_EDITOR_SESSION").ok();
    // The float's handle, which its plugin's requests name (host::Window::key).
    let window = env::var("KOYORI_EDITOR_WINDOW")
        .ok()
        .filter(|w| w.len() == 32 && w.bytes().all(|b| b.is_ascii_hexdigit()));
    unsafe {
        env::remove_var("KOYORI_EDITOR_SESSION");
        env::remove_var("KOYORI_EDITOR_TOKEN");
        env::remove_var("KOYORI_EDITOR_GATEWAY");
        env::remove_var("KOYORI_EDITOR_WINDOW");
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
                && nonce.bytes().all(|b| b.is_ascii_hexdigit())
                && window.as_ref().is_none_or(|w| *w == nonce),
            "invalid editor launch"
        );
        Some((reopen, nonce))
    } else {
        None
    };
    // A named launch's nonce is its window's handle.
    let window = named.as_ref().map(|(_, n)| n.clone()).or(window);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(run(token, window, cli, named))
}
async fn run(
    token: Option<String>,
    window: Option<String>,
    cli: Cli,
    named: Option<(bool, String)>,
) -> Result<()> {
    // Check the route before any terminal or service is involved.
    if let (Some(name), Some(model)) = (&cli.route, &cli.model) {
        ensure!(
            cli.cmd.is_none() && cli.harness.unwrap_or(Provider::Claude) == Provider::Claude,
            "a gateway route runs through Claude Code"
        );
        provider::Gateway::select(&config::load()?, name, model)?;
    }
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
                Provider::Agy
                | Provider::Codex
                | Provider::Dsh
                | Provider::OpenCode
                | Provider::Direct => false,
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
    let session = cli.session.unwrap_or_else(|| {
        cwd.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    ensure!(host::valid_session(&session), "choose a valid --session");
    let runtime =
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR required")?);
    control::private(&runtime, false)?;
    let base = runtime.join("koyori");
    if matches!(cli.cmd, Some(Cmd::Ls | Cmd::Overseers)) && !base.try_exists()? {
        println!("[]");
        return Ok(());
    }
    if let Some(Cmd::Service { cmd }) = &cli.cmd {
        let state = home("XDG_STATE_HOME", ".local/state")?.join("koyori");
        control::private(&state, true)?;
        control::private(&base, true)?;
        let stopped = |ok: bool| {
            if !ok {
                std::process::exit(4)
            }
        };
        match cmd {
            ServiceCmd::Run => return service::serve(base, state).await,
            ServiceCmd::Start => service::ensure(&base, &state, false)?,
            ServiceCmd::Status => (),
            ServiceCmd::Stop { yes } => stopped(service::stop(&base, *yes, false)?),
            ServiceCmd::Restart { yes } => {
                stopped(service::stop(&base, *yes, true)?);
                service::ensure(&base, &state, false)?
            }
        }
        println!("{}", service::status(&base)?);
        return Ok(());
    }
    control::private(&base, cli.cmd.is_none())?;
    let path = base.join(format!("{session}.sock"));
    if let Some(cmd) = cli.cmd {
        let mut request = engine::id();
        let (name, args) = match cmd {
            Cmd::Keys
            | Cmd::Service { .. }
            | Cmd::HarnessDoctor
            | Cmd::Harness { .. }
            | Cmd::Routes { .. }
            | Cmd::Doctor { .. }
            | Cmd::Models { .. } => {
                unreachable!()
            }
            Cmd::Ls => return control::list(&base).await,
            Cmd::Overseers => return control::overseers(&base).await,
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
    let state = home("XDG_STATE_HOME", ".local/state")?.join("koyori");
    control::private(&state, true)?;
    let launch = host::Launch {
        cwd: cwd.clone(),
        session: Some(session),
        harness: cli.harness.map(|p| p.name().to_owned()),
        route: cli.route.clone(),
        model: cli.model.clone(),
        trust: cli.trust_workspace,
        skip: cli.dangerously_skip_permissions,
        checkpoints: cli.checkpoints,
        untracked: cli.include_untracked,
    };
    // A koyori.nvim float: its handle, bridge, and the session it may own.
    let editor = window.clone().map(|window| host::Editor {
        window,
        token: token.clone(),
        named: named.as_ref().map(|(reopen, _)| *reopen),
        gateway: cli.editor_gateway,
    });
    // As opencode: a window onto the background service, Neovim floats too,
    // unless asked not to. Without a terminal there is no window: fail as a
    // standalone launch does, without starting a service.
    let standalone = cli.standalone
        || unsafe { libc::isatty(0) } != 1
        || !config::load().map_or(true, |c| c.service);
    if !standalone {
        let code = service::attach(&base, &state, launch, editor)?;
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }
    // Its terminal's colors, asked before anything else reads the terminal,
    // and before the control socket is there to wait on the loop.
    let mut profile = theme::Profile::from_env();
    let typed = probe::fill(&mut profile);
    control::arm(&path)?;
    // A float's plugin knows its window by the handle it launched it with.
    let instance = window.clone().unwrap_or_else(engine::id);
    let mut host = host::Host::new(
        state,
        base,
        instance,
        false,
        cli.dangerously_skip_permissions,
    );
    let s = host.open(&launch, named).await?;
    terminal::enable_raw_mode()?;
    KITTY.store(kitty_keys(), std::sync::atomic::Ordering::Relaxed);
    let _restore = Restore;
    enter_tui()?;
    let screen = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout()))?;
    let size = terminal::size()?;
    let window = host::Window::new(host::Io::Local(Box::new(screen)), profile, size, launch)
        .with_bridge(window, token);
    host.add(window, s);
    host.run_local(typed).await
}
