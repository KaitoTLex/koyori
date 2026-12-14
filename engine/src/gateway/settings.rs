use super::*;
use Kind::*;
/// Sensitive, deliberately neither Debug nor Serialize. Not launch permission.
#[derive(Default)]
pub struct Settings {
    pub args: Vec<String>,
    pub env: BTreeMap<&'static str, String>,
}
impl Route {
    pub fn compatibility(&self, h: &str) -> &'static str {
        match (h, self.kind) {
            ("opencode", Chat | Bifrost | OpenRouter) => "candidate-listener-blocked",
            ("codex", Responses | Bifrost | OpenRouter)
                if self.timeout_ms.is_none() && self.idle_ms.is_none() =>
            {
                "candidate"
            }
            ("claude", Messages | Bifrost | OpenRouter)
                if self.key.is_some() && self.timeout_ms.is_none() && self.idle_ms.is_none() =>
            {
                "candidate"
            }
            _ => "unsupported",
        }
    }
    pub fn settings(&self, name: &str, h: &str, id: &str) -> Result<Settings> {
        self.validate(name)?;
        ensure!(
            self.compatibility(h) != "unsupported" && identifier(id),
            "unsupported gateway selection"
        );
        let base = self.base.as_deref().unwrap_or("https://openrouter.ai/api");
        let mut out = Settings::default();
        let mut key_name = "KOYORI_GATEWAY_KEY";
        match h {
            "codex" => {
                let url = match self.kind {
                    Bifrost => format!("{base}/openai/v1"),
                    OpenRouter => {
                        key_name = "OPENROUTER_API_KEY";
                        format!("{base}/v1")
                    }
                    _ => base.into(),
                };
                let auth = if self.key.is_some() {
                    format!(",env_key=\"{key_name}\"")
                } else {
                    String::new()
                };
                for opt in [
                    "model_provider=\"koyori_gw\"".into(),
                    format!("model=\"{id}\""),
                    format!(
                        "model_providers.koyori_gw={{name=\"Koyori\",base_url=\"{url}\",wire_api=\"responses\",requires_openai_auth=false{auth}}}"
                    ),
                ] {
                    out.args.extend(["-c".into(), opt]);
                }
            }
            "claude" => {
                key_name = "ANTHROPIC_AUTH_TOKEN";
                out.env.insert("ANTHROPIC_API_KEY", String::new());
                out.env.insert(
                    "ANTHROPIC_BASE_URL",
                    if self.kind == Bifrost {
                        format!("{base}/anthropic")
                    } else {
                        base.into()
                    },
                );
                out.args = vec!["--model".into(), id.into()];
            }
            "opencode" => {
                let mut options = json!({});
                if let Some(t) = self.timeout_ms {
                    options["timeout"] = json!(t)
                }
                if let Some(t) = self.idle_ms {
                    options["chunkTimeout"] = json!(t)
                }
                let (provider, config) = if self.kind == OpenRouter {
                    key_name = "OPENROUTER_API_KEY";
                    ("openrouter", json!({"options":options}))
                } else {
                    options["baseURL"] = json!(if self.kind == Bifrost {
                        format!("{base}/openai")
                    } else {
                        base.into()
                    });
                    let mut models = self
                        .models
                        .iter()
                        .map(|(k, m)| (k.clone(), m.opencode(k)))
                        .collect::<BTreeMap<_, _>>();
                    models
                        .entry(id.into())
                        .or_insert_with(|| json!({"name":id}));
                    let mut cfg = json!({"npm":"@ai-sdk/openai-compatible","name":name,"options":options,"models":models});
                    if self.key.is_some() {
                        cfg["env"] = json!([key_name]);
                    }
                    (name, cfg)
                };
                let selected = format!("{provider}/{id}");
                out.env.insert(
                    "OPENCODE_CONFIG_CONTENT",
                    json!({"model":selected,"small_model":selected,"provider":{(provider):config}})
                        .to_string(),
                );
            }
            _ => unreachable!(),
        }
        if let Some(source) = &self.key {
            out.env.insert(key_name, source.resolve()?.expose().into());
        }
        Ok(out)
    }
}
impl Model {
    fn opencode(&self, id: &str) -> Value {
        let mut v = json!({"name":id});
        if let (Some(c), Some(o)) = (self.context, self.output) {
            v["limit"] = json!({"context":c,"output":o})
        }
        if let Some(t) = self.tools {
            v["tool_call"] = json!(t)
        }
        if let Some(r) = self.reasoning {
            v["reasoning"] = json!(r)
        }
        if let Some(i) = self.images {
            v["attachment"] = json!(i);
            let mut input = vec!["text"];
            if i {
                input.push("image")
            };
            v["modalities"] = json!({"input":input,"output":["text"]})
        }
        v
    }
}
