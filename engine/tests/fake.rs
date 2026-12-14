use engine::*;
#[test]
fn streamed() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Store::open(d.path(), "project", "a").unwrap();
    let mut b = Store::open(d.path(), "project", "b").unwrap();
    for s in [&mut a, &mut b] {
        s.send("hi").unwrap();
    }
    for _ in 0..20 {
        for s in [&mut a, &mut b] {
            if s.live() {
                s.advance(&Fake).unwrap()
            }
        }
    }
    assert_eq!(
        a.history()[0].answer,
        "Received: hi\nNo tools or models were run."
    );
    assert_eq!(b.history()[0].state, "completed");
    assert_eq!(a.history(), a.replay().unwrap())
}
