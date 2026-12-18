//! Direct: koyori's own agent loop. `koyori agent` is an ACP agent in this
//! binary (agent.rs); the host drives it like any ACP harness, one process
//! per turn. Its system prompt, tools (tools.rs), tool-call protocol
//! (protocol.rs), approvals and subagent dispatch are koyori's. Models come
//! from backends (backend.rs, http.rs): installed CLIs used as plain model
//! pipes with their own tools and prompts off (Claude Code, OpenCode), and
//! koyori's own credentials over HTTP (`/connect` routes, provider keys in
//! koyori's environment). koyori never reads another app's credentials.
//!
//! This file holds what the host needs without running anything: which
//! backends are usable, their models and the default.
mod agent;
mod backend;
mod http;
mod protocol;
mod tools;
use super::*;
pub use agent::serve;

/// A provider reached with a key from koyori's environment, as a route.
pub struct Env {
    pub name: &'static str,
    pub var: &'static str,
    pub label: &'static str,
    /// The route: kind, base and list path (the key is `var`).
    kind: &'static str,
    base: Option<&'static str>,
    list: Option<&'static str>,
    /// A variable that moves the base, as the vendor's SDK honors it.
    base_var: Option<&'static str>,
}
pub const ENV: &[Env] = &[
    Env {
        name: "anthropic",
        var: "ANTHROPIC_API_KEY",
        label: "Anthropic API",
        kind: "messages",
        base: Some("https://api.anthropic.com"),
        list: Some("v1/models"),
        base_var: Some("ANTHROPIC_BASE_URL"),
    },
    Env {
        name: "openai",
        var: "OPENAI_API_KEY",
        label: "OpenAI API",
        kind: "chat",
        base: Some("https://api.openai.com/v1"),
        list: Some("models"),
        base_var: Some("OPENAI_BASE_URL"),
    },
    Env {
        name: "openrouter",
        var: "OPENROUTER_API_KEY",
        label: "OpenRouter",
        kind: "openrouter",
        base: None,
        list: None,
        base_var: None,
    },
    Env {
        name: "deepseek",
        var: "DEEPSEEK_API_KEY",
        label: "DeepSeek API",
        kind: "chat",
        base: Some("https://api.deepseek.com"),
        list: Some("models"),
        base_var: None,
    },
    Env {
        name: "groq",
        var: "GROQ_API_KEY",
        label: "Groq",
        kind: "chat",
        base: Some("https://api.groq.com/openai/v1"),
        list: Some("models"),
        base_var: None,
    },
    Env {
        name: "mistral",
        var: "MISTRAL_API_KEY",
        label: "Mistral",
        kind: "chat",
        base: Some("https://api.mistral.ai/v1"),
        list: Some("models"),
        base_var: None,
    },
    Env {
        name: "xai",
        var: "XAI_API_KEY",
        label: "xAI",
        kind: "chat",
        base: Some("https://api.x.ai/v1"),
        list: Some("models"),
        base_var: None,
    },
    Env {
        name: "gemini",
        var: "GEMINI_API_KEY",
        label: "Gemini API",
        kind: "chat",
        base: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
        list: Some("models"),
        base_var: None,
    },
    Env {
        name: "moonshot",
        var: "MOONSHOT_API_KEY",
        label: "Moonshot",
        kind: "chat",
        base: Some("https://api.moonshot.ai/v1"),
        list: Some("models"),
        base_var: None,
    },
];
impl Env {
    fn set(&self) -> bool {
        env::var(self.var).is_ok_and(|v| !v.trim().is_empty())
    }
    /// The route this provider stands for, when its key is set.
    pub fn route(&self) -> Option<engine::gateway::Route> {
        if !self.set() {
            return None;
        }
        let mut t = toml::Table::new();
        t.insert("kind".into(), self.kind.into());
        let base = self
            .base_var
            .and_then(|v| env::var(v).ok())
            .map(|b| b.trim_end_matches('/').to_owned())
            .filter(|b| !b.is_empty())
            .or_else(|| self.base.map(str::to_owned));
        if let Some(b) = base.filter(|_| self.kind != "openrouter") {
            t.insert("base".into(), b.into());
        }
        if let Some(l) = self.list {
            t.insert("list_path".into(), l.into());
        }
        let mut key = toml::Table::new();
        key.insert("env".into(), self.var.into());
        t.insert("key".into(), key.into());
        let route: engine::gateway::Route = toml::from_str(&t.to_string()).ok()?;
        route.validate(self.name).ok()?;
        Some(route)
    }
}
/// An environment provider by name, when its key is set and no /connect
/// route of that name exists (a route wins).
pub fn env_route(cfg: &config::Config, name: &str) -> Option<engine::gateway::Route> {
    if cfg.gateways.contains_key(name) {
        return None;
    }
    ENV.iter().find(|e| e.name == name)?.route()
}
/// The backends Direct can reach right now, in this order: Claude Code,
/// OpenCode, /connect routes, then provider keys in the environment.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Claude(PathBuf),
    OpenCode(PathBuf),
    Route,
    Env(&'static str),
}
#[derive(Clone, Debug)]
pub struct Backend {
    pub name: String,
    pub source: Source,
    /// "Claude Code login", "openrouter (/connect)", "OPENAI_API_KEY".
    pub label: String,
}
pub fn claude_path(cfg: &config::Config) -> Option<PathBuf> {
    harness::find("claude", cfg.claude.path.as_deref())
}
pub fn backends(cfg: &config::Config) -> Vec<Backend> {
    let mut out = vec![];
    if let Some(p) = claude_path(cfg) {
        out.push(Backend {
            name: "claude".into(),
            source: Source::Claude(p),
            label: "Claude Code login".into(),
        });
    }
    if let Some(p) = harness::find("opencode", None) {
        out.push(Backend {
            name: "opencode".into(),
            source: Source::OpenCode(p),
            label: "OpenCode providers".into(),
        });
    }
    for (name, route) in &cfg.gateways {
        if route.wire().is_some() && !matches!(name.as_str(), "claude" | "opencode") {
            out.push(Backend {
                name: name.clone(),
                source: Source::Route,
                label: format!("{name} (/connect)"),
            });
        }
    }
    for e in ENV {
        if !cfg.gateways.contains_key(e.name) && e.route().is_some() {
            out.push(Backend {
                name: e.name.into(),
                source: Source::Env(e.var),
                label: format!("{} ({})", e.label, e.var),
            });
        }
    }
    out
}
/// At least one backend: Direct can run a model picked for it.
pub fn usable(cfg: &config::Config) -> bool {
    !backends(cfg).is_empty()
}
/// A model to run without a pick (a CLI login or a /connect route): Direct
/// then leads the default boot order. A provider key in the environment
/// alone doesn't put it first.
pub fn bootable(cfg: &config::Config) -> bool {
    default_model(cfg).is_some()
}
/// The model a Direct thread without a pick runs: the CLI's own default
/// through Claude Code, else OpenCode's, else a route's first model.
pub fn default_model(cfg: &config::Config) -> Option<String> {
    for b in backends(cfg) {
        match b.source {
            Source::Claude(_) | Source::OpenCode(_) => return Some(format!("{}/default", b.name)),
            Source::Route => {
                if let Some(m) = cfg.gateways[&b.name].declared_models().next() {
                    return Some(format!("{}/{m}", b.name));
                }
            }
            Source::Env(_) => (),
        }
    }
    None
}
/// Models to list without asking anyone: (ID, what it is).
pub fn models(cfg: &config::Config) -> Vec<(String, String)> {
    let mut out = vec![];
    for b in backends(cfg) {
        match &b.source {
            Source::Claude(_) => {
                out.push((
                    "claude/default".into(),
                    "Claude Code login · its default model".into(),
                ));
                for (alias, about) in catalog::CLAUDE.iter().filter(|a| a.0 != "opusplan") {
                    out.push((
                        format!("claude/{alias}"),
                        format!("Claude Code login · {about}"),
                    ));
                }
                if let Some(m) = cfg
                    .claude
                    .model
                    .as_ref()
                    .filter(|m| !catalog::CLAUDE.iter().any(|a| a.0 == m.as_str()))
                {
                    out.push((
                        format!("claude/{m}"),
                        "Claude Code login · [claude] model".into(),
                    ));
                }
            }
            Source::OpenCode(_) => {
                out.push((
                    "opencode/default".into(),
                    "OpenCode · its default model".into(),
                ));
                for (id, _) in catalog::known("opencode") {
                    out.push((format!("opencode/{id}"), "OpenCode".into()));
                }
            }
            Source::Route => {
                for m in cfg.gateways[&b.name].declared_models() {
                    out.push((format!("{}/{m}", b.name), b.label.clone()));
                }
            }
            Source::Env(_) => (),
        }
    }
    out.retain(|(id, _)| catalog::valid(id));
    out.truncate(catalog::MODELS);
    out
}
/// The default model and the summary line, for what is drawn every frame:
/// worked out again at most every two seconds.
pub fn glance() -> (Option<String>, String) {
    type Seen = Option<(Instant, (Option<String>, String))>;
    static LAST: std::sync::Mutex<Seen> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, seen)) = last.as_ref()
        && at.elapsed() < Duration::from_secs(2)
    {
        return seen.clone();
    }
    let cfg = config::load().unwrap_or_default();
    let seen = (default_model(&cfg), summary(&cfg));
    *last = Some((Instant::now(), seen.clone()));
    seen
}
/// One line on what Direct can reach, for taglines and `koyori harness`.
pub fn summary(cfg: &config::Config) -> String {
    let names: Vec<String> = backends(cfg).into_iter().map(|b| b.name).collect();
    if names.is_empty() {
        "no backend · log in to Claude Code or OpenCode, or /connect an API key".into()
    } else {
        format!("koyori's own agent · {}", names.join(", "))
    }
}
