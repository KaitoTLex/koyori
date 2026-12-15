# Harnesses: M0 evidence and adapter decisions

**Now:** koyori drives Claude Code (stream-json), Codex (`codex app-server`, see [its adapter](#koyori-codex-adapter-implemented)) and Antigravity (ACP, see [the adapter](#koyori-adapter-implemented)). OpenCode is detected and can be installed, but has no adapter. How each adapter handles manual turns, skipped prompts, the Plan lane and koyori's MCP server is in [run modes](#run-modes-per-harness-current). **No harness qualifies for strict Docs mode yet.** The rest of this page is the dated M0 research; later additions are marked.

2026-12-14 UTC | `docs/brief.md`, especially lines 136–253, 289–300, 395–449 and 735–740. M0 research. Claude was the only one discoverable here by the default search. There is also an OpenCode store build, but its ACP implementation starts a listener. Do not silently select it.

## Discovery and installs (current)

For each known CLI koyori takes the first executable regular file among: the configured path (Claude only: `[claude] path`, which replaces the search), `~/.local/bin/NAME`, the vendor's usual directory (`~/.claude/local` for Claude, `~/.npm-global/bin` for Codex and DeepSeek Harness, `~/.opencode/bin` for OpenCode), then each absolute `PATH` entry. `koyori harness` (or `koyori harness list`) prints every known CLI with the path found and its symlink target, marked `ready` or "found (koyori has no adapter for it yet)", or the install command to use. It reads metadata only and executes nothing. Without `--harness`, `KOYORI_HARNESS` or config `harness`, koyori starts the first ready agent of the [roster](decisions.md#agents-roster-and-boot-order-2026-12-14); without `[[agents]]` the roster is the installed CLIs in the order Claude Code, Codex, Antigravity, DeepSeek Harness, so koyori starts Claude Code if found, else Codex, else Antigravity, else DeepSeek Harness (the fallback, decided 2026-12-14), else Fake. A reopened thread keeps its saved harness, model and route unless `--harness`, `KOYORI_HARNESS` or `--route` is given. OpenCode is detected only: the model menu lists it as "Found, not supported yet".

Installs run only when asked and after confirmation: `koyori harness install NAME` prints the vendor's command and asks `[y/N]` (`--yes` skips the question), and `/connect` asks `y`/`n` and then hands the installer the terminal. koyori runs the command with `sh -c`, searches again and reports the path and how to sign in, or asks for a new shell. A CLI that is already found is never reinstalled; `koyori harness install` names its path and reports a Nix-store copy as Nix-managed. The vendor script decides what it downloads and where it installs; koyori does not yet verify the destination or version, or refuse an install that cannot stay user-local (the M0 requirement below).

| CLI | Command koyori runs | Sign in |
|---|---|---|
| `claude` | `curl -fsSL https://claude.ai/install.sh \| bash`[52] | run `claude` once |
| `agy` | `curl -fsSL https://antigravity.google/cli/install.sh \| bash`[36] | `agy login` |
| `codex` | `npm install --global --prefix "$HOME/.local" @openai/codex`[43] | `codex login` |
| `dsh` | `npm install --global --prefix "$HOME/.local" @deepseek-ai/dsh` | `DEEPSEEK_API_KEY`, or a key saved once with `dsh web` |
| `opencode` | `curl -fsSL https://opencode.ai/install \| bash`[53] | `opencode auth login` |

OpenCode's script installs to `$OPENCODE_INSTALL_DIR`, `$XDG_BIN_DIR`, `~/bin` or `~/.opencode/bin`, in that order;[53] koyori finds `~/bin` only through `PATH`. The vendor's Codex command is `npm install -g @openai/codex`; koyori adds `--prefix "$HOME/.local"` because a global npm prefix is read-only on NixOS, so the CLI lands in `~/.local/bin`, the first place discovery looks.

## Run modes per harness (current)

Added 2026-12-14; code in `src/wire.rs` (Claude Code), `src/wire/codex.rs` and `src/wire/acp.rs`. Each turn of these four starts by recording a route line, `claude|codex|agy|dsh · MODEL · MODE`, where MODE is `manual`, `skip permissions` or `plan`, followed by ` · LEVEL effort` when the thread has an effort set (one of `low`, `medium`, `high`, `xhigh`, `max`).

| | Claude Code | Codex | Antigravity | DeepSeek Harness |
|---|---|---|---|---|
| Manual (default) | `--permission-mode manual --permission-prompts host --permission-prompt-tool stdio`; the init frame must report `manual` or `default` | `approvalPolicy: "on-request"`, `approvalsReviewer: "user"`, `sandbox: "read-only"`, checked in the thread reply | `agy acp --disable-telemetry`; the agent asks through `session/request_permission` | `dsh --profile acp`; the agent asks through `session/request_permission` |
| Skip prompts | `--permission-mode bypassPermissions`; koyori accepts that mode from the CLI only on a turn that asked for it | `approvalPolicy: "never"`, `sandbox: "danger-full-access"` | adds `--dangerously-skip-permissions` | no bypass mode in the ACP server: koyori answers each request the gates allow with its allow-once option at once and records `Allowed once ID · skipping prompts` |
| Plan lane | manual; every request except Read, Glob and Grep is declined at once, questions excepted | manual; file change and command requests are declined at once | manual; edit, delete, move and execute requests, and any without an allow-once option, are declined at once | as Antigravity |
| Questions (2026-12-15) | `can_use_tool` for `AskUserQuestion`, in every mode; answered with allow and `updatedInput` = the input plus `answers` | `item/tool/requestUserInput`, offered outside Codex's Plan mode by `features.default_mode_request_user_input` in the thread config | none over ACP | none over ACP |
| koyori MCP server (DeepSeek Harness: as Antigravity, on `session/new` and `session/resume`) | `--mcp-config FILE` with FILE `$XDG_RUNTIME_DIR/koyori/mcp-THREAD.json` (0600, created afresh each turn, no symlink), `--allowedTools` for the five `mcp__koyori__…` tools, `MCP_TOOL_TIMEOUT=3600000`; `--strict-mcp-config` is always set | `config.mcp_servers.koyori` in the `thread/start` or `thread/resume` settings, sent over stdin: `args: ["mcp"]`, `env`, `env_vars` (KOYORI_SESSION, the XDG directories, NIX_LD, NIX_LD_LIBRARY_PATH), `tool_timeout_sec: 3600`, `default_tools_approval_mode: "approve"` | `mcpServers: [{name: "koyori", command, args: ["mcp"], env: [{name, value}, …]}]` in `session/new` and `session/load` |
| Model | `--model ID` on the CLI login; a gateway route sets its own | `model` in the thread settings | `session/set_model` when the session's `availableModels` lists the ID, else a note in the answer and the default |

**Skipping prompts.** A thread's `/permissions` choice wins; else its agent's own `dangerously_skip_permissions`; else the global setting, which `--dangerously-skip-permissions` turns on for one run. Config changes apply from the next turn. A subagent's setting is fixed when it is dispatched: it skips only if its agent and its parent both do, also after a fallback to another agent. The prompt shows "⚠ no prompts", the right pane "⚠ skipping permission prompts".

**Plan lane.** The prompt goes out behind a fixed note, never stored as the user's words: `[koyori plan mode] Investigate as needed, then reply with a concise numbered plan. Do not edit files or run commands that change anything: such requests are declined automatically.` Each automatic refusal adds `Declined in plan mode · REQUEST` to the transcript. Plan never uses the bypass modes above, even when the thread skips prompts. It declines only what a CLI asks about: Claude allow rules and hooks, commands that fit Codex's read-only sandbox and whatever Antigravity runs without asking still run. Plan is not containment.

**Questions.** Added 2026-12-15; code in `src/question.rs`, the card in `src/review.rs` and `src/ui.rs`. A question is a request on the thread's queue like an approval, so the turn waits, the thread shows ⚠ and the inbox lists it, but it is never allowed, skipped or declined on the user's behalf: not in the Plan lane, not when prompts are skipped and not by DeepSeek Harness's automatic answers. The [question card](keys.md#question-card) shows one question at a time with the agent's text cleaned of controls and of bidi and zero-width marks; its answers live on the request, so closing the card keeps them. Sending needs every question answered and a `y` on the list of answers.

- Claude Code sends AskUserQuestion as `control_request` `can_use_tool` with `tool_name: "AskUserQuestion"` and the input `{questions: [{question, header, options: [{label, description}], multiSelect}]}`, also under `bypassPermissions` (Claude Code 2.1.332 marks the request `requires_user_interaction`; checked against the real CLI on 2026-12-15). koyori answers `{behavior: "allow", updatedInput}`, the input plus `answers` that map each question's text to the picked label, several joined with `", "`, or the typed answer, as the Agent SDK documents; declining answers `{behavior: "deny", message: "The user declined to answer."}`. Input koyori can't read (no questions, an empty question or label, a repeated question, more than 8 questions or 12 options) stays an ordinary approval, which can only be declined.
- Codex sends `item/tool/requestUserInput` with `{threadId, turnId, itemId, questions: [{id, header, question, isOther, isSecret, options: [{label, description}] | null}], isBlocking}`. Codex registers the tool for its Plan collaboration mode only, unless the `default_mode_request_user_input` feature is on, so koyori sets `features.default_mode_request_user_input: true` in every thread's `config` (a dotted key, leaving the user's other features alone). koyori answers `{answers: {ID: {answers: [...]}}}` as Codex's own client does: the picked label, or for a typed answer `"None of the above"` (when the question had options) and `"user_note: TEXT"`; declining answers `{answers: {}}`, which Codex also makes of an error. Questions koyori can't show get JSON-RPC error -32602. A secret question's answer shows as dots and is left out of the transcript. Verified only against a fake app-server.

**Subagents.** The first turn of a subagent thread starts with `[koyori subagent of thread #N] Work on the task below by yourself, then finish with a short report: what you did, what you found, and anything left open.` Later turns in that thread go out as typed. Claude's own Task and Agent tool calls (up to 64 per turn) are listed in the right pane, read-only.

**Telemetry.** Each finished turn records a `stats` event: the model, input, output and cached tokens, the context in use and the model's window, the cost where Claude reports `total_cost_usd`, and tok/s (Claude's `duration_api_ms`, else estimated from streamed text at about 4 bytes per token). Codex reports cumulative thread usage; koyori keeps this turn's share. Antigravity reports no tokens. The right pane and the per-turn footer show these numbers.

