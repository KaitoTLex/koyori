# koyori keys, focus and terminal contract

The current keymap, as implemented in `src/config.rs` (defaults and `[keys]`), `src/input.rs` (prompt, reading mode, lanes, `@` dispatch, Ctrl-C), `src/menu.rs` (menus), `src/side.rs` and `src/tabs.rs` (side panes), `src/agents.rs` (Agents screen) and `src/docs.rs` (Docs lane). It replaced the M0 Vim-first design after user feedback ([decision](decisions.md#prompt-first-keys)). M0 tables that no longer match the code were removed ([list](#superseded-m0-tables)); M0 sections that still hold are marked as such.

Start typing: the prompt has focus and Enter sends. Tab cycles the [lane](#lanes): Build, Plan, Docs. `@agent task` starts a [subagent](#agent-dispatch). Esc switches to reading mode; `i` or Enter returns. Ctrl-P lists every command, `/` completes slash commands, and the leader (Ctrl-X in the prompt, Space while reading or in an empty prompt) opens a which-key menu. Ctrl-C interrupts, clears, or quits on a second press. Nothing requires a mouse, modified Enter or an outer terminal shortcut: Ctrl-J always inserts a newline. One action registry serves `:`, `koyori action` and `[keys]`; one command table serves the palette, the `/` popup, the which-key popup and help.[30][31]

## opencode alignment

koyori follows opencode's defaults where it has the same action, so habits transfer.[19][22][23]

| opencode command | opencode default | koyori |
|---|---|---|
| `leader` | ctrl+x | Ctrl-X in the prompt; Space is the same leader while reading and in an empty prompt |
| `command.palette.show` | ctrl+p | Ctrl-P, in the prompt and while reading |
| `input.submit`, `input.newline` | return; shift+return, ctrl+return, alt+return, ctrl+j | same |
| `input.line.home/end`, `input.move.left/right` | ctrl+a, ctrl+e; ctrl+b, ctrl+f | same |
| `input.word.backward/forward` | alt+b, alt+f, ctrl/alt+left/right | same |
| `input.delete.to.line.end/start` | ctrl+k, ctrl+u | same |
| `input.delete.word.backward/forward` | ctrl+w, ctrl/alt+backspace; alt+d, ctrl/alt+delete | same |
| `input.delete`, `input.backspace` | ctrl+d, delete; backspace | same |
| `prompt.history.previous/next` | up, down | same, from the first/last line |
| `prompt.autocomplete.*` | up/ctrl+p, down/ctrl+n, tab, return, escape | same for the `/` popup |
| `dialog.select.*` | up/ctrl+p, down/ctrl+n, pageup/pagedown, home/end, return | same in menus |
| `session.new`, `model.list`, `prompt.editor`, `terminal.toggle`, `app.exit` | `<leader>` n, m, e, t, q | same suffixes |
| `prompt.clear`, `app.exit` | ctrl+c | Ctrl-C clears a non-empty prompt; on an empty one a second press quits |
| `session.interrupt` | escape | **differs**: Ctrl-C interrupts a running turn; Esc is reading mode |
| `agent.cycle` | shift+tab | **differs**: Tab cycles the lanes Build → Plan → Docs; Shift-Tab goes back |
| `session.sidebar.toggle` | `<leader>` b | same: shows or hides the side panes |
| `session.list` | `<leader>` l | **differs**: `<leader>` S (`l` focuses the right pane, `s` begins Vim's `ss`); `/sessions` as in opencode, switching live |
| `pane.focus.left`, `pane.focus.right` | `<leader>` left, right | `<leader>` h, l |
| `/new`, `/models`, `/editor`, `/connect` | slash commands[23][37] | `/new`, `/model` (`/models` also runs), `/editor`, `/connect` |

Other leader letters are koyori's own: in opencode `<leader>` a, c, f, g, i, l, o, p, r, w and x mean other things.[19] Not adopted: Enter steering a running turn (koyori queues), Ctrl-D quitting, F2 model cycling, `@` file search (here `@` names agents; Files `@` inserts a path) and `!` shell mode in the prompt (use the Terminal panel), and opencode's input undo, redo and selection keys.

## Prompt

The prompt has focus at start (control `status` reports mode `Insert`). Printable keys insert text. Space does too, except in an empty prompt, where it opens the leader.

| Key | Action |
|---|---|
| Enter | send; while the harness works, queue (up to 8; `/dequeue` restores one). A prompt that starts with `@` [dispatches](#agent-dispatch) instead, also while a turn runs. In the Docs lane Enter asks the Docs companion |
| Tab · Shift-Tab | next · previous [lane](#lanes); with the `/` or `@` popup open, Tab completes instead |
| Space in an empty prompt, Shift-Space | leader, as Ctrl-X. Shift-Space only where the terminal reports the modifier. A key that is not bound is typed instead, after the space |
| Ctrl-J, Alt-Enter | newline, in every terminal |
| Shift-Enter, Ctrl-Enter | newline where the terminal reports the modifier; legacy terminals send plain CR, which sends ([transport](#terminal-transport)) |
| ↑ ↓ | previous/next line; from the first/last line, walk sent prompts, then drafts cleared with Ctrl-C |
| ← →, Ctrl-B Ctrl-F | character |
| Home End, Ctrl-A Ctrl-E | line start/end |
| Alt-B Alt-F, Ctrl/Alt-← → | word start · word end (readline's backward-word / forward-word) |
| Backspace, Delete, Ctrl-D | delete before/at the caret |
| Ctrl-W, Alt-Backspace · Alt-D, Ctrl/Alt-Delete | delete the word before · after |
| Ctrl-K · Ctrl-U | delete to line end (at the end, join the next line) · to line start |
| PageUp PageDown | scroll the transcript one page |
| Ctrl-P | command palette |
| Ctrl-T · Ctrl-Alt-T | next · previous [effort](#effort): the CLI's default, `low`, `medium`, `high`, `xhigh`, `max`, around (from Edit when [inside Vim](#inside-vim-or-neovim)) |
| Ctrl-X | leader |
| Ctrl-C | interrupt a running turn and its subagents; else clear the prompt (↑ restores it); else "Press Ctrl-C again to quit", and a second press right after it (within 2 s, no other key between) quits (or asks, if other threads are running) |
| Esc | hide the `/` popup if shown; else reading mode |

Pasted, recalled, editor-returned and recovered text is never run as a command, even when it is a single `/word`, and never dispatches.

### Slash commands

A prompt that is a single `/word` (no spaces) shows matching commands, prefix matches first, then names containing the text. Enter runs the highlighted command, Tab completes it, ↑/↓ or Ctrl-P/Ctrl-N move (wrapping) and Esc hides the popup for that exact text. Enter on any `/name` runs that action even without a popup: registry names (`/toggle-docs`, `/harness`, `/new-thread`, `/next-lane`, `/pane-left`, `/projects`) and aliases (`/models`, `/exit`, `/prev`, `/spawn`) work too. An unknown name stays in the prompt with an error.

`/new` `/sessions` `/overseers` `/instructions` `/model` `/effort` `/agents` `/subagent` `/build` `/plan` `/docs` `/permissions` `/clear` `/nuke` `/project` `/sidebar` `/connect` `/editor` `/interrupt` `/review` `/inbox` `/todos` `/activity` `/files` `/diff` `/terminal` `/dequeue` `/handoff` `/vsplit` `/split` `/next` `/previous` `/worktrees` `/worktree` `/recover` `/trust` `/help` `/quit`

`/overseers` opens the [overseers board](#overseers-board) and `/instructions` the [instructions picker](#menus-forms-and-confirmations).

`/agents` opens the [Agents screen](#agents-screen) and `/subagent` the dispatch picker. `/build`, `/plan` and `/docs` switch [lanes](#lanes); `/docs` toggles between Docs and Build. `/permissions` turns permission prompts off for this thread after a `y`/`n` question, or back on without one. `/effort` opens the [effort](#effort) list. `/clear` removes finished and failed notices from the inbox of every open project; gates and proposals stay. `/nuke` clears the whole left pane, as [`X`](#side-panes) there. `/project` opens the [project menu](#menus-forms-and-confirmations), `/sidebar` shows or hides the [side panes](#side-panes), and `/worktrees` (registry name `projects`) is the former Projects panel: sessions and Git worktrees of this checkout.

### Agent dispatch

A prompt that starts with `@` starts [subagents](decisions.md#subagents-are-threads-2026-12-14) instead of sending to this thread's agent:

- `@codex fix the flaky test` runs the task on the roster agent `codex`, in a new thread under this one.
- `@codex @agy fix the flaky test` runs the same task on each named agent.
- Each line that starts with `@` is a separate task; other lines continue the task above.
- `@any` takes the least busy pool agent (#2 onward in boot order, or #1 when it is alone): the one with the fewest queued or running subagents, boot order breaking ties. Naming a disabled agent is refused until it is turned on.
- An unknown name or an empty task keeps the prompt and shows an error. A subagent whose CLI is missing or whose turn fails moves on to the next pool agent it has not tried.

While the prompt is a single `@word`, a popup lists `@any` and the matching roster agents with their state. ↑/↓ or Ctrl-P/Ctrl-N move, Tab or Enter completes the name. Leader `@` (`/subagent`) opens the same list as a menu; Enter puts `@NAME ` in the prompt. Pasted, recalled and editor-returned text never dispatches, and the Docs lane never does.

## Reading mode

Esc from the prompt (status mode `Normal`, footer `NORMAL`). Printable keys never type here; an unbound key shows "i to type · Space opens the menu".

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑ | scroll one line |
| Ctrl-D Ctrl-U | half page |
| Ctrl-F Ctrl-B, PageDown PageUp | page |
| `gg` `G`, Home End | top, bottom |
| `i` `a` `o`, Enter | back to the prompt with the caret where it was (with `vim = true`, `a` and `o` act as in Vim) |
| `:` | command line: an action name, `discard`, `hide` or `open FILE:LINE`; Tab completes, Enter runs, Esc or Ctrl-C cancels |
| Tab · Shift-Tab | next · previous [lane](#lanes), staying in reading mode |
| Ctrl-T · Ctrl-Alt-T | next · previous [effort](#effort) |
| Space, Ctrl-X | leader |
| `gt` `gT` | next, previous thread |
| Ctrl-W `h` `j` `k` `l` | focus the split neighbour |
| Ctrl-W `v` `s` | new thread beside, below |
| Ctrl-W `c` `=` | close the view (not the thread), equalize |
| Ctrl-W `n` `t` `T` | new, next, previous thread |
| Ctrl-P, Ctrl-C | palette; as in the prompt |

New threads open in the mode you were in and switching threads keeps reading or typing; `/handoff` always opens its draft in the prompt. Overlays and panels return with Esc to the mode they were opened from. In the Docs lane the reading keys [differ](#lanes).

## Lanes

Each thread has a lane, saved with it. The bar left of the prompt and the label under it take the lane's color; the label names it, so color is not the only cue.

| Lane | Color | Enter sends |
|---|---|---|
| Build | green (Base16 0B) | the prompt to the thread's agent |
| Plan | pink (0D) | the prompt to the agent behind a short plan note. Requests to edit files or run commands are declined at once, while the agent's [questions](#question-card) still reach you; the turn never uses a CLI's bypass mode, even when prompts are skipped ([per harness](harnesses.md#run-modes-per-harness-current)) |
| Docs | purple (0E) | a question to the Docs companion; the conversation area shows the Docs pages |

Tab and Shift-Tab cycle Build → Plan → Docs in the prompt and while reading. `/build`, `/plan` and `/docs` (leader `d`, `:toggle-docs`) switch directly; `/docs` and leader `d` toggle between Docs and Build. Those commands put the caret in the prompt unless `vim = true`; Tab keeps the mode. New threads take the current lane, but Docs opens them in Build; subagents always start in Build. Docs keep documenting finished turns while the Docs lane or the right pane is on screen and the terminal has focus.

In the Docs lane the pages replace the conversation. Esc first, then:

| Key | Action |
|---|---|
| `1` `2` `3` `4` | Now, Walkthrough, Map, Ask |
| `j` `k`, ↓ ↑ | scroll the page |
| `[` `]` | previous · next file link |
| `e` | open the selected link: a preview of the file from that line; Esc closes it |
| `z` | depth: skim, normal, teach |
| `t` | on Ask, offer the answer as a todo; `y` adds it to Mine, any other key cancels |
| `i`, Enter | back to the prompt, which asks the companion |

## Leader

Ctrl-X in the prompt, as opencode's leader; Space while reading, where Ctrl-X works too. Space in an empty prompt, and Shift-Space where the terminal reports the modifier, open the same leader; there a suffix that is not bound is typed as text after the space, so a prompt cannot start with a space and a bound key. After 180 ms a which-key popup lists the next keys, the most used first, and stays until you press one. Esc, focus loss, resize or a keymap change cancels a pending chord. Short Vim chords such as `g` expire after 900 ms. An unbound suffix shows "Not bound · Ctrl-P lists commands". The palette shows each command's chord.

| Suffix | Action | Suffix | Action |
|---|---|---|---|
| `n` | new thread | `f` | files |
| `m` | model and harness menu | `g` | git diff |
| `A` | [Agents screen](#agents-screen) | `t` | terminal |
| `@` | dispatch a subagent: agent picker | `r` | review the pending approval, or answer the agent's [question](#question-card) |
| `h` · `l` | focus the left · right [side pane](#side-panes) | `x` | interrupt, with its subagents |
| `j` · `k` | pane below · above | `P` | project menu |
| `b` | show or hide the side panes | `?` | help: every key |
| `c` | connect menu | `q` | quit |
| `e` | edit the prompt in `$EDITOR` | `i` | inbox |
| `p` | command palette | `o` | todos |
| `d` | Docs lane on or off | `a` | activity |
| `X` | clear the left pane (asks first) | `S` | [sessions](../README.md#sessions): switch live, or start one |
| `O` | [overseers board](#overseers-board): every project's orchestrator | `I` | [instructions](../README.md#instructions) sent ahead of prompts |
| `w` `n` / `t` / `T` | new, next, previous thread | `w` `h j k l`, `v s`, `c`, `=` | as Ctrl-W |

In the conversation, leader `k` goes to reading mode and leader `j` to the prompt; in a side pane they move within it. Leader `x` stops the thread's turn and every subagent below it, queued ones included.

With `vim = true` also `v` (Edit), `ss` (send) and `sn` (newline). In the embedded profile, reading-mode Space `s…` is held for the parent until the slop migration; use Ctrl-X in the prompt.

`e` (also `/editor`, `:editor`) outside Neovim suspends the TUI and runs `$VISUAL`, else `$EDITOR`, else `vi` on a private temporary file under `$XDG_RUNTIME_DIR/koyori`. The prompt takes the result only if the editor exits successfully (one trailing newline dropped, 64 KiB limit) and never runs it as a command. Inside Neovim the parent edits the prompt instead; koyori never nests an editor.

## Side panes

From 118 columns the left pane (32 columns) sits beside the conversation; from 150 columns the right pane (36 columns) too, unless the conversation is split, which takes its room. They show beside the conversation, menus, help, the Agents screen and review and question cards, not beside full-screen panels. Leader `b` (`/sidebar`) hides or shows them. When a pane is hidden or does not fit, leader `h` or `l` draws it over the conversation until focus leaves it. With the panes on screen the row above the conversation drops the thread, background, inbox and activity counts they already show.

Leader `h` focuses the left pane and leader `l` the right one; leader `l` from the left pane, or `h` from the right one, returns to the conversation. A focused pane takes plain keys; the leader, Ctrl-P and other modified keys work as usual. Focus returns to the prompt or to reading mode, whichever it came from.

**Left pane.** First the inbox: approvals and agents' questions from every thread (⚠), gates (⚑), proposals (?), and finished (✓) or failed (✗) turns of other threads, each with its thread number; a turn of another session in the same project is named `NAME #n`, and Enter on it switches to that session. Then **Recents** with its count: every thread of the session as a tree, under purple project names when threads span several projects (with one project the names are left out; the right pane shows it) with subagents under the thread that started them, numbered after it (`#3.1`, `#3.2`, `#3.1.1`). Each row has a status mark (opencode's braille spinner while it works, ◌ queued, ⚠ needs approval, a pink • for work finished out of view and not yet opened, ✓ done, ✗ failed, ■ stopped, ● the open thread, ○ idle), `#N`, the title, the agent in its lane's color, and the elapsed time while it runs. The pane is raised (base01), as opencode's tab rail, and its rows animate as opencode's vertical tabs: light sweeps across a working row and its spinner brightens as it passes, the left edge flashes when work starts or stops, a row that finishes out of view pulses once and keeps a pink glow until you open it, and the glow then spreads and fades while the dot dissolves.

Every repository from one place (2026-12-15): after the session's own threads, Recents lists the threads of every other session open in this koyori (the service's, or those a standalone koyori opened with `/sessions`) under their project names, as T3 Code's sidebar lists every project's threads, each labelled `SESSION #N` and animated alike. Enter on one switches the window to that session and opens the thread. Approvals and questions waiting in those sessions join the inbox as `SESSION #N`; Enter there switches and opens the review card. A koyori.nvim float's own sessions (`:KoyoriNew`, `:KoyoriClaude`) are left out of other windows.

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑ | move |
| `g` `G`, Home End | first · last row |
| Enter, `o` | open the thread; an approval also opens its review card, a question its question card, a gate or proposal the inbox board; another session's thread or request switches the window to that session first |
| `p` | paste a finished subagent's result into its parent's prompt, which must be empty |
| `x` | stop the thread and its subagents |
| `d` | dismiss a finished or failed notice; approvals, gates and proposals need an answer |
| `X` | clear the whole pane, after `y`/`n`: finished and failed notices leave every open project's inbox, and every finished thread is archived (it leaves Recents and is not restored, its number is free again, its history stays in the database). The open thread is archived too and a fresh thread opens in its place under the same number, unless it has no turns yet. Every thread that is running, queued, waiting on an approval or gate, holding a draft or a running local shell stays, with its parents; threads bound to a Neovim session are skipped. Leader `X` and `/nuke` do the same from anywhere |
| Esc, `l`, →, `q` | back to the conversation |
| leader `k` · `j` | jump to the inbox · the first thread |

**Right pane.** The open thread: title, number and project; lane, harness and model (`MODEL via ROUTE` for a gateway); its [effort](#effort); `@agent` with its boot slot and its parent thread; "⚠ skipping permission prompts" when prompts are skipped outside Plan. Then foldable sections: Context (tokens and % of the model's window, in/out/cached tokens, $ spent where the CLI reports it, tok/s), Agents (this thread's family of subagents, plus the harness's own subagents such as Claude's Task calls, shown but not steerable), Running (every running, queued or waiting thread with its model and speed), Todo (the agent's plan) and Docs (the latest entry, outside the Docs lane). The last row is `koyori vVERSION`, right-aligned; above it, when the sections leave room and the thread is not on its home screen, Koyori in pink braille dots.

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑, leader `j` `k` | next · previous section |
| Enter, `o`, Tab | fold or unfold it |
| Esc, `h`, ←, `q` | back to the conversation |

## Agents screen

`/agents` or leader `A`. One row per roster agent in [boot order](decisions.md#agents-roster-and-boot-order-2026-12-14): slot, name, harness and model, state (`ready`, `disabled`, `not installed` or `route unavailable`) and "⚠ no prompts" when it skips them. Below: subagents at once, skip permission prompts, delegate tool.

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑ | select |
| `J` `K`, Shift-↓ Shift-↑ | move the agent down · up the boot order |
| Space | turn it on or off |
| `m`, `l`, → | pick its model: the model menu, applied to this agent |
| `s` | its own permission setting: inherit → skip → ask → inherit |
| `e` · `E` | its effort: default → low → medium → high → xhigh → max → default, or back; the thread running this agent follows |
| `a`, `n` | add an agent: pick a harness |
| `d`, `x` | remove it |
| `+`, `=` · `-` | one more · one fewer subagent at once (1–8) |
| `!` | skip permission prompts for every agent: twice within 3 s turns it on, once turns it off |
| `t` | the delegate tool on or off |
| Enter | use the agent for this thread; a thread pinned to another CLI session continues in a new thread |
| Esc, `q`, Ctrl-C | close |

Every change is written at once to `$XDG_CONFIG_HOME/koyori/agents.toml` (validated, then renamed into place), together with `dangerously_skip_permissions`, `max_subagents` and `delegate`. Moving the selection writes nothing.

## Overseers board

`/overseers`, leader `O` (`:overseers`). The window shows every project's orchestrator across the sessions open in koyori, one raised panel each, the window's own session first, then the others by name; below them **Recent**, sessions no window has open. A project's orchestrator is the first thread the user started in it (#1 in a session's own project); its subagents are counted on its row. The board takes the whole window, side panes included, and draws at 45 columns too. Status reports mode `Overseers` and `overseers` (`stage`, `selected`, `rows`, `recent`, `marked`, `draft_bytes`, `path`, `notice`).

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑, Ctrl-N Ctrl-P | move |
| `g` `G`, Home End | first · last row |
| Space | mark the row (or unmark it), then move down; prompts go to every marked row |
| `*` | mark every orchestrator, or none when all are |
| Enter, `i`, `a` | write: the prompt box takes the keys |
| `o`, `l`, → | go to the row's thread: the window switches to its session (a Recent row's opens there) and the board closes |
| `r` | review the row's pending approval or question, or else a subagent's, in its thread |
| `x` | stop the row's turn and its subagents, as `x` in the left pane |
| `n`, `+` | open a folder as a new session (below) |
| `I` | the [instructions picker](#menus-forms-and-confirmations) for the row's project |
| Esc, `q`, Ctrl-C | close, back to the prompt or reading mode |

Writing, in the prompt box at the bottom: Enter sends to the marked rows, else the row under the cursor; Ctrl-J, Alt-Enter (Shift- and Ctrl-Enter where reported) add a line; Esc goes back to the rows and keeps the text; Ctrl-C clears it, or on an empty box goes back. The prompt's editing keys work (Ctrl-A, Ctrl-E, Ctrl-K, Ctrl-U, Ctrl-W, Alt-B, Alt-F and the arrows). A prompt goes to each orchestrator as typed in its thread, literally: never a slash command or an `@agent` dispatch. A working orchestrator gets it after its turn completes (it waits, shown on the row); a folder not trusted yet asks `Trust this folder and send?`, `y` trusts and sends, `n` or Esc goes back to writing.

Opening a folder: a typed path (starting in the folder above the selected row's project; `~` is home) and the folders matching it. ↑ ↓ (Ctrl-P Ctrl-N) choose, Tab completes the chosen folder, Backspace and Ctrl-U edit, Enter opens the typed folder (or the chosen one), Esc goes back. The new session is named after the folder (`-2`, `-3`… when another project's session has the name) and starts with its orchestrator, as `koyori` launched there would; a folder already open selects its row.

## Effort

Each thread has a reasoning effort, saved with it: the CLI's default (none set), `low`, `medium`, `high`, `xhigh` or `max`. Ctrl-T steps forward and Ctrl-Alt-T back, in the prompt and while reading; `/effort` (`:effort`) lists the levels with the current one marked. A notice confirms the change; while a turn runs it applies from the next one. The level shows after the model under the prompt and in the right pane, and the route line of each turn ends with `· LEVEL effort`, which the turn's footer shows.

Claude Code receives `--effort LEVEL`. Codex receives the turn's `effort`: koyori reads `model/list` for the levels the thread's model supports and sends the nearest (`max` becomes `xhigh` for a model it can't find). Antigravity receives `session/set_config_option` on the session's `thought_level` option with the nearest offered value, DeepSeek Harness on its `reasoning_effort` option and OpenCode on its `effort` option (the current model's variants). A level that isn't offered as such starts the answer with a note saying what was used instead. Fake ignores the setting. New threads keep the current thread's effort; threads and subagents started on a roster agent take the agent's `effort`.

## Question card

When Claude Code (AskUserQuestion) or Codex (request_user_input) asks you something in the middle of a turn, the turn waits and a banner above the prompt reads `HARNESS asks · HEADER: QUESTION`; the thread shows ⚠ in Recents and the question sits in the inbox. Questions come even when permission prompts are skipped and in the Plan lane: they are not permissions. Leader `r`, `/review` or Enter on the inbox row opens the card, one question at a time: its header, the question, the choices with their descriptions, and **Other** for an answer of your own (Codex masks a secret answer as dots and keeps it out of the transcript).

| Key | Action |
|---|---|
| ↑ ↓, `k` `j`, Ctrl-P Ctrl-N | move between the choices and Other |
| Space | pick the choice; where several may be picked (□), toggle it |
| `1`–`9` | pick that choice; with one pick (○) this also moves on |
| Enter | pick the focused choice and move on (with several picked, just move on); on Other, start typing |
| ← → , `h` `l`, Tab Shift-Tab | previous · next question |
| `X` | decline to answer, after `y`/`n` |
| Esc, Ctrl-C | close the card; the answers wait there until you reopen it |

Typing on Other: Enter keeps the answer and moves on, Backspace and Ctrl-U edit, Esc stops typing, ↑ or Tab leave the field; paste works. After the last unanswered question the card lists every answer and asks `y` send · `n` back; focus loss or resize drops back to the card. The transcript records the question, then `Answered ID · HEADER: ANSWER …` or `Declined ID`.

## Menus, forms and confirmations

- List menus: the palette (Ctrl-P), the model menu (leader `m`, `/model`, `:harness`), the connect menu (leader `c`, `/connect`), the project menu (leader `P`, `/project`), the dispatch picker (leader `@`, `/subagent`), a gateway's catalog and the harness list of a new agent. Type to filter (fuzzy; names that start with the text first, then names containing it, then the rest; section titles hide while filtering), ↑/↓, Tab/Shift-Tab, Ctrl-P/Ctrl-N or Ctrl-K/Ctrl-J move, PageUp/PageDown jump eight rows, Home/End, Enter chooses, Backspace and Ctrl-U edit the filter, Esc or Ctrl-C closes.
- Model menu: every harness in boot order with its models, the thread's marked `current`, rows the thread's CLI session can't serve marked `new thread` (picking one opens a thread that carries the conversation; see [switching](decisions.md#switching-harnesses-2026-12-15)) and missing harnesses last, where Enter offers the installer. A valid model ID typed into the filter adds **Use ID**, for the thread's harness (the first installed one on a Fake thread). **All ROUTE models…** opens that gateway's catalog. Ctrl-D on a `ROUTE / MODEL` row removes that model from `connections.toml`. Opened from the Agents screen (`m`), the choice goes to that agent instead of the thread.
- Catalog: loads in the background, then lists Declared and Available models with their context size. Enter declares the model in `connections.toml` if it is not declared yet and switches to it. Ctrl-D removes a declared model; one must remain. Typing an ID that is not listed adds **Use ID**, which declares it and switches. Only routes written by `/connect` can change ([gateways](gateways.md#model-catalogs)).
- Project menu: projects with threads in this database, most recently active first. Enter on another project focuses its newest open thread, or opens a new thread there. Typing a path that starts with `/` or `~` adds **Open PATH**. **Sessions and worktrees** opens `/worktrees`.
- Dispatch picker: `@any` and the roster with each agent's slot or problem. Enter puts `@NAME ` in the prompt; type the task and press Enter.
- Connect form: one field per step. Enter confirms a required field and saves after the last one, Shift-Tab or ↑ goes back, Ctrl-U clears the field, Esc or Ctrl-C cancels. Secrets show as dots; paste works.
- Effort list (`/effort`): the CLI's default and the five levels, the current one marked; Enter sets it for this thread.
- Instructions picker (`/instructions`, leader `I`, `I` on the overseers board): the four [instructions](../README.md#instructions) texts for the thread's project (every orchestrator, every dispatched agent, this project's orchestrator, this project's agents; the thread's own role first), each with its file and `not set`, `empty` or the characters it sends. Enter edits it in `$VISUAL` or `$EDITOR` in the window's terminal, or inside Neovim in a parent float (`:w` saves, `:q!` cancels); a new file starts from a template of comments. Nothing is saved when nothing changed.
- Confirmations (quit, trust, install, skipping permission prompts, clearing the left pane): `y` confirms; `n` or Esc cancels, and so do focus loss and resize. Other keys, Enter included, do nothing.
- Panels keep their single-letter keys (README [project controls](../README.md#project-controls)): Files (`@` puts the selected path in the prompt as literal text), Terminal (Ctrl-] then `.` leaves capture), Todos/Inbox/Activity, Diff (`1`–`4` scope, `[` `]` hunks), `/worktrees` (`j`/`k`), the review card (`j`/`k`, `A`/`X`, then `y`/`n`) and the [question card](#question-card). Docs is a [lane](#lanes), not a panel.

## Vim editing (opt-in)

`vim = true` adds a bounded Vim editor for the prompt, owned by koyori (`src/vim.rs`), not a nested Neovim. It is the default inside Vim or Neovim ([below](#inside-vim-or-neovim)); `vim = false` turns it off there too. Esc from Insert enters Edit, Vim Normal on the draft, and Esc from plain Edit returns to reading mode (changed 2026-12-14: Esc from Insert used to return to reading mode directly); Ctrl-X v (Space v while reading) also enters Edit. Esc in Visual or with a pending operator returns to Edit. Keys Vim's Normal mode leaves unused keep koyori's meaning in Edit: Tab and Shift-Tab switch lanes, Ctrl-T steps the effort, Ctrl-P opens the palette. Enter sends only from Insert; Ctrl-X ss sends and Ctrl-X sn inserts a newline from Insert, Edit or Visual (not while an operator is pending).

- Motions `h j k l 0 ^ $ w W b B e E gg G f F t T ; ,` with counts (operator and motion counts multiply), Ctrl-D/Ctrl-U, `zz`, literal search `/ ? n N`.
- `d c y` with a motion or a text object (`iw aw iW aW i" a" i' a' i( a( i[ a[ i{ a{`), `dd cc yy D C Y x X r p P`, `u` and Ctrl-R undo/redo, `.` repeat, `i a I A o O`, `v`/`V` Visual with `o` to swap ends and `d c y x`.
- Registers: unnamed, `0`–`9`, `-`, `a`–`z` (append with `A`–`Z`) and `_`. The system register `+` reports the clipboard as unavailable and keeps the local copy. In Insert, Ctrl-R then a register name inserts it.
- `:` opens koyori's command line (actions such as `:model`, `:q`, `:discard`), not Vim's Ex.
- No block Visual, macros, Ex commands or regex search. M0 evaluated edtui and kept the editor in koyori;[25][26] its plan to replay edits against `nvim --headless` as an oracle was not implemented, and `tests/composer.py` checks fixed sequences instead.

### Inside Vim or Neovim

Detected from `$NVIM` (a Neovim terminal, also set for the embedded profile) or `$VIM_TERMINAL` (Vim's `:terminal`). With Vim editing on, the default there, koyori keeps its keys out of Vim's way (`App::vim_profile`):

| Where | Key | Inside Vim |
|---|---|---|
| Insert | Esc, Ctrl-C | Edit (Normal on the prompt); Ctrl-C stops a running turn first. Never clears the draft |
| Insert | Ctrl-W Ctrl-U Ctrl-H Ctrl-R Ctrl-J | as in Vim: erase word, erase to line start, backspace, insert register, newline |
| Insert | Enter · Space · Tab | send · always a space · next lane |
| Insert | Ctrl-A Ctrl-E Ctrl-B Ctrl-F Ctrl-K Ctrl-D, Alt-B Alt-F Alt-D | nothing (readline moves are not Vim's) |
| Insert | Ctrl-T · Ctrl-P · Ctrl-X | nothing (Vim's indent, completion and completion-mode keys); Ctrl-P/Ctrl-N still move in the `/` and `@` popups |
| Edit | Space | leader, as reading mode's |
| Edit | Esc | reading mode |
| Edit, reading | Ctrl-C | stops a running turn, else "Type :q and press Enter to quit koyori"; never quits |
| Edit, reading | `:q` `:q!` `:qa` `:qa!` | quit (asks while a turn runs) |

The footer and `?` help show these keys instead of the usual ones. The Neovim plugin maps `<Esc>` to itself in koyori's terminal buffer, so a global terminal `<Esc>` mapping does not swallow it; Ctrl-\ Ctrl-N leaves Terminal mode. In Vim's own `:terminal`, Ctrl-W is Vim's window key: use the leader `w` chords instead.

## Configuration: `[keys]`

```toml
[keys]
"<leader>ff" = "files"         # Space f f; the default Space f is removed
"<leader>z" = "toggle-docs"
j = "none"                     # j no longer scrolls (↓ still does)
```

- Keys are reading-mode sequences: printable ASCII, up to 12 bytes. `<leader>` and `<Space>` mean the leader, so the same suffix also works behind Ctrl-X in the prompt and behind Space in an empty prompt. Prompt editing keys, Ctrl chords, arrows, Tab and Enter are fixed.
- Values are action names: registry names such as `files`, `toggle-docs`, `new-thread`, `harness`, `connect`, `edit-prompt`, `page-down`, `agents`, `dispatch`, `project`, `overseers`, `instructions`, `sidebar`, `pane-left`, `next-lane`, `build`, `plan`, `permissions` or `clear`, or slash names such as `docs`, `model`, `new`, `editor`, `subagent` and `worktrees`. `"none"` unbinds. Queries (`hello`, `status`, `actions`) cannot be bound.
- A user chord replaces any earlier binding it would shadow or be shadowed by, whether a default or from a lower layer. Within one layer, duplicates and prefix collisions are errors, and the last valid generation stays in use.
- Reserved for the Neovim profile: Space e… and Space slop, including its prefixes Space s, Space sl and Space slo.
- `vim = true` adds Space v, Space ss and Space sn unless your chords already use those prefixes.
- `koyori keys` prints each decoded event and what it maps to (`prefix`, an action, `unbound`), using the same config.

## Superseded M0 tables

M0, the first design review, specified a Vim-first surface: start in Normal, `i` to write, a leader with numbered panels and two-letter groups, Tab preset cycling and `mod` aliases. User feedback replaced it, and these tables were removed because the code does not implement them:

- Shared leader map: `1`–`9` panels, `ce cp cw cb ch cm cg cc cs ct cd`, `sn ss sq st sf sb sj se si sa`, `tu tf tr tc tp to ta tt tn tx tl`, `ff fg fp fa fi`, `zh zk zr zz`, `[ ] - + =`. Current equivalents: `g f t o a` for the panels, `m` for the harness menu, `c` for connect, `P` for projects, `/worktrees`, `/recover` and `/worktree`, and `sn`/`ss` only with `vim = true`.
- Surface Normal and reading Visual (search, `{` `}`, Visual selection, `D` for Docs, Tab presets): now the small [reading layer](#reading-mode). Docs is a [lane](#lanes) and `D` is gone; Tab cycles lanes, not presets.
- Focused-context tables for queue and Git: not implemented. Projects, threads, subagents and thread details live in the [side panes](#side-panes), with the keys listed there; the panel keys that exist are in the README.
- Draft key table (Ctrl-Enter variants, `@` attach, `!` shell, leader send, queue and steer chords): now the [prompt](#prompt), where `@` names agents.
- T3-style `mod` aliases (Ctrl-B, Ctrl-Shift-M, …): not implemented.[36]
- The acceptance contract for those tables: replaced by the PTY suites (`tests/terminal.py` in legacy and CSI-u modes, `tests/composer.py` with `vim = true`, `tests/keys.py`, `tests/splits.py`, `tests/embedded.py`, `tests/agents.py` for dispatch, side panes, the Agents screen and lanes), which follow vix1's controlling-PTY approach.[12][13]

M0 also drew on opencode's app registry and its agent and command docs,[15][20][21][24] Zellij's status bar and layout[33][34] and vix1's theme script.[11]

## Terminal transport

koyori reads keys through crossterm and enables bracketed paste and focus events. In terminals known to speak the kitty keyboard protocol (`KITTY_WINDOW_ID` set, or `TERM`/`TERM_PROGRAM` naming kitty, foot, ghostty, alacritty or WezTerm) and not inside Neovim, tmux or Zellij, it pushes disambiguation (`CSI > 1 u`) on start and when returning from `$EDITOR` or an installer, and pops it (`CSI < u`) before leaving the screen, so Shift-, Ctrl- and Alt-Enter insert a newline. `koyori keys` negotiates the same way. It decodes CSI-u sequences that any terminal sends; the PTY tests use literal legacy bytes plus selected CSI-u keys. Everywhere else it stays in legacy mode, as in kitty's legacy table:[27]

- Enter, Shift-Enter, Ctrl-Enter and Ctrl-Shift-Enter all send CR (0d), so they send the prompt. Alt-Enter (ESC CR) and Ctrl-J (0a) always insert a newline. `koyori keys` shows what a key decodes to.
- Ctrl-I/Tab, Ctrl-M/CR, Ctrl-[/Esc and Ctrl-H/Backspace are the same bytes, and no binding gives them different meanings (Ctrl-H is Backspace in the prompt). Ctrl-Backspace usually arrives as Ctrl-H and deletes one character; Ctrl-W or Alt-Backspace deletes a word.
- A lone Esc is dispatched immediately. Esc followed by a key in the same read decodes as Alt plus that key (Esc then `b` typed fast becomes Alt-B, word left). Scripts send Esc on its own and wait for mode `Normal`.
- Shift-Tab arrives as back-tab (`CSI Z`). Shift-Space opens the leader only where the terminal reports Shift with it; legacy mode sends a plain space, so there only Space in an empty prompt opens the leader.

M0 asked for probing rather than trusting the environment; a bounded `CSI ? u` probe is not implemented because a terminal that never answers would stall startup, and the request is ignored by terminals without the protocol. The remaining M0 rules: probe the actual input path, not TERM. Query flags with `CSI ? u` (bounded, with device attributes as an ordering check) and push disambiguation (`CSI > 1 u`) only on support. Pop (`CSI < u`) on suspend, editor or installer handoff and exit; re-probe on resume. Prefer complete framed events, parse terminal replies separately, never enable ESC-prefixed Alt guesses, prefer Esc on ambiguity and never turn trailing response bytes into commands.

Multiplexers: Zellij defaults include Ctrl-P for pane mode and Ctrl-G for Locked; the shipped `layouts/koyori.kdl` starts in Locked mode instead of remapping the outer session.[32] Under tmux keep its prefix. Every leader action is also reachable from the palette, `/` and `:`, so an intercepted chord always has a typed alternative. Besides skipping keyboard negotiation, `TMUX` selects conservative colors, xterm-256 instead of truecolor for the koyori theme, and both select default neutrals for `terminal`. Zellij passes 24-bit color through, so there the koyori theme is truecolor when the terminal is known to take it.

M0 also proposed capability probes (truecolor, OSC 8, OSC 52, graphics, mouse, notifications, undercurl) and matching a local kitty window's padding and background through `kitty @`. Only the terminal's colors are asked for (OSC 11 and 10, see [Colors](#colors)); no other probes, no clipboard writes, no kitty remote control. If it is added, keep the M0 limits: local kitty only (`KITTY_WINDOW_ID` and a targeted `kitty @` probe), save exact values and restore them on suspend, exit and handoff, and never enable remote control automatically. Remote commands and spacing are separate from keyboard negotiation. vix1's hooks are precedent, not proof that resetting padding to default restores a custom value.[2][7][9][28][29]

## Embedded profile and migration (M0, still valid)

`$NVIM` selects the embedded profile: minimal chrome, parent reservations, no outer kitty mutations. Only when the editor it names is an ancestor of koyori, where its socket path (`nvim.PID.N`) and /proc can tell: a tmux or zellij server started from a Neovim terminal passes `$NVIM` to every pane, where koyori is not inside Neovim. Parent terminal-mode inventory at the pinned vix1 revision:

| Reserved by parent | Actual effect | koyori rule |
|---|---|---|
| `<C-\>` | Neovim terminal escape prefix, including `<C-\><C-n>` to Terminal-Normal | never bind, including inside chords |
| `<C-Esc>` | mapped to `<C-\><C-n>`; may collapse to plain Esc upstream | no reliance; keep native sequence available |
| `<C-l>` | ToggleTerm float, normal/terminal/visual | no redraw or focus binding |
| `<Space>slop` | current slop toggle in normal **and terminal**; a printable prefix can delay all spaces | reading-mode Space `s…` held until the migration handshake, then Space slop asks the parent to hide; `:hide` works once the plugin is attached |

The explicit maps are in keymaps, slop and toggleterm.[3][4][5] Ctrl-J is the Normal `just` terminal 100, not a terminal mapping. Space `tv/tt/ts` belong to parent Normal. Parent Insert Tab runs intellitab, not terminal input. Neither root switching for normal files nor the Obsidian `os` mapping reserves a terminal key.[6][8][10] Inspect runtime global and buffer-local terminal maps after lazy loading as well; report additions instead of guessing from other modes. On the koyori side, Space e and Ctrl-X e ask the parent to edit the prompt, and config cannot rebind Space e or the Space slop prefixes.

Migration plan (M0; largely carried out by koyori.nvim, see [neovim.md](neovim.md)):

1. Replace the paired OpenCode package/plugin with same-revision koyori and koyori.nvim. Preserve hidden toggleterm float 101, direction float, no shading, change command/display name and route `toggle()` to that instance. Replace the server-start hook with open/reuse and a versioned local socket handshake; compare protocol versions and show both on mismatch. Pin session/project at launch despite later editor cwd changes. No nested editor or second service.[1][4][5]
2. Parent n/x `<leader>oa` calls `ask("@this: ")`, n/x `<leader>oe` calls `select()`, n/x expression `go` returns `operator("@this ...")`, n `goo` appends `_` for linewise range. Preserve trailing dots: open ask first, never submit the range automatically. Keep parent `+`/`-` remaps. Expand `@this` range/selection else cursor, `@buffer`, `@buffers`, scoped `@diagnostics`, `@marks`, `@quickfix`, `@visible` from a snapshot of the source window, not the float. Preview before send.[4][14]
3. Keep **Normal only** `<leader>slop` in the editor. Remove the existing terminal map at its owner, not by installing another printable map. Check effective terminal mappings and advertise successful removal to the binary. Only then install the special **reading-mode only** `<Space>slop` in koyori to request parent hide; no Ctrl-X analogue. Before migration disable all embedded reading-mode `Space s…` chords that the host prefix may delay; use `:` actions or Ctrl-X in the prompt. Warn that the old map can still intercept literal typing until removed. After migration the prompt must receive ` slop` immediately, literally. Hiding preserves draft, cursor, child and focus; re-show restores terminal input, dimensions and colors.
4. Forward file:line and long prompt requests to parent buffers with request IDs, save/cancel and stale-edit checks. On disconnection keep draft and show reconnect, never spawn nested `$EDITOR`. Standalone suspend TUI around `$EDITOR`, import only successful edits. Preserve `autoread`; on file events request `checktime` for clean buffers and flag dirty conflicts without overwriting.[4]
5. Migrate `OPENCODE_CONFIG` to an explicit `KOYORI_CONFIG` overlay, not an automatic import. Fixture: `http://127.0.0.1:8090/v1`, no required key, manually declared `Qwen3.8-Flash-Next-Uncensored-exl3-5bpw`, context/output 131072/32768, image input, tools, reasoning, timeout/chunk timeout 1800000/600000 ms. Show cold prefill without a premature failure or mandatory model listing.[1]

## Colors

The window follows the [minimal window decision](decisions.md#minimal-window): an empty thread shows the name and one tagline above a centered prompt, as opencode's home does, and status, hints and the approval banner appear only when relevant.[16][17][18] Wide terminals add the [side panes](#side-panes). Colors use **Base16 roles**, not a hardcoded opencode palette; ANSI indexes are not Base16 slot numbers.[35] Precedence: `NO_COLOR` or `mono`, explicit `[base16]`, an attached Neovim snapshot, then config `theme` ([decision](decisions.md#koyori-theme-by-default-2026-12-14)):

- `koyori` (default): Hakui Koyori's colors on the terminal's own background and text. Truecolor when `COLORTERM` is `truecolor` or `24bit`, or TERM names kitty, Ghostty, foot, WezTerm, Alacritty, Contour or direct colors (SSH carries TERM but not COLORTERM), outside tmux; else the nearest xterm-256 colors (a TERM naming 256 colors, any other COLORTERM, or inside tmux or Zellij); else the 16 ANSI colors without tinted surfaces. Lighter variants on a light background (as the terminal says, else when COLORFGBG ends in 7 or 15).
- `terminal`: the former default, the terminal's ANSI accents with approximate indexed neutrals.
- `wave`, `lotus`: Kanagawa Wave and Lotus. Without a `theme` setting, a missing, `dumb` or `unknown` TERM picks Wave, or Lotus when COLORFGBG ends in 7 or 15.

Control `status` reports the source as `theme`: `mono`, `base16`, `editor`, `koyori`, `terminal`, `wave` or `lotus`.

| Base16 | Role | koyori (dark, truecolor) | Neovim source (koyori.nvim) | `terminal` source |
|---|---|---|---|---|
| 00, 01, 02 | canvas; the raised surface of messages, tool blocks, cards, dialogs, popups and the left pane (the prompt's panel sits a step further from the canvas); selection | default background, #2B2231 (prompt #352D3B), #47334F | Normal.bg, NormalFloat.bg, Visual.bg (01 and 02 placed from the canvas when too near it or on its far side) | default background; indexed 236 (prompt 237), 238 (light 254, 251) |
| 03, 04, 05 | muted, secondary text and key descriptions, body | #6E5C79, #A796B5, default foreground | Comment, LineNr, Normal.fg | indexed 243, 250 (light 245, 240); default foreground |
| 06, 07 | emphasis, strongest text | #FFBDE1, #FFFFFF | Title, Bold | default foreground |
| 08, 09, 0A | error/removal, pending, warning | #FF6188, #FFAB70, #FFD787 | DiagnosticError, Constant, DiagnosticWarn | ANSI red, yellow, yellow |
| 0B, 0C | success/addition and the Build lane, link and Markdown markers | #8BE0A4, #52DFCE | DiagnosticOk, DiagnosticInfo | ANSI green, cyan |
| 0D, 0E, 0F | brand, focus and the Plan lane; keys, section titles, agents and the Docs lane; special | #FF95C8, #9D6FFF, #F461A8 | Function, Statement, Special | ANSI blue, magenta, red |

Keys in hints, menus, the which-key popup and help are bold 0E, their descriptions 04, so a hint reads as `key what`. The light koyori variant uses #D6337F pink, #7A4BE0 purple, #138A7E teal and #2E9E5B green. The 16-color fallback keeps the terminal's defaults for 00, 02–05 and 07, uses bright black (ANSI 8) for 01 so the boxes show, bright magenta for 06 and 0D, magenta for 0E and 0F. The indexed neutrals of `terminal` apply only on 256-color or truecolor terminals outside tmux and Zellij; elsewhere 02–04 use the terminal default and 01 is bright black. Surfaces are placed in steps of lightness (CIE L*) from the canvas, wherever it is known: a Base16 or editor palette's 00, or the terminal's own background as it says. Where 01 lies within 6 of the canvas or on its far side (an editor float darker than its text area, as Kanagawa's), it is placed 9 lighter (darker on a light canvas), blended toward 05 or else white or black, and 02 within 5 of 01 is placed 24 from the canvas; at 256 colors the nearest xterm color that keeps the step. 04 is lifted toward 05 where it would read poorly on the prompt (less than 25 apart), as an editor's line-number color can. The boxes follow opencode's: the prompt box has a `┃` bar in the lane's color on the canvas, a panel a step beyond 01 (7 further from the canvas, as opencode's prompt sits lighter than its messages, but kept 3 apart from 02, which marks selected text in it) and a bottom edge of `╹` and upper half blocks `▀` in the panel's color; messages and the question and approval cards are 01 panels with a `┃` bar; answered questions are a block whose bar is cut in the canvas's color. With `NO_COLOR` or `mono` the boxes are characters only, their bars, without the half-block edge. A transparent Normal keeps the terminal default background. Editor snapshots apply atomically without moving focus or resetting input. Nothing relies on color alone.

As a window starts, koyori asks its terminal for its background and text (OSC 11 and 10), then for its device attributes, as opencode asks for its palette. Every terminal answers device attributes after the color queries, so that reply ends the wait at once; a second bounds it. Only terminals known to answer are asked: inside tmux or Zellij (which answer for the terminal they run in), with `COLORTERM`, a TERM naming kitty, Ghostty, foot, WezTerm, Alacritty, Contour or direct colors, or the variables kitty, WezTerm, Alacritty, Ghostty, VTE, Konsole, Windows Terminal, iTerm2, Terminal.app and VS Code set; never with `NO_COLOR`, a dumb TERM or inside Vim or Neovim (a koyori.nvim float gets the editor's colors). The window's client asks before anything reads its keys and sends the answer with its terminal's description, so the service draws each window on its own background; keys typed before the answer came are kept (text, Enter, Tab, Backspace, Esc and Ctrl-letters; escape sequences are dropped). Control `status` reports it as `canvas`. The background also decides between the dark and light variants; COLORFGBG is the startup hint where the terminal doesn't say. OSC 4 queries and OS appearance watching are not implemented.

## Sources

[1] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/flake.nix
[2] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/init.lua
[3] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/keymaps.lua
[4] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/plugins/slop.lua
[5] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/plugins/toggleterm.lua
[6] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/autoroot.lua
[7] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/chameleon.lua
[8] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/intellitab.lua
[9] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/kitty-padding.lua
[10] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/obsidian-sync.lua
[11] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/lua/scripts/system-theme.lua
[12] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/tests/README.md
[13] https://github.com/kaitotlex/vix1/blob/18d9769d782bec68cc36c3b729159d95303c4a28/tests/terminal.py
[14] https://github.com/NickvanDyke/opencode.nvim/blob/4851ae503585dc5142ad66a98e8952a74e1f7b3a/README.md
[15] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/packages/tui/src/app.tsx
[16] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/packages/tui/src/component/prompt/index.tsx
[17] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/packages/tui/src/routes/home.tsx
[18] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/packages/tui/src/routes/session/index.tsx
[19] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/packages/tui/src/config/keybind.ts
[20] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/agents.mdx
[21] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/cli/commands.mdx
[22] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/cli/keybinds.mdx
[23] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/cli/tui.mdx
[24] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/commands.mdx
[25] https://github.com/preiter93/edtui/blob/a3a6ba02912bc23f14ceb366e5b830850dfcf91e/README.md
[26] https://github.com/preiter93/edtui/blob/a3a6ba02912bc23f14ceb366e5b830850dfcf91e/src/events/key.rs
[27] https://github.com/kovidgoyal/kitty/blob/83a0f1088a37ccad6a1bd745b3f39140f725b270/docs/keyboard-protocol.rst
[28] https://github.com/kovidgoyal/kitty/blob/83a0f1088a37ccad6a1bd745b3f39140f725b270/docs/remote-control.rst
[29] https://github.com/kovidgoyal/kitty/blob/83a0f1088a37ccad6a1bd745b3f39140f725b270/kitty/rc/set_spacing.py
[30] https://github.com/zellij-org/zellij/blob/1750739d963c070716e1505c34c159f843b27ffa/zellij-utils/src/cli.rs
[31] https://github.com/zellij-org/zellij/blob/1750739d963c070716e1505c34c159f843b27ffa/zellij-utils/src/input/actions.rs
[32] https://github.com/zellij-org/zellij/blob/1750739d963c070716e1505c34c159f843b27ffa/zellij-utils/assets/keybinds/default.kdl
[33] https://github.com/zellij-org/zellij/blob/1750739d963c070716e1505c34c159f843b27ffa/zellij-utils/assets/layouts/default.kdl
[34] https://github.com/zellij-org/zellij/blob/1750739d963c070716e1505c34c159f843b27ffa/default-plugins/bars/src/status_bar/mod.rs
[35] https://github.com/tinted-theming/home/blob/0134a6de9a3ffab7e2fcb588ab1d20a2dbda20da/styling.md
[36] https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/keybindings.md
[37] https://github.com/anomalyco/opencode/blob/e454d47935d3c641d99f97e70e3c74d54a9a204c/services/site/src/docs/content/providers.mdx
