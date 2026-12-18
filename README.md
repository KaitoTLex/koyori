# koyori

> **NOTE**: This is written by agents for agents, or developing clankers. There is truely no limit to the larp. Use at your own caution and if something breaks and you open an issue I will most likely dispatch the latest open weight model to fix it. 

A terminal workspace for the coding agents you already have (OpenCode, DeepSeek Harness, Claude Code, Codex and Antigravity), with an agent of its own, [Direct](#direct-koyoris-own-agent), that runs on the models you already have, modelled on opencode's TUI and T3 Code's threads and subagents, in Hakui Koyori's pink and purple.

## Quick start

```sh
cd ~/code/my-project
nix run github:kaitotlex/koyori#koyori
```

- **One koyori for every repo.** As opencode's, `koyori` attaches to a background service, started on first use: run `koyori` in another repository, or open a float from Neovim, and it is another window onto the same koyori. The left pane lists every repository's threads, and quitting a window leaves its work running. See [the service](#the-service).
- **It finds your agents.** OpenCode (`opencode`), DeepSeek Harness (`dsh`), Claude Code (`claude`, or the `[claude] path` from config), Codex (`codex`) and Antigravity (`agy`), each from `~/.local/bin`, its installer's own folder (such as `~/.opencode/bin` or `~/.claude/local`), then `PATH`. They form the [boot order](#agents-and-boot-order): #1 starts the session, the rest take subagent work. **Direct runs first**: koyori's own agent, on Claude Code's or OpenCode's models (the CLIs used as plain model pipes, with their own logins) or an API key you added with `/connect`; then **OpenCode**, **DeepSeek Harness**, Claude Code, Codex and Antigravity, when they are installed. `koyori harness` lists what it found, in that order. With nothing to run it starts **Fake**, an offline demo that echoes your prompt.
- **Type and press Enter.** The prompt has focus from the start. Shift-Enter adds a newline in kitty, foot, ghostty, alacritty and WezTerm (koyori turns on their keyboard protocol); Ctrl-J and Alt-Enter work everywhere.
- **The first send in a folder asks once** whether to trust it: `y` trusts and remembers the folder, `n` or Esc keeps your draft unsent. `--trust-workspace` trusts for one run without asking.
- **Ctrl-P** opens the command palette, **`/`** starts a slash command (`/model`, `/agents`, `/connect`, `/new`, …), **Ctrl-X** opens the leader menu (so does Space in an empty prompt).
- **Tab** switches the prompt between **Build** (green), **Plan** (pink: plan without edits) and **Docs** (purple: explain what is being built).
- **Ctrl-T** steps the agent's [effort](#effort) from the CLI's default through `low`, `medium`, `high`, `xhigh` and `max`.
- **`@agent task`** dispatches a [subagent](#subagents) in its own thread; `@` lists the agents.
- **`/sessions`** (Ctrl-X S) lists your [sessions](#sessions) and switches between them live; the one you leave keeps running.
- **`/overseers`** (Ctrl-X O) is the [overseers board](#overseers): every project's orchestrator in one place, its state, subagents and latest answer. Write to one, or mark several and write to all, without leaving where you are; `n` opens another folder as a new session.
- **`/instructions`** (Ctrl-X I) edits the [instructions](#instructions) koyori sends ahead of every prompt: one text for every orchestrator, one for the agents they dispatch, and per-project additions, kept in koyori's config folder.
- **Wide terminals** show the [Inbox and Recents](#side-panes) on the left and the session's model, effort, context, cost and speed on the right; Ctrl-X h/l moves there.
- **Esc** switches to reading mode with a few Vim keys: `j`/`k`, Ctrl-D/Ctrl-U, `gg`/`G`, and Space as the leader. `i` or Enter goes back to the prompt.
- **Inside Vim or Neovim** the prompt uses [Vim keys](#inside-vim-or-neovim): Esc goes to Normal on the prompt, Esc again to reading mode, and koyori's own keys stay off what Vim's Insert mode uses.
- **`/connect`** (Ctrl-X c) installs a harness CLI or adds an API provider, used by Direct and through Claude Code: OpenRouter, Bifrost, DeepSeek, Moonshot (Kimi), Z.ai (GLM) or any Anthropic-compatible endpoint. **`/model`** (Ctrl-X m) [switches](#models) the thread to any harness and any model it offers (OpenCode's providers, DeepSeek's models, Claude Code's login and gateways, Codex, Antigravity, Fake); a switch the thread's session can't follow continues in a new thread with the conversation.
- **Ctrl-C** stops a running turn, else clears the prompt (↑ brings it back); press it twice on an empty prompt to quit the window (its work goes on in the service).

`--harness direct|opencode|dsh|claude|codex|agy|fake`, `KOYORI_HARNESS` or config `harness` override the boot order; the harness asked for runs as the roster's agent for it. `--dangerously-skip-permissions` (or the setting of the same name) lets agents act without asking; see [permissions](#permissions). History is plaintext in private local SQLite; do not type secrets into prompts. The agent CLIs also keep their own session files.

## Keys

| Prompt | |
|---|---|
| Enter | send; while the agent works, queue |
| Ctrl-J, Alt-Enter (Shift-Enter, Ctrl-Enter where reported) | newline |
| ↑ ↓ | move between lines; at the first/last line, prompt history |
| Ctrl-C | stop the turn · clear the prompt · twice to quit |
| Ctrl-P · `/` · Ctrl-X | command palette · slash commands · leader menu |
| Tab · Shift-Tab | next · previous lane: Build, Plan, Docs |
| Ctrl-T · Ctrl-Alt-T | next · previous [effort](#effort) |
| `@` | agent popup; `@agent task` dispatches a subagent |
| Space (empty prompt), Shift-Space (where reported) | leader menu; a key that is not bound is typed instead |
| Ctrl-A Ctrl-E · Ctrl-B Ctrl-F · Alt-B Alt-F | line start/end · character · word |
| Ctrl-K Ctrl-U · Ctrl-W Alt-D · Ctrl-D | kill to line end/start · kill word before/after · delete character |
| PageUp PageDown | scroll the transcript |
| Esc | reading mode |

In the `/` and `@` popups Enter runs or completes, Tab completes, ↑/↓ or Ctrl-P/Ctrl-N choose and Esc hides them. Keys are drawn in their own color everywhere, so hints read as `key what`.

| Reading mode (after Esc) | |
|---|---|
| `j` `k`, ↓ ↑ | scroll a line |
| Ctrl-D Ctrl-U · Ctrl-F Ctrl-B, PageDown PageUp | half page · page |
| `gg` `G`, Home End | top · bottom |
| `i` `a` `o`, Enter | back to the prompt |
| Space (or Ctrl-X) | leader menu |
| `:` | command line; Tab completes action names |
| `gt` `gT` | next · previous thread |
| Ctrl-T | next effort |
| Ctrl-W `v` `s` · `h` `j` `k` `l` · `c` `=` | split beside/below · focus · close view, equalize |

Leader menu: Ctrl-X in the prompt, Space while reading. A popup lists the choices; Esc cancels.

| Key | Action | Key | Action |
|---|---|---|---|
| `n` | new thread | `f` | files |
| `m` | model or harness | `g` | git diff |
| `A` | agents and boot order | `t` | terminal |
| `@` | dispatch a subagent | `r` | review the pending approval or question |
| `h` `l` | left · right pane | `x` | interrupt, and its subagents |
| `j` `k` | pane below · above | `P` | open another project |
| `b` | show or hide the side panes | `?` | all keys |
| `c` | connect | `q` | quit |
| `e` | edit the prompt in `$EDITOR` | `i` | inbox board |
| `p` | command palette | `o` | todos |
| `d` | Docs lane | `a` | activity |
| `X` | clear the left pane | `w` then `n t T h j k l v s c =` | threads and windows, as Ctrl-W |
| `S` | sessions: switch, or start one | `O` | overseers board: every project's orchestrator |
| `I` | instructions sent ahead of prompts | | |

Full Vim editing of the prompt is [opt-in](#vim-editing-opt-in) (and the default inside Vim or Neovim), and reading-mode and leader chords can be [remapped](#configuration). [docs/keys.md](docs/keys.md) has the details.

## Side panes

At 118 columns the **left pane** appears: the **Inbox** (approvals and agents' questions from every thread, gates, proposals, finished and failed turns of other threads) and **Recents**, every thread as a tree, subagents under the thread that started them, grouped under project names when threads span several projects and numbered after it (`#3.1`, `#3.2`). Below them come the threads of every other session open in the [service](#the-service), under their projects and labelled `SESSION #N`, as T3 Code's sidebar shows every project: Enter on one takes the window there, and their approvals join the inbox. Each row shows a live status (opencode's braille spinner while it works, ◌ queued, ⚠ needs you, a pink • for work you haven't looked at, ✓ done, ✗ failed), the agent and how long it has run. The pane is a raised panel, as opencode's tab rail, and its rows animate as opencode's tabs: a working thread's row has soft light sweeping across it with a flash when work starts or stops, and a thread that finishes out of view pulses once, then keeps a pink glow at its left edge until you open it. At 150 columns the **right pane** describes the open thread: title, lane, harness and model, its [effort](#effort), `@agent` and its boot slot, a ⚠ when permission prompts are skipped, **Context** (tokens, % of the model's window, in/out/cached, $ spent, tok/s), **Agents** (this thread's subagents, and the harness's own, such as Claude's Task tool, read-only), **Running** (everything running anywhere, with model and speed), the agent's **Todo** plan and the latest **Docs** entry. Its last row is koyori's name and version, with Koyori herself in pink dots above it when the pane has room.

Ctrl-X h (Space h while reading) focuses the left pane, Ctrl-X l the right one, h/l again or Esc return; narrower terminals open the pane over the conversation, and Ctrl-X b hides or shows them. In the left pane `j`/`k` move, Enter opens (an approval opens its review card), `p` pastes a finished subagent's result into its parent's prompt, `x` stops a thread with its subagents and `d` dismisses a finished notice. `/clear` empties finished and failed notices from the inbox; gates and proposals wait for a decision. **`X`** in the left pane (Ctrl-X X, `/nuke`) clears the whole pane after a `y`/`n` question: the inbox loses its finished and failed notices and every finished thread is archived, so it leaves Recents and does not come back on restart (its history stays in the database). That includes the open thread: a fresh one opens in its place under the same number. Any thread that is running, queued, waiting for you, holding a draft or a running shell stays, with the threads above it, and so does an open thread with no turns yet. In the right pane `j`/`k` pick a section and Enter folds it.

An empty thread opens on Koyori, drawn in pink braille dots after a chibi "ずのー!" illustration, above the name and the prompt, as opencode shows its logo; the largest of three sizes that fits is used, and short terminals skip her.

The conversation reads like opencode's, in its boxes: the prompt box at the bottom is a panel with a `┃` bar in the lane's color, a row of padding above your text and a blank row before the lane, harness and model, ending half a cell lower in a `╹▀▀▀` edge; each message you sent is a raised panel across the conversation with the same bar, padded a row above and below and two cells each side; answered questions come back as a block (`# Questions`, each name above its answer), as opencode shows its tool blocks; the question and approval cards are raised panels with a pink bar; menus and the slash-command popup sit on the same raised surface. The prompt's panel is a step lighter than the messages', as opencode's. Tool calls stay compact rows, approvals and errors inline, and each turn ends in a footer such as `▣ Build · Claude Code · sonnet · 12400 in / 830 out · Completed`. The boxes show in every theme and color depth: koyori asks the terminal for its background and places the panels a visible step from it, 16-color terminals get bright black panels, and a Neovim colorscheme whose float has no background, or a darker one, gets panels raised from its own colors; see the decisions on [textboxes](docs/decisions.md#textboxes-as-opencodes-2026-12-15) and [the terminal's background](docs/decisions.md#boxes-on-the-terminals-own-background-2026-12-15). The agent's reasoning, tool calls and answer are told apart: reasoning (Claude Code's thinking, Codex's reasoning summaries, an ACP agent's thought chunks) sits in its own block as in opencode, under a `⠋ Thinking` header whose braille spinner turns while the agent thinks and which then reads `Thought · 4.2s`, its text muted behind a bar; a tool call shows a pink `⋯` while it runs, then a green `✓` or red `✗`, its tool in purple and its target in light pink; the answer keeps the terminal's own text color, with pink headings, teal bullets and yellow code. While an agent works, opencode's knight-rider scanner runs at the bottom, eight cells sliding back and forth in the lane's color with a fading trail, beside the elapsed time and speed. The scanner, the spinners and the tab pulse are ports of opencode's own code, frame for frame; see the [decision](docs/decisions.md#opencodes-animations-11-2026-12-15).

## Lanes

Tab cycles the prompt through three lanes; the bar and the label under the prompt take the lane's color.

- **Build** (green) is the normal turn: the agent reads, edits and runs commands as permitted.
- **Plan** (pink) sends a short plan note ahead of your prompt and declines anything that would edit files or run commands, so the answer is a plan. It never skips permission prompts. Tab back to Build and ask it to carry the plan out.
- **Docs** (purple) shows the [Docs](#docs) pages in the conversation area and sends your prompt to the Docs companion instead of the agent. On wide screens Docs keep running beside Build in the right pane.

`/build`, `/plan` and `/docs` (Ctrl-X d) switch directly. Each thread keeps its lane.

## Agents and boot order

The roster is a boot order, as in a BIOS: **#1** runs a new session's first thread and **#2 onward** take subagent work in order (with one agent, #1 does both). Without `[[agents]]` in your config the roster is **Direct** (when it has a model to run: Claude Code or OpenCode installed, or a `/connect` route), then every installed harness in the order **OpenCode, DeepSeek Harness, Claude Code, Codex, Antigravity**. New threads keep the agent of the thread you start them from, and a reopened thread keeps its own unless you pass `--harness` or `--route`. Agents that are off, not installed, or whose gateway route is gone are skipped. `/agents` (Ctrl-X A) opens it:

| Key | |
|---|---|
| `j` `k` · `J` `K` | select · move up or down the order |
| Space | turn an agent on or off |
| `m` | pick its harness model or a gateway model (any model the gateway lists) |
| `s` | its own permission setting: inherit, skip, ask |
| `e` · `E` | its [effort](#effort): next · previous level |
| `a` · `d` | add (pick a harness) · remove |
| `-` `+` | subagents running at once (1-8) |
| `!` twice · `t` | skip permission prompts for every agent · the delegate tool on or off |
| Enter | use this agent for the current thread |

Every change is saved to `~/.config/koyori/agents.toml` at once. Several agents may share a harness, e.g. `claude` on the CLI login and `claude-or` on an OpenRouter model, `oc` and `oc-glm` on two of OpenCode's models (`harness = "opencode"`, `model = "bifrost/openrouter/z-ai/glm-5.3"`), or `direct` and `direct-or` on two Direct models (`harness = "direct"`, `model = "openrouter/anthropic/claude-sonnet-4.5"`). Enter on an agent switches the thread as [`/model`](#models) does.

## Subagents

As in T3 Code, a subagent is a thread of its own: it has its own prompt, its approvals arrive in its thread and in the inbox, and its result goes back to the thread that started it.

- **`@agent task`** in the prompt starts one. `@codex @agy fix the flaky test` runs the same task on two agents; each line that starts with `@` is a separate task; `@any` takes the least busy agent (boot order breaks ties). A disabled agent must be turned on before you name it. `@` opens a popup of agents, and Ctrl-X @ (`/subagent`) a picker.
- **Queue:** at most `max_subagents` (default 3) run at once; the rest wait, shown ◌ in the left pane.
- **Fallback:** a subagent whose agent fails moves on to the next ready agent in boot order that it has not tried.
- **Results:** a finished subagent shows ✓ and lands in the inbox; `p` on it pastes the answer into the parent's prompt.
- **Stop:** interrupting a thread (Ctrl-C while it runs, Ctrl-X x) also stops its subagents.
- **Permissions:** a subagent never gets more than its parent; it skips prompts only if both allow it.
- **The agent can delegate too.** With `delegate = true` (default) koyori gives each Direct, OpenCode, DeepSeek Harness, Claude Code, Codex and Antigravity turn its own MCP server, `koyori`, with the tools `delegate` (run tasks on subagents in parallel and wait for their answers), `check` and `agents`, plus `propose_todo` and `decision` for Claude Code, whose stream koyori records them from. Subagents can delegate once more; deeper nesting is refused. The server only reaches this koyori instance, with a per-instance token.

## Instructions

Standing instructions make every project's orchestrator, and every agent it dispatches, work the same way: how to split work, which agents to hand what, the tests to run, what a report says. koyori sends them ahead of **every prompt** of a thread, not only its first, so a change applies from the next prompt and survives a CLI compacting its context. They live in koyori's config folder, never in a repository:

```
~/.config/koyori/instructions/          ($XDG_CONFIG_HOME/koyori/, or instructions_dir)
  orchestrators.md                       every project's orchestrator
  agents.md                              every dispatched agent
  projects/NAME-HASH/orchestrator.md     this project's orchestrator, after the shared one
  projects/NAME-HASH/agents.md           this project's agents, after the shared one
  projects/NAME-HASH/path                the project's canonical path
```

`NAME-HASH` is the project folder's name and a hash of its canonical path, such as `koyori-3f9a1c2e`; its `path` file maps it back. **Orchestrators** are the threads you start (depth 0: a session's #1, `/new`, `/project`); **dispatched agents** are subagents, whether `@agent`, `/subagent` or an orchestrator's `delegate` tool started them, and get their texts ahead of their task. HTML comments (`<!-- … -->`, several lines too; an unclosed one runs to the end, as Markdown reads it) are never sent, and a file with nothing else sends nothing. Each text sends at most 16 KiB.

`/instructions` (Ctrl-X I, or `I` on the [overseers board](#overseers) for that row's project) lists the four texts that apply to the thread's project, each with `not set`, `empty` or how many characters it sends. Enter edits one in `$VISUAL` or `$EDITOR` in the window's own terminal (inside Neovim, in a float of the parent editor, as Ctrl-X e edits the prompt); a new file starts from a template of comments that explains what goes where and how to steer dispatching. Nothing is written when the editor changes nothing or fails, and a symlinked file (say, one Home Manager manages) is left alone. `instructions_dir = "/abs/path"` in any config layer, `$KOYORI_CONFIG` included, moves the folder.

The block goes first in the prompt, ahead of a subagent's brief, a [switch](#models)'s carried context, the Plan note and your words:

```
[koyori instructions] Standing instructions from the user, set in koyori for every orchestrator and for this project. They apply to this turn and every other.

## For every orchestrator
…

## For this project's orchestrator (/home/me/code/app)
…
[end of instructions]

```

The transcript keeps your own prompt and notes `(instructions for every orchestrator and this project went ahead of this prompt)` in the turn. The right pane names the texts that apply (`✎ instructions shared + project`), and `status` reports them as `instructions`. Every harness gets the block through the same prompt; the offline Fake ignores it, as it ignores effort.

## Permissions

By default agents ask before editing files or running commands, through koyori's review card. To let them act without asking, use `--dangerously-skip-permissions` for one run, `dangerously_skip_permissions = true` in config, `!` twice in the Agents screen, or `/permissions` for one thread (it asks y/n first; run it again to ask again). Claude Code then runs in `bypassPermissions` mode, Antigravity with `--dangerously-skip-permissions` and Codex with `approvalPolicy = never` and full access. Direct (koyori's own agent), OpenCode's and DeepSeek Harness's ACP servers have no such mode, so koyori answers their permission requests itself, allowing each once (the answer says `Allowed once … · skipping prompts`); project gates still hold back what they block. OpenCode on its own allows everything, so when prompts are not skipped koyori adds two rules for the turn (through `OPENCODE_CONFIG_CONTENT`, after any of yours) that make its file edits and shell commands ask; rules you set for one OpenCode agent and approvals you saved as "always" in OpenCode still apply. A ⚠ under the prompt and in the right pane shows it. Only do this in folders and with agents you trust. Skipping prompts never answers an agent's [questions](#questions) for you.

## Questions

Claude Code (its AskUserQuestion tool) and Codex (request_user_input) can stop mid-turn to ask you something, such as which approach to take. The turn waits; the banner above the prompt shows `HARNESS asks · …` and the question joins the inbox. Leader `r` opens the question card: pick a choice with ↑↓ and Enter (or its number), toggle with Space where several may be picked, or go to **Other** and type your own answer; ←→ moves between questions, `X` declines, Esc closes the card and keeps your answers for later. After the last question the card shows every answer and `y` sends them. Questions are asked in the Plan lane and when permission prompts are skipped too. Codex offers the tool outside its own Plan mode only with its `default_mode_request_user_input` feature, which koyori turns on for its threads; a secret Codex question shows as dots and stays out of the transcript. Direct, Antigravity, DeepSeek Harness and OpenCode have no such tool over ACP (OpenCode's needs a form koyori doesn't offer); they ask in their answer instead. See [keys](docs/keys.md#question-card).

## Projects

`/project` (Ctrl-X P) lists the projects you have worked in and opens any folder you type (`~/code/other`): a new thread starts there with its own trust, gates and checkout, and the agent runs in that folder. Threads of every project in the session come back on restart, grouped by project in the left pane. Files, the terminal and diffs follow the thread you are looking at. `/worktrees` shows this checkout's sessions and Git worktrees.

## Sessions

A session is a set of threads under one name: `--session NAME`, `KOYORI_SESSION`, or the name of the folder you launch in. `/sessions` (Ctrl-X S, Space S while reading) lists every session: the one on screen first, then the others open in this koyori, then the rest by latest activity, each with its latest prompt, thread count, project and age. Typing filters by name or prompt; a name that isn't taken offers **New session NAME**, which starts in the open thread's project. Enter switches **live**: that session's threads, Recents and inbox take the screen, and an existing session opens in its own project, wherever you launched koyori. The right pane names the session above the thread.

The session you leave keeps running: its turns go on and its subagents still dispatch. The status row says `1 working in NAME`, or names a thread that needs you (`NAME #2 needs review`, `NAME #1 completed`). A finished turn of another session in the same project shows in the inbox as `finished · NAME #1`, and Enter there switches to it. Sessions in one project share its checkout inside one koyori, as its threads do, so their files are **not isolated**; another koyori still can't take that checkout. Each open session has its own control socket and its agents get its own `KOYORI_SESSION`, so `koyori --session NAME status` and `koyori ls` see every one. A session open in another koyori (a `--standalone` one) is marked `in another koyori` and stays there. Sessions stay open as long as the service runs; a standalone koyori keeps them until you quit, and quitting asks first while any of them is working. Neovim editor sessions are not listed and don't switch.

## The service

koyori runs as opencode does: one background service per user owns every session, thread and agent, and every `koyori` you start is a window onto it.

- **Started on first use.** The first `koyori` (or Neovim float) starts the service in the background, detached from its terminal ("Starting koyori service…"), and attaches. Every later one attaches to the same service, from any folder.
- **Every repository from one place.** `koyori` in a folder opens that folder's session, as before. Windows in other repositories show their own, and the left pane lists the threads of every session open in the service under their project, labelled `SESSION #N`: Enter on one takes the window there, and their approvals and questions join the inbox. `/sessions` switches too.
- **Windows of their own.** Several windows can show one session (say `koyori` twice in one repository, or a terminal and a Neovim float): each keeps its own prompt, open thread, mode, scroll and panes, while the threads, their turns and queues are shared and update live in all of them.
- **Quitting detaches.** Ctrl-X q, `:q` or Ctrl-C twice closes the window without stopping anything, and says so: `koyori keeps working in the background · 1 turn running` and `Continue  koyori --session NAME`. Closing the terminal does the same. Open `koyori` again to come back.
- **Neovim too.** A koyori.nvim float is one more window onto the service: it opens the project's session, the one a terminal there shows, with its own palette and editor bridge. `:KoyoriNew`, `:KoyoriReopen` and `:KoyoriClaude` sessions stay the float's own and close with it. See [Neovim](docs/neovim.md#floats-are-windows-onto-the-koyori-service).
- **Your terminal runs your tools.** `$EDITOR` (Ctrl-X e) and `/connect`'s installers run in the window's own terminal; colors, Vim editing and `NO_COLOR` follow each window's terminal.
- **Restarts and versions.** If the service restarts or stops unexpectedly, windows show "Restarting service…" and come back to their session; interrupted turns stay interrupted. A `koyori` from a newer build replaces an idle service, as opencode does; while turns run it attaches and asks you to restart later.

| Command | |
|---|---|
| `koyori service status` | whether it runs, its sessions, windows and running turns (JSON) |
| `koyori service start` | start it unless it runs |
| `koyori service stop [--yes]` | stop it; asks first while turns run, `--yes` interrupts them |
| `koyori service restart [--yes]` | stop and start it; windows reconnect |
| `koyori service run` | run it in the foreground, e.g. under a supervisor |

The service keeps the environment of the shell that started it, as opencode's: after changing `PATH` or an API key such as `DEEPSEEK_API_KEY`, run `koyori service restart` from that shell. Launch flags apply to the session a window opens and last as long as the service: `--trust-workspace` trusts that folder until the service stops (still without writing it down), `--dangerously-skip-permissions` skips prompts in that session, and `--harness`, `--route` and `--checkpoints` take effect when the window opens a session that isn't open yet. The service logs to `$XDG_STATE_HOME/koyori/service.log`. `--standalone`, or `service = false` in config, runs koyori in its own process as before: its work ends when it quits. Nothing listens on the network: windows reach the service through a private Unix socket (`$XDG_RUNTIME_DIR/koyori/service/tui.sock`, 0600, peer UID checked), and sessions keep their control sockets, so `koyori status`, `ls` and `tail` work as before.

## Overseers

One koyori oversees every project: `/overseers` (Ctrl-X O, Space O while reading; at any width) shows each project's **orchestrator** across every session open in koyori, as T3 Code's sidebar lists every project. A project's orchestrator is the first thread you started in it, #1 in a session's own project; the agents it dispatches are its subagents. Each row is a panel: the session, thread and project path; its state (idle, working with its time, needs review, asks a question, failed, interrupted) and how long ago it last moved; its agent, harness and model; its subagents (running, queued, done, failed, those that need you); prompts waiting for it; which [instructions](#instructions) go ahead of its prompts; its latest prompt and the end of its latest answer, or what it asks. Below them, **Recent** lists sessions no window has open, latest first.

| Key | |
|---|---|
| `j` `k`, ↓ ↑, `g` `G` | move |
| Space · `*` | mark a row (the cursor moves on) · mark all, again none |
| Enter, `i`, `a` | write to the marked rows, else to the one under the cursor |
| `o`, `l`, → | go there: the window opens the row's thread, in its session |
| `r` | review its pending approval or question, or a subagent's |
| `x` | stop its turn and its subagents |
| `n`, `+` | open a folder as a new session: type a path, Tab completes, Enter opens |
| `I` | the row's project's [instructions](#instructions) |
| Esc, `q` | close |

Writing happens in the prompt box at the bottom, as in a thread: Enter sends, Ctrl-J (Shift- or Alt-Enter) adds a line, Esc goes back to the rows keeping the text, Ctrl-C clears it. The prompt goes to each orchestrator as if typed in its thread (never a command or a dispatch), with its instructions, and it may then dispatch agents with its own tools. An orchestrator that is working gets it after its turn: the prompt **waits** (`1 waiting` on its row) and goes out by itself when the turn completes, one per turn; after a failed or interrupted turn the waiting prompts move to its queue for `/dequeue` instead. A folder not trusted yet is asked about once (`y` trusts it and sends). Writing to a Recent row opens that session in koyori first. The window stays where it is; `o` takes it to the thread.

From a script, or an agent driving koyori from a shell:

```sh
koyori overseers                                    # every orchestrator, its state and subagents (JSON)
koyori --session app action prompt '{"text":"Run the tests and report"}' --id run-1
koyori --session app action answer '{}'             # the orchestrator's last turn: prompt, answer, state
koyori --session app tail --after 0                 # when turns start and finish
```

`prompt` and `answer`, and the prompts and answers in `koyori overseers`, need `remote_prompt = true` in config. A prompt answers `sent` with its turn, or `queued` behind a running one; a retry with the same `--id` gets the same receipt. See [control](docs/control.md#overseers).

## Threads and splits

While reading, `Space n` (Ctrl-X n in the prompt, or `/new`) creates a thread and `gt` / `gT` (`/next`, `/previous`) cycle. `Ctrl-W v` (`/vsplit`) starts an empty thread beside this one; `Ctrl-W s` (`/split`) puts it below. `Ctrl-W h/j/k/l` focuses a neighbor, `Ctrl-W =` keeps equal sizes and `Ctrl-W c` removes the focused view, not the thread. In the prompt, or where Ctrl-W is intercepted, use the leader then `w` and the same suffix, e.g. Ctrl-X w v. New threads inherit the current harness and route and open in the mode you were in; switching threads keeps reading or typing. At 45 columns the same navigation works with one visible pane. Escape out of reviews or Docs before switching. The other pane is a live preview, not a second input target.

`/handoff` (or `:handoff`) copies excerpts of the latest finished turn into an editable draft in a new Fake thread, with the prompt focused. Inspect it for sensitive material and untrusted instructions before picking a harness with `/model` or sending. No session, permission, approval or queue is transferred. A [switch](#models) that needs a new thread does this by itself, for the last few turns, and sends them ahead of the new thread's first prompt. The top row names a background thread that needs you (`#2 needs review`, `#2 completed`) and counts running ones. Ctrl-X r reviews only the focused thread's request; Ctrl-C or Ctrl-X x interrupts only that thread. Quit asks first if any turn is live, in any open session.

One checkout lease per project, up to 32 threads per session (subagents included), one turn each. Threads in one checkout share files: parallel writes and overlapping checkpoint snapshots are **not isolated**. Give conflicting work its own checkout (`/worktree`, then `/project`). Session restart reloads turn histories and each thread's agent, model, effort, lane, permission setting and subagent tree, but not queues, splits or unread indicators. Interrupted work never resubmits. Threads are retained, not deleted: `X` in the left pane only archives finished ones out of the list; start a fresh session with `/sessions` if needed. `status` includes numbered background summaries, not their drafts. No desktop notifications.

### Work draft recovery (off by default)

To opt in for **all sessions** of one canonical project, add this to the trusted `$XDG_CONFIG_HOME/koyori/gates.toml` (default `~/.config/koyori/gates.toml`) and restart. Follow [gate file permissions](docs/gates.md). Keep config and state outside the project; no symlinked config paths. This does not grant CLI trust.

```toml
[projects."/home/me/project"]
durable_drafts = true
```

`Draft:disk` saves Work text (including pasted or editor context) and UTF-8 cursor after edits, per thread. Try `koyori --session daily`, type two lines (Ctrl-J between them), Ctrl-X q, then reopen the same project and session: the draft is back in the prompt. Enter submits; Esc then `:discard` clears the focused draft including undo. Restored slash text is literal. No auto-send or retry. Use `:KoyoriNew daily` then `:KoyoriReopen daily` for a **separate** named Neovim session (choose an unused name).

`Draft:RAM` marks input typed while the agent works, dequeued prompts and review/board replies; use `:discard` to start fresh. Queues, decisions, trust, Docs input and terminal input are not saved as Work drafts. A gate refusal or rolled-back submission retains the draft. Committing the turn removes it even if the provider subsequently fails. Turning recovery off hides existing rows; discard or submit in each thread to remove them. Storage failure can stop the app; reopen to inspect the last commit.

Private local SQLite (0700 directory, 0600 files) is **plaintext**, not secure deletion. WAL, backups and same-user processes may retain or read content. Never type credentials into Work. Prefer stable sessions: random editor launches can leave inaccessible drafts.

## Docs

Docs is the purple [lane](#lanes): Tab to it, or Ctrl-X d (Space d while reading), `/docs` or `:toggle-docs`; the same keys go back to Build without stopping the worker. The pages replace the conversation; press Esc first to use their keys, `i` to type again.

- `1` Now shows this thread's state and goal. `2` Walkthrough shows the latest 200 completed turns across the project, newest first.
- `3` Map shows recent file references and import or module evidence. Use `[` and `]` to select a reference. Press `e` to check the current file and read from that line, Esc to close it. Use `j/k` to scroll. `z` cycles normal, teach and skim.
- `4` Ask: in the Docs lane the prompt asks only the companion and the answer shows here. `t` previews the answer for Mine. `y` adds the todo. No automatic worker send or steer.

By default, Docs shows evidence only. No model CLI qualifies. To enable the **offline test fixture** in personal configuration:

```toml
[docs]
harness = "fixture"
route = "offline"
model = "extract"
effort = "low"
tokens = 10000
# prompt = "Explain the purpose, fit, reading order and risks. Cite file:line. Say when unsure."
```

The fixture extracts text, not model reasoning. It receives the prompt but cannot interpret custom instructions. The budget counts one fixture token per UTF-8 byte of payload. Koyori reserves the input plus 480 output bytes before each request. It stores actual use per project. Unknown usage freezes dispatch. The meter shows use and remaining allowance.

Opening Docs catches up in finish order. Each completed turn adds one durable entry and Map revision, even if the budget only permits evidence. Token deltas never trigger generation. File references come from bounded reports and the latest available turn checkpoint. Map uses current file snapshots, not historical source. Local state can contain sensitive excerpts.

Only the fixed Linux child runs. Before input, it closes other descriptors, installs a seccomp allowlist and verifies denials. It cannot open files, create sockets, signal the worker or execute programs. Failure leaves evidence available. It runs while Docs are on screen (the lane, or the right pane); leaving them or losing terminal focus reaps the companion. Focus restoration catches up again. An editor must deliver focus events for hide detection.

## Project controls

Open these with the leader (Ctrl-X in the prompt, Space while reading) or a slash command; Esc returns to where you were. `j/k` browse, Enter opens detail. These panels never send a prompt or answer a permission request.

| Open | Controls |
|---|---|
| `f` · `/files` | `f` or `/` filter, Enter apply/open, `h` parent, `r` refresh. In text preview `h/l` pan, Esc back. `@` inserts a reference in the prompt. |
| `t` · `/terminal` | Browse only on open. `+` starts a **real local shell** in capture (absolute Bash `$SHELL` required); in an untrusted folder `+` asks to trust it first. Ctrl-] then `.` leaves capture. Enter recaptures, `j/k g/G` scroll, `x` then `y` closes. Esc hides without closing. |
| `o` · `/todos` | `1` Mine: `+` add, `e` replace title, `t` replace tag (empty clears), Enter save. `J/K` reorder, `x` done/reopen, `s` then `1/2/3/4` todo/doing/blocked/done. `*` marks links to this thread; `L` links it, Enter lists sessions. New items link to their source. `2` current thread's last reported plan: read-only, `p` copies an item to Mine. |
| `i` · `/inbox` | `[`/`]` browse. Enter opens evidence; scroll to the end. In proposal detail only, `A` accepts into Mine and `X` rejects. `m` acknowledges review/failure detail, never retries. Live approvals use the separate `/review` flow. |
| `a` · `/activity` | Newest first, 200 recent events. `t` exact session or `f` detail substring (including paths), Enter apply, `c` clear. Enter for evidence, `m` acknowledges through that event project-wide, independently of Inbox. |

Project = canonical working directory; sessions share Mine, activity and unresolved reviews/proposals. One active checkout owner as before. `koyori --session NAME status` reports counts and latest activity label; `inbox` lists pending metadata, not evidence. Both query a running instance without acknowledging anything.

Offline demo: `KOYORI_HARNESS=fake koyori`, Ctrl-X o, `+Check parser` Enter, `s2`, Esc, Ctrl-X a. For the fixture run `python3 tests/organize.py /absolute/path/to/bin/koyori` with a short private TMPDIR. The Claude adapter observes assistant `tool_use` blocks: `TodoWrite` (`todos` with `content` and `status`) and `koyori_propose_todo` or `mcp__koyori__propose_todo` (`title`). Antigravity's ACP `plan` updates and Codex's plan updates are mirrored like `TodoWrite`. These are reported intentions, not proof of execution. koyori's own MCP server (see [subagents](#subagents)) offers `propose_todo` and `decision`. Plain text cannot propose or accept. Review and Activity show bounded command/path evidence, matching tool flags and a separate closing note; no inferred test success or diff statistics. Commands, paths and notes may contain secrets and are persisted locally. No dispatch, auto-export, decision relay or commit tracking in this slice.

### Holds, gates and decisions

koyori queues up to eight prompts in memory while an agent is busy. The queue never drains automatically. In an empty prompt, type `/dequeue` and press Enter. Edit the restored draft before an explicit send. Quitting discards queued prompts.

Configure [project gates](docs/gates.md) outside the workspace before startup. Inbox gate detail uses `A` or `X`, then `y`. Unresolved stops hold sends across restarts. Resolving a gate does not grant a tool request or reverse any changes. Use `/review` separately. Only supported manual requests enforce policy before execution: Claude tool requests, Codex approval requests, and the ACP agents' permission requests (Antigravity, DeepSeek Harness, OpenCode: edits checked as Edit, commands as Bash). Reported operations can trigger detection after the fact. Fake has no harness gates. In Activity, `d` selects decisions and `!` in detail drafts a veto.

## Direct: koyori's own agent

Direct is koyori's own agent loop: koyori's system prompt, koyori's tools and koyori's approvals, on the models you already have, with no harness's agent loop, tools or prompt in between. It leads the [boot order](#agents-and-boot-order) when it has a model to run, and `--harness direct` picks it. Its models are `BACKEND/MODEL`, listed in `/model`:

- **Claude Code** (`claude/default`, `claude/sonnet`, `claude/opus`, …): the installed `claude` as a plain model pipe, `claude -p` with no tools (`--tools ""`), no MCP servers or settings and koyori's system prompt, on your own Claude Code login. A thread with no model picked runs `claude/default`, Claude Code's own default.
- **OpenCode** (`opencode/default`, `opencode/PROVIDER/MODEL`, any of the models `opencode models` lists): `opencode acp` with an agent of koyori's whose rules deny every action, so OpenCode offers the model none of its tools, on your own OpenCode providers.
- **Your `/connect` routes** (`openrouter/MODEL`, `bifrost/MODEL`, `deepseek/MODEL`, …): straight to the provider over HTTP with the key `/connect` saved, OpenAI-compatible chat or Anthropic Messages.
- **Provider keys in koyori's environment** (`openai/MODEL`, `anthropic/MODEL`, `openrouter/MODEL`, `deepseek/MODEL`, `groq/…`, `mistral/…`, `xai/…`, `gemini/…`, `moonshot/…`): `OPENAI_API_KEY` and the like, with `OPENAI_BASE_URL` and `ANTHROPIC_BASE_URL` honored. Export them where koyori starts, then `koyori service restart`.

Codex and Antigravity can't run without their own tools or prompts, so Direct doesn't use them ([why](docs/harnesses.md#direct-koyoris-own-agent)). koyori never reads another app's login or keys: the CLIs keep their own, and HTTP uses only keys you gave koyori.

Its tools: `read`, `list` and `grep` freely inside the project (outside it they ask), `write` and `edit` inside the project and `bash` in it after the review card (`A` allows once, `X` declines; the Plan lane declines them, skipping prompts allows them once), and `agents`, `delegate` and `check` for [subagents](#subagents). The model calls them with tags such as `<tool name="read">src/main.rs</tool>` and gets `<result>` blocks back; the transcript shows the usual tool rows instead. Credential files (`~/.ssh`, koyori's keys, other CLIs' logins) are off limits, and commands run without your API keys in their environment.

The conversation is koyori's, kept in `$XDG_STATE_HOME/koyori/direct` (0600): switching between Direct's models and backends stays in the thread, and each one catches up on what it missed. An error says what to fix: log in with the CLI, or `/connect` the provider again with a valid key. `tests/direct.py` drives it against offline fakes of `claude`, `opencode acp` and an HTTP API; no real CLI, key or inference has run through it. See the [harness notes](docs/harnesses.md#direct-koyoris-own-agent) for the protocol, the tools and the safety rules.

## OpenCode, DeepSeek Harness, Claude Code, Codex and Antigravity: experimental, trusted folders only

Offline Claude demo from this directory (no real Claude, credentials or inference):

```sh
pkg=$(agent-lock nix -- nix build --no-link --print-out-paths "path:$PWD")
agent-lock nix -- nix develop "path:$PWD" -c python3 tests/claude.py "$pkg/bin/koyori"
```

The test drives a controlling PTY with a disposable HOME, private executable and real child pipes. For **your own explicit CLI login session**, review the [M0 protocol evidence](docs/harnesses.md#claude-code) first. This test verifies the packaged binary against an offline protocol fixture, not compatibility with a live CLI. Use a fresh state directory for testing: older readers may not understand new event types. In the trusted workspace with a private runtime directory:

```sh
"$pkg/bin/koyori" harness          # what was found; passive
"$pkg/bin/koyori" harness-doctor   # passive Claude loader check, unlike gateway doctor
"$pkg/bin/koyori" --session work   # asks to trust the folder on the first send
```

Claude print mode skips its own trust dialog, so koyori asks before the first send in a folder (and before Terminal `+`) and remembers a `y` in `$XDG_STATE_HOME/koyori/trusted`; `--trust-workspace` trusts for one run without asking or writing that file. Only trust a CLI, settings, hooks, PATH and project you trust. **Manual does not mean every tool asks.** CLI policy can allow actions without sending koyori a request. Sending can incur charges and modify files. For [per-thread gateway selection](docs/gateways.md#trusted-claude-turns) add `--route NAME --model ID` or pick a route in `/model`.

Type a prompt and press Enter to launch. Enter while working queues another prompt. For a pending request press Ctrl-X r (Space r while reading) or run `/review`. Page the entire escaped request with `j`/`k`; `X` declines, `A` allows once if offered on the last page. Then `y` confirms and `n` goes back; Esc backs out without answering. Ctrl-C or Ctrl-X x interrupts. Quit and reopen in the same directory and session; only another send resumes. While idle, `/model` switches this thread to any harness or model; a thread whose native session is pinned to another harness or route continues in a new thread with its recent turns (see [Models](#models)).

OpenCode (`opencode`, 2.4) runs over the Agent Client Protocol: `opencode acp`, one process per prompt, which starts a private OpenCode server on 127.0.0.1 for that turn (random port and password) and stops with it. It uses your own OpenCode setup: its config (`OPENCODE_CONFIG` and the other `OPENCODE_CONFIG*`, `OPENCODE_DISABLE_*` and `OPENCODE_MODELS_*` variables are passed on), its providers, and their keys from `opencode auth login` or the environment (every `*_API_KEY` variable is passed on, e.g. `BIFROST_API_KEY` for a provider whose `env` names it). koyori creates an OpenCode session on a thread's first turn, `session/resume`s it on later ones (no history replay) and closes it after each turn; it shows in OpenCode's own session list. Text, reasoning, tool rows (`Read src/a.rs`, `Run cargo test`), token use, context and cost stream in. Its models are one long session option: `/model` lists every model `opencode models` prints (any provider, e.g. `anthropic/claude-sonnet-5-5`, `bifrost/openai/gpt-6.2-sol`, `opencode/big-pickle`) and koyori sets the thread's model and [effort](#effort) (the model's variants) with `session/set_config_option`. OpenCode allows everything by default, so unless prompts are skipped koyori adds `edit` and `shell` rules with effect `ask` for the turn (`OPENCODE_CONFIG_CONTENT`, after your own if you set one): file edits and commands open the review card, `A` allows once, `X` rejects, never "always". An authentication error suggests `opencode auth login`. Keys you gave OpenCode's own background service with `opencode service set env` (such as a Bifrost key) don't reach these turns, because `opencode acp` always starts its own private server; export the key in the shell that starts koyori (then `koyori service restart` from it), or sign the provider in with `opencode auth login`. koyori never reads OpenCode's stored credentials itself. `tests/opencode.py` drives the adapter against an offline fake of OpenCode's ACP server; against the real 2.4.3 only `--help`, `opencode models --standalone`, `opencode debug agents --standalone` and the ACP `initialize` handshake were run, and no real inference has run through this adapter. See the [harness notes](docs/harnesses.md#opencode).

Antigravity (`agy`) runs over the Agent Client Protocol: `agy acp --disable-telemetry`, one process per prompt like Claude. Sign in once with `agy login`; an authentication error says so. koyori creates an ACP session on a thread's first turn and loads it on later turns, ignoring the replayed history. Text streams in, tool calls show as `Tool …` lines and plan updates fill the agent plan in Todos. A permission request opens the same review card: `A` answers with the agent's allow-once option and `X` with its reject option; koyori never picks allow-always and offers no client filesystem or terminal. Antigravity uses its own Google login and default model; there are no gateway routes for it. `tests/acp.py` drives the adapter against an offline fake agent; against the real agy only the ACP `initialize` handshake was checked (1.5.30), and no real inference has run through this adapter. See the [harness notes](docs/harnesses.md#acp-common-contract-and-antigravity).

DeepSeek Harness (`dsh`, from deepseek-ai) runs over ACP too, through its automation server `dsh --profile acp`, one process per prompt. Install it with `/connect` (`npm install --global --prefix "$HOME/.local" @deepseek-ai/dsh`, or the desktop app's `~/.local/bin/dsh` shim), and give it a key: `DEEPSEEK_API_KEY` in koyori's environment is passed on, or save one once with `dsh web`; a turn without a key fails and says so. koyori creates a session on a thread's first turn and `session/resume`s it on later ones (no history replay), and closes it at the end of each turn so dsh saves it. Its models and reasoning effort are session config options: koyori remembers the models it offers for `/model` and sets the thread's model and [effort](#effort) with `session/set_config_option`. Permission requests open the review card as for Antigravity. `tests/dsh.py` drives the adapter against an offline fake of the official server; no real dsh has run through it yet.

Codex runs `codex app-server` (JSON-RPC), one process per prompt like the others. Install it with `/connect` (it uses `npm install --global --prefix "$HOME/.local" @openai/codex`, since a global npm prefix is read-only on NixOS) and sign in once with `codex login`; a signed-out turn stops before anything is sent and says so. koyori asks Codex for a read-only sandbox with on-request approvals, so file changes and commands that leave the sandbox come to the review card (`A` allows once, `X` declines); it checks that Codex applied that policy. Model, token use and plan updates are reported; a thread resumes its Codex thread on later turns. `tests/codex.py` drives the adapter against an offline fake; against the real 0.174 binary only the handshake was checked, and no real inference has run through this adapter. See the [harness notes](docs/harnesses.md).

## Models

`/model` (Ctrl-X m) lists every harness in boot order with its models, the one this thread uses marked `current`:

- **Direct** with a group per backend: `claude/default`, `claude/sonnet`, … (Claude Code's login), `opencode/default` and `opencode/PROVIDER/MODEL` (every model `opencode models` lists), `ROUTE/MODEL` for each `/connect` route (its declared models and its catalog), and `openai/…`, `anthropic/…`, `openrouter/…` and the like for provider keys in koyori's environment (their catalogs). Another Direct model, or another backend, stays in the thread: the conversation is koyori's.
- **OpenCode** with every model its configured providers offer, as `opencode models` prints them (in a trusted folder koyori runs `opencode models --standalone`, a private server for that one list, and remembers the models of real sessions).
- **DeepSeek Harness** with the models it offered on earlier turns (koyori opens no bare dsh session, which would stay in dsh's history).
- **Claude Code**'s CLI login and its aliases (`sonnet`, `opus`, `haiku`, `opusplan`), and every connected gateway's models as `route / model`.
- **Codex** and **Antigravity** with every model their CLI offers (in a trusted folder koyori asks Codex's `model/list` and opens a bare Antigravity session to read its models, without sending a prompt).
- **Fake**, then any harness that isn't installed, where Enter offers its installer.

Type any model ID to use it with the current harness (the first one installed, on a Fake thread). Gateway models are listed in full: all of OpenRouter's models appear under it, including its `~vendor/model-latest` aliases, and a list entry koyori can't use is skipped rather than hiding the rest. **All *route* models…** opens the gateway's full catalog (OpenRouter, Bifrost or any route with a model list), fetched in the background and cached for 15 minutes: Enter declares the model in `connections.toml` and switches to it, Ctrl-D removes a declared model, and typing an ID that isn't listed adds it. The same picker sets a roster agent's model from the Agents screen (`m`).

**Switching.** A choice applies from the next turn, and the prompt's info row and the right pane show the harness and model that turn will use (for the default, the model the last turn reported); each turn's footer records the harness and model that actually ran, also when the agent doesn't offer the model asked for (the answer then says which one it used). Another model of the same OpenCode, DeepSeek Harness, Antigravity or Codex stays in the thread and its CLI session. A CLI session can't move to another harness, though (nor, for Claude Code, to another model or route), so once a thread has one, those rows say `new thread`: picking one opens a new thread on it, the notice says so, and the new thread's first prompt goes out behind the old thread's last turns (up to 8, about 16 000 characters, without tool and status lines), marked as context in the turn. The old thread keeps its harness, model and session; `gt` goes back. A session also stays with the executable that made it: after an update moves a CLI (a new Nix store path, say) the thread's next turn says so, and picking the same harness again continues in a new thread the same way. Moving a conversation hands its text to the other harness's vendor.

## Effort

How hard the agent thinks is a per-thread setting. **Ctrl-T** (in the prompt and while reading) steps it through the CLI's default, `low`, `medium`, `high`, `xhigh` and `max`, and around; Ctrl-Alt-T steps back, and **`/effort`** picks from a list. The level shows under the prompt (`Build  Claude Code · opus · high`) and in the right pane, and each turn's footer names it (`▣ Build · Claude Code · opus · high effort · Completed`). A change applies from the next turn.

- **Claude Code** gets `--effort LEVEL`; it takes all five.
- **Codex** gets the nearest level the thread's model lists in `model/list` (`max` becomes `xhigh` on models that stop there), passed as the turn's `effort`.
- **Antigravity** gets the nearest value of the session's `thought_level` option, set with `session/set_config_option`, when the agent offers one.
- **DeepSeek Harness** gets the nearest value of its `reasoning_effort` option (`off`, `high`, `max` for its models), the same way.
- **OpenCode** gets the nearest of the current model's variants (its `effort` option, such as `high` and `max` for Claude models), the same way; a model without variants takes none.
- **Direct** passes it to its model: `--effort` to Claude Code, the nearest variant to OpenCode, `reasoning_effort` (or OpenRouter's `reasoning.effort`; xhigh and max as high) over chat completions, a thinking budget over Anthropic Messages.
- **Fake** ignores it.

When the exact level isn't offered, the answer starts with a note such as `(effort max not offered; using xhigh)`. New threads keep the effort of the thread you start them from. A roster agent can carry its own (`e` in the Agents screen, `effort = "high"` in `agents.toml`): threads and subagents that start on that agent take it, and changing it in the Agents screen also changes the thread running that agent.

## M2 gateway candidate: offline demo

In the pinned devShell, with a disposable HOME and XDG roots, run:

```sh
cargo build --locked --offline
bin=${CARGO_TARGET_DIR:-target}/debug/koyori
KOYORI_CONFIG="$PWD/gateways.toml" "$bin" routes
KOYORI_CONFIG="$PWD/gateways.toml" "$bin" doctor kaoshung
python3 tests/gateway.py "$bin"
```

The example kaoshung route has no probes and makes no requests. Only the Python fixture listens, on ephemeral loopback. **Other `doctor` and `models` selections can make network calls and run configured key helpers.** See [gateway configuration and compatibility](docs/gateways.md); [`/connect`](docs/gateways.md#connect) writes Claude routes for you.

## Demo

From the project root, with a private 0700 `XDG_RUNTIME_DIR`:

```sh
pkg=$(agent-lock nix -- nix build --no-link --print-out-paths "path:$PWD")
KOYORI_HARNESS=fake "$pkg/bin/koyori" --session demo
```

Type `hello world` and press Enter. Watch Working become Completed. Esc switches to reading mode: `j/k` and `gg/G` scroll, `i` or Enter returns to the prompt. Ctrl-X ? lists every key. Ctrl-J adds a newline; bracketed paste is literal. Ctrl-C interrupts; Ctrl-X q quits the window (the service keeps any work going; with `--standalone` it asks y/n during work). A whole prompt like `/help` runs a command; Tab completes on the `:` line. Reopen the same directory and session for history; ↑ recalls earlier prompts. `koyori service stop` ends the demo's service. In another terminal:

```sh
pkg=$(agent-lock nix -- nix build --no-link --print-out-paths "path:$PWD")
"$pkg/bin/koyori" --session demo status
"$pkg/bin/koyori" --session demo actions
"$pkg/bin/koyori" --session demo action hello '{"versions":[1]}'
```

## Vim editing (opt-in)

Add `vim = true` to `config.toml` (inside Vim or Neovim it is on unless you set `vim = false`). Esc in the prompt goes to Edit, Vim Normal on the prompt, and Esc again to reading mode; Ctrl-X v (Space v while reading) also enters Edit. Try `one two three`, Esc, `0dw`, `u`, `v`, `l`, Esc, `A`, `!`, Enter. Visual or pending operator Esc cancels to Edit. In Edit, Tab still switches lanes, Ctrl-T the effort and Ctrl-P opens the commands. Enter sends from Insert, not Edit; Ctrl-X ss sends and Ctrl-X sn inserts a newline from either. The editor includes counts, motions, operators, text objects, Visual/line selections, registers, undo/redo, repeat and literal search. It is not a nested Neovim or a full Vim implementation. Bracketed paste is literal.

### Inside Vim or Neovim

In a Neovim terminal (`$NVIM`) or Vim's `:terminal` (`$VIM_TERMINAL`) koyori turns Vim editing on and keeps its keys out of Vim's way. Everything started from a Neovim terminal inherits `$NVIM`, a tmux or zellij server started there and its panes too, so where the socket names the editor's process (Neovim's default `nvim.PID.N`) koyori only counts it when that editor is one of its ancestors:

- **Esc** leaves Insert for Normal on the prompt; Esc again goes to reading mode; `i`, `a` or `o` come back. The [Neovim plugin](docs/neovim.md) passes Esc through even if you map `<Esc>` in terminal mode; Ctrl-\ Ctrl-N still leaves Terminal mode.
- **Insert is Vim's Insert:** Ctrl-W, Ctrl-U, Ctrl-H, Ctrl-R and Ctrl-J work as in Vim, Enter sends and Space always types. Keys that mean something else there are off: the readline moves (Ctrl-A/E/B/F/K/D, Alt-B/F/D), Ctrl-T (effort; Vim indents), Ctrl-P (commands; Vim completes, though Ctrl-P/Ctrl-N still move through the `/` and `@` popups) and the Ctrl-X leader (Vim's completion keys).
- **Space** is the leader from Normal on the prompt and from reading mode, as with `mapleader = " "`; Tab, Ctrl-T and Ctrl-P work from Normal.
- **Ctrl-C** stops a running turn; otherwise it leaves Insert like Vim's, never clears the draft and never quits. Quit with `:q` (`:` from Normal or reading mode), or the leader `q`.

Set `vim = false` to keep koyori's usual prompt keys inside Vim.

## Configuration

Polled every 200 ms from `$XDG_CONFIG_HOME/koyori/` (`~/.config/koyori/` by default), in order: `config.toml`, sorted `conf.d/*.toml`, `connections.toml` (written by `/connect` and the model catalog), `agents.toml` (written by the Agents screen), `override.toml`, then absolute `$KOYORI_CONFIG`. Later layers win. Invalid candidates leave the last generation in use. No config is loaded automatically from the checkout.

```toml
harness = "auto"   # or "direct", "opencode", "dsh", "claude", "codex", "agy", "fake"; --harness and KOYORI_HARNESS win
vim = false        # true: full Vim editing in the prompt (default inside Vim/Neovim)
theme = "koyori"   # or "terminal" (ANSI accents), "wave", "lotus"
dangerously_skip_permissions = false   # agents act without asking
max_subagents = 3  # subagents running at once (1-8)
delegate = true    # give agents koyori's delegate tool
service = true     # attach to the background service; false: every launch standalone
remote_prompt = false   # true: scripts may prompt orchestrators and read answers (action prompt, answer)
# instructions_dir = "/home/me/dotfiles/koyori-instructions"   # where /instructions keeps its texts

[[agents]]         # boot order: #1 starts the session, the rest take subagent work
name = "oc"
harness = "opencode"
model = "bifrost/anthropic/claude-sonnet-5-5"   # optional: any ID `opencode models` lists

[[agents]]
name = "claude"
harness = "claude"
model = "sonnet"   # optional; with route = "openrouter" a gateway model
effort = "high"    # optional: low, medium, high, xhigh or max

[[agents]]
name = "codex"
harness = "codex"
# enabled = false
# dangerously_skip_permissions = true   # overrides the setting for this agent

[claude]
# path = "/absolute/path/to/claude"   # replaces the search
# model = "..."                         # passed as --model to the CLI login

[keys]
"<leader>ff" = "files"   # replaces the default Space f
j = "none"               # unbinds j
```

`[keys]` maps reading-mode sequences and leader suffixes (`<leader>` or `<Space>`; the same suffixes work behind Ctrl-X) to action names such as `files`, `docs`, `model` or `new-thread` (the `:` line completes them). A chord replaces the defaults it would shadow, `"none"` unbinds, and duplicates or prefix collisions within one layer are errors. Space e and Space slop stay reserved for the Neovim profile. Prompt editing keys are fixed. Vim chords such as `g` expire after 900 ms; the leader popup waits for the next key. `koyori keys` shows how keys decode and what they are bound to.

Colors default to **Hakui Koyori's**: pink (`#FF95C8`) for the brand and focus, purple (`#9D6FFF`) for keys and section titles, a teal accent, and the lane colors green, pink and purple, on your terminal's own background and text. `NO_COLOR` or `mono=true` for no colors. Use `KOYORI_CONFIG="$PWD/example.toml"` for explicit RGB (provide the complete `[base16]` in one layer; it also binds `Space l` to the next thread).

### Palette and koyori.nvim

`NO_COLOR` wins even over `mono=false`, and then the boxes are characters only (their bars). Otherwise explicit config wins over an attached editor, then `theme`: **koyori** by default, in truecolor when `COLORTERM` says so or TERM names a terminal that always takes it (kitty, Ghostty, foot, WezTerm, Alacritty; SSH carries TERM but not COLORTERM), also inside zellij but not tmux, else the nearest xterm-256 colors, else 16 ANSI colors (with bright black panels), with lighter surfaces on a light background; `theme = "terminal"` keeps the terminal's ANSI accents with approximate indexed neutrals. koyori keeps the terminal's own background, so it asks a terminal known to answer for it as a window starts (OSC 11 and 10, as opencode does; a second at most, keys typed meanwhile are kept) and places the panels a visible step from it, the prompt a step further than messages, as opencode's; where it doesn't say, COLORFGBG (ending in 7 or 15) picks the light variant. No other probes and no palette writes. Missing, dumb or unknown TERM without a `theme` uses Kanagawa Wave, or Lotus when COLORFGBG ends in 7 or 15. This is a startup polarity hint, not an OS appearance watcher. For exact colors use complete RGB roles, with or without `#`.

See [Neovim embedded mode](docs/neovim.md) for opt-in launch, ToggleTerm, context, parent prompts, `koyori keys` and the outer PTY tests. For palette only, with `koyori.nvim` on runtimepath, in the terminal buffer running the matching `--session demo` child:

```lua
local k = require('koyori')
k.setup({bin='koyori'}) -- optionally add base16 = {base00=..., ..., base0F=...}
k.attach('demo')
```

The bridge resolves linked highlights (transparent Normal keeps default background) unless setup supplies a palette. It sends on attach, ColorScheme and buffer re-show. `k.detach('demo')` releases ownership. Manual attach installs no keymaps and launches no terminal. Requires `vim.system`, the same runtime directory and an embedded child (`$NVIM`). The v1 hello feature `palette` enables a control-only action: args `{instance, editor, base16}` (complete map; `base00` may be `default` for transparency) or `{instance, editor, detach:true}`. First valid snapshot claims the child for that editor ID. Ownership prevents accidental cross-updates, not same-UID impersonation. Status reports theme and palette_revision. Invalid snapshots return errors without replacing colors.

## Reproduce checks (Linux, no staging)

```sh
# From the candidate root
export WORKER=fubuki  # change to your own agent directory name
agent-lock nix -- nix develop "path:$PWD" -c bash -ec '
  export KOYORI_TEST_TMP=$(mktemp -d "$HOME/agents/${WORKER:?set WORKER to your agent name}/work/m1.XXXXXX")
  export CARGO_HOME=$KOYORI_TEST_TMP/cargo CARGO_TARGET_DIR=$KOYORI_TEST_TMP/target
  cargo fmt --all --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked --workspace
  cargo build --locked
  python3 tests/terminal.py "$CARGO_TARGET_DIR/debug/koyori"
  python3 tests/prompt.py "$CARGO_TARGET_DIR/debug/koyori"   # prompt keys, menus, /connect, trust
  python3 tests/acp.py "$CARGO_TARGET_DIR/debug/koyori"      # Antigravity adapter against a fake agent
  python3 tests/codex.py "$CARGO_TARGET_DIR/debug/koyori"    # Codex adapter against a fake app-server
  python3 tests/dsh.py "$CARGO_TARGET_DIR/debug/koyori"      # DeepSeek Harness adapter
  python3 tests/direct.py "$CARGO_TARGET_DIR/debug/koyori"   # Direct, koyori's own agent, on fakes of claude, opencode and an HTTP API
  python3 tests/opencode.py "$CARGO_TARGET_DIR/debug/koyori" # OpenCode adapter against a fake
  python3 tests/switch.py "$CARGO_TARGET_DIR/debug/koyori"   # switching harnesses and models, the carried conversation
  python3 tests/questions.py "$CARGO_TARGET_DIR/debug/koyori" # agents' questions: Claude Code and Codex fakes
  python3 tests/mcp.py "$CARGO_TARGET_DIR/debug/koyori"      # koyori's MCP server against a fake socket
  python3 tests/agents.py "$CARGO_TARGET_DIR/debug/koyori"   # roster, subagents, delegate, projects, catalogs
  python3 tests/service.py "$CARGO_TARGET_DIR/debug/koyori"  # the background service: two repos, detach, views, restart
  python3 tests/instructions.py "$CARGO_TARGET_DIR/debug/koyori" # instructions ahead of every prompt, /instructions
  python3 tests/overseers.py "$CARGO_TARGET_DIR/debug/koyori" # the overseers board, koyori overseers, action prompt
  python3 tests/composer.py "$CARGO_TARGET_DIR/debug/koyori" # opt-in Vim editor
  python3 tests/vim.py "$CARGO_TARGET_DIR/debug/koyori"      # Vim keys inside Vim and Neovim
  python3 tests/palette.py "$CARGO_TARGET_DIR/debug/koyori" # append absolute nvim path for float
'
pkg=$(agent-lock nix -- nix build --no-link --print-out-paths "path:$PWD")
agent-lock nix -- nix develop "path:$PWD" -c python3 -B tests/docs.py "$pkg/bin/koyori"
```

Use your own existing private work directory outside the source. Keep the test temp path short for Unix socket limits. Cargo may fetch locked dependencies on first dev use. The crane package uses vendored dependencies. The flake check runs Rust tests and a PTY derivation against the packaged executable. The PTY fixture uses private HOME/XDG and a minimal environment. It sends literal legacy keys plus selected CSI-u sequences, not full kitty negotiation. Suites that inherit a `PATH` containing a real `opencode`, `claude` or `agy` set `KOYORI_HARNESS=fake` (or `harness = "fake"`) unless they pass `--harness`; the harness suites set `PATH` to their fakes only. See `src/checks.rs` for cell/style checks and `engine/tests/` for replay and ownership.

## Current contracts and limits

- SQLite WAL at `$XDG_STATE_HOME/koyori/state.db` stores turns, project boards, gate evidence, Docs history and opt-in Work drafts. Queues are transient. A crash interrupts a live turn without retry.
- `$XDG_STATE_HOME/koyori/trusted` lists trusted folders, one canonical path per line; delete a line to revoke it from the next start. `keys/` beside it holds `/connect` API keys (0600), and `direct/` [Direct](#direct-koyoris-own-agent)'s conversations (0600).
- The PTY suites start koyori with `--standalone`; `tests/service.py`, `tests/overseers.py` and `tests/embedded.py` cover the service and stop it when done.
- The control socket uses `--session`, then `KOYORI_SESSION`, then the directory basename; each session opened from `/sessions` or by another window gets its own socket in the same instance (the service's). Send one JSON line per connection to `$XDG_RUNTIME_DIR/koyori/NAME.sock`, for example `{"v":1,"id":"r1","action":"status","args":{}}`. Queries: `hello`, `actions`, `status`, `inbox`, `overseers`. Action names do not grant permission. See [JSONL v1 control](docs/control.md) for `ls`, live `tail`, thread targeting and opt-in mutations. Only the editor palette protocol, the opt-in scoped editor draft channel, `remote_todo=true`, `remote_interrupt=true` for Fake, `remote_prompt=true` (`prompt` to an orchestrator, `answer` to read it) and the `agents`/`delegate`/`result` actions (for koyori's own MCP server, with the per-instance token) permit changes. Interrupt requires both thread and turn IDs. Same UID is not isolation. No remote Docs input or approval; the only remote send is the opt-in `prompt`.
- Aggregate flake checks include a disposable Git staging and commit fixture. Use individual suites if those operations are outside scope.
