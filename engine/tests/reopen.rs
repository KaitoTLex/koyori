use engine::Store;
use rusqlite::Connection;
#[test]
fn named_session_refusals_preserve_running_history() {
    let dir = tempfile::tempdir().unwrap();
    let open = |project, reopen, route| {
        Store::open_session(dir.path(), project, "work", Some((reopen, route)))
    };
    assert!(open("/a", true, "key").is_err());
    let mut db = open("/a", false, "key").unwrap();
    db.send("once").unwrap();
    db.record("native", "key\nsid").unwrap();
    assert!(open("/a", true, "key").is_err());
    drop(db);
    let sql = Connection::open(dir.path().join("state.db")).unwrap();
    let snapshot = || {
        sql.query_row("SELECT epoch,state,(SELECT count(*) FROM events),(SELECT count(*) FROM threads) FROM threads,turns",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).unwrap()
    };
    let before = snapshot();
    assert!(open("/a", false, "key").is_err());
    assert!(open("/b", true, "key").is_err());
    assert!(open("/a", true, "other").is_err());
    assert!(Store::open(dir.path(), "/a", "work").is_err());
    for bad in ["key\nforeign", "other\nsid", "key\n--flag"] {
        sql.execute("UPDATE events SET body=? WHERE kind='native'", [bad])
            .unwrap();
        assert!(open("/a", true, "key").is_err(), "accepted {bad}");
    }
    assert_eq!(snapshot(), before);
    sql.execute("UPDATE events SET body=? WHERE kind='native'", ["key\nsid"])
        .unwrap();
    let resumed = open("/a", true, "key").unwrap();
    assert_eq!(resumed.native("key").unwrap().as_deref(), Some("sid"));
    assert_eq!(resumed.history()[0].state, "interrupted");
}
