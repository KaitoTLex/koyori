# koyori decisions

## Editor trust

Keep create and reopen separate. A named session reserves its name in the state database, not a project file. Check the thread, canonical project, launch identity and pinned native event in the same writer transaction before advancing ownership or recovering history. Bind the hello reply to an independent fresh launch nonce before sending palette or editor requests. Persist identity, never workspace consent or editor capabilities.

Use a separate parent command and a default-cancel review per child. Keep normal launches Fake. A fixed switch requires explicit workspace trust and a matching canonical cwd; no project, route or model is shell syntax. Never upgrade a running session or expose trust through the bridge.

## Scope and review

The user requested all milestones after the original brief. Keep the M0 study first. Continue through the milestone tests without a second authorization for implementation. Never deploy or change the user's editor or harness configuration as a side effect. No real inference in tests.

## Gateway metadata candidate

Use whole-route replacement to avoid reusing a key on a different origin after layered config changes. Pin curl and CA roots with Nix; use a clean subprocess and stdin headers for bounded metadata GETs only. Keep offline route queries separate from explicit probes and cached catalogs. Never infer key acceptance from public data. Settings are child deltas, not permission to launch. See [gateway boundaries](gateways.md).

## Appearance

T3 Code decides interaction semantics and labels. OpenCode decides visual treatment. Use a quiet canvas, compact activity rows, indented messages, a raised composer with an accent stripe, and muted status hints. Reserve high contrast for focus, approval and failure. Avoid a grid of bordered panes. At 45 columns, focus one pane and retain the mode, pending count and a way back. Never rely on colour alone. Preserve koyori branding.

Use semantic tokens throughout, including Markdown, syntax, diffs, approvals, hints, popups and Docs. Theme changes repaint without resetting input, selections, scroll or active work.

- Explicit config wins. Accept a complete Base16 palette (`base00` through `base0F`, hex RGB with or without `#`). Reject malformed reloads atomically. Retain the last valid palette and show the error.
- In auto mode, embedded Neovim takes priority. The plugin sends explicit Base16 values from its setup or a mapped highlight palette on attach and ColorScheme. Scope overrides to that editor instance. Never execute editor-provided expressions.
- Otherwise follow the terminal palette. ANSI index order is not Base16 order. Use terminal defaults for background and foreground. Map ANSI red, green, yellow, blue, magenta and cyan to 08, 0B, 0A, 0D, 0E and 0C. Derive missing shades or accept explicit overrides. Label this as an approximation. Do not require OSC query support or alter the global palette.
- Use Kanagawa Wave or Lotus if no usable palette exists. Support indexed and monochrome rendering. Keep terminal probes bounded and separate their responses from typed input.
- Map 00 to canvas, 01 to raised surfaces, 02 to selection, 03 to separators, 04 to secondary text, 05 to text, 06/07 to emphasis. Map 08 to errors/deletions, 09 to pending, 0A to warnings, 0B to additions/success, 0C to links, 0D to focus, 0E to agent metadata, 0F to exceptional states.

Acceptance: compare the same conversation at 160x48 and 45 columns, in light and dark palettes. Exercise terminal indexed colours, an explicit palette, live Neovim changes, rejected reloads and no colour. Assert state survives each change. Inspect the cells and styles, not only screenshots.

