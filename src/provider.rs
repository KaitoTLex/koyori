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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Provider {
    #[default]
    Fake,
    Claude,
    Agy,
    Codex,
    /// DeepSeek Harness (`dsh`), driven over ACP like Antigravity.
    Dsh,
}
impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fake => "fake",
            Self::Claude => "claude",
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Dsh => "dsh",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Fake => "Fake",
            Self::Claude => "Claude Code",
            Self::Agy => "Antigravity",
            Self::Codex => "Codex",
            Self::Dsh => "DeepSeek Harness",
        }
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
                    // OpenRouter's `~vendor/model-latest` aliases.
                    && m.strip_prefix('~').unwrap_or(m).bytes().enumerate().all(|(i, b)| {
                        b.is_ascii_alphanumeric() || (i > 0 && b"-._:/".contains(&b))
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
