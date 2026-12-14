# Project gates and decisions

At startup read only `$XDG_CONFIG_HOME/koyori/gates.toml` (fallback `$HOME/.config/koyori/gates.toml`). Use a trusted absolute XDG location outside projects. Base, koyori and file must belong to the user, not symlinks or group/world writable. No workspace discovery or hot reload. Example (replace key with exact canonical project directory):

```toml
[projects."/home/me/project"]
plan_first = true
watch = ["src/**", "*.lock"]
notify = ["docs/*.md"]
max_files = 5
max_lines = 250
tokens = 20000
seconds = 600
```

Absent entry: manual requests, Git warnings, no additional thresholds. Fake has no harness gates. Claude bar: Req enforced = only on supported manual requests; detect-only = reported evidence without a matching grant. G Git, P plan, W watch, S size, N notify, B budget. No protection for invisible actions, operator shell, hooks or tools that don't report. Not a sandbox. Gate input (including commands and proposed content) may contain sensitive information and is stored locally in state.db.

- P: each structured TodoWrite replaces this turn's plan; without a grant, Bash and supported edits cannot be allowed. No plan means decline only. Review in Inbox (`Space i` or Insert Ctrl-X i), Enter, j/k, A or X then y. Approval does not answer a tool. Return to the composer and use `:review` or Ctrl-X r for the live request, page through the escaped input, A/X then y. r creates a reply draft with an empty composer, not a response.
- W/N: lexical reported paths, `*` and `?` within components and `**` across components. No symlink resolution or shell analysis. S: separate per-turn estimates for requests and reports, distinct paths and input lines (old plus new or supplied content), not disk diffs. Declined attempts can count. G: heuristic Bash command markers for commit, push and PR; all Bash requests still require review.
- For unmatched flagged reports, stop at tool result or final success. Matching requires tool ID, name and input; missing correlation can cause conservative stops. Budget checks elapsed active process time including review, plus successful prior turns in this thread, and final reported input/output tokens. Missing usage unavailable; incomplete turns may undercount. Budget windows restart after a trip and local resolution. Stops are interrupts, not rollbacks. Local accept/decline acknowledges evidence; neither undoes work nor restarts. Use existing opt-in checkpoints and recovery if available.
- Unresolved stops hold sends across restart. In-memory queue never drains automatically. `/dequeue` restores one item to edit; explicit send only. As before, a fresh explicit Claude send can continue that thread's native session.
- Structured assistant tool reports `koyori_decision` or `mcp__koyori__decision` with nonempty `choice` and `reason` (up to 1024 bytes each) populate Activity. No tool installed, no prose parsing. `Space a` (`Ctrl-X a` in the prompt), then `d` filters the latest 200 activity entries, Enter detail, ! drafts a veto in the owning thread. No steer transport or automatic send.

Offline demo: in the pinned shell `python3 -B tests/gates.py /path/to/bin/koyori`. The script creates temporary homes and executable fixtures, not real CLI sessions.
