#[test]
fn recover() {
    let d = tempfile::tempdir().unwrap();
    let mut db = engine::Store::open(d.path(), "project", "one").unwrap();
    db.send("hi").unwrap();
    assert!(db.send("again").is_err());
    assert!(engine::Store::open(d.path(), "project", "one").is_err());
    drop(db);
    let db = engine::Store::open(d.path(), "project", "one").unwrap();
    assert_eq!(db.history()[0].state, "interrupted");
    assert_eq!(db.history(), db.replay().unwrap());
}
