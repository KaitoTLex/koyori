//! Durable, explicitly targeted control operations. Never run an adapter here.
use super::*;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
#[derive(Serialize)]
pub enum Mutation<'a> {
    Add(&'a str),
    Interrupt(&'a str),
}
impl Store {
    pub fn database_id(&self) -> Result<String> {
        Ok(self
            .db
            .query_row("SELECT uuid FROM identity", [], |r| r.get(0))?)
    }
    /// Read a bounded, body-free page. Restrict to the current checkout and
    /// session family even if the global watermark includes other projects.
    pub fn page(
        &self,
        session: &str,
        thread: Option<&str>,
        after: i64,
        high: i64,
    ) -> Result<Vec<Value>> {
        let mut q=self.db.prepare("SELECT seq,thread,turn,kind,at FROM events WHERE seq>?1 AND seq<=?2 AND (?3 IS NULL OR thread=?3) AND thread IN (SELECT id FROM threads WHERE project=(SELECT project FROM threads WHERE id=?4) AND (session=?5 OR instr(session,?5||'#')=1)) ORDER BY seq LIMIT 64")?;
        Ok(q.query_map(params![after,high,thread,self.thread,session],|r|Ok(json!({"seq":r.get::<_,i64>(0)?.to_string(),"thread":r.get::<_,String>(1)?,"turn":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"at":r.get::<_,i64>(4)?})))?.collect::<rusqlite::Result<_>>()?)
    }
    /// None means a stale target or a conflicting retry. Compare complete
    /// canonical bytes, not a collision-prone short hash.
    pub fn mutate(
        &mut self,
        session: &str,
        request: &str,
        op: Mutation<'_>,
    ) -> Result<Option<Value>> {
        let canonical = serde_json::to_string(&(&self.thread, &op))?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let old:Option<(String,String)>=tx.query_row("SELECT canonical,response FROM receipts WHERE session=? AND request=? AND expires>unixepoch()",[session,request],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((prior, response)) = old {
            return if prior == canonical {
                Ok(Some(serde_json::from_str(&response)?))
            } else {
                Ok(None)
            };
        }
        let mut next = None;
        let (turn, kind, body) = match op {
            Mutation::Add(title) => {
                ensure!(
                    !title.trim().is_empty()
                        && title.len() <= 256
                        && !title.chars().any(char::is_control),
                    "bad title"
                );
                ("", "todo.added", title)
            }
            Mutation::Interrupt(turn) => {
                let Some(t) = self
                    .history
                    .last()
                    .filter(|t| t.id == turn && t.state == "running")
                else {
                    return Ok(None);
                };
                let mut t = t.clone();
                t.state = "interrupted".into();
                next = Some(t);
                (turn, "turn.finished", "interrupted")
            }
        };
        ensure!(tx.execute("INSERT INTO events(thread,turn,kind,body) SELECT id,?,?,? FROM threads WHERE id=? AND epoch=?",params![turn,kind,body,self.thread,self.epoch])?==1,"not owner");
        let seq = tx.last_insert_rowid().to_string();
        let response = if let Some(t) = &next {
            ensure!(tx.execute("UPDATE turns SET state='interrupted' WHERE id=? AND thread=? AND state='running'",params![turn,self.thread])?==1,"stale");
            observe::project(&tx, &self.thread, t, kind, body)?;
            json!({"state":"stopped","seq":seq,"thread":self.thread,"turn":turn})
        } else {
            let card = board::insert(&tx, &self.thread, body)?;
            board::log(&tx, &self.thread, "Remote todo added", &format!("#{card}"))?;
            json!({"state":"created","seq":seq,"thread":self.thread,"todo":card.to_string()})
        };
        tx.execute("DELETE FROM receipts WHERE expires<=unixepoch()", [])?;
        tx.execute(
            "INSERT INTO receipts VALUES(?,?,?,?,unixepoch()+86400)",
            params![session, request, canonical, response.to_string()],
        )?;
        tx.commit()?;
        if let Some(t) = next {
            *self.history.last_mut().unwrap() = t;
        }
        Ok(Some(response))
    }
}
