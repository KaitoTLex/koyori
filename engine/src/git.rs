//! Opt-in, local, trusted Git repositories only. Never refresh the user's index.
mod fork;
mod view;
use super::{Store, id};
use anyhow::{Context, Result, bail, ensure};
pub use fork::Plan;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone)]
pub(super) struct Repo {
    root: PathBuf,
    state: PathBuf,
    identity: (u64, u64),
    enabled: bool,
    others: bool,
    _lock: std::sync::Arc<File>,
}
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
struct Snapshot {
    head: String,
    branch: String,
    index: String,
    work: String,
    tree: String,
    others: bool,
}
fn identity(p: &Path) -> Result<(u64, u64)> {
    let m = p.metadata()?;
    Ok((m.dev(), m.ino()))
}
pub fn allowed(p: &str) -> Result<bool> {
    ensure!(
        !p.is_empty() && !p.chars().any(char::is_control),
        "unsupported filename"
    );
    for part in p.split('/') {
        let n = part.to_lowercase();
        ensure!(
            !matches!(n.as_str(), "" | "." | ".." | ".git"),
            "nested repository or invalid path"
        );
        if matches!(
            n.as_str(),
            ".ssh"
                | ".aws"
                | ".gnupg"
                | ".netrc"
                | ".npmrc"
                | ".git-credentials"
                | "agents.md"
                | "claude.md"
                | ".claude"
                | ".codex"
        ) || [".env", "id_rsa", "id_ed25519"]
            .iter()
            .any(|x| n.starts_with(x))
            || ["secret", "credential", "password", "token"]
                .iter()
                .any(|x| n.contains(x))
            || [".pem", ".key", ".p12", ".pfx"]
                .iter()
                .any(|x| n.ends_with(x))
        {
            return Ok(false);
        }
    }
    Ok(true)
}
impl Repo {
    fn command(&self, args: &[&str]) -> Result<Command> {
        ensure!(identity(&self.root)? == self.identity, "checkout replaced");
        let mut c = Command::new(option_env!("KOYORI_GIT").context("use pinned Git build")?);
        c.current_dir(&self.root)
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "-c",
                "core.untrackedCache=false",
            ])
            .args(args);
        Ok(c)
    }
    fn run(&self, args: &[&str], data: &[u8], index: Option<&Path>) -> Result<String> {
        let mut cmd = self.command(args)?;
        if let Some(i) = index {
            cmd.env("GIT_INDEX_FILE", i);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let sent = child.stdin.take().unwrap().write_all(data);
        let result = child.wait_with_output()?;
        ensure!(result.status.success(), "Git {} failed", args[0]);
        sent?;
        ensure!(result.stdout.len() <= 8 << 20, "Git output limit");
        Ok(String::from_utf8(result.stdout)?
            .trim_end_matches('\n')
            .to_owned())
    }
    fn git(&self, a: &[&str]) -> Result<String> {
        self.run(a, &[], None)
    }
    fn check(&self) -> Result<()> {
        ensure!(
            self.git(&["rev-parse", "--show-toplevel"])?
                == self.root.to_str().context("invalid root")?,
            "open exact Git root"
        );
        let names = self.git(&[
            "config",
            "--local",
            "--no-includes",
            "--name-only",
            "--list",
        ])?;
        for n in names.lines() {
            ensure!(
                !n.starts_with("include")
                    && !n.starts_with("filter.")
                    && !n.starts_with("extensions.")
                    && !matches!(
                        n,
                        "core.sparsecheckout"
                            | "core.splitindex"
                            | "core.worktree"
                            | "core.alternaterefscommand"
                    ),
                "unsupported Git configuration"
            );
        }
        Ok(())
    }
    fn tree(&self, entries: &str) -> Result<String> {
        let tmp = self.state.join(id());
        let result = (|| {
            self.run(&["read-tree", "--empty"], &[], Some(&tmp))?;
            self.run(
                &["update-index", "-z", "--index-info"],
                entries.as_bytes(),
                Some(&tmp),
            )?;
            self.run(&["write-tree"], &[], Some(&tmp))
        })();
        let _ = fs::remove_file(tmp);
        result
    }
    // Pin every ancestor before opening the next component. Never dereference a leaf link.
    fn read(&self, p: &str) -> Result<Option<(&'static str, Vec<u8>)>> {
        use std::os::fd::AsRawFd;
        let mut parent = File::open(&self.root)?;
        let mut parts = p.split('/').peekable();
        while let Some(name) = parts.next() {
            let file = PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd())).join(name);
            let meta = match file.symlink_metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if parts.peek().is_some() {
                parent = File::options()
                    .read(true)
                    .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                    .open(file)?;
                ensure!(
                    !PathBuf::from(format!("/proc/self/fd/{}/.git", parent.as_raw_fd()))
                        .try_exists()?,
                    "nested repository"
                );
                continue;
            }
            if meta.is_symlink() {
                return Ok(Some((
                    "120000",
                    fs::read_link(file)?.into_os_string().into_encoded_bytes(),
                )));
            }
            ensure!(
                meta.is_file() && meta.nlink() == 1,
                "unsupported file type or hard link"
            );
            let f = File::options()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(file)?;
            let m = f.metadata()?;
            ensure!(
                m.is_file() && m.ino() == meta.ino() && m.dev() == meta.dev(),
                "file changed"
            );
            let mut bytes = vec![];
            f.take(4_194_305).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 4_194_304, "file over 4 MiB");
            return Ok(Some((
                if m.mode() & 0o100 != 0 {
                    "100755"
                } else {
                    "100644"
                },
                bytes,
            )));
        }
        bail!("empty path")
    }
    fn scan(&self) -> Result<Snapshot> {
        self.check()?;
        let branch = self.git(&["rev-parse", "--git-path", "HEAD"])?;
        let branch = fs::read_to_string(self.root.join(branch))?
            .trim()
            .to_owned();
        let head = match self.git(&["rev-parse", "--verify", "HEAD^{commit}"]) {
            Ok(h) => h,
            Err(e) => {
                let r = branch.strip_prefix("ref: ").context("invalid HEAD")?;
                ensure!(
                    r.starts_with("refs/heads/")
                        && self.command(&["show-ref", "--exists", r])?.status()?.code() == Some(2),
                    "{e}"
                );
                String::new()
            }
        };
        let mut paths = BTreeSet::new();
        // An intent-to-add entry otherwise looks like a staged empty blob.
        let debug = self.git(&["ls-files", "--debug"])?;
        for line in debug.lines().filter(|s| s.starts_with("  size: ")) {
            ensure!(
                line.ends_with("flags: 0"),
                "unsupported extended index flags"
            );
        }
        let mut staged = String::new();
        for row in self
            .git(&["ls-files", "-v", "--stage", "-z"])?
            .split_terminator('\0')
        {
            let (info, p) = row.split_once('\t').context("index record")?;
            ensure!(
                info.starts_with("H ") && info.ends_with(" 0") && allowed(p)?,
                "sensitive, conflicted or unsupported index"
            );
            let entry = &info[2..info.len() - 2];
            ensure!(
                matches!(
                    entry.split_once(' '),
                    Some(("100644" | "100755" | "120000", _))
                ),
                "submodule unsupported"
            );
            staged.push_str(&format!("{entry}\t{p}\0"));
            paths.insert(p.to_owned());
        }
        if self.others {
            for p in self
                .git(&["ls-files", "--others", "--exclude-standard", "-z"])?
                .split_terminator('\0')
            {
                if allowed(p)? {
                    paths.insert(p.to_owned());
                }
            }
        }
        ensure!(paths.len() <= 2000, "over 2000 files");
        let mut entries = String::new();
        let mut size = 0;
        for p in paths {
            if let Some((mode, data)) = self.read(&p)? {
                size += data.len();
                ensure!(size <= 64 << 20, "snapshot over 64 MiB");
                let oid = self.run(
                    &["hash-object", "-w", "--stdin", "--no-filters"],
                    &data,
                    None,
                )?;
                entries.push_str(&format!("{mode} {oid}\t{p}\0"));
            }
        }
        let index = self.tree(&staged)?;
        let work = self.tree(&entries)?;
        let tree = self.run(
            &["mktree"],
            format!("040000 tree {index}\tindex\n040000 tree {work}\twork\n").as_bytes(),
            None,
        )?;
        Ok(Snapshot {
            head,
            branch,
            index,
            work,
            tree,
            others: self.others,
        })
    }
    fn stable(&self) -> Result<Snapshot> {
        let s = self.scan()?;
        ensure!(s == self.scan()?, "checkout changed during capture");
        Ok(s)
    }
}
/// Checkout leases this process holds, by lease file. Sessions open side by
/// side in one koyori share a project's lease, as one session's threads do
/// through `sibling`; another process still finds the checkout in use.
static HELD: std::sync::Mutex<Vec<(PathBuf, std::sync::Weak<File>)>> =
    std::sync::Mutex::new(Vec::new());
