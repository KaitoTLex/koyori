use super::*;
#[derive(Clone, PartialEq)]
pub struct Gateway {
    pub name: String,
    pub model: String,
    pub identity: String,
}
impl Gateway {
    pub fn select(c: &config::Config, name: &str, model: &str) -> Result<Self> {
        let route = c.gateways.get(name).context("unknown gateway")?;
        ensure!(
            route.compatibility("claude") == "candidate"
                && route.declared_models().any(|m| m == model),
            "unsupported Claude gateway or undeclared model"
        );
        Ok(Self {
            name: name.into(),
            model: model.into(),
            identity: route.identity(name, model),
        })
    }
    pub fn settings(&self) -> Result<engine::gateway::Settings> {
        let c = config::load()?;
        ensure!(
            Self::select(&c, &self.name, &self.model)? == *self,
            "gateway changed; reselect"
        );
        c.gateways[&self.name]
            .settings(&self.name, "claude", &self.model)
            .map_err(|_| anyhow::anyhow!("gateway key unavailable"))
    }
    pub fn label(&self) -> String {
        format!("{} / {}", self.name, self.model)
    }
}
use std::os::unix::fs::PermissionsExt;
/// In the default boot order, then the offline demo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Provider {
    /// Direct: koyori's own agent loop (`koyori agent`) on models from installed CLIs or API keys
    Direct,
    /// OpenCode (`opencode acp`), over ACP
    #[value(name = "opencode")]
    OpenCode,
    /// DeepSeek Harness (`dsh --profile acp`), over ACP
    Dsh,
    /// Claude Code (stream-json)
    Claude,
    /// Codex (`codex app-server`)
    Codex,
    /// Antigravity (`agy acp`), over ACP
    Agy,
    /// The offline demo
    #[default]
    Fake,
}
impl Provider {
    /// The harnesses koyori drives, in the default boot order: its own
    /// agent first, then the CLIs.
    pub const BOOT: [Provider; 6] = [
        Self::Direct,
        Self::OpenCode,
        Self::Dsh,
        Self::Claude,
        Self::Codex,
        Self::Agy,
    ];
    /// The harness CLIs, in boot order (harness::KNOWN).
    #[cfg(test)]
    pub const CLIS: [Provider; 5] = [
        Self::OpenCode,
        Self::Dsh,
        Self::Claude,
        Self::Codex,
        Self::Agy,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Fake => "fake",
            Self::Claude => "claude",
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Dsh => "dsh",
            Self::OpenCode => "opencode",
            Self::Direct => "direct",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Fake => "Fake",
            Self::Claude => "Claude Code",
            Self::Agy => "Antigravity",
            Self::Codex => "Codex",
            Self::Dsh => "DeepSeek Harness",
            Self::OpenCode => "OpenCode",
            Self::Direct => "Direct",
        }
    }
    /// It can run now: Direct with a backend, a CLI when installed.
    pub fn ready(self, cfg: &config::Config) -> bool {
        match self {
            Self::Fake => true,
            Self::Direct => direct::usable(cfg),
            Self::Claude => harness::find("claude", cfg.claude.path.as_deref()).is_some(),
            p => harness::find(p.name(), None).is_some(),
        }
    }
    /// The harness a config, roster entry or saved thread names.
    pub fn named(name: &str) -> Option<Self> {
        Self::BOOT
            .into_iter()
            .chain([Self::Fake])
            .find(|p| p.name() == name)
    }
    /// Variables of koyori's environment this harness reads besides the
    /// common ones (child.rs): DeepSeek Harness its key and home; OpenCode
    /// its config variables and provider keys, as its config names them;
    /// Direct those of OpenCode (its pipe), the base URLs of providers it
    /// reaches with keys, Claude Code's config dir and koyori's own config.
    pub fn passed_env(self) -> Vec<(String, std::ffi::OsString)> {
        let opencode = |k: &str| {
            ["OPENCODE_CONFIG", "OPENCODE_DISABLE_", "OPENCODE_MODELS_"]
                .iter()
                .any(|p| k.starts_with(p))
                || (k.ends_with("_API_KEY") && k.len() > 8)
        };
        env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v)))
            .filter(|(k, _)| match self {
                Self::Dsh => k == "DEEPSEEK_API_KEY" || k == "DSH_HOME",
                Self::OpenCode => opencode(k),
                Self::Direct => {
                    opencode(k)
                        || matches!(
                            k.as_str(),
                            "OPENAI_BASE_URL"
                                | "ANTHROPIC_BASE_URL"
                                | "CLAUDE_CONFIG_DIR"
                                | "KOYORI_CONFIG"
                        )
                }
                _ => false,
            })
            .collect()
    }
}
#[derive(Default, Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub path: Option<PathBuf>,
    pub model: Option<String>,
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.path.as_ref().is_none_or(|p| p.is_absolute()),
            "absolute Claude path required"
        );
        ensure!(
            self.model
                .as_ref()
                .is_none_or(|m| (1..=128).contains(&m.len())
                    && !m.starts_with('-')
                    // OpenRouter's `~vendor/model-latest` aliases, also behind
                    // a provider as OpenCode lists them (`openrouter/~vendor/…`).
                    && m.strip_prefix('~').unwrap_or(m).bytes().enumerate().all(|(i, b)| {
                        b.is_ascii_alphanumeric() || (i > 0 && b"-._:/~".contains(&b))
                    })),
            "invalid model"
        );
        Ok(())
    }
    /// Configured path, else ~/.local/bin, the native installer's dirs, then PATH.
    pub fn discover(&self) -> Result<PathBuf> {
        for path in harness::candidates("claude", self.path.as_deref()) {
            if let Ok(m) = path.metadata() {
                ensure!(
                    path.is_absolute() && m.is_file() && m.permissions().mode() & 0o111 != 0,
                    "Claude not executable"
                );
                return Ok(path);
            }
        }
        anyhow::bail!("Claude missing · /connect installs Claude Code")
    }
    pub fn doctor(&self) -> Result<()> {
        match self.discover() {
            Ok(path) => {
                let real = path.canonicalize()?;
                println!("claude: {path:?} -> {real:?}");
                if real.starts_with("/nix/store") {
                    println!("Nix-managed; no in-place updates");
                }
                if let Some(loader) = loader::interpreter(&real)
                    && matches!(loader.try_exists(), Ok(false))
                {
                    println!(
                        "missing loader {loader:?}; on NixOS use nix-ld or the nixpkgs package"
                    );
                }
            }
            Err(e) => println!("{e}; vendor reference only: https://code.claude.com/docs/en/setup"),
        }
        println!("experimental stream-json; version/login unknown (passive; no execution)");
        Ok(())
    }
}
