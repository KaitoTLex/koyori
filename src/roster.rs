//! The agent roster, ordered like a BIOS boot order: #1 runs new threads and
//! the rest take subagent work in turn. Agents that are disabled, missing or
//! failing are skipped. The Agents screen saves it to agents.toml.
use super::*;

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub name: String,
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A configured gateway (Claude Code only); `model` is then one of its models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Overrides the global `dangerously_skip_permissions` for this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dangerously_skip_permissions: Option<bool>,
    /// Reasoning effort for this agent's threads: low, medium, high, xhigh or max.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}
fn is_yes(b: &bool) -> bool {
    *b
}
pub fn provider(harness: &str) -> Option<Provider> {
    Some(match harness {
        "claude" => Provider::Claude,
        "agy" => Provider::Agy,
        "codex" => Provider::Codex,
        "dsh" => Provider::Dsh,
        "fake" => Provider::Fake,
        _ => return None,
    })
}
fn word(s: &str) -> bool {
    (1..=24).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
impl Agent {
    pub fn new(name: &str, harness: &str) -> Self {
        Self {
            name: name.into(),
            harness: harness.into(),
            model: None,
            route: None,
            dangerously_skip_permissions: None,
            effort: None,
            enabled: true,
        }
    }
    pub fn provider(&self) -> Provider {
        provider(&self.harness).unwrap_or_default()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            word(&self.name),
            "agent names use 1-24 letters, digits, . _ -"
        );
        ensure!(
            provider(&self.harness).is_some(),
            "agent {}: harness must be claude, codex, agy, dsh or fake",
            self.name
        );
        provider::Options {
            path: None,
            model: self.model.clone(),
        }
        .validate()
        .with_context(|| format!("agent {}", self.name))?;
        ensure!(
            self.route.is_none() || (self.harness == "claude" && self.model.is_some()),
            "agent {}: a route needs harness claude and a model",
            self.name
        );
        ensure!(
            self.effort
                .as_deref()
                .is_none_or(|e| wire::EFFORTS.contains(&e)),
            "agent {}: effort must be low, medium, high, xhigh or max",
            self.name
        );
        Ok(())
    }
    /// "Claude Code · sonnet", "openrouter / x-ai/grok-4".
    pub fn label(&self) -> String {
        match (&self.route, &self.model) {
            (Some(r), Some(m)) => format!("{r} / {m}"),
            (_, m) => format!(
                "{} · {}",
                self.provider().label(),
                m.as_deref().unwrap_or("default model")
            ),
        }
    }
    pub fn skip(&self, global: bool) -> bool {
        self.dangerously_skip_permissions.unwrap_or(global)
    }
    /// Why the agent can't run right now, if it can't.
    pub fn problem(&self, cfg: &config::Config) -> Option<&'static str> {
        if !self.enabled {
            return Some("disabled");
        }
        let p = self.provider();
        if p != Provider::Fake {
            let configured = (p == Provider::Claude)
                .then_some(cfg.claude.path.as_deref())
                .flatten();
            if harness::find(p.name(), configured).is_none() {
                return Some("not installed");
            }
        }
        if let (Some(r), Some(m)) = (&self.route, &self.model)
            && provider::Gateway::select(cfg, r, m).is_err()
        {
            return Some("route unavailable");
        }
        None
    }
    pub fn gateway(&self, cfg: &config::Config) -> Option<provider::Gateway> {
        provider::Gateway::select(cfg, self.route.as_deref()?, self.model.as_deref()?).ok()
    }
}
/// The configured roster, else one agent per installed harness; DeepSeek
/// Harness comes last, so it runs new sessions when none of the others is there.
pub fn roster(cfg: &config::Config) -> Vec<Agent> {
    if !cfg.agents.is_empty() {
        return cfg.agents.clone();
    }
    let mut out = vec![];
    for name in ["claude", "codex", "agy", "dsh"] {
        let configured = (name == "claude")
            .then_some(cfg.claude.path.as_deref())
            .flatten();
        if harness::find(name, configured).is_some() {
            out.push(Agent::new(name, name));
        }
    }
    out
}
/// Ready agents in boot order, with their 1-based slot.
pub fn ready(cfg: &config::Config) -> Vec<(usize, Agent)> {
    roster(cfg)
        .into_iter()
        .enumerate()
        .filter(|(_, a)| a.problem(cfg).is_none())
        .map(|(i, a)| (i + 1, a))
        .collect()
}
pub fn find(cfg: &config::Config, name: &str) -> Option<Agent> {
    roster(cfg).into_iter().find(|a| a.name == name)
}
/// Subagent candidates: #2 onward, else #1 when it is the only one.
pub fn pool(cfg: &config::Config) -> Vec<Agent> {
    let ready = ready(cfg);
    let rest: Vec<Agent> = ready
        .iter()
        .filter(|(slot, _)| *slot > 1)
        .map(|(_, a)| a.clone())
        .collect();
    if rest.is_empty() {
        ready.into_iter().map(|(_, a)| a).collect()
    } else {
        rest
    }
}
/// Settings the Agents screen owns, written with the roster.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub skip: bool,
    pub max_subagents: usize,
    pub delegate: bool,
}
impl Settings {
    pub fn of(cfg: &config::Config) -> Self {
        Self {
            skip: cfg.dangerously_skip_permissions,
            max_subagents: cfg.max_subagents,
            delegate: cfg.delegate,
        }
    }
}
pub fn path() -> Result<PathBuf> {
    Ok(config::dir()?.join("agents.toml"))
}
/// Save the roster to agents.toml (validated, atomic).
pub fn save(agents: &[Agent], s: &Settings) -> Result<()> {
    #[derive(serde::Serialize)]
    struct File<'a> {
        dangerously_skip_permissions: bool,
        max_subagents: usize,
        delegate: bool,
        agents: &'a [Agent],
    }
    let text = format!(
        "# Written by koyori's Agents screen (/agents). Boot order: #1 runs new\n# threads, the rest take subagent work in order.\n{}",
        toml::to_string(&File {
            dangerously_skip_permissions: s.skip,
            max_subagents: s.max_subagents,
            delegate: s.delegate,
            agents,
        })?
    );
    config::check(&text)?;
    let dir = config::dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = path()?;
    let tmp = dir.join(format!(".agents.{}", engine::id()));
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow::anyhow!("cannot write {}: {e}", path.display())
        })
}
/// A name for a new agent of this harness: "codex", "codex-2", …
pub fn fresh_name(agents: &[Agent], harness: &str) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                harness.to_owned()
            } else {
                format!("{harness}-{n}")
            }
        })
        .find(|n| agents.iter().all(|a| &a.name != n))
        .unwrap()
}
