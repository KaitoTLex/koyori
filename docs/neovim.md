# Neovim embedded profile

Use the matching binary and `share/koyori/koyori.nvim` runtime directory (or the source `koyori.nvim`). For a vix1 migration, load ToggleTerm first, leave `shade_terminals=false`, remove the old slop launcher and its **terminal** Space mapping at the owner, and keep the other parent maps including `+` and `-`. Don't install a terminal leader map. Then, in a trusted project directory:

```lua
vim.g.mapleader = ' '
require('koyori').setup({bin='koyori', mappings=true, toggleterm=true})
```

Mappings and ToggleTerm are opt-in. Without `toggleterm=true` the plugin uses a native float and argv launch. With it, the plugin reserves hidden float 101 and passes only the restricted executable path and fixed switches as the command. Trust the shell and executable. Ordinary mappings launch the first ready agent of the boot order (by default Claude Code, else Codex, else Antigravity, else Fake), which asks before trusting the folder; every child refuses reuse from another cwd, and ToggleTerm `autochdir` must stay off because it would type `cd …` and Enter into the prompt. No source text goes through shell or terminal input.

For a new trusted child only, run `:KoyoriClaude lab claude-sonnet-4-6` with a declared [gateway and model](gateways.md#trusted-claude-turns). Public identifiers only: Ex history can persist. Review the canonical cwd, route and model. Enter cancels; `t` trusts this workspace, shell, CLI, hooks, login and tools for the lifetime of this child (including other threads and the harness picker). No saved grants. Disable ToggleTerm `autochdir`. Selection travels in a child environment tuple, checked against the actual cwd and removed on startup. No discovery or send. The child opens in its prompt; press Esc, then `Space slop` to hide. Use `Space oa` in the parent to draft, inspect and explicitly press Enter in the prompt. Review with `Ctrl-X r`, choose `A` or `X`, then confirm with `y`. A trusted hidden child refuses plugin reopen/insertion from another cwd. Return to the original cwd and quit with `Ctrl-X q` before switching. This is not isolation against plugins, external terminal controls or filesystem races.

 A launch pins its project and terminal across hide/show. Close the child for a different project.

## Floats are windows onto the koyori service

Each float runs `koyori`, which attaches to the user's koyori service (started on first use) as one more window, as a terminal's `koyori` does. Ordinary mappings open the project's own session, named after its folder: the same one `koyori` in a terminal there shows, so Neovim and the terminal share its threads, each window with its own prompt, focused thread and panes, and the left pane lists the threads of every other repository open in the service. Quitting Neovim detaches the float; its turns keep running, and the next float or terminal window finds them. The float's palette and bridge stay its own: every launch names its window (`KOYORI_EDITOR_WINDOW`, the nonce of a named launch), `hello` answers with that handle as `instance`, and the plugin's palette and bridge requests carry it. `:KoyoriNew`, `:KoyoriReopen` and `:KoyoriClaude` sessions belong to their float: no other window enters them and they close with it, as the dedicated child did. The first float may wait a moment for the service to start; the plugin retries `hello` for five seconds. `service = false` in config keeps floats standalone. `$NVIM` alone selects compact chrome and parent reservations, **not** draft access. Manual `attach` is palette-only. Optional `base16` and resolved highlights still update on `ColorScheme` and re-show.

- Inside Neovim koyori edits its prompt with [Vim keys](keys.md#inside-vim-or-neovim) unless `vim = false`: Esc goes to Normal on the prompt, Esc again to reading mode, Insert keeps Vim's Insert keys (no Ctrl-X leader, readline moves, Ctrl-T or Ctrl-P there), Ctrl-C leaves Insert and never clears or quits, `:q` quits, and Space leads from Normal. The plugin maps `<Esc>` to itself in the child's terminal buffer so a terminal `<Esc>` mapping cannot swallow it; Ctrl-\\ Ctrl-N still leaves Terminal mode.
- Parent Normal `Space slop` toggles. The child opens with its prompt focused, so typing goes straight in; press Esc for Normal on the prompt (where `Space slop` already works), or twice for reading mode. In the child, surface Normal `Space slop` hides after the migration handshake. Before that, surface `Space s…` is reserved; use `:hide` with an attached parent. Check global and buffer-local maps after lazy loading. A remaining terminal Space map can delay input; the plugin warns but never deletes maps. `Ctrl-L`, `Ctrl-Esc` and `Ctrl-\\` belong to the parent. Use `Ctrl-\\ Ctrl-N` for Terminal-Normal, then `i` to resume.
- Parent `Space oa` calls `ask('@this: ')` on the selection or cursor word. `go` plus a motion, Visual `go`, and `goo` use `operator('@this ...')`. Dots mark editable input, not submission. `Space oe` calls `select()` for context. Snapshots include `@buffer` (unsaved text), `@buffers` (loaded names), `@visible`, `@marks` (local named marks), `@quickfix` and `@diagnostics` (source buffer only). Context can contain private text; inspect it before pressing Enter. The plugin only inserts into Work Normal/Insert. Other contexts refuse. The draft limit is 64 KiB.
- In the child use `Space e` (from Normal or reading mode; `Ctrl-X e` from the prompt with `vim = false`) or `:editor` for a parent scratch prompt. `:w` returns the replacement draft; `:q!` cancels. Saving resets draft edit history. Stale/uncertain writes aren't retried. Reopen the float to reconnect. Use `:open src/main.rs:12` or Files `e` (preview top line). No nested editor. Paths are regular project files only, restricted ASCII components without hidden or known sensitive names, symlinks or hardlinks, up to 128 KiB. The child pins previews with openat2. Neovim rechecks paths before opening but isn't a sandbox against concurrent filesystem changes or trusted editor hooks.
- The parent polls loaded project files for metadata changes, runs buffer-specific checktime on clean files and restores autoread. Dirty files retain edits and get `b:koyori_conflict`. Not a general watcher for deletes or changes preserving metadata.
- `koyori keys` is an isolated Normal key inspector. Press Ctrl-C to exit. It shows decoded events, action/prefix, common legacy collisions and parent reservations; framed paste is redacted. Don't type secrets. It can't detect keys intercepted upstream or identify raw wire encoding. Config rejects normalized duplicates within a layer, complete prefixes and collisions with embedded chords. Higher layers still override lower ones.

## Named sessions across editor restarts

Ordinary mappings open the project's own session; `:KoyoriClaude` picks a random name. To keep a thread bound to Neovim, start with no child open:

```vim
:KoyoriNew daily
" After quitting Neovim, in the same project:
:KoyoriReopen daily
```

For Claude use `:KoyoriNew notes lab claude-sonnet-4-6`, then `:KoyoriReopen notes lab claude-sonnet-4-6`. Review the name, canonical project, gateway and model **each time**. Enter cancels. Only `t` trusts this child. The executable path is checked passively; no CLI or key lookup until send. Check history, type in the prompt (it is focused on open), then Enter to send. Queues and trust do not reopen. Work drafts reopen only with [explicit project recovery](../README.md#work-draft-recovery-off-by-default). Check `Draft:disk` before inserting private context. `:discard` in the child clears the focused draft. Interrupted work stays interrupted.

Names are case-sensitive, 1–48 ASCII letters, digits, dots, underscores or hyphens; no leading hyphen, `.` or `..`. Use short public names (Ex history and Unix socket length limits). New reserves a name across projects in this state database; Reopen never creates, adopts ordinary CLI history or takes over another process. A socket already present, including a stale one, blocks plugin launch. Close any existing child first. Use a new name for changed projects, executable paths, gateways, models or accounts. The primary thread pins its Claude identity; other tabs follow the usual picker rules. An unchanged path or key reference cannot prove unchanged file contents or account. Use matching plugin and binary.

For restart PTYs run the embedded commands below with `PACKAGED=1 REOPEN=1`, then also with `NAMED_CLAUDE=1` for the trust prompt and passive executable fixture.

## Scoped transport

Control v1 `hello` must advertise `editor-v1`. Only the launched child receives a fresh 32-byte hex `KOYORI_EDITOR_TOKEN`, removed before starting runtime threads. The `editor` action carries `{instance,editor,bridge}` over a private Unix socket, never draft text or capability on argv. `editor` here is the capability, not the palette owner ID. The plugin checks the session and instance, then sends `bridge={op='attach',version=1,migrated=...}`. Poll renews a three-second lease and consumes at most one local hide/jump/edit request. Insert names the active thread. Save/cancel use a one-shot edit ID and save checks the thread and original text. An edit request that carries a `name` is an [instructions](../README.md#instructions) text from `/instructions` (2026-12-16): the float names its buffer `koyori-instructions://NAME`, and save writes that file in koyori's config folder when it changed, whatever the prompt or thread does meanwhile. Detach revokes. No Ex, keys, send, approval, shell input or arbitrary events. Treat same-UID processes and plugins as trusted; this is not isolation.

## Reproduce

From the source root in the pinned shell, with `BIN` set to the packaged executable:

```sh
python3 tests/editor.py "$BIN"
python3 tests/keys.py "$BIN"
python3 tests/embedded.py "$BIN" /absolute/path/to/nvim
python3 tests/embedded.py "$BIN" /absolute/path/to/nvim /path/to/toggleterm.nvim
python3 tests/palette.py "$BIN" /absolute/path/to/nvim
```

The optional third argument loads actual ToggleTerm and checks terminal 101 owns the focused buffer. Without it this is a native float, **not** a ToggleTerm test. Both use isolated `-u NONE -i NONE -n` outer PTYs at child widths 45 and 160 with vix1-like mappings, not a real personal config or full nixCats build. Ctrl-L is a parent receipt sentinel, not a second shell. The legacy Ctrl-Esc mapping is installed, not proof that every terminal delivers it. These tests don't establish mouse forwarding, kitty negotiation or full binding parity.