References: [OpenCode themes](https://opencode.ai/docs/themes/), [Base16 styling](https://github.com/tinted-theming/home/blob/main/styling.md), [brief](brief.md).

## Prompt-first keys

User feedback: the Vim-first keymap was too heavy; make koyori as usable as opencode, with only some Vim keys. Start in the prompt. Where an action matches, take opencode's defaults: Enter submits, Shift/Ctrl/Alt-Enter and Ctrl-J add a newline, Ctrl-X is the leader, Ctrl-P the palette, `/` completes commands, readline `input.*` keys edit and ↑/↓ walk history from the first/last line. Keep a small Vim layer for reading after Esc: `j/k`, Ctrl-D/U/F/B, `gg/G`, `gt/gT`, Ctrl-W windows, `:` and Space as a second leader. One letter per leader action; no numbered panels or two-letter groups.

Esc means reading mode, not interrupt. Ctrl-C interrupts a running turn, else clears the prompt (↑ restores it), else quits on a second consecutive press within 2 s (any other key disarms it), confirming if other threads run. Alt-B/F/D follow readline's word rules, not Vim's. In terminals known to speak kitty's keyboard protocol (outside Neovim and multiplexers) koyori pushes disambiguation so Shift-Enter can mean newline; elsewhere Ctrl-J and Alt-Enter do. Full Vim editing of the prompt is opt-in with `vim = true`, which also restores Ctrl-X v, ss and sn. One command table feeds the palette, the `/` popup, which-key and help. `[keys]` can unbind with `"none"`; a user chord replaces the defaults it would shadow. Pasted, recalled or editor-returned text never runs as a command. See [keys](keys.md).

## Harness discovery and trust

Find agent CLIs without configuration. A configured `[claude] path` replaces the search; otherwise try `~/.local/bin/NAME`, the vendor's usual directory (`~/.claude/local`, `~/.npm-global/bin`, `~/.opencode/bin` or `~/bin`), then absolute PATH entries. Pick `--harness`, else `KOYORI_HARNESS`, else config `harness`, else Claude Code if found, else Antigravity if found, else Fake. `koyori harness` shows the result. Detect Codex and OpenCode, but don't offer them until an adapter exists.

Replace the mandatory `--trust-workspace` with one question per project, asked before the first harness send or Terminal `+`. Append the canonical path to `$XDG_STATE_HOME/koyori/trusted` (0600, no symlink). The flag still pre-trusts one run without writing the file. One answer covers every thread of the project. This supersedes "Keep normal launches Fake" above for ordinary launches, including the plugin's unnamed ones. Named Neovim sessions (`--editor-session`) are unchanged: they start Fake, ignore the file and take trust only from launch flags. Because any plugin child may now run a real agent, the plugin applies its project-changed refusal and the ToggleTerm `autochdir` guard (which would type `cd …` and Enter into the prompt) to every child, not only trusted ones.

## Antigravity over ACP

Drive `agy` with `agy acp --disable-telemetry`, one supervised process per prompt like Claude, never headless print mode. Initialize, create a session on a thread's first turn, load it on later turns and ignore the replayed history. Pin the session to the canonical executable. Offer no client filesystem or terminal methods; answer other agent requests with JSON-RPC -32601. Show each `session/request_permission` on the normal review card and answer with an option ID the agent offered: allow-once, or reject-once (reject-always only if that is all it offers), never allow-always. Plan-first gates keep edits and commands decline-only. Mirror plan updates as the agent plan. No gateway routes: Antigravity keeps its Google login, and koyori never calls ACP `authenticate`. Against the real CLI only the `initialize` handshake was verified (agy 1.5.30: protocol 1, `loadSession`); an offline fake agent (`tests/acp.py`) covers the rest, and no live inference has run. See [harnesses](harnesses.md#acp-common-contract-and-antigravity).

## Connect

Model `/connect` on opencode's: one menu (Ctrl-X c or `/connect`) for harness CLIs and API providers. For a found harness show its path and sign-in hint. For a missing one show the vendor's official install command and run it only after `y`, outside the TUI with the terminal attached. Never install over a found executable, so Nix-store builds stay with Nix; `koyori harness install NAME` asks `[y/N]` and says when a copy is Nix-managed.

API providers become Claude Code gateway routes: OpenRouter, Bifrost, DeepSeek, Moonshot (Kimi), Z.ai (GLM) or any Anthropic-compatible base URL. A short form asks one field at a time; secrets show as dots. Validate the new layer, then write the key with `save_key` to `$XDG_STATE_HOME/koyori/keys/NAME` (0600, atomic rename) and the route to `connections.toml` with `key = { file = … }`, never the key itself. Load `connections.toml` after `conf.d` and before `override.toml`, so hand-written overrides still win. koyori writes no other config file. No catalog fetch, probe or login check on save. Select the new route when Claude Code is installed. See [gateways](gateways.md#connect).

## Minimal window

Show only what is needed now. Remove the permanent header, the Git line, the harness and gate lines and the Normal hint row. An empty thread shows "koyori" and one tagline above a centered prompt, as opencode's home does. The prompt box names the harness and its model or route. A top row appears only for gates on a Claude or Antigravity thread, several threads, background work, a thread needing review, inbox items, a failed Git checkpoint or unseen activity. One banner above the prompt shows a pending approval. The footer shows `NORMAL` while reading, notices and errors, "Working…" with the Ctrl-C hint, and two or three key hints. Full-screen panels keep their own headers but drop zero counts. This supersedes the M0 rule that the bottom line always states mode, target and next keys: reading mode still says `NORMAL`, and Ctrl-X ? lists every key.

## Terminal hang-up

crossterm 0.29 loops forever reading a terminal that has gone away (EOF or EIO), so a koyori whose parent Neovim quit could spin at 100% CPU and keep its socket and lock. Before each read, check stdin for POLLHUP and leave through the normal shutdown. As a backstop, a task exits the process five seconds after SIGHUP or SIGTERM if the main loop has not finished; turn supervisors still reap their CLIs and the next launch clears the stale socket. Ctrl-C inside `$EDITOR` or an installer also reaches koyori's process group, so the SIGINT listener is re-armed after the handoff instead of quitting.

## Koyori theme by default (2026-12-14)

Default to Hakui Koyori's colors: pink #FF95C8 in 0D for the brand, focus and the Plan lane; purple #9D6FFF in 0E for keys, section titles and the Docs lane; teal #52DFCE in 0C; green #8BE0A4 in 0B for success and the Build lane. Keep the terminal's own background and text: 00 and 05 stay default. Pick the depth from the environment: truecolor when `COLORTERM` is `truecolor` or `24bit` outside tmux and Zellij, else the nearest xterm-256 colors, else the 16 ANSI colors; lighter variants when COLORFGBG ends in 7 or 15. Draw keys in hints, menus, which-key and help in their own color, 0E, with muted descriptions. Keep the former automatic palette as `theme = "terminal"`, and Kanagawa as `wave` and `lotus`; without a `theme` setting a missing, dumb or unknown TERM still gets Wave or Lotus. `NO_COLOR`, `[base16]` and an attached Neovim palette still win. This supersedes "follow the terminal palette" in [Appearance](#appearance). See [keys](keys.md#colors).

## Lanes (2026-12-14)

Give the prompt three lanes, cycled with Tab and Shift-Tab as opencode cycles its build and plan agents. Build (green) sends to the agent. Plan (pink) sends a fixed plan note ahead of the prompt, declines every request to edit files or run commands, and never uses a CLI's bypass mode, even when prompts are skipped. Docs (purple) shows the Docs pages in the conversation area and sends the prompt to the Docs companion. Remove the full-screen Docs mode and its `D` key; `/docs` and leader `d` toggle between Docs and Build. The bar left of the prompt, the label under it and each turn's footer take the lane's color, and the label names the lane. Save the lane with the thread. Plan declines only what a CLI asks about, so it is a working mode, not containment. See [keys](keys.md#lanes) and [harnesses](harnesses.md#run-modes-per-harness-current).

## Transcript blocks (2026-12-14)

Draw turns as opencode does: the prompt in a raised panel with a bar in its lane's color, the answer indented, tool calls as compact rows (`⋯` running, `✓` done, `✗` failed or declined) with name and target, approvals and errors inline, and a footer per turn such as `▣ Build · Claude Code · sonnet · 12400 in / 830 out · Completed`. Adapters write tool calls as `Tool NAME TARGET ID` and their end as `Tool ID done|failed|declined` ([tool lines](harnesses.md#tool-lines)). While a turn runs, the footer shows bouncing blocks in the lane's color, the elapsed time, tok/s and the Ctrl-C hint. This replaces the plain "Working…" of [Minimal window](#minimal-window).

## Side panes (2026-12-14)

Follow opencode's sidebar and T3 Code's thread list. From 118 columns put a 32-column left pane beside the conversation: an inbox of what needs you (approvals from every thread, gates, proposals, finished or failed turns of other threads), then every thread by project as a tree with subagents under their parent. From 150 columns add a 36-column right pane about the open thread: lane, harness, model, agent and boot slot, context and cost, its agents, everything running, the plan and the latest Docs entry. A split conversation takes the right pane's room. Leader `h` and `l` focus a pane and draw it over the conversation when it does not fit; leader `b` hides them. With the panes visible the status row drops the counts they show. A single rule separates each pane; no boxes. This extends [Minimal window](#minimal-window) and [Appearance](#appearance) for wide terminals; the 45-column layout is unchanged. See [keys](keys.md#side-panes).

## Space as leader in an empty prompt (2026-12-14)

Space in an empty prompt opens the leader, as it does while reading; so does Shift-Space where the terminal reports it. A suffix that is not bound is typed as text after the space, so a prompt cannot start with a space followed by a bound key. Ctrl-X stays the leader anywhere in the prompt. One leader key then works in both modes without leaving the prompt.

## Agents roster and boot order (2026-12-14)

Order agents like a BIOS boot order. An `[[agents]]` entry has a `name`, a `harness` (`claude`, `codex`, `agy`, `dsh` or `fake`), and optionally a `model`, a Claude gateway `route`, an `effort`, its own `dangerously_skip_permissions` and `enabled`. The first ready agent (#1 when it is ready) runs the first thread of a new session, unless `--harness`, `KOYORI_HARNESS` or config `harness` picks a harness. A reopened thread keeps its saved agent unless `--harness`, `KOYORI_HARNESS` or `--route` is given, and threads opened later copy the agent of the thread they come from. #2 onward take subagent work in order, or #1 when it is the only one. Skip agents that are disabled, not installed or whose route is gone. Without `agents` the roster is the installed CLIs in the order Claude Code, Codex, Antigravity, then DeepSeek Harness (added later the same day). A failed subagent falls back to the next ready pool agent it has not tried, unless its thread is already pinned to another CLI session. The Agents screen (`/agents`, leader `A`) edits the roster and saves it at once, with `dangerously_skip_permissions`, `max_subagents` and `delegate`, to `agents.toml`, loaded after `connections.toml` and before `override.toml`. This supersedes the harness order in [Harness discovery and trust](#harness-discovery-and-trust) and offers Codex.

## Subagents are threads (2026-12-14)

As in T3 Code, a subagent is an ordinary thread under the thread that started it: its own prompt, its own CLI session and its own approvals, which also show in the left pane's inbox and in the status row. Save parent, task and job state with the thread (`Store::set_meta`), so the tree survives a restart. Start subagents with `@agent task` in the prompt, the dispatch picker or the `delegate` tool. Run at most `max_subagents` at once (default 3, 1 to 8) and queue the rest. Interrupting a thread stops its subagents, recursively. A subagent never gets more permission than its parent: skipping prompts is ANDed with the parent's at dispatch, saved with the thread and kept through fallbacks. Its first turn carries a short brief naming the parent thread. Results go back only on request: `p` in the left pane pastes one into the parent's prompt, and `delegate` returns them to the agent that asked. Subagents share the parent's checkout; parallel writes are not isolated.

## Delegate tool over MCP (2026-12-14)

Let agents start subagents themselves. With `delegate = true` (default) every Claude Code, Codex and Antigravity turn at nesting depth 0 or 1 gets koyori's stdio MCP server `koyori` (`koyori mcp`) with the tools `agents`, `delegate` and `check`, plus `propose_todo` and `decision` for Claude Code, whose stream koyori records them from. The server relays to the instance's control socket. Its environment carries the socket, the calling thread and a per-instance token of 64 hex characters, and the control actions `agents`, `delegate` and `result` require that token. Threads at depth 2 get no server and `delegate` from them is refused, so nesting stops two levels below a thread the user started. `delegate` waits for all answers by default, up to 50 minutes, and clips them to 12 000 characters each and 48 000 in all. This replaces M0's session-only transport and its todo and question tools ([architecture](architecture.md)). Any same-UID process that reads the token can start threads: a capability check, not isolation. See [control](control.md#agent-actions) and [harnesses](harnesses.md#koyoris-mcp-server).

## MCP config through a private file for Claude (2026-12-14)

Claude Code takes MCP servers from `--mcp-config`, and koyori's entry carries the token in its environment. Write it to `$XDG_RUNTIME_DIR/koyori/mcp-THREAD.json` (0600, created afresh each turn, never through a symlink) and pass the path, so the token stays out of argv and process listings. Keep `--strict-mcp-config` so no other server loads, and pre-approve only koyori's five tools with `--allowedTools`: they reach nothing but koyori. Codex gets the same server in the `thread/start` settings over stdin, with `default_tools_approval_mode = "approve"`; Antigravity in ACP `mcpServers`.

## Skipping permission prompts (2026-12-14)

Offer each CLI's own bypass mode, off by default: `--dangerously-skip-permissions` for one run, config `dangerously_skip_permissions`, an agent's own setting, `!` twice in the Agents screen, or `/permissions` for one thread after a `y`/`n` question. The thread's choice wins over the agent's, which wins over the global setting. Claude Code runs with `--permission-mode bypassPermissions`, and koyori accepts that mode from the CLI only when the turn asked for it. Antigravity gets `--dangerously-skip-permissions`; Codex `approvalPolicy = never` with `danger-full-access`. Show "⚠ no prompts" under the prompt. The Plan lane never skips, and a subagent skips only when its parent does.

## Model catalogs (2026-12-14)

`/model` lists Claude Code's CLI login with the aliases `sonnet`, `opus`, `haiku` and `opusplan`, each gateway's declared models as `ROUTE / MODEL`, and Codex and Antigravity with their default model plus the IDs cached for them in `$XDG_CACHE_HOME/koyori/models-HARNESS.json`. So far only Antigravity fills that cache, from the `availableModels` of its sessions. Any valid typed ID can be used. **All ROUTE models…** fetches the gateway's list in the background through the engine's 15-minute catalog cache. Choosing an undeclared model declares it in `connections.toml`; Ctrl-D removes one, keeping at least one. Only routes in `connections.toml` change; hand-written routes stay as written. `/connect` now writes `list_path = "v1/models"` for every provider but OpenRouter. This revises [Connect](#connect): koyori still writes no key into config, but it now edits declared models in `connections.toml` and writes `agents.toml`. See [gateways](gateways.md#model-catalogs).

## Threads in several projects (2026-12-14)

One session can hold threads in several checkouts. `/project` (leader `P`) lists projects with threads, most recent first, and opens any typed folder as a new thread there, with its own trust, gates and checkout lease (`Store::open_elsewhere`). The agent runs in the thread's folder (`Launch.cwd`). Focusing a thread changes the process cwd to its project, so Files, the Terminal, Diff and the trust question follow the thread on screen, with one instance and one socket per session. On restart the session's threads in every project come back (`Store::session_threads`). The former Projects panel (sessions and worktrees) becomes `/worktrees`.

## /clear (2026-12-14)

`/clear` removes finished-turn notices (Review and Failure cards) from the inbox of every project with an open thread. Gates and proposals stay: they wait for a decision. `d` in the left pane dismisses one notice. Activity records both; turn history is untouched.

## Codex over app-server (2026-12-14)

Drive Codex with `codex app-server`, one supervised process per prompt like the other adapters: `initialize`, `initialized`, `account/read` (a signed-out account fails the turn with a `codex login` hint), `thread/start` or `thread/resume` with `excludeTurns`, then `turn/start`. Run manual and Plan turns with `approvalPolicy = on-request`, `sandbox = read-only` and `approvalsReviewer = user`, and fail the turn unless the reply reports exactly that. M0 noted that `on-request` with a writable sandbox lets edits through without asking; read-only has no writable roots, so every file change and every command that needs more than read access comes back as a request. Answer each once on the review card, accept or decline, never accept-for-session, and keep Codex's automatic reviewer out. Pin a new thread for resume only once a turn has stored its input. Install with `npm install --global --prefix "$HOME/.local" @openai/codex`: a global npm prefix is read-only on NixOS, and discovery searches `~/.local/bin` first. Verified only against a fake app-server (`tests/codex.py`), not a real model turn. See [harnesses](harnesses.md#koyori-codex-adapter-implemented).

## DeepSeek Harness as the fallback harness (2026-12-14)

Drive DeepSeek Harness (`dsh`, deepseek-ai) through its ACP automation server, `dsh --profile acp`, with the Antigravity adapter: one process per prompt, `session/new`, then `session/resume` on later turns, and `session/close` after each turn so it persists the session. Put it last in the default boot order (Claude Code, Codex, Antigravity, DeepSeek Harness), so it runs new sessions when none of the others is installed, as the user asked; Fake remains only for machines with no harness at all. Gateway models still run through Claude Code. Its ACP server has no bypass mode, so skipping prompts means koyori answers each gate-allowed request with allow-once itself and records that in the answer. Its models and reasoning effort are session config options; koyori remembers the models from real turns rather than opening a bare session, which would persist in dsh's session list. Verified only against a fake (`tests/dsh.py`). See [harnesses](harnesses.md#deepseek-harness).

## Effort (2026-12-14)

Each thread has a reasoning effort, saved with it: the CLI's default or `low`, `medium`, `high`, `xhigh`, `max`, Claude Code's `--effort` levels. Ctrl-T steps it, as opencode's variant key; `/effort` lists it. Each harness gets the nearest level it offers: Codex from the model's `model/list` entry, ACP agents from their `thought_level` (or `reasoning_effort`) option, with a note in the answer when the level differs. New threads copy the current thread's effort; a roster agent's `effort` applies to the threads and subagents that start on it.

## Clearing the left pane (2026-12-14)

`X` in the left pane, leader `X` or `/nuke` asks, then clears finished notices from every open project's inbox and archives every finished thread: its session name gets a suffix, so it is neither restored nor listed and its number is free, while its history stays. The open thread goes too, as the user asked later the same day; a fresh thread opens in its place under the same number (thread 1 is the session itself). Anything running, queued, waiting on an approval or gate, holding a draft or a live local shell stays, with the parents of those, and so does an open thread with no turns yet, which is already clear; threads bound to a Neovim session are skipped. With one project in Recents the left pane leaves out the project name.

## Vim keys inside Vim and Neovim (2026-12-14)

Inside a Neovim terminal (`$NVIM`) or Vim's `:terminal` (`$VIM_TERMINAL`), turn Vim editing on by default (an explicit `vim = false` wins) and keep koyori's keys out of Vim's way, as the user asked ("the insert would be using the one from vim … the controls don't conflict with vim"); they chose Vim keys in koyori's own prompt over editing every prompt in a Neovim buffer. Esc steps Insert → Normal on the prompt → reading mode, now for all Vim editing (it used to leave Insert straight for reading mode). In Insert inside Vim, keys that mean something else in Vim's Insert mode do nothing: readline moves, Ctrl-T, Ctrl-P outside popups and the Ctrl-X leader. Space is the leader from Normal, Ctrl-C leaves Insert and never clears or quits, and `:q` quits. The Neovim plugin maps `<Esc>` to itself in koyori's terminal buffer, since a common global terminal `<Esc>` mapping would otherwise swallow it. Tab keeps switching lanes in Insert: a chat prompt has no use for a literal tab. `tests/vim.py`, `tests/composer.py`, `tests/embedded.py` and `tests/palette.py` cover it.

## Reasoning in the transcript (2026-12-14)

Record the agent's reasoning when its CLI reports it (Claude Code's `thinking` deltas and blocks, Codex's completed `reasoning` items, preferring the summary, and ACP `agent_thought_chunk`s) as answer lines starting with `∴ `, whole lines as they complete and always before the text or tool line that follows. Show them as their own block, apart from tool calls and text, in Koyori's colors: a dotted plum bar, a light-pink diamond on the block's first row and lavender italics. Tool rows turn pink while running and keep the purple tool with a light-pink target; text keeps the terminal's color. Subagent results leave reasoning out. ACP tool rows get a verb for their kind ("Read", "Run") unless the agent's title starts with a capital.


## Sessions side by side, switched live (2026-12-15)

The user asked for a session list, then for sessions to be independent of the launch and live, as in opencode: several sessions, switching applied at once. So one koyori holds several sessions. `/sessions` (`<leader>` S; `s` would take Vim's `ss` and `sn`) lists every session from the database, archived threads and Neovim sessions left out: the one on screen first, then the others open in this koyori, then the rest by latest activity, with its latest prompt, thread count, project and age. A name that isn't taken starts a new session in the open thread's project; an existing one opens in the project of its thread 1, wherever koyori was launched. Enter swaps the whole deck on screen, keeping the terminal's editor bridge, palette and pane choices. Sessions left behind keep advancing every tick: their turns run, subagents dispatch, and the status row and quit prompt count them. Each open session claims its own lock and socket, so it answers `status`, `tail` and its agents' `delegate` calls as itself, and its children get its `KOYORI_SESSION`. A process now shares a checkout lease among its sessions, as among one session's threads; another process still can't take it, and a session locked by another koyori is marked and refused. Sessions stay open until quit. Verified with fakes in `tests/sessions.py`.