### Tool lines

Adapters write their activity into the turn's answer as marker lines. The transcript draws them as rows (`⋯` running, `✓` done, `✗` failed or declined); pasted subagent results and the `result` control action leave them out.

| | Claude Code | Codex | Antigravity and DeepSeek Harness |
|---|---|---|---|
| Call: `Tool NAME [TARGET] ID` | NAME is the tool; TARGET the `file_path` of Edit, Write, Read and MultiEdit, the Bash `command` or a Task/Agent description, at most 96 characters | NAME is `Run`, `Edit`, `Call` or `Search`; TARGET the command, the first changed path (`+N` for more), `server.tool` or the query, at most 150 characters | the agent's title, after a verb for its kind (`Read`, `Edit`, `Delete`, `Move`, `Search`, `Run`, `Think`, `Fetch`, else `Call`) unless the title starts with a capital (2026-12-14), then the ID |
| End: `Tool ID WORD` | `done`, `failed` | `done`, `declined`, `failed` | `done`, `failed` |
| Reasoning: `∴ LINE` (2026-12-14) | `thinking_delta` stream events, and a message's `thinking` block for what they did not carry | a completed `reasoning` item: its `summary`, else its `content`, `**` removed | `agent_thought_chunk` text |

Reasoning lines are written as whole lines once they complete, each turn's after a blank line, and always before the text or tool line that follows, so the order holds; empty lines are dropped and each line is cut at 4000 characters. The transcript draws a run of them as one block: a dotted plum `┊`, a light-pink `◇` on its first row and lavender italics.

Other marker lines: the route line, `Approval ID · LABEL · :review`, `Allowed once ID`, `Declined ID`, `Declined in plan mode · REQUEST`, `Question ID · HEADER: QUESTION · :review` and `Answered ID · HEADER: ANSWER · …` (2026-12-15), the usage line `N in / M out` (Claude Code and Codex) and errors as `HARNESS: message`.

### koyori's MCP server

