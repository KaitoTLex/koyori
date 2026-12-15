use super::*;
use serde::Deserialize;
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
};
#[derive(Default, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub durable_drafts: bool,
    pub plan_first: bool,
    watch: Vec<String>,
    notify: Vec<String>,
    max_files: Option<usize>,
    max_lines: Option<usize>,
    tokens: Option<u64>,
    seconds: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    projects: HashMap<String, Rules>,
}
impl Rules {
    pub fn load(root: &Path) -> Result<Self> {
        let base = home("XDG_CONFIG_HOME", ".config")?;
        ensure!(base.is_absolute(), "absolute XDG required");
        let dir = base.join("koyori");
        let file = dir.join("gates.toml");
        for p in [&base, &dir, &file] {
            let m = match fs::symlink_metadata(p) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
                Err(e) => return Err(e.into()),
            };
            ensure!(
                m.uid() == unsafe { libc::geteuid() }
                    && m.mode() & 0o022 == 0
                    && if p == &file {
                        m.is_file() && m.nlink() == 1 && m.len() <= 65536
                    } else {
                        m.is_dir()
                    },
                "untrusted gate config"
            );
        }
        let mut cfg: Config = toml::from_str(&fs::read_to_string(&file)?)
            .ok()
            .context("invalid gates.toml")?;
        for (key, r) in &cfg.projects {
            ensure!(
                Path::new(key).is_absolute()
                    && r.seconds != Some(0)
                    && r.tokens != Some(0)
                    && r.watch.iter().chain(&r.notify).all(|p| !p.is_empty()
                        && p.len() <= 256
                        && !p.contains(['\0', '[', ']', '\\'])
                        && !p.starts_with('/')),
                "invalid gate setting"
            );
        }
        let rules = cfg
            .projects
            .remove(root.to_str().context("project")?)
            .unwrap_or_default();
        if rules.durable_drafts {
            let path = file.canonicalize()?;
            ensure!(
                path == file && !path.starts_with(root),
                "keep draft config outside project, without symlinks"
            );
        }
        Ok(rules)
    }
    /// Any gate set for this project (durable drafts are not a gate).
    pub fn configured(&self) -> bool {
        self.plan_first
            || !self.watch.is_empty()
            || !self.notify.is_empty()
            || self.max_files.is_some()
            || self.max_lines.is_some()
            || self.tokens.is_some()
            || self.seconds.is_some()
    }
    pub fn bar(&self) -> String {
        let mut names = String::from("G");
        if self.plan_first {
            names.push('P')
        }
        if !self.watch.is_empty() {
            names.push('W')
        }
        if self.max_files.is_some() || self.max_lines.is_some() {
            names.push('S')
        }
        let mut detect = names.clone();
        if self.tokens.is_some() || self.seconds.is_some() {
            detect.push('B')
        }
        if !self.notify.is_empty() {
            detect.push('N')
        }
        format!("Req enforced:{names} detect-only:{detect}")
    }
}
// Match slash-separated components. ** spans zero or more components.
fn glob(p: &str, s: &str) -> bool {
    let parts: Vec<_> = s.split('/').collect();
    let mut ok = vec![false; parts.len() + 1];
    ok[0] = true;
    for pat in p.split('/') {
        if pat == "**" {
            for i in 1..ok.len() {
                ok[i] |= ok[i - 1]
            }
        } else {
            let Ok(pattern) = std::ffi::CString::new(pat) else {
                return false;
            };
            for i in (1..ok.len()).rev() {
                ok[i] = ok[i - 1]
                    && std::ffi::CString::new(parts[i - 1]).is_ok_and(|x| unsafe {
                        libc::fnmatch(pattern.as_ptr(), x.as_ptr(), 0) == 0
                    });
            }
            ok[0] = false;
        }
    }
    ok[parts.len()]
}
#[derive(Default)]
struct Size {
    paths: HashSet<String>,
    lines: usize,
}
pub struct Monitor {
    pub rules: Rules,
    /// The thread's project: paths are matched relative to it.
    root: PathBuf,
    start: Instant,
    spent: (u64, u64),
    requested: Size,
    reported: Size,
    pending: HashMap<String, V>,
    allowed: HashMap<String, V>,
    pub stopped: bool,
}
impl Monitor {
    pub fn new(rules: Rules, db: &Store) -> Result<Self> {
        let root = match db.root() {
            Some(root) => root.to_path_buf(),
            None => env::current_dir()?,
        };
        Ok(Self {
            rules,
            root,
            start: Instant::now(),
            spent: db.spent()?,
            requested: Size::default(),
            reported: Size::default(),
            pending: HashMap::new(),
            allowed: HashMap::new(),
            stopped: false,
        })
    }
    pub fn budget(&mut self, db: &mut Store, usage: Option<&V>) -> Result<bool> {
        let ms = self.start.elapsed().as_millis() as u64;
        let tokens = usage.map_or(0, |v| {
            v["input_tokens"]
                .as_u64()
                .unwrap_or(0)
                .saturating_add(v["output_tokens"].as_u64().unwrap_or(0))
        });
        let total = self.spent.0.saturating_add(tokens);
        let seconds = self.spent.1.saturating_add(ms) / 1000;
        if self.rules.tokens.is_some_and(|n| total >= n)
            || self.rules.seconds.is_some_and(|n| seconds >= n)
        {
            db.record("gate",&json!({"rule":"Budget","tokens":total,"seconds":seconds,"token_limit":self.rules.tokens,"seconds_limit":self.rules.seconds}).to_string())?;
            self.stopped = true;
        } else if usage.is_some() {
            db.record("meter", &json!({"tokens":tokens,"ms":ms}).to_string())?;
        }
        Ok(self.stopped)
    }
    pub fn remember(&mut self, id: &str, name: &str, input: &V) {
        self.allowed.insert(id.into(), json!([name, input]));
    }
    pub fn check(
        &mut self,
        db: &mut Store,
        name: &str,
        id: &str,
        input: &V,
        request: bool,
    ) -> Result<String> {
        let r = &self.rules;
        if !request {
            match name {
                "TodoWrite" if r.plan_first => {
                    ensure!(
                        input["todos"].as_array().is_some_and(|a| !a.is_empty()),
                        "empty plan"
                    );
                    db.record(
                        "gate",
                        &json!({"rule":"Plan first","id":id,"plan":input["todos"]}).to_string(),
                    )?;
                }
                "koyori_decision" | "mcp__koyori__decision"
                    if ["choice", "reason"].iter().all(|k| {
                        input[k]
                            .as_str()
                            .is_some_and(|s| !s.trim().is_empty() && s.len() <= 1024)
                    }) =>
                {
                    db.record("decision",&json!({"rule":"Decision","id":id,"choice":input["choice"],"reason":input["reason"]}).to_string())?;
                }
                _ => (),
            }
        }
        let mut flags = Vec::new();
        let mut notify = false;
        let size = if request {
            &mut self.requested
        } else {
            &mut self.reported
        };
        if matches!(
            name,
            "Bash" | "Edit" | "Write" | "NotebookEdit" | "MultiEdit"
        ) {
            if r.plan_first && !db.granted()? {
                flags.push("plan required")
            }
            if name == "Bash" {
                let cmd = input["command"].as_str().unwrap_or("").to_ascii_lowercase();
                if [
                    "commit",
                    "push",
                    "pr create",
                    "mr create",
                    "pull-request",
                    "pulls",
                ]
                .iter()
                .any(|s| cmd.contains(s))
                {
                    flags.push("Git")
                }
            } else {
                let path = input["file_path"]
                    .as_str()
                    .or_else(|| input["notebook_path"].as_str())
                    .unwrap_or("?");
                let path = Path::new(path);
                let rel = path
                    .strip_prefix(&self.root)
                    .unwrap_or(path)
                    .components()
                    .collect::<PathBuf>();
                let path = rel.to_string_lossy();
                if r.watch.iter().any(|p| glob(p, &path)) {
                    flags.push("watch")
                }
                notify = r.notify.iter().any(|p| glob(p, &path));
                size.paths.insert(path.into_owned());
                for edit in
                    std::iter::once(input).chain(input["edits"].as_array().into_iter().flatten())
                {
                    for k in ["content", "old_string", "new_string", "new_source"] {
                        size.lines += edit[k].as_str().unwrap_or("").lines().count()
                    }
                }
                if r.max_files.is_some_and(|n| size.paths.len() > n)
                    || r.max_lines.is_some_and(|n| size.lines > n)
                {
                    flags.push("size")
                }
            }
        }
        let label = flags.join(" + ");
        if !label.is_empty() || notify {
            let evidence = json!({"rule":if notify && label.is_empty(){"Watch notice"}else{&label},"tool":name,"input":input,"id":id,"files":size.paths.len(),"lines":size.lines});
            if notify {
                db.record("notice", &evidence.to_string())?;
            }
            if !label.is_empty() {
                if request {
                    db.record("observation", &evidence.to_string())?;
                } else {
                    self.pending.insert(id.into(), evidence);
                }
            }
        }
        Ok(label)
    }
    pub fn detect(&mut self, db: &mut Store, id: Option<&str>) -> Result<bool> {
        for (key, v) in &self.pending {
            if id.is_some_and(|i| key != i) {
                continue;
            }
            if self.allowed.get(key) != Some(&json!([v["tool"], v["input"]])) {
                db.record("gate", &v.to_string())?;
                self.stopped = true;
            }
        }
        if let Some(id) = id {
            self.pending.remove(id);
        }
        Ok(self.stopped)
    }
}
