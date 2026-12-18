pub mod board;
pub mod control;
pub mod docs;
pub mod gateway;
pub mod git;
mod observe;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde::Serialize;
use std::{fs::File, path::Path, time::Duration};
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
#[derive(Clone, PartialEq, Debug, Serialize)]
pub struct Turn {
    pub id: String,
    pub prompt: String,
    pub answer: String,
    pub state: String,
}
fn reduce(history: &mut Vec<Turn>, id: String, kind: &str, text: String) -> Result<()> {
    if kind == "todo.added" {
        return Ok(());
    }
    if kind == "turn.started" {
        history.push(Turn {
            id,
            prompt: text,
            answer: String::new(),
            state: "running".into(),
        })
    } else {
        let last = history
            .last_mut()
            .ok_or_else(|| anyhow::anyhow!("missing start"))?;
        ensure!(last.id == id && last.state == "running", "stale event");
        match kind {
            "item.delta" | "tool" | "approval" | "route" | "usage" | "error" => {
                last.answer.push_str(&text)
            }
            "native" | "observation" | "closing" | "gate" | "decision" | "notice" | "meter"
            | "stats" => (),
            "turn.finished" => last.state = text,
            _ => anyhow::bail!("unknown event"),
        }
    }
    Ok(())
}
pub trait Harness {
    fn next(&self, turn: &Turn) -> Option<String>;
}
pub struct Fake;
impl Harness for Fake {
    fn next(&self, turn: &Turn) -> Option<String> {
        let response = format!("Received: {}\nNo tools or models were run.", turn.prompt);
        let rest = response.strip_prefix(&turn.answer)?;
        (!rest.is_empty()).then(|| rest.chars().take(8.max(response.len() / 24)).collect())
    }
}
impl Store {
    pub fn advance(&mut self, h: &impl Harness) -> Result<()> {
        ensure!(self.live(), "not running");
        match h.next(self.history.last().unwrap()) {
            Some(chunk) => self.record("item.delta", &chunk),
            None => self.record("turn.finished", "completed"),
        }
    }
}
pub struct Store {
    workspace: Option<git::Repo>,
    pub checkpoint: String,
    db: Connection,
    _lock: File,
    pub thread: String,
    epoch: i64,
    history: Vec<Turn>,
}
impl Store {
    pub fn open(dir: &Path, project: &str, session: &str) -> Result<Self> {
        Self::open_session(dir, project, session, None)
    }
    pub fn open_session(
        dir: &Path,
        project: &str,
        session: &str,
        editor: Option<(bool, &str)>,
    ) -> Result<Self> {
        ensure!(
            rusqlite::version_number() >= 3051003,
            "SQLite 3.51.3+ required"
        );
        let path = dir.join("state.db");
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        if !matches!(editor, Some((true, _))) {
            match File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        }
        for name in [
            "state.db",
            "state.db-wal",
            "state.db-shm",
            "state.db-journal",
        ] {
            match dir.join(name).symlink_metadata() {
                Ok(m) => ensure!(
                    m.is_file()
                        && m.nlink() == 1
                        && m.uid() == dir.metadata()?.uid()
                        && m.mode() & 0o077 == 0,
                    "expected private database"
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        let mut db = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;",
        )?;
        ensure!(
            db.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))? == "wal",
            "WAL unavailable"
        );
        let tx = db.transaction_with_behavior(Immediate)?;
        ensure!(
            tx.query_row("pragma user_version", [], |r| r.get::<_, i64>(0))? <= 1,
            "newer database"
        );
        tx.execute_batch(include_str!("schema.sql"))?;
        tx.execute("INSERT OR IGNORE INTO identity VALUES(1,?)", [id()])?;
        // Reserve names across projects in this database. Check inside the writer
        // transaction, before advancing ownership or recovering running turns.
        match editor {
            Some((true, route)) => {
                let thread: String = tx
                    .query_row(
                        "SELECT e.thread FROM editor_sessions e JOIN threads t
                    ON e.thread=t.id AND e.session=t.session AND e.project=t.project
                    WHERE e.session=? AND e.project=? AND e.route=?",
                        params![session, project, route],
                        |r| r.get(0),
                    )
                    .optional()?
                    .ok_or_else(|| {
                        anyhow::anyhow!("unknown editor session or project/route mismatch")
                    })?;
                Self::resume(&tx, &thread, route)?;
            }
            Some((false, route)) => {
                ensure!(
                    !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM threads WHERE session=?)",
                        [session],
                        |r| r.get::<_, bool>(0)
                    )?,
                    "session already exists"
                );
                let thread = id();
                tx.execute(
                    "INSERT INTO threads(id,project,session) VALUES(?,?,?)",
                    params![thread, project, session],
                )?;
                tx.execute(
                    "INSERT INTO editor_sessions(session,thread,project,route) VALUES(?,?,?,?)",
                    params![session, thread, project, route],
                )?;
            }
            None => {
                ensure!(
                    !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM editor_sessions WHERE session=?)",
                        [session],
                        |r| r.get::<_, bool>(0)
                    )?,
                    "reserved editor session"
                );
                tx.execute(
                    "INSERT OR IGNORE INTO threads(id,project,session) VALUES(?,?,?)",
                    params![id(), project, session],
                )?;
            }
        }
        let (thread, epoch): (String, i64) = tx.query_row(
            "SELECT id,epoch+1 FROM threads WHERE project=? AND session=?",
            [project, session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        uuid::Uuid::parse_str(&thread)?;
        let lock =
            File::create_new(dir.join(&thread)).or_else(|_| File::open(dir.join(&thread)))?;
        lock.try_lock()?;
        tx.execute(
            "UPDATE threads SET epoch=? WHERE id=?",
            params![epoch, thread],
        )?;
        tx.commit()?;
        let history = db
            .prepare("SELECT id,prompt,answer,state FROM turns WHERE thread=? ORDER BY ordinal")?
            .query_map([&thread], |r| {
                Ok(Turn {
                    id: r.get(0)?,
                    prompt: r.get(1)?,
                    answer: r.get(2)?,
                    state: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut s = Self {
            workspace: None,
            checkpoint: "off".into(),
            db,
            _lock: lock,
            thread,
            epoch,
            history,
        };
        if s.live() {
            s.interrupt()?
        }
        Ok(s)
    }
    pub fn replay(&self) -> Result<Vec<Turn>> {
        let mut h = vec![];
        let mut q = self
            .db
            .prepare("SELECT turn,kind,body FROM events WHERE thread=? ORDER BY seq")?;
        let mut rows = q.query([&self.thread])?;
        while let Some(r) = rows.next()? {
            reduce(&mut h, r.get(0)?, &r.get::<_, String>(1)?, r.get(2)?)?
        }
        Ok(h)
    }
    pub fn work_draft(&self) -> Result<Option<(String, usize)>> {
        Ok(self
            .db
            .query_row(
                "SELECT body,caret FROM work_drafts WHERE thread=?",
                [&self.thread],
                |r| Ok((r.get(0)?, r.get::<_, u32>(1)? as usize)),
            )
            .optional()?)
    }
    pub fn save_work(&mut self, text: &str, caret: usize) -> Result<()> {
        ensure!(text.is_char_boundary(caret), "invalid draft cursor");
        let tx = self.db.transaction_with_behavior(Immediate)?;
        ensure!(
            tx.query_row(
                "SELECT epoch FROM threads WHERE id=?",
                [&self.thread],
                |r| r.get::<_, i64>(0)
            )? == self.epoch,
            "not owner"
        );
        if text.is_empty() {
            tx.execute("DELETE FROM work_drafts WHERE thread=?", [&self.thread])?;
        } else {
            tx.execute("INSERT INTO work_drafts(thread,body,caret) VALUES(?,?,?) ON CONFLICT(thread) DO UPDATE SET body=excluded.body,caret=excluded.caret",params![self.thread,text,i64::try_from(caret)?])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn history(&self) -> &[Turn] {
        &self.history
    }
    /// Per-turn telemetry bodies (JSON) recorded by the adapters, oldest first.
    pub fn stats(&self) -> Result<Vec<String>> {
        let mut q = self
            .db
            .prepare("SELECT body FROM events WHERE thread=? AND kind='stats' ORDER BY seq")?;
        let rows = q.query_map([&self.thread], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Thread metadata owned by the UI (agent hierarchy), JSON.
    pub fn meta(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT body FROM thread_meta WHERE thread=?",
                [&self.thread],
                |r| r.get(0),
            )
            .optional()?)
    }
    /// Take this thread out of its session: it is no longer restored or listed
    /// and its name is free again; its history stays. False for a thread a
    /// Neovim session is bound to, or one already archived.
    pub fn archive(&mut self) -> Result<bool> {
        ensure!(!self.live(), "thread is running");
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let n = tx.execute(
            "UPDATE threads SET session=session||'~'||substr(id,1,8) WHERE id=?1 AND epoch=?2 AND instr(session,'~')=0 AND NOT EXISTS(SELECT 1 FROM editor_sessions WHERE thread=?1)",
            params![self.thread, self.epoch],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }
    pub fn set_meta(&mut self, body: &str) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        ensure!(
            tx.query_row(
                "SELECT epoch FROM threads WHERE id=?",
                [&self.thread],
                |r| r.get::<_, i64>(0)
            )? == self.epoch,
            "not owner"
        );
        tx.execute(
            "INSERT INTO thread_meta(thread,body) VALUES(?,?) ON CONFLICT(thread) DO UPDATE SET body=excluded.body",
            params![self.thread, body],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn live(&self) -> bool {
        self.history.last().is_some_and(|t| t.state == "running")
    }
    pub fn seq(&self) -> Result<String> {
        Ok(self
            .db
            .query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| {
                r.get::<_, i64>(0)
            })?
            .to_string())
    }
    pub fn native(&self, key: &str) -> Result<Option<String>> {
        Self::resume(&self.db, &self.thread, key)
    }
    /// The key (harness, executable, route, model) of the CLI session this
    /// thread was last pinned to, if any.
    pub fn native_key(&self) -> Result<Option<String>> {
        let last: Option<String> = self
            .db
            .query_row(
                "SELECT body FROM events WHERE thread=? AND kind='native' ORDER BY seq DESC LIMIT 1",
                [&self.thread],
                |r| r.get(0),
            )
            .optional()?;
        Ok(last.and_then(|b| b.split_once('\n').map(|(k, _)| k.to_owned())))
    }
    fn resume(db: &Connection, thread: &str, key: &str) -> Result<Option<String>> {
        let last:Option<String>=db.query_row("SELECT body FROM events WHERE thread=? AND kind='native' ORDER BY seq DESC LIMIT 1",[thread],|r|r.get(0)).optional()?;
        if let Some((route, pinned)) = db
            .query_row(
                "SELECT route,native FROM editor_sessions WHERE thread=?",
                [thread],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()?
        {
            ensure!(
                route == key && pinned == last && (route != "fake" || last.is_none()),
                "editor native identity mismatch"
            );
        }
        last.map(|s| {
            s.strip_prefix(&format!("{key}\n"))
                .filter(|s| valid_protocol_id(s))
                .map(str::to_owned)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "this thread's session belongs to another harness, executable, route or model · pick the harness again in /model to continue in a new thread"
                    )
                })
        })
        .transpose()
    }
    pub fn record(&mut self, kind: &str, text: &str) -> Result<()> {
        self.record_with(kind, text, None).map(drop)
    }
    /// `record`, keeping a control request's receipt (session, request ID,
    /// canonical request) in the same transaction; it names the event's
    /// thread, turn and sequence, and is returned.
    fn record_with(
        &mut self,
        kind: &str,
        text: &str,
        receipt: Option<(&str, &str, &str)>,
    ) -> Result<Option<serde_json::Value>> {
        let start = kind == "turn.started";
        ensure!(start != self.live(), "busy or no active turn");
        let mut next = if start {
            vec![]
        } else {
            vec![self.history.last().unwrap().clone()]
        };
        reduce(
            &mut next,
            if start {
                id()
            } else {
                self.history.last().unwrap().id.clone()
            },
            kind,
            text.into(),
        )?;
        let t = next.pop().unwrap();
        let tx = self.db.transaction_with_behavior(Immediate)?;
        if kind == "native" {
            let (key, sid) = text
                .split_once('\n')
                .ok_or_else(|| anyhow::anyhow!("missing native ID"))?;
            ensure!(
                valid_protocol_id(sid)
                    && Self::resume(&tx, &self.thread, key)?.is_none_or(|prior| prior == sid),
                "native session changed"
            );
            tx.execute(
                "UPDATE editor_sessions SET native=? WHERE thread=? AND native IS NULL",
                params![text, self.thread],
            )?;
        }
        ensure!(tx.execute("INSERT INTO events(thread,turn,kind,body) SELECT id,?,?,? FROM threads WHERE id=? AND epoch=?",params![t.id,kind,text,self.thread,self.epoch])?==1,"not owner");
        let seq = tx.last_insert_rowid();
        tx.execute("INSERT INTO turns VALUES(?,?,last_insert_rowid(),?,?,?) ON CONFLICT(id) DO UPDATE SET answer=excluded.answer,state=excluded.state",params![t.id,self.thread,t.prompt,t.answer,t.state])?;
        observe::project(&tx, &self.thread, &t, kind, text)?;
        if start {
            tx.execute("DELETE FROM work_drafts WHERE thread=?", [&self.thread])?;
        }
        let kept = match receipt {
            Some((session, request, canonical)) => {
                let response = serde_json::json!({"state":"sent","thread":self.thread,"turn":t.id,"seq":seq.to_string()});
                tx.execute("DELETE FROM receipts WHERE expires<=unixepoch()", [])?;
                tx.execute(
                    "INSERT INTO receipts VALUES(?,?,?,?,unixepoch()+86400)",
                    params![session, request, canonical, response.to_string()],
                )?;
                Some(response)
            }
            None => None,
        };
        tx.commit()?;
        if !start {
            self.history.pop();
        }
        self.history.push(t);
        Ok(kept)
    }
    pub fn send(&mut self, text: &str) -> Result<()> {
        ensure!(!self.held()?, "Gate pending: review Inbox");
        ensure!(self.checkpoint != "pending", "checkpoint still pending");
        ensure!(
            !text.trim().is_empty() && text.len() <= 65536,
            "invalid prompt"
        );
        self.record("turn.started", text)?;
        if let Err(e) = self.capture("before") {
            self.record("turn.finished", "blocked")?;
            return Err(e);
        }
        Ok(())
    }
    pub fn interrupt(&mut self) -> Result<()> {
        self.record("turn.finished", "interrupted")
    }
}
pub fn valid_protocol_id(s: &str) -> bool {
    (1..=200).contains(&s.len())
        && !s.starts_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.:".contains(&c))
}
