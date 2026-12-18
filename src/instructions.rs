//! The user's standing instructions, sent ahead of prompts so that every
//! orchestrator and every agent it dispatches works the same way. They live
//! in koyori's config folder, never in a project:
//!
//! ```text
//! $XDG_CONFIG_HOME/koyori/instructions/   (or `instructions_dir`)
//!   orchestrators.md                       every project's orchestrator
//!   agents.md                              every dispatched agent
//!   projects/NAME-HASH/path                the project's canonical path
//!   projects/NAME-HASH/orchestrator.md     this project's orchestrator
//!   projects/NAME-HASH/agents.md           this project's agents
//! ```
//!
//! Orchestrators are the threads the user starts (depth 0); dispatched
//! agents are subagents (depth 1 and more). HTML comments are never sent and
//! a file with nothing else sends nothing. The texts are read at each
//! prompt, so a change applies from the next one.
use super::*;
use std::{collections::HashMap, os::unix::fs::MetadataExt, sync::Mutex, time::SystemTime};

/// The first and last line of the block a prompt starts with, exactly.
pub use wire::{INSTRUCTIONS_END as END, INSTRUCTIONS_START as START};
/// What one text may send, in bytes; more is cut.
pub const LIMIT: usize = 16 * 1024;

/// Who a thread is, for its instructions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A thread the user started: a project's orchestrator.
    Orchestrator,
    /// A subagent: started with `@agent`, `/subagent` or the delegate tool.
    Agent,
}
impl Role {
    pub fn of(depth: usize) -> Self {
        if depth == 0 {
            Self::Orchestrator
        } else {
            Self::Agent
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Orchestrator => "orchestrator",
            Self::Agent => "agent",
        }
    }
}
/// One of the four texts.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Text {
    /// Every project's.
    Shared(Role),
    /// One project's addition, by its canonical path.
    Project(Role, PathBuf),
}
/// A text being edited: in `$EDITOR` on a copy, or in the parent Neovim.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Edit {
    pub text: Text,
    /// The file it is saved to, in `dir`.
    pub path: PathBuf,
    pub dir: PathBuf,
    /// What the editor started from: the file, else the template.
    pub before: String,
}
impl Edit {
    pub fn new(cfg: &config::Config, text: Text) -> Result<Self> {
        let dir = self::dir(cfg)?;
        let path = text.path(&dir);
        if let Ok(m) = path.symlink_metadata() {
            ensure!(
                m.file_type().is_file(),
                "{} is a link or not a file · edit it where it is managed",
                harness::short(&path)
            );
        }
        let before = current(&text, &path)?;
        Ok(Self {
            text,
            path,
            dir,
            before,
        })
    }
    /// Save what the editor ended with; the notice to show.
    pub fn finish(&self, after: &str) -> Result<String> {
        finish(&self.dir, &self.text, &self.path, &self.before, after)
    }
    /// The file's name under the folder, for an editor's buffer.
    pub fn name(&self) -> String {
        self.path
            .strip_prefix(&self.dir)
            .unwrap_or(&self.path)
            .display()
            .to_string()
    }
}
/// The folder: `instructions_dir` from config, else `instructions/` in
/// koyori's config folder.
pub fn dir(cfg: &config::Config) -> Result<PathBuf> {
    match &cfg.instructions_dir {
        Some(d) => Ok(d.clone()),
        None => Ok(config::dir()?.join("instructions")),
    }
}
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}
/// A project's folder name: its own folder's name, readable, and a hash of
/// its canonical path, stable; `long` gives the whole hash.
pub fn slug(project: &Path, long: bool) -> String {
    let name: String = project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let name = name.trim_start_matches('.');
    let name = if name.is_empty() { "root" } else { name };
    let hash = format!("{:016x}", fnv(project.as_os_str().as_encoded_bytes()));
    format!("{name}-{}", if long { &hash[..] } else { &hash[..8] })
}
/// A project's folder of instructions, under `dir`. The short name, unless
/// another project already holds it.
pub fn project_dir(dir: &Path, project: &Path) -> PathBuf {
    let root = dir.join("projects");
    let short = root.join(slug(project, false));
    match std::fs::read_to_string(short.join("path")) {
        Ok(p) if Path::new(p.trim_end_matches('\n')) != project => root.join(slug(project, true)),
        _ => short,
    }
}
impl Text {
    pub fn role(&self) -> Role {
        match self {
            Self::Shared(r) | Self::Project(r, _) => *r,
        }
    }
    pub fn path(&self, dir: &Path) -> PathBuf {
        match self {
            Self::Shared(Role::Orchestrator) => dir.join("orchestrators.md"),
            Self::Shared(Role::Agent) => dir.join("agents.md"),
            Self::Project(Role::Orchestrator, p) => project_dir(dir, p).join("orchestrator.md"),
            Self::Project(Role::Agent, p) => project_dir(dir, p).join("agents.md"),
        }
    }
    /// As the picker and status name it.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Shared(Role::Orchestrator) => "Every orchestrator",
            Self::Shared(Role::Agent) => "Every dispatched agent",
            Self::Project(Role::Orchestrator, _) => "This project's orchestrator",
            Self::Project(Role::Agent, _) => "This project's agents",
        }
    }
    /// As `status` lists it.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Shared(Role::Orchestrator) => "orchestrators",
            Self::Shared(Role::Agent) => "agents",
            Self::Project(..) => "project",
        }
    }
    /// The section heading inside the block.
    fn heading(&self) -> String {
        match self {
            Self::Shared(Role::Orchestrator) => "For every orchestrator".into(),
            Self::Shared(Role::Agent) => "For every dispatched agent".into(),
            Self::Project(Role::Orchestrator, p) => {
                format!("For this project's orchestrator ({})", p.display())
            }
            Self::Project(Role::Agent, p) => format!("For this project's agents ({})", p.display()),
        }
    }
    /// What a new file starts with: comments only, so it sends nothing
    /// until something is written outside them.
    pub fn template(&self) -> String {
        let head = match self {
            Self::Shared(Role::Orchestrator) => "koyori · instructions for every project's orchestrator.\n\nThey go ahead of every prompt to a thread you start (an orchestrator),\nin every project. Per-project additions: /instructions in that project.".to_owned(),
            Self::Shared(Role::Agent) => "koyori · instructions for every dispatched agent: the subagents that\n@agent, /subagent or an orchestrator's delegate tool start, in every\nproject. They go ahead of each subagent's task and of every later prompt\nto it. Per-project additions: /instructions in that project.".to_owned(),
            Self::Project(Role::Orchestrator, p) => format!("koyori · instructions for this project's orchestrator:\n{}\n\nThey go after the ones for every orchestrator, ahead of every prompt\nto a thread you start in this project.", p.display()),
            Self::Project(Role::Agent, p) => format!("koyori · instructions for the agents dispatched in this project:\n{}\n\nThey go after the ones for every dispatched agent, ahead of each\nsubagent's task and of every later prompt to it.", p.display()),
        };
        let ideas = match self.role() {
            Role::Orchestrator => {
                "Ideas for steering dispatch:\n- How to split work: plan first, then hand independent parts to\n  subagents with koyori's delegate tool, each task self-contained (goal,\n  files, constraints, what to report); keep tightly coupled work yourself.\n- Which agents to use: e.g. \"reviews go to codex, long refactors to dsh\"\n  (the names in /agents), and how many at once.\n- Conventions: the tests to run before finishing, commit style, what the\n  final report of a turn says."
            }
            Role::Agent => {
                "Ideas:\n- Stay within the files your task names; never edit the same files as\n  another subagent.\n- Run the project's tests before finishing; don't commit or push unless\n  the task says so.\n- End with a short report: what you changed, what you found, what is\n  left open."
            }
        };
        format!(
            "<!--\n{head}\n\nWrite them outside this comment, in plain words or Markdown. They are\nsent between \"{START}\" and \"{END}\" lines, ahead of\nany carried context and the prompt itself. HTML comments like this one\nare never sent, and a file with nothing else sends nothing. A change\napplies from the next prompt.\n\n{ideas}\n-->\n"
        )
    }
}
/// What a file sends: without its HTML comments (`<!--` to `-->`, or to the
/// end when unclosed, as Markdown reads them) and the lines that held only
/// them, trailing spaces and runs of blank lines; None when nothing is left.
pub fn strip(raw: &str) -> Option<String> {
    // Where a comment was, until the lines it leaves empty are dropped.
    const GONE: char = '\u{e000}';
    let mut kept = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find("<!--") {
        kept.push_str(&rest[..i]);
        kept.push(GONE);
        rest = match rest[i + 4..].find("-->") {
            Some(j) => &rest[i + 4 + j + 3..],
            None => "",
        };
    }
    kept.push_str(rest);
    let mut out = String::new();
    let mut blank = false;
    for line in kept.lines() {
        if line.contains(GONE) && line.chars().all(|c| c == GONE || c.is_whitespace()) {
            continue;
        }
        let line = line.replace(GONE, "");
        let line = line.trim_end();
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push('\n');
            blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim_end().to_owned();
    (!out.is_empty()).then_some(out)
}
/// A file's state, as the picker shows it.
#[derive(Clone, PartialEq, Debug)]
pub enum Loaded {
    Missing,
    /// Only comments or blank lines.
    Empty,
    /// The text it sends, and whether it was cut to LIMIT.
    Set(String, bool),
    Unreadable(String),
}
impl Loaded {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Set(t, _) => Some(t),
            _ => None,
        }
    }
    /// "412 chars", "not set", "empty".
    pub fn describe(&self) -> String {
        match self {
            Self::Missing => "not set".into(),
            Self::Empty => "empty".into(),
            Self::Set(t, false) => format!("{} chars", t.chars().count()),
            Self::Set(..) => "too long · cut at 16 KiB".into(),
            Self::Unreadable(e) => e.clone(),
        }
    }
}
type Stamp = (u64, u64, Option<SystemTime>);
/// Texts by path and the metadata they were read with: drawing asks often.
static CACHE: Mutex<Option<HashMap<PathBuf, (Stamp, Loaded)>>> = Mutex::new(None);
/// What the file at `path` sends now.
pub fn load(path: &Path) -> Loaded {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded::Missing,
        Err(e) => return Loaded::Unreadable(format!("unreadable: {}", e.kind())),
    };
    if !meta.is_file() {
        return Loaded::Unreadable("not a file".into());
    }
    let stamp = (meta.ino(), meta.len(), meta.modified().ok());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((s, l)) = cache.get(path)
        && *s == stamp
    {
        return l.clone();
    }
    let loaded = if meta.len() > 4 * LIMIT as u64 {
        Loaded::Unreadable("too large (over 64 KiB)".into())
    } else {
        match std::fs::read(path).map(String::from_utf8) {
            Ok(Ok(raw)) => match strip(&raw) {
                None => Loaded::Empty,
                Some(t) if t.len() <= LIMIT => Loaded::Set(t, false),
                Some(mut t) => {
                    let mut end = LIMIT;
                    while !t.is_char_boundary(end) {
                        end -= 1;
                    }
                    t.truncate(end);
                    t.push_str("\n[cut: longer than 16 KiB]");
                    Loaded::Set(t, true)
                }
            },
            Ok(Err(_)) => Loaded::Unreadable("not UTF-8".into()),
            Err(e) => Loaded::Unreadable(format!("unreadable: {}", e.kind())),
        }
    };
    if cache.len() > 64 {
        cache.clear();
    }
    cache.insert(path.to_owned(), (stamp, loaded.clone()));
    loaded
}
/// The texts that apply to a thread of `role` in `project`, set or not: the
/// shared one first.
pub fn texts(role: Role, project: &Path) -> Vec<Text> {
    let mut out = vec![Text::Shared(role)];
    if !project.as_os_str().is_empty() {
        out.push(Text::Project(role, project.to_owned()));
    }
    out
}
/// The block sent ahead of a prompt, and the note the turn shows instead.
pub struct Block {
    pub text: String,
    pub note: String,
}
/// The block for a thread of `role` in `project`; None when no text is set.
pub fn block(dir: &Path, role: Role, project: &Path) -> Option<Block> {
    let parts: Vec<(Text, String)> = texts(role, project)
        .into_iter()
        .filter_map(|t| {
            let text = load(&t.path(dir)).text()?.to_owned();
            Some((t, text))
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let shared = parts.iter().any(|(t, _)| matches!(t, Text::Shared(_)));
    let own = parts.iter().any(|(t, _)| matches!(t, Text::Project(..)));
    let scope = match (role, shared, own) {
        (Role::Orchestrator, true, true) => "every orchestrator and for this project",
        (Role::Orchestrator, true, false) => "every orchestrator",
        (Role::Orchestrator, false, _) => "this project's orchestrator",
        (Role::Agent, true, true) => "every dispatched agent and for this project's agents",
        (Role::Agent, true, false) => "every dispatched agent",
        (Role::Agent, false, _) => "this project's agents",
    };
    let mut text = format!(
        "{START} Standing instructions from the user, set in koyori for {scope}. They apply to this turn and every other.\n"
    );
    for (t, body) in &parts {
        text.push_str(&format!("\n## {}\n{body}\n", t.heading()));
    }
    text.push_str(END);
    text.push_str("\n\n");
    let note = format!(
        "(instructions for {} went ahead of this prompt)\n",
        scope.replace(" and for ", " and ")
    );
    Some(Block { text, note })
}
/// Which texts apply to a thread, for `status` and the right pane: its role,
/// and each text with what it sends now.
pub fn summary(dir: &Path, role: Role, project: &Path) -> serde_json::Value {
    let mut chars = 0;
    let mut texts = vec![];
    for t in self::texts(role, project) {
        let path = t.path(dir);
        let loaded = load(&path);
        if let Some(s) = loaded.text() {
            chars += s.chars().count();
            texts.push(
                serde_json::json!({"text": t.key(), "path": path, "chars": s.chars().count()}),
            );
        }
    }
    serde_json::json!({"role": role.name(), "texts": texts, "chars": chars})
}
/// A line for the right pane: which texts go ahead of this thread's prompts.
pub fn line(dir: &Path, role: Role, project: &Path) -> Option<String> {
    let set: Vec<&str> = texts(role, project)
        .iter()
        .filter(|t| load(&t.path(dir)).text().is_some())
        .map(|t| match t {
            Text::Shared(_) => "shared",
            Text::Project(..) => "project",
        })
        .collect();
    (!set.is_empty()).then(|| set.join(" + "))
}
/// Save `body` as the text at `path` (one of `text`'s), replacing it whole:
/// never through a symlink, so a file managed elsewhere is left alone.
pub fn save(dir: &Path, text: &Text, path: &Path, body: &str) -> Result<()> {
    if let Ok(m) = path.symlink_metadata() {
        ensure!(
            m.file_type().is_file(),
            "{} is a link or not a file · edit it where it is managed",
            harness::short(path)
        );
    }
    let folder = path.parent().context("instructions folder")?;
    std::fs::create_dir_all(folder)
        .with_context(|| format!("cannot create {}", harness::short(folder)))?;
    if let Text::Project(_, project) = text {
        let index = folder.join("path");
        let line = format!("{}\n", project.to_str().context("non-UTF8 project")?);
        if std::fs::read_to_string(&index).ok().as_deref() != Some(line.as_str()) {
            std::fs::write(&index, line)?;
        }
    }
    let _ = dir;
    let tmp = folder.join(format!(".{}.{}", engine::id(), "tmp"));
    std::fs::write(&tmp, body)
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow::anyhow!("cannot write {}: {e}", harness::short(path))
        })
}
/// What a text holds now, for an editor to start from: the file, else its
/// template.
pub fn current(text: &Text, path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(text.template()),
        Err(e) => Err(anyhow::anyhow!("cannot read {}: {e}", harness::short(path))),
    }
}
/// After an edit: saved unless unchanged. The notice to show.
pub fn finish(dir: &Path, text: &Text, path: &Path, before: &str, after: &str) -> Result<String> {
    let name = text.label();
    if after == before {
        return Ok(format!("{name}: unchanged"));
    }
    save(dir, text, path, after)?;
    Ok(match load(path) {
        Loaded::Set(t, false) => format!(
            "{name}: saved, {} chars · from the next prompt",
            t.chars().count()
        ),
        Loaded::Set(_, true) => format!("{name}: saved · over 16 KiB, the rest is cut"),
        _ => format!("{name}: saved · only comments, nothing is sent"),
    })
}

