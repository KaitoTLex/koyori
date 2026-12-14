//! Each immutable row is also a Map revision and a finish-order cursor.
use super::*;

pub struct Evidence {
    pub seq: i64,
    pub goal: String,
    pub result: String,
    pub turn: String,
}
#[derive(Default)]
pub struct Journal {
    pub entries: Vec<String>,
    pub map: String,
    pub count: i64,
}
impl Store {
    pub fn docs_usage(&self) -> Result<(i64, i64, i64)> {
        self.db.execute(
            "INSERT OR IGNORE INTO docs_usage(project) SELECT project FROM threads WHERE id=?",
            [&self.thread],
        )?;
        Ok(self.db.query_row("SELECT used,reserved,updates FROM docs_usage WHERE project=(SELECT project FROM threads WHERE id=?)",[&self.thread],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
    }
    pub fn reserve_docs(&self, n: i64, cap: i64) -> Result<()> {
        ensure!(self.db.execute("UPDATE docs_usage SET reserved=?1 WHERE project=(SELECT project FROM threads WHERE id=?2) AND reserved=0 AND used+?1<=?3",params![n,self.thread,cap])?==1,"Docs budget exhausted or frozen");
        Ok(())
    }
    pub fn settle_docs(&self, n: i64, update: bool) -> Result<()> {
        ensure!(self.db.execute("UPDATE docs_usage SET used=used+?1,reserved=0,updates=updates+?2 WHERE project=(SELECT project FROM threads WHERE id=?3) AND reserved>=?1",params![n,update,self.thread])?==1,"invalid usage");
        Ok(())
    }
    pub fn pending_docs(&self) -> Result<Vec<Evidence>> {
        let mut q=self.db.prepare("WITH scope AS (SELECT project FROM threads WHERE id=?1)
        SELECT e.seq,substr(t.prompt,1,400),substr(t.answer,1,500),e.turn,
        (SELECT substr(body,1,400) FROM events WHERE turn=e.turn AND kind='closing' ORDER BY seq DESC LIMIT 1),
        (SELECT group_concat(target,' ') FROM (SELECT substr(json_extract(body,'$.target'),1,200) target FROM events WHERE turn=e.turn AND kind='observation' LIMIT 8))
        FROM events e JOIN threads h ON h.id=e.thread JOIN turns t ON t.id=e.turn
        WHERE h.project=(SELECT project FROM scope) AND e.kind='turn.finished' AND e.body='completed'
        AND e.seq>coalesce((SELECT max(finish) FROM docs WHERE project=(SELECT project FROM scope)),0)
        ORDER BY e.seq LIMIT 8")?;
        Ok(q.query_map([&self.thread], |r| {
            let note: Option<String> = r.get(4)?;
            let paths: Option<String> = r.get(5)?;
            Ok(Evidence {
                seq: r.get(0)?,
                goal: r.get(1)?,
                result: format!(
                    "{} {}",
                    paths.unwrap_or_default(),
                    note.unwrap_or(r.get(2)?)
                ),
                turn: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn document(&self, e: &Evidence, body: &str, map: &str, cost: Option<i64>) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute("INSERT INTO docs(project,finish,body,map) SELECT project,?,?,? FROM threads WHERE id=?",params![e.seq,body,map,self.thread])?;
        if let Some(n) = cost {
            self.settle_docs(n, true)?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn journal(&self) -> Result<Journal> {
        let mut q=self.db.prepare("SELECT body,map,count(*) OVER () FROM docs WHERE project=(SELECT project FROM threads WHERE id=?) ORDER BY finish DESC LIMIT 200")?;
        let mut rows = q.query([&self.thread])?;
        let mut j = Journal::default();
        while let Some(r) = rows.next()? {
            if j.entries.is_empty() {
                j.map = r.get(1)?;
                j.count = r.get(2)?;
            }
            j.entries.push(r.get(0)?);
        }
        Ok(j)
    }
}
