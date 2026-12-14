use engine::gateway::*;
use serde_json::{Value, json};
#[test]
fn plans() {
    let tmp = tempfile::tempdir().unwrap();
    let path = save_key(&tmp.path().join("keys"), "gw", "sample-canary").unwrap();
    for (kind, base) in [
        ("bifrost", "https://example.invalid/prefix"),
        ("openrouter", "https://openrouter.ai/api"),
    ] {
        let mut v = json!({"kind":kind,"key":{"file":path},"models":{"vendor/q":{}}});
        if kind == "bifrost" {
            v["base"] = json!(base);
        }
        let r: Route = serde_json::from_value(v).unwrap();
        let plan = r.settings("gw", "codex", "vendor/q").unwrap();
        let args = plan.args.join(" ");
        assert!(args.contains(if kind == "bifrost" {
            "prefix/openai/v1"
        } else {
            "api/v1"
        }));
        assert!(args.contains("responses"));
        assert!(!args.contains("sample-canary"));
        assert_eq!(plan.env.values().next().unwrap(), "sample-canary");
        let c = r.settings("gw", "claude", "vendor/q").unwrap();
        assert_eq!(c.env["ANTHROPIC_AUTH_TOKEN"], "sample-canary");
        assert_eq!(c.env["ANTHROPIC_API_KEY"], "");
        assert_eq!(
            c.env["ANTHROPIC_BASE_URL"],
            if kind == "bifrost" {
                "https://example.invalid/prefix/anthropic"
            } else {
                base
            }
        );
        assert!(r.settings("gw", "agy", "vendor/q").is_err());
        let o = r.settings("gw", "opencode", "vendor/q").unwrap();
        assert!(!o.env["OPENCODE_CONFIG_CONTENT"].contains("sample-canary"));
    }
    let r:Route=serde_json::from_value(json!({"kind":"chat","base":"http://127.0.0.1:8090/v1","timeout_ms":1800000,"idle_ms":600000,"models":{"q":{"images":true,"context":131072,"output":32768}}})).unwrap();
    assert!(r.settings("kaoshung", "codex", "q").is_err());
    let o = r.settings("kaoshung", "opencode", "q").unwrap();
    assert_eq!(o.env.len(), 1);
    let cfg: Value = serde_json::from_str(&o.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
    let p = &cfg["provider"]["kaoshung"];
    assert_eq!(p["options"]["chunkTimeout"], 600000);
    assert_eq!(p["options"]["timeout"], 1800000);
    assert_eq!(p["models"]["q"]["limit"]["context"], 131072);
    assert_eq!(p["models"]["q"]["attachment"], true);
}