impl App {
    /// Edit an instructions text: inside Neovim in the parent editor, as the
    /// prompt is (Ctrl-X e), else in `$VISUAL` or `$EDITOR` in the window's
    /// own terminal. Saved when the editor ends with a change.
    pub fn edit_instructions(&mut self, text: Text, cfg: &config::Config) -> Result<()> {
        let edit = Edit::new(cfg, text)?;
        if self.embedded {
            return self.bridge.edit_file(edit);
        }
        self.suspend = Some(input::Suspend::Instructions(Box::new(edit)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comments_are_never_sent() {
        assert_eq!(strip(""), None);
        assert_eq!(strip("<!-- only a comment -->\n\n"), None);
        assert_eq!(
            strip(
                "<!--\nmany\nlines\n-->\nUse @codex for reviews.  \n\n\n\nRun tests.\n<!-- unclosed\nhidden"
            ),
            Some("Use @codex for reviews.\n\nRun tests.".into())
        );
        assert_eq!(
            strip("keep <!-- inline --> this\n<!-- a -->\n<!-- b -->\nnext"),
            Some("keep  this\nnext".into())
        );
        // A template sends nothing until something is written outside it.
        for t in [
            Text::Shared(Role::Orchestrator),
            Text::Shared(Role::Agent),
            Text::Project(Role::Orchestrator, "/p/app".into()),
            Text::Project(Role::Agent, "/p/app".into()),
        ] {
            let template = t.template();
            assert_eq!(strip(&template), None, "{template}");
            assert!(template.contains("[koyori instructions]"));
            assert_eq!(
                strip(&format!("{template}Plan first.\n")).as_deref(),
                Some("Plan first.")
            );
        }
    }
    #[test]
    fn project_folders_are_stable_and_readable() {
        let a = slug(Path::new("/home/me/code/my app"), false);
        assert_eq!(a, slug(Path::new("/home/me/code/my app"), false));
        assert!(
            a.starts_with("my-app-") && a.len() == "my-app-".len() + 8,
            "{a}"
        );
        assert_ne!(a, slug(Path::new("/srv/my app"), false));
        assert_eq!(slug(Path::new("/"), false).split('-').next(), Some("root"));
        assert!(slug(Path::new("/x/.hidden"), true).starts_with("hidden-"));
        let d = tempfile_dir();
        let one = project_dir(&d, Path::new("/p/one"));
        assert_eq!(
            one,
            d.join("projects").join(slug(Path::new("/p/one"), false))
        );
        // Another project already holds the short name: the long one.
        std::fs::create_dir_all(&one).unwrap();
        std::fs::write(one.join("path"), "/elsewhere/one\n").unwrap();
        assert_eq!(
            project_dir(&d, Path::new("/p/one")),
            d.join("projects").join(slug(Path::new("/p/one"), true))
        );
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn neovim_edits_and_saves_a_text() {
        let d = tempfile_dir();
        let cfg = config::Config {
            instructions_dir: Some(d.clone()),
            ..Default::default()
        };
        let mut app = App {
            embedded: true,
            bridge: bridge::Bridge::new(Some("ab".repeat(32))),
            ..Default::default()
        };
        app.editor_op(
            bridge::Op::Attach {
                version: 1,
                migrated: true,
            },
            "t",
        )
        .unwrap();
        let text = Text::Project(Role::Agent, "/p/app".into());
        app.edit_instructions(text.clone(), &cfg).unwrap();
        let polled = app.editor_op(bridge::Op::Poll, "t").unwrap();
        let event = &polled["event"];
        assert_eq!(event["kind"], "edit");
        let name = event["name"].as_str().unwrap();
        assert!(
            name.starts_with("projects/app-") && name.ends_with("/agents.md"),
            "{name}"
        );
        let before = event["text"].as_str().unwrap().to_owned();
        assert_eq!(before, text.template());
        // The prompt changing meanwhile doesn't touch it.
        app.bridge.invalidate_edit();
        let id = event["id"].as_str().unwrap().to_owned();
        let saved = app
            .editor_op(
                bridge::Op::Save {
                    id,
                    text: format!("{before}Never push.\n"),
                },
                "other",
            )
            .unwrap();
        assert_eq!(saved["state"], "saved");
        assert!(
            app.notice
                .starts_with("This project's agents: saved, 11 chars"),
            "{}",
            app.notice
        );
        assert_eq!(load(&text.path(&d)).text(), Some("Never push."));
        assert!(app.draft.text().is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
    fn tempfile_dir() -> PathBuf {
        let d = env::temp_dir().join(format!("koyori-instructions-{}", engine::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn blocks_by_role_and_project() {
        let d = tempfile_dir();
        let project = PathBuf::from("/p/app");
        assert!(block(&d, Role::Orchestrator, &project).is_none());
        let shared = Text::Shared(Role::Orchestrator);
        let own = Text::Project(Role::Orchestrator, project.clone());
        let path = shared.path(&d);
        save(
            &d,
            &shared,
            &path,
            "<!-- note -->\nDelegate reviews to @codex.\n",
        )
        .unwrap();
        let b = block(&d, Role::Orchestrator, &project).unwrap();
        assert!(b.text.starts_with(START) && b.text.ends_with(&format!("\n{END}\n\n")));
        assert!(
            b.text
                .contains("## For every orchestrator\nDelegate reviews to @codex.\n")
        );
        assert!(!b.text.contains("note"));
        assert_eq!(
            b.note,
            "(instructions for every orchestrator went ahead of this prompt)\n"
        );
        // Agents get theirs only.
        assert!(block(&d, Role::Agent, &project).is_none());
        let path = own.path(&d);
        save(&d, &own, &path, "Run cargo test.").unwrap();
        assert_eq!(
            std::fs::read_to_string(path.parent().unwrap().join("path")).unwrap(),
            "/p/app\n"
        );
        let b = block(&d, Role::Orchestrator, &project).unwrap();
        let at = |s: &str| b.text.find(s).unwrap();
        assert!(
            at("## For every orchestrator") < at("## For this project's orchestrator (/p/app)")
        );
        assert!(
            b.text
                .contains("Run cargo test.\n[end of instructions]\n\n")
        );
        assert_eq!(
            b.note,
            "(instructions for every orchestrator and this project went ahead of this prompt)\n"
        );
        let s = summary(&d, Role::Orchestrator, &project);
        assert_eq!(s["chars"], 27 + 15);
        assert_eq!(s["texts"][1]["text"], "project");
        assert_eq!(
            line(&d, Role::Orchestrator, &project).as_deref(),
            Some("shared + project")
        );
        // Another project gets none of this one's.
        let other = block(&d, Role::Orchestrator, Path::new("/p/other")).unwrap();
        assert!(!other.text.contains("cargo test"));
        // An edit that changes nothing writes nothing; a symlink is left alone.
        let agents = Text::Shared(Role::Agent);
        let path = agents.path(&d);
        let before = current(&agents, &path).unwrap();
        assert!(
            finish(&d, &agents, &path, &before, &before)
                .unwrap()
                .ends_with("unchanged")
        );
        assert!(!path.exists());
        std::os::unix::fs::symlink("/nonexistent", &path).unwrap();
        assert!(save(&d, &agents, &path, "x").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
