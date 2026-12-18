//! Gateway metadata, launch settings and Direct's endpoints. No harness,
//! terminal or inference transport.
mod cache;
mod direct;
mod probe;
mod secret;
mod settings;
use anyhow::{Result, ensure};
pub use direct::{Endpoint, Wire};
pub use secret::{Secret, Source, save_key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use settings::Settings;
use std::collections::BTreeMap;
#[derive(Deserialize, Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Chat,
    Responses,
    Messages,
    Bifrost,
    OpenRouter,
}
#[derive(Default, Deserialize, Serialize, Debug, PartialEq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub context: Option<u32>,
    pub output: Option<u32>,
    pub tools: Option<bool>,
    pub reasoning: Option<bool>,
    pub images: Option<bool>,
}
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Route {
    kind: Kind,
    base: Option<String>,
    key: Option<Source>,
    timeout_ms: Option<u32>,
    idle_ms: Option<u32>,
    probe_ms: Option<u32>,
    list_path: Option<String>,
    health_path: Option<String>,
    #[serde(default)]
    models: BTreeMap<String, Model>,
}
impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Route(redacted)")
    }
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/:+".contains(&b))
}
/// A model ID: an identifier, or OpenRouter's `~vendor/model-latest` aliases.
pub fn model_id(s: &str) -> bool {
    identifier(s.strip_prefix('~').unwrap_or(s))
}
fn path_ok(s: &str) -> bool {
    s.split('/').all(|p| {
        !matches!(p, "" | "." | "..")
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-~".contains(&b))
    })
}
fn valid_base(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    let authority = match rest.split_once('/') {
        Some((a, p)) if path_ok(p) => a,
        None => rest,
        _ => return false,
    };
    let host = match authority.rsplit_once(':') {
        Some((h, p))
            if p.parse::<u16>().is_ok_and(|x| x > 0) && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            h
        }
        _ => authority,
    };
    if !matches!(scheme, "https" | "http")
        || scheme == "http" && !matches!(host, "127.0.0.1" | "[::1]")
    {
        return false;
    }
    host == "[::1]"
        || host.split('.').all(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
impl Route {
    pub fn declared_models(&self) -> impl Iterator<Item = &String> {
        self.models.keys()
    }
    /// Public launch identity and key reference only. Never resolve a secret here.
    pub fn identity(&self, name: &str, model: &str) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (name, model, self.kind as u8, &self.base, &self.key).hash(&mut hash);
        format!("{value:016x}", value = hash.finish())
    }
    pub fn validate(&self, name: &str) -> Result<()> {
        ensure!(
            (1..=120000).contains(&self.probe_ms.unwrap_or(10000)),
            "invalid probe deadline"
        );
        ensure!(
            [&self.list_path, &self.health_path]
                .into_iter()
                .flatten()
                .all(|path| self.kind != Kind::OpenRouter && path_ok(path)),
            "invalid probe path"
        );
        ensure!(
            self.key.as_ref().is_none_or(Source::valid)
                && (self.kind != Kind::OpenRouter || self.key.is_some()),
            "invalid or missing key reference"
        );
        ensure!(
            self.timeout_ms != Some(0)
                && self.idle_ms != Some(0)
                && self.idle_ms.unwrap_or(0) <= self.timeout_ms.unwrap_or(u32::MAX),
            "invalid timeouts"
        );
        ensure!(
            identifier(name) && !name.contains(['/', ':', '+']) && name != "login",
            "invalid route name"
        );
        ensure!(
            match self.kind {
                Kind::OpenRouter => self.base.is_none(),
                _ => self.base.as_deref().is_some_and(valid_base),
            },
            "invalid gateway base"
        );
        for (id, m) in &self.models {
            ensure!(
                model_id(id)
                    && m.context != Some(0)
                    && m.output != Some(0)
                    && !matches!((m.context,m.output),(Some(c),Some(o)) if c<o),
                "invalid model"
            )
        }
        Ok(())
    }
    pub fn summary(&self) -> Value {
        let compatibility = ["codex", "claude", "opencode", "agy"]
            .map(|h| (h, self.compatibility(h)))
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        json!({"kind":self.kind,"models":self.models,"compatibility":compatibility,"timeout_ms":self.timeout_ms,"idle_ms":self.idle_ms,"keyed":self.key.is_some()})
    }
}
