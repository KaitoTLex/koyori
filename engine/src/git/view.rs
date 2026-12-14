use super::*;
impl Repo {
    fn patch(&self, from: &str, to: &str) -> Result<String> {
        let p = self.git(&[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            from,
            to,
            "--",
        ])?;
        Ok(if p.is_empty() {
            "No net changes".into()
        } else {
            p
        })
    }
    fn verify(&self, name: &str, s: &Snapshot) -> Result<()> {
        ensure!(
            self.git(&["rev-parse", "--verify", name])? == s.tree
                && self.git(&["rev-parse", "--verify", &format!("{name}:work")])? == s.work
                && self.git(&["rev-parse", "--verify", &format!("{name}:index")])? == s.index,
            "checkpoint mismatch"
        );
        Ok(())
    }
}
impl Store {
    pub(super) fn repo(&self) -> Result<&Repo> {
        ensure!(!self.live() && self.checkpoint != "pending", "busy");
        let r = self
            .workspace
            .as_ref()
            .filter(|r| r.enabled)
            .context("Restart with --checkpoints")?;
        r.check()?;
        Ok(r)
    }
    pub(super) fn load_snapshot(&self, phase: &str) -> Result<Snapshot> {
        let name = self.reference(phase)?;
        let data: String = self
            .db
            .query_row(
                "SELECT manifest FROM checkpoints WHERE ref=? AND state IN ('pending','ready')",
                [&name],
                |r| r.get(0),
            )
            .context("Checkpoint unavailable")?;
        let s = serde_json::from_str(&data)?;
        self.repo()?.verify(&name, &s)?;
        self.db.execute(
            "UPDATE checkpoints SET state='ready' WHERE ref=? AND state='pending'",
            [&name],
        )?;
        Ok(s)
    }
    pub fn projects(&self) -> Result<String> {
        let mut text = String::from("Projects / sessions · open via --project\n");
        for row in self
            .db
            .prepare("SELECT project,session FROM threads ORDER BY project,session LIMIT 100")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        {
            let (root, session) = row?;
            text.push_str(&format!("{session} · {root}\n"));
        }
        if let Ok(repo) = self.repo() {
            text.push_str("\nWorktrees\n");
            text.push_str(&repo.git(&["worktree", "list", "--porcelain"])?);
            text.push_str(if repo.others {
                "\nTracked + nonignored untracked"
            } else {
                "\nTracked only"
            });
            text.push_str(" · sensitive names excluded\nHidden refs are not secret. Never push.");
        } else {
            text.push_str("\nUse --checkpoints for Git on a trusted root.")
        }
        Ok(text)
    }
    pub fn diff(&self, scope: u8) -> Result<String> {
        let repo = self.repo()?;
        match scope {
            1 => {
                let a = self.load_snapshot("before")?;
                let b = self.load_snapshot("after")?;
                ensure!(
                    a.head == b.head && a.branch == b.branch && a.others == b.others,
                    "HEAD or coverage changed; cannot attribute"
                );
                let mut p = format!(
                    "Observed · may include other writers\n{}",
                    repo.patch(&a.work, &b.work)?
                );
                if a.index != b.index {
                    p.push_str(&format!(
                        "\nIndex delta\n{}",
                        repo.patch(&a.index, &b.index)?
                    ));
                }
                Ok(p)
            }
            2 => repo.git(&[
                "log",
                "-100",
                "--format=%h %s",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "-p",
                "HEAD",
                "--",
            ]),
            3 => {
                let s = repo.stable()?;
                let base = if s.head.is_empty() {
                    repo.tree("")?
                } else {
                    s.head
                };
                Ok(format!(
                    "Staged\n{}\nWorking · covered files\n{}",
                    repo.patch(&base, &s.index)?,
                    repo.patch(&s.index, &s.work)?
                ))
            }
            4 => {
                let upstream = repo
                    .git(&["rev-parse", "--verify", "@{upstream}^{commit}"])
                    .context("No upstream configured")?;
                let s = repo.stable()?;
                let base = repo.git(&["merge-base", "--all", &upstream, &s.head])?;
                ensure!(!base.contains('\n'), "ambiguous base");
                Ok(format!(
                    "Upstream merge base {base}\n{}",
                    repo.patch(&base, &s.work)?
                ))
            }
            _ => bail!("unknown diff scope"),
        }
    }
}
