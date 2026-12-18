use engine::control::Prior;
use serde_json::json;

#[test]
fn prompts_keep_receipts() {
    let d = tempfile::tempdir().unwrap();
    let mut db = engine::Store::open(d.path(), "project", "one").unwrap();
    assert_eq!(db.last_at().unwrap(), None);
    assert_eq!(db.prior("one", "p1", "c1").unwrap(), Prior::None);
    // The receipt is kept with the turn's start.
    let sent = db.send_receipted("hi", "one", "p1", "c1").unwrap();
    assert_eq!(sent["state"], "sent");
    assert_eq!(sent["turn"], db.history()[0].id.as_str());
    assert_eq!(sent["thread"], db.thread.as_str());
    assert!(db.live() && db.last_at().unwrap().is_some());
    assert_eq!(
        db.prior("one", "p1", "c1").unwrap(),
        Prior::Same(sent.clone())
    );
    assert_eq!(db.prior("one", "p1", "c2").unwrap(), Prior::Other);
    assert_eq!(db.prior("two", "p1", "c1").unwrap(), Prior::None);
    // A busy thread starts nothing and keeps no receipt.
    assert!(db.send_receipted("again", "one", "p2", "c2").is_err());
    assert_eq!(db.prior("one", "p2", "c2").unwrap(), Prior::None);
    // A wait in memory keeps its receipt alone; another request under the
    // same ID is refused.
    let queued = json!({"state":"queued","waiting":1});
    assert_eq!(
        db.keep("one", "p2", "c2", &queued).unwrap(),
        Some(queued.clone())
    );
    assert_eq!(
        db.keep("one", "p2", "c2", &json!({})).unwrap(),
        Some(queued.clone())
    );
    assert_eq!(db.keep("one", "p2", "c3", &json!({})).unwrap(), None);
    assert_eq!(db.prior("one", "p2", "c2").unwrap(), Prior::Same(queued));
    db.interrupt().unwrap();
    // The receipts outlive the process.
    drop(db);
    let db = engine::Store::open(d.path(), "project", "one").unwrap();
    assert_eq!(db.prior("one", "p1", "c1").unwrap(), Prior::Same(sent));
}