/// A session as `/sessions` lists it.
pub struct SessionRow {
    pub name: String,
    /// Projects of thread 1, the session itself, most recently active first.
    pub homes: Vec<String>,
    /// Every project one of its threads is in.
    pub projects: Vec<String>,
    pub threads: usize,
    /// Its latest event, in milliseconds since the epoch; 0 before any turn.
    pub at: i64,
    /// Its latest prompt, first line.
    pub title: String,
}
impl Store {
    pub fn attach(&mut self, state: &Path, root: &Path, enabled: bool, others: bool) -> Result<()> {
        let identity = identity(root)?;
        let path = state.join(format!("root-{}-{}", identity.0, identity.1));
        let lock = {
            let mut held = HELD
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            held.retain(|(_, l)| l.strong_count() > 0);
            match held
                .iter()
                .find(|(p, _)| *p == path)
                .and_then(|(_, l)| l.upgrade())
            {
                Some(lock) => lock,
                None => {
                    let lock = File::options()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .open(&path)?;
                    lock.try_lock().context("checkout already in use")?;
                    let lock = std::sync::Arc::new(lock);
                    held.push((path, std::sync::Arc::downgrade(&lock)));
                    lock
                }
            }
        };
        let repo = Repo {
            state: state.canonicalize()?,
            root: root.into(),
            identity,
            enabled,
            others,
            _lock: lock,
        };
        self.install(repo)
    }
    /// Every session with a thread left in the list, latest activity first:
    /// archived threads and Neovim sessions are left out.
    pub fn sessions(&self) -> Result<Vec<SessionRow>> {
        let editor: BTreeSet<String> = self
            .db
            .prepare("SELECT session FROM editor_sessions")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut rows: Vec<SessionRow> = vec![];
        // (latest activity of a thread 1, its project) per session, and when its title was set.
        let mut homes: Vec<Vec<(i64, String)>> = vec![];
        let mut titled: Vec<i64> = vec![];
        let mut q = self.db.prepare(
            "SELECT t.project, t.session,
                CAST(coalesce((SELECT at FROM events WHERE thread=t.id ORDER BY seq DESC LIMIT 1),0) AS INTEGER),
                (SELECT prompt FROM turns WHERE thread=t.id ORDER BY ordinal DESC LIMIT 1)
            FROM threads t WHERE instr(t.session,'~')=0",
        )?;
        let mut found = q.query([])?;
        while let Some(r) = found.next()? {
            let (project, session): (String, String) = (r.get(0)?, r.get(1)?);
            let (at, prompt): (i64, Option<String>) = (r.get(2)?, r.get(3)?);
            let (name, first) = match session.split_once('#') {
                Some((name, n)) if n.parse::<usize>().is_ok_and(|n| (2..=64).contains(&n)) => {
                    (name, false)
                }
                Some(_) => continue,
                None => (session.as_str(), true),
            };
            if editor.contains(name) {
                continue;
            }
            let i = match rows.iter().position(|s| s.name == name) {
                Some(i) => i,
                None => {
                    rows.push(SessionRow {
                        name: name.to_owned(),
                        homes: vec![],
                        projects: vec![],
                        threads: 0,
                        at: 0,
                        title: String::new(),
                    });
                    homes.push(vec![]);
                    titled.push(-1);
                    rows.len() - 1
                }
            };
            let s = &mut rows[i];
            s.threads += 1;
            s.at = s.at.max(at);
            if !s.projects.contains(&project) {
                s.projects.push(project.clone());
            }
            if let Some(p) = prompt.filter(|_| at >= titled[i]) {
                titled[i] = at;
                s.title = p.lines().next().unwrap_or_default().trim().to_owned();
            }
            if first {
                homes[i].push((at, project));
            }
        }
        for (s, mut h) in rows.iter_mut().zip(homes) {
            h.sort_by_key(|x| std::cmp::Reverse(x.0));
            s.homes = h.into_iter().map(|x| x.1).collect();
        }
        rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.name.cmp(&b.name)));
        Ok(rows)
    }
    /// The attached checkout's root.
    pub fn root(&self) -> Option<&Path> {
        self.workspace.as_ref().map(|r| r.root.as_path())
    }
    /// Numbered threads of `session` in any project: (project, number).
    pub fn session_threads(&self, session: &str) -> Result<Vec<(String, usize)>> {
        let prefix = format!("{session}#");
        let mut out = vec![];
        for row in self
            .db
            .prepare("SELECT project,session FROM threads WHERE substr(session,1,?)=?")?
            .query_map(params![prefix.len() as i64, prefix], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
        {
            let (project, name) = row?;
            if let Some(n) = name[prefix.len()..]
                .parse::<usize>()
                .ok()
                .filter(|n| (2..=64).contains(n))
            {
                out.push((project, n));
            }
        }
        out.sort_by_key(|x| x.1);
        out.dedup_by_key(|x| x.1);
        Ok(out)
    }
    /// Projects with threads in this database, most recently active first.
    pub fn known_projects(&self) -> Result<Vec<String>> {
        Ok(self
            .db
            .prepare("SELECT t.project FROM threads t LEFT JOIN events e ON e.thread=t.id GROUP BY t.project ORDER BY max(coalesce(e.at,0)) DESC LIMIT 50")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Open thread `{session}#{n}` of another checkout, taking its lease.
    pub fn open_elsewhere(
        state: &Path,
        root: &Path,
        session: &str,
        n: usize,
        enabled: bool,
        others: bool,
    ) -> Result<Self> {
        let project = root.to_str().context("invalid project")?;
        let mut next = Self::open(state, project, &format!("{session}#{n}"))?;
        next.attach(state, root, enabled, others)?;
        Ok(next)
    }
    // '#' is outside the public session grammar. Reuse only this checkout's
    // lease, never the thread lock, epoch, history or checkpoint state.
    // Thread 1 is the session itself, the others `{session}#{n}`.
    pub fn sibling(&self, session: &str, n: usize, create: bool) -> Result<Option<Self>> {
        let repo = self.workspace.as_ref().context("no checkout")?;
        ensure!(identity(&repo.root)? == repo.identity, "checkout replaced");
        let project = repo.root.to_str().context("invalid project")?;
        let name = if n == 1 {
            session.to_owned()
        } else {
            format!("{session}#{n}")
        };
        if !create
            && !self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE project=? AND session=?)",
                params![project, name],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(None);
        }
        let mut next = Self::open(&repo.state, project, &name)?;
        next.install(repo.clone())?;
        Ok(Some(next))
    }
    fn install(&mut self, repo: Repo) -> Result<()> {
        let enabled = repo.enabled;
        if enabled {
            ensure!(
                !repo.state.starts_with(&repo.root),
                "keep state outside checkout"
            );
            repo.check()?;
            self.checkpoint = if self.history.is_empty() {
                "armed"
            } else {
                "unverified"
            }
            .into();
        }
        self.workspace = Some(repo);
        if enabled && !self.history.is_empty() {
            self.checkpoint =
                if self.load_snapshot("before").is_ok() && self.load_snapshot("after").is_ok() {
                    "ready"
                } else {
                    "incomplete"
                }
                .into();
        }
        Ok(())
    }
    fn reference(&self, phase: &str) -> Result<String> {
        let turn = &self.history.last().context("No turns yet")?.id;
        uuid::Uuid::parse_str(turn)?;
        Ok(format!("refs/koyori/{}/{turn}/{phase}", self.thread))
    }
    pub fn capture(&mut self, phase: &str) -> Result<()> {
        let Some(repo) = self.workspace.as_ref().filter(|r| r.enabled) else {
            return Ok(());
        };
        ensure!(matches!(phase, "before" | "after"), "invalid phase");
        self.checkpoint = "failed".into();
        let name = self.reference(phase)?;
        self.db
            .execute("INSERT INTO checkpoints VALUES(?,NULL,'pending')", [&name])?;
        let result = (|| -> Result<()> {
            let s = repo.stable()?;
            self.db.execute(
                "UPDATE checkpoints SET manifest=? WHERE ref=?",
                params![serde_json::to_string(&s)?, name],
            )?;
            repo.git(&["update-ref", "--no-deref", &name, &s.tree, ""])?;
            ensure!(
                repo.git(&["rev-parse", "--verify", &name])? == s.tree,
                "checkpoint ref changed"
            );
            Ok(())
        })();
        self.db.execute(
            "UPDATE checkpoints SET state=? WHERE ref=?",
            [if result.is_ok() { "ready" } else { "failed" }, &name],
        )?;
        result?;
        self.checkpoint = if phase == "after" { "ready" } else { "pending" }.into();
        Ok(())
    }
}
