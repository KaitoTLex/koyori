//! Side panes beside the conversation, as in opencode and T3 Code: the left
//! one lists what needs you (the inbox) and every thread by project, the
//! right one describes the open thread. They show on wide terminals; on
//! narrow ones the leader h/l opens them over the conversation.
use super::*;
use input::Lane;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear},
};
use std::collections::{BTreeSet, HashMap};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    #[default]
    Center,
    Left,
    Right,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Idle,
    Running,
    Queued,
    Approval,
    Done,
    Failed,
    Stopped,
}
pub struct ThreadRow {
    /// The thread's ID, stable while numbers are reused.
    pub id: String,
    pub number: usize,
    /// "3" for a thread, "3.1", "3.2" for its subagents, "3.1.1" deeper.
    pub label: String,
    pub parent: Option<usize>,
    pub title: String,
    pub agent: String,
    pub model: String,
    pub glyph: Glyph,
    pub elapsed: Option<Duration>,
    pub rate: Option<f64>,
    pub project: PathBuf,
    pub active: bool,
    pub lane: Lane,
    /// The harness's own subagents: what, finished.
    pub natives: Vec<(String, bool)>,
    /// A turn is running.
    pub busy: bool,
    /// An approval waits for you.
    pub attention: bool,
    /// Finished out of view and not looked at since: Some(failed).
    pub unread: Option<bool>,
    /// When the running turn started.
    pub started: Option<Instant>,
    /// Another open session's thread (None: the window's own session).
    pub session: Option<String>,
}
/// opencode's animation of one Recents row, as of its vertical session
/// tabs (component/session-tabs.tsx): the pulse under it, and its marker's
/// brightening when work starts or stops and its unread dot.
pub struct Motion {
    pulse: anim::Pulse,
    /// Jumps to 0.85 when work starts or stops, then eases to 0 over 0.7 s.
    ignition: anim::Tween,
    /// The unread dot; it eases out over 0.18 s once you look.
    unread: anim::Tween,
    /// 0.7 while the open thread waits for you, else 1, over 0.2 s.
    glow: anim::Tween,
    runs: bool,
    /// The glow's color slot, kept so a fading glow keeps the color it lit with.
    hue: usize,
    last: Instant,
}
/// A row's state as opencode's tab reads it.
struct Status {
    runs: bool,
    complete: bool,
    glows: bool,
    dot: bool,
    pending: bool,
    hue: Option<usize>,
}
impl Status {
    fn of(t: &ThreadRow) -> Self {
        Self {
            runs: t.busy && !t.attention,
            complete: t.unread == Some(false) && !t.busy,
            glows: t.attention || (!t.active && !t.busy && t.unread.is_some()),
            dot: t.unread.is_some() && !t.busy && !t.attention,
            pending: t.busy || t.attention,
            hue: if t.unread == Some(true) && !t.attention {
                Some(8)
            } else if t.attention || t.unread.is_some() {
                Some(theme::PRIMARY)
            } else {
                None
            },
        }
    }
}
impl Motion {
    fn new(t: &ThreadRow) -> Self {
        let s = Status::of(t);
        Self {
            pulse: anim::Pulse::new(true, s.runs, s.complete && !t.attention, s.glows),
            ignition: anim::Tween::new(0.0, 700.0),
            unread: anim::Tween::new(if s.dot { 1.0 } else { 0.0 }, 180.0),
            glow: anim::Tween::new(if t.active && t.attention { 0.7 } else { 1.0 }, 200.0),
            runs: s.runs,
            hue: s.hue.unwrap_or(theme::PRIMARY),
            last: Instant::now(),
        }
    }
    /// Time passes under the old state, then the row's present state applies.
    fn update(&mut self, t: &ThreadRow, now: Instant) {
        self.pulse
            .advance(now.duration_since(self.last).as_secs_f64() * 1000.0);
        self.last = now;
        let s = Status::of(t);
        self.pulse.set_active(s.runs);
        self.pulse.set_complete(s.complete && !t.attention);
        self.pulse.set_glow(s.glows);
        if s.runs != self.runs {
            self.runs = s.runs;
            self.ignition.jump(0.85);
            self.ignition.animate(0.0);
        }
        if s.dot {
            self.unread.jump(1.0);
        } else if s.pending {
            self.unread.jump(0.0);
        } else {
            self.unread.animate(0.0);
        }
        self.glow
            .animate(if t.active && t.attention { 0.7 } else { 1.0 });
        if let Some(h) = s.hue {
            self.hue = h;
        }
    }
    pub fn moving(&self) -> bool {
        self.pulse.live() || self.ignition.moving() || self.unread.moving() || self.glow.moving()
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Approval,
    Gate,
    Proposal,
    Done,
    Failed,
}
pub struct InboxRow {
    pub number: Option<usize>,
    pub kind: Kind,
    pub text: String,
    /// Board card id and the project it belongs to.
    pub card: Option<(i64, PathBuf)>,
    /// Another session's turn in this project: Enter switches to it.
    pub session: Option<String>,
}
/// What a left-pane row points at.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Inbox(usize),
    Thread(usize),
    /// A thread of another open session: Enter takes the window there.
    Elsewhere(String, usize),
}
pub struct Side {
    /// The user's choice (leader b); panes still need the room.
    pub shown: bool,
    pub focus: Pane,
    /// Selected left-pane row.
    pub cursor: usize,
    /// The left pane's selectable rows, as last drawn.
    pub targets: Vec<Target>,
    /// Right-pane sections folded away, the highlighted one, and those drawn.
    pub folded: BTreeSet<&'static str>,
    pub section: usize,
    pub targets_right: Vec<&'static str>,
    /// The mode to return to when focus leaves a pane.
    pub back: Mode,
    /// Recents rows' animations, by thread ID.
    pub motion: HashMap<String, Motion>,
}
impl Default for Side {
    fn default() -> Self {
        Self {
            shown: true,
            focus: Pane::Center,
            cursor: 0,
            targets: vec![],
            folded: BTreeSet::new(),
            section: 0,
            targets_right: vec![],
            back: Mode::Draft,
            motion: HashMap::new(),
        }
    }
}
pub const LEFT: u16 = 32;
pub const RIGHT: u16 = 36;
impl Side {
    /// (left, center, right): panes that fit sit beside the conversation; a
    /// focused pane that doesn't fit is drawn over it.
    /// A split conversation gets the right pane's room.
    pub fn layout(&self, area: Rect, split: bool) -> (Option<Rect>, Rect, Option<Rect>) {
        let w = area.width;
        let both = self.shown && w >= 150 && !split;
        let left_fits = self.shown && w >= 118;
        let mut center = area;
        let mut left = None;
        let mut right = None;
        if left_fits {
            left = Some(Rect::new(area.x, area.y, LEFT, area.height));
            center.x += LEFT + 1;
            center.width -= LEFT + 1;
        }
        if both {
            right = Some(Rect::new(area.x + w - RIGHT, area.y, RIGHT, area.height));
            center.width -= RIGHT + 1;
        }
        let over = |width: u16, at_left: bool| {
            let width = width.min(w.saturating_sub(4)).max(20.min(w));
            Some(Rect::new(
                if at_left { area.x } else { area.x + w - width },
                area.y,
                width,
                area.height,
            ))
        };
        if self.focus == Pane::Left && left.is_none() {
            left = over(LEFT + 4, true);
        }
        if self.focus == Pane::Right && right.is_none() {
            right = over(RIGHT + 4, false);
        }
        (left, center, right)
    }
    /// Move focus toward a pane; App's mode is saved and restored around it.
    pub fn go(&mut self, to: Pane, app: &mut App) {
        if self.focus == to {
            return;
        }
        if self.focus == Pane::Center {
            self.back = if app.mode == Mode::Draft {
                Mode::Draft
            } else {
                Mode::Normal
            };
        }
        self.focus = to;
        app.cancel();
        if to == Pane::Center {
            if self.back == Mode::Draft {
                app.focus_composer();
            } else {
                app.mode = Mode::Normal;
            }
        } else {
            app.mode = Mode::Normal;
        }
    }
    pub fn selected(&self) -> Option<&Target> {
        self.targets.get(self.cursor)
    }
    /// A Recents row is still pulsing, glowing or fading.
    pub fn moving(&self) -> bool {
        self.motion.values().any(Motion::moving)
    }
}
/// opencode's braille spinner, on one clock for the rows without their own.
fn spinner() -> &'static str {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    anim::spinner(*START.get_or_init(Instant::now))
}
/// `c` toward `to` by `by`; `c` itself when either value is unknown.
fn lift(c: ratatui::style::Color, to: Option<anim::Rgb>, by: f64) -> ratatui::style::Color {
    match (anim::rgb(c), to) {
        (Some(v), Some(t)) if by > 0.0 => anim::color(anim::tint(v, t, by), c),
        _ => c,
    }
}
fn glyph(g: Glyph, active: bool) -> (&'static str, usize) {
    match g {
        Glyph::Running => (spinner(), theme::BUILD),
        Glyph::Queued => ("◌", 4),
        Glyph::Approval => ("⚠", 10),
        Glyph::Done => ("✓", 11),
        Glyph::Failed => ("✗", 8),
        Glyph::Stopped => ("■", 4),
        Glyph::Idle if active => ("●", theme::PRIMARY),
        Glyph::Idle => ("○", 3),
    }
}
fn short(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
/// Threads in tree order: each project's roots by number, children below.
fn tree(rows: &[ThreadRow]) -> Vec<(&ThreadRow, String)> {
    fn walk<'a>(
        rows: &'a [ThreadRow],
        node: &'a ThreadRow,
        prefix: &str,
        out: &mut Vec<(&'a ThreadRow, String)>,
        guard: usize,
    ) {
        let kids: Vec<&ThreadRow> = rows
            .iter()
            .filter(|r| r.parent == Some(node.number) && r.number != node.number)
            .collect();
        for (i, k) in kids.iter().enumerate() {
            let last = i + 1 == kids.len();
            out.push((k, format!("{prefix}{}", if last { "└ " } else { "├ " })));
            if guard < 6 {
                let deeper = format!("{prefix}{}", if last { "  " } else { "│ " });
                walk(rows, k, &deeper, out, guard + 1);
            }
        }
    }
    let mut out = vec![];
    for root in rows
        .iter()
        .filter(|r| r.parent.is_none_or(|p| !rows.iter().any(|o| o.number == p)))
    {
        out.push((root, String::new()));
        walk(rows, root, "", &mut out, 0);
    }
    out
}
fn paint(f: &mut Frame, area: Rect, p: &theme::Palette, focused: bool, bg: usize) {
    f.render_widget(Clear, area);
    f.render_widget(Block::default().style(Style::default().bg(p[bg])), area);
    let edge = if area.x == 0 {
        area.x + area.width - 1
    } else {
        area.x
    };
    for y in area.y..area.y + area.height {
        f.render_widget(
            Span::styled(
                "│",
                Style::default().fg(p[if focused { theme::PRIMARY } else { 3 }]),
            ),
            Rect::new(edge, y, 1, 1),
        );
    }
}
fn inner(area: Rect) -> Rect {
    if area.x == 0 {
        Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(3),
            area.height,
        )
    } else {
        Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(3),
            area.height,
        )
    }
}
/// Threads of other open sessions in tree order, a session at a time.
fn trees(others: &[ThreadRow]) -> Vec<(&ThreadRow, String)> {
    let mut out = vec![];
    let mut start = 0;
    while start < others.len() {
        let session = &others[start].session;
        let end = others[start..]
            .iter()
            .position(|t| &t.session != session)
            .map_or(others.len(), |n| start + n);
        out.extend(tree(&others[start..end]));
        start = end;
    }
    out
}
pub fn draw_left(
    f: &mut Frame,
    area: Rect,
    side: &mut Side,
    inbox: &[InboxRow],
    threads: &[ThreadRow],
    others: &[ThreadRow],
    p: &theme::Palette,
) {
    let focused = side.focus == Pane::Left;
    // Raised, as opencode's session tab rail, so its pulses blend over a known color.
    paint(f, area, p, focused, 1);
    let pane = area;
    let area = inner(area);
    let w = usize::from(area.width);
    // Rows, cursor and pulses span the pane but for its edge line.
    let full = usize::from(pane.width.saturating_sub(1));
    let style = |i: usize| Style::default().fg(p[i]);
    let now = Instant::now();
    side.motion
        .retain(|id, _| threads.iter().chain(others).any(|t| &t.id == id));
    for t in threads.iter().chain(others) {
        side.motion
            .entry(t.id.clone())
            .or_insert_with(|| Motion::new(t))
            .update(t, now);
    }
    let text = anim::text(p);
    let mut lines: Vec<(Line<'static>, Option<Target>)> = vec![];
    lines.push((
        Line::from(vec![
            Span::styled("Inbox", style(theme::PRIMARY).bold()),
            Span::styled(
                if inbox.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", inbox.len())
                },
                style(4),
            ),
        ]),
        None,
    ));
    if inbox.is_empty() {
        lines.push((Line::styled("  Nothing needs you", style(3)), None));
    }
    for (i, row) in inbox.iter().enumerate() {
        let (mark, color) = match row.kind {
            Kind::Approval => ("⚠", 10),
            Kind::Gate => ("⚑", 10),
            Kind::Proposal => ("?", theme::SECONDARY),
            Kind::Done => ("✓", 11),
            Kind::Failed => ("✗", 8),
        };
        let number = match (&row.session, row.number) {
            // Another session's request: named by its session.
            (Some(s), Some(n)) => {
                let l = others
                    .iter()
                    .find(|t| t.number == n && t.session.as_ref() == Some(s))
                    .map_or(n.to_string(), |t| t.label.clone());
                format!("{s} #{l} ")
            }
            (None, Some(n)) => {
                let l = threads
                    .iter()
                    .find(|t| t.number == n)
                    .map_or(n.to_string(), |t| t.label.clone());
                format!("#{l} ")
            }
            (_, None) => String::new(),
        };
        lines.push((
            Line::from(vec![
                Span::styled(format!(" {mark} "), style(color)),
                Span::styled(number.clone(), style(4)),
                Span::styled(
                    ui::fit(&row.text, w.saturating_sub(4 + number.len())),
                    style(5),
                ),
            ]),
            Some(Target::Inbox(i)),
        ));
    }
    lines.push((Line::default(), None));
    lines.push((
        Line::from(vec![
            Span::styled("Recents", style(theme::PRIMARY).bold()),
            Span::styled(format!(" · {}", threads.len() + others.len()), style(4)),
        ]),
        None,
    ));
    // This window's session first, then every other session open here, as
    // T3 Code lists every project's threads in one sidebar.
    let mut order = tree(threads);
    order.extend(trees(others));
    let projects: Vec<PathBuf> = {
        let mut seen: Vec<PathBuf> = vec![];
        for (t, _) in &order {
            if !seen.contains(&t.project) {
                seen.push(t.project.clone());
            }
        }
        seen
    };
    // Project headers only when Recents spans several projects; the right
    // pane names the open thread's project anyway.
    let grouped = projects.len() > 1;
    for project in &projects {
        let running = threads
            .iter()
            .chain(others)
            .filter(|t| &t.project == project && t.glyph == Glyph::Running)
            .count();
        if grouped {
            lines.push((
                Line::from(vec![
                    Span::styled(short(project), style(theme::SECONDARY).bold()),
                    Span::styled(
                        if running > 0 {
                            format!(" · {running} working")
                        } else {
                            String::new()
                        },
                        style(4),
                    ),
                ]),
                None,
            ));
        }
        for (t, branch) in order.iter().filter(|(t, _)| &t.project == project) {
            let (mut mark, color) = glyph(t.glyph, t.active);
            let mut color = p[color];
            if let Some(m) = side.motion.get(&t.id) {
                // The marker, as opencode's tab indicator: the spinner while
                // it works, brightened as the sweep passes under it; the dot
                // of unread work, easing out once read; a flash at each change.
                let cell = 1 + branch.chars().count();
                let ignition = m.ignition.value();
                let dot = m.unread.value();
                if t.busy && !t.attention {
                    mark = t.started.map_or_else(spinner, anim::spinner);
                    let level = m.pulse.level_at(cell, full);
                    color = lift(p[t.lane.color()], text, ignition.max(0.35 * level));
                } else if dot > 0.0 && !t.attention {
                    mark = "•";
                    color = p[if t.unread == Some(true) {
                        8
                    } else {
                        theme::PRIMARY
                    }];
                    if t.unread.is_none() {
                        // Brighten through the first fifth, then dissolve into the row.
                        let flash = (1.0 - (dot - 0.8).abs() / 0.2).max(0.0);
                        let hue = p[m.hue];
                        color = match (anim::rgb(hue), anim::rgb(p[1])) {
                            (Some(h), Some(bg)) => {
                                let lit = text.map_or(h, |t| anim::tint(h, t, flash * 0.3));
                                anim::color(anim::tint(bg, lit, (dot / 0.8).min(1.0)), hue)
                            }
                            _ => hue,
                        };
                    }
                } else {
                    color = lift(color, text, ignition);
                }
            }
            let right = match (t.glyph, t.elapsed) {
                (Glyph::Running, Some(d)) => ui::clock(d),
                (Glyph::Queued, _) => "queued".into(),
                _ => String::new(),
            };
            let who = if t.agent.is_empty() {
                String::new()
            } else {
                format!(" {}", t.agent)
            };
            // Another session's thread carries its session's name.
            let number = match &t.session {
                Some(s) => format!("{s} #{} ", t.label),
                None => format!("#{} ", t.label),
            };
            let named = t.session.as_ref().map_or(0, |s| s.chars().count() + 1);
            let left_w = 4 + named + branch.chars().count() + who.chars().count() + right.len() + 1;
            let title_w = w.saturating_sub(left_w + 1);
            let mut spans = vec![
                Span::styled(branch.clone(), style(3)),
                Span::styled(format!("{mark} "), Style::default().fg(color)),
                Span::styled(
                    number,
                    style(if t.active { theme::PRIMARY } else { 4 }).bold(),
                ),
                Span::styled(
                    ui::fit(&t.title, title_w),
                    if t.active { style(5).bold() } else { style(5) },
                ),
                Span::styled(who, style(t.lane.color())),
            ];
            let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
            if !right.is_empty() {
                spans.push(Span::raw(" ".repeat(w.saturating_sub(used + right.len()))));
                spans.push(Span::styled(right, style(4)));
            }
            let target = match &t.session {
                Some(s) => Target::Elsewhere(s.clone(), t.number),
                None => Target::Thread(t.number),
            };
            lines.push((Line::from(spans), Some(target)));
        }
        lines.push((Line::default(), None));
    }
    side.targets = lines.iter().filter_map(|l| l.1.clone()).collect();
    side.cursor = side.cursor.min(side.targets.len().saturating_sub(1));
    let keys: &[&str] = if focused {
        &[
            "enter open  p paste result",
            "x stop  d dismiss  esc back",
            "X clear the whole pane",
        ]
    } else {
        &["space h focus"]
    };
    let room = usize::from(area.height.saturating_sub(keys.len() as u16 + 1));
    let selected_line = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.1.is_some())
        .nth(side.cursor)
        .map_or(0, |(i, _)| i);
    let skip = (selected_line + 1).saturating_sub(room);
    for (i, (line, target)) in lines.into_iter().skip(skip).take(room).enumerate() {
        let r = Rect::new(area.x, area.y + i as u16, area.width, 1);
        let on = focused && target.is_some() && side.targets.get(side.cursor) == target.as_ref();
        let row = Rect::new(pane.x, r.y, full as u16, 1);
        if on {
            f.render_widget(Block::default().style(Style::default().bg(p[2])), row);
        }
        // A working thread's pulse, as opencode's tab: sweeps while it runs,
        // a flash when it starts or stops, then a glow until you look.
        let motion = match &target {
            Some(Target::Thread(n)) => threads
                .iter()
                .find(|t| t.number == *n)
                .and_then(|t| side.motion.get(&t.id)),
            Some(Target::Elsewhere(s, n)) => others
                .iter()
                .find(|t| t.number == *n && t.session.as_ref() == Some(s))
                .and_then(|t| side.motion.get(&t.id)),
            _ => None,
        };
        let base = p[if on { 2 } else { 1 }];
        if let (Some(m), Some(bg), Some(text)) = (motion, anim::rgb(base), text) {
            let glow = anim::tint(
                bg,
                anim::rgb(p[m.hue]).unwrap_or(text),
                0.45 * m.glow.value(),
            );
            let tints = anim::Tints {
                background: bg,
                running: anim::tint(bg, text, 0.25),
                glow,
                flash: anim::tint(bg, text, 0.7),
                completion: glow,
            };
            if let Some(cells) = m.pulse.row(full, &tints, anim::GLOW_TAIL, Some(8.0)) {
                let buf = f.buffer_mut();
                for (x, c) in cells.into_iter().enumerate() {
                    if let Some(cell) = buf.cell_mut((row.x + x as u16, row.y)) {
                        cell.set_bg(anim::color(c, base));
                    }
                }
            }
        }
        f.render_widget(line, r);
    }
    for (i, k) in keys.iter().enumerate() {
        f.render_widget(
            ui::hint(k, p, None),
            Rect::new(
                area.x,
                area.y + area.height - (keys.len() - i) as u16,
                area.width,
                1,
            ),
        );
    }
}
/// What the right pane shows about the open thread.
pub struct Info<'a> {
    pub app: &'a App,
    pub history: &'a [engine::Turn],
    pub title: String,
    pub threads: &'a [ThreadRow],
    pub slot: Option<usize>,
    /// The instructions that go ahead of this thread's prompts: "shared +
    /// project" (instructions::line).
    pub instructions: Option<String>,
}
pub fn draw_right(f: &mut Frame, area: Rect, side: &mut Side, i: Info, p: &theme::Palette) {
    let focused = side.focus == Pane::Right;
    paint(f, area, p, focused, 0);
    let area = inner(area);
    let w = usize::from(area.width);
    let style = |c: usize| Style::default().fg(p[c]);
    let a = i.app;
    let mut lines: Vec<Line<'static>> = vec![];
    lines.push(Line::styled(ui::fit(&i.title, w), style(5).bold()));
    let mut place = vec![format!("#{}", a.tab)];
    if !a.session.is_empty() {
        place.insert(0, a.session.clone());
    }
    if !a.project.as_os_str().is_empty() {
        place.push(harness::short(&a.project));
    }
    lines.push(Line::styled(ui::fit(&place.join(" · "), w), style(4)));
    lines.push(Line::default());
    let harness = a.route.label();
    lines.push(Line::from(vec![
        Span::styled(a.lane.label(), style(a.lane.color()).bold()),
        Span::styled(format!(" · {harness}"), style(5)),
    ]));
    let model = match &a.gateway {
        Some(g) => format!("{} via {}", g.model, g.name),
        None => a.running_model(),
    };
    lines.push(Line::styled(ui::fit(&model, w), style(4)));
    let mut effort = vec![
        Span::styled("effort ", style(4)),
        Span::styled(
            a.effort.clone().unwrap_or_else(|| "default".into()),
            if a.effort.is_some() {
                style(theme::SECONDARY).bold()
            } else {
                style(5)
            },
        ),
    ];
    if w >= 26 {
        effort.push(Span::raw("  "));
        effort.extend(ui::hint("ctrl+t cycle", p, None).spans);
    }
    lines.push(Line::from(effort));
    if !a.agent.is_empty() {
        lines.push(Line::from(vec![
            Span::styled(format!("@{}", a.agent), style(theme::SECONDARY)),
            Span::styled(
                i.slot.map(|s| format!(" · boot #{s}")).unwrap_or_default(),
                style(4),
            ),
            Span::styled(
                a.parent
                    .map(|n| format!(" · subagent of #{n}"))
                    .unwrap_or_default(),
                style(4),
            ),
        ]));
    }
    if a.skip && a.lane != Lane::Plan {
        lines.push(Line::styled("⚠ skipping permission prompts", style(9)));
    }
    if let Some(set) = &i.instructions {
        lines.push(Line::from(vec![
            Span::styled("✎ ", style(theme::SECONDARY)),
            Span::styled("instructions ", style(4)),
            Span::styled(ui::fit(set, w.saturating_sub(15)), style(5)),
        ]));
    }
    let mut heads: Vec<(usize, &'static str)> = vec![];
    let mut section = |lines: &mut Vec<Line<'static>>, name: &'static str, extra: String| {
        lines.push(Line::default());
        heads.push((lines.len(), name));
        let open = !side.folded.contains(name);
        lines.push(Line::from(vec![
            Span::styled(if open { "▼ " } else { "▶ " }, style(3)),
            Span::styled(name, style(theme::SECONDARY).bold()),
            Span::styled(extra, style(4)),
        ]));
        open
    };
    // Context, cost and speed, as opencode's sidebar.
    if section(&mut lines, "Context", String::new()) {
        let t = &a.totals;
        let context = a.last.context.or(t.context);
        let window = a.last.window.or(t.window);
        lines.push(Line::from(match (context, window) {
            (Some(c), Some(win)) if win > 0 => vec![
                Span::styled(format!("{} tokens", ui::count(c)), style(5)),
                Span::styled(
                    format!(" · {}% used", (c * 100 / win).min(100)),
                    style(if c * 100 / win >= 80 { 10 } else { 4 }),
                ),
            ],
            (Some(c), _) => vec![Span::styled(format!("{} tokens", ui::count(c)), style(5))],
            _ => vec![Span::styled("no turns yet", style(3))],
        }));
        if t.input + t.output > 0 {
            lines.push(Line::styled(
                format!(
                    "{} in · {} out · {} cached",
                    ui::count(t.input),
                    ui::count(t.output),
                    ui::count(t.cache)
                ),
                style(4),
            ));
        }
        if let Some(cost) = t.cost {
            lines.push(Line::styled(format!("${cost:.2} spent"), style(5)));
        }
        let live = a.run.as_ref().and_then(|r| r.stats.rate);
        if let Some(rate) = live.or(a.last.rate) {
            let mut spans = vec![Span::styled(format!("{rate:.0} tok/s"), style(5))];
            if live.is_some()
                && let Some(t) = a.started
            {
                spans.push(Span::styled(
                    format!(" · {}", ui::clock(t.elapsed())),
                    style(4),
                ));
            }
            lines.push(Line::from(spans));
        }
    }
    // This thread's family: subagents and what they are doing.
    let root = {
        let mut n = a.tab;
        let mut guard = 0;
        while let Some(parent) = i
            .threads
            .iter()
            .find(|t| t.number == n)
            .and_then(|t| t.parent)
            && guard < 8
        {
            n = parent;
            guard += 1;
        }
        n
    };
    let family: Vec<(&ThreadRow, String)> = {
        let order = tree(i.threads);
        let start = order.iter().position(|(t, _)| t.number == root);
        match start {
            Some(s) => order[s..]
                .iter()
                .enumerate()
                .take_while(|(k, (t, b))| *k == 0 || !b.is_empty() || t.number == root)
                .map(|(_, x)| (x.0, x.1.clone()))
                .collect(),
            None => vec![],
        }
    };
    let busy = family
        .iter()
        .filter(|(t, _)| t.glyph == Glyph::Running)
        .count();
    let natives: Vec<&(String, bool)> = i
        .threads
        .iter()
        .filter(|t| t.active)
        .flat_map(|t| &t.natives)
        .collect();
    if (family.len() > 1 || !natives.is_empty())
        && section(
            &mut lines,
            "Agents",
            if busy > 0 {
                format!(" · {busy} running")
            } else {
                String::new()
            },
        )
    {
        for (t, branch) in &family {
            lines.push(agent_line(t, branch, w, p));
            if t.active {
                // Started by the harness itself: shown, not steerable.
                for (what, done) in &natives {
                    lines.push(Line::from(vec![
                        Span::styled(format!("{branch}  ↳ "), style(3)),
                        Span::styled(
                            if *done { "✓ " } else { spinner() },
                            style(if *done { 11 } else { theme::SECONDARY }),
                        ),
                        Span::styled(
                            ui::fit(
                                &format!(" {what}"),
                                w.saturating_sub(branch.chars().count() + 7),
                            ),
                            style(4),
                        ),
                    ]));
                }
            }
        }
    }
    // Everything running anywhere, with its model.
    let running: Vec<&ThreadRow> = i
        .threads
        .iter()
        .filter(|t| matches!(t.glyph, Glyph::Running | Glyph::Queued | Glyph::Approval))
        .collect();
    if !running.is_empty() && section(&mut lines, "Running", format!(" · {}", running.len())) {
        for t in running {
            lines.push(agent_line(t, "", w, p));
        }
    }
    let plan = &a.board.data.plan;
    if !plan.is_empty() {
        let done = plan.iter().filter(|c| c.state == "completed").count();
        if section(&mut lines, "Todo", format!(" · {done}/{}", plan.len())) {
            for c in plan.iter().take(12) {
                let (mark, color) = match c.state.as_str() {
                    "completed" => ("✓", 11),
                    "in_progress" => ("◐", theme::PRIMARY),
                    "blocked" => ("✗", 8),
                    _ => ("○", 3),
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("{mark} "), style(color)),
                    Span::styled(
                        ui::fit(&c.title, w.saturating_sub(2)),
                        style(if c.state == "completed" { 4 } else { 5 }),
                    ),
                ]));
            }
        }
    }
    if a.lane != Lane::Docs
        && let Some(latest) = a.docs.latest()
        && section(&mut lines, "Docs", String::new())
    {
        for row in ui::rows(latest, area.width).into_iter().take(3) {
            lines.push(Line::styled(row, style(4)));
        }
        lines.push(ui::hint("ctrl+x d open the docs lane", p, None));
    }
    if i.history.is_empty() && a.agent.is_empty() && lines.len() < 8 {
        lines.push(Line::default());
        lines.push(ui::hint("space l focus  enter fold", p, None));
    }
    side.section = side.section.min(heads.len().saturating_sub(1));
    // The last row is koyori's own: name and version.
    let room = usize::from(area.height.saturating_sub(1));
    let used = lines.len().min(room);
    for (n, line) in lines.into_iter().take(room).enumerate() {
        let r = Rect::new(area.x, area.y + n as u16, area.width, 1);
        if focused && heads.get(side.section).is_some_and(|h| h.0 == n) {
            f.render_widget(Block::default().style(Style::default().bg(p[2])), r);
        }
        f.render_widget(line, r);
    }
    side.targets_right = heads.iter().map(|h| h.1).collect();
    let bottom = area.y + area.height.saturating_sub(1);
    // Koyori herself sits above the name when the pane has the room, unless
    // the empty thread's home screen already shows her.
    let home = i.history.is_empty() && a.lane != Lane::Docs && a.mode != Mode::Help;
    if !home && let Some(rows) = art::fit(area.width, ((room - used) as u16).saturating_sub(2)) {
        let top = bottom - rows.len() as u16;
        let left = area.x + area.width.saturating_sub(art::width(&rows)) / 2;
        for (i, row) in rows.iter().enumerate() {
            f.render_widget(
                Span::styled(*row, style(theme::PRIMARY)),
                Rect::new(left, top + i as u16, area.width, 1),
            );
        }
    }
    f.render_widget(
        Line::from(vec![
            Span::styled("koyori", style(theme::PRIMARY).bold()),
            Span::styled(format!(" v{}", env!("CARGO_PKG_VERSION")), style(4)),
        ])
        .right_aligned(),
        Rect::new(area.x, bottom, area.width, 1),
    );
}
fn agent_line(t: &ThreadRow, branch: &str, w: usize, p: &theme::Palette) -> Line<'static> {
    let style = |c: usize| Style::default().fg(p[c]);
    let (mark, color) = glyph(t.glyph, t.active);
    let who = if t.agent.is_empty() {
        t.model.clone()
    } else {
        format!("{} · {}", t.agent, t.model)
    };
    let tail = match (t.glyph, t.elapsed, t.rate) {
        (Glyph::Running, Some(d), Some(r)) => format!("{} {r:.0}/s", ui::clock(d)),
        (Glyph::Running, Some(d), None) => ui::clock(d),
        (Glyph::Queued, ..) => "queued".into(),
        (Glyph::Approval, ..) => "needs you".into(),
        _ => String::new(),
    };
    let head = format!("{branch}{mark} #{} ", t.label);
    let room = w.saturating_sub(head.chars().count() + tail.len() + 1);
    let who = ui::fit(&who, room);
    let pad = w.saturating_sub(head.chars().count() + who.chars().count() + tail.len());
    Line::from(vec![
        Span::styled(branch.to_owned(), style(3)),
        Span::styled(format!("{mark} "), style(color)),
        Span::styled(
            format!("#{} ", t.label),
            style(if t.active { theme::PRIMARY } else { 4 }),
        ),
        Span::styled(who, style(5)),
        Span::raw(" ".repeat(pad)),
        Span::styled(tail, style(4)),
    ])
}
