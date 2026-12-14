use super::*;
use std::os::{fd::AsRawFd, unix::fs::symlink};
#[derive(PartialEq)]
pub struct Plan {
    current: Snapshot,
    source: Snapshot,
    dest: PathBuf,
    recover: bool,
    thread: String,
    turn: Option<String>,
    pub preview: String,
}
impl Store {
    pub fn plan(&self, recover: bool) -> Result<Plan> {
        let repo = self.repo()?;
        self.plan_at(recover, repo.state.join(format!("fork-{}", id())))
    }
    fn plan_at(&self, recover: bool, dest: PathBuf) -> Result<Plan> {
        let repo = self.repo()?;
        ensure!(
            dest.parent() == Some(repo.state.as_path()) && !dest.try_exists()?,
            "destination collision"
        );
        let current = repo.stable()?;
        ensure!(!current.head.is_empty(), "unborn HEAD: no detached base");
        let (source, title, delta) = if recover {
            let before = self.load_snapshot("before")?;
            let after = self.load_snapshot("after")?;
            ensure!(current == after, "drift: not the recorded end state");
            ensure!(
                before.branch == after.branch
                    && before.head == after.head
                    && before.others == after.others,
                "base or coverage changed"
            );
            let delta = repo.git(&[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--stat",
                &current.tree,
                &before.tree,
                "--",
            ])?;
            (before, "Recover before last turn", delta)
        } else {
            let tree = repo.git(&[
                "rev-parse",
                "--verify",
                &format!("{}^{{tree}}", current.head),
            ])?;
            (
                Snapshot {
                    work: tree.clone(),
                    index: tree,
                    ..current.clone()
                },
                "New clean worktree",
                "Local edits not copied".into(),
            )
        };
        let preview = format!(
            "{title}\nDetached {}\nTo {}\nOriginal files, index and chat stay.\nNo external effects reversed.\n{delta}",
            &source.head[..12],
            dest.display()
        );
        Ok(Plan {
            current,
            source,
            dest,
            recover,
            thread: self.thread.clone(),
            turn: self.history.last().map(|t| t.id.clone()),
            preview,
        })
    }
    pub fn fork(&self, plan: Plan) -> Result<PathBuf> {
        ensure!(
            self.plan_at(plan.recover, plan.dest.clone())? == plan,
            "stale preview"
        );
        let repo = self.repo()?;
        let files = repo.files(&plan.source.work)?;
        // A fresh detached checkout only. Do not let checkout filters, attributes or hooks write files.
        fs::create_dir(&plan.dest)?;
        repo.git(&[
            "worktree",
            "add",
            "--no-checkout",
            "--detach",
            plan.dest.to_str().context("invalid destination")?,
            &plan.source.head,
        ])?;
        let target = File::open(&plan.dest)?;
        let root = PathBuf::from(format!("/proc/self/fd/{}", target.as_raw_fd()));
        let dot = fs::read_to_string(root.join(".git"))?;
        let admin = Path::new(
            dot.trim()
                .strip_prefix("gitdir: ")
                .context("bad worktree")?,
        );
        let common = repo.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        ensure!(
            admin.parent() == Some(Path::new(&common).join("worktrees").as_path())
                && fs::read_to_string(admin.join("HEAD"))?.trim() == plan.source.head,
            "unexpected worktree metadata"
        );
        // Publish a new index with no-replace semantics, never a checkout or reset in the source.
        let tmp = admin.join(id());
        repo.run(&["read-tree", &plan.source.index], &[], Some(&tmp))?;
        fs::hard_link(&tmp, admin.join("index"))?;
        fs::remove_file(tmp)?;
        for (path, mode, bytes) in files {
            let mut parent = target.try_clone()?;
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                let leaf =
                    PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd())).join(part);
                if parts.peek().is_some() {
                    match fs::create_dir(&leaf) {
                        Ok(()) => (),
                        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                        Err(e) => return Err(e.into()),
                    }
                    parent = File::options()
                        .read(true)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
                        .open(leaf)?;
                } else if mode == "120000" {
                    symlink(std::str::from_utf8(&bytes)?, leaf)?
                } else {
                    File::options()
                        .create_new(true)
                        .write(true)
                        .mode(if mode == "100755" { 0o700 } else { 0o600 })
                        .open(leaf)?
                        .write_all(&bytes)?;
                }
            }
        }
        Ok(plan.dest)
    }
}
type Entry = (String, String, Vec<u8>);
impl Repo {
    fn files(&self, tree: &str) -> Result<Vec<Entry>> {
        let mut files = vec![];
        let mut total = 0;
        for row in self.git(&["ls-tree", "-rzl", tree])?.split_terminator('\0') {
            let (info, p) = row.split_once('\t').context("tree entry")?;
            let fields = info.split_whitespace().collect::<Vec<_>>();
            let [mode, "blob", oid, size] = fields[..] else {
                bail!("submodule unsupported")
            };
            ensure!(
                matches!(mode, "100644" | "100755" | "120000") && allowed(p)?,
                "unsafe fork path"
            );
            let size = size.parse::<usize>()?;
            ensure!(size <= 4194304 && files.len() < 2000, "file limit");
            total += size;
            ensure!(total <= 64 << 20, "fork too large");
            let output = self.command(&["cat-file", "blob", oid])?.output()?;
            ensure!(
                output.status.success() && output.stdout.len() == size,
                "blob unavailable"
            );
            if mode == "120000" {
                let target = Path::new(std::str::from_utf8(&output.stdout)?);
                ensure!(
                    target.is_relative()
                        && target.components().all(|c| matches!(
                            c,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )),
                    "external link refused"
                );
            }
            files.push((p.into(), mode.into(), output.stdout));
        }
        Ok(files)
    }
}
