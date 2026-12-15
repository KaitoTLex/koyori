//! List menus (command palette, model picker, connect) and the connect form.
//! One table describes every command for the palette, `/` completion,
//! the which-key popup and help.
use super::*;
use Action::*;
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};

/// (action, slash name or "", description). Queries and caret moves are omitted.
pub const COMMANDS: &[(Action, &str, &str)] = &[
    (NewTab, "new", "New thread"),
    (PickHarness, "model", "Switch harness or model"),
    (
        Effort,
        "effort",
        "Reasoning effort, low to max (ctrl+t cycles)",
    ),
    (Agents, "agents", "Agents: boot order, models, subagents"),
    (
        Dispatch,
        "subagent",
        "Dispatch a subagent (or type @agent task)",
    ),
    (BuildLane, "build", "Build: the agent edits and runs"),
    (PlanLane, "plan", "Plan: read and plan, no edits"),
    (ToggleDocs, "docs", "Docs: understand what is being built"),
    (
        Permissions,
        "permissions",
        "Ask before acting, or skip prompts",
    ),
    (ClearInbox, "clear", "Clear finished items from the inbox"),
    (
        Nuke,
        "nuke",
        "Clear the left pane: inbox and finished threads",
    ),
    (Project, "project", "Open another project (repo)"),
    (Sessions, "sessions", "Sessions: switch live, or start one"),
    (Sidebar, "sidebar", "Show or hide the side panes"),
    (PaneLeft, "", "Inbox and threads pane"),
    (PaneRight, "", "Session info pane"),
    (PaneUp, "", "Pane above"),
    (PaneDown, "", "Pane below"),
    (
        Connect,
        "connect",
        "Connect a provider or install a harness",
    ),
    (EditPrompt, "editor", "Write the prompt in your editor"),
    (Interrupt, "interrupt", "Stop the running turn"),
    (ReviewRequest, "review", "Review an approval or question"),
    (Inbox, "inbox", "What needs you"),
    (Todos, "todos", "Todos and the agent's plan"),
    (Activity, "activity", "Project activity"),
    (Files, "files", "Browse project files"),
    (Diff, "diff", "Git diff"),
    (Terminal, "terminal", "Local shell"),
    (Dequeue, "dequeue", "Edit the next queued prompt"),
    (Handoff, "handoff", "Copy the last turn into a new thread"),
    (Vertical, "vsplit", "New thread beside this one"),
    (Horizontal, "split", "New thread below this one"),
    (NextTab, "next", "Next thread"),
    (PrevTab, "previous", "Previous thread"),
    (CloseView, "", "Close the split"),
    (Equal, "", "Equalize the split"),
    (Projects, "worktrees", "Sessions and Git worktrees"),
    (
        Worktree,
        "worktree",
        "Copy this checkout into a new worktree",
    ),
    (Recover, "recover", "Recover a turn's files into a worktree"),
    (
        Trust,
        "trust",
        "Trust this folder for the harness and shell",
    ),
    (Edit, "", "Vim edit mode for the prompt"),
    (Command, "", "Command line"),
    (Commands, "", "Command palette"),
    (Help, "help", "Keys and commands"),
    (Quit, "quit", "Quit koyori"),
];
pub fn describe(a: Action) -> &'static str {
    COMMANDS
        .iter()
        .find(|c| c.0 == a)
        .map_or_else(|| a.name(), |c| c.2)
}
/// Leader suffix bound to an action, as shown to the user ("n", "wv").
pub fn chord(cfg: &config::Config, a: Action) -> Option<&str> {
    cfg.keys
        .iter()
        .filter(|(_, v)| **v == a)
        .filter_map(|(k, _)| k.strip_prefix(' '))
        .min_by_key(|k| k.len())
}
/// `/` completion for a prompt like "/mo".
pub fn slash(query: &str) -> Vec<(Action, &'static str, &'static str)> {
    let mut out: Vec<_> = COMMANDS
        .iter()
        .filter(|c| !c.1.is_empty() && c.1.starts_with(query))
        .copied()
        .collect();
    out.extend(
        COMMANDS
            .iter()
            .filter(|c| !c.1.is_empty() && !c.1.starts_with(query) && c.1.contains(query))
            .copied(),
    );
    out
}

