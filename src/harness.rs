//! Harness CLI discovery and explicit installs. Search order: the configured
//! path, then ~/.local/bin, then each vendor's usual install dir, then PATH.
//! Nothing is downloaded or updated unless the user confirms an install.
use super::*;
use std::{
    fs::OpenOptions,
    io::{BufRead, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Command,
};

pub struct Known {
    pub name: &'static str,
    pub label: &'static str,
    /// The vendor's documented installer; run only after confirmation.
    pub install: &'static str,
    /// How to sign in once installed.
    pub login: &'static str,
    /// Usual install dirs relative to HOME, besides ~/.local/bin.
    extra: &'static [&'static str],
    /// koyori can drive it today.
    pub adapter: bool,
}
/// In the default boot order (Provider::BOOT).
pub const KNOWN: [Known; 5] = [
    Known {
        name: "opencode",
        label: "OpenCode",
        install: "curl -fsSL https://opencode.ai/install | bash",
        login: "run `opencode auth login`",
        extra: &[".opencode/bin", "bin"],
        adapter: true,
    },
    Known {
        name: "dsh",
        label: "DeepSeek Harness",
        install: "npm install --global --prefix \"$HOME/.local\" @deepseek-ai/dsh",
        login: "set DEEPSEEK_API_KEY, or run `dsh web` once and save a key",
        extra: &[".npm-global/bin"],
        adapter: true,
    },
    Known {
        name: "claude",
        label: "Claude Code",
        install: "curl -fsSL https://claude.ai/install.sh | bash",
        login: "run `claude` once and sign in",
        extra: &[".claude/local"],
        adapter: true,
    },
    Known {
        name: "codex",
        label: "Codex",
        // A user prefix: a global npm prefix is read-only on NixOS.
        install: "npm install --global --prefix \"$HOME/.local\" @openai/codex",
        login: "run `codex login`",
        extra: &[".npm-global/bin"],
        adapter: true,
    },
    Known {
        name: "agy",
        label: "Antigravity",
        install: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        login: "run `agy login`",
        extra: &[],
        adapter: true,
    },
];
pub fn known(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.name == name)
}
/// Candidate executables in search order. A configured path replaces the search.
pub fn candidates(name: &str, configured: Option<&Path>) -> Vec<PathBuf> {
    if let Some(p) = configured {
        return vec![p.to_path_buf()];
    }
    let mut out = vec![];
    if let Ok(home) = home("HOME", "") {
        out.push(home.join(".local/bin").join(name));
        for dir in known(name).map_or(&[][..], |k| k.extra) {
            out.push(home.join(dir).join(name));
        }
    }
    if let Some(path) = env::var_os("PATH") {
        out.extend(
            env::split_paths(&path)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(name)),
        )
    }
    out
}
fn executable(p: &Path) -> bool {
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub fn find(name: &str, configured: Option<&Path>) -> Option<PathBuf> {
    candidates(name, configured)
        .into_iter()
        .find(|p| executable(p))
}
fn configured<'a>(cfg: &'a config::Config, name: &str) -> Option<&'a Path> {
    (name == "claude").then_some(cfg.claude.path.as_deref())?
}
/// Every known harness with the executable found for it, if any.
pub fn scan(cfg: &config::Config) -> Vec<(&'static Known, Option<PathBuf>)> {
    KNOWN
        .iter()
        .map(|k| (k, find(k.name, configured(cfg, k.name))))
        .collect()
}
/// Short display form: ~/.local/bin/claude instead of /home/me/.local/bin/claude.
pub fn short(p: &Path) -> String {
    match home("HOME", "")
        .ok()
        .and_then(|h| p.strip_prefix(h).ok().map(Path::to_owned))
    {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

/// Projects the user agreed to run harnesses in, one canonical path per line.
pub fn trusted(state: &Path, project: &Path) -> bool {
    std::fs::read_to_string(state.join("trusted"))
        .is_ok_and(|s| s.lines().any(|line| Path::new(line) == project))
}
pub fn trust(state: &Path, project: &Path) -> Result<()> {
    let line = project.to_str().context("non-UTF8 project")?;
    ensure!(
        project.is_absolute() && !line.contains('\n'),
        "invalid project path"
    );
    if trusted(state, project) {
        return Ok(());
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("trusted"))?;
    writeln!(f, "{line}")?;
    f.sync_all()?;
    Ok(())
}

/// Runs the vendor installer with the terminal attached. Caller confirms first.
pub fn run_installer(k: &Known) -> Result<String> {
    println!("\n{}: {}\n", k.label, k.install);
    let status = Command::new("sh")
        .arg("-c")
        .arg(k.install)
        .status()
        .context("could not start sh")?;
    ensure!(status.success(), "{} installer failed ({status})", k.label);
    Ok(match find(k.name, None) {
        Some(p) => format!("{} installed at {} · {}", k.label, short(&p), k.login),
        None => format!(
            "{} installed, but not in ~/.local/bin or PATH yet; open a new shell",
            k.label
        ),
    })
}
pub fn list(cfg: &config::Config) -> Result<()> {
    // koyori's own agent leads the boot order when it has a backend.
    println!(
        "{:<9}{}  {}",
        "direct",
        direct::summary(cfg),
        match (direct::usable(cfg), direct::bootable(cfg)) {
            (true, true) => "ready",
            (true, false) => "ready once a model is picked in /model",
            _ => "no backend",
        }
    );
    for (k, found) in scan(cfg) {
        match found {
            Some(p) => {
                let real = p.canonicalize().unwrap_or_else(|_| p.clone());
                let target = if real == p {
                    String::new()
                } else {
                    format!(" -> {}", real.display())
                };
                let state = if k.adapter {
                    "ready"
                } else {
                    "found (koyori has no adapter for it yet)"
                };
                println!("{:<9}{}{target}  {state}", k.name, p.display());
            }
            None => println!(
                "{:<9}not installed · koyori harness install {}",
                k.name, k.name
            ),
        }
    }
    Ok(())
}
pub fn install_cli(cfg: &config::Config, name: &str, yes: bool) -> Result<()> {
    ensure!(
        name != "direct",
        "Direct is koyori's own agent: nothing to install. It runs on a logged-in Claude Code or OpenCode, or an API key added with /connect"
    );
    let k = known(name).context("unknown harness; choose opencode, dsh, claude, codex or agy")?;
    if let Some(p) = find(name, configured(cfg, name)) {
        println!("{} is already installed: {}", k.label, p.display());
        if p.canonicalize()?.starts_with("/nix/store") {
            println!("Nix-managed; update it through Nix");
        }
        return Ok(());
    }
    println!("{} installer: {}", k.label, k.install);
    if !yes {
        print!("Run it now? [y/N] ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().lock().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            println!("Not installed");
            return Ok(());
        }
    }
    println!("{}", run_installer(k)?);
    Ok(())
}
