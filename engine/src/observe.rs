//! Project only structured observations; never interpret prose as actions.
use super::*;
use anyhow::Context;
use board::log;
use serde_json::Value;
fn label(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|x| !x.trim().is_empty() && x.len() <= 512 && !x.chars().any(char::is_control))
}
fn card(
    db: &Connection,
    th: &str,
    t: &Turn,
    kind: &str,
    title: &str,
    state: &str,
    detail: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO cards(thread,turn,kind,title,state,tag) VALUES(?,?,?,?,?,?)",
        params![th, t.id, kind, title, state, detail],
    )?;
    Ok(())
}
pub fn project(db: &Connection, th: &str, t: &Turn, kind: &str, text: &str) -> Result<()> {
    match kind {
        "turn.started" => log(db, th, "Turn started", &t.id)?,
        "gate" | "decision" | "notice" => {
            let v: Value = serde_json::from_str(text)?;
            let title = v["rule"].as_str().context("rule")?;
            let pretty = serde_json::to_string_pretty(&v)?;
            let detail = format!(
                "Turn {}\n{}",
                t.id,
                pretty
                    .lines()
                    .map(|l| l.escape_default().to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            if kind == "gate" {
                if title == "Plan first" {
                    db.execute("DELETE FROM cards WHERE thread=? AND kind IN ('Granted','Gate') AND title='Plan first' AND turn=?",params![th,t.id])?;
                }
                db.execute("INSERT INTO cards(thread,turn,kind,title,state,tag,rank) VALUES(?,?,'Gate',?,'Gate',?,-1)",params![th,t.id,title,detail])?;
            } else if kind == "notice" {
                card(db, th, t, "Review", title, "Notify", &detail)?;
            }
            log(
                db,
                th,
                if kind == "decision" {
                    "Decision"
                } else {
                    title
                },
                &detail,
            )?;
        }
        "observation" => {
            let v: Value = serde_json::from_str(text)?;
            match v["name"].as_str() {
                Some("TodoWrite") => {
                    let items = v["todos"].as_array().context("missing plan")?;
                    ensure!(items.len() <= 100, "plan too large");
                    db.execute("DELETE FROM cards WHERE thread=? AND kind='Plan'", [th])?;
                    for item in items {
                        let title = label(&item["content"]).context("invalid plan")?;
                        let state = label(&item["status"])
                            .filter(|s| {
                                matches!(*s, "pending" | "in_progress" | "completed" | "blocked")
                            })
                            .context("invalid plan state")?;
                        card(db, th, t, "Plan", title, state, "")?;
                    }
                    log(db, th, "Plan updated", &format!("{} items", items.len()))?;
                }
                Some("koyori_propose_todo" | "mcp__koyori__propose_todo") => {
                    let title = label(&v["title"]).context("invalid proposal")?;
                    card(db, th, t, "Proposal", title, "Proposal", "")?;
                    log(db, th, "Proposed", title)?;
                }
                _ => (),
            }
        }
        "turn.finished" => {
            db.execute("DELETE FROM cards WHERE thread=? AND kind='Granted'", [th])?;
            let summary = summary(db, t)?;
            log(db, th, &format!("Turn {}", t.state), &summary)?;
            db.execute("DELETE FROM cards WHERE thread=? AND kind='Approval'", [th])?;
            let category = if t.state == "completed" {
                "Review"
            } else {
                "Failure"
            };
            card(db, th, t, category, &t.state, category, &summary)?;
        }
        _ => (),
    };
    Ok(())
}
fn summary(db: &Connection, t: &Turn) -> Result<String> {
    let mut q=db.prepare("SELECT kind,body FROM events WHERE turn=? AND kind IN ('observation','closing','error') ORDER BY seq")?;
    let mut rows = q.query([&t.id])?;
    let mut calls = Vec::new();
    let mut results = std::collections::HashMap::new();
    let mut note = String::new();
    let mut err = String::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(1)?;
        match row.get::<_, String>(0)?.as_str() {
            "closing" => note = body,
            "error" => err = body,
            _ => {
                let v: Value = serde_json::from_str(&body)?;
                if let Some(result) = v["failed"].as_bool() {
                    results.insert(v["id"].clone(), result);
                } else if let Some(target) = v["target"].as_str() {
                    calls.push((
                        v["id"].clone(),
                        format!("{} {target:?}", v["name"].as_str().unwrap_or("tool")),
                    ));
                }
            }
        }
    }
    let mut out = format!(
        "Turn {} {}\nFiles changed, +/-, tests: unknown\nTool requests (reported results):\n",
        t.id, t.state
    );
    if calls.is_empty() {
        out.push_str("No file or command evidence\n")
    }
    for (id, call) in calls {
        let result = match results.get(&id) {
            Some(true) => "failed",
            Some(false) => "reported OK",
            None => "unknown",
        };
        out.push_str(&format!("{call}: {result}\n"));
    }
    if !err.is_empty() {
        out.push_str(&format!("Error: {err:?}\n"));
    }
    if note.is_empty() {
        note = "not supplied".into()
    }
    out.push_str(&format!("Agent note: {note:?}"));
    Ok(out)
}
