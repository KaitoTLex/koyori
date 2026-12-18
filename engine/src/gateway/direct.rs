//! Where koyori's own agent (Direct) sends a route's completions. The key is
//! resolved here and handed over only inside `Endpoint`, which is neither
//! Debug nor Serialize.
use super::*;
use Kind::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    /// OpenAI-compatible chat completions.
    Chat,
    /// Anthropic Messages.
    Messages,
}
pub struct Endpoint {
    pub url: String,
    pub wire: Wire,
    pub key: Option<Secret>,
    /// `Authorization: Bearer` (gateways, as Claude Code sends their token),
    /// else Anthropic's `x-api-key`.
    pub bearer: bool,
    pub timeout_ms: Option<u32>,
    pub idle_ms: Option<u32>,
    /// What the route declares for the model, if anything.
    pub context: Option<u32>,
    pub output: Option<u32>,
    /// Anthropic's own API: mark the prompt cacheable.
    pub cache: bool,
}
impl Route {
    /// The API this route speaks to Direct; None for Responses-only routes.
    pub fn wire(&self) -> Option<Wire> {
        match self.kind {
            Chat | OpenRouter => Some(Wire::Chat),
            Messages | Bifrost => Some(Wire::Messages),
            Responses => None,
        }
    }
    pub fn endpoint(&self, name: &str, model: &str) -> Result<Endpoint> {
        self.validate(name)?;
        ensure!(model_id(model), "invalid model ID");
        let wire = self.wire().ok_or_else(|| {
            anyhow::anyhow!("route {name} speaks the Responses API, which Direct doesn't")
        })?;
        let base = self.base.as_deref().unwrap_or("https://openrouter.ai/api");
        let url = match self.kind {
            OpenRouter => format!("{base}/v1/chat/completions"),
            Bifrost => format!("{base}/anthropic/v1/messages"),
            Messages => format!("{base}/v1/messages"),
            _ => format!("{base}/chat/completions"),
        };
        let anthropic = url.starts_with("https://api.anthropic.com/");
        let key = match &self.key {
            Some(source) => Some(
                source
                    .resolve()
                    .map_err(|_| anyhow::anyhow!("the key for {name} is unavailable"))?,
            ),
            None => None,
        };
        let declared = self.models.get(model);
        Ok(Endpoint {
            url,
            wire,
            key,
            bearer: !anthropic,
            timeout_ms: self.timeout_ms,
            idle_ms: self.idle_ms,
            context: declared.and_then(|m| m.context),
            output: declared.and_then(|m| m.output),
            cache: anthropic,
        })
    }
}
