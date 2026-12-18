//! Direct over HTTP with koyori's own credentials: OpenAI-compatible chat
//! completions and Anthropic Messages, streamed. Requests go through the
//! pinned curl, as gateway metadata does; the key and the body travel on its
//! stdin as a config file, never in argv, and errors are scrubbed of the key.
use super::backend::{Cancelled, Reply, Sink, Usage};
use super::*;
use engine::gateway::{Endpoint, Wire};
use serde_json::{Value as V, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
};

pub struct Target {
    /// The route or provider name, the model ID's first part.
    pub name: String,
    pub model: String,
    pub endpoint: Endpoint,
}
/// One message of the conversation as sent: role and text.
pub struct Message<'a> {
    pub assistant: bool,
    pub text: &'a str,
}
/// A string as a curl config value: quoted, backslashes and quotes escaped.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
/// Effort as OpenAI-style APIs take it.
fn openai_effort(e: &str) -> &'static str {
    match e {
        "low" => "low",
        "medium" => "medium",
        _ => "high",
    }
}
/// Extended thinking budget per effort level (Anthropic Messages).
fn thinking_budget(e: &str) -> u32 {
    match e {
        "low" => 2048,
        "medium" => 8192,
        "high" => 16384,
        "xhigh" => 32768,
        _ => 63000,
    }
}
/// Consecutive messages of one role joined, the first a user's, none empty.
fn turns<'a>(messages: &[Message<'a>]) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = vec![];
    for m in messages {
        let text = if m.text.trim().is_empty() {
            "(empty)".to_owned()
        } else {
            m.text.to_owned()
        };
        match out.last_mut() {
            Some(last) if last.0 == m.assistant => {
                last.1.push_str("\n\n");
                last.1.push_str(&text);
            }
            _ => out.push((m.assistant, text)),
        }
    }
    if out.first().is_some_and(|m| m.0) {
        out.insert(0, (false, "(The conversation continues.)".into()));
    }
    out
}
pub fn body(t: &Target, system: &str, messages: &[Message], effort: Option<&str>) -> V {
    let turns = turns(messages);
    match t.endpoint.wire {
        Wire::Chat => {
            let mut list = vec![json!({"role":"system","content":system})];
            for (assistant, text) in turns {
                list.push(
                    json!({"role": if assistant {"assistant"} else {"user"}, "content": text}),
                );
            }
            let mut b = json!({"model": t.model, "messages": list, "stream": true, "stream_options": {"include_usage": true}});
            let openrouter = t.endpoint.url.starts_with("https://openrouter.ai/");
            if openrouter {
                b["usage"] = json!({"include": true});
            }
            if let Some(e) = effort {
                if openrouter {
                    b["reasoning"] = json!({"effort": openai_effort(e)});
                } else {
                    b["reasoning_effort"] = json!(openai_effort(e));
                }
            }
            b
        }
        Wire::Messages => {
            let n = turns.len();
            let list: Vec<V> = turns
                .into_iter()
                .enumerate()
                .map(|(i, (assistant, text))| {
                    let role = if assistant { "assistant" } else { "user" };
                    // The newest message is cacheable too: the next step starts with it.
                    if t.endpoint.cache && i + 1 == n {
                        json!({"role": role, "content": [{"type":"text","text":text,"cache_control":{"type":"ephemeral"}}]})
                    } else {
                        json!({"role": role, "content": text})
                    }
                })
                .collect();
            let budget = effort.map(thinking_budget);
            let max = t
                .endpoint
                .output
                .unwrap_or(if t.endpoint.cache { 32000 } else { 16384 });
            let max = match budget {
                Some(b) => max.max(b + 8192),
                None => max,
            };
            let system = if t.endpoint.cache {
                json!([{"type":"text","text":system,"cache_control":{"type":"ephemeral"}}])
            } else {
                json!(system)
            };
            let mut b = json!({"model": t.model, "max_tokens": max, "system": system, "messages": list, "stream": true,
                "stop_sequences": ["<result n="]});
            if let Some(b2) = budget {
                b["thinking"] = json!({"type":"enabled","budget_tokens": b2});
            }
            b
        }
    }
}
const STATUS: &str = "KOYORI-HTTP-STATUS:";
/// One streamed request; text and reasoning go to `sink` as they arrive.
pub fn step(
    t: &Target,
    system: &str,
    messages: &[Message],
    effort: Option<&str>,
    sink: &mut dyn Sink,
) -> Result<Reply> {
    let body = body(t, system, messages, effort).to_string();
    let key = t.endpoint.key.as_ref().map(|k| k.expose().to_owned());
    let mut config = format!("url = {}\n", quoted(&t.endpoint.url));
    config.push_str("header = \"Content-Type: application/json\"\n");
    config.push_str("header = \"Accept: text/event-stream\"\n");
    if let Some(k) = &key {
        let header = if t.endpoint.bearer {
            format!("Authorization: Bearer {k}")
        } else {
            format!("x-api-key: {k}")
        };
        config.push_str(&format!("header = {}\n", quoted(&header)));
    }
    if t.endpoint.wire == Wire::Messages {
        config.push_str("header = \"anthropic-version: 2023-06-01\"\n");
    }
    config.push_str(&format!("data-binary = {}\n", quoted(&body)));
    let total = t.endpoint.timeout_ms.unwrap_or(1_800_000);
    let mut cmd = Command::new(env!("KOYORI_CURL"));
    cmd.env_clear().args([
        "-q",
        "--silent",
        "--show-error",
        "--no-buffer",
        "--globoff",
        "--noproxy",
        "*",
        "--proto",
        "=http,https",
        "--cacert",
        env!("KOYORI_CA"),
        "--connect-timeout",
        "30",
        "--max-time",
        &format!("{}.{:03}", total / 1000, total % 1000),
        "--write-out",
        &format!("\n{STATUS}%{{http_code}}\n"),
        "--config",
        "-",
    ]);
    if let Some(idle) = t.endpoint.idle_ms {
        cmd.args(["--speed-limit", "1", "--speed-time"])
            .arg((idle / 1000).max(1).to_string());
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start curl")?;
    {
        let mut stdin = child.stdin.take().context("stdin")?;
        // A large body: write it from a thread so curl can start reading.
        let feed = std::thread::spawn(move || stdin.write_all(config.as_bytes()));
        let _ = feed;
    }
    let stdout = child.stdout.take().context("stdout")?;
    let mut stderr = child.stderr.take().context("stderr")?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let scrub = |s: &str| match &key {
        Some(k) if !k.is_empty() => s.replace(k.as_str(), "[key]"),
        _ => s.to_owned(),
    };
    let mut text = String::new();
    let mut usage = Usage::default();
    let mut stopped = None;
    let mut other = String::new();
    let mut status: Option<u16> = None;
    let mut failure: Option<String> = None;
    loop {
        if sink.stopped() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Cancelled.into());
        }
        let line = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(l) => l,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if let Some(code) = line.strip_prefix(STATUS) {
            status = code.trim().parse().ok();
            continue;
        }
        let Some(data) = line.strip_prefix("data:") else {
            if !line.starts_with("event:") && !line.starts_with(':') && other.len() < 8192 {
                other.push_str(&line);
                other.push('\n');
            }
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" || data.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<V>(data) else {
            continue;
        };
        if !v["error"].is_null() {
            failure = Some(scrub(&error_message(&v["error"])));
            continue;
        }
        match t.endpoint.wire {
            Wire::Chat => {
                if let Some(m) = v["model"].as_str().filter(|m| catalog::valid(m)) {
                    sink.model(m);
                }
                let d = &v["choices"][0]["delta"];
                for k in ["reasoning_content", "reasoning"] {
                    if let Some(r) = d[k].as_str().filter(|r| !r.is_empty()) {
                        sink.thought(r);
                    }
                }
                if let Some(c) = d["content"].as_str().filter(|c| !c.is_empty()) {
                    text.push_str(c);
                    sink.text(c);
                }
                match v["choices"][0]["finish_reason"].as_str() {
                    Some("length") => stopped = Some("max_tokens".into()),
                    Some("content_filter") => stopped = Some("refusal".into()),
                    _ => (),
                }
                let u = &v["usage"];
                if u.is_object() {
                    usage.input = u["prompt_tokens"].as_u64().unwrap_or(0);
                    usage.output = u["completion_tokens"].as_u64().unwrap_or(0);
                    usage.cached = u["prompt_tokens_details"]["cached_tokens"]
                        .as_u64()
                        .unwrap_or(0);
                    usage.known = true;
                    usage.context = Some(usage.input + usage.output);
                    usage.cost = u["cost"].as_f64().filter(|c| c.is_finite() && *c >= 0.0);
                }
            }
            Wire::Messages => match v["type"].as_str().unwrap_or_default() {
                "message_start" => {
                    if let Some(m) = v["message"]["model"].as_str().filter(|m| catalog::valid(m)) {
                        sink.model(m);
                    }
                    let u = &v["message"]["usage"];
                    usage.input = u["input_tokens"].as_u64().unwrap_or(0);
                    usage.cached = u["cache_read_input_tokens"].as_u64().unwrap_or(0)
                        + u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                    usage.known = u.is_object();
                }
                "content_block_delta" => {
                    let d = &v["delta"];
                    match d["type"].as_str() {
                        Some("text_delta") => {
                            let c = d["text"].as_str().unwrap_or_default();
                            text.push_str(c);
                            sink.text(c);
                        }
                        Some("thinking_delta") => {
                            sink.thought(d["thinking"].as_str().unwrap_or_default())
                        }
                        _ => (),
                    }
                }
                "message_delta" => {
                    if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                        usage.output = n;
                    }
                    match v["delta"]["stop_reason"].as_str() {
                        Some("max_tokens") => stopped = Some("max_tokens".into()),
                        Some("refusal") => stopped = Some("refusal".into()),
                        _ => (),
                    }
                    usage.context = Some(usage.input + usage.cached + usage.output);
                }
                _ => (),
            },
        }
    }
    let exit = child.wait()?;
    let mut err = String::new();
    let _ = stderr.read_to_string(&mut err);
    let what = format!("{} ({})", t.name, t.model);
    if let Some(f) = failure {
        anyhow::bail!("{what}: {}{}", f, hint(t, &f));
    }
    match status {
        Some(200..=299) => (),
        Some(code) => {
            let message = serde_json::from_str::<V>(other.trim())
                .ok()
                .map(|v| error_message(&v["error"]))
                .filter(|m| m != "error")
                .unwrap_or_else(|| wire::oneline(other.trim(), 300));
            let message = scrub(&message);
            let message = if message.is_empty() {
                "no details".into()
            } else {
                message
            };
            anyhow::bail!(
                "{what}: HTTP {code}: {message}{}",
                hint(t, &format!("{code} {message}"))
            );
        }
        None => {
            let detail = scrub(err.trim());
            anyhow::bail!(
                "{what}: {} ({})",
                match exit.code() {
                    Some(28) => "timed out",
                    Some(6) => "couldn't resolve the host",
                    Some(7) => "couldn't connect",
                    Some(35 | 60) => "TLS failed",
                    _ => "the request failed",
                },
                wire::oneline(&detail, 200)
            )
        }
    }
    if text.is_empty() && stopped.is_none() && !usage.known {
        anyhow::bail!(
            "{what}: the response had no completion (is this an OpenAI-compatible or Anthropic Messages endpoint?)"
        );
    }
    Ok(Reply {
        text,
        usage,
        stopped,
    })
}
fn error_message(e: &V) -> String {
    match e {
        V::String(s) => wire::oneline(s, 300),
        V::Object(_) => {
            let m = e["message"].as_str().unwrap_or("error");
            wire::oneline(m, 300)
        }
        _ => "error".into(),
    }
}
/// What to do about an authentication failure.
fn hint(t: &Target, text: &str) -> String {
    let lower = text.to_lowercase();
    let auth = [
        "401",
        "403",
        "unauthorized",
        "forbidden",
        "api key",
        "api_key",
        "authentication",
        "invalid key",
        "credential",
    ]
    .iter()
    .any(|k| lower.contains(k));
    if !auth {
        return String::new();
    }
    match direct::ENV.iter().find(|e| e.name == t.name) {
        Some(e) => format!(
            " · the key in {} was refused: set a valid one where koyori starts, then `koyori service restart`, or /connect {}",
            e.var, e.name
        ),
        None => format!(" · /connect {} again with a valid key", t.name),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn target(wire: &str, base: &str) -> Target {
        let route: engine::gateway::Route = toml::from_str(&format!(
            "kind = \"{wire}\"\nbase = \"{base}\"\nmodels = {{ m = {{ output = 4096 }} }}\n"
        ))
        .unwrap();
        Target {
            name: "lab".into(),
            model: "m".into(),
            endpoint: route.endpoint("lab", "m").unwrap(),
        }
    }
    #[test]
    fn curl_config_values_are_quoted() {
        assert_eq!(quoted(r#"{"a":"b\"c"}"#), r#""{\"a\":\"b\\\"c\"}""#);
        assert_eq!(quoted("x\ny"), "\"x\\ny\"");
    }
    #[test]
    fn chat_and_messages_bodies() {
        let m = [
            Message {
                assistant: false,
                text: "hi",
            },
            Message {
                assistant: false,
                text: "again",
            },
            Message {
                assistant: true,
                text: "",
            },
        ];
        let chat = body(
            &target("chat", "http://127.0.0.1:9/v1"),
            "SYS",
            &m,
            Some("max"),
        );
        assert_eq!(
            chat["messages"][0],
            json!({"role":"system","content":"SYS"})
        );
        assert_eq!(
            chat["messages"][1],
            json!({"role":"user","content":"hi\n\nagain"})
        );
        assert_eq!(
            chat["messages"][2],
            json!({"role":"assistant","content":"(empty)"})
        );
        assert_eq!(chat["reasoning_effort"], "high");
        assert!(chat.get("max_tokens").is_none());
        let t = target("messages", "http://127.0.0.1:9");
        assert_eq!(t.endpoint.url, "http://127.0.0.1:9/v1/messages");
        assert!(t.endpoint.bearer && !t.endpoint.cache);
        let msg = body(&t, "SYS", &m[2..], Some("low"));
        assert_eq!(msg["messages"][0]["role"], "user");
        assert_eq!(msg["system"], "SYS");
        assert_eq!(msg["thinking"]["budget_tokens"], 2048);
        assert_eq!(msg["max_tokens"], 4096 + 2048 + 4096);
        assert_eq!(msg["stop_sequences"], json!(["<result n="]));
    }
}
