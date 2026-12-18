use super::*;

use std::{collections::BTreeMap, fs};
#[derive(Default, PartialEq, Debug)]
pub struct Config {
    pub docs: Option<docs::Preset>,
    pub claude: provider::Options,
    pub gateways: BTreeMap<String, engine::gateway::Route>,
    pub palette: Option<theme::Palette>,
    pub keys: BTreeMap<String, Action>,
    pub mono: bool,
    pub remote_interrupt: bool,
    pub remote_todo: bool,
    /// The control actions `prompt` and `answer`: send to a session's
    /// orchestrator and read its answers from a script.
    pub remote_prompt: bool,
    /// Where the instructions sent ahead of prompts live (instructions.rs);
    /// None is `instructions/` in the config folder.
    pub instructions_dir: Option<PathBuf>,
    /// Full Vim editing in the prompt (operators, registers, Visual). Off by
    /// default, on by default inside Vim or Neovim.
    pub vim: bool,
    /// Harness for new sessions; None takes the roster's first ready agent.
    pub harness: Option<Provider>,
    /// koyori, terminal, wave or lotus; None is koyori.
    pub theme: Option<String>,
    /// Boot order: #1 runs new threads, the rest take subagent work.
    pub agents: Vec<roster::Agent>,
    /// Let agents act without permission prompts (each CLI's bypass mode).
    pub dangerously_skip_permissions: bool,
    /// --dangerously-skip-permissions for this run; never saved.
    pub skip_flag: bool,
    /// Subagents running at once; more wait in a queue.
    pub max_subagents: usize,
    /// Offer agents koyori's `delegate` tool to start subagents themselves.
    pub delegate: bool,
    /// Plain `koyori` attaches to the background service (see service.rs);
    /// false runs each launch standalone, as `--standalone` does.
    pub service: bool,
}
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layer {
    docs: Option<docs::Preset>,
    claude: Option<provider::Options>,
    gateways: BTreeMap<String, engine::gateway::Route>,
    base16: Option<BTreeMap<String, String>>,
    keys: BTreeMap<String, String>,
    mono: Option<bool>,
    remote_interrupt: Option<bool>,
    remote_todo: Option<bool>,
    remote_prompt: Option<bool>,
    instructions_dir: Option<PathBuf>,
    vim: Option<bool>,
    harness: Option<String>,
    theme: Option<String>,
    agents: Option<Vec<roster::Agent>>,
    dangerously_skip_permissions: Option<bool>,
    max_subagents: Option<usize>,
    delegate: Option<bool>,
    service: Option<bool>,
}
#[cfg(test)]
pub fn parse(text: &str) -> Result<Config> {
    build(vec![toml::from_str(text)?], false, false)
}
#[cfg(test)]
pub fn defaults() -> Result<Config> {
    build(vec![], false, false)
}
/// The defaults for this terminal, when the config files are unusable.
pub fn fallback() -> Result<Config> {
    build(vec![], inside_vim(), no_color())
}
/// The defaults for a window in terminal `p`, when the files are unusable.
pub fn fallback_for(p: &theme::Profile) -> Result<Config> {
    build(vec![], p.inside_vim(), p.no_color)
}
/// Validate one extra layer on top of defaults, e.g. before writing it.
pub fn check(text: &str) -> Result<()> {
    build(vec![toml::from_str(text)?], false, false).map(drop)
}
pub fn dir() -> Result<PathBuf> {
    Ok(home("XDG_CONFIG_HOME", ".config")?.join("koyori"))
}
/// Written only by /connect, after conf.d and before override.toml.
pub fn connections() -> Result<PathBuf> {
    Ok(dir()?.join("connections.toml"))
}
/// Load order: config.toml, conf.d/*.toml, connections.toml, agents.toml,
/// override.toml, then $KOYORI_CONFIG. Later files win.
pub fn files() -> Result<Vec<PathBuf>> {
    let root = dir()?;
    let mut paths = vec![root.join("config.toml")];
    let dir = root.join("conf.d");
    if dir.try_exists()? {
        let mut files = fs::read_dir(dir)?
            .map(|e| e.map(|f| f.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        files.sort();
        paths.extend(
            files
                .into_iter()
                .filter(|p| p.extension().is_some_and(|x| x == "toml")),
        );
    }
    paths.push(root.join("connections.toml"));
    paths.push(root.join("agents.toml"));
    paths.push(root.join("override.toml"));
    paths.retain(|p| !matches!(p.try_exists(), Ok(false)));
    if let Some(path) = std::env::var_os("KOYORI_CONFIG") {
        let p = PathBuf::from(path);
        ensure!(p.is_absolute(), "absolute KOYORI_CONFIG required");
        paths.push(p)
    }
    Ok(paths)
}
impl Config {
    /// The global skip setting in effect: config, or the command-line flag.
    pub fn skip_all(&self) -> bool {
        self.dangerously_skip_permissions || self.skip_flag
    }
}
fn layers() -> Result<Vec<Layer>> {
    let mut layers = vec![];
    for path in files()? {
        layers.push(
            toml::from_str(&fs::read_to_string(&path)?)
                .map_err(|_| anyhow::anyhow!("invalid TOML in {}", path.display()))?,
        )
    }
    Ok(layers)
}
/// The config for this process's own terminal.
pub fn load() -> Result<Config> {
    build(layers()?, inside_vim(), no_color())
}
/// The config for a service window in terminal `p`: Vim editing and colors
/// follow that window's terminal, as `load` follows this process's.
pub fn load_for(p: &theme::Profile) -> Result<Config> {
    build(layers()?, p.inside_vim(), p.no_color)
}
/// Running in a Neovim terminal or Vim's `:terminal`: Vim editing is the
/// default and the prompt keeps to Vim's keys (see App::vim_profile).
pub fn inside_vim() -> bool {
    theme::in_neovim() || std::env::var_os("VIM_TERMINAL").is_some()
}
fn no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some()
}
fn build(layers: Vec<Layer>, vim: bool, no_color: bool) -> Result<Config> {
    use Action::*;
    let mut c = Config {
        vim,
        mono: no_color,
        max_subagents: 3,
        delegate: true,
        service: true,
        ..Default::default()
    };
    // A small Vim layer for reading (after Esc) plus one menu. A leading space
    // is the leader: Space in Normal, Ctrl-X in the prompt (as in opencode).
    for (key, action) in [
        ("i", Compose),
        ("a", Append),
        ("o", OpenLine),
        (":", Command),
        ("j", Down),
        ("k", Up),
        ("gg", Top),
        ("G", Bottom),
        ("gt", NextTab),
        ("gT", PrevTab),
        (" n", NewTab),
        (" m", PickHarness),
        (" c", Connect),
        (" e", EditPrompt),
        (" p", Commands),
        (" d", ToggleDocs),
        (" i", Inbox),
        (" o", Todos),
        (" a", Activity),
        (" f", Files),
        (" g", Diff),
        (" t", Terminal),
        (" r", ReviewRequest),
        (" x", Interrupt),
        (" h", PaneLeft),
        (" j", PaneDown),
        (" k", PaneUp),
        (" l", PaneRight),
        (" b", Sidebar),
        (" A", Agents),
        (" @", Dispatch),
        (" P", Project),
        // Not `s`: with vim = true, `ss` sends and `sn` adds a newline.
        (" S", Sessions),
        (" O", Overseers),
        (" I", Instructions),
        (" X", Nuke),
        (" ?", Help),
        (" q", Quit),
        (" wn", NewTab),
        (" wt", NextTab),
        (" wT", PrevTab),
        (" wh", LeftPane),
        (" wl", RightPane),
        (" wj", Below),
        (" wk", Above),
        (" wv", Vertical),
        (" ws", Horizontal),
        (" wc", CloseView),
        (" w=", Equal),
    ] {
        c.keys.insert(key.into(), action);
    }
    for layer in layers {
        if let Some(p) = layer.docs {
            p.validate()?;
            c.docs = Some(p);
        }
        if let Some(o) = layer.claude {
            o.validate()?;
            c.claude = o;
        }
        for (name, route) in layer.gateways {
            route.validate(&name)?;
            c.gateways.insert(name, route);
        }
        if let Some(v) = layer.remote_interrupt {
            c.remote_interrupt = v;
        }
        if let Some(v) = layer.remote_todo {
            c.remote_todo = v;
        }
        if let Some(v) = layer.remote_prompt {
            c.remote_prompt = v;
        }
        if let Some(d) = layer.instructions_dir {
            ensure!(d.is_absolute(), "instructions_dir must be an absolute path");
            c.instructions_dir = Some(d);
        }
        if let Some(v) = layer.mono {
            c.mono = v
        }
        if let Some(v) = layer.vim {
            c.vim = v
        }
        if let Some(h) = layer.harness {
            c.harness = match h.as_str() {
                "auto" => None,
                name => Some(Provider::named(name).context(
                    "harness must be auto, direct, opencode, dsh, claude, codex, agy or fake",
                )?),
            }
        }
        if let Some(map) = layer.base16 {
            c.palette = Some(theme::parse(&map, false)?);
        }
        if let Some(t) = layer.theme {
            ensure!(
                theme::NAMES.contains(&t.as_str()),
                "theme must be one of {}",
                theme::NAMES.join(", ")
            );
            c.theme = Some(t);
        }
        if let Some(agents) = layer.agents {
            let mut names = std::collections::BTreeSet::new();
            for a in &agents {
                a.validate()?;
                ensure!(names.insert(&a.name), "duplicate agent {}", a.name);
            }
            ensure!(agents.len() <= 16, "at most 16 agents");
            c.agents = agents;
        }
        if let Some(v) = layer.dangerously_skip_permissions {
            c.dangerously_skip_permissions = v;
        }
        if let Some(n) = layer.max_subagents {
            ensure!((1..=8).contains(&n), "max_subagents must be 1 to 8");
            c.max_subagents = n;
        }
        if let Some(v) = layer.delegate {
            c.delegate = v;
        }
        if let Some(v) = layer.service {
            c.service = v;
        }
        let mut seen = std::collections::BTreeSet::new();
        for (key, name) in layer.keys {
            let key = key.replace("<leader>", " ").replace("<Space>", " ");
            ensure!(seen.insert(key.clone()), "duplicate Normal chord: {key:?}");
            ensure!(
                ![" slop", " e"]
                    .iter()
                    .any(|s| s.starts_with(&key) || key.starts_with(s)),
                "reserved embedded chord: {key:?}"
            );
            ensure!(
                !key.is_empty()
                    && key.len() <= 12
                    && key.bytes().all(|b| b.is_ascii_graphic() || b == 32)
                    && !key.contains(['<', '>'])
                    && key != " slop",
                "invalid or reserved chord"
            );
            // A user chord replaces earlier bindings it would shadow or be shadowed
            // by; within one file a collision is still an error (checked below).
            c.keys.retain(|k, _| {
                seen.contains(k) || !(k.starts_with(&key) || key.starts_with(k.as_str()))
            });
            if name == "none" {
                c.keys.remove(&key);
                continue;
            }
            let a = lookup(&name)?;
            ensure!(!a.query(), "query cannot be bound");
            c.keys.insert(key, a);
        }
    }
    if c.vim {
        // Enter only sends from Insert, so Vim users also get explicit send/newline.
        for (key, action) in [(" v", Edit), (" ss", Send), (" sn", Newline)] {
            if !c
                .keys
                .keys()
                .any(|k| k.starts_with(key) || key.starts_with(k.as_str()))
            {
                c.keys.insert(key.into(), action);
            }
        }
    }
    for (a, b) in c.keys.keys().zip(c.keys.keys().skip(1)) {
        ensure!(!b.starts_with(a), "prefix collision: {a}")
    }
    // NO_COLOR wins even over `mono = false`.
    c.mono |= no_color;
    Ok(c)
}

pub fn tester() -> Result<()> {
    use event::{KeyCode as K, KeyModifiers as M};
    let cfg = load()?;
    let embedded = theme::in_neovim();
    terminal::enable_raw_mode()?;
    // Negotiate keys exactly as the app does, so this shows what it receives.
    let kitty = kitty_keys();
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            if self.0 {
                let _ = execute!(stdout(), event::PopKeyboardEnhancementFlags);
            }
            let _ = execute!(stdout(), event::DisableBracketedPaste);
            let _ = terminal::disable_raw_mode();
        }
    }
    let _reset = Reset(kitty);
    execute!(stdout(), event::EnableBracketedPaste)?;
    if kitty {
        execute!(
            stdout(),
            event::PushKeyboardEnhancementFlags(
                event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            )
        )?;
    }
    println!(
        "Reading-mode chords · decoded events · Ctrl-C exits\r\nLegacy: Tab=Ctrl-I CR=Ctrl-M Esc=Ctrl-[\r\nModified Enter may collapse: Ctrl-J also inserts a newline\r"
    );
    if embedded {
        println!("Parent: Ctrl-L Ctrl-\\ Ctrl-Esc Space slop\r\nSpace s reserved until migration\r")
    }
    let mut prefix = String::new();
    let mut last = Instant::now();
    loop {
        let k = match event::read()? {
            Event::Paste(_) => {
                println!("paste (redacted)\r");
                prefix.clear();
                continue;
            }
            Event::Key(k) if k.kind == event::KeyEventKind::Press => k,
            _ => continue,
        };
        if k.code == K::Char('c') && k.modifiers == M::CONTROL {
            return Ok(());
        }
        if last.elapsed() >= Duration::from_millis(900) {
            prefix.clear()
        }
        last = Instant::now();
        match k.code {
            K::Char('w') if k.modifiers == M::CONTROL && prefix.is_empty() => prefix.push_str(" w"),
            K::Char('x') if k.modifiers == M::CONTROL && prefix.is_empty() => prefix.push(' '),
            K::Char(c) if (k.modifiers - M::SHIFT).is_empty() && c.is_ascii() => prefix.push(c),
            _ => prefix.clear(),
        }
        let action = if prefix.is_empty() {
            "not a Normal chord"
        } else if embedded && prefix.starts_with(" s") {
            "parent reservation"
        } else if embedded && prefix == " e" {
            "parent editor"
        } else if let Some(a) = cfg.keys.get(&prefix) {
            a.name()
        } else if cfg.keys.keys().any(|k| k.starts_with(&prefix)) {
            "prefix"
        } else {
            "unbound"
        };
        println!("{:?} {:?} -> {action}\r", k.modifiers, k.code);
        if action != "prefix" {
            prefix.clear()
        }
    }
}
