//! Each window's own view of a session, as each opencode TUI keeps its own
//! prompt and place: the threads are shared, how a window looks at them is
//! not.
//!
//! A thread has one App. Besides the thread itself it holds the view of the
//! window *resident* in its session. When another window needs that session
//! the host swaps views (host::Host::seat): the resident's go to its store,
//! the newcomer's come in. With one window per session nothing ever moves,
//! so a standalone koyori runs exactly as before.
use super::*;
use std::mem::swap;

/// One window's view of one thread: everything in App about how a window
/// looks at the thread, not the thread itself (its agent, turns, queue,
/// shell, Docs and settings stay shared).
#[derive(Default)]
pub struct View {
    mode: Mode,
    previous: Mode,
    draft: vim::Vim,
    observed: (String, usize),
    volatile: bool,
    pasted: bool,
    draft_top: usize,
    center: bool,
    line: String,
    pending: String,
    since: Option<Instant>,
    scroll: usize,
    transcript: ui::transcript::View,
    card: review::Card,
    files: files::Browser,
    plan: Option<engine::git::Plan>,
    shown: bool,
    scope: u8,
    panel: String,
    offset: usize,
    hunks: Vec<usize>,
    ask: input::Ask,
    outer: Mode,
    after_trust: Option<Action>,
    menu: menu::Menu,
    form: menu::Form,
    quit_armed: Option<Instant>,
    recall: Option<(usize, String)>,
    cleared: Vec<String>,
    slash: usize,
    slash_hidden: Option<String>,
    page: usize,
    agents: agents::Screen,
    fetch: Option<catalog::Fetch>,
    fetches: Vec<catalog::Fetch>,
    spaced: bool,
    mention: usize,
    panes: bool,
    docs_beside: bool,
    board: organize::Board,
    overseers: overseers::Board,
}
impl View {
    /// A window's view of a thread it hasn't looked at yet: the prompt
    /// focused and empty, as for a new thread.
    pub fn fresh() -> Self {
        let mut app = App::default();
        app.focus_composer();
        let mut v = Self::default();
        v.swap(&mut app);
        v
    }
    /// Exchange this view with the one in `a`.
    pub fn swap(&mut self, a: &mut App) {
        swap(&mut self.mode, &mut a.mode);
        swap(&mut self.previous, &mut a.previous);
        swap(&mut self.draft, &mut a.draft);
        swap(&mut self.observed, &mut a.observed);
        swap(&mut self.volatile, &mut a.volatile);
        swap(&mut self.pasted, &mut a.pasted);
        swap(&mut self.draft_top, &mut a.draft_top);
        swap(&mut self.center, &mut a.center);
        swap(&mut self.line, &mut a.line);
        swap(&mut self.pending, &mut a.pending);
        swap(&mut self.since, &mut a.since);
        swap(&mut self.scroll, &mut a.scroll);
        swap(&mut self.transcript, &mut a.transcript);
        swap(&mut self.card, &mut a.card);
        swap(&mut self.files, &mut a.files);
        swap(&mut self.plan, &mut a.plan);
        swap(&mut self.shown, &mut a.shown);
        swap(&mut self.scope, &mut a.scope);
        swap(&mut self.panel, &mut a.panel);
        swap(&mut self.offset, &mut a.offset);
        swap(&mut self.hunks, &mut a.hunks);
        swap(&mut self.ask, &mut a.ask);
        swap(&mut self.outer, &mut a.outer);
        swap(&mut self.after_trust, &mut a.after_trust);
        swap(&mut self.menu, &mut a.menu);
        swap(&mut self.form, &mut a.form);
        swap(&mut self.quit_armed, &mut a.quit_armed);
        swap(&mut self.recall, &mut a.recall);
        swap(&mut self.cleared, &mut a.cleared);
        swap(&mut self.slash, &mut a.slash);
        swap(&mut self.slash_hidden, &mut a.slash_hidden);
        swap(&mut self.page, &mut a.page);
        swap(&mut self.agents, &mut a.agents);
        swap(&mut self.fetch, &mut a.fetch);
        swap(&mut self.fetches, &mut a.fetches);
        swap(&mut self.spaced, &mut a.spaced);
        swap(&mut self.mention, &mut a.mention);
        swap(&mut self.panes, &mut a.panes);
        swap(&mut self.docs_beside, &mut a.docs_beside);
        swap(&mut self.board, &mut a.board);
        swap(&mut self.overseers, &mut a.overseers);
    }
}

/// What belongs to a window's terminal rather than to any thread: its
/// Neovim palette and bridge, size and Vim profile. Deck::focus carries it
/// to the thread the window opens; the host moves it in and out with the
/// window's residency.
#[derive(Default)]
pub struct Seat {
    pub editor: theme::Editor,
    pub bridge: bridge::Bridge,
    pub width: u16,
    pub height: u16,
    pub embedded: bool,
    pub in_vim: bool,
}
impl Seat {
    /// Exchange this seat with the one in `a`.
    pub fn swap(&mut self, a: &mut App) {
        swap(&mut self.editor, &mut a.editor);
        swap(&mut self.bridge, &mut a.bridge);
        swap(&mut self.width, &mut a.width);
        swap(&mut self.height, &mut a.height);
        swap(&mut self.embedded, &mut a.embedded);
        swap(&mut self.in_vim, &mut a.in_vim);
    }
}
