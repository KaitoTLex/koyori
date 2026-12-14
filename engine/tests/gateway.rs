use engine::gateway::*;
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};
#[test]
fn private_keys() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("keys");
    let path = save_key(&dir, "test", "sample-canary").unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let resolve = |source| serde_json::from_value::<Source>(source).unwrap().resolve();
    assert_eq!(
        resolve(json!({"file":path})).unwrap().expose(),
        "sample-canary"
    );
    assert!(save_key(&dir, "../test", "canary").is_err());
    save_key(&dir, "test", "second").unwrap();
    assert_eq!(resolve(json!({"file":path})).unwrap().expose(), "second");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(resolve(json!({"file":path})).is_err());
    let link = dir.join("other");
    symlink(&path, &link).unwrap();
    assert!(resolve(json!({"file":link})).is_err());
    assert!(save_key(&dir, "other", "third").is_err());
    let cat = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|p| p.join("cat"))
        .find(|p| p.is_file())
        .unwrap();
    assert_eq!(
        resolve(json!({"argv":[cat,path]})).unwrap().expose(),
        "second"
    );
    fs::write(&path, "a".repeat(50000)).unwrap();
    assert!(resolve(json!({"argv":[cat,path]})).is_err());
    assert!(resolve(json!({"env":"KOYORI_MISSING_TEST_KEY"})).is_err());
    assert!(serde_json::from_value::<Source>(json!({"file":path,"env":"A"})).is_err());
}
