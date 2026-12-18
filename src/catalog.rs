//! Model catalogs: a gateway's full model list (fetched in the background,
//! cached 15 minutes by the engine), the models declared for it in
//! connections.toml, and model IDs remembered per harness.
use super::*;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub context: Option<u64>,
    /// Listed in connections.toml, so it can be selected.
    pub declared: bool,
}
pub struct Fetch {
    pub route: String,
    /// Set when the list comes from a harness CLI (OpenCode, Codex, Antigravity).
    pub harness: Option<Provider>,
    rx: mpsc::Receiver<std::result::Result<(Vec<Entry>, String), String>>,
}
fn cache() -> Result<PathBuf> {
    Ok(home("XDG_CACHE_HOME", ".cache")?.join("koyori"))
}
impl Fetch {
    /// List `route`'s models on a worker thread; poll() picks up the result.
    pub fn start(route: &str) -> Self {
        let (tx, rx) = mpsc::channel();
        let name = route.to_owned();
        std::thread::spawn(move || {
            let result = (|| -> Result<(Vec<Entry>, String)> {
                let cfg = config::load()?;
                // A provider Direct reaches with a key from the environment.
                let env = direct::env_route(&cfg, &name);
                let r = match cfg.gateways.get(&name) {
                    Some(r) => r,
                    None => env.as_ref().context("unknown gateway")?,
                };
                let declared: Vec<&String> = r.declared_models().collect();
                let v = r.catalog(&name, &cache()?.join("catalogs"))?;
                let mut out: Vec<Entry> = v["models"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(id, m)| Entry {
                        id: id.clone(),
                        context: m["context"].as_u64(),
                        declared: declared.contains(&id),
                    })
                    .collect();
                out.sort_by(|a, b| b.declared.cmp(&a.declared).then(a.id.cmp(&b.id)));
                let status = v["catalog"]["status"].as_str().unwrap_or("unknown");
                let note = match (status, v["cache"].as_str()) {
                    ("ok", _) | (_, Some("fresh")) => String::new(),
                    (_, Some("stale")) => "offline · cached list".into(),
                    ("disabled", _) => "this gateway has no model list · type an ID".into(),
                    (s, _) => format!("model list {s} · type an ID"),
                };
                Ok((out, note))
            })();
            let _ = tx.send(result.map_err(|e| e.to_string()));
        });
        Self {
            route: route.into(),
            harness: None,
            rx,
        }
    }
    /// Ask a harness CLI for its models without starting a turn: Codex's
    /// app-server `model/list`, `opencode models`, or the models Antigravity
    /// offers a new ACP session.
    pub fn harness(p: Provider, cwd: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = list(p, &cwd).map(|models| {
                // A bare list of IDs keeps the names its sessions gave.
                let names: std::collections::HashMap<String, String> =
                    known(p.name()).into_iter().collect();
                let models: Vec<(String, String)> = models
                    .into_iter()
                    .map(|(id, name)| {
                        let name = if name.is_empty() {
                            names.get(&id).cloned().unwrap_or_default()
                        } else {
                            name
                        };
                        (id, name)
                    })
                    .collect();
                let _ = remember(p.name(), &models);
                let rows = models
                    .into_iter()
                    .map(|(id, _)| Entry {
                        id,
                        context: None,
                        declared: false,
                    })
                    .collect();
                (rows, String::new())
            });
            let _ = tx.send(result.map_err(|e| e.to_string()));
        });
        Self {
            route: p.name().into(),
            harness: Some(p),
            rx,
        }
    }
    pub fn poll(&mut self) -> Option<std::result::Result<(Vec<Entry>, String), String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("catalog fetch stopped".into())),
        }
    }
}
/// Most models a harness lists that koyori keeps (OpenCode lists every model
/// of every provider it is configured for).
pub const MODELS: usize = 1000;
/// One short exchange with a harness CLI, bounded to 20 seconds: JSON-RPC,
/// or for OpenCode the lines of `opencode models`.
fn list(p: Provider, cwd: &Path) -> Result<Vec<(String, String)>> {
    use std::io::{BufRead, BufReader, Write};
    let exe = harness::find(p.name(), None).context("not installed")?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.env_clear().current_dir(cwd);
    for k in [
        "HOME",
        "PATH",
        "LANG",
        "NIX_LD",
        "NIX_LD_LIBRARY_PATH",
        "CODEX_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "TMPDIR",
    ] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.envs(p.passed_env());
    cmd.args(match p {
        Provider::Codex => &["app-server"][..],
        // A private server for this one list, not the user's own service.
        Provider::OpenCode => &["models", "--standalone"][..],
        _ => &["acp", "--disable-telemetry"][..],
    });
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().context("stdin")?;
    let stdout = child.stdout.take().context("stdout")?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout)
            .lines()
            .map_while(|l| l.ok())
            .take(10000)
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    if p == Provider::OpenCode {
        drop(stdin);
        let mut out = vec![];
        let mut ended = false;
        while !ended {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) if valid(line.trim()) && out.len() < MODELS => {
                    out.push((line.trim().to_owned(), String::new()))
                }
                Ok(_) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => ended = true,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
        // Gone once its output ended, unless it ran out of time.
        let _ = child.kill();
        let _ = child.wait();
        ensure!(ended, "no answer");
        ensure!(!out.is_empty(), "no models listed");
        return Ok(out);
    }
    let wait = |id: u64| -> Result<serde_json::Value> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = rx.recv_timeout(left).context("no answer")?;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if v["id"] == id {
                ensure!(
                    v["error"].is_null(),
                    "{}",
                    v["error"]["message"].as_str().unwrap_or("error")
                );
                return Ok(v["result"].clone());
            }
        }
    };
    let mut send = |v: serde_json::Value| writeln!(stdin, "{v}");
    let mut out = vec![];
    let result = (|| -> Result<()> {
        if p == Provider::Codex {
            send(
                serde_json::json!({"id":0,"method":"initialize","params":{"clientInfo":{"name":"koyori","title":"koyori","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":false}}}),
            )?;
            wait(0)?;
            send(serde_json::json!({"method":"initialized"}))?;
            let mut cursor = serde_json::Value::Null;
            for page in 1..=5u64 {
                let mut params = serde_json::json!({"includeHidden":false});
                if !cursor.is_null() {
                    params["cursor"] = cursor.clone();
                }
                send(serde_json::json!({"id":page,"method":"model/list","params":params}))?;
                let r = wait(page)?;
                for m in r["data"].as_array().into_iter().flatten() {
                    if let Some(id) = m["model"].as_str().or(m["id"].as_str()) {
                        out.push((
                            id.to_owned(),
                            m["displayName"].as_str().unwrap_or_default().to_owned(),
                        ));
                    }
                }
                cursor = r["nextCursor"].clone();
                if cursor.is_null() {
                    break;
                }
            }
        } else {
            send(
                serde_json::json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},"clientInfo":{"name":"koyori","version":env!("CARGO_PKG_VERSION")}}}),
            )?;
            wait(0)?;
            send(
                serde_json::json!({"jsonrpc":"2.0","id":1,"method":"session/new","params":{"cwd":cwd,"mcpServers":[]}}),
            )?;
            let r = wait(1)?;
            for m in r["models"]["availableModels"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(id) = m["modelId"].as_str() {
                    out.push((
                        id.to_owned(),
                        m["name"].as_str().unwrap_or_default().to_owned(),
                    ));
                }
            }
        }
        Ok(())
    })();
    let _ = child.kill();
    let _ = child.wait();
    result?;
    ensure!(!out.is_empty(), "no models listed");
    Ok(out)
}
/// A model ID as harness CLIs and gateways accept it.
pub fn valid(id: &str) -> bool {
    provider::Options {
        path: None,
        model: Some(id.to_owned()),
    }
    .validate()
    .is_ok()
}
fn edit(route: &str, change: impl FnOnce(&mut toml::Table) -> Result<()>) -> Result<()> {
    let path = config::connections()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut doc: toml::Table =
        toml::from_str(&text).context("connections.toml is not valid TOML")?;
    let models = doc
        .get_mut("gateways")
        .and_then(|g| g.get_mut(route))
        .and_then(|r| r.as_table_mut())
        .with_context(|| {
            format!("{route} isn't from /connect · add models to its [gateways.{route}] table")
        })?
        .entry("models")
        .or_insert_with(|| toml::Table::new().into())
        .as_table_mut()
        .context("models must be a table")?;
    change(models)?;
    let head: String = text
        .lines()
        .take_while(|l| l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect();
    let out = format!("{head}{}", toml::to_string(&doc)?);
    config::check(&out)?;
    let dir = config::dir()?;
    let tmp = dir.join(format!(".connections.{}", engine::id()));
    std::fs::write(&tmp, out)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow::anyhow!("cannot write {}: {e}", path.display())
        })
}
/// Make `model` selectable on `route` (written to connections.toml).
pub fn declare(route: &str, model: &str) -> Result<()> {
    ensure!(valid(model), "not a model ID: {model}");
    edit(route, |models| {
        models
            .entry(model)
            .or_insert_with(|| toml::Table::new().into());
        Ok(())
    })
}
/// Remove `model` from `route`'s declared list; one must stay.
pub fn undeclare(route: &str, model: &str) -> Result<()> {
    edit(route, |models| {
        ensure!(models.contains_key(model), "{model} isn't declared");
        ensure!(models.len() > 1, "{route} needs at least one model");
        models.remove(model);
        Ok(())
    })
}
/// Aliases every Claude Code accepts for `--model`.
pub const CLAUDE: &[(&str, &str)] = &[
    ("sonnet", "latest Sonnet"),
    ("opus", "latest Opus"),
    ("haiku", "latest Haiku, fast"),
    ("opusplan", "Opus plans, Sonnet builds"),
];
fn remembered(harness: &str) -> Result<PathBuf> {
    Ok(cache()?.join(format!("models-{harness}.json")))
}
/// Model IDs a harness reported: an ACP session's models, Codex's
/// `model/list`, `opencode models`.
pub fn known(harness: &str) -> Vec<(String, String)> {
    remembered(harness)
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Vec<(String, String)>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|(id, _)| valid(id))
        .take(MODELS)
        .collect()
}
/// Remember what a harness offers, for pickers.
pub fn remember(harness: &str, models: &[(String, String)]) -> Result<()> {
    let models: Vec<_> = models
        .iter()
        .filter(|(id, _)| valid(id))
        .take(MODELS)
        .collect();
    if models.is_empty() || known(harness).iter().eq(models.iter().copied()) {
        return Ok(());
    }
    let dir = cache()?;
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".models.{}", engine::id()));
    std::fs::write(&tmp, serde_json::to_vec(&models)?)?;
    std::fs::rename(&tmp, remembered(harness)?)?;
    Ok(())
}
