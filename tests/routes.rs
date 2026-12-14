use std::{fs, process::Command};
fn query(config: &str, args: &[&str]) -> std::process::Output {
    let tmp = std::env::temp_dir().join(engine::id());
    fs::create_dir(&tmp).unwrap();
    let path = tmp.join("config.toml");
    fs::write(&path, config).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_koyori"))
        .env_clear()
        .current_dir(&tmp)
        .env("HOME", &tmp)
        .env("KOYORI_CONFIG", path)
        .args(args)
        .output()
        .unwrap();
    fs::remove_dir_all(tmp).unwrap();
    out
}
#[test]
fn offline_routes() {
    let out = query(
        "[gateways.local]\nkind='chat'\nbase='http://127.0.0.1:8090/v1'\n[gateways.local.models.q]\ncontext=131072",
        &["routes"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["local"]["models"]["q"]["context"], 131072);
    assert_eq!(v["local"]["compatibility"]["agy"], "unsupported");
    for base in [
        "http://remote.invalid",
        "https://secret@host",
        "https://host/?key=secret",
        "https://host/#secret",
        "https://host/../x",
        "https://host\\@secret",
        "http://127.0.0.1.evil",
    ] {
        let out = query(
            &format!("[gateways.x]\nkind='chat'\nbase='{base}'"),
            &["routes"],
        );
        assert!(!out.status.success());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("secret"));
    }
}
