# Gateway metadata and settings (M2 slice)

See [example](../gateways.toml), [offline demo](../README.md) and [provider sources and restrictions](harnesses.md#gateway-evidence-matrix). The Fake conversation path never resolves gateway keys. The commands below make no login checks, inference, CLI launch or configuration writes; only [`/connect`](#connect) and the [model catalog](#model-catalogs) write gateway configuration. The CLI prints one JSON object keyed by route, separately from socket actions. A route argument selects only that route; omit to include all configured gateways. Unknown selection or invalid configuration fails; individual probe failures are data, not an unsuccessful command exit.

- `koyori routes [route]`: offline declarations, manual models, timeouts and compatibility. Does not execute helpers.
- `koyori doctor [route]`: uncached GET for each enabled list and health endpoint. `disabled` does not mean unhealthy. Check `http` for evidence of a response, not service readiness. Even a valid catalog can be public: `auth=unknown`, never inferred accepted. A keyed 401/403 reports rejection on that request, not its cause. Health checks report HTTP status, not backend readiness. Disabled or failed discovery does not remove manual models.
- `koyori models [route]`: list only. A fresh cache hit returns `cache=fresh` instead of a new network verdict. Successful discovery saves sanitized model metadata for 900 seconds in `$XDG_CACHE_HOME/koyori/catalogs` (fallback `~/.cache`); a transient transport, timeout or HTTP server failure can return `stale`. Cache identity includes route, base, catalog path, declarations and key **reference**, not secret bytes. Remove the private cache on account rotation. No cache of negative results or health. No automatic pagination; the first `data` array of objects with `id` and optional `context_length` is supported. Explicit entries replace discovered entries by exact ID; null means unknown.

## Trusted TOML

Use `[gateways.NAME]` in normal config, `conf.d/*.toml`, `connections.toml` (written by `/connect` and the model catalog), override or absolute `KOYORI_CONFIG`. A later definition replaces the **entire** route to prevent carrying credentials onto another host. Never use untrusted config. Use HTTPS or HTTP with literal `127.0.0.1` or `[::1]`. Bases have no trailing slash, userinfo, query or fragment. Use only public path segments, no encoded data or secrets. Except for OpenRouter, declare `list_path = "models"` and/or `health_path = "health"` only if the deployment provides those GETs, relative to `base`; `/connect` writes `list_path = "v1/models"` for every provider but OpenRouter. Both receive the configured key; use only trusted endpoints. `probe_ms` defaults to 10000 per GET (1–120000). Nix pins curl and CA bundle. Curl receives headers via stdin, no ambient environment, proxy, rc, redirects or URL globbing; 8 MiB body cap. Uses normal TLS and DNS, no IP pinning for HTTPS.

`key` is optional except for OpenRouter. Exactly one source per key:

```toml
key = { env = "MY_GATEWAY_KEY" }
# alternatively: key = { file = "/absolute/private/key" }
# alternatively: key = { argv = ["/absolute/trusted/helper", "gateway-id"] }
```

Never put secret values in config, arguments, URL paths, model names or CLI inputs. Use an owner-only regular file (no final symlink or hard links). `/connect` stores keys through the engine's `save_key`, which takes a trusted private state subdirectory (`$XDG_STATE_HOME/koyori/keys`), route name and masked input. It creates a new 0600 file, syncs and renames. Trust ancestor directories. Helpers are arbitrary authorized code, not sandboxed; use absolute paths, empty environment, cwd `/`, no shell expansion, closed input, discarded stderr, five-second deadline. Return one printable ASCII token of up to 4096 bytes plus optional line ending. No raw responses, helper output, key source, URL or resolved launch settings in reports. Reject model IDs containing the current key. This does not isolate hostile same-UID processes, prevent dumps or detect transformed secrets.

## Trusted Claude turns

For example, declare a public model ID and a key reference in trusted Koyori configuration:

```toml
[gateways.lab]
kind = "messages"
base = "http://127.0.0.1:8080"
key = { env = "LAB_GATEWAY_KEY" }
models = { claude-sonnet-4-6 = {} }
```

`koyori --route lab --model claude-sonnet-4-6` selects the initial thread; it runs through Claude Code, and the first send asks to trust the folder unless it is already trusted or `--trust-workspace` is given. Or open the model menu while idle (Ctrl-X m, `/model` or `:harness`). It lists Claude Code's CLI login with the aliases `sonnet`, `opus`, `haiku` and `opusplan`, each declared model of a Claude-compatible route as `NAME / MODEL` followed by **All NAME models…** ([catalog](#model-catalogs)), Codex and Antigravity when found, Fake and Connect…; type to filter (a valid model ID that is not listed adds **Use ID**), ↑/↓ and Enter choose, Esc cancels. The prompt box shows the selection. Routes with unsupported settings are not listed. Choosing a listed model fetches no catalog and makes no login check, key lookup or submission. Send explicitly. The thread keeps its route and model across restarts; a route that is gone falls back to the CLI login. New threads inherit the current route. The last native session pins executable, route, kind, base, model and key reference: picking another route for a thread that already has a Claude session continues in a new thread, and a mismatch fails on send. Start a new thread for changes, including account changes behind an unchanged key reference (not detectable).

Only keyed Messages, Bifrost and OpenRouter declarations without required deadlines. Use exact model IDs, not aliases: an init mismatch aborts the turn, potentially **after** CLI transmission. Claude receives Bearer auth, not the metadata probe's x-api-key. Its private home under Koyori state (claude/identity) retains native history; user/project/local settings sources are disabled. Login mode remains separate. No edits to existing CLI files. Treat the CLI, managed policy, tools, subprocesses, workspace and gateway as trusted: child processes may inherit the selected token. This is not an OS sandbox or egress restriction. Literal token echoes in a single JSON string are rejected; fragmented or transformed secrets and vendor logs are not covered. Key helpers can stall sending for their timeout.

## /connect

`/connect` (Ctrl-X c, or Connect… in `/model`) lists the harness CLIs ([installs](harnesses.md#discovery-and-installs-current)) and API providers, which [Direct](harnesses.md#direct-koyoris-own-agent) reaches over HTTP and Claude Code as gateway routes. Choosing a provider opens a form, one required field per step: Enter goes on, Shift-Tab or ↑ goes back, Ctrl-U clears the field and Esc cancels. Secrets show as dots.

| Provider | Route name, kind | Base | Fields |
|---|---|---|---|
| OpenRouter | `openrouter`, `openrouter` | fixed (Claude gets `https://openrouter.ai/api`) | API key; model ID, default `anthropic/claude-sonnet-4.5` |
| Bifrost | `bifrost`, `bifrost` | your gateway: origin plus any path prefix | gateway URL; virtual key; model ID, default `anthropic/claude-sonnet-4-5` |
| DeepSeek | `deepseek`, `messages` | `https://api.deepseek.com/anthropic` | API key; model ID |
| Moonshot (Kimi) | `moonshot`, `messages` | `https://api.moonshot.ai/anthropic` | API key; model ID |
| Z.ai (GLM) | `zai`, `messages` | `https://api.z.ai/api/anthropic` | API key; model ID |
| Other Anthropic-compatible endpoint | yours (default `custom`; letters, digits, `.`, `_`, `-`), `messages` | yours: `https://…` or `http://127.0.0.1:PORT` | name; base URL; API key; model ID |

On the last Enter koyori validates the new route as a config layer (an error keeps the form filled), then:

1. Saves the key with `save_key` to `$XDG_STATE_HOME/koyori/keys/NAME`: a new 0600 file in a 0700 directory, synced and renamed over any earlier key.
2. Writes `$XDG_CONFIG_HOME/koyori/connections.toml` through a temporary file and rename. It keeps other routes, replaces a route of the same name and never contains the key itself:

   ```toml
   # Written by koyori /connect. Keys live in /home/me/.local/state/koyori/keys, not here.
   [gateways.deepseek]
   base = "https://api.deepseek.com/anthropic"
   kind = "messages"
   list_path = "v1/models"

   [gateways.deepseek.key]
   file = "/home/me/.local/state/koyori/keys/deepseek"

   [gateways.deepseek.models.deepseek-chat]
   ```

3. On a Direct thread, switches it to the new route's model (`ROUTE/MODEL`, from the next turn). Otherwise, if Claude Code is installed, switches the current thread to the new route, or continues in a new thread when its Claude session is pinned to another one. The menu marks a provider `connected` when a route of its name exists in any layer.

Load order is `config.toml`, sorted `conf.d/*.toml`, `connections.toml`, `agents.toml` (written by the Agents screen), `override.toml`, then `$KOYORI_CONFIG`. A later definition replaces the whole route, so a same-named route in `override.toml` or `KOYORI_CONFIG` wins over `/connect`, which wins over `config.toml` and `conf.d`. Each save declares the one model typed in the form and replaces the route, models added in the catalog included; connect again to rotate the key. Declare more models in the [catalog](#model-catalogs), or restate the whole route in a higher layer.

To remove a connection, delete its `[gateways.NAME]` tables from `connections.toml` (or the whole file) and delete `$XDG_STATE_HOME/koyori/keys/NAME`. The next config poll drops it from `/model`; a thread still using it fails on its next send until you pick another route.

Saving fetches and probes nothing: no catalog, health or login check, and the model ID is not checked. Use `koyori doctor NAME` or `koyori models NAME` to probe explicitly, or open the catalog. OpenRouter's catalog path is fixed; the other routes saved here list `BASE/v1/models`, which the provider may not offer. The key file is plaintext with owner-only permissions; processes running as your user can read it.

## Model catalogs

**All NAME models…** in `/model`, or in an agent's model picker on the Agents screen, opens the route's catalog (`src/catalog.rs`). A worker thread runs the same metadata GET as `koyori models NAME`, through the 15-minute cache in `$XDG_CACHE_HOME/koyori/catalogs`; when the gateway cannot be reached a stale copy is shown and marked. The menu lists **Declared** and **Available** models with their context size; a route without a model list shows only its declared models.

- Enter on a model declares it in `connections.toml` if it is not declared yet, then switches the thread, or the agent, to it.
- Ctrl-D removes a declared model, here or on a `NAME / MODEL` row of `/model`. One model must remain.
- Typing an ID that is not listed adds **Use ID**, which declares it and switches.

Only routes in `connections.toml` change this way; for a route defined elsewhere koyori names the `[gateways.NAME]` table to edit by hand. The file is rewritten through a temporary file and rename, validated first, keeping its leading comment lines. The catalog GET sends the route's key to its `list_path`, like `koyori models`. Model IDs that Antigravity reports for its sessions are remembered separately, per harness, in `$XDG_CACHE_HOME/koyori/models-agy.json`, for the `/model` list; they are not gateway models.

## Direct over HTTP

Added 2026-12-16. [Direct](harnesses.md#direct-koyoris-own-agent), koyori's own agent, sends completions to routes itself, as `ROUTE/MODEL`: `openrouter` routes to OpenAI chat completions at `https://openrouter.ai/api/v1/chat/completions`, `bifrost` routes to Anthropic Messages at `BASE/anthropic/v1/messages`, `messages` routes to `BASE/v1/messages` and `chat` routes to `BASE/chat/completions`; `responses` routes are not supported. Gateways get the key as `Authorization: Bearer`, as Claude Code sends it; Anthropic's own API (`https://api.anthropic.com`) gets `x-api-key`. A declared model's `context` bounds how much of the conversation is sent and its `output` the reply's `max_tokens` over Anthropic Messages; `timeout_ms` and `idle_ms` bound the request. Requests go through the same pinned curl as metadata, with the key and the body on its stdin, streamed. Provider keys in koyori's environment (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, `DEEPSEEK_API_KEY`, `GROQ_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `GEMINI_API_KEY`, `MOONSHOT_API_KEY`) work as routes named after the provider, unless a route of that name exists; `/model` lists their catalogs too, which sends the key to the provider's model list.

## Compatibility: candidate settings except for the Claude path above

| kind | Codex | Claude Code | OpenCode | agy |
|---|---|---|---|---|
| `responses` | exact base | no | no | no |
| `messages` | no | keyed exact base | no | no |
| `chat` | no | no | exact base | no |
| `bifrost` (prefix G) | G/openai/v1 | keyed G/anthropic | G/openai | no |
| `openrouter` (fixed) | https://openrouter.ai/api/v1 | https://openrouter.ai/api | native openrouter | no |

OpenRouter catalog is fixed at `/api/v1/models`. Metadata uses Bearer except custom Messages (`x-api-key`, Anthropic version 2023-06-01). `Route::settings` returns sensitive per-child deltas: Codex TOML `-c` Responses with env_key when keyed, Claude `--model` and Bearer token with empty API key, or OpenCode `OPENCODE_CONFIG_CONTENT` and separate provider env key. Never log the map. Start from a clean environment; do not overlay on login credentials. Keyless settings omit credentials but cannot prove no implicit login. Only OpenCode proposals map explicit `timeout_ms` / `idle_ms` to `timeout` / `chunkTimeout`; other pairs with required deadlines are rejected. The vix1 fixture preserves the long prefill budget and text/image capabilities; not proof of first-header or idle behavior.

All OpenCode launches remain blocked. No cost reporting, live provider or TLS interoperability evidence; `/connect` saves what you type without testing it.