#[derive(Clone)]
pub enum Pick {
    Action(Action),
    /// A harness, an optional gateway route and model (None: the default).
    Model(Provider, Option<String>, Option<String>),
    /// Browse every model a gateway offers.
    Catalog(String),
    /// The ID typed into the filter.
    Custom(String),
    Harness(usize),
    Provider(usize),
    Mention(String),
    Project(PathBuf),
    /// A session to switch to, or a new one by that name.
    Session(String),
    /// A new roster agent of this harness.
    NewAgent(&'static str),
    /// A reasoning effort; None leaves it to the CLI.
    Effort(Option<String>),
    Nothing,
}
#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub detail: String,
    pub hint: String,
    pub pick: Pick,
    /// Section title, never selectable.
    pub section: bool,
    /// The "use what I typed" row.
    pub custom: bool,
}
impl Item {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, pick: Pick) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            hint: String::new(),
            pick,
            section: false,
            custom: false,
        }
    }
    fn section(label: &str) -> Self {
        Self {
            section: true,
            ..Self::new(label, "", Pick::Nothing)
        }
    }
    fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = h.into();
        self
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    #[default]
    Commands,
    Model,
    Connect,
    Catalog,
    Dispatch,
    Projects,
    NewAgent,
    Effort,
    Sessions,
}
#[derive(Default)]
pub struct Menu {
    pub kind: Kind,
    pub items: Vec<Item>,
    pub filter: String,
    pub selected: usize,
    /// Roster agent whose model is being picked; None is this thread.
    pub target: Option<usize>,
    /// Harness a typed model ID applies to (Model), or the gateway (Catalog).
    pub custom: Option<(Provider, Option<String>)>,
    /// Status under the title, e.g. "Loading catalog…".
    pub note: String,
}
pub enum Outcome {
    Stay,
    Close,
    Choose(Pick),
}
/// How long ago `at` (milliseconds since the epoch) was: "now", "5m ago".
fn ago(at: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    match (now - at).max(0) / 1000 {
        0..60 => "now".into(),
        s @ 60..3600 => format!("{}m ago", s / 60),
        s @ 3600..86400 => format!("{}h ago", s / 3600),
        s => format!("{}d ago", s / 86400),
    }
}
fn fuzzy(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars().flat_map(char::to_lowercase);
    needle
        .chars()
        .flat_map(char::to_lowercase)
        .all(|c| it.any(|x| x == c))
}
impl Menu {
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Commands => "Commands",
            Kind::Model if self.target.is_some() => "Agent model",
            Kind::Model => "Model",
            Kind::Connect => "Connect",
            Kind::Catalog => "All models",
            Kind::Dispatch => "Dispatch a subagent",
            Kind::Projects => "Projects",
            Kind::NewAgent => "Add an agent",
            Kind::Effort => "Effort",
            Kind::Sessions => "Sessions",
        }
    }
    /// Keep the "use what I typed" row in step with the filter.
    fn sync_custom(&mut self) {
        self.items.retain(|i| !i.custom);
        let typed = self.filter.trim();
        if self.kind == Kind::Sessions {
            if host::valid_session(typed)
                && !self.items.iter().any(|i| !i.section && i.label == typed)
            {
                self.items.push(Item {
                    custom: true,
                    ..Item::new(
                        format!("New session {typed}"),
                        "starts in this thread's project",
                        Pick::Session(typed.to_owned()),
                    )
                });
            }
            return;
        }
        let Some((p, route)) = &self.custom else {
            return;
        };
        if self.kind == Kind::Projects {
            if typed.starts_with(['/', '~']) {
                let path = match typed.strip_prefix("~/") {
                    Some(rest) => home("HOME", "").map(|h| h.join(rest)).unwrap_or_default(),
                    None => PathBuf::from(typed),
                };
                self.items.push(Item {
                    custom: true,
                    ..Item::new(
                        format!("Open {typed}"),
                        "a folder or repository",
                        Pick::Project(path),
                    )
                });
            }
            return;
        }
        if !catalog::valid(typed)
            || self
                .items
                .iter()
                .any(|i| !i.section && i.label.eq_ignore_ascii_case(typed))
        {
            return;
        }
        let detail = match route {
            Some(r) => format!("add to {r} and use"),
            None => format!("use with {}", p.label()),
        };
        self.items.push(Item {
            custom: true,
            ..Item::new(
                format!("Use {typed}"),
                detail,
                Pick::Custom(typed.to_owned()),
            )
        });
    }
    /// Rows to draw: sections only while unfiltered; a filter ranks names
    /// starting with it first, then names containing it, then the rest.
    pub fn rows(&self) -> Vec<&Item> {
        if self.filter.is_empty() {
            return self.items.iter().collect();
        }
        let needle = self.filter.to_lowercase();
        let rank = |i: &Item| {
            let label = i.label.to_lowercase();
            let name = label.trim_start_matches(['/', '@']);
            if i.custom {
                4
            } else if name.starts_with(&needle) {
                0
            } else if label.contains(&needle) {
                1
            } else if i.detail.to_lowercase().contains(&needle) {
                2
            } else {
                3
            }
        };
        let mut rows: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| {
                i.custom || !i.section && fuzzy(&format!("{} {}", i.label, i.detail), &self.filter)
            })
            .collect();
        rows.sort_by_key(|i| rank(i));
        rows
    }
    fn choices(&self) -> Vec<usize> {
        self.rows()
            .iter()
            .enumerate()
            .filter(|(_, i)| !i.section)
            .map(|(n, _)| n)
            .collect()
    }
    /// Index into rows() of the highlighted item.
    pub fn cursor(&self) -> Option<usize> {
        let c = self.choices();
        c.get(self.selected.min(c.len().saturating_sub(1))).copied()
    }
    pub fn key(&mut self, k: KeyEvent) -> Outcome {
        let ctrl = k.modifiers.contains(M::CONTROL);
        let count = self.choices().len();
        match k.code {
            K::Esc => return Outcome::Close,
            K::Char('c') if ctrl => return Outcome::Close,
            K::Up | K::BackTab => self.selected = self.selected.min(count).saturating_sub(1),
            K::Char('p' | 'k') if ctrl => {
                self.selected = self.selected.min(count).saturating_sub(1)
            }
            K::Down | K::Tab => self.selected = (self.selected + 1).min(count.saturating_sub(1)),
            K::Char('n' | 'j') if ctrl => {
                self.selected = (self.selected + 1).min(count.saturating_sub(1))
            }
            K::PageUp => self.selected = self.selected.saturating_sub(8),
            K::PageDown => self.selected = (self.selected + 8).min(count.saturating_sub(1)),
            K::Home => self.selected = 0,
            K::End => self.selected = count.saturating_sub(1),
            K::Enter => {
                let rows = self.rows();
                return match self.cursor().and_then(|i| rows.get(i)) {
                    Some(item) => Outcome::Choose(item.pick.clone()),
                    None => Outcome::Stay,
                };
            }
            K::Backspace => {
                self.filter.pop();
                self.selected = 0;
            }
            K::Char('u') if ctrl => {
                self.filter.clear();
                self.selected = 0;
            }
            K::Char(c) if !ctrl && !c.is_control() && self.filter.len() < 128 => {
                self.filter.push(c);
                self.selected = 0;
            }
            _ => (),
        }
        self.sync_custom();
        Outcome::Stay
    }
    /// The highlighted item.
    pub fn current(&self) -> Option<&Item> {
        let rows = self.rows();
        self.cursor().and_then(|i| rows.get(i).copied())
    }
    pub fn paste(&mut self, s: &str) {
        self.filter.extend(
            s.chars()
                .filter(|c| !c.is_control())
                .take(128usize.saturating_sub(self.filter.len())),
        );
        self.selected = 0;
        self.sync_custom();
    }
    pub fn commands(cfg: &config::Config, leader: &str) -> Self {
        let items = COMMANDS
            .iter()
            .filter(|c| c.0 != Commands && (c.0 != Edit || cfg.vim))
            .map(|&(a, name, about)| {
                let label = if name.is_empty() {
                    a.name().to_owned()
                } else {
                    format!("/{name}")
                };
                let hint = chord(cfg, a).map_or_else(String::new, |k| format!("{leader} {k}"));
                Item::new(label, about, Pick::Action(a)).hint(hint)
            })
            .collect();
        Self {
            kind: Kind::Commands,
            items,
            ..Default::default()
        }
    }
    /// Harnesses, their models and gateway models. `target` picks for a
    /// roster agent instead of this thread.
    pub fn model(
        cfg: &config::Config,
        current: (Provider, Option<&provider::Gateway>, Option<&str>),
    ) -> Self {
        Self::models(cfg, current, None)
    }
    pub fn models(
        cfg: &config::Config,
        current: (Provider, Option<&provider::Gateway>, Option<&str>),
        target: Option<usize>,
    ) -> Self {
        let (now, gateway, model) = current;
        let mark = |p: Provider, route: Option<&str>, m: Option<&str>| {
            let on = now == p
                && gateway.map(|g| g.name.as_str()) == route
                && match gateway {
                    Some(g) => Some(g.model.as_str()) == m,
                    None => model == m,
                };
            if on { "current" } else { "" }
        };
        let mut items = vec![];
        let claude = harness::find("claude", cfg.claude.path.as_deref());
        items.push(Item::section("Claude Code"));
        match &claude {
            Some(path) => {
                let default = cfg.claude.model.as_deref().unwrap_or("default model");
                items.push(
                    Item::new(
                        format!("CLI login · {default}"),
                        harness::short(path),
                        Pick::Model(Provider::Claude, None, None),
                    )
                    .hint(mark(Provider::Claude, None, None)),
                );
                for (alias, about) in catalog::CLAUDE {
                    items.push(
                        Item::new(
                            *alias,
                            *about,
                            Pick::Model(Provider::Claude, None, Some(alias.to_string())),
                        )
                        .hint(mark(Provider::Claude, None, Some(alias))),
                    );
                }
                if let Some(m) = model.filter(|m| {
                    now == Provider::Claude
                        && gateway.is_none()
                        && !catalog::CLAUDE.iter().any(|a| a.0 == *m)
                }) {
                    items.push(
                        Item::new(
                            m,
                            "custom",
                            Pick::Model(Provider::Claude, None, Some(m.into())),
                        )
                        .hint("current"),
                    );
                }
                let mut titled = false;
                for (name, route) in &cfg.gateways {
                    if route.compatibility("claude") == "unsupported" {
                        continue;
                    }
                    if !std::mem::replace(&mut titled, true) {
                        items.push(Item::section("Gateways through Claude Code"));
                    }
                    for m in route.declared_models() {
                        items.push(
                            Item::new(
                                format!("{name} / {m}"),
                                "gateway",
                                Pick::Model(Provider::Claude, Some(name.clone()), Some(m.clone())),
                            )
                            .hint(mark(
                                Provider::Claude,
                                Some(name),
                                Some(m),
                            )),
                        );
                    }
                    items.push(Item::new(
                        format!("All {name} models…"),
                        "browse the full list, add or remove",
                        Pick::Catalog(name.clone()),
                    ));
                }
            }
            None => items.push(Item::new(
                "Not installed",
                "Connect… installs it",
                Pick::Action(Connect),
            )),
        }
        for (p, login) in [
            (Provider::Codex, "ChatGPT login"),
            (Provider::Agy, "Google login"),
            (Provider::Dsh, "DeepSeek key"),
        ] {
            let Some(path) = harness::find(p.name(), None) else {
                continue;
            };
            items.push(Item::section(p.label()));
            items.push(
                Item::new(
                    format!("{login} · default model"),
                    harness::short(&path),
                    Pick::Model(p, None, None),
                )
                .hint(mark(p, None, None)),
            );
            let mut known = catalog::known(p.name());
            if let Some(m) = model.filter(|m| now == p && !known.iter().any(|k| k.0 == *m)) {
                known.push((m.to_owned(), "custom".into()));
            }
            for (id, about) in known {
                let hint = mark(p, None, Some(&id));
                items.push(Item::new(id.clone(), about, Pick::Model(p, None, Some(id))).hint(hint));
            }
        }
        if target.is_none() {
            let others: Vec<_> = harness::scan(cfg)
                .into_iter()
                .filter(|(k, found)| !k.adapter && found.is_some())
                .collect();
            if !others.is_empty() {
                items.push(Item::section("Found, not supported yet"));
                for (k, path) in others {
                    items.push(Item::new(
                        k.label,
                        harness::short(&path.unwrap_or_default()),
                        Pick::Nothing,
                    ));
                }
            }
        }
        items.push(Item::section("Other"));
        items.push(
            Item::new(
                "Fake",
                "offline demo, no tools",
                Pick::Model(Provider::Fake, None, None),
            )
            .hint(mark(Provider::Fake, None, None)),
        );
        if target.is_none() {
            items.push(Item::new(
                "Connect…",
                "install a harness or add an API provider",
                Pick::Action(Connect),
            ));
        }
        let mut menu = Self {
            kind: Kind::Model,
            items,
            target,
            custom: Some((
                if now == Provider::Fake {
                    Provider::Claude
                } else {
                    now
                },
                None,
            )),
            note: "type any model ID to use it".into(),
            ..Default::default()
        };
        menu.selected = menu
            .rows()
            .iter()
            .filter(|i| !i.section)
            .position(|i| i.hint == "current")
            .unwrap_or(0);
        menu
    }
    /// A gateway's full catalog; rows arrive from catalog::Fetch.
    pub fn catalog(route: &str, target: Option<usize>, current: Option<&str>) -> Self {
        Self {
            kind: Kind::Catalog,
            items: vec![Item::section(&format!("{route} · loading the model list…"))],
            target,
            custom: Some((Provider::Claude, Some(route.into()))),
            note: format!("{route} · enter uses · ctrl+d removes · type an ID to add it"),
            filter: String::new(),
            selected: 0,
        }
        .with_current(current)
    }
    fn with_current(mut self, current: Option<&str>) -> Self {
        if let Some(c) = current {
            self.note = format!("{} · now {c}", self.note);
        }
        self
    }
    pub fn fill_catalog(
        &mut self,
        route: &str,
        rows: Vec<catalog::Entry>,
        note: &str,
        current: Option<&str>,
    ) {
        let mut items = vec![];
        let (declared, rest): (Vec<_>, Vec<_>) = rows.into_iter().partition(|e| e.declared);
        for (title, list) in [("Declared", declared), ("Available", rest)] {
            if list.is_empty() {
                continue;
            }
            items.push(Item::section(&format!("{title} · {}", list.len())));
            for e in list {
                let detail = e
                    .context
                    .map(|c| format!("{}k context", c / 1000))
                    .unwrap_or_default();
                let hint = if current == Some(e.id.as_str()) {
                    "current"
                } else if e.declared {
                    "declared"
                } else {
                    ""
                };
                items.push(
                    Item::new(
                        e.id.clone(),
                        detail,
                        Pick::Model(Provider::Claude, Some(route.into()), Some(e.id)),
                    )
                    .hint(hint),
                );
            }
        }
        if items.is_empty() {
            items.push(Item::section("No models listed · type an ID"));
        }
        if !note.is_empty() {
            self.note = format!("{route} · {note}");
        }
        self.items = items;
        self.sync_custom();
    }
    /// A gateway's whole model list, inline under its declared models.
    pub fn add_models(&mut self, route: &str, rows: Vec<catalog::Entry>) {
        let Some(at) = self
            .items
            .iter()
            .position(|i| matches!(&i.pick, Pick::Catalog(r) if r == route))
        else {
            return;
        };
        let have: Vec<String> = self.items.iter().map(|i| i.label.clone()).collect();
        let new: Vec<Item> = rows
            .into_iter()
            .map(|e| (format!("{route} / {}", e.id), e))
            .filter(|(label, _)| !have.contains(label))
            .map(|(label, e)| {
                let detail = e
                    .context
                    .map_or_else(|| "available".into(), |c| format!("{}k context", c / 1000));
                Item::new(
                    label,
                    detail,
                    Pick::Model(Provider::Claude, Some(route.into()), Some(e.id)),
                )
            })
            .collect();
        self.items.splice(at..at, new);
        self.sync_custom();
    }
    /// Models a harness CLI listed, under its section.
    pub fn add_harness(&mut self, p: Provider, rows: Vec<catalog::Entry>) {
        let Some(at) = self
            .items
            .iter()
            .rposition(|i| matches!(&i.pick, Pick::Model(q, None, _) if *q == p))
        else {
            return;
        };
        let have: Vec<String> = self.items.iter().map(|i| i.label.clone()).collect();
        let new: Vec<Item> = rows
            .into_iter()
            .filter(|e| catalog::valid(&e.id) && !have.contains(&e.id))
            .map(|e| {
                Item::new(
                    e.id.clone(),
                    "listed by the CLI",
                    Pick::Model(p, None, Some(e.id)),
                )
            })
            .collect();
        self.items.splice(at + 1..at + 1, new);
        self.sync_custom();
    }
    /// Roster agents for `@agent task`.
    pub fn dispatch(cfg: &config::Config) -> Self {
        let mut items = vec![Item::section(
            "Subagents run in their own threads · ctrl+x h shows them",
        )];
        items.push(Item::new(
            "@any",
            "next free agent in boot order",
            Pick::Mention("any".into()),
        ));
        for (i, a) in roster::roster(cfg).iter().enumerate() {
            items.push(
                Item::new(
                    format!("@{}", a.name),
                    a.label(),
                    Pick::Mention(a.name.clone()),
                )
                .hint(
                    a.problem(cfg)
                        .map_or_else(|| format!("#{}", i + 1), str::to_owned),
                ),
            );
        }
        Self {
            kind: Kind::Dispatch,
            items,
            ..Default::default()
        }
    }
    /// Projects with threads, plus any folder typed as a path.
    pub fn projects(db: &Store, here: &Path) -> Self {
        let mut items = vec![Item::section("Projects · type a path to open another")];
        for p in db.known_projects().unwrap_or_default() {
            let path = PathBuf::from(&p);
            if !path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned());
            items.push(
                Item::new(name, harness::short(&path), Pick::Project(path.clone()))
                    .hint(if path == here { "this" } else { "" }),
            );
        }
        items.push(Item::section("Here"));
        items.push(Item::new(
            "Sessions and worktrees",
            "this checkout's Git worktrees",
            Pick::Action(Projects),
        ));
        Self {
            kind: Kind::Projects,
            items,
            custom: Some((Provider::Fake, None)),
            note: "a new thread opens in the project you pick".into(),
            ..Default::default()
        }
    }
    /// Every session: this one, the others open in this koyori, then the
    /// rest by latest activity. A new name typed into the filter starts one.
    pub fn sessions(rows: &[engine::git::SessionRow], open: &[(String, usize, usize)]) -> Self {
        let mut rows: Vec<&engine::git::SessionRow> = rows.iter().collect();
        rows.sort_by_key(|s| {
            open.iter()
                .position(|o| o.0 == s.name)
                .unwrap_or(open.len())
        });
        let mut items = vec![Item::section("Sessions · the one you leave keeps running")];
        for s in rows {
            let mut detail = vec![if s.title.is_empty() {
                "no turns yet".to_owned()
            } else {
                s.title.clone()
            }];
            detail.push(format!(
                "{} thread{}",
                s.threads,
                if s.threads == 1 { "" } else { "s" }
            ));
            if let Some(p) = s.homes.first().or(s.projects.first()) {
                let mut place = harness::short(Path::new(p));
                if s.projects.len() > 1 {
                    place.push_str(&format!(" +{}", s.projects.len() - 1));
                }
                detail.push(place);
            }
            if s.at > 0 {
                detail.push(ago(s.at));
            }
            let hint = match open.iter().position(|o| o.0 == s.name) {
                Some(0) => "here".to_owned(),
                Some(i) if open[i].2 > 0 => "needs you".into(),
                Some(i) if open[i].1 > 0 => format!("{} working", open[i].1),
                Some(_) => "open".into(),
                None if control::elsewhere(&s.name) => "in another koyori".into(),
                None => String::new(),
            };
            items.push(
                Item::new(
                    s.name.clone(),
                    detail.join(" · "),
                    Pick::Session(s.name.clone()),
                )
                .hint(hint),
            );
        }
        Self {
            kind: Kind::Sessions,
            items,
            note: "type a name to start a new session".into(),
            ..Default::default()
        }
    }
    /// Effort levels for this thread, the current one marked.
    pub fn effort(current: Option<&str>, harness: Provider) -> Self {
        let mut items = vec![Item::section("How hard the agent thinks · ctrl+t cycles")];
        let about = |e: &str| match e {
            "low" => "quick answers, light reasoning",
            "medium" => "balanced",
            "high" => "deeper reasoning",
            "xhigh" => "extra high",
            _ => "the most the model offers",
        };
        let mark = |on: bool| if on { "current" } else { "" };
        items.push(
            Item::new("default", "the CLI's own setting", Pick::Effort(None))
                .hint(mark(current.is_none())),
        );
        for e in wire::EFFORTS {
            items.push(
                Item::new(e, about(e), Pick::Effort(Some(e.into()))).hint(mark(current == Some(e))),
            );
        }
        let note = match harness {
            Provider::Claude => "Claude Code takes it as --effort",
            Provider::Codex => "Codex gets the nearest level the model offers",
            Provider::Agy => "Antigravity gets the nearest thinking level it offers",
            Provider::Dsh => "DeepSeek Harness gets the nearest reasoning level it offers",
            Provider::Fake => "the Fake harness ignores it",
        };
        let selected = current
            .and_then(|c| wire::EFFORTS.iter().position(|e| *e == c))
            .map_or(0, |i| i + 1);
        Self {
            kind: Kind::Effort,
            items,
            selected,
            note: note.into(),
            ..Default::default()
        }
    }
    /// Harnesses for a new roster agent.
    pub fn new_agent(cfg: &config::Config) -> Self {
        let mut items = vec![Item::section("Harness")];
        for (name, label) in [
            ("claude", "Claude Code"),
            ("codex", "Codex"),
            ("agy", "Antigravity"),
            ("dsh", "DeepSeek Harness"),
            ("fake", "Fake (offline)"),
        ] {
            let found = name == "fake"
                || harness::find(
                    name,
                    (name == "claude")
                        .then_some(cfg.claude.path.as_deref())
                        .flatten(),
                )
                .is_some();
            items.push(Item::new(label, name, Pick::NewAgent(name)).hint(if found {
                "installed"
            } else {
                "not installed"
            }));
        }
        Self {
            kind: Kind::NewAgent,
            items,
            ..Default::default()
        }
    }
    pub fn connect(cfg: &config::Config) -> Self {
        let mut items = vec![Item::section(
            "Harnesses · sign in with the CLI's own login",
        )];
        for (i, (k, found)) in harness::scan(cfg).into_iter().enumerate() {
            let (detail, hint) = match &found {
                Some(p) if k.adapter => (harness::short(p), "installed"),
                Some(p) => (harness::short(p), "found · no adapter yet"),
                None => ("not installed".to_owned(), "enter installs"),
            };
            items.push(Item::new(k.label, detail, Pick::Harness(i)).hint(hint));
        }
        items.push(Item::section("API providers · used through Claude Code"));
        for (i, p) in PROVIDERS.iter().enumerate() {
            let connected = cfg.gateways.contains_key(p.id);
            items.push(
                Item::new(p.label, p.about, Pick::Provider(i)).hint(if connected {
                    "connected"
                } else {
                    ""
                }),
            );
        }
        Self {
            kind: Kind::Connect,
            items,
            ..Default::default()
        }
    }
}