`koyori mcp` (`src/mcp.rs`) is a stdio MCP server: JSON-RPC 2.0, one object per line of at most 1 MiB, protocol versions 2025-06-18, 2025-03-26 and 2024-11-05. koyori attaches it to Claude Code, Codex, Antigravity and DeepSeek Harness turns when `delegate = true` (the default) and the thread's nesting depth is 0 or 1. It takes `KOYORI_MCP_SOCKET`, `KOYORI_MCP_THREAD` (the calling thread) and `KOYORI_MCP_TOKEN` from its environment and exits with status 2 without them. The token never appears in argv: Claude reads it from the private config file, Codex from the thread settings on stdin, Antigravity and DeepSeek Harness from the ACP request. Each tool call becomes one request on the instance's control socket ([agent actions](control.md#agent-actions)), after the same owner and mode checks as `koyori action`.

| Tool | Arguments | Result |
|---|---|---|
| `agents` | none | the roster with each agent's state, `max_subagents` and whether this thread may delegate |
| `delegate` | `tasks`: 1–6 `{task, agent?}`, task at most 8000 characters; `wait`, default true | starts one subagent thread per task. With `wait` it polls every second (every 2 s after a minute) until all finish or 50 minutes pass, sends progress notifications when the client passed a progress token, and returns each answer, at most 12 000 characters each and 48 000 in all. `wait: false` returns the thread IDs at once |
| `check` | `threads`: 1–6 thread IDs | each thread's state and, once finished, its answer |
| `propose_todo` | `title`: one line, at most 256 characters | an acknowledgement |
| `decision` | `choice`, `reason`: at most 1024 characters each | an acknowledgement |

Unknown arguments are errors. A cancelled `delegate` stops waiting, not the subagents. Errors from koyori come back as `isError` results with a readable reason. The server only acknowledges `propose_todo` and `decision`: koyori records the proposal or decision from the tool call in Claude's stream, so it lists them only when the launch sets `KOYORI_MCP_NOTES=1`, which only Claude Code turns do; Codex and Antigravity get `agents`, `delegate` and `check`. `tests/mcp.py` drives the server against a fake control socket; `tests/agents.py` runs it end to end against a running instance.

## Local evidence

M0: NixOS, x86_64. No explicit Koyori path supplied. Check configured executable first, then `~/.local/bin/<name>`, then PATH; show selected and canonical paths. A store search is diagnostic only, not discovery. Results are for this shell, not a claim about every profile, devShell or machine.

| Harness | Location and version | Actual probes and NixOS conclusion |
|---|---|---|
| `claude` | `/home/runner/.local/bin/claude` -> `/home/runner/.local/share/claude/versions/2.1.316`; `2.1.316 (Claude Code)` | `--version`, `--help` both exit 0. Print/stream protocol is on root flags, not a server subcommand. Dynamic ELF requests `/lib64/ld-linux-x86-64.so.2`, here resolved to nix-ld 2.0.7. Starts with this compatibility setup; not proof of stock NixOS support. |
| `opencode` | Not in default search; explicit `/nix/store/lf57jbqqckfx7ijmmnw49b93c9zg7b34-opencode-1.19.0/bin/opencode`; `1.19.0` | `--version`, `--help`, `acp --help` all exit 0. Nix bash wrapper disables autoupdate. ACP help includes `--cwd`, `--pure` (no external plugins), `--port`, `--hostname`, `--mdns`, `--cors`. Nix build starts here, upstream download not tested. |
| `codex` | Not found; version unknown | No version/help, `app-server --help`, generator help or local schema possible. NixOS startup unknown. |
| `agy` | Not found; version unknown | No version/help or `acp --help` possible. NixOS startup unknown. |

Later, during adapter work: agy 1.5.30 answered the ACP `initialize` request with protocol version 1 and `agentCapabilities.loadSession: true`. No session, prompt, permission request or inference was run.

Each successful probe ran by absolute path, 15 s limit, stdin closed to input, fresh private scratch HOME/cwd/TMPDIR and XDG roots, empty inherited environment rebuilt with system PATH, system NIX_LD, update/traffic suppression (`DISABLE_AUTOUPDATER`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`, `OPENCODE_DISABLE_AUTOUPDATE`, `OPENCODE_DISABLE_MODELS_FETCH`), isolated user/network namespaces (`unshare -Urn`). No auth/status, credential inspection, sessions, model calls, installs or updates. Public documentation retrieval was separate. No aarch64 or full runtime test. A version string proves startup only.

Doctor should distinguish missing, non-executable, missing interpreter/loader (even when exec reports ENOENT), startup failure and unsupported protocol. Suggest nix-ld or a compatible nixpkgs build; never manage a resolved store executable. Show vendor instructions only when missing: Codex `npm install -g @openai/codex`[43], Claude `curl -fsSL https://claude.ai/install.sh | bash`[52], Antigravity `curl -fsSL https://antigravity.google/cli/install.sh | bash`[36], OpenCode `curl -fsSL https://opencode.ai/install | bash` or `npm i -g opencode-ai@latest`[53]. These are references, not guarantees of a local prefix. Require explicit install, verify destination/version and refuse if installation cannot stay user-local. Never bundle the CLIs. Status: `harness-doctor` covers Claude only (missing, Nix-managed, missing loader); explicit, confirmed installs exist ([above](#discovery-and-installs-current)); destination and version checks do not.

## Capability matrix

**H** = installed help, **D** = documented or upstream source, **C** = conditional on a negotiated feature, policy, model or unverified mapping, **?** = no adequate evidence, **off** = do not expose. M0 had no live handshake. Added later: **K** = what koyori's adapter does (code, not a live run; agy first, Codex and the Claude MCP and subagent entries on 2026-12-14), **V** = observed in agy 1.5.30's `initialize` reply. References in headings and adapter notes apply down each column. Derive UI flags per executable version, session and route, not by brand. A protocol field is not a successful operation.

| Surface | Codex [31][32] | Claude [22][38][40] | agy [9][34] | OpenCode [26][41][45] |
|---|---|---|---|---|
| Transport | D app-server stdio; K `codex app-server`, one process per prompt | H bidirectional stream-json | D ACP stdio; K `agy acp --disable-telemetry`, one process per prompt; V protocol 1 | H ACP; off here pending listener resolution |
| Streaming | D item deltas; K message deltas, tool lines | H partial messages | D updates/diffs; K text chunks, tool-call lines | D ACP updates |
| Approvals | D server requests; K file change and command requests on the review card, accept or decline once | H host target; C bridge | D permission requests; K review card, allow-once/reject-once only | D permission requests |
| Plan mode | C collaboration preset; K not selected, the Plan lane declines instead | H plan | D plan; K not selected, the Plan lane declines instead | C agent/mode |
| Plan updates | D turn plan; K mirrored to the agent plan | C tool events only | K ACP `plan` mirrored to the agent plan; ? whether agy sends it | C only on observed plan |
| Effort | D per-model choices; K `model/list` read for the thread's model, the nearest level sent as the turn's `effort` | H low, medium, high, xhigh, max; K `--effort` when set | D thought_level if offered; K nearest value set with `session/set_config_option`; ? whether agy offers it | C variant selector |
| Model list | D model/list; K listed in the model menu (trusted folders) and read for effort | H model choice; ? CLI enumeration | D account choices; K `availableModels` remembered, `session/set_model` when offered | D config options |
| Resume | D thread/resume; K `excludeTurns`, pinned once a turn stored input | H explicit ID | D load/resume; K `session/load`; V `loadSession` | D load/resume |
| Rewind / fork | off rollback; D fork at turn; K neither | ? headless rewind; H fork | ? rewind; D fork; K neither | ? rewind; D fork |
| Subagents | C child activity; K their approval requests reach the review card | H agents and forwarded text; K Task/Agent calls listed read-only | ? ACP attribution | ? ACP attribution |
| Image input | C supported model; K text only | C SDK input vs CLI wire | D attachments; K text only | D advertises image |
| Read-only | D sandbox candidate; K manual turns run read-only; Docs off | H tool restriction; Docs off | off | off |
| Per-session MCP | C process override; K `mcp_servers.koyori` in the thread settings | H explicit config; K private `--mcp-config` file | C ACP contract; implementation unknown; K `koyori` in `mcpServers` | D session registration; isolate process |
| Endpoint | D Responses; K login only | D Messages | off; Google login only | D provider-specific |
| Interrupt / steer | D both; K kills the turn's processes, queue | C SDK interrupt; queue | D cancel; K kills the turn's processes, queue | D cancel; queue |

Keep native session IDs with binary, cwd, route, model and thread ownership. On route/provider change start a new session with an explicit handoff, not a cross-provider resume. A fork copies context, not files. Use Koyori's hidden Git checkpoints for workspace rewind with conflict checks; don't claim to reverse remote effects. Normalize by thread, turn, item and request ID. Reconcile terminal messages against streamed deltas, deduplicate history replay, surface failures and missing usage as unknown, never zero. No ANSI parsing; a user-selected PTY is manual only, without structured guarantees.

### Login state: future doctor only, all unqueried here

| CLI | Least-data check | Interpretation |
|---|---|---|
| Codex | `codex login status` exit 0, or on an already authorized adapter `account/read` with `refreshToken:false`.[33][31] | Retain only authenticated/required/not-required/unknown. No refresh, token-returning methods or inference. A custom provider need not use OpenAI login. The adapter follows this: each turn calls `account/read` with `refreshToken:false` and keeps only whether an account is required and present. |
| Claude | `claude auth status` JSON, exit 0 logged in, 1 not logged in.[22] | Discard identity, paths and output; inconsistent output or execution error = unknown. Not a gateway verdict. |
| agy | `agy login --status` documented.[35] | No validated machine result here. Do not parse decorated text, trigger interactive login or call ACP authenticate; unknown until validated. The adapter follows this: an ACP error that mentions auth only suggests `agy login`. |
| OpenCode | No validated credential-free Boolean for this build. | Per-provider state unknown. Do not inspect auth files, list secrets or treat an ACP method list, configured model or provider name as authentication. |

## Adapter contracts

### Codex

Once present, check `codex app-server --help` and `codex app-server generate-json-schema --help`, then generate with `codex app-server generate-json-schema --out <private-dir>` under the same isolation. Record binary version and schema digest; diff request/response unions, notifications, enums and experimental gates before enabling. No downloaded schema stands in for a local one.[31]

Use newline-framed JSON-RPC over stdio (Codex omits `jsonrpc`); send `initialize` with client info, await response, notify `initialized`. Start/resume by thread ID, use `turn/start`, `turn/steer` with expected turn ID or `turn/interrupt`; queue if stale. Consume item start/delta/completion, `turn/diff/updated`, `turn/plan/updated`, token usage and `turn/completed`. Use `model/list` with pagination, not a fixed effort enum. Check `collaborationMode/list` before offering experimental plan. Current docs explicitly remove `thread/rollback`; `thread/fork` supports `lastTurnId`.[31]

Handle `item/commandExecution/requestApproval`, `item/fileChange/requestApproval` and `item/permissions/requestApproval` separately. Command/file decisions are not permission grants; return only the requested approved subset for the latter, empty on denial. Keep questions distinct. Prefer once-only decisions. `on-request` plus a sandbox is not interception of every edit; workspace-write can act without asking. For read-only request `sandbox:"read-only"`, `approvalPolicy:"never"` where supported, verify effective profile and prohibit wider turn overrides, network and grants. Never pair `never` with a writable sandbox and call it read-only.[31][32]

Use a dedicated child per session; candidate repeated `-c` TOML overrides `mcp_servers.koyori.command="/absolute/koyori"`, `mcp_servers.koyori.args=["mcp"]`; verify `mcpServerStatus/list` and exposed tools after start/resume. No global `mcp add`. Managed policies may restrict the server. Treat override support on this subcommand as unverified until local help and config resolution agree.[31][32][33]

#### koyori Codex adapter (implemented)

Added 2026-12-14; code in `src/wire/codex.rs`. Each prompt starts `codex app-server` under koyori's turn supervisor (own process group, killed with the turn) in the thread's folder, with a cleared environment rebuilt from HOME, PATH, LANG, NIX_LD*, XDG_*, TMPDIR and KOYORI_SESSION, plus `CODEX_HOME` when set, so Codex uses the user's own login. Newline-framed JSON-RPC 2.0 without the `jsonrpc` member (`"2.0"` is tolerated):

1. `initialize` with `clientInfo` (`koyori` and its version) and `capabilities` `{experimentalApi: false, optOutNotificationMethods}`, which mutes output, reasoning and plan deltas, `turn/diff/updated` and rate-limit updates; then the `initialized` notification.
2. `account/read` with `refreshToken: false`. `requiresOpenaiAuth: true` without an `account` fails the turn: "Codex is not signed in · run `codex login` in a terminal". Errors that mention auth, login, an API key or 401, or carry `codexErrorInfo: "unauthorized"`, get the same hint.
3. A thread's first turn calls `thread/start`, later turns `thread/resume` with the pinned `threadId` and `excludeTurns: true`. The settings are `cwd` and either `approvalPolicy: "on-request"`, `approvalsReviewer: "user"`, `sandbox: "read-only"` (manual, Plan) or `approvalPolicy: "never"`, `sandbox: "danger-full-access"` (skip), plus `model` when one was picked, and under `config` the `features.default_mode_request_user_input: true` that lets Codex [ask questions](#run-modes-per-harness-current) (2026-12-15) and koyori's MCP server when `delegate` is on. The reply must name the pinned thread and, without skip, report exactly `on-request`, reviewer `user` and a `readOnly` sandbox; anything looser fails the turn. A failing resume adds "if this persists, open a new thread".
4. `turn/start` with one text input. A new thread is pinned (`["codex", canonical executable]` → thread ID) only once the turn shows progress, because Codex can resume a thread only after a turn stored its input.
5. Apart from the approval bookkeeping in step 6, notifications count only for the turn's thread. `item/agentMessage/delta` streams text, each message on a new line; the completed `agentMessage` adds what the deltas missed. `item/started` for `commandExecution`, `fileChange`, `mcpToolCall`, `dynamicToolCall` and `webSearch` records an observation and a [tool line](#tool-lines); `item/completed` closes it as done, declined or failed. `turn/plan/updated` becomes the agent plan when all 1–100 steps are well formed, like Claude's TodoWrite. `thread/tokenUsage/updated` gives this turn's share of the cumulative usage, the context in use and the window. `model/rerouted` updates the model shown. `turn/completed` ends the turn; any status but `completed` fails it with Codex's error, or "Codex stopped the turn".
6. `item/fileChange/requestApproval` and `item/commandExecution/requestApproval`, from any Codex thread since Codex's own sub-agents may ask, become review requests shown as escaped ASCII. A file change is gate-checked as Edit on each path, relative to the project, and can be accepted only when `item/started` announced its changes, so the card shows them. A command, or a network access request, is gate-checked as Bash. Allow answers `{"decision": "accept"}`, decline `{"decision": "decline"}`; never accept-for-session. `serverRequest/resolved` drops a request Codex settled itself, and a patch updated while it awaits approval fails the turn. Since 2026-12-15 `item/tool/requestUserInput` opens the [question card](#run-modes-per-harness-current). Every other server request gets JSON-RPC error -32601: no elicitation or permission grants.

Bounds: 16 pending approvals, fewer than 256 per turn, 256 pending file changes, 4096 tool calls and messages, 256 KiB of answer text, 30 minutes per turn. Interrupt kills the process group; no `turn/interrupt` is sent, and the next prompt resumes the thread if it was pinned.

`tests/codex.py` drives this offline against a fake app-server in `~/.local/bin`: discovery, trust, start and resume, streamed text, tool, plan and usage, accepting and declining file changes and commands, `serverRequest/resolved`, -32601, Ctrl-C killing the process group, the login hint, a looser policy failing the turn, pinning only after stored input, and resuming after a restart. Not verified against a real Codex binary or a real model turn, and the shapes follow the app-server docs[31], not a schema generated from a local binary as the contract above asks. Since 2026-12-14 the fake also answers `model/list`, for the model menu and for effort: a turn with an effort reads the thread's model's supported levels and sends the nearest; a model missing from the list gets the level itself, `max` as `xhigh`. `tests/questions.py` (2026-12-15) answers, declines and refuses request_user_input questions against another fake. Not implemented: `turn/steer`, `turn/interrupt`, collaboration modes, images, gateway routes and Docs.

### Claude Code

Candidate trusted-workspace launch: `claude -p --verbose --input-format stream-json --output-format stream-json --include-partial-messages --permission-mode manual --permission-prompts host`. Root help confirms all flags. `-p` skips workspace trust and can silently ignore invalid settings. Require trust before launch; validate restrictions independently. Read system/init and session ID, stream events, assistant/tool blocks, user tool results and final result/usage. `--replay-user-messages` acknowledges input, not guaranteed steering. `--forward-subagent-text` supplies `parent_tool_use_id`. Resume with `--resume <id>` and optionally `--fork-session`; avoid latest-session selection. `--no-session-persistence` precludes resume.[22][38]

- `manual` aliases `default`; `acceptEdits` is not approval of arbitrary shell commands. Offer `auto` only when available and explicitly selected, `bypassPermissions` only for explicit full access. `plan` is not containment. `dontAsk` and `--permission-prompts none` deny would-be prompts, not already allowed operations. `--allowedTools` grants without asking; `--tools` selects built-ins. Rules, hooks and mode can resolve requests before the host callback.[22][23][24]
- Host is the default prompt target, not proof that plain JSON piping implements an SDK host. The official Python SDK uses a control channel: correlate `control_request` subtype `can_use_tool` by `request_id`, validate tool/input and return `control_response` with allow and `updatedInput` or deny and message. Handle cancellation, questions and timeout; never auto-allow unknown requests. This is SDK implementation evidence, not a stable independent CLI wire guarantee. Pin and fixture-test before enabling supervised operation.[39][40][50]
- Documented alternative `--permission-prompt-tool mcp__koyori__approve` requires a real loaded MCP tool and supported return shape. The local help mentions the flag indirectly under `--permission-prompts`, not as its own entry. Verify before relying on it; never let an ordinary model tool authorize itself. Use `--strict-mcp-config --mcp-config <private-json>` with `{"mcpServers":{"koyori":{"command":"/absolute/koyori","args":["mcp"]}}}`. Announce tools via `--append-system-prompt`; recheck on resume because help describes prompt snapshots.[22]
- Candidate reduced surface: `--restricted --tools "" --strict-mcp-config --disable-slash-commands --permission-prompts none`, no servers, supply snapshots as input. Restricted alone still permits file operations; managed settings can survive. `--bare` changes auth and does not establish isolation. No Docs guarantee.

### ACP common contract and Antigravity

Target stable v1 first, not an unnegotiated draft. The Rust `agent-client-protocol` docs resolved to 5.9.0; crate semver is not wire version. T3's ACP guide describes v2 preview with v1 fallback and per-instance environment. Adopt named executable/args/route instances, not its topology or persisted secret values.[4][8][44]

Negotiate `initialize`, protocol version, agent capabilities and auth methods. Advertise no client filesystem or terminal service unless implemented and policed. This does not constrain the agent's own tools. `session/new` with absolute `cwd` and `mcpServers`, `session/load` only when advertised; distinguish history replay from new work. Pass `[{"name":"koyori","command":"/absolute/koyori","args":["mcp"],"env":[]}]` for stdio, repeat on supported restore paths. Confirm registration; otherwise use event-log fallback. Do not assume HTTP/SSE MCP or silently open ports.[19][26]

Read returned `configOptions` categories `mode`, `model`, `thought_level`, use the offered IDs with `session/set_config_option`, refresh dependent choices. Fall back to advertised modes. Send `session/prompt`, process `session/update` text/thought chunks, tool calls, updates and optional plan/usage. Match `session/request_permission` to an offered option ID, not its display name; prefer allow-once or reject-once. On `session/cancel` resolve pending prompts as cancelled and drain to terminal stop reason. Do not equate cancel with rollback.[19][20][21]

Use `agy acp`, not headless print for interactive gates. Google documents paused permission cards, diffs, multimedia, cancellation, session load and fork, Default/Accept edits/Auto/Plan and optional None/Low/Medium/High/Extra/Max thinking. Neither Plan nor the sandbox flag proves immutable workspace access. `--ide-mcp-port` needs a port and `nc`, not the required stdio shim; support for incoming stdio definitions needs a fixture. No documented arbitrary OpenAI or Anthropic base URL found: `customModelsConfig` extends Gemini API-key model choices, not proof of endpoint substitution. Do not transfer Gemini CLI or SDK integration claims to agy.[10][34][49]

#### koyori adapter (implemented)

Added after M0; code in `src/wire/acp.rs`. Each prompt starts `agy acp --disable-telemetry` (with `--dangerously-skip-permissions` when the thread skips prompts outside Plan, added 2026-12-14) under koyori's turn supervisor (own process group, killed with the turn) in the thread's folder, with a cleared environment rebuilt from HOME, PATH, LANG, NIX_LD*, XDG_* and TMPDIR, so agy uses the user's own Google login. Newline-framed JSON-RPC 2.0:

1. `initialize` with protocol version 1 and `clientCapabilities` `fs.readTextFile=false`, `fs.writeTextFile=false`, `terminal=false`. Any other protocol version fails the turn.
2. A thread's first turn calls `session/new` with the absolute cwd and `mcpServers`, then pins the session ID to `["agy", canonical executable]`. Later turns call `session/load` with the same `mcpServers`, only if `loadSession` was advertised; otherwise the turn fails with "Antigravity can't resume this thread; open a new one". `mcpServers` is empty, or holds [koyori's own server](#koyoris-mcp-server) when `delegate` is on (2026-12-14). Updates before the prompt, the replayed history, are ignored. A thread pinned to another harness or route continues in a new thread when you switch.
   Added 2026-12-14: the session reply's `models.currentModelId` is the model shown, and up to 200 `availableModels` are remembered for the model menu in `$XDG_CACHE_HOME/koyori/models-agy.json`. A model picked in koyori is set with `session/set_model` when the session offers it; otherwise the answer notes "(model ID not offered; using the default)".
3. `session/prompt` sends one text block. `agent_message_chunk` text streams into the transcript. `tool_call` records an observation (kind plus first location, else title) and a `Tool …` line; `tool_call_update` with `completed` or `failed` closes it. A `plan` update whose 1–100 entries all have content and a known status becomes the agent plan, like Claude's TodoWrite. The `stopReason` ends the turn; `refusal`, `max_tokens` and `max_turn_requests` add a note.
4. `session/request_permission` becomes a review request shown as escaped ASCII. Kinds edit, delete and move are gate-checked as Edit with the first path, execute as Bash with the command. Allow is offered only when the agent lists an `allow_once` option and no plan-first gate blocks it. Decline sends `reject_once`, else `reject_always`, else a cancelled outcome. `allow_always` is never chosen.
5. Any other agent-to-client request gets JSON-RPC error -32601. A message for another session ID fails the turn. An error mentioning auth suggests `agy login`. Interrupt kills the process group; no `session/cancel` is sent, and the next prompt loads the session again. Bounds: 16 pending approvals, fewer than 256 per turn, 4096 tool calls, 256 KiB of answer text, 30 minutes per turn.

`tests/acp.py` drives this offline against a fake agent in `~/.local/bin`: discovery, the trust question, new and loaded sessions without replay, streamed text, tool and plan mirroring, allow-once and reject-once answers, -32601, Ctrl-C killing the process group, the login hint and the model menu. Verified against the real CLI: only `initialize` with agy 1.5.30 (protocol version 1, `loadSession: true`). Unverified against a live session: session creation and loading, prompting and streaming, the option kinds and IDs agy offers, plan updates, error texts and real inference, and (added 2026-12-14) `session/set_model`, `--dangerously-skip-permissions` and whether agy loads koyori's MCP server. Effort (added 2026-12-14, offline only): the session's `configOptions` (from `session/new` or `session/load`, and `config_option_update`) are searched for a `select` option of category `thought_level`; the nearest value to the thread's effort is set with `session/set_config_option` before the prompt, and a refusal is noted in the answer rather than failing the turn. Not implemented: mode selection, images, fork, `session/cancel` and gateway routes. Docs stays off.

### DeepSeek Harness

Added 2026-12-14, code in `src/wire/acp.rs` alongside Antigravity; offline only (`tests/dsh.py`), no real `dsh` has run through it. DeepSeek Harness (`dsh`, github.com/deepseek-ai/deepseek-harness, developer preview) ships an automation-only ACP server as the `acp` profile, package `@deepseek-ai/dsh-acp`: stable ACP v1 plus `session/list`, `session/resume` and `session/close`; `authenticate` succeeds at once and needs nothing; `session/set_config_option` changes the advertised `model` or `reasoning_effort`; `session/request_permission` offers one-shot allow and reject. It declares no `session/load`, modes, plans, terminals, client filesystem or elicitation. The provider and model come from its own settings and credential store (`$DSH_HOME`, `DEEPSEEK_API_KEY`).

What koyori does differently from Antigravity, all chosen by the agent's advertised capabilities or by harness:

1. Starts `dsh --profile acp` with the same cleared environment plus `DEEPSEEK_API_KEY` and `DSH_HOME` when koyori has them. There is no skip flag; see the run-modes table.
2. Later turns call `session/resume` (no replay) when `sessionCapabilities.resume` is advertised, before falling back to `session/load`; this applies to any ACP agent that offers it.
3. When `sessionCapabilities.close` is advertised, a finished prompt is followed by `session/close`, and the turn ends on its reply (an error reply ends it too), so the agent flushes the session before the process is stopped.
4. Models: with no `models.availableModels`, the `select` option of category `model` supplies the current model, the models remembered for the model menu (`models-dsh.json`) and the target of `session/set_config_option` for the thread's model. koyori opens no bare dsh session to list models, since it would persist in dsh's session list.
5. Effort: the option with id `reasoning_effort` counts as the thinking level, whatever its category.
6. An error mentioning auth, an API key, credentials or 401 suggests `DEEPSEEK_API_KEY` or `dsh web`.

### OpenCode: version boundary

The 1.19.0 CLI source calls `Server.listen(opts)` even for `acp`; omitting network flags or choosing port zero is not a no-listener guarantee. Block this build under the brief until a listener-free path is demonstrated. Do not start `serve`, attach to a daemon, or assume `--pure` fixes networking. Tagged sources expose load, resume, fork, image input, config options and MCP registration. Use process isolation to prevent session registrations leaking across clients.[41][42][45]

Current docs describe ACP stdio/HTTP MCP, effort variants and permission options. Do not assume the current config/provider syntax matches 1.19.0: current examples use `@opencode/ai/providers/openai-compatible`, whereas vix1 and Bifrost use `@ai-sdk/openai-compatible`. Select a tested schema by version. A plan agent, prompt rules or denial of client writes alone cannot prevent shell, plugins or server-side writes. Require explicit ask rules for supervised tools and deny unreviewed execution paths; if unverifiable, disable supervised runs rather than silently allowing.[26][28][29]

## Gateway evidence matrix

These are documented integration shapes, **not tested connectivity**. `G` is the configured Bifrost origin plus any deployment prefix, not an already suffixed API URL. Preserve explicit base paths; never append `/v1` twice. Keep login and gateway child environments separate. No direct inference by Koyori. Now: koyori runs gateway routes only through Claude Code; Codex and Antigravity turns use the CLI's own login.

| Harness | Bifrost | OpenRouter | Other / constraints |
|---|---|---|---|
| Codex | `G/openai/v1`, provider-qualified model such as `openai/gpt-5`, virtual key via provider `env_key`, `requires_openai_auth=false`.[13] | `https://openrouter.ai/api/v1`, `env_key="OPENROUTER_API_KEY"`; guide notes plain env-key auth lacks native catalog fetch. Prefer manual/discovered choices over token-printing helpers.[16] | Responses **only**, not chat-completions-only. `stream_idle_timeout_ms` is not a guaranteed first-byte timeout. Keyless conditional on no auth fallback.[32] |
| Claude | `ANTHROPIC_BASE_URL=G/anthropic`, virtual key in `ANTHROPIC_AUTH_TOKEN` (Bearer).[14] | `ANTHROPIC_BASE_URL=https://openrouter.ai/api`, OpenRouter key in `ANTHROPIC_AUTH_TOKEN`, explicitly empty `ANTHROPIC_API_KEY` per guide. Map model aliases to supported gateway IDs.[17] | Anthropic Messages-compatible gateway; validate streaming, tool blocks, headers and auxiliary endpoints. Do not promise keyless or arbitrary timeout support.[25] |
| agy | off | off | No verified custom endpoint; CLI-owned login only.[34][49] koyori offers no routes for it. |
| OpenCode | Guide's manual provider uses `G/openai` (not Codex's suffix), `@ai-sdk/openai-compatible`, virtual key and `bifrost/openai/gpt-5` style selection.[15] | Native `openrouter/<slug>`; guide's `/connect` persists credentials, so do not automate it. Validate process-only key mapping first.[18] | OpenAI-compatible provider candidate; Anthropic adapter requires separate version proof. All blocked on local listener issue.[28][41] |

**Codex injection decision.** Try repeated `-c` overrides for `model_provider="koyori_gw"`, `model="<id>"` and `model_providers.koyori_gw={name="Koyori",base_url="<base>",wire_api="responses",env_key="KOYORI_GATEWAY_KEY",requires_openai_auth=false}`. These are TOML values, each passed directly as one argument, never shell-expanded. The config reference supports these keys; no local proof of app-server accepting a complete provider via overrides. Check effective provider without exposing config secrets. If user-level definition is required, preview this exact additive table in `~/.codex/config.toml` with the selected URL substituted, check collisions and require explicit consent. Keep provider/model selection per child; if impossible, disable the route. Never reuse login passthrough.[13][32][33]

```toml
[model_providers.koyori_gw]
name = "Koyori"
base_url = "https://openrouter.ai/api/v1"
wire_api = "responses"
env_key = "OPENROUTER_API_KEY"
requires_openai_auth = false
```

**OpenCode injection decision.** Test child-only `OPENCODE_CONFIG` pointing to private nonsecret JSON or `OPENCODE_CONFIG_CONTENT` where supported. Preserve existing wrapper config, use distinct provider IDs, verify effective model and prevent auxiliary models escaping the route. Never inline a key in JSON; require verified env lookup. No auto-install of provider packages. The tagged source distinguishes header, overall and SSE chunk timeouts.[7][46][47]

**Required vix1 fixture.** The fetched flake names OpenCode 2.2.5, not the store build. Preserve `kaoshung/Qwen3.8-Flash-Next-Uncensored-exl3-5bpw`, `http://127.0.0.1:8090/v1`, no configured key, `timeout=1800000`, `chunkTimeout=600000` ms, up to 90 s prefill, context 131072, output 32768, tool calls, reasoning, attachment, text/image in and text out. Do not require model listing. Check both first-header and idle limits; an outer timer cannot extend an inner deadline. This is a compatibility target, not a passed test.[7][47]

**Route and secret policy.** Group by route, show actual route in composer, retain manual capabilities and limits alongside cached discovery. Only model listing and health checks may use direct HTTP. OpenRouter catalog `GET https://openrouter.ai/api/v1/models`[51]; for Bifrost use deployment-confirmed model and health paths, not guessed suffixes. A public 200 proves reachability, not key acceptance; 401/403, missing list, timeout and unsupported shape are distinct. Never test by prompting. Only display gateway cost with reporting source and currency; separate CLI estimates. No fallback to login on gateway errors.

Resolve only explicitly configured gateway secrets from env, file or authorized command; in-app entry goes to a 0600 state file. No secret in argv, config, store, DB, events, errors or logs. Reject credential-bearing URLs and cross-origin credential forwarding. Pass just the selected secret through the intended child channel; check inheritance by tools, hooks, MCP and subprocesses before enabling. A keyless route omits auth and must prove no implicit login credential is sent. No credential copying, CLI config rewrites or implicit sign-in.

## Enforcement and review gates

- **Supervised is a contract.** Expose only modes with a verified mapping. Fall back to supervised when possible, otherwise block. A prompt covers that request only. If a shell, subagent, plugin or preapproved tool can bypass a watch path, plan-first or publish check, mark that gate detect-only. Size, time and usage measured after work cannot prevent overshoot. Interrupt, checkpoint, notify and offer rewind. Decline then queue a redirect where inline reply is unavailable. Never infer consent from disconnect, timeout or malformed input.
- **Docs stays off for all four.** To qualify, isolate a separate process with immutable, bounded file/diff/event snapshots, no writable checkout or Git metadata, worker session, control socket, mutable MCP, hooks, plugins, inherited descriptors or alternate execution path. Restrict egress to the intended inference route. Prove containment across children, symlinks, resume and config changes; fail closed on missing OS support or policy mismatch. No normal worker shim in Docs. Limit tokens, update per finished turn and stop with the view. A prompt, plan mode, tool allowlist or post-hoc diff is not a guarantee.
- **Next evidence, not M0 execution:** fake transcripts for duplicate replay, concurrent approvals, rejection/cancellation, unknown methods, lost child and changed model options; fake gateway for delayed headers, no catalog, wrong API shape, keyless isolation and redaction. Verify matching Codex schema, Claude control exchange, agy stdio MCP and OpenCode listener behavior before enabling. No real-session or inference evidence claimed. Later: agy was enabled without MCP (`mcpServers: []`). Since 2026-12-14 koyori passes its own stdio server to agy, Codex and Claude when `delegate` is on. Only fake CLIs were tested; whether the real CLIs load it is unverified, so the stdio MCP check remains open.

## Sources

[4] https://agentclientprotocol.com/llms.txt
[7] https://raw.githubusercontent.com/kaitotlex/vix1/HEAD/flake.nix
[8] https://raw.githubusercontent.com/pingdotgg/t3code/HEAD/docs/user/providers-acp.md
[9] https://antigravity.google/docs/cli/acp
[10] https://antigravity.google/docs/cli/headless
[13] https://docs.getbifrost.ai/cli-agents/codex-cli.md
[14] https://docs.getbifrost.ai/cli-agents/claude-code.md
[15] https://docs.getbifrost.ai/cli-agents/opencode.md
[16] https://openrouter.ai/docs/cookbook/coding-agents/codex-cli.md
[17] https://openrouter.ai/docs/cookbook/coding-agents/claude-code-integration.md
[18] https://openrouter.ai/docs/cookbook/coding-agents/opencode-integration.md
[19] https://agentclientprotocol.com/protocol/v1/schema.md
[20] https://agentclientprotocol.com/protocol/v1/session-config-options.md
[21] https://agentclientprotocol.com/protocol/v1/prompt-turn.md
[22] https://code.claude.com/docs/en/cli-reference.md
[23] https://code.claude.com/docs/en/permissions.md
[24] https://code.claude.com/docs/en/agent-sdk/permissions.md
[25] https://code.claude.com/docs/en/llm-gateway.md
[26] https://opencode.ai/docs/acp
[28] https://opencode.ai/docs/providers
[29] https://opencode.ai/docs/permissions
[31] https://developers.openai.com/codex/app-server
[32] https://developers.openai.com/codex/config-reference
[33] https://developers.openai.com/codex/cli/reference
[34] https://antigravity.google/docs/ide/extensions/acp.md
[35] https://antigravity.google/docs/install.md
[36] https://antigravity.google/docs/getting-started.md
[38] https://code.claude.com/docs/en/headless.md
[39] https://code.claude.com/docs/en/agent-sdk/user-input.md
[40] https://raw.githubusercontent.com/anthropics/claude-agent-sdk-python/main/src/claude_agent_sdk/_internal/query.py
[41] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/packages/opencode/src/cli/cmd/acp.ts
[42] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/packages/opencode/src/acp/agent.ts
[43] https://raw.githubusercontent.com/openai/codex/main/README.md
[44] https://docs.rs/agent-client-protocol/latest/agent_client_protocol
[45] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/packages/opencode/src/acp/service.ts
[46] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/packages/opencode/src/config/config.ts
[47] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/packages/opencode/src/provider/provider.ts
[49] https://antigravity.google/docs/settings.md
[50] https://raw.githubusercontent.com/anthropics/claude-agent-sdk-python/main/src/claude_agent_sdk/_internal/transport/subprocess_cli.py
[51] https://openrouter.ai/docs/api/api-reference/models/get-models.md
[52] https://code.claude.com/docs/en/setup.md
[53] https://raw.githubusercontent.com/anomalyco/opencode/v1.19.0/README.md
