use super::*;
use anyhow::Context;
#[derive(Default, Debug, Clone)]
pub struct Card {
    pub id: i64,
    pub rev: i64,
    pub title: String,
    pub state: String,
    pub tag: String,
    pub links: String,
    pub linked: bool,
    pub session: String,
    pub kind: String,
    pub detail: String,
}
#[derive(Default)]
pub struct Snapshot {
    pub mine: Vec<Card>,
    pub plan: Vec<Card>,
    pub activity: Vec<Card>,
    pub inbox: Vec<Card>,
    pub unseen: i64,
}
impl Snapshot {
    pub fn linked(&self) -> usize {
        self.mine.iter().filter(|x| x.linked).count()
    }
}
pub enum Change<'a> {
    Add(&'a str),
    Edit(&'a str),
    Tag(&'a str),
    Set(&'a str),
    Move(i64),
    Link,
}
pub(super) fn log(db: &Connection, thread: &str, title: &str, detail: &str) -> Result<()> {
    db.execute(
        "INSERT INTO activity(thread,title,detail) VALUES(?,?,?)",
        params![thread, title, detail],
    )?;
    Ok(())
}
pub(super) fn insert(db: &Connection, thread: &str, title: &str) -> Result<i64> {
    db.execute("INSERT INTO cards(thread,kind,title,state,rank) VALUES(?,'Mine',?,'todo',(SELECT coalesce(max(rank),0)+1 FROM cards))",params![thread,title])?;
    let id = db.last_insert_rowid();
    db.execute("INSERT INTO links VALUES(?,?)", params![id, thread])?;
    Ok(id)
}
impl Store {
    pub fn held(&self) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM cards WHERE thread=? AND kind='Gate')",
            [&self.thread],
            |r| r.get(0),
        )?)
    }
    pub fn granted(&self) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM cards WHERE thread=? AND kind='Granted' AND turn=?)",
            params![self.thread, self.history.last().context("turn")?.id],
            |r| r.get(0),
        )?)
    }
    pub fn owns(&self, session: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT session=? FROM threads WHERE id=?",
            params![session, self.thread],
            |r| r.get(0),
        )?)
    }
    pub fn spent(&self) -> Result<(u64, u64)> {
        Ok(self.db.query_row("SELECT coalesce(sum(json_extract(body,'$.tokens')),0),coalesce(sum(json_extract(body,'$.ms')),0) FROM events WHERE thread=?1 AND kind='meter' AND seq>coalesce((SELECT max(seq) FROM events WHERE thread=?1 AND kind='gate' AND json_extract(body,'$.rule')='Budget'),0)",[&self.thread],|r|Ok((r.get::<_,i64>(0)? as u64,r.get::<_,i64>(1)? as u64)))?)
    }
    /// Drop finished-turn notices (Review, Failure) from this project's inbox.
    /// Gates and proposals stay: they wait for a decision.
    pub fn clear_inbox(&mut self) -> Result<usize> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let n = tx.execute("DELETE FROM cards WHERE kind IN ('Review','Failure') AND thread IN (SELECT id FROM threads WHERE project=(SELECT project FROM threads WHERE id=?))",[&self.thread])?;
        if n > 0 {
            log(&tx, &self.thread, "Inbox cleared", &format!("{n} items"))?;
        }
        tx.commit()?;
        Ok(n)
    }
    /// Dismiss one finished-turn notice.
    pub fn dismiss(&mut self, id: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let n = tx.execute("DELETE FROM cards WHERE id=? AND kind IN ('Review','Failure') AND thread IN (SELECT id FROM threads WHERE project=(SELECT project FROM threads WHERE id=?))",params![id, self.thread])?;
        ensure!(n == 1, "Already dismissed");
        log(&tx, &self.thread, "Reviewed", &format!("#{id}"))?;
        tx.commit()?;
        Ok(())
    }
    pub fn acknowledge(&self, seq: i64) -> Result<()> {
        self.db.execute("INSERT INTO seen SELECT t.project,a.seq FROM activity a JOIN threads t ON t.id=a.thread WHERE a.seq=? AND t.project=(SELECT project FROM threads WHERE id=?) ON CONFLICT(project) DO UPDATE SET seq=max(seq,excluded.seq)",params![seq,self.thread])?;
        Ok(())
    }
    pub fn resolve(&mut self, row: &Card, key: char) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let (kind,th,title,rev):(String,String,String,i64)=tx.query_row("SELECT kind,thread,title,revision FROM cards WHERE id=? AND thread IN (SELECT id FROM threads WHERE project=(SELECT project FROM threads WHERE id=?))",params![row.id,self.thread],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).context("Already resolved")?;
        ensure!(rev == row.rev, "Stale item");
        if kind == "Gate" {
            ensure!(
                th == self.thread && matches!(key, 'A' | 'X'),
                "Review in owning thread"
            );
            let grant = title == "Plan first"
                && key == 'A'
                && self.history.last().is_some_and(|t| t.state == "running");
            if grant {
                tx.execute(
                    "UPDATE cards SET kind='Granted' WHERE id=? AND turn=?",
                    params![row.id, self.history.last().unwrap().id],
                )?;
            } else {
                tx.execute("DELETE FROM cards WHERE id=?", [row.id])?;
            }
            log(
                &tx,
                &th,
                if key == 'A' {
                    "Gate accepted"
                } else {
                    "Gate declined"
                },
                &format!("#{} {title}", row.id),
            )?;
            tx.commit()?;
            return Ok(());
        }
        let action = match (kind.as_str(), key) {
            ("Plan", 'p') if th == self.thread && rev == 0 => "Promoted",
            ("Proposal", 'A') => "Accepted",
            ("Proposal", 'X') => "Rejected",
            ("Review" | "Failure", 'm') => "Reviewed",
            _ => anyhow::bail!("Unavailable"),
        };
        if matches!(key, 'p' | 'A') {
            insert(&tx, &th, &title)?;
        }
        if key == 'p' {
            tx.execute("UPDATE cards SET revision=1 WHERE id=?", [row.id])?;
        } else {
            tx.execute("DELETE FROM cards WHERE id=?", [row.id])?;
        }
        log(&tx, &th, action, &title)?;
        tx.commit()?;
        Ok(())
    }
    pub fn board(&self) -> Result<Snapshot> {
        let mut s = Snapshot::default();
        let mut q=self.db.prepare("SELECT c.id,c.revision,c.kind,c.title,c.state,c.tag,t.session,coalesce((SELECT group_concat(u.session,', ') FROM links l JOIN threads u ON u.id=l.thread WHERE l.card=c.id),''),EXISTS(SELECT 1 FROM links WHERE card=c.id AND thread=?1) FROM cards c JOIN threads t ON t.id=c.thread WHERE t.project=(SELECT project FROM threads WHERE id=?1) ORDER BY rank,c.id")?;
        for row in q.query_map([&self.thread], |r| {
            Ok(Card {
                id: r.get(0)?,
                rev: r.get(1)?,
                kind: r.get(2)?,
                title: r.get(3)?,
                state: r.get(4)?,
                tag: r.get(5)?,
                session: r.get(6)?,
                links: r.get(7)?,
                linked: r.get(8)?,
                ..Default::default()
            })
        })? {
            let mut row = row?;
            match row.kind.as_str() {
                "Granted" => (),
                "Mine" => s.mine.push(row),
                "Plan" => {
                    if self.db.query_row(
                        "SELECT thread=? FROM cards WHERE id=?",
                        params![self.thread, row.id],
                        |r| r.get::<_, bool>(0),
                    )? {
                        s.plan.push(row);
                    }
                }
                _ => {
                    row.detail = std::mem::take(&mut row.tag);
                    s.inbox.push(row);
                }
            }
        }
        s.activity=self.db.prepare("SELECT a.seq,t.session,a.title,a.detail,datetime(a.at,'unixepoch') FROM activity a JOIN threads t ON t.id=a.thread WHERE t.project=(SELECT project FROM threads WHERE id=?) ORDER BY a.seq DESC LIMIT 200")?.query_map([&self.thread],|r|Ok(Card{id:r.get(0)?,session:r.get(1)?,title:r.get(2)?,detail:r.get(3)?,tag:r.get(4)?,..Default::default()}))?.collect::<rusqlite::Result<_>>()?;
        s.unseen=self.db.query_row("SELECT count(*) FROM activity a JOIN threads t ON t.id=a.thread LEFT JOIN seen USING(project) WHERE t.project=(SELECT project FROM threads WHERE id=?) AND a.seq>coalesce(seen.seq,0)",[&self.thread],|r|r.get(0))?;
        Ok(s)
    }
    pub fn change(&mut self, target: Option<&Card>, op: Change) -> Result<i64> {
        use Change::*;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let th = &self.thread;
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control);
        let id = if let Add(title) = op {
            ensure!(valid(title), "Invalid title");
            insert(&tx, th, title)?
        } else {
            let c = target.context("Select a todo")?;
            let id = c.id;
            ensure!(tx.execute("UPDATE cards SET revision=revision+1 WHERE id=? AND revision=? AND kind='Mine' AND thread IN (SELECT id FROM threads WHERE project=(SELECT project FROM threads WHERE id=?))",params![id,c.rev,th])?==1,"Stale todo");
            match op {
                Edit(v) if valid(v) => {
                    tx.execute("UPDATE cards SET title=? WHERE id=?", params![v, id])?;
                }
                Tag(v) if valid(v) || v.is_empty() => {
                    tx.execute("UPDATE cards SET tag=? WHERE id=?", params![v, id])?;
                }
                Set(v @ ("todo" | "doing" | "blocked" | "done")) => {
                    tx.execute("UPDATE cards SET state=? WHERE id=?", params![v, id])?;
                }
                Link => {
                    tx.execute("INSERT OR IGNORE INTO links VALUES(?,?)", params![id, th])?;
                }
                Move(dir) => {
                    let (other,a,b):(i64,i64,i64)=tx.query_row("SELECT c.id,c.rank,x.rank FROM cards c JOIN cards x ON x.id=? JOIN threads t ON c.thread=t.id WHERE c.kind='Mine' AND t.project=(SELECT project FROM threads WHERE id=?) AND (c.rank-x.rank)*?>0 ORDER BY abs(c.rank-x.rank) LIMIT 1",params![id,th,dir],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("List boundary")?;
                    tx.execute(
                        "UPDATE cards SET rank=?,revision=revision+1 WHERE id=?",
                        params![b, other],
                    )?;
                    tx.execute("UPDATE cards SET rank=? WHERE id=?", params![a, id])?;
                }
                _ => anyhow::bail!("Invalid change"),
            };
            id
        };
        let detail: String = tx.query_row(
            "SELECT state||' '||title||' '||tag FROM cards WHERE id=?",
            [id],
            |r| r.get(0),
        )?;
        let verb = match op {
            Add(_) => "added",
            Edit(_) => "edited",
            Tag(_) => "tagged",
            Set(_) => "state",
            Move(_) => "moved",
            Link => "linked",
        };
        log(&tx, th, &format!("Todo #{id} {verb}"), &detail)?;
        tx.commit()?;
        Ok(id)
    }
}
