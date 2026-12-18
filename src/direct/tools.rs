//! Direct's own tools: read, list, grep, write, edit and bash, run by koyori
//! in the thread's project. File tools resolve paths against the project and
//! follow symlinks before deciding: writes and edits stay inside it, reads
//! outside it ask first, and credential stores (koyori's keys, ~/.ssh, other
//! CLIs' logins) are never touched. Commands run with a scrubbed environment.
use super::protocol::{self, Call, Outcome};
use super::*;
use std::{
    fs,
    io::Read,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

/// Bounds on what a tool returns to the model.
const READ_LINES: usize = 2000;
const LINE_CHARS: usize = 2000;
const OUTPUT: usize = 60_000;
const COMMAND_OUTPUT: usize = 30_000;
const LIST: usize = 1000;
const MATCHES: usize = 300;
/// Most bytes read from one file.
const FILE: u64 = 16 << 20;

/// Where a call reaches, and whether it needs the user's go-ahead.
pub struct Plan {
    /// ACP tool kind: read, search, edit, execute or other.
    pub kind: &'static str,
    /// The transcript row's target, e.g. "src/main.rs" or the command.
    pub title: String,
    /// The absolute path it acts on, for the card and gates.
    pub path: Option<PathBuf>,
    /// Asks first: what the card shows besides the title.
    pub ask: Option<Ask>,
    /// Refused before running: tell the model why.
    pub refused: Option<String>,
}
pub struct Ask {
    /// (old, new) texts for an edit or write, cut to fit the card.
    pub diff: Option<(Option<String>, String)>,
}
/// A resolved path: absolute, symlinks followed as far as it exists.
pub struct Place {
    pub path: PathBuf,
    pub inside: bool,
}
fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
/// Resolve `p` against the project: `~/` is the home directory, `..` is
/// applied before symlinks are followed, and the deepest existing ancestor is
/// canonicalized.
pub fn place(root: &Path, p: &str) -> Result<Place> {
    let p = p.trim();
    ensure!(!p.is_empty(), "path is empty");
    ensure!(!p.contains('\0'), "path contains a NUL byte");
    let raw = match p.strip_prefix("~/") {
        Some(rest) => home_dir().context("HOME unset")?.join(rest),
        None if p == "~" => home_dir().context("HOME unset")?,
        None => {
            let q = Path::new(p);
            if q.is_absolute() {
                q.to_path_buf()
            } else {
                root.join(q)
            }
        }
    };
    let mut clean = PathBuf::from("/");
    for c in raw.components() {
        match c {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::Normal(x) => clean.push(x),
            _ => (),
        }
    }
    // Follow symlinks through the part that exists.
    let mut existing = clean.clone();
    let mut rest = vec![];
    let real = loop {
        match existing.canonicalize() {
            Ok(r) => break r,
            Err(_) => {
                let Some(name) = existing.file_name().map(|n| n.to_owned()) else {
                    break existing.clone();
                };
                rest.push(name);
                if !existing.pop() {
                    break existing.clone();
                }
            }
        }
    };
    let mut path = real;
    for name in rest.into_iter().rev() {
        path.push(name);
    }
    let inside = path.starts_with(root);
    Ok(Place { path, inside })
}
/// Credential stores no file tool reads or writes.
pub fn secret(path: &Path) -> bool {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home_dir().map(|h| h.join(".local/state")));
    if state.is_some_and(|s| path.starts_with(s.join("koyori"))) {
        return true;
    }
    let Some(home) = home_dir() else {
        return false;
    };
    [
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".docker/config.json",
        ".netrc",
        ".git-credentials",
        ".npmrc",
        ".pypirc",
        ".claude/.credentials.json",
        ".claude.json",
        ".codex/auth.json",
        ".local/share/opencode/auth.json",
        ".config/gh/hosts.yml",
        ".config/gcloud",
        ".gemini",
        ".antigravity",
    ]
    .iter()
    .any(|p| path.starts_with(home.join(p)))
}
/// `.env` files may hold keys; reading one asks first.
fn dotenv(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == ".env" || (n.starts_with(".env.") && n != ".env.example"))
}
/// Up to `n` characters, marked when cut.
pub fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        None => s.to_owned(),
        Some((i, _)) => format!(
            "{}\n[… {} more characters]",
            &s[..i],
            s[i..].chars().count()
        ),
    }
}
/// The start and the end of a long output.
fn ends(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        return s.to_owned();
    }
    let head = n / 3;
    let tail = n - head;
    let at = |k: usize| s.char_indices().nth(k).map_or(s.len(), |(i, _)| i);
    format!(
        "{}\n[… {} characters cut …]\n{}",
        &s[..at(head)],
        count - n,
        &s[at(count - tail)..]
    )
}
/// The project-relative form of a path, for titles.
pub fn show(root: &Path, p: &Path) -> String {
    match p.strip_prefix(root) {
        Ok(r) if r.as_os_str().is_empty() => ".".into(),
        Ok(r) => r.display().to_string(),
        Err(_) => p.display().to_string(),
    }
}
fn arg(c: &Call, k: &str) -> Option<String> {
    protocol::text(&c.args, k)
}
fn need(c: &Call, k: &str) -> Result<String> {
    arg(c, k).with_context(|| format!("{} needs {k}", c.name))
}
fn refuse(kind: &'static str, title: String, why: String) -> Plan {
    Plan {
        kind,
        title,
        path: None,
        ask: None,
        refused: Some(why),
    }
}
/// Decide what `c` does before running it.
pub fn plan(c: &Call, root: &Path) -> Plan {
    match plan_inner(c, root) {
        Ok(p) => p,
        Err(e) => refuse(kind_of(&c.name), c.name.clone(), e.to_string()),
    }
}
fn kind_of(name: &str) -> &'static str {
    match name {
        "read" => "read",
        "list" | "grep" => "search",
        "write" | "edit" => "edit",
        "bash" => "execute",
        _ => "other",
    }
}
fn plan_inner(c: &Call, root: &Path) -> Result<Plan> {
    if let Some(e) = &c.error {
        anyhow::bail!("{e}");
    }
    let kind = kind_of(&c.name);
    Ok(match c.name.as_str() {
        "read" | "list" | "grep" => {
            let p = match c.name.as_str() {
                "read" => need(c, "path")?,
                _ => arg(c, "path").unwrap_or_else(|| ".".into()),
            };
            let at = place(root, &p)?;
            let shown = show(root, &at.path);
            let title = match c.name.as_str() {
                "read" => shown.clone(),
                "list" => match arg(c, "glob") {
                    Some(g) => format!("List {}", protocol_line(&format!("{shown} {g}"))),
                    None => format!("List {shown}"),
                },
                _ => {
                    let pattern = need(c, "pattern")?;
                    protocol_line(&format!("{pattern} in {shown}"))
                }
            };
            if secret(&at.path) {
                return Ok(refuse(
                    kind,
                    title,
                    format!(
                        "{} holds credentials; koyori's tools don't read it",
                        at.path.display()
                    ),
                ));
            }
            let outside = !at.inside;
            let ask =
                (outside || (c.name == "read" && dotenv(&at.path))).then_some(Ask { diff: None });
            let title = if outside {
                format!("{title} (outside the project)")
            } else {
                title
            };
            Plan {
                kind,
                title,
                path: Some(at.path),
                ask,
                refused: None,
            }
        }
        "write" | "edit" => {
            let p = need(c, "path")?;
            let at = place(root, &p)?;
            let shown = show(root, &at.path);
            let title = format!(
                "{} {}",
                if c.name == "write" { "Write" } else { "Edit" },
                shown
            );
            if secret(&at.path) {
                return Ok(refuse(
                    kind,
                    title,
                    "that path holds credentials; koyori's tools don't touch it".into(),
                ));
            }
            if !at.inside {
                return Ok(refuse(
                    kind,
                    title,
                    format!(
                        "{} is outside the project ({}); write and edit only change files inside it. Use bash if the user wants it, which asks first",
                        at.path.display(),
                        root.display()
                    ),
                ));
            }
            ensure!(!at.path.is_dir(), "{shown} is a directory");
            let diff = if c.name == "write" {
                let content = arg(c, "content").context("write needs content")?;
                let old = fs::read(&at.path)
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned());
                (old.map(|o| preview(&o)), preview(&content))
            } else {
                let old = need(c, "old")?;
                let new = arg(c, "new").context("edit needs new (empty to delete)")?;
                (Some(preview(&old)), preview(&new))
            };
            Plan {
                kind,
                title,
                path: Some(at.path),
                ask: Some(Ask { diff: Some(diff) }),
                refused: None,
            }
        }
        "bash" => {
            let command = need(c, "command")?;
            ensure!(!command.trim().is_empty(), "bash needs a command");
            Plan {
                kind,
                title: protocol_line(&command),
                path: Some(root.to_path_buf()),
                ask: Some(Ask { diff: None }),
                refused: None,
            }
        }
        "agents" => Plan {
            kind,
            title: "Agents".into(),
            path: None,
            ask: None,
            refused: None,
        },
        "delegate" => {
            let n = c
                .args
                .get("tasks")
                .and_then(|t| t.as_array())
                .map_or(1, Vec::len);
            Plan {
                kind,
                title: if n == 1 {
                    let task = arg(c, "task").unwrap_or_default();
                    format!("Delegate {}", protocol_line(&task))
                } else {
                    format!("Delegate {n} tasks")
                },
                path: None,
                ask: None,
                refused: None,
            }
        }
        "check" => Plan {
            kind,
            title: "Check subagents".into(),
            path: None,
            ask: None,
            refused: None,
        },
        other => anyhow::bail!("unknown tool {other}"),
    })
}
/// The card shows edits; it holds 16 KiB of escaped text in all.
fn preview(s: &str) -> String {
    clip(s, 3000)
}
/// One line for a transcript row.
fn protocol_line(s: &str) -> String {
    wire::oneline(s.trim(), 140)
}
/// Run a planned call. `stop` reports a cancelled turn.
pub fn run(c: &Call, plan: &Plan, root: &Path, stop: &mut dyn FnMut() -> bool) -> Outcome {
    let result = match c.name.as_str() {
        "read" => read(c, plan),
        "list" => list(c, plan, root),
        "grep" => grep(c, plan, root),
        "write" => write(c, plan, root),
        "edit" => edit(c, plan, root),
        "bash" => bash(c, root, stop),
        _ => Err(anyhow::anyhow!(
            "{} runs through koyori's subagents",
            c.name
        )),
    };
    match result {
        Ok(text) => Outcome { ok: true, text },
        Err(e) => Outcome {
            ok: false,
            text: e.to_string(),
        },
    }
}
fn target(plan: &Plan) -> Result<&Path> {
    plan.path.as_deref().context("no path")
}
fn read(c: &Call, plan: &Plan) -> Result<String> {
    let path = target(plan)?;
    let m = fs::metadata(path).with_context(|| format!("{}: no such file", path.display()))?;
    if m.is_dir() {
        anyhow::bail!(
            "{} is a directory; list shows what is in it",
            path.display()
        );
    }
    let mut bytes = vec![];
    fs::File::open(path)?.take(FILE).read_to_end(&mut bytes)?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Ok(format!("(binary file, {} bytes; not shown)", m.len()));
    }
    let text = String::from_utf8_lossy(&bytes);
    let start = protocol::number(&c.args, "start").unwrap_or(1).max(1) as usize;
    let end = protocol::number(&c.args, "end")
        .map(|e| e as usize)
        .unwrap_or(start + READ_LINES - 1)
        .min(start + READ_LINES - 1);
    let total = text.lines().count();
    if total == 0 {
        return Ok("(empty file)".into());
    }
    ensure!(
        start <= total,
        "the file has {total} lines; start {start} is past its end"
    );
    let mut out = String::new();
    let mut last = start - 1;
    for (i, line) in text.lines().enumerate().skip(start - 1) {
        if i + 1 > end || out.len() > OUTPUT {
            break;
        }
        let line = match line.char_indices().nth(LINE_CHARS) {
            Some((at, _)) => format!("{}[… line cut]", &line[..at]),
            None => line.to_owned(),
        };
        out.push_str(&format!("{:>6}\t{line}\n", i + 1));
        last = i + 1;
    }
    if last < total || (m.len() > FILE) {
        out.push_str(&format!(
            "(lines {start}-{last} of {total}; read more with start=\"{}\")\n",
            last + 1
        ));
    }
    Ok(out)
}
/// Match `name` (slash-separated) against a glob: `*` and `?` stay within a
/// segment, `**` spans segments. A pattern without a slash matches the last
/// segment at any depth.
pub fn glob(pattern: &str, name: &str) -> bool {
    let pattern = pattern.trim().trim_start_matches("./");
    if !pattern.contains('/') {
        let last = name.rsplit('/').next().unwrap_or(name);
        return segment(pattern.as_bytes(), last.as_bytes());
    }
    let pat: Vec<&str> = pattern.split('/').collect();
    let parts: Vec<&str> = name.split('/').collect();
    fn walk(pat: &[&str], parts: &[&str]) -> bool {
        match pat.first() {
            None => parts.is_empty(),
            Some(&"**") => (0..=parts.len()).any(|k| walk(&pat[1..], &parts[k..])),
            Some(p) => {
                !parts.is_empty()
                    && segment(p.as_bytes(), parts[0].as_bytes())
                    && walk(&pat[1..], &parts[1..])
            }
        }
    }
    walk(&pat, &parts)
}
fn segment(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => segment(&p[1..], s) || (!s.is_empty() && segment(p, &s[1..])),
        (Some(b'?'), Some(_)) => segment(&p[1..], &s[1..]),
        (Some(b'['), Some(c)) => match p.iter().position(|b| *b == b']') {
            Some(end) if end > 1 => {
                let set = &p[1..end];
                let (neg, set) = match set.first() {
                    Some(b'!' | b'^') => (true, &set[1..]),
                    _ => (false, set),
                };
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == b'-' {
                        hit |= (set[i]..=set[i + 2]).contains(c);
                        i += 3;
                    } else {
                        hit |= set[i] == *c;
                        i += 1;
                    }
                }
                hit != neg && segment(&p[end + 1..], &s[1..])
            }
            _ => *c == b'[' && segment(&p[1..], &s[1..]),
        },
        (Some(a), Some(b)) => a == b && segment(&p[1..], &s[1..]),
        _ => false,
    }
}
/// koyori's pinned Git, without the user's or system config, hooks or pagers.
fn git(dir: &Path) -> Result<Command> {
    let mut c = Command::new(option_env!("KOYORI_GIT").context("use pinned Git build")?);
    c.current_dir(dir)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
        ]);
    if let Some(h) = env::var_os("HOME") {
        c.env("HOME", h);
    }
    Ok(c)
}
fn in_git(dir: &Path) -> bool {
    git(dir).is_ok_and(|mut c| {
        c.args(["rev-parse", "--is-inside-work-tree"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}
fn list(c: &Call, plan: &Plan, root: &Path) -> Result<String> {
    let dir = target(plan)?;
    ensure!(dir.is_dir(), "{} is not a directory", dir.display());
    let Some(pattern) = arg(c, "glob").filter(|g| !g.trim().is_empty()) else {
        let mut entries: Vec<(bool, String)> = fs::read_dir(dir)?
            .filter_map(|e| e.ok())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (e.path().is_dir(), name)
            })
            .filter(|(_, n)| n != ".git")
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let n = entries.len();
        let mut out: Vec<String> = entries
            .into_iter()
            .take(LIST)
            .map(|(d, name)| if d { format!("{name}/") } else { name })
            .collect();
        if n > LIST {
            out.push(format!("(… {} more)", n - LIST));
        }
        if out.is_empty() {
            return Ok("(empty directory)".into());
        }
        return Ok(out.join("\n"));
    };
    let files = files_under(dir, root)?;
    let mut hits: Vec<&String> = files.iter().filter(|f| glob(&pattern, f)).collect();
    hits.sort();
    let n = hits.len();
    let mut out: Vec<String> = hits.into_iter().take(LIST).cloned().collect();
    if n > LIST {
        out.push(format!("(… {} more; narrow the glob)", n - LIST));
    }
    if out.is_empty() {
        return Ok(format!("no files match {pattern}"));
    }
    Ok(out.join("\n"))
}
/// Files below `dir`, relative to it: Git's tracked and unignored files in a
/// repository, else a walk that skips .git, node_modules and target.
fn files_under(dir: &Path, _root: &Path) -> Result<Vec<String>> {
    if in_git(dir) {
        let out = git(dir)?
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                ".",
            ])
            .stderr(Stdio::null())
            .output()?;
        if out.status.success() {
            return Ok(out
                .stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .take(200_000)
                .collect());
        }
    }
    let mut out = vec![];
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((d, rel)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.filter_map(|e| e.ok()) {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !matches!(
                    name.as_str(),
                    ".git" | "node_modules" | "target" | ".direnv"
                ) {
                    stack.push((e.path(), path));
                }
            } else {
                out.push(path);
            }
            if out.len() >= 200_000 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}
fn grep(c: &Call, plan: &Plan, root: &Path) -> Result<String> {
    let at = target(plan)?;
    let pattern = need(c, "pattern")?;
    ensure!(!pattern.is_empty(), "grep needs a pattern");
    let (dir, spec) = if at.is_dir() {
        (at.to_path_buf(), ".".to_owned())
    } else {
        (
            at.parent().context("no directory")?.to_path_buf(),
            at.file_name()
                .context("no file")?
                .to_string_lossy()
                .into_owned(),
        )
    };
    let mut cmd = git(&dir)?;
    cmd.args(["grep", "-n", "-I", "--no-color", "--full-name"]);
    let repo = in_git(&dir);
    if repo {
        cmd.arg("--untracked");
    } else {
        cmd.args(["--no-index", "--exclude-standard"]);
    }
    if protocol::flag(&c.args, "ignore_case") {
        cmd.arg("-i");
    }
    cmd.arg(if protocol::flag(&c.args, "literal") {
        "-F"
    } else {
        "-E"
    });
    cmd.arg("-e").arg(&pattern).arg("--");
    match arg(c, "glob").filter(|g| !g.trim().is_empty()) {
        Some(g) => {
            let g = g.trim().trim_start_matches("./");
            let g = if g.contains('/') {
                g.to_owned()
            } else {
                format!("**/{g}")
            };
            let base = if spec == "." {
                String::new()
            } else {
                format!("{spec}/")
            };
            cmd.arg(format!(":(glob){base}{g}"));
        }
        None => {
            cmd.arg(&spec);
        }
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::piped()).output()?;
    match out.status.code() {
        Some(0) => (),
        Some(1) => return Ok(format!("no matches for {pattern}")),
        _ => {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("grep failed: {}", clip(err.trim(), 500));
        }
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // --full-name gives paths from the repository's top; show them from the project.
    let top = if repo {
        git(&dir)?
            .args(["rev-parse", "--show-toplevel"])
            .stderr(Stdio::null())
            .output()
            .ok()
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            .filter(|p| p.is_absolute())
    } else {
        Some(dir.clone())
    };
    let mut lines = vec![];
    let all = text.lines().count();
    for line in text.lines().take(MATCHES) {
        let shown = match (&top, line.split_once(':')) {
            (Some(top), Some((file, rest))) => {
                let abs = top.join(file);
                format!("{}:{}", show(root, &abs), rest)
            }
            _ => line.to_owned(),
        };
        lines.push(wire::oneline(&shown, 400));
    }
    if all > MATCHES {
        lines.push(format!(
            "(… {} more matches; narrow the pattern or path)",
            all - MATCHES
        ));
    }
    Ok(lines.join("\n"))
}
fn write(c: &Call, plan: &Plan, root: &Path) -> Result<String> {
    let path = target(plan)?;
    let content = arg(c, "content").context("write needs content")?;
    let existed = path.exists();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, &content).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(format!(
        "{} {} ({} lines, {} bytes)",
        if existed { "wrote" } else { "created" },
        show(root, path),
        content.lines().count(),
        content.len()
    ))
}
/// Where `needle` occurs in `hay`.
fn spots(hay: &str, needle: &str) -> Vec<usize> {
    hay.match_indices(needle).map(|(i, _)| i).collect()
}
fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}
/// The edit as it applies to `text`, or why it doesn't.
pub fn apply(text: &str, old: &str, new: &str, all: bool) -> Result<(String, Vec<usize>)> {
    ensure!(
        !old.is_empty(),
        "old is empty: give the exact text to replace"
    );
    ensure!(old != new, "old and new are the same");
    let (old, new) = if !text.contains(old) && text.contains("\r\n") && old.contains('\n') {
        // The model wrote LF; the file uses CRLF.
        (
            old.replace("\r\n", "\n").replace('\n', "\r\n"),
            new.replace("\r\n", "\n").replace('\n', "\r\n"),
        )
    } else {
        (old.to_owned(), new.to_owned())
    };
    let at = spots(text, &old);
    match at.len() {
        0 => {
            let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            if squash(text).contains(&squash(&old)) {
                anyhow::bail!(
                    "old wasn't found exactly; it differs in whitespace or indentation. Read the lines again and copy them exactly"
                )
            }
            anyhow::bail!("old wasn't found in the file; read it again and copy the text exactly")
        }
        1 => (),
        n if !all => {
            let lines: Vec<String> = at
                .iter()
                .take(8)
                .map(|i| line_of(text, *i).to_string())
                .collect();
            anyhow::bail!(
                "old occurs {n} times (lines {}); add surrounding lines to make it unique, or set all=\"true\" to replace every one",
                lines.join(", ")
            )
        }
        _ => (),
    }
    let lines = at.iter().map(|i| line_of(text, *i)).collect();
    let out = if all {
        text.replace(&old, &new)
    } else {
        text.replacen(&old, &new, 1)
    };
    Ok((out, lines))
}
fn edit(c: &Call, plan: &Plan, root: &Path) -> Result<String> {
    let path = target(plan)?;
    let bytes = fs::read(path)
        .with_context(|| format!("{}: no such file; write creates files", show(root, path)))?;
    let text = String::from_utf8(bytes)
        .ok()
        .context("the file isn't UTF-8 text")?;
    let old = need(c, "old")?;
    let new = arg(c, "new").unwrap_or_default();
    let (out, lines) = apply(&text, &old, &new, protocol::flag(&c.args, "all"))?;
    fs::write(path, out).with_context(|| format!("cannot write {}", path.display()))?;
    let lines: Vec<String> = lines.iter().take(8).map(usize::to_string).collect();
    Ok(format!(
        "edited {} ({} at line {})",
        show(root, path),
        if lines.len() == 1 {
            "1 replacement".to_owned()
        } else {
            format!("{} replacements", lines.len())
        },
        lines.join(", ")
    ))
}
/// Variables a command sees: no keys, tokens or koyori internals.
const COMMAND_ENV: &[&str] = &[
    "HOME",
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "NIX_LD",
    "NIX_LD_LIBRARY_PATH",
    "NIX_PATH",
    "NIX_SSL_CERT_FILE",
    "SSL_CERT_FILE",
    "KOYORI_SESSION",
];
fn bash(c: &Call, root: &Path, stop: &mut dyn FnMut() -> bool) -> Result<String> {
    let command = need(c, "command")?;
    let limit = protocol::number(&c.args, "timeout")
        .unwrap_or(120)
        .clamp(1, 600);
    let shell = harness::find("bash", None).unwrap_or_else(|| PathBuf::from("/bin/sh"));
    let (mut reader, writer) = std::io::pipe()?;
    let mut cmd = Command::new(shell);
    cmd.arg("-c")
        .arg(&command)
        .current_dir(root)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    for k in COMMAND_ENV {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.env("TERM", "dumb")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("NO_COLOR", "1");
    let mut child = cmd.spawn().context("could not start bash")?;
    drop(cmd);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = vec![];
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Keep the start and a rolling end.
                    out.extend_from_slice(&buf[..n]);
                    if out.len() > 4 * COMMAND_OUTPUT {
                        let keep = out.len() - 2 * COMMAND_OUTPUT;
                        let head: Vec<u8> = out[..COMMAND_OUTPUT].to_vec();
                        let tail: Vec<u8> = out[keep..].to_vec();
                        out = head;
                        out.extend_from_slice(b"\n[... output cut ...]\n");
                        out.extend_from_slice(&tail);
                    }
                }
            }
        }
        let _ = tx.send(out);
    });
    let start = Instant::now();
    let pid = child.id() as i32;
    let mut cancelled = false;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        cancelled = stop();
        if cancelled || start.elapsed() > Duration::from_secs(limit) {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Background jobs that keep the pipe open don't hold the turn.
    let output = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let text = String::from_utf8_lossy(&output);
    let text = ends(text.trim_end(), COMMAND_OUTPUT);
    match status {
        Some(s) if s.success() => Ok(if text.is_empty() {
            "(no output; exit status 0)".into()
        } else {
            text
        }),
        Some(s) => anyhow::bail!(
            "exit status {}\n{text}",
            s.code()
                .map_or_else(|| "killed by a signal".into(), |c| c.to_string())
        ),
        None if cancelled => anyhow::bail!("stopped: the turn was cancelled\n{text}"),
        None => anyhow::bail!("timed out after {limit}s and was killed\n{text}"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn globs() {
        assert!(glob("*.rs", "src/direct/tools.rs"));
        assert!(glob("src/**/*.rs", "src/direct/tools.rs"));
        assert!(glob("src/**/*.rs", "src/main.rs"));
        assert!(!glob("src/*.rs", "src/direct/tools.rs"));
        assert!(glob("**/Cargo.toml", "Cargo.toml"));
        assert!(glob("tests/[a-c]*.py", "tests/acp.py"));
        assert!(!glob("tests/[!a-c]*.py", "tests/acp.py"));
        assert!(glob("?.md", "a.md") && !glob("?.md", "ab.md"));
    }
    #[test]
    fn edits_need_one_exact_match() {
        let text = "fn a() {}\nfn b() {}\nfn a() {}\n";
        assert!(
            apply(text, "fn c() {}", "x", false)
                .unwrap_err()
                .to_string()
                .contains("wasn't found")
        );
        let e = apply(text, "fn a() {}", "x", false)
            .unwrap_err()
            .to_string();
        assert!(e.contains("occurs 2 times (lines 1, 3)"), "{e}");
        let (out, lines) = apply(text, "fn a() {}", "fn z() {}", true).unwrap();
        assert_eq!(
            (out.as_str(), lines),
            ("fn z() {}\nfn b() {}\nfn z() {}\n", vec![1, 3])
        );
        let (out, _) = apply(text, "fn b() {}\n", "", false).unwrap();
        assert_eq!(out, "fn a() {}\nfn a() {}\n");
        assert!(
            apply(text, "fn  b()  {}", "x", false)
                .unwrap_err()
                .to_string()
                .contains("whitespace")
        );
        let crlf = "a\r\nb\r\n";
        assert_eq!(apply(crlf, "a\nb", "c\nd", false).unwrap().0, "c\r\nd\r\n");
        assert!(
            apply(text, "", "x", false).is_err()
                && apply(text, "fn b() {}", "fn b() {}", false).is_err()
        );
    }
    #[test]
    fn paths_stay_in_the_project() {
        let dir = std::env::temp_dir().join(format!("koyori-direct-{}", engine::id()));
        let root = dir.join("p");
        fs::create_dir_all(root.join("src")).unwrap();
        let root = root.canonicalize().unwrap();
        std::os::unix::fs::symlink("/etc", root.join("out")).unwrap();
        let p = place(&root, "src/../src/new/x.rs").unwrap();
        assert!(p.inside && p.path == root.join("src/new/x.rs"));
        assert!(!place(&root, "../elsewhere").unwrap().inside);
        assert!(
            !place(&root, "out/hosts").unwrap().inside,
            "symlinks are followed"
        );
        assert!(!place(&root, "/etc/passwd").unwrap().inside);
        assert!(place(&root, "").is_err());
        let call = |name: &str, args: serde_json::Value| Call {
            name: name.into(),
            args: args.as_object().unwrap().clone(),
            error: None,
        };
        let w = plan(
            &call("write", serde_json::json!({"path":"out/x","content":"y"})),
            &root,
        );
        assert!(w.refused.unwrap().contains("outside the project"));
        let r = plan(
            &call("read", serde_json::json!({"path":"/etc/hosts"})),
            &root,
        );
        assert!(
            r.refused.is_none() && r.ask.is_some() && r.title.ends_with("(outside the project)")
        );
        let r = plan(&call("read", serde_json::json!({"path":"src/a.rs"})), &root);
        assert!(r.ask.is_none() && r.title == "src/a.rs");
        let e = plan(&call("read", serde_json::json!({"path":".env"})), &root);
        assert!(e.ask.is_some());
        let _ = fs::remove_dir_all(&dir);
    }
}
