# koyori: build brief

koyori is a terminal "agent harness
control surface" in Rust: one TUI
program that drives the coding-agent
CLIs I already have (codex, claude,
agy, ...) instead of calling model APIs
itself.

- Product and behaviour: T3 Code
- Terminal feel: opencode
- Actions and remote control: zellij
- Keys: Vim, as in my Neovim config
- Its own: todos, staying in the loop,
  Docs mode
- Model routes: CLI logins, Bifrost,
  OpenRouter
- Shipped as a Nix package

It is one package, one binary, one
process. No daemon, no background
service, no client/server split. The
crate and the binary are both named
`koyori`.

## Why this shape

This replaces opencode in my daily loop:
standalone in kitty first, then inside
my Neovim, and remote-controlled from
scripts and other tools. It stays a
program I start and quit like any
other.

I also want to stay the engineer in
charge while agents write the code.
koyori must keep me informed enough to
steer, and help me understand what was
written.

## M0: study first, no app code

These tools change monthly. Read the
real thing; don't trust memory.

- T3 Code: github.com/pingdotgg/t3code
  Read docs/README.md, docs/user/*
  (install, permission-modes,
  source-control, providers-acp) and
  docs/internals/01_architecture.md.
  It is client/server; koyori is not.
  Copy the product, not the topology.
- opencode: TUI, agents, keybinds,
  commands.
- zellij: actions and `zellij action`,
  modes, layouts, status bar. Also
  kitty's remote control (`kitty @`).
- My Neovim config,
  github:kaitotlex/vix1: lua/keymaps.lua,
  lua/plugins/slop.lua (opencode today),
  lua/plugins/toggleterm.lua, init.lua,
  lua/scripts/, tests/ and flake.nix.
  It is the reference for Vim ready.
- Each harness binary: --version,
  --help, and its headless or protocol
  docs.
- Bifrost and OpenRouter: their guides
  for coding-agent CLIs.

Write these, then stop for my review:

1. docs/parity.md: every T3 Code feature
   and interaction mapped to its TUI
   equivalent, tagged v1 / later / won't
   (with the reason). Include shortcuts,
   labels, badge states, empty states.
   Nothing is dropped silently.
2. docs/harnesses.md: per binary: path,
   version, protocol, capabilities, how
   login state is checked, how to force
   read-only, how to attach an MCP
   server per session, how to point it
   at a custom endpoint, whether it
   runs on NixOS as shipped.
3. docs/architecture.md: crates, action
   registry, control protocol, event
   model.
4. docs/keys.md: the full default
   keymap per mode and context, the
   legacy-terminal fallback for each
   binding, and every key vix1
   reserves in terminal mode.

Todos, Staying in the loop and Docs
mode below are koyori's own. Study T3
Code's nearest pieces (side chat,
review guides, viewed-file marks, line
comments), but this brief decides.

## Architecture

- One process. `koyori` opens the TUI
  and does everything itself: harness
  child processes, PTYs, git, state.
  Nothing keeps running after I quit;
  quitting with turns in flight asks
  first.
- Two crates at least: an engine
  (threads, adapters, git, gates,
  state) with no terminal code, and
  the TUI on top. That split is for
  tests, not for running a service.
- One action registry. Keybindings,
  the `:` action line, the command
  palette, slash commands and remote
  control all dispatch the same named
  actions.
- A modal keymap engine: modes and
  contexts, multi-key sequences with a
  timeout, Vim notation, profiles
  (default, embedded).
- State in SQLite in the XDG state
  dir: an append-only event log plus
  current-state tables. Threads reopen
  after a restart and continue through
  the harness's own resume.
- Several instances may run at once
  (one per kitty window). They share
  the database safely: WAL, and one
  owner per thread.
- Rust stable, ratatui + crossterm,
  tokio. Check crate versions and APIs
  on docs.rs instead of recalling them.

## Harness adapters

- Find each binary in this order:
  path set in config, ~/.local/bin,
  then $PATH. `koyori doctor` shows
  what was found, its version, login
  state.
- If one is missing, print the
  provider's official install command.
  `koyori harness install <name>` may
  run it into ~/.local/bin, only when
  I ask. Never download or update on
  your own.
- Never read, copy or reuse a harness's
  credentials. Inference always goes
  through a harness, never straight
  from koyori to a model API.
- Use structured interfaces. Never
  scrape ANSI output.
  - codex: `codex app-server`
    (JSON-RPC on stdio; generate the
    schema from the binary).
  - claude: stream-json headless mode,
    in and out, plus whatever it
    offers for permission prompts.
  - agy (Antigravity CLI): `agy acp`.
    Its print mode cannot pause for
    approvals.
  - opencode and anything else: a
    generic ACP client (see the
    agent-client-protocol crate).
  - Last resort: the harness's own TUI
    in an embedded PTY pane.
- One Harness trait plus capability
  flags: streaming, approvals, plan
  mode, plan updates, effort levels,
  model list, resume, rewind,
  subagents, images, read-only mode,
  per-session MCP, custom endpoint.
  The UI reads capabilities, never
  provider names.
- Normalise into one event model:
  thread > turn > items (text and
  reasoning deltas, tool calls, file
  changes, approval requests, plans,
  usage).
- koyori tools: every harness session
  that can take an MCP server gets one
  (`koyori mcp`, a stdio shim that
  relays to the running instance):
  read and propose todos, set a todo's
  status, log a decision, ask me a
  question. Tell each session the
  tools exist in whatever way that
  harness supports. Without MCP, those
  features fall back to what the event
  log shows.
- Ship a deterministic fake harness
  and recorded-transcript fixtures so
  tests need no login.

## Gateways: Bifrost and OpenRouter

A thread runs a harness either on that
CLI's own login or through a model
gateway I configured.

- Built in: OpenRouter (API key) and
  Bifrost (my gateway's base URL, plus
  a key if it needs one). More can be
  added in config as OpenAI-compatible
  or Anthropic-compatible endpoints.
- Input: a `/connect` flow and a
  Settings form with URL and key
  fields, and the same in config. A
  key comes from an env var, a file
  path or a command. The in-app input
  saves it to a 0600 file in the state
  dir. Keys never appear in config,
  the database, logs or the event log.
- Apply a gateway per harness process
  through that CLI's documented
  settings (env vars, flags, config
  overrides). Don't rewrite a CLI's
  own config or login. If a CLI only
  reads providers from its user-level
  config (check Codex), show me the
  exact change and make it only when
  I confirm.
- A custom endpoint may need no key,
  sit on loopback, take over a minute
  to its first token and not list its
  models. Allow per-gateway timeouts
  and hand-declared models (context
  and output limits, tools, reasoning,
  images). vix1's flake.nix declares
  one for opencode; it must work here.
- Each adapter declares which gateway
  API shapes it accepts. If a harness
  can't use a custom endpoint (check
  agy), the picker says so up front.
- Model picker: login models and
  gateway models side by side, grouped
  by route. Fetch a gateway's model
  list with my key and cache it. That
  and a health check are the only HTTP
  calls koyori makes itself.
- The composer bar shows the route in
  use. Show the cost a gateway
  reports, if it reports one.
- Agent presets can name a route and a
  model, so the docs subagent can run
  on a cheap gateway model.
- `koyori doctor` checks each gateway:
  reachable, key accepted, which
  harnesses can use it.
- T3 Code calls these extra provider
  instances. Study how it handles
  them.

## UI: T3 Code's model, opencode's hands

Match T3 Code's labels, state names and
information hierarchy exactly. Translate
its visuals (icons, spacing, motion)
into terminal idioms. Panels collapse
and resize, and the layout must still
work at phone width (~45 columns).

- Left: Inbox with a count, then
  projects > threads, with working /
  needs-approval badges, elapsed time,
  provider glyph. Pin, snooze, settle,
  archive.
- Centre: timeline of messages,
  tool-call activity, subagent cards,
  turn summaries, and markers when
  model or effort changes.
- Composer bar: model, effort, route,
  permission mode, active gates,
  workspace (current checkout or new
  worktree), branch. Normal and plan
  mode.
- Right tabs: Diff (latest turn,
  commits, uncommitted, branch), Files,
  Terminal, Todos, Activity, Subagents,
  Thread details.
- Bottom: a zellij-style hint bar that
  always shows the current mode's keys.
- One key toggles Work view and Docs
  view.

Carry over from T3 Code:

- Approval cards: approve, decline, or
  reply to redirect.
- Queue vs steer while a turn runs.
- Permission modes: supervised,
  auto-accept edits, auto, full access.
  Map them to what each harness
  supports; fall back to supervised.
  The new-thread default comes from
  config.
- Checkpoints as hidden git refs around
  every turn, with rewind and
  fork-from-turn.
- Commit, push, open PR.
- Mid-thread provider switch with a
  context handoff.
- Usage view and command palette.

From opencode: leader-key chords, `@`
fuzzy file mentions, `!` shell, `/`
commands (including my own), $EDITOR
for long prompts, undo and redo,
session fork.

Default keys are Vim's (see Vim ready).
T3 Code's shortcuts stay available
through a configurable `mod` where they
don't collide.

Many sessions: any number of threads
running at once on different harnesses
and models. Background ones keep going
and notify me. Splits and tabs to watch
several at once.

Models and agents must be trivial: one
chord plus a fuzzy pick, favourites,
per-project defaults. An "agent" is a
named preset in config (harness, route,
model, effort, permission mode, optional
prompt add-on) that I can cycle with
one key.

## Todos

One pane, two sources:

- Mine: a per-project list. Add, edit,
  reorder, tag, check off. Kept in
  koyori's state; optionally exported
  to a markdown file in the repo on
  every change.
- The agent's: each harness's own plan
  or todo updates, mirrored live per
  thread.

Links:

- Dispatch a todo: start a thread from
  it with a chosen agent preset, or
  queue it to a running thread.
- A thread lists the todos it serves.
  A todo shows its thread, its state
  and the commits that closed it.
- Promote an agent's plan item into my
  list. Agents may propose todos; only
  I accept them.
- States: todo, doing, blocked, done.
  An agent may close its linked todo;
  I can reopen it.

## Staying in the loop

At any moment I must be able to answer
"what is being built, and did I agree
to it?" without reading every token.

- Turn summary: when a turn ends, a few
  lines of fact from the event log
  (files touched, +/- lines, commands,
  tests and their results) plus the
  agent's own closing note.
- Activity: a per-project timeline of
  turns, commits, todo changes and
  decisions, filterable by thread or
  path. On start, or when I come back
  after being idle, show it as a
  catch-up digest since I last looked.
  Also `koyori status`.
- Inbox: one queue across all threads
  for what needs me: approvals,
  questions, turns to review, failed
  runs, proposed todos, fired gates.
- Decisions log: agents record notable
  choices (new dependency, schema or
  API change, deleted code, departure
  from the plan) with a reason. I can
  veto one; the veto goes back to the
  thread as a steer.
- File marks: which thread last touched
  a file, what I haven't reviewed, and
  a warning when two threads edit the
  same file.
- Review: mark a file or hunk as
  viewed; comment on a line and send
  the comments to the thread.

Gates, set per project in config:

- Plan first: no edits until I approve
  the plan.
- Watch paths: globs that always need
  approval, or always notify.
- Size brake: pause a turn past N files
  or N changed lines.
- No commit, push or PR without me.
- Budget: pause a thread at a token or
  time limit.

Enforce gates by answering the
harness's approval requests from a
rules engine in koyori. Where a
harness acts without asking (full
access), a gate can only detect and
pause: interrupt, checkpoint, notify,
offer rewind. Show in the composer bar
which gates are enforced and which are
detect-only. A fired gate lands in the
inbox with its evidence (diff, command
or plan) and approve / decline / reply.

## Docs mode

A toggle, per thread or per project,
that swaps the work view for a Docs
view. The worker keeps running in the
background. Docs is where I go to
understand what it is writing.

- It is a subagent: a second harness
  session with its own preset (`docs`
  in config: harness, route, model,
  effort, prompt), strictly read-only.
  Don't offer a harness here if it
  can't guarantee read-only.
- It never talks to the worker and
  never edits the repo. It reads the
  event log, the diffs and the files.
- It runs only while a Docs view is
  open. On open it catches up from the
  log, then updates once per finished
  turn, not per token. Show its token
  use and cap it in config.
- Its default prompt, which I can
  edit: give me the context I need to
  follow this work. What is being
  built and why, how the new code fits
  the existing structure, what to read
  first, what is risky or undecided.
  Point at file:line. Say when unsure.
  No praise, no restating the diff.
- The view has four parts:
  - Now: a line or two on what the
    worker is doing.
  - Walkthrough: each finished turn
    explained, newest first, with
    jump-to-file links.
  - Map: a short living overview of
    the project's modules and how they
    connect, revised as code changes.
  - Ask: my questions go to the docs
    subagent, never the worker. One
    key turns an answer into a steer
    or a todo for the worker.
- Depth setting: skim, normal, teach
  (also explains the concepts and
  language features being used).
- Persist Walkthrough and Map per
  project; optional markdown export
  into the repo.

## Customisation

One hot-reloaded TOML config in
~/.config/koyori plus drop-in files:
keybindings with contexts, themes,
startup layouts, agent presets (incl.
`docs`), gateways, custom slash
commands, statusline segments, gates,
per-project overrides and actions.
Every setting lives in files, none
only in the database, so the whole
setup can be kept in git.

KOYORI_CONFIG names an extra config
file merged over the user config, so
a wrapper can inject settings from the
Nix store (vix1 does this for opencode
with OPENCODE_CONFIG).

Default themes: kanagawa wave (dark)
and lotus (light), following the
system light / dark setting the way
vix1's lua/scripts/system-theme.lua
does.

## kitty first

Use the keyboard protocol (so
ctrl+enter and shift+enter are
distinct), truecolor, undercurl, OSC 8
links, OSC 52 clipboard, desktop
notifications, the graphics protocol
for image attachments, and the mouse.
Detect capabilities at runtime and
degrade cleanly: it must also run
inside multiplexers and Neovim's
:terminal.

Don't trust TERM=xterm-kitty alone;
over SSH it is forwarded. Probe the
terminal, and use `kitty @` only when
KITTY_WINDOW_ID is set and it answers.
Then do what my Neovim does: zero the
window padding and match the
background while koyori runs, and
restore both on exit or suspend.

## Remote control

Modelled on `zellij action` and
`kitty @`: a CLI that drives a running
instance. No network listener.

- While it runs, each instance listens
  on a unix socket in XDG_RUNTIME_DIR
  (mode 0600), named by session:
  `koyori --session name`, default the
  project directory's name.
- `koyori action <name> [args]` sends
  any registered action: new-thread,
  send, queue, steer, approve, decline,
  interrupt, focus, set-model,
  set-agent, toggle-docs, todo-add,
  and the rest.
- Queries print JSON: `koyori ls`,
  `koyori status`, `koyori inbox`,
  `koyori tail` (live event stream).
- Target with --session, or
  KOYORI_SESSION, which koyori exports
  into every terminal and harness it
  starts.
- The wire format is JSON lines,
  documented and versioned. The Neovim
  plugin speaks it.
- From another machine it is just
  `ssh host koyori action ...`.
- Run well inside zellij and tmux:
  detect them, degrade features, and
  ship a zellij layout. To leave
  agents running while I disconnect I
  run koyori inside zellij; koyori
  itself never outlives its terminal.
- The inbox and the catch-up digest
  must be fully usable at phone width.

## Vim ready

The reference is my Neovim config,
github:kaitotlex/vix1 (a nixCats flake;
`vim` there is Neovim). koyori must
drop into it where opencode sits today,
and every key must do what I expect.
Target Neovim only.

Vim keys inside koyori:

- Modal. Normal mode moves around:
  h j k l, gg / G, ctrl-d / ctrl-u,
  { } by turn, / ? n N to search, zz,
  v to select, y to yank, `:` for the
  action line with completion. i / a /
  o enter the composer; Esc leaves it.
- The composer is a Vim editor:
  motions, operators, text objects,
  counts, registers, visual mode, undo
  and redo, dot repeat. Evaluate edtui
  before writing your own. List what
  is supported; what is supported must
  behave as Neovim does, checked
  against `nvim --headless` as the
  oracle.
- Leader is Space in Normal mode, with
  a which-key style popup; from the
  composer the same chords sit behind
  ctrl-x, as in opencode. Config takes
  Vim notation (<C-w>, <leader>ff,
  <CR>).
- Windows and tabs: <C-w> h / j / k /
  l, <C-w> s / v / c / =, gt / gT.
- My habits from vix1 hold here too:
  ctrl-d, ctrl-u, n and N keep the
  cursor centred; <leader>y and
  <leader>p use the system clipboard.

Inside Neovim's terminal (koyori runs
in a toggleterm float, as opencode
does today):

- Neovim keeps <C-\> for itself. vix1
  also maps <C-l>, <C-Esc> and
  <Space>slop in terminal mode. The
  embedded profile never binds or
  needs any of them.
- Detect the editor ($NVIM) and switch
  to the embedded profile and minimal
  chrome without being told.
- Don't assume the kitty keyboard
  protocol or graphics reach koyori
  through Neovim. Probe and fall back:
  every action needs a binding that
  works with legacy key encodings.
- Esc is instant and never mistaken
  for the start of another key.
- No nested editors. "Open file:line"
  and $EDITOR prompts go to the parent
  Neovim.
- Resize, focus, mouse, paste and
  truecolor survive the float being
  hidden, shown and resized.

The plugin (koyori.nvim, Lua, in this
repo, speaking the control socket):

- The same surface as the part of
  opencode.nvim that slop.lua calls,
  so my migration is a rename:
  ask("@this: "), select(),
  operator("@this ..."), plus
  toggle() for the float.
  Keep my keys: <leader>oa,
  <leader>oe, go / goo, <leader>slop.
- Context placeholders: @this
  (selection or cursor), @buffer,
  @diagnostics and the others
  opencode.nvim offers.
- Buffers reload when an agent edits
  their files.
- Inside the float, <Space>slop is
  handled by koyori's Normal mode,
  which asks the editor to hide it.
  Neovim then needs no terminal-mode
  map on a printable key, so spaces
  typed in the composer never wait on
  a mapping timeout.
- The float follows the editor's
  colours: send the active highlight
  colours to koyori on ColorScheme.
- Plugin and binary compare protocol
  versions on connect and say clearly
  when they differ.

Proof, modelled on vix1's
tests/terminal.py:

- A real-PTY suite: start the real
  binary under a controlling PTY, send
  literal keystrokes, poll for stable
  state through the control socket,
  enforce time limits. Private HOME
  and XDG dirs, no network, fake
  harness only.
- Run every default binding twice:
  with the kitty keyboard protocol and
  with legacy encodings. Run the
  layout at 160x48 and at 45 columns.
- A second suite starts a real Neovim
  on a vix1-like fixture (leader
  Space, the same terminal-mode maps,
  a toggleterm float), opens koyori in
  it and drives literal keys through
  Neovim. koyori's bindings work,
  vix1's own keys still work, the
  plugin mappings do their job.
- That suite takes a path to any nvim,
  so `nix run .#test-vix1` runs it
  against the real vix1 build. Keep
  that out of the default check; its
  closure is large.
- `koyori keys`: an interactive tester
  that shows what koyori receives and
  flags bindings this terminal can't
  deliver.
- On config load, report conflicts:
  duplicates in a context, bindings
  shadowed by a prefix, and bindings
  an enclosing editor reserves.

## Nix packaging

A plain package, not a service. The
flake exists from M1 (I develop in its
devShell) and is finished as the last
milestone. Check every API against
current nixpkgs, crane and home-manager
docs.

- Outputs: packages.default and
  apps.default, devShells.default,
  overlays.default, checks, formatter,
  and a small home-manager module.
  Systems: x86_64-linux and
  aarch64-linux.
- Build with crane from the committed
  Cargo.lock, toolchain pinned in
  rust-toolchain.toml. No network at
  build time, no downloads in build.rs.
- Wrap runtime deps (git at least)
  rather than assuming PATH. Install
  shell completions and a man page.
- Never package the harness CLIs.
- Export koyori.nvim as a package and
  through the overlay, built from the
  same commit as the binary, so vix1
  takes both from one input and they
  never drift apart.
- Follow vix1's flake where it fits: a
  Linux-only check that runs the
  terminal suites in the build
  sandbox, and a `fullscreen` app that
  opens koyori in a fullscreen kitty
  window.
- The module only writes config:
  enable, package, settings (rendered
  to TOML), theme and keybinding
  files, harnesses.<name>.package or
  .path, and gateways with a keyFile.
  Keys are file paths, never option
  values, so they stay out of the
  store. I use agenix.
- Config may be a read-only symlink
  into the Nix store. Never write to
  it. Mutable state (favourites,
  recents, saved keys, database) goes
  in the XDG state dir. An in-app
  settings change writes a separate
  override file, or says why it can't.
- `koyori doctor` on NixOS: if a found
  harness can't start because its
  loader is missing, say so and point
  to nix-ld or the nixpkgs package. If
  a harness lives in /nix/store, never
  offer to install or update it.
- Checks: build, clippy, fmt, the test
  suite (sandboxed, fake harness only)
  and both terminal suites from Vim
  ready.
- `nix build`, `nix run` and
  `nix flake check` pass on a clean
  checkout.

## Not in v1

Built-in browser, device or simulator
panel, voice, mobile apps, web client,
network attach and pairing, workflows,
webhooks, scheduled tasks, issue
trackers. List each one in parity.md.

## Milestones

Each one builds, passes tests and has a
short demo in the README before the
next starts.

- M0: study and docs, then stop.
- M1: flake and devShell, engine and
  TUI shell, state, config, themes,
  modal keymap, action registry,
  control socket, fake harness, PTY
  test rig.
- M2: real adapters, doctor, gateways,
  pickers, approvals, plan mode,
  queue / steer, Vim composer.
- M3: projects, worktrees, checkpoints,
  diff, files, terminal, git actions.
- M4: koyori tools, todos, turn
  summaries, activity, inbox, decisions
  log, gates.
- M5: Docs mode.
- M6: splits and tabs, thread actions,
  palette, notifications, handoff,
  layouts.
- M7: remote control complete: every
  action, JSON queries, zellij and
  tmux behaviour, narrow layout.
- M8: Vim ready: embedded profile,
  koyori.nvim, key audit, both
  terminal suites green.
- M9: Nix packaging: plugin package,
  module, checks.

## Ground rules

- One program. Don't add a daemon, a
  background service, a network
  listener or a client/server split,
  even if a reference does it that way.
- Own name and branding: koyori. T3
  Code's source is MIT, but its name
  and logo are not licensed. This is
  an unofficial "inspired by" project.
  Keep licence notices on anything you
  port.
- My machines run NixOS. Work inside
  the flake's devShell; see Nix
  packaging.
- Tests: TUI snapshots (TestBackend),
  adapters against fixtures, the PTY
  suites, and one end-to-end test per
  milestone through the fake harness,
  including gates, a fake gateway and
  the docs subagent.
- If the references and this brief
  disagree: references win on T3 Code
  behaviour; this brief wins on
  architecture and on koyori's own
  features.
- Ask me only when a choice would
  change the architecture. Otherwise
  decide, and log it in
  docs/decisions.md.
