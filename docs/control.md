# Local control v1

Start `koyori --session demo` on a terminal. From another terminal under the same user on that host:

```sh
export KOYORI_SESSION=demo
koyori ls
koyori hello
koyori actions
koyori status
koyori inbox
koyori tail --after 0
```

`--session` wins over the environment, then the project basename. The selected name and runtime directory are passed to interactive shell and harness children. A session opened from `/sessions` binds its own socket in the same koyori, with the same `instance`, and answers for itself whether or not it is on screen: its `status` reports its own `session` and `project`, plus `sessions`, every session open in that koyori with the one on screen first. Its threads' shells and agents get its name, and its agents' `delegate` server uses its socket. `ls` scans the private runtime directory and verifies each session by querying it.

Under the background service (the default since 2026-12-15, see [decisions](decisions.md#background-service-as-opencodes-2026-12-15)) every open session answers on its socket in the same way, whether or not a window shows it, and all report the service's `instance`; `status` adds `service: true`. With several windows on one session, view fields (`mode`, `draft_bytes`, `scroll`, `menu`, `width` and the like) are those of the window that acted last. The service's own socket, `$XDG_RUNTIME_DIR/koyori/service/tui.sock`, is for its windows and `koyori service`, not this protocol, and `ls` does not list it. Nothing listens on the network. Use SSH to run the CLI there, not to forward the socket. The controller checks private directories, socket permissions and the peer UID. A process of your own UID may still read or alter files: this is not containment.

## Frames

One request per Unix connection to `$XDG_RUNTIME_DIR/koyori/<session>.sock`, UTF-8 JSON object plus LF, 1 MiB including LF. No pipelining. Use nonempty printable ASCII IDs without spaces (96 bytes max). For example:

```json
{"v":1,"id":"a","action":"hello","args":{"versions":[1]}}
{"v":1,"id":"b","action":"status","args":{}}
{"v":1,"id":"c","action":"tail","args":{"after":"0"}}
```

Each response has `v:1`, the same `id` when recoverable, and either `ok:true,result` or `ok:false,error` with `code,message,retryable,details`. Send hello first for integrations: require `version:1`, check features, retain instance and registry fingerprint (change detection only). Wrong versions return `version_mismatch` with `details.supported`. A koyori.nvim float passes `hello` its launch's window handle as `window` (32 hex, `KOYORI_EDITOR_WINDOW`); the reply's `instance` is then that handle, its `features` those of that window, and `palette` and `editor` requests carrying it as `instance` reach that window, on any session's socket, in whichever session it shows. Palette updates still use the embedded instance/editor protocol; they cannot dispatch another action. Keep your own editor identity stable and detach when done. This is ownership coordination, not authentication.

`actions` maps stable names to argument descriptions and socket authority (`query`, `opt_in`, `embedded`, `token`, `local_only` or `unsupported`). `status --thread ID` returns one conversation without moving focus. Ordinary status includes the active thread, background IDs and terminal state. For the active thread it also reports `lane` (`build`, `plan` or `docs`), `agent` (the roster name, empty for a route picked by hand), `model` (the harness model ID; null for the default or when `gateway` names a route), `effort` (`low`, `medium`, `high`, `xhigh` or `max`; null for the CLI's default), `skip` (permission prompts skipped), `panes` (a side pane is on screen) and `theme` (`koyori` by default). Each `background` entry has `tab`, `thread`, `running`, `approvals`, `last`, `parent` (the tab that dispatched it, or null), `agent`, `job` (`none`, `queued`, `running`, `done`, `failed` or `stopped`), `project` and `effort`. `mode` is `Insert` in the prompt, `Edit` in Normal on the prompt with Vim editing (the default inside Vim or Neovim), `Normal` while reading and `Question` on the [question card](keys.md#question-card). `question` (2026-12-15) is null, or the front request's question card: `at` of `of` questions, the focused `row`, `typing`, `confirm` (null, true while asking to send, false while asking to decline) and `answered` per question. `inbox` combines project cards with live requests on every tab; a request's `kind` is `Approval` or `Question`. Request IDs are only meaningful with their thread and turn. Pass `--cursor` the returned `next` for another page (100 items); restart on `cursor_invalid`. Queries never acknowledge work. Review evidence in the TUI.

`tail [--thread ID] [--after N]` streams repeated result envelopes on the same connection. `ready.seq` is the initial database high-water mark. Omit after to follow only new events; use an exclusive decimal string or `0` to replay. Event rows carry database UUID, sequence and event metadata, never prompt or provider payload. Gaps are normal: only the session family in this project is visible. Heartbeats checkpoint a fully scanned cursor during idle periods (15 s). Resume from the last processed event or heartbeat, not ready during replay; deduplicate by database and sequence. Future cursors fail. This is the turn journal plus remote todo additions, not a complete audit of local board or UI changes. Pages hold at most 64 matching rows, released before writing. There are 32 peer slots and at most 16 tails. One outstanding call per peer, bounded mailbox, five-second read/write deadlines. Expect busy or disconnect on overload or shutdown.

## Authority

The separate opt-in [editor-v1 channel](neovim.md#scoped-transport) permits literal Work draft insertion and returning a locally requested prompt edit. The launched parent must present a per-instance capability. Neither `$NVIM` nor palette ownership grants this permission.

No remote keystrokes, focus changes, submission, queue, approvals, policy changes, Git effects, Docs prompts, shell input or quit, except that the token-gated [agent actions](#agent-actions) start subagent threads. Use local controls instead; forbidden requests do not open a dialog or touch a draft. Unsupported adapters and actions are not simulated. The following independent top-level config options default to false. Enable only if you trust local processes with these exact capabilities:

- `remote_todo=true`: `koyori action todo-add '{"thread":"ID","title":"Review tests"}' --id task-7` creates and links a Mine item. Title is literal, nonblank, at most 256 bytes without control characters. No dispatch.
- `remote_interrupt=true`: `koyori action interrupt '{"thread":"ID","turn":"TURN"}' --id stop-7` stops only that live Fake turn. No general provider cancellation.

Use unique `--id` values for durable actions. The owner commits journal, projected change and response in one SQLite transaction. For 24 hours an authorized retry with the same session, ID and canonical mutation returns the same receipt; a different mutation returns `stale`. Do not assume disconnect means rollback. After expiry inspect state first. CLI prints result JSON (JSONL for tail); protocol errors on stderr. Exit 2 for invalid args/version, 3 for transport, 4 for rejection and 5 for uncertain delivery. Startup and CLI parser errors may be plain text.

## Agent actions

`agents`, `delegate` and `result` serve [koyori's MCP server](harnesses.md#koyoris-mcp-server), which the agent CLIs koyori runs start as a child process. `actions` lists them as `token`. Each needs `token`, the instance's capability: 64 lowercase hex characters made at startup and handed only to those servers, as `KOYORI_MCP_TOKEN`. A wrong or missing token, or a config error, returns `forbidden`; arguments other than those below return `invalid_args`.

| Action | Args | Result |
|---|---|---|
| `agents` | `token`, `thread` | `agents`: the roster in boot order, each `{slot, name, harness, label, model, route, enabled, available, note}` with `note` `ready` or the problem (`disabled`, `not installed`, `route unavailable`); `max_subagents`; `depth` of `thread`, null if unknown; `can_delegate` |
| `delegate` | `token`, `thread` (the parent), `tasks`: 1–6 objects `{task, agent?}`, `task` nonblank and at most 8000 characters, `agent` a roster name of 1–24 bytes | `children`: one `{thread, tab, agent, state: "queued"}` per task, in order |
| `result` | `token`, `thread` (a subagent) | `{thread, tab, agent, state, answer, error, approvals}`: `state` is `queued`, `running`, `completed`, `failed` or `interrupted`; `answer` the last turn's text without koyori's marker lines, at most 64 KiB; `error` the last line of a failed turn; `approvals` the requests waiting in that thread, questions included |

`delegate` errors: `not_found` (unknown parent), `forbidden` (`delegate = false`, or the parent is at nesting depth 2), `busy` (32 threads open), `unknown_agent` (a name not in the roster), `no_agent` (no ready agent for a task without one). `result` returns `not_found` for an unknown thread. A task without `agent` takes the pool agents in boot order. New threads start queued under the parent, in its project, and follow `max_subagents`. These actions write no receipts: a retry starts more threads. The token gates the call, not the process: same-UID processes that can read an agent's environment or `$XDG_RUNTIME_DIR/koyori/mcp-THREAD.json` can use it.

## Small screens and multiplexers

`TMUX`, `ZELLIJ` and `ZELLIJ_SESSION_NAME` are hints, not proof of capability. Inside them the default koyori theme uses its xterm-256 colors, never truecolor, and `theme = "terminal"` keeps the terminal's default neutrals; an explicit or editor palette still applies. No outer keymap or window changes. Use Space chords instead of intercepted bindings. Start Zellij with `zellij --layout /path/to/share/koyori/koyori.kdl` with koyori on PATH. The layout requests Locked mode. Keep tmux's own prefix. Work outlives a closed window in the koyori service (each window takes its multiplexer hints from its own terminal); a multiplexer still keeps the window itself while you are disconnected. At 45 columns use one pane, `Space i` for Inbox, `Space a` for Catch-up, `j/k`, Enter and Esc to inspect wrapped evidence. Switch tabs with `gt/gT` before local review. The side panes need 118 and 150 columns; on narrower screens `Space h` or `Space l` draws one over the conversation.
