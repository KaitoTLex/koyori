use super::*;

pub(super) fn page(r: &Request, db: &Store, deck: &mut tabs::Deck<'_>, session: &str) -> Value {
    let fail = |code| error(&r.id, code);
    let args = &r.args;
    if args.turn.is_some() || args.versions.is_some() {
        return fail("invalid_args");
    }
    if let Some(id) = args.thread.as_deref()
        && id != db.thread
        && deck.target(id).is_none()
    {
        return fail("not_found");
    }
    let (Ok(seq), Ok(database)) = (db.seq(), db.database_id()) else {
        return fail("storage");
    };
    let high = seq.parse::<i64>().unwrap();
    let events = if let Some(cursor) = &args.after {
        let Ok(n) = cursor.parse::<i64>() else {
            return fail("cursor_invalid");
        };
        if n < 0 || n > high || n.to_string() != *cursor {
            return fail("cursor_invalid");
        }
        let Ok(rows) = db.page(session, args.thread.as_deref(), n, high) else {
            return fail("storage");
        };
        rows
    } else {
        vec![]
    };
    json!({"ok":true,"result":{"seq":seq,"database":database,"events":events}})
}

async fn write(s: &mut UnixStream, v: Value) -> Result<()> {
    let bytes = format!("{v}\n");
    ensure!(bytes.len() <= LIMIT as usize, "oversize");
    timeout(WAIT, s.write_all(bytes.as_bytes())).await??;
    Ok(())
}
async fn ask(tx: &mpsc::Sender<Mail>, r: Request) -> Result<Value> {
    let (send, recv) = oneshot::channel();
    let id = r.id.clone();
    if tx.try_send((r, send)).is_err() {
        return Ok(error(&id, "busy"));
    }
    Ok(match timeout(WAIT, recv).await {
        Ok(v) => v?,
        Err(_) => error(&id, "outcome_unknown"),
    })
}
pub(super) async fn serve(mut s: UnixStream, tx: mpsc::Sender<Mail>, mut r: Request) -> Result<()> {
    if r.action != "tail" {
        return write(&mut s, ask(&tx, r).await?).await;
    }
    // Keep capacity for queries and cancellation even with stalled readers.
    static SUBSCRIBERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
    let Ok(_slot) = SUBSCRIBERS.try_acquire() else {
        return write(&mut s, error(&r.id, "busy")).await;
    };
    let mut ready = false;
    let mut beat = Instant::now();
    loop {
        let v = ask(&tx, r.clone()).await?;
        if v["ok"] != true {
            return write(&mut s, v).await;
        }
        let page = &v["result"];
        let frame = |kind: &str, seq: &Value, event: Option<&Value>| {
            let mut result = json!({"kind":kind,"seq":seq,"database":page["database"]});
            if let Some(event) = event {
                result["event"] = event.clone()
            }
            json!({"v":1,"ok":true,"id":r.id,"result":result})
        };
        if !ready {
            write(&mut s, frame("ready", &page["seq"], None)).await?;
            ready = true;
        }
        let rows = page["events"].as_array().context("missing page")?;
        for row in rows {
            write(&mut s, frame("event", &row["seq"], Some(row))).await?;
            r.args.after = row["seq"].as_str().map(str::to_owned);
        }
        if rows.len() == 64 {
            continue;
        }
        r.args.after = page["seq"].as_str().map(str::to_owned);
        if beat.elapsed() >= Duration::from_secs(15) {
            write(&mut s, frame("heartbeat", &page["seq"], None)).await?;
            beat = Instant::now();
        }
        let mut byte = [0];
        tokio::select! {_=s.read(&mut byte)=>return Ok(()),_=tokio::time::sleep(Duration::from_millis(250))=>()}
    }
}
