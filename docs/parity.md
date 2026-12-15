# koyori parity review · M0

Reference: [pingdotgg/t3code at `29b539fc012a842c5795e15bba8a9057ff903649`](https://github.com/pingdotgg/t3code/tree/29b539fc012a842c5795e15bba8a9057ff903649), public depth-one checkout. Static review of the [documentation index](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/README.md), user guides and implementation, not a running-client test. English desktop/web is the baseline; variant, beta, privileged and provider-only paths are not universal defaults. Numbers link to the pinned checkout. Decisions are proposals against `docs/brief.md` (especially lines 94–98, 255–329 and 749–815) and the subsequent opencode visual style / terminal and Neovim Base16 requirement. They do not claim implementation or verified local harness capabilities.

**v1** is an acceptance target through M9, conditional on reported capabilities. **later** is a separately testable extension. **won't** rejects a mechanism or product surface, not necessarily its user goal. Corresponding rows split mixed features. A disabled action must explain why, not silently change target or weaken permissions. The shortcut ledger gives the upstream defaults, not a second Vim keymap. User actions below mean one action registry accessible by key, palette, `:`, applicable slash commands and local control. Pointer verbs also have keyboard paths.


## 1. Entry, ownership and layout

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| First launch | Welcome can Skip for now, Set up, Show command, Start without an agent, reopen via About; need a ready provider to actually run. [1][s1] [2][s2] [3][s3] | **v1** — Nix package, launch in cwd; let users browse history, add folders and draft before setup. Doctor reports path, version, login status or unknown, missing loader and official install guidance. Explicit install only, never update store binaries. |
| Import projects and their threads | Review all, select existing conversations; ACP List sessions depends on agent. [2][s2] [4][s4] | **later** — Explicit project-scoped importer after deduplication, identity and resume checks. Native resume of koyori threads is v1. |
| Distribution and service | Shell installers, npx, bundled desktop CLI, PATH, WSL, stable/nightly, managed provider updates, service install, startup and database maintenance. [1][s1] [5][s5] [6][s6] | **v1** (2026-12-15) for the service: one background service per user owns every session, as opencode's; `koyori` in any terminal or Neovim float attaches as a window, quitting detaches and work keeps running, `koyori service start\|stop\|restart\|status\|run`, `--standalone` keeps one process. **won't** for the rest: Linux Nix owns releases; no updater, bootstrap downloads, other OS packages or system service install. |
| Reopen or restart | Server owns workspace, Git, history and effects. Acceptance commits intent; effects and projections have separate lifetimes. Upstream replay is bounded. [7][s7] [8][s8] [9][s9] | **v1** — The service process (or a standalone one) owns workspace, Git, history and effects; SQLite WAL, append-only events and projections, one owner per thread. Restore drafts and attempt native resume. Distinguish interrupted from completed; never resend uncertain writes automatically. |
| Workspace | Resize/hide sidebar, conversation, composer, thread details, right panel + tabs. Open in main view or modifier/middle-click; selected range close, reopen last closed. [10][s10] [11][s11] [12][s12] | **v1** — Collapsible resizable Vim splits and tabs. Left Inbox count then project tree, centre timeline and composer, right Diff, Files, Terminal, Todos, Activity, Subagents, Thread details. Preserve each scroll position and draft; bottom mode keys stay visible. |
| Focus | F6 / Shift+F6 cycle visible areas with memory. Tab visits actions, arrows browse without activation, Enter opens/toggles, Left/Right fold, F2 rename, Shift+F10 menu. Palette dismissal returns to chat composer or prior control. [13][s13] | **v1** — Add j/k, h/l and context actions. Restore focus on close; narrow to one pane with stacked navigation at 45 columns. Keep target, state, permissions and Inbox visible; wrap evidence and controls, never truncate the decision. |
| Pop out into window | Desktop beta, isolated panels; Return to main window / Bring back here without stopping work. [10][s10] | **won't** for OS window management — use splits or tabs, or open `koyori` in another terminal: one more window onto the same service, with its own thread, prompt and panes. |
| Appearance | Change theme, Change appearance, composer context density, panel animations, custom themes. [14][s14] | **v1** — opencode visual style: quiet surfaces, compact prompt block, restrained separators, inline context and transient pickers. Follow terminal Base16 standalone and parent Neovim highlights/Base16 on ColorScheme embedded; retain Wave/Lotus as dark/light fallbacks, not forced RGB. Proposed roles: 00 background, 01 panels, 02 selection, 03 muted, 05 text, 08 failure/removal, 0A approval, 0B success/addition, 0D focus/work, 0E input. Pair colour with words and signs. |
| Theme editor and custom CSS | Environment themes, creation, duplication, browser CSS and recovery. [14][s14] | **won't** — No CSS runtime or remote theme writes. Hot-reload TOML, report conflicts, use mutable overrides outside read-only store paths. Probe colours, graphics and keys; restore kitty padding/background on exit or suspend. |

## 2. Projects, drafts and thread lifecycle

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Add project | Add Project by folder or desktop drop, Pin project, Unpin project, Copy path, Project settings, Archive, Organize, icons or monogram. [1][s1] [15][s15] [16][s16] | **v1** — Local path picker and project menu; validate directory, choose initials/glyph, reorder pinned first, hide archived projects with restore path. Keeps working sets small. |
| New thread | Multiple projects prompt unless scoped; Shift-click uses current. Last model/options and mode yield to overrides. New thread in this worktree reuses checkout. [10][s10] [17][s17] | **v1** — Separate unsent draft per target; show resolved preset, model, workspace, branch and permissions before Send. Avoid accidental shared edits. |
| No project | Scratch directory, no Git controls; Turn into project then Initialize Git. Deleting thread leaves files. [10][s10] | **v1** — Private XDG scratch outside Git; reject unsafe nesting, promote in place. Never conflate conversation deletion with folder deletion. |
| Send in background | New draft submits then opens another with same branch and workspace mode; idle existing thread sends and advances, last goes to new draft. [10][s10] [18][s18] | **v1** — Distinct send-and-next/new actions, only advance after acceptance; notify offscreen for parallel sessions. |
| Multi-model fan-out | Shift-click several models on a fresh Git draft; each gets separate thread and worktree. [10][s10] | **later** — Multi-select after partial-failure and cost confirmation UX. v1 can repeat background sends explicitly. |
| Move to project… | Idle only; retains link and history, not files. Missing folder blocks sends: Check again, Change project folder, Choose folder for worktree, Continue without project. [10][s10] | **v1** — Preview affected threads, revalidate cwd and resume compatibility, offer scratch. Never run in an implicit fallback directory. |
| Sidebar order | Pinned, Active, optional Working, Snoozed, Settled. Working gathers unpinned running/waiting work; returns to Active top on finish/input/failure. Boring sidebar (group by project) disables Working shelf and Active drag sorting. [10][s10] [19][s19] [20][s20] | **v1** — Default to project folders with Working badges, not duplicate shelf. Keep pin order, collapse state, elapsed time, provider glyph, project filter and Show all projects. Offer flat shelf mode for triage. |
| Row badge resolver | Preparing gives Setting up; working gives Goal or Working; waiting gives Waiting; approval gives Approval; input gives Input; limited gives Limited; failed gives Failed. Only otherwise: Woke before unread Done, else no badge. [21][s21] | **v1** — Keep exact strings and priority. Done is not a permanent completion state. Inbox counts distinct unresolved items, not every row or every tool. Guest Request excluded with sharing. |
| Search and empties | Searching thread messages… / Couldn't search thread messages / No threads found. No projects yet, Add project; No threads yet, No threads in these projects yet, No active threads in these projects. Could not load older threads. Retry. [22][s22] [16][s16] | **v1** — Show exact applicable message with retry, clear scope or create action; page older Settled without losing selection. Distinguish no data from a failed query. |
| Menus and bulk | Pin, unpin, rename, mark unread, delete, move, drag-range Settle / Un-settle / Wake; Esc cancels. Undo for unpin, settle, snooze, archive or discard draft lasts 5 seconds. [16][s16] [10][s10] [11][s11] | **v1** — Visual range plus action preview and explicit delete confirmation. Undo reversible batches, not external effects or deletion. Empty title rejected. |
| Settle | Still searchable, message reopens. Closes idle terminals and stopOnSettle actions. Default automatic after 7 idle days or linked PR merged/closed; running, blocked or waited-on work prevents it. Keep threads with a PR; Auto-settle behavior → Never. [10][s10] [23][s23] | **v1** — Persist rule and exemption. Evaluate on startup and while alive against known events only, not via background service. Unknown PR status cannot trigger automatic closure. |
| Snooze | Presets, Custom… date/time or duration, Indefinitely, Wake thread. Work continues; approval, question, error or message wakes early. [10][s10] [24][s24] | **v1** — Store deadline, reconcile missed wakes on reopen; never hide an outstanding decision. |
| Archive | Removed from search and list; Settings → Archive restores; refuses new messages. Active delegated work must finish or stop. [10][s10] [25][s25] | **v1** — Reject sends from all entry points until unarchived; confirm child impact and keep history distinct from delete. |
| Thread groups beta | Add to group…, Move to group, New thread in group, remove, drag headings, rename, ungroup, aggregate urgent status, group actions. Forks can inherit; all settled hides; snoozed group can impart wake time. [10][s10] | **later** — Defer separate goal hierarchy and batch inheritance until project folders and linked todos are proven. |
| Offline shelf sync | Pending / Waiting to sync; remote changes can win. [10][s10] | **won't** — Local transactions and owner conflicts instead; no offline replicas. |
| Palette and references | Search title, branch, PR, project, messages, quoted phrase. Copy reference prefers PR URL over thread chip; Copy link forces thread, Copy other → Thread ID. [10][s10] [11][s11] | **v1** — Fuzzy picker with exact phrases, action filter, stable IDs, OSC 52 or selectable text. Open search hits at source. Avoid leaking private text via share links. |

## 3. Compose, run and intervene

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Prompt editing | Enter sends or requires mod+Enter per Send shortcut. Shift+Enter newline. ArrowUp from empty recalls older prompts with mentions, ArrowDown returns; editing detaches recalled draft. [17][s17] [11][s11] [26][s26] | **v1** — Vim composer with explicit insert/normal boundary, undo/redo and external editor round-trip; preserve multiline paste, cursor and draft. In Neovim use parent, not nested editor. |
| Rich text composer | Live Markdown triggers, list/quote continuation, indent/outdent with Tab/Shift+Tab, wrap selection, fenced-code Enter rules. [17][s17] | **later** — Plain Markdown first. Offer syntax-aware helpers only if they preserve Vim operators and counts. |
| Paste and stash | 120,000 characters; 32 KiB+ or overflow becomes attachment, mod+Shift+V forces inline. mod+S stashes prompt and attachments; empty restores or opens list. 100 slots, uploads expire after 24h. [17][s17] [27][s27] | **v1** — Confirm conversion, validate limits before send. XDG stash with explicit removal and Attach again for missing files; no artificial upload expiry locally. |
| Attachments | Pick, paste or drop; image shelf and optional chips, last file chip removal drops file. Images 10 MiB each/80 MiB total; other files 50 MiB with local/direct exceptions. Interrupted upload needs reattachment. [17][s17] [28][s28] | **v1** — Paths, preview, remove and retry, respect stricter adapter limits. Probe kitty graphics or show filename, size and type. Never pretend a video path is decoded input. |
| Rich media | Automatic photo conversion/resizing, video preview, save/share, remote large-file transport. [17][s17] | **later** — Local external viewer first. Defer codecs and conversion to avoid heavyweight dependencies. |
| Context chips | @ files/folders, threads (also pasted links), projects insert paths without switching cwd; @model suggests delegation without changing selection. # recent PRs prioritizes links. Cite assistant or expanded plan, edit comment, jump back. [17][s17] [29][s29] [30][s30] | **v1** — Fuzzy menus and visual selection, inspect/remove chips, preserve source and range. Restrict PR choices to locally linked items until host browsing exists. Mark outside paths and require consent. |
| Commands and skills | /model, /side, /btw, /clear; provider commands at start only, app commands and $ skills on any line. App, Repo, Project, Personal, System, Provider scopes. No matching command. No matching files or folders. No skills found. Try / to browse provider commands. [17][s17] [30][s30] [29][s29] | **v1** — Distinct command and skill results with scope, capability and empty feedback; custom slash entries, ! shell and /connect through registry. Never auto-execute pasted text. |
| Context lifecycle | /compact if supported, /clear keeps UI history above New session. Restart agent session reloads tools. Context window optional; Compact and send or keep context. [17][s17] [31][s31] | **v1** — Distinguish clear, compact, restart and fork. Show reported capacity or unknown; warn before lossy operations. Preserve transcript locally. |
| Goals | /goal criteria, inspect, clear, pause/resume where supported; stop pauses some providers but leaves Claude goal active. [17][s17] [32][s32] | **later** — Defer automatic cross-turn continuation until gate budgets and stop semantics can be verified. Native command passthrough must disclose behaviour. |
| Suggest next prompt | Empty composer prediction after completion; Tab/Right accepts, Escape dismisses. Uses plan allowance even if ignored. [17][s17] | **later** — No speculative calls in v1; later explicit opt-in only via harness. |
| Queue vs Steer | Queue holds next turn. Steer injects now when supported. Alternate shortcut inverts selected default. Steer · waiting to be read until consumed between steps. [17][s17] [31][s31] [33][s33] | **v1** — Keep pending, delivered and failed distinct. Unsupported steering offers explicit queue, not a silent substitution. Preserve attachment and draft on error. |
| Queue management | Send now starts if stopped, steers if running, advances slash command or skips compaction as applicable. Alt+Up at prompt start edits newest. Update queued message, Cancel, Remove from queue; oldest quick-send. [34][s34] [17][s17] [31][s31] | **v1** — Ordered per-thread list with stable IDs. Save/restore unrelated draft around edit; prevent double submission and show a conflict if already consumed. |
| Interrupt | Escape outside inputs or in empty composer subject to overlays; Stop generation, Interrupt, Stopping… [11][s11] [31][s31] | **v1** — Escape first dismisses overlay or exits insert. Explicit interrupt remains reachable; show pending until acknowledged, keep partial output and queued choices. |
| Permissions | Settings → Threads → New threads → Permissions defaults to Full access upstream. Supervised asks for commands/changes; Auto-accept edits allows edits; Auto delegates risk review; Full access bypasses normal requests. Read-only work can proceed, questions and some native prompts still appear. [35][s35] [36][s36] | **v1** — Explicit config and project override, propose Supervised absent config. Show effective mode, constraints and reasons. Unsupported maps down to Supervised; never imply Supervised means read-only. |
| Approval card | Default primary Decline / Approve. More approval options: Cancel, Always allow this session. Provider labels replace defaults. Claude reply declines with feedback, including named subagent. [37][s37] [35][s35] | **v1** — Show actor, operation, path/command, evidence and scope. Reply redirects via native feedback or explicit decline plus follow-up. Lock pending response by request ID, reject stale replies, never grant blanket gate exemptions. |
| Questions | Previous question, Next question, Submit answer(s). Custom answers may include attachments alone; separate drafts per question, up to 100 files per set, not for fixed-choice only. [38][s38] [31][s31] | **v1** — Navigate choices and free text without overwriting prompt, validate all before submission; allow local files when adapter can deliver them. Surface unanswered items in Inbox. |
| Planning | Antigravity documents /plan. Proposed plan has Expand plan, Collapse plan, Copy to clipboard, Download as markdown, Save to workspace and path errors. [32][s32] [39][s39] | **v1** — Normal / Plan selector distinct from permission mode. Preview, cite, request revisions or approve; export to confirmed path. Plan-first gate is separate, not implied by a planning prompt. |
| Timeline | Grouped Activity / Tool calls; Setting up worktree…, Background setup, Compacting…, Thinking, Thought, Tool call failed. Expand command, input, streamed tail, status/exit, Open diff. [40][s40] [41][s41] | **v1** — Fold by turn, reveal raw structured detail on demand, jump among turns and latest. Show text/reasoning deltas only as supplied, model/effort boundary, elapsed time and final factual summary. |
| Noise and find | Tool calls in chat: Show all, Hide successful, Hide all (Thinking), Zen hides intermediate messages too. Find searches messages and plans; Enter/Shift+Enter cycle, Esc closes. [40][s40] [11][s11] | **v1** — Filters affect display only. Keep approval/error indicators and evidence reachable; retain scroll anchor across updates, support Vim search and yank. |
| Thread details | Workspace, Version Control blocks; Space/Enter pick/drop, arrows move, Escape cancel. Show in thread details, Reset to default; usage, side chats, servers, linked items. [12][s12] [42][s42] [10][s10] | **v1** — Toggle and reorder rows. Keep cwd, branch, change counts, model, limits, lineage, linked work and review state available when sidebar hidden. |
| Dev servers | Local ports from terminals or Claude; click to open or Stop on supported OS. [10][s10] | **later** — Defer process discovery and stop until ownership is reliable. Open explicit URLs externally in v1. |

## 4. Sessions, delegation and providers

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Switch and fork | Portable handoff for switch, restart or non-native fork. Original request, recent exchanges, partial work and outcomes prioritized; no raw tools, reasoning or attachments. Default history cap 16,000 tokens, imported history ceiling 64,000 bytes. [43][s43] [44][s44] [45][s45] | **v1** — Fork at selected turn without altering parent. Prefer native resume, else disclose bounded handoff, omissions and new target. Never truncate new prompt; refuse if too large. Resolve live work first. |
| Subagents | Provider-native timeline read-only; delegated child has composer, approval routed through parent, cannot exceed parent permissions. Lineage, Show more / Show less, Stop subagent, Open in main view. [25][s25] [46][s46] | **v1** — Nested cards with agent, state and elapsed; reply via parent for native. Follow and stop supported children; parent interrupt cascades to delegated children. Never infer management from transcript text. |
| Subagents panel | Proactive opening on new spawn, dismissal respected until next spawn. Loading…, Could not load subagents, Retry, No subagents yet, Needs approval, Needs input. [10][s10] [46][s46] | **v1** — Keep long labels here versus short Approval/Input in sidebar. Focus stays on user's current decision. |
| General delegation | delegate_task can choose model and isolated worktree. [25][s25] | **later** — Defer arbitrary agent-driven orchestration pending recursive budgets and workspace ownership. v1 supports human dispatch, native reporting and dedicated Docs child. |
| Side chat | /side or /btw inherits context, folder, model and permissions. Ask in side chat quotes without sending; parent draft preserved. Hidden from sidebar; Add to chat or mention back. Unused closes delete; parent archive/delete cascades. [10][s10] | **later** — Preserve ordinary fork in v1, defer hidden interactive children and lifecycle. Not a safe substitute for strictly read-only Docs. |
| Settings → Providers | Driver, Status, Display name, Instance label, Setup, Runtime, Environment, Models, On/Off, Disabled, Reinstall needed, Incompatible, Unsupported, Limited support. Variables → Add variable distinguishes Plain text and Sensitive, stored separately. [47][s47] [1][s1] | **v1** — Per-instance identity, binary path, literal arguments, status, overrides and capability explanations. Separate route from process and model. Use doctor, manual Refresh and external sign-in, not credential inspection. |
| Model picker | Favorites, Search models..., Show more/less, Unavailable, No favorites yet, Searching project models..., No models found. Left/Shift+Tab to provider, Right to search or effort, arrows and Enter select. Agent, Effort, Reasoning, Default/On/Off. [48][s48] [49][s49] [11][s11] | **v1** — One chord fuzzy select across login and gateway groups. Preserve recents, project default and preset cycle. Show supported options only, unset means provider default. Always show active route. |
| Extra instances | Claude example separates config directory, sets ANTHROPIC_BASE_URL, sensitive ANTHROPIC_AUTH_TOKEN and explicitly empty ANTHROPIC_API_KEY; Add custom model for unlisted IDs. Codex has separate homes and account choices. [50][s50] [51][s51] [47][s47] | **v1** — /connect or Settings for OpenRouter, Bifrost and custom API shapes. Per-child documented overrides only. Show exact required config changes and confirm first. Key via env/file/command or 0600 state file; never log or persist value in TOML/SQLite. |
| Catalog | Account-specific models, custom IDs, probe deadlines, Refresh models. Antigravity does not accept arbitrary custom models in T3. [1][s1] [17][s17] [32][s32] | **v1** — HTTP only for gateway model list/cache and health. Support keyless loopback, long first-token timeout, declared context/output, tools, images, reasoning. Disable incompatible paths before selection. |
| Codex and Claude | Codex reasoning/speed, async questions, app approvals, image generation; Claude Auto, compaction, steering, limits, tasks, skills. [51][s51] [50][s50] | **v1** — Structured app-server and stream-json respectively per brief, expose only negotiated options, mirror tasks, surface native approvals. No assumption that T3 SDK features exist in a local binary. |
| Antigravity and OpenCode | Antigravity account models and thinking, goals, subagents. OpenCode versions differ; managed or external server, compaction, Allow once / Allow for workspace, Auto falls back to asking. [32][s32] [52][s52] | **v1** — agy acp and generic ACP for OpenCode, not print/ANSI scraping or managed server. Retain explicit scope, never widen a one-time decision. |
| Local ACP command | Show more, executable, literal args, display name. ACP v2 preview with v1 fallback upstream. Reads/searches unblocked; edit auto-approval limited to thread folders. Registry Auto and Full access can auto-answer. [4][s4] [35][s35] | **v1** — Local configured agents only; discover actual protocol, model, commands, approvals, terminals. Do not copy registry Auto policy absent genuine automatic review. PTY fallback clearly lacks structured guarantees. |
| Account and registry management | Registry installs/updates, browser or terminal authentication, account switching, shadow homes, connected subscriptions and remote sign-in. [4][s4] [51][s51] [2][s2] | **won't** — No managed downloads, credential copying, logins on behalf of user or automatic account changes. Offer user-invoked CLI help instead. |
| Additional first-class drivers | Cursor now redirects to Grok Build; SDK sandbox differs by OS. Kiro custom agents and supervised change review; Muse lacks Auto-accept edits. [53][s53] [54][s54] [55][s55] [56][s56] | **later** — Accept compatible local ACP now. Defer dedicated protocols and special review/settings UI until tested. |
| Pi and fx | Pi extensions, fx backends/plugins and version-dependent Full access. [57][s57] [58][s58] [35][s35] | **later** — Dedicated extension UX after generic adapters stabilize; capability checks rather than guessed modes. |
| Tools | Settings → Tools, add/edit/remove MCP servers, hide skills, project scope; new sessions pick up changes. [59][s59] [17][s17] | **v1** — Per-session stdio koyori MCP relay for todos, decisions and questions; explain tools to capable sessions, event-only fallback otherwise. Restart explicitly. |
| MCP import and external access | Found in your agents, OAuth, private secret cards, gateway and outside-agent approvals. [59][s59] [60][s60] | **won't** — No harvesting agent configuration, delegated sign-in or externally exposed MCP service. Local actions and configured references suffice. |
| Usage | Cost, Tokens, Limits, 24h/7d/30d/90d, hourly/daily totals, cache, Premium, Other, API estimate, Unpriced usage details, Refresh limits. [61][s61] [62][s62] | **v1** — Aggregate known events by project, route, model and date. Separate actual reported spend from estimates and unknowns, include Docs separately. No invented zero. |
| Limited | After reset empty composer Resume or send. If reset known, Resume at reset or Snooze until reset, configurable defaults. [10][s10] [61][s61] | **v1** — Show last observation and reset; only retry on explicit consent while alive. Avoid duplicate sends after restart. |
| Model prices | Set price per million tokens, Filter models before Map to aliases. [61][s61] | **later** — Defer price editor until reproducible pricing history; display reported costs now. |
| Usage access | Local provider history scan, 92-day default retention, quota sources via CLIProxyAPI or HTTP, some limits require sign-in data. [61][s61] | **won't** — No credential or unrelated history reads, no third-party quota calls. Only harness reports and approved gateway metadata. |

## 5. Workspaces, review and delivery

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Settings scope | Device and server settings, project overrides, Inherit, Reset all, Mixed across environments. For shared fields: project override before environment before t3.json before built-in. [15][s15] [63][s63] [7][s7] | **v1** — Show effective value and origin; project over local defaults, KOYORI_CONFIG overlays user files per brief. Never edit repository or Nix symlinks silently. |
| Project actions | Named setup, dev, test and cleanup scripts; runOnWorktreeCreate, async, stopOnSettle, runOnSettle; settle scripts serialize, remain open on failure. [63][s63] [64][s64] | **v1** — User-trusted TOML actions in PTY, manual run and explicit lifecycle opt-in. Confirm exact commands, show blocking versus background setup and failures. No implicit execution of cloned configuration. |
| Workspace and Branch | Current checkout shared; no branch switch while sibling running. New worktree, previous worktree, base branch, remote refs, create/switch, Copy branch name, Copy full path. Nested uncommitted folder can block creation. [10][s10] [15][s15] [65][s65] [66][s66] | **v1** — Show actual root, destination and shared-thread conflict. Lock checkout during switch; offer isolated worktree. Configurable prefix/location and submodule strategy. Keep temporary name on collision. |
| Advanced worktrees | Sparse patterns, auto semantic naming, fast macOS clone, automatic pull only when clean and behind. [15][s15] | **later** — Defer sparse and generated defaults, keep manual pull for predictability. Platform-specific clone optimization not applicable to Linux. |
| Cleanup | Off by default. Age, settlement, PR or safe-deletion triggers; Delete now reports removals, kept and orphaned folders. Active/shared protected; ignored files may disappear. [15][s15] | **later** — Manual inspection and confirmation first; defer automatic removal. Explicitly preview ignored, untracked and scratch losses. |
| Multiple repositories | Discover nested or Add external folders, ignore repos, per-repo branches, All repositories diff, Git actions one repo at a time. Custom layout create/remove approval invalidates on command change. Rewind reports skipped repos. [64][s64] [67][s67] | **later** — Separate projects in v1. Defer coordinated layout, partial restores and per-root approval until cross-root isolation is tested. |
| Checkpoints | Hidden refs, not branch commits. Provider completion precedes end snapshot. Commands wait behind capture; late diff work must not inflate elapsed time. [7][s7] [68][s68] | **v1** — Capture before/after turns. Mark pending, ready or failed independently of run result. Serialize queue, steer and history mutations behind finalization; surface recovery, never fabricate empty diff. |
| Edit from here | Revert and keep changes rewinds conversation. Revert files too includes personal edits and requires isolated worktree. Cannot undo external effects. ACP guide describes fresh session with kept history instead of native rewind. [17][s17] [4][s4] [69][s69] [70][s70] | **v1** — Preview removed turns and file loss. Preflight snapshot, owner, active provider and actual rewind support before writes. If unsupported refuse destructive rewind, offer explicit portable fork instead. Distinguish this from composer undo. |
| Diff sources | Automatic, Latest turn, Turn number, Tool call, Uncommitted, Changes versus base, Commits (newest 100). Turn excludes unrelated pull/merge/rebase imports. Commit links select SHA. [71][s71] [72][s72] [67][s67] | **v1** — Default latest, allow earlier turn, inspect exact tool patch, working tree, ref or commit. Never label a whole dirty checkout as the turn. Mark attribution uncertainty. |
| Diff reader | Search refs..., No matching refs., Refresh diff, file tree, expand/collapse one or all, Stacked diff view / Split diff view, wrap, hide whitespace/test files, colorblind palette. Find unfolds loaded matches only. [67][s67] [71][s71] [11][s11] | **v1** — Tree to hunk navigation, signs plus colour, narrow unified view; show active filters, partial results, Enter/Shift+Enter navigation. Optional proactive open without stealing prompt focus. |
| Diff empties | Select a thread to inspect turn diffs. / No completed turns yet. / No commits on this branch. / Empty content. / No net changes in this selection. / No patch available for this selection. [67][s67] | **v1** — Keep distinct from Loading checkpoint diff..., access errors and unavailable contents. Offer change scope or retry; missing patch is not reviewed. |
| Files | Open links or picker. Indexing workspace files…, Searching workspace files…, No matching files., No files found., Open a project to search its files. Syntax-highlighted text/JSON; raw and rendered Markdown. Outside workspace read-only. [71][s71] [73][s73] | **v1** — Tree, fuzzy picker and read-only preview. Open file:line through parent Neovim or external editor, reload on changes. Confirm before loading large files. |
| Project search | Search project contents, Match case, Match whole word, Use regular expression, Invalid regular expression, Type to search across your project., No results found. [74][s74] | **v1** — Search results grouped by file with match counts and jump to line; errors separate from empty. |
| Specialist previews | HTML, CSV/TSV, PDF Find, ZIP browsing and inline editing. [71][s71] [11][s11] | **later** — Prefer raw text or system viewer; defer format readers and second file editor. No executable HTML. |
| Review | Select lines in diff or file; collect context chips across files for one send. PR Code viewed files collapse and reopen Changed on new pushes. [71][s71] [72][s72] | **v1** — Store local file and hunk marks keyed to revision, invalidate changed ranges. Review drafts retain side/path/lines; recheck stale anchors. Batch comments to thread, not public by default. |
| Terminal | Shell override separate from agent and scripts; scrollback 5,000 lines / 8 MiB. Single, Stacked, Side by side; Find in terminal, Jump to latest, Add to chat, copy/paste, process exit and interrupted paste errors. [75][s75] [76][s76] [11][s11] | **v1** — Per-thread PTYs, bounded history through hide/show, selection to composer, OSC links. Shift+PageUp/PageDown, Ctrl+Shift+Home/End, Ctrl+Shift+A, Ctrl+Alt+brackets on Linux. Preserve shell Ctrl+A and tmux prefix. Exit is not detach. |
| Git actions | Initialize Git, Commit changes, Include all files or exclude, Commit on new branch, Commit message (optional), Push, Pull, Already up to date, Behind upstream. Pull/rebase first. Run action on default branch? Abort / Continue / Check out feature branch & continue. [77][s77] [72][s72] | **v1** — Inspect staged selection, branch and remote; confirm each mutation, expose progress and retry from failed step. Require authored message unless explicitly generated. |
| Open PR | Commit/push/create, link multiple PRs, Link to thread / Unlink from thread, Linked items. Push hooks under Full access threshold can require fresh consent even in Plan mode. [72][s72] [35][s35] | **v1** — Invoke configured host CLI, confirm branch, hooks and final text, capture returned URL. Keep links without assuming status. Never silently bypass hooks or retry a successful push. |
| New project, clone and publish | Initialize with README/commit, optional private remote; background clone while drafting, URL/host folders, HTTPS/SSH fallback. Publish repository picks host, visibility, remote, protocol. [72][s72] [77][s77] | **later** — Add existing folders and Initialize Git first. Defer remote discovery, fallback, publish wizard and implicit first commit until explicit approval UX. |
| Source control & issues | Rescan host integrations: GitHub, GitLab, Forgejo/Gitea, Bitbucket, Azure DevOps, GitCafe, Cursor Origin, TanStack Source beta. Git transport and API authentication differ. [72][s72] | **later** — Host CLI adapters only; defer breadth, account selectors and per-host quirks. Never build token storage for hosts. |
| Pull requests | Saved views, filters, Work on PR, checks, commits, reviewers, drafts, Load new commits, native GitHub viewed sync. Merge/squash, trailer removal, fork CI approval, revert, auto-merge, Shift-drag close and stack merge/rebase. [72][s72] | **later** — External host UI first. Defer public comments, stale-head guards and destructive bulk changes. Do not expose autonomous merge tools. |
| Watch PR | Watch or babysit via eye; two-minute polling wakes parent on reviews, checks, conflicts or queue changes. Prevents auto-settle. Ends on closure, Stop, settlement, archive or retry limits. [72][s72] | **later** — Manual refresh first. Defer recurring agent wakes until rate and budget policy exists. No polling after quit. |
| Guide | Write guide reads temporary read-only PR checkout, orders stops, Look closely highlights, mechanical changes last. Rewrite guide after pushes, custom instructions, select lines to ask/comment. [72][s72] | **later** — Defer PR-specific generation. Docs provides local turn understanding without requiring a remote PR. |
| Regenerate title | Text generation model writes titles, branch names, commits and PR text. Repository conventions or Custom instructions. [78][s78] [72][s72] [10][s10] | **later** — Manual naming first. Offer explicit harness-only assistance later with review before applying, never direct generator API. |

## 6. Explicit exclusions and adjacent surfaces

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Built-in browser | Profiles, navigation, viewport, element picker, annotation, recording, agent access, import cookies and OS default-browser handler. [79][s79] [80][s80] [81][s81] | **won't** — External links only; no browser engine, profile migration or account access. |
| Device or simulator panel | iOS Simulators, Android emulators and devices, SSH and Simlock hosts, device tools. [82][s82] | **won't** — Not a terminal control concern; no streaming or tool downloads. |
| Voice | Dictation, local models, transcript cleanup, microphone testing and read aloud. [83][s83] [17][s17] | **won't** — Keyboard-first; no audio pipeline or external transcription. |
| Mobile apps | Phone onboarding, hardware keys, offline queue, notifications, live updates, widgets and cross-environment caches. [84][s84] [17][s17] [2][s2] | **won't** — Narrow terminal plus local desktop notification and Inbox instead of native apps or push service. |
| Web client | Browser, custom frontends and desktop hot swapping. [85][s85] [7][s7] | **won't** — One TUI; no served assets or alternative renderer. |
| Network attach | T3 Connect, LAN/Tailscale, SSH management, linked machines, host choice and cross-host routing. [86][s86] [87][s87] | **won't** — Unix socket only; user can invoke CLI through existing SSH. No relay, network listener or remote filesystem substitution. |
| Pairing | QR/URL, device grants and revocation, guest links, guest Request row badge, cross-machine PR sharing. [88][s88] [86][s86] [20][s20] [72][s72] | **won't** — No remote principals. Local socket permissions and thread ownership replace grants. |
| Workflows | Durable TypeScript steps, human questions, subjects/tags, concurrency limits, triggers, runs and failures. [89][s89] | **won't** — Outside foreground lifecycle. Explicit named actions and local scripts instead of workflow runtime. |
| Webhooks | On webhook URL, Rotate, signatures, placeholders, filters, coalescing, deduplication, offline buffering and Deliveries. [15][s15] | **won't** — Requires inbound infrastructure; manual socket action instead. |
| Scheduled tasks | Recurring or Once, new/existing thread, pause, resume, run now and delete. [15][s15] | **won't** — No scheduler or wake after quit. Snooze deadlines are state, not general task execution. |
| Issue trackers | Issues / Open issues; search, saved views, comments, transitions, links, Linear teams, Jira sites, Internal note versus Reply to customer. [72][s72] | **won't** — No tracker credentials or write integrations. User-owned todos can carry plain references. |
| SnapShots and visual replies | Window capture with accessibility text, inline HTML renders and interactive MCP apps. [90][s90] [91][s91] | **won't** — Manual attachments and plain structured tool output only. Avoid screen permissions and executable embeds. |
| Prompt and guest distribution | Prefilled links, shared threads and live guest participation. [92][s92] [88][s88] | **won't** — Local draft action with preview, never arbitrary URI dispatch or hosting. |
| Secret services | Private request card, 1Password references, Connect and service accounts. [93][s93] [94][s94] [95][s95] | **won't** — Gateway secret references only as defined in brief. No secret broker or credential discovery. |
| Managed policy | Admin rollout, locked settings, capability limits. [96][s96] | **won't** — Single-user TOML and gates, not enterprise policy distribution or a security boundary. |
| Telemetry and triage | Analytics, relay diagnostics, feedback, OpenTelemetry, agent investigation and power controls. [97][s97] [98][s98] [99][s99] | **won't** — Local redacted doctor and event inspection. No automatic reporting, background keep-awake service or agent access to unrelated logs. |
| V1 migration | Copies old T3 database to V2 and keeps recovery path. [100][s100] | **won't** — Own schema and backups, not automatic ingestion of another app's state. |
| CLI and legal | t3 groups server, thread, project, workflow, service and diagnostic commands. About → Legal → Open source licenses. [101][s101] [102][s102] [103][s103] [104][s104] | **v1** — koyori action, ls, status, inbox, tail, keys, doctor and session target. Own branding, retain applicable notices on ports. No claim of T3 affiliation. |

## 7. Second pass: easy-to-miss states and koyori additions

| Surface | T3 Code interaction and evidence | koyori decision and reason |
|---|---|---|
| Palette groups | Search commands, projects, and threads...; Suggestions, Recent Threads, Threads, Projects, Settings, In messages, Directories, Actions. Untitled thread fallback. [105][s105] [11][s11] | **v1** — Group matches, show shortcuts and target, use > for actions only. Restore prior scope on Back. |
| Recovery dialogs | Workspace folder missing, Checking…, No matching projects., Current folder, Destination project, Saving…, Thread workspace updated. [106][s106] | **v1** — Keep old path until validation succeeds. Show why destination failed. |
| Archive search | Loading archived threads, Could not load archived threads, No archived threads, No matching archived threads, Clear search, Unarchive, Delete. [107][s107] | **v1** — Separate search view with retry, restore and destructive confirmation. |
| Timeline exceptions | (empty response), Reply to this response, Fork from this response. Unsent draft, Dismiss Woke notification, Usage limit reached. [45][s45] [20][s20] | **v1** — Preserve distinctions between no answer, unread answer, draft and interrupted work; quote or branch at exact message. |
| Readability and alerts | Response streaming, Wait for the full response, Show finished paragraphs, Word wrap, Thread notifications, In-app notifications, Screen reader announcements, Status only, Status and messages, Everything. [108][s108] [40][s40] | **v1** — User controls verbosity, timestamps, wrapping and notification content. Provide stable textual status without relying on colour, animation or desktop support. |
| Presentation refinements | Language, Render math, Theme mix, Contrast, Glass opacity, Chat width. [108][s108] [14][s14] | **later** — English and literal math first, defer localization and typesetting. Use palette contrast and pane sizing instead of transparency. |
| Inbox and Activity (brief 359–393) | Nearest references: thread status, agent activity and searchable history, not a specification for this queue. [20][s20] [40][s40] | **v1** — Aggregate approvals, questions, reviews, failures, proposed todos and gates. Open evidence, resolve once, recalculate count. Project activity filters thread/path; startup and idle digest since last seen, also status. Empty proposal: Nothing needs you. |
| Turn summary and decisions (brief 359–393) | Tool rows and changed files are evidence, not a decision log. [40][s40] [71][s71] | **v1** — End each turn with files, additions/removals, commands and test outcomes plus separate closing note. Unknown is not passed. Record reason for risky choices, veto via steer. Show last writer, unreviewed changes and overlapping edits. |
| Todos (brief 331–357) | Proposed plan and native task lists give agent-side material. [39][s39] [50][s50] | **v1** — Project list: add, edit, reorder, tag, complete, reopen, optionally export Markdown. Mirror agent plan per thread, promote items, accept proposals explicitly. Dispatch via preset or queue; reciprocal thread and closing commit links. todo / doing / blocked / done. Agents may close linked work. |
| Gates (brief 395–417) | Permission prompts are not guaranteed before every effect. [35][s35] | **v1** — Plan first, watched paths, size brake, consent for commit/push/PR and time/token budgets. Mark enforced versus detect-only in composer. On detection interrupt, checkpoint, notify and offer rewind if safe. Inbox evidence plus approve, decline or reply. |
| Docs (brief 419–467) | Side chats inherit permissions; Guide is PR-specific. Neither is the required observer. [10][s10] [72][s72] | **v1** — Toggle Work/Docs without pausing worker. Separate guaranteed read-only preset while open only. Catch up then update per completed turn, meter and cap tokens. Now, Walkthrough newest first, Map, Ask. Cite file:line and uncertainty, skim/normal/teach. Persist Walkthrough and Map per project, optional user export. No worker contact except explicit user conversion to steer or todo. |

## 8. Shortcut ledger

Extracted from the shared defaults and static command contract. [18][s18] [109][s109] [11][s11] Each row maps to the same operation in the corresponding local pane unless excluded. Keep configurable `mod` aliases only where deliverable and non-conflicting. Upstream `mod` means Cmd on macOS and Ctrl elsewhere; last matching rule wins, unknown conditions are false. `isDesktop` digit jumps translate to focused TUI lists. In a modal picker, numbers belong to the picker. `when` is upstream syntax, not proposed TOML. Expanded jump families are grouped after literal rules, not shown in dispatch order.

Settings → Keybindings: Unassign or Reset to default. Report duplicate, shadowed and reserved bindings. Vim motion, editor reservations, overlay dismissal and literal PTY input outrank convenience aliases. In particular do not steal Ctrl+D/U, Ctrl+B in tmux, Ctrl+W window chords or Esc in insert. Embedded reserves Ctrl+backslash, Ctrl+L and Ctrl+Esc; Space slop in Normal asks the parent to hide. Supply a legacy leader route (Space in Normal, Ctrl+X from composer) and action-line equivalent for every accepted operation. Upstream quit uses mod+Q Hold (1.2 seconds or twice within 500 ms), Direct or Double press; koyori always confirms active work. [11][s11]

| Reference key | Command | Upstream when | Disposition |
|---|---|---|---|
| `mod+b` | `sidebar.toggle` | `—` | v1: local action |
| `f6` | `workspace.focusNext` | `—` | v1: local action |
| `shift+f6` | `workspace.focusPrevious` | `—` | v1: local action |
| `mod+f6` | `workspace.focusNext` | `—` | v1: local action |
| `mod+shift+f6` | `workspace.focusPrevious` | `—` | v1: local action |
| `mod+[` | `navigation.back` | `!terminalFocus` | v1: local action |
| `mod+]` | `navigation.forward` | `!terminalFocus` | v1: local action |
| `mod+j` | `terminal.toggle` | `—` | v1: local action |
| `mod+alt+b` | `rightPanel.toggle` | `—` | v1: local action |
| `mod+alt+e` | `rightPanel.toggleMaximized` | `—` | v1: local action |
| `mod+shift+b` | `threadPanel.toggle` | `!terminalFocus` | v1: local action |
| `mod+t` | `rightPanel.new` | `rightPanelOpen && !terminalFocus` | v1: local action |
| `mod+d` | `terminal.split` | `terminalFocus` | v1: local action |
| `mod+shift+d` | `terminal.splitVertical` | `terminalFocus` | v1: local action |
| `mod+shift+d` | `composer.dictation` | `!terminalFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+n` | `terminal.new` | `terminalFocus` | v1: local action |
| `mod+w` | `terminal.close` | `terminalFocus` | v1: local action |
| `ctrl+alt+[` | `terminal.previous` | `terminalFocus && !isMac` | v1: local action |
| `ctrl+alt+]` | `terminal.next` | `terminalFocus && !isMac` | v1: local action |
| `mod+w` | `rightPanel.close` | `!terminalFocus` | v1: local action |
| `mod+shift+t` | `view.reopenClosed` | `—` | v1: local action |
| `mod+d` | `diff.toggle` | `!terminalFocus` | v1: local action |
| `mod+shift+j` | `preview.toggle` | `—` | won't: browser, host, audio or desktop-only UI |
| `mod+r` | `preview.refresh` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+l` | `preview.focusUrl` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+=` | `preview.zoomIn` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod++` | `preview.zoomIn` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+-` | `preview.zoomOut` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+0` | `preview.resetZoom` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+f` | `preview.find` | `previewFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+k` | `commandPalette.toggle` | `!terminalFocus` | v1: local action |
| `mod+p` | `filePicker.toggle` | `!terminalFocus` | v1: local action |
| `mod+shift+f` | `projectSearch.toggle` | `!terminalFocus` | v1: local action |
| `mod+u` | `usage.open` | `!terminalFocus` | v1: local action |
| `mod+alt+a` | `theme.select` | `!terminalFocus` | v1: local action |
| `mod+alt+shift+a` | `appearance.cycle` | `!terminalFocus` | v1: local action |
| `mod+alt+shift+t` | `themeEditor.toggle` | `—` | won't: browser, host, audio or desktop-only UI |
| `mod+s` | `composer.stash` | `!terminalFocus` | v1: local action |
| `escape` | `thread.stop` | `!terminalFocus && !previewFocus && (!editableFocus \|\| (composerFocus && composerEmpty))` | v1: local action |
| `mod+shift+enter` | `thread.steerQueuedMessage` | `!terminalFocus` | v1: local action |
| `alt+arrowup` | `thread.editQueuedMessage` | `composerFocus` | v1: local action |
| `mod+enter` | `composer.sendAlternate` | `composerFocus && turnRunning` | v1: local action |
| `mod+enter` | `composer.sendBackground` | `composerFocus && draftThreadRoute` | v1: local action |
| `mod+alt+enter` | `composer.sendBackground` | `composerFocus && draftThreadRoute` | v1: local action |
| `mod+alt+enter` | `composer.sendAndNewThread` | `composerFocus && !draftThreadRoute` | v1: local action |
| `mod+enter` | `composer.sendAndNextThread` | `composerFocus && !draftThreadRoute && !turnRunning` | v1: local action |
| `ctrl+enter` | `thread.steerQueuedMessage` | `!terminalFocus && (!editableFocus \|\| composerFocus) && (isMac \|\| !composerFocus \|\| composerEmpty)` | v1: local action |
| `mod+n` | `chat.new` | `!terminalFocus` | v1: local action |
| `mod+shift+o` | `chat.new` | `!terminalFocus` | v1: local action |
| `mod+shift+n` | `chat.newLocal` | `!terminalFocus` | v1: local action |
| `mod+alt+n` | `chat.newWithoutProject` | `!terminalFocus` | v1: local action |
| `mod+f` | `chat.find` | `!terminalFocus && !previewFocus` | v1: local action |
| `mod+shift+m` | `modelPicker.toggle` | `!terminalFocus` | v1: local action |
| `mod+shift+h` | `composer.host` | `!terminalFocus` | won't: browser, host, audio or desktop-only UI |
| `mod+shift+e` | `composer.effort` | `!terminalFocus` | v1: local action |
| `ctrl+shift+,` | `composer.decreaseEffort` | `!terminalFocus && !previewFocus && (!editableFocus \|\| composerFocus)` | v1: local action |
| `ctrl+shift+.` | `composer.increaseEffort` | `!terminalFocus && !previewFocus && (!editableFocus \|\| composerFocus)` | v1: local action |
| `mod+shift+a` | `composer.mode` | `!terminalFocus` | v1: local action |
| `mod+shift+x` | `composer.workspace` | `!terminalFocus` | v1: local action |
| `mod+shift+g` | `composer.branch` | `!terminalFocus` | v1: local action |
| `mod+shift+l` | `composer.previousWorktree` | `!terminalFocus` | v1: local action |
| `mod+shift+k` | `pullRequest.copyNumber` | `!terminalFocus` | v1: local action |
| `mod+shift+arrowup` | `modelPicker.previousProvider` | `modelPickerOpen` | v1: local action |
| `mod+shift+arrowdown` | `modelPicker.nextProvider` | `modelPickerOpen` | v1: local action |
| `mod+o` | `editor.openFavorite` | `—` | v1: local action |
| `mod+shift+[` | `thread.previous` | `—` | v1: local action |
| `mod+shift+]` | `thread.next` | `—` | v1: local action |
| `cmd+shift+[` | `terminal.previous` | `terminalFocus && isMac` | v1: local action |
| `cmd+shift+]` | `terminal.next` | `terminalFocus && isMac` | v1: local action |
| `mod+shift+c` | `thread.copyReference` | `!terminalFocus` | v1: local action |
| `mod+shift+s` | `thread.settle` | `!terminalFocus` | v1: local action |
| `mod+shift+p` | `thread.pin` | `!terminalFocus` | v1: local action |
| `mod+z` | `thread.undo` | `!terminalFocus && !editableFocus` | v1: local action |
| `c` | `usage.cost` | `usagePageOpen` | v1: local action |
| `t` | `usage.tokens` | `usagePageOpen` | v1: local action |
| `l` | `usage.limits` | `usagePageOpen` | v1: local action |
| `mod+shift+1` | `usage.period.day` | `usagePageOpen` | v1: local action |
| `mod+shift+2` | `usage.period.week` | `usagePageOpen` | v1: local action |
| `mod+shift+3` | `usage.period.month` | `usagePageOpen && !isMac` | v1: local action |
| `mod+shift+4` | `usage.period.quarter` | `usagePageOpen && !isMac` | v1: local action |
| `mod+alt+3` | `usage.period.month` | `usagePageOpen && isMac` | v1: local action |
| `mod+alt+4` | `usage.period.quarter` | `usagePageOpen && isMac` | v1: local action |
| `mod+1` | `thread.jump.1` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+2` | `thread.jump.2` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+3` | `thread.jump.3` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+4` | `thread.jump.4` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+5` | `thread.jump.5` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+6` | `thread.jump.6` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+7` | `thread.jump.7` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+8` | `thread.jump.8` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+9` | `thread.jump.9` | `!modelPickerOpen && isDesktop` | v1: local action |
| `mod+1` | `modelPicker.jump.1` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+2` | `modelPicker.jump.2` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+3` | `modelPicker.jump.3` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+4` | `modelPicker.jump.4` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+5` | `modelPicker.jump.5` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+6` | `modelPicker.jump.6` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+7` | `modelPicker.jump.7` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+8` | `modelPicker.jump.8` | `modelPickerOpen && isDesktop` | v1: local action |
| `mod+9` | `modelPicker.jump.9` | `modelPickerOpen && isDesktop` | v1: local action |
| `unbound` | `chat.citeSelection` | `—` | v1: local action |
| `unbound` | `composer.cycleHost` | `—` | won't: browser, host, audio or desktop-only UI |
| `unbound` | `thread.popout` | `—` | won't: browser, host, audio or desktop-only UI |
| `unbound` | `thread.regenerateTitle` | `—` | later: consumes a generation |
| `custom` | `script.{id}.run` | `—` | v1: local action |

## 9. Coverage and review checks

Inventory: 61 user Markdown files plus the docs index and architecture note. 94 static command IDs reconciled against 100 expanded default bindings, 4 unbound IDs and one additional dynamic script family. The decision tables group related variants; they are not a count of unique controls. The guide and command inventories are closed at this revision, not a guarantee that every conditional renderer, localization, OS gesture or experimental flag was discovered. Source-only checks included status priority, archive/search empties, tool and plan labels, approval defaults, Git failure paths and rollback safety.

Review with fake transcripts and real PTYs at 160×48 and 45 columns, with kitty and legacy encodings, standalone and embedded:

1. Open an empty project, then search for a non-match. Confirm different recovery actions. Start two threads; switch away, snooze one, inject a child approval and verify one wake and one actionable Inbox item.
2. Queue two messages, edit newest, send oldest now, then interrupt. Deliver a late acknowledgement. Verify no duplicate, unrelated draft loss or duration growth while the checkpoint completes.
3. Change harness after partial work. Inspect handoff exclusions. Try file rewind in a shared checkout and with missing provider history; both must fail before writes. Fork instead and verify parent unchanged.
4. Collect line comments across files, mark a hunk viewed, mutate it from another thread. Check Changed, overlap warning, stale anchor and review digest. Refuse an unapproved push from every control path.
5. Force an unprompted edit through a fake full-access session. Verify detect-only warning, interrupt and evidence. Open Docs with no guaranteed read-only adapter: unavailable. Enable a safe fixture, finish two turns and verify two updates, no worker messages and no calls after close.
6. Change terminal palette and parent ColorScheme, hide and restore the float, resize during a prompt, suspend and quit. Verify focus, untouched draft, accessible action hints, restored terminal state and no orphan process.

## Sources

Links point to immutable files. Line fragments identify selected decision branches.

- 1. [`docs/user/install.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/install.md)
- 2. [`docs/user/welcome-page.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/welcome-page.md)
- 3. [`docs/user/README.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/README.md)
- 4. [`docs/user/providers-acp.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-acp.md)
- 5. [`docs/user/updating.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/updating.md)
- 6. [`docs/user/background-service.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/background-service.md)
- 7. [`docs/internals/01_architecture.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/internals/01_architecture.md)
- 8. [`apps/server/src/orchestration-v2/EventSink.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/EventSink.ts)
- 9. [`apps/server/src/orchestration-v2/Orchestrator.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/Orchestrator.ts)
- 10. [`docs/user/thread-sidebar.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/thread-sidebar.md)
- 11. [`docs/user/keybindings.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/keybindings.md)
- 12. [`apps/web/src/components/chat/ThreadDetailsBlocks.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadDetailsBlocks.tsx)
- 13. [`docs/user/keyboard-focus.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/keyboard-focus.md)
- 14. [`docs/user/appearance.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/appearance.md)
- 15. [`docs/user/project-settings.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/project-settings.md)
- 16. [`apps/web/src/components/Sidebar.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx)
- 17. [`docs/user/composer.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/composer.md)
- 18. [`packages/shared/src/keybindings.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/packages/shared/src/keybindings.ts)
- 19. [`apps/web/src/components/Sidebar.tsx#L509-L511`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx#L509-L511)
- 20. [`apps/web/src/components/sidebar/SidebarThreadRow.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/sidebar/SidebarThreadRow.tsx)
- 21. [`apps/web/src/components/sidebar/SidebarThreadRow.tsx#L684-L754`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/sidebar/SidebarThreadRow.tsx#L684-L754)
- 22. [`apps/web/src/components/Sidebar.tsx#L3700-L3765`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx#L3700-L3765)
- 23. [`apps/server/src/orchestration-v2/ThreadSettlementService.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/ThreadSettlementService.ts)
- 24. [`apps/web/src/components/Sidebar.snooze.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.snooze.ts)
- 25. [`docs/user/subagents.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/subagents.md)
- 26. [`apps/web/src/components/chat/composerPromptHistory.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/composerPromptHistory.ts)
- 27. [`apps/web/src/components/chat/ComposerStashMenu.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerStashMenu.tsx)
- 28. [`apps/web/src/components/chat/ChatComposer.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ChatComposer.tsx)
- 29. [`apps/web/src/components/chat/ComposerCommandMenu.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerCommandMenu.tsx)
- 30. [`apps/web/src/components/chat/useComposerMenuItems.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/useComposerMenuItems.ts)
- 31. [`apps/web/src/components/chat/ComposerPrimaryActions.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerPrimaryActions.tsx)
- 32. [`docs/user/providers-antigravity.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-antigravity.md)
- 33. [`apps/web/src/components/chat/TimelineUserMessageRow.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineUserMessageRow.tsx)
- 34. [`apps/web/src/components/chat/QueuedRunsControl.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/QueuedRunsControl.tsx)
- 35. [`docs/user/permission-modes.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/permission-modes.md)
- 36. [`apps/web/src/components/chat/runtimeModeConfig.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/runtimeModeConfig.ts)
- 37. [`apps/web/src/components/chat/ComposerPendingApprovalActions.tsx#L25-L64`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerPendingApprovalActions.tsx#L25-L64)
- 38. [`docs/user/question-attachments.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/question-attachments.md)
- 39. [`apps/web/src/components/chat/ProposedPlanCard.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ProposedPlanCard.tsx)
- 40. [`docs/user/activity-log.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/activity-log.md)
- 41. [`apps/web/src/components/chat/TimelineWorkGroupRows.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineWorkGroupRows.tsx)
- 42. [`apps/web/src/components/chat/ThreadDetailsItemsMenu.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadDetailsItemsMenu.tsx)
- 43. [`docs/user/portable-handoffs.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/portable-handoffs.md)
- 44. [`apps/server/src/orchestration-v2/ContextHandoffService.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/ContextHandoffService.ts)
- 45. [`apps/web/src/components/chat/TimelineAssistantRows.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineAssistantRows.tsx)
- 46. [`apps/web/src/components/chat/ThreadSubagentsPanel.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadSubagentsPanel.tsx)
- 47. [`apps/web/src/components/settings/ProviderInstanceCard.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/ProviderInstanceCard.tsx)
- 48. [`apps/web/src/components/chat/ModelPickerContent.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ModelPickerContent.tsx)
- 49. [`apps/web/src/components/chat/TraitsPicker.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TraitsPicker.tsx)
- 50. [`docs/user/providers-claude.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-claude.md)
- 51. [`docs/user/providers-codex.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-codex.md)
- 52. [`docs/user/providers-opencode.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-opencode.md)
- 53. [`docs/user/cursor.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/cursor.md)
- 54. [`docs/user/providers-grok.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-grok.md)
- 55. [`docs/user/providers-kiro.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-kiro.md)
- 56. [`docs/user/providers-muse.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-muse.md)
- 57. [`docs/user/providers-pi.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-pi.md)
- 58. [`docs/user/providers-fx.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-fx.md)
- 59. [`docs/user/tools.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/tools.md)
- 60. [`docs/user/outside-agents.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/outside-agents.md)
- 61. [`docs/user/usage.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/usage.md)
- 62. [`apps/web/src/components/usage/UsagePage.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/usage/UsagePage.tsx)
- 63. [`docs/user/t3-json.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/t3-json.md)
- 64. [`docs/user/multi-repo-projects.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/multi-repo-projects.md)
- 65. [`apps/web/src/components/BranchToolbarBranchSelector.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/BranchToolbarBranchSelector.tsx)
- 66. [`apps/web/src/components/BranchToolbar.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/BranchToolbar.tsx)
- 67. [`apps/web/src/components/DiffPanel.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/DiffPanel.tsx)
- 68. [`apps/server/src/orchestration-v2/CheckpointCaptureService.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointCaptureService.ts)
- 69. [`apps/server/src/orchestration-v2/CheckpointRestoreSafety.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointRestoreSafety.ts)
- 70. [`apps/server/src/orchestration-v2/CheckpointRollbackService.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointRollbackService.ts)
- 71. [`docs/user/diffs.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/diffs.md)
- 72. [`docs/user/source-control.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/source-control.md)
- 73. [`apps/web/src/components/files/ProjectFilePicker.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/files/ProjectFilePicker.tsx)
- 74. [`apps/web/src/components/search/ProjectContentSearchDialog.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/search/ProjectContentSearchDialog.tsx)
- 75. [`docs/user/terminal.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/terminal.md)
- 76. [`apps/web/src/components/ThreadTerminalDrawer.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/ThreadTerminalDrawer.tsx)
- 77. [`apps/web/src/components/GitActionsControl.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/GitActionsControl.tsx)
- 78. [`docs/user/text-generation.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/text-generation.md)
- 79. [`docs/user/browser.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/browser.md)
- 80. [`docs/user/browser-import.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/browser-import.md)
- 81. [`docs/user/default-browser.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/default-browser.md)
- 82. [`docs/user/devices.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/devices.md)
- 83. [`docs/user/voice-input.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/voice-input.md)
- 84. [`docs/user/mobile-notifications.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/mobile-notifications.md)
- 85. [`docs/user/custom-frontends.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/custom-frontends.md)
- 86. [`docs/user/remote-access.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/remote-access.md)
- 87. [`docs/user/t3-connect-troubleshooting.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/t3-connect-troubleshooting.md)
- 88. [`docs/user/guest-links.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/guest-links.md)
- 89. [`docs/user/workflows.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/workflows.md)
- 90. [`docs/user/snap-shot.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/snap-shot.md)
- 91. [`docs/user/html-renders.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/html-renders.md)
- 92. [`docs/user/prompt-links.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/prompt-links.md)
- 93. [`docs/user/secrets.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets.md)
- 94. [`docs/user/secrets-1password-connect.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets-1password-connect.md)
- 95. [`docs/user/secrets-1password-service-account.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets-1password-service-account.md)
- 96. [`docs/user/managed-policy.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/managed-policy.md)
- 97. [`docs/user/telemetry.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/telemetry.md)
- 98. [`docs/user/diagnostics.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/diagnostics.md)
- 99. [`docs/user/triage.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/triage.md)
- 100. [`docs/user/thread-migration.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/thread-migration.md)
- 101. [`docs/user/cli.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/cli.md)
- 102. [`docs/user/open-source-licenses.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/open-source-licenses.md)
- 103. [`docs/user/faq.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/faq.md)
- 104. [`docs/README.md`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/README.md)
- 105. [`apps/web/src/components/CommandPalette.logic.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/CommandPalette.logic.ts)
- 106. [`apps/web/src/components/chat/ThreadWorkspaceDialog.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadWorkspaceDialog.tsx)
- 107. [`apps/web/src/components/settings/ArchivedThreadsPanel.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/ArchivedThreadsPanel.tsx)
- 108. [`apps/web/src/components/settings/SettingsPanels.tsx`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/SettingsPanels.tsx)
- 109. [`packages/contracts/src/keybindings.ts`](https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/packages/contracts/src/keybindings.ts)

[s1]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/install.md
[s2]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/welcome-page.md
[s3]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/README.md
[s4]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-acp.md
[s5]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/updating.md
[s6]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/background-service.md
[s7]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/internals/01_architecture.md
[s8]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/EventSink.ts
[s9]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/Orchestrator.ts
[s10]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/thread-sidebar.md
[s11]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/keybindings.md
[s12]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadDetailsBlocks.tsx
[s13]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/keyboard-focus.md
[s14]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/appearance.md
[s15]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/project-settings.md
[s16]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx
[s17]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/composer.md
[s18]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/packages/shared/src/keybindings.ts
[s19]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx#L509-L511
[s20]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/sidebar/SidebarThreadRow.tsx
[s21]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/sidebar/SidebarThreadRow.tsx#L684-L754
[s22]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.tsx#L3700-L3765
[s23]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/ThreadSettlementService.ts
[s24]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/Sidebar.snooze.ts
[s25]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/subagents.md
[s26]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/composerPromptHistory.ts
[s27]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerStashMenu.tsx
[s28]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ChatComposer.tsx
[s29]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerCommandMenu.tsx
[s30]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/useComposerMenuItems.ts
[s31]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerPrimaryActions.tsx
[s32]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-antigravity.md
[s33]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineUserMessageRow.tsx
[s34]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/QueuedRunsControl.tsx
[s35]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/permission-modes.md
[s36]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/runtimeModeConfig.ts
[s37]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ComposerPendingApprovalActions.tsx#L25-L64
[s38]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/question-attachments.md
[s39]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ProposedPlanCard.tsx
[s40]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/activity-log.md
[s41]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineWorkGroupRows.tsx
[s42]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadDetailsItemsMenu.tsx
[s43]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/portable-handoffs.md
[s44]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/ContextHandoffService.ts
[s45]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TimelineAssistantRows.tsx
[s46]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadSubagentsPanel.tsx
[s47]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/ProviderInstanceCard.tsx
[s48]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ModelPickerContent.tsx
[s49]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/TraitsPicker.tsx
[s50]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-claude.md
[s51]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-codex.md
[s52]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-opencode.md
[s53]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/cursor.md
[s54]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-grok.md
[s55]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-kiro.md
[s56]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-muse.md
[s57]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-pi.md
[s58]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/providers-fx.md
[s59]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/tools.md
[s60]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/outside-agents.md
[s61]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/usage.md
[s62]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/usage/UsagePage.tsx
[s63]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/t3-json.md
[s64]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/multi-repo-projects.md
[s65]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/BranchToolbarBranchSelector.tsx
[s66]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/BranchToolbar.tsx
[s67]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/DiffPanel.tsx
[s68]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointCaptureService.ts
[s69]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointRestoreSafety.ts
[s70]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/server/src/orchestration-v2/CheckpointRollbackService.ts
[s71]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/diffs.md
[s72]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/source-control.md
[s73]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/files/ProjectFilePicker.tsx
[s74]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/search/ProjectContentSearchDialog.tsx
[s75]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/terminal.md
[s76]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/ThreadTerminalDrawer.tsx
[s77]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/GitActionsControl.tsx
[s78]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/text-generation.md
[s79]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/browser.md
[s80]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/browser-import.md
[s81]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/default-browser.md
[s82]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/devices.md
[s83]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/voice-input.md
[s84]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/mobile-notifications.md
[s85]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/custom-frontends.md
[s86]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/remote-access.md
[s87]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/t3-connect-troubleshooting.md
[s88]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/guest-links.md
[s89]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/workflows.md
[s90]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/snap-shot.md
[s91]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/html-renders.md
[s92]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/prompt-links.md
[s93]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets.md
[s94]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets-1password-connect.md
[s95]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/secrets-1password-service-account.md
[s96]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/managed-policy.md
[s97]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/telemetry.md
[s98]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/diagnostics.md
[s99]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/triage.md
[s100]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/thread-migration.md
[s101]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/cli.md
[s102]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/open-source-licenses.md
[s103]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/user/faq.md
[s104]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/docs/README.md
[s105]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/CommandPalette.logic.ts
[s106]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/chat/ThreadWorkspaceDialog.tsx
[s107]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/ArchivedThreadsPanel.tsx
[s108]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/apps/web/src/components/settings/SettingsPanels.tsx
[s109]: https://github.com/pingdotgg/t3code/blob/29b539fc012a842c5795e15bba8a9057ff903649/packages/contracts/src/keybindings.ts
