use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

type Models = BTreeMap<String, Model>;
#[derive(Deserialize)]
struct Page {
    data: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    context_length: Option<u32>,
}
fn decode(body: &[u8], key: Option<&Secret>) -> Option<Models> {
    let page: Page = serde_json::from_slice(body).ok()?;
    let mut models = Models::new();
    for entry in page.data {
        if !identifier(&entry.id)
            || key.is_some_and(|k| entry.id.contains(k.expose()))
            || entry.context_length == Some(0)
        {
            return None;
        }
        models.insert(
            entry.id,
            Model {
                context: entry.context_length,
                ..Default::default()
            },
        );
    }
    Some(models)
}
// Pin the client and CA at build time. No rc files, proxy, globbing, redirects or secret argv.
fn get(
    url: &str,
    ms: u32,
    key: Option<&Secret>,
    messages: bool,
) -> Result<(u16, Vec<u8>), &'static str> {
    let mut cmd = Command::new(env!("KOYORI_CURL"));
    cmd.env_clear().args([
        "-q",
        "--silent",
        "--globoff",
        "--noproxy",
        "*",
        "--proto",
        "=http,https",
        "--cacert",
        env!("KOYORI_CA"),
        "--max-time",
        &format!("{}.{:03}", ms / 1000, ms % 1000),
        "--max-filesize",
        "8388608",
        "--write-out",
        "%{http_code}",
        "--header",
        "@-",
        "--url",
        url,
    ]);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "transport")?;
    let mut stdin = child.stdin.take().unwrap();
    if let Some(k) = key {
        let header = if messages {
            "x-api-key: "
        } else {
            "Authorization: Bearer "
        };
        let _ = writeln!(stdin, "{header}{}", k.expose());
    }
    if messages {
        let _ = writeln!(stdin, "anthropic-version: 2023-06-01");
    }
    drop(stdin);
    let out = child.wait_with_output().map_err(|_| "transport")?;
    match out.status.code() {
        Some(0) => (),
        Some(28) => return Err("timeout"),
        Some(63) => return Err("oversize"),
        _ => return Err("transport"),
    }
    let mut body = out.stdout;
    let n = body.len().checked_sub(3).ok_or("transport")?;
    let code = std::str::from_utf8(&body[n..])
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or("transport")?;
    body.truncate(n);
    Ok((code, body))
}
impl Route {
    pub fn doctor(&self, name: &str) -> Result<Value> {
        self.probe(name, true)
    }
    pub(super) fn probe(&self, name: &str, health: bool) -> Result<Value> {
        self.validate(name)?;
        let mut result = self.summary();
        let mut models = Models::new();
        let (base, list) = if self.kind == Kind::OpenRouter {
            ("https://openrouter.ai/api/v1", Some("models"))
        } else {
            (self.base.as_deref().unwrap(), self.list_path.as_deref())
        };
        let key = std::cell::OnceCell::new();
        for (field, path) in [("catalog", list), ("health", self.health_path.as_deref())] {
            if field == "health" && !health {
                continue;
            }
            let mut auth = if self.key.is_some() {
                "unknown"
            } else {
                "keyless"
            };
            let mut code = None;
            let status = (|| {
                let path = path.ok_or("disabled")?;
                let secret = key
                    .get_or_init(|| self.key.as_ref().map(Source::resolve).transpose())
                    .as_ref()
                    .map_err(|_| "key-unavailable")?
                    .as_ref();
                let (http, body) = get(
                    &format!("{base}/{path}"),
                    self.probe_ms.unwrap_or(10000),
                    secret,
                    self.kind == Kind::Messages,
                )?;
                code = Some(http);
                match http {
                    200..=299 => {
                        if field == "catalog" {
                            models = decode(&body, secret).ok_or("invalid")?;
                        }
                        Ok("ok")
                    }
                    300..=399 => Err("redirect"),
                    401 | 403 => {
                        if secret.is_some() {
                            auth = "rejected";
                        }
                        Err("denied")
                    }
                    404 => Err("missing"),
                    _ => Err("http-error"),
                }
            })()
            .unwrap_or_else(|e| e);
            result[field] =
                json!({"status":status,"http":code,"auth":auth,"reachable":code.is_some()});
        }
        models.extend(self.models.clone());
        result["models"] = json!(models);
        Ok(result)
    }
}