pub struct Field {
    pub label: &'static str,
    pub secret: bool,
    pub default: &'static str,
    pub help: &'static str,
}
const KEY: Field = Field {
    label: "API key",
    secret: true,
    default: "",
    help: "kept in a private 0600 file, not in config",
};
const MODEL: Field = Field {
    label: "Model ID",
    secret: false,
    default: "",
    help: "the provider's exact model ID",
};
pub struct ProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    kind: &'static str,
    base: Option<&'static str>,
    pub fields: &'static [Field],
}
/// Field order: [name], [base URL], key, model. `base: None` means the user types it.
pub const PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: "openrouter",
        label: "OpenRouter",
        about: "one key, many models",
        kind: "openrouter",
        base: Some(""),
        fields: &[
            KEY,
            Field {
                default: "anthropic/claude-sonnet-4.5",
                ..MODEL
            },
        ],
    },
    ProviderSpec {
        id: "bifrost",
        label: "Bifrost",
        about: "your gateway URL and virtual key",
        kind: "bifrost",
        base: None,
        fields: &[
            Field {
                label: "Gateway URL",
                secret: false,
                default: "https://",
                help: "origin plus any path prefix",
            },
            Field {
                label: "Virtual key",
                ..KEY
            },
            Field {
                default: "anthropic/claude-sonnet-4-5",
                ..MODEL
            },
        ],
    },
    ProviderSpec {
        id: "deepseek",
        label: "DeepSeek",
        about: "Anthropic-compatible API",
        kind: "messages",
        base: Some("https://api.deepseek.com/anthropic"),
        fields: &[KEY, MODEL],
    },
    ProviderSpec {
        id: "moonshot",
        label: "Moonshot (Kimi)",
        about: "Anthropic-compatible API",
        kind: "messages",
        base: Some("https://api.moonshot.ai/anthropic"),
        fields: &[KEY, MODEL],
    },
    ProviderSpec {
        id: "zai",
        label: "Z.ai (GLM)",
        about: "Anthropic-compatible API",
        kind: "messages",
        base: Some("https://api.z.ai/api/anthropic"),
        fields: &[KEY, MODEL],
    },
    ProviderSpec {
        id: "custom",
        label: "Other Anthropic-compatible endpoint",
        about: "any Messages API base URL",
        kind: "messages",
        base: None,
        fields: &[
            Field {
                label: "Name",
                secret: false,
                default: "custom",
                help: "letters, digits, . _ -",
            },
            Field {
                label: "Base URL",
                secret: false,
                default: "https://",
                help: "https://… or http://127.0.0.1:port",
            },
            KEY,
            MODEL,
        ],
    },
];
#[derive(Default)]
pub struct Form {
    pub provider: usize,
    pub step: usize,
    pub values: Vec<String>,
}
impl Form {
    pub fn new(provider: usize) -> Self {
        Self {
            provider,
            step: 0,
            values: PROVIDERS[provider]
                .fields
                .iter()
                .map(|f| f.default.to_owned())
                .collect(),
        }
    }
    pub fn spec(&self) -> &'static ProviderSpec {
        &PROVIDERS[self.provider]
    }
    pub fn field(&self) -> &'static Field {
        &self.spec().fields[self.step]
    }
    /// Ok(true) when the last field was confirmed.
    pub fn key(&mut self, k: KeyEvent) -> Result<Option<bool>> {
        let ctrl = k.modifiers.contains(M::CONTROL);
        let value = &mut self.values[self.step];
        match k.code {
            K::Esc => return Ok(None),
            K::Char('c') if ctrl => return Ok(None),
            K::Char('u') if ctrl => value.clear(),
            K::Backspace => {
                value.pop();
            }
            K::Enter => {
                ensure!(
                    !value.trim().is_empty(),
                    "{} is required",
                    self.field().label
                );
                *value = value.trim().to_owned();
                if self.step + 1 == self.values.len() {
                    return Ok(Some(true));
                }
                self.step += 1;
            }
            K::BackTab | K::Up if self.step > 0 => self.step -= 1,
            K::Char(c) if !ctrl && !c.is_control() && value.len() < 4096 => value.push(c),
            _ => (),
        }
        Ok(Some(false))
    }
    pub fn paste(&mut self, s: &str) {
        let value = &mut self.values[self.step];
        value.extend(
            s.chars()
                .filter(|c| !c.is_control())
                .take(4096 - value.len().min(4096)),
        );
    }
    /// Save the key to a private file, then the route to connections.toml.
    pub fn save(&self, state: &Path) -> Result<(String, String)> {
        let spec = self.spec();
        let mut values = self.values.iter().map(String::as_str);
        let name = if spec.id == "custom" {
            values.next().context("name")?.to_owned()
        } else {
            spec.id.to_owned()
        };
        let base = match spec.base {
            Some(b) => b.to_owned(),
            None => values
                .next()
                .context("base")?
                .trim_end_matches('/')
                .to_owned(),
        };
        let key = values.next().context("key")?;
        let model = values.next().context("model")?.to_owned();
        let keys = state.join("keys");
        let mut route = toml::Table::new();
        route.insert("kind".into(), spec.kind.into());
        if !base.is_empty() {
            route.insert("base".into(), base.into());
        }
        // Where "All models…" lists the gateway's catalog (OpenRouter has its own).
        if spec.kind != "openrouter" {
            route.insert("list_path".into(), "v1/models".into());
        }
        let mut source = toml::Table::new();
        source.insert(
            "file".into(),
            keys.join(&name)
                .to_str()
                .context("non-UTF8 state dir")?
                .into(),
        );
        route.insert("key".into(), source.into());
        let mut models = toml::Table::new();
        models.insert(model.clone(), toml::Table::new().into());
        route.insert("models".into(), models.into());
        let path = config::connections()?;
        let mut doc: toml::Table = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).context("connections.toml is not valid TOML")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
            Err(e) => return Err(e.into()),
        };
        let gateways = doc
            .entry("gateways")
            .or_insert_with(|| toml::Table::new().into())
            .as_table_mut()
            .context("connections.toml: gateways must be a table")?;
        gateways.insert(name.clone(), route.into());
        let text = format!(
            "# Written by koyori /connect. Keys live in {}, not here.\n{}",
            keys.display(),
            toml::to_string(&doc)?
        );
        config::check(&text)?;
        engine::gateway::save_key(&keys, &name, key)?;
        let dir = config::dir()?;
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("cannot create {}", dir.display()))?;
        let tmp = dir.join(format!(".connections.{}", engine::id()));
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                anyhow::anyhow!("cannot write {}: {e}", path.display())
            })?;
        Ok((name, model))
    }
}
