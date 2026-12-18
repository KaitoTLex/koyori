pub mod transcript;
use super::*;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
pub fn rows(text: &str, width: u16) -> Vec<String> {
    let mut out = vec![];
    let mut line = String::new();
    let mut col = 0;
    for ch in text.chars() {
        let n = ch.width().unwrap_or(0);
        if ch == '\n' || col + n > width as usize {
            out.push(std::mem::take(&mut line));
            col = 0
        }
        if !ch.is_control() {
            line.push(ch);
            col += n
        }
    }
    out.push(line);
    out
}
// Use the same wrap pass for glyphs, byte selections and the terminal cursor.
pub fn layout(v: &vim::Vim, width: u16, selected: Style) -> (Vec<Line<'static>>, usize, u16) {
    let mut lines = vec![Line::default()];
    let mut cursor = (0, 0);
    let mut logical = 0;
    let mut col = 0;
    let span = v.selection();
    let mut previous = None;
    for (i, ch) in v.text().char_indices().chain([(v.text().len(), '\0')]) {
        let n = if ch == '\t' {
            8 - (logical % 8) as u16
        } else {
            ch.width().unwrap_or(0) as u16
        };
        if col + n > width
            || (col == width && n == 0 && i == v.cursor() && matches!(ch, '\n' | '\0'))
        {
            lines.push(Line::default());
            previous = None;
            col = 0;
        }
        if i == v.cursor() {
            cursor = (lines.len() - 1, col);
        }
        let active = span
            .as_ref()
            .is_some_and(|s| i >= s.0 && (i < s.1 || (i == s.1 && s.2)));
        let end = matches!(ch, '\n' | '\0');
        if !end || (active && col < width) {
            let line = lines.last_mut().unwrap();
            if previous != Some(active) {
                line.spans.push(Span::styled(
                    String::new(),
                    if active { selected } else { Style::default() },
                ));
                previous = Some(active);
            }
            let text = line.spans.last_mut().unwrap().content.to_mut();
            if ch == '\t' {
                text.push_str(&"        "[..n as usize]);
            } else {
                text.push(if end { ' ' } else { ch });
            }
        }
        if ch == '\n' {
            lines.push(Line::default());
            previous = None;
            col = 0;
            logical = 0;
        } else {
            col += n;
            logical += usize::from(n);
        }
    }
    (lines, cursor.0, cursor.1)
}
/// Wrap at spaces to `width` cells; overlong words are cut.
pub fn wrap(text: &str, width: u16) -> Vec<String> {
    let width = usize::from(width).max(1);
    let mut out = vec![];
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&fit(word, width));
    }
    out.push(line);
    out
}
/// Cut to `n` cells, marking the cut with an ellipsis.
pub fn fit(s: &str, n: usize) -> String {
    if s.width() <= n {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > n {
            break;
        }
        out.push(c);
        used += w;
    }
    if n > 0 {
        out.push('…');
    }
    out
}
fn span_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}
/// Left and right parts on one row; the right part yields when space runs out.
fn split(f: &mut Frame, area: Rect, left: Vec<Span<'static>>, right: Vec<Span<'static>>) {
    let room = usize::from(area.width);
    let lw = span_width(&left);
    f.render_widget(Line::from(left), area);
    if !right.is_empty() && lw + 2 + span_width(&right) <= room {
        f.render_widget(Line::from(right).right_aligned(), area);
    }
}
/// A popup row: name, what it is, a note on the right.
type Row3 = (String, String, String);
/// Key hints: "key what  key what". Keys get their own color, the rest is muted.
pub fn hint(text: &str, p: &theme::Palette, bg: Option<ratatui::style::Color>) -> Line<'static> {
    let paint = |s: Style| match bg {
        Some(c) => s.bg(c),
        None => s,
    };
    let mut spans = vec![];
    for (i, part) in text.split("  ").filter(|s| !s.is_empty()).enumerate() {
        if i > 0 {
            spans.push(Span::styled("  ", paint(Style::default())));
        }
        let (k, d) = part.trim().split_once(' ').unwrap_or((part.trim(), ""));
        spans.push(Span::styled(
            k.to_owned(),
            paint(Style::default().fg(p[theme::KEY]).bold()),
        ));
        if !d.is_empty() {
            spans.push(Span::styled(
                format!(" {d}"),
                paint(Style::default().fg(p[4])),
            ));
        }
    }
    Line::from(spans)
}
/// opencode's knight-rider scanner, in `color`, as it runs under the prompt
/// while an agent works: its trail and dots fade over the background.
pub fn scanner(since: Instant, p: &theme::Palette, color: usize) -> Vec<Span<'static>> {
    let blends = anim::rgb(p[color]).is_some() && anim::canvas(p).is_some();
    anim::scanner(since)
        .into_iter()
        .map(|(lit, bright, alpha)| {
            let fg = match (blends, lit) {
                (true, _) => anim::translucent(p, p[color], bright, alpha),
                (false, true) => p[color],
                (false, false) => p[3],
            };
            Span::styled(if lit { "■" } else { "⬝" }, Style::default().fg(fg))
        })
        .collect()
}
/// "0:41", "12:05", "1:02:03".
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
/// "45.2k", "1.3M".
pub fn count(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}
/// A bordered, cleared box on the raised surface, centered horizontally in
/// `area`; its content (returned) two cells in from the border, as opencode
/// insets a dialog's.
pub fn dialog(
    f: &mut Frame,
    area: Rect,
    width: u16,
    top: u16,
    height: u16,
    border: Style,
    fill: Style,
) -> Rect {
    let width = width.min(area.width.saturating_sub(2)).max(10);
    let height = height.min(area.height.saturating_sub(top)).max(3);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + top,
        width,
        height,
    );
    f.render_widget(Clear, rect);
    f.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(border)
            .style(fill),
        rect,
    );
    Rect::new(rect.x + 3, rect.y + 1, rect.width - 6, rect.height - 2)
}
/// opencode's prompt box in `area`: a panel a step below the raised surface,
/// its bar `┃` in `bar` on the canvas, and under it an edge of upper half
/// blocks in the panel's color, so the panel ends half a cell down, its bar
/// with `╹`. Without colors only the bar shows, as opencode's transparent one.
pub fn prompt_box(f: &mut Frame, area: Rect, bar: Color, p: &theme::Palette) {
    let panel = theme::prompt(p);
    let body = area.height.saturating_sub(1);
    let rest = area.width.saturating_sub(1);
    f.render_widget(
        Block::default().style(Style::default().fg(p[5]).bg(panel)),
        Rect::new(area.x + 1, area.y, rest, body),
    );
    let canvas = Style::default().bg(p[0]);
    for y in area.y..area.y + body {
        f.render_widget(
            Span::styled("┃", canvas.fg(bar)),
            Rect::new(area.x, y, 1, 1),
        );
    }
    if panel != Color::Reset && area.height > 0 {
        let y = area.y + body;
        f.render_widget(
            Span::styled("╹", canvas.fg(bar)),
            Rect::new(area.x, y, 1, 1),
        );
        f.render_widget(
            Span::styled("▀".repeat(usize::from(rest)), canvas.fg(panel)),
            Rect::new(area.x + 1, y, rest, 1),
        );
    }
}
#[cfg(test)]
pub fn draw(
    f: &mut Frame,
    a: &mut App,
    c: &config::Config,
    session: &str,
    history: &[engine::Turn],
) {
    draw_in(f, a, c, session, history, f.area());
}
pub fn draw_in(
    f: &mut Frame,
    a: &mut App,
    c: &config::Config,
    session: &str,
    history: &[engine::Turn],
    area: Rect,
) {
    let _ = session;
    let (_, colors) = theme::resolve(c, &a.editor);
    let tone = |i: usize| colors[i];
    let style = |i| Style::default().fg(tone(i));

    let (w, h) = (area.width, area.height);
    a.card.visible = false;
    a.shown = false;
    f.render_widget(Block::default().style(style(5).bg(tone(0))), area);
    if a.mode == Mode::Terminal || (a.mode == Mode::Confirm && a.previous == Mode::Terminal) {
        a.draw_terminal(f, style(theme::PRIMARY).bold(), style(4));
        if a.mode == Mode::Confirm {
            confirm(
                f,
                a,
                Rect::new(area.x + 2, area.y, w.saturating_sub(4), h.saturating_sub(2)),
                false,
                &colors,
            );
        }
        return;
    }
    // The overseers board takes the window, a menu opened from it over it.
    if a.board_shown() {
        let vimish = a.vim_profile();
        overseers::draw(f, area, &mut a.overseers, &colors, vimish, &a.notice);
        if !a.panes {
            modal(f, a, c, area);
        }
        return;
    }
    if h < 12 || w < 32 {
        f.render_widget("Resize · Ctrl-C twice quits", area);
        return;
    }
    let x = if w > 108 { (w - 104) / 2 } else { 2 };
    let width = w - 2 * x;
    let x = x + area.x;
    let rect = |y| Rect::new(x, area.y + y, width, 1);
    let hint_style = style(4);
    let accent = style(theme::PRIMARY).bold();
    if a.mode == Mode::Board {
        a.board
            .draw(f, accent, hint_style, &a.notice, a.total_pending);
        if let Some((flags, _)) = a
            .front()
            .and_then(|r| r.detail.strip_prefix("Gate: ")?.split_once(" | "))
        {
            f.render_widget(
                Line::styled(
                    format!("Esc :review | {flags}                     "),
                    accent,
                ),
                Rect::new(1, 1, w - 2, 1),
            );
        }
        return;
    }
    if a.mode == Mode::Files {
        a.draw_files(f, accent, hint_style);
        return;
    }
    if matches!(a.mode, Mode::Diff | Mode::Projects | Mode::Fork) {
        let diff = a.mode == Mode::Diff;
        f.render_widget(
            Line::styled(
                if diff {
                    format!("Diff {} · 1 turn 2 log 3 local 4 base", a.scope)
                } else if a.mode == Mode::Fork {
                    "Fork · confirm destination".into()
                } else {
                    "Projects · worktrees".into()
                },
                accent,
            ),
            rect(1),
        );
        let mut lines = Vec::new();
        a.hunks.clear();
        for l in a.panel.lines() {
            let token = match l.as_bytes().first() {
                Some(b'+') => 11,
                Some(b'-') => 8,
                Some(b'@') => {
                    a.hunks.push(lines.len());
                    13
                }
                _ => 5,
            };
            for s in rows(l, width) {
                lines.push(Line::styled(s, style(token)))
            }
        }
        let room = (h - 5) as usize;
        a.shown = a.mode == Mode::Fork && a.offset.saturating_add(room) >= lines.len();
        a.offset = a.offset.min(lines.len().saturating_sub(1));
        for (i, line) in lines.into_iter().skip(a.offset).take(room).enumerate() {
            f.render_widget(line, rect(3 + i as u16))
        }
        f.render_widget(
            hint(
                match a.mode {
                    Mode::Fork if a.shown => "y create  enter/n/esc cancel",
                    Mode::Fork => "j review to the end  esc cancel",
                    Mode::Projects => "j/k scroll  esc back  :worktree  :recover",
                    _ => "j/k scroll  [/] hunk  1-4 scope  esc back",
                },
                &colors,
                None,
            ),
            rect(h - 1),
        );
        return;
    }
    if matches!(a.mode, Mode::Review | Mode::Decision(_)) {
        let Some(r) = a.front() else { return };
        let allow = r.allow;
        let text = r.detail.clone();
        // A card as opencode's permission prompt: the request after its
        // title and a blank row, the keys at the bottom.
        let inner = card(
            f,
            Rect::new(x, area.y, width, h),
            colors[theme::PRIMARY],
            &colors,
        );
        let rect = |y: u16| Rect::new(inner.x, inner.y + y, inner.width, 1);
        let room = usize::from(inner.height - 5);
        let pages = text.len().div_ceil(room * usize::from(inner.width));
        if a.card.size != (w, h) {
            a.card.page = 0;
            a.card.size = (w, h);
            a.mode = Mode::Review
        }
        let page = a.card.page;
        a.card.reviewed = page + 1 == pages;
        a.card.visible = true;
        f.render_widget(
            Line::styled(
                format!("{} request {}/{pages}", a.route.label(), page + 1),
                accent,
            ),
            rect(0),
        );
        for (i, line) in text
            .as_bytes()
            .chunks(usize::from(inner.width))
            .skip(page * room)
            .take(room)
            .enumerate()
        {
            f.render_widget(std::str::from_utf8(line).unwrap(), rect(2 + i as u16))
        }
        let label = match a.mode {
            Mode::Decision(true) => "y allow once  n back",
            Mode::Decision(false) => "y decline  n back",
            _ if !allow => "X decline  (allowing is restricted here)",
            _ if a.card.reviewed => "A allow once  X decline",
            _ => "j read on  X decline",
        };
        f.render_widget(hint(label, &colors, None), rect(inner.height - 2));
        f.render_widget(
            hint("j/k pages  r draft a reply  esc back", &colors, None),
            rect(inner.height - 1),
        );
        return;
    }
    if a.mode == Mode::Question {
        ask_card(f, a, Rect::new(x, area.y, width, h), &colors);
        return;
    }

    // The conversation: transcript, one prompt box, one footer row.
    let vimish = a.vim_profile();
    let leader = if a.spaced || vimish {
        "space"
    } else if a.mode == Mode::Draft {
        "ctrl+x"
    } else {
        "space"
    };
    let live = history.last().is_some_and(|t| t.state == "running");
    let lane = a.lane;
    // The prompt's text after its bar and padding, as opencode's: two cells
    // each side, one under 44 columns.
    let pad = if w < 44 { 1 } else { 2 };
    let text_x = x + 1 + pad;
    let inner = width - 1 - 2 * pad;
    let (draft, row, col) = layout(&a.draft, inner, style(5).bg(tone(2)).underlined());
    let count = draft.len().clamp(1, 4).min((h - 10) as usize);
    a.draft.set_rows(count);
    if std::mem::take(&mut a.center) {
        a.draft_top = row.saturating_sub(count / 2);
    }
    let first = a.draft_top.clamp(
        (row + 1).saturating_sub(count),
        row.min(draft.len() - count),
    );
    a.draft_top = first;
    // A padding row, the draft, a gap (on screens of 24 rows or more), the
    // info row and the half-cell bottom edge.
    let gap = u16::from(h >= 24);
    let box_h = count as u16 + 3 + gap;
    let docked = h - 1 - box_h;
    let empty = history.is_empty() && a.mode != Mode::Help && lane != input::Lane::Docs;
    // An empty thread centers Koyori, the name and the prompt, as opencode's home does.
    let art = empty
        .then(|| art::fit(width.saturating_sub(2), h.saturating_sub(box_h + 8)))
        .flatten();
    let art_h = art.as_ref().map_or(0, |a| a.len() as u16 + 1);
    let y = if empty {
        let group = art_h + 5 + box_h;
        ((h - 1).saturating_sub(group) / 2 + art_h + 5).min(docked)
    } else {
        docked
    };

    // Status row: only what is not already obvious.
    let mut status = vec![];
    if a.route != Provider::Fake && a.rules.configured() {
        status.push(a.rules.bar());
    }
    if a.tabs > 1 && !a.panes {
        status.push(format!("thread {}/{}", a.tab, a.tabs));
    }
    if a.other_running > 0 && !a.panes {
        status.push(format!("{} working in background", a.other_running));
    }
    // Other sessions open in this koyori are on no pane.
    let busy: Vec<&(String, usize, usize)> =
        a.sessions.iter().skip(1).filter(|s| s.1 > 0).collect();
    match busy[..] {
        [] => (),
        [(name, n, _)] => status.push(format!("{n} working in {name}")),
        _ => status.push(format!(
            "{} working in {} sessions",
            busy.iter().map(|s| s.1).sum::<usize>(),
            busy.len()
        )),
    }
    if !a.attention.is_empty() {
        status.push(a.attention.clone());
    }
    let inbox = a.board.data.inbox.len() + a.approvals();
    if inbox > 0 && !a.panes {
        status.push(format!("inbox {inbox}"));
    }
    if matches!(a.checkpoint.as_str(), "failed" | "incomplete") {
        status.push(format!("git checkpoint {}", a.checkpoint));
    }
    if a.board.data.unseen > 0 && !live && !a.panes {
        status.push(format!("{} new in activity", a.board.data.unseen));
    }
    if !status.is_empty() {
        split(
            f,
            rect(0),
            vec![Span::styled(
                fit(&status.join(" · "), width as usize),
                hint_style,
            )],
            if a.tabs > 1 && !a.panes {
                hint("gt next", &colors, None).spans
            } else {
                vec![]
            },
        );
    }

    let top = 1;
    let room = usize::from((y - 1).saturating_sub(top));
    a.page = room;
    if a.mode == Mode::Help {
        let lines = help(c, leader, width, vimish, &colors);
        for (i, line) in lines.into_iter().take(room).enumerate() {
            f.render_widget(line, rect(top + i as u16));
        }
    } else if lane == input::Lane::Docs {
        f.render_widget(
            Line::from(vec![
                Span::styled("Docs", style(theme::DOCS).bold()),
                Span::styled(format!(" · {}", a.docs.page()), style(5)),
            ]),
            rect(top),
        );
        f.render_widget(
            Line::styled(fit(&a.docs.status(), usize::from(width)), hint_style),
            rect(top + 1),
        );
        f.render_widget(
            hint(
                "esc then  1-4 page  j/k scroll  [/] file link  e open it  z depth",
                &colors,
                None,
            ),
            rect(top + 2),
        );
        for (i, line) in a
            .docs
            .rows(history, width, room.saturating_sub(4))
            .into_iter()
            .enumerate()
        {
            f.render_widget(Line::styled(line, style(5)), rect(top + 4 + i as u16));
        }
    } else if empty {
        let configured = (a.route == Provider::Claude)
            .then_some(c.claude.path.as_deref())
            .flatten();
        let tagline = match (a.route, harness::find(a.route.name(), configured)) {
            (Provider::Fake, _) => "Fake harness · offline demo · /model to switch".into(),
            (Provider::Direct, _) => format!("Direct · {}", direct::glance().1),
            (p, Some(path)) => format!("{} · {}", p.label(), harness::short(&path)),
            (p, None) => format!("{} isn't installed · /connect", p.label()),
        };
        if let Some(rows) = art.filter(|_| y >= art_h + 6) {
            let left = x + width.saturating_sub(art::width(&rows)) / 2;
            for (i, row) in rows.iter().enumerate() {
                f.render_widget(
                    Span::styled(*row, style(theme::PRIMARY)),
                    Rect::new(left, area.y + y - 5 - art_h + i as u16, width, 1),
                );
            }
        }
        if y >= 6 {
            f.render_widget(
                Line::from(vec![
                    Span::styled("koyo", style(theme::PRIMARY).bold()),
                    Span::styled("ri", style(theme::SECONDARY).bold()),
                ])
                .centered(),
                rect(y - 5),
            );
            f.render_widget(
                Line::styled(fit(&tagline, width as usize), hint_style).centered(),
                rect(y - 3),
            );
            f.render_widget(
                hint(
                    if vimish {
                        if width < 64 {
                            "esc normal  tab lanes"
                        } else {
                            "esc then space menu  tab build/plan/docs  @agent dispatch"
                        }
                    } else if width < 64 {
                        "tab lanes  ctrl+p commands"
                    } else if width < 80 {
                        "tab build/plan/docs  @agent dispatch  ctrl+p commands"
                    } else {
                        "tab build/plan/docs  ctrl+t effort  @agent dispatch  ctrl+p commands"
                    },
                    &colors,
                    None,
                )
                .centered(),
                rect(y - 2),
            );
        }
    } else {
        let lines = a
            .transcript
            .window(history, width, room, &colors, &mut a.scroll);
        for (i, line) in lines.into_iter().take(room).enumerate() {
            f.render_widget(line, rect(top + i as u16))
        }
    }

    // Banner right above the prompt: a pending approval or question is the one thing to see.
    if let Some(r) = a
        .front()
        .filter(|_| matches!(a.mode, Mode::Normal | Mode::Draft))
    {
        let text = match &r.sheet {
            Some(s) => format!("{} asks · {} · ", a.route.label(), s.headline()),
            None => format!("Approval needed · {} · ", r.summary()),
        };
        let keys = format!("{leader} r");
        f.render_widget(
            Line::from(vec![
                Span::styled(
                    fit(&text, usize::from(width).saturating_sub(keys.len())),
                    style(10).bold(),
                ),
                Span::styled(keys, style(theme::KEY).bold()),
            ]),
            rect(y - 1),
        );
    }

    // The prompt box, as opencode's: a panel a step below the raised surface,
    // its bar in the lane's color on the canvas, ending in a half-cell edge.
    prompt_box(
        f,
        Rect::new(x, area.y + y, width, box_h),
        colors[lane.color()],
        &colors,
    );
    for (i, line) in draft.into_iter().skip(first).take(count).enumerate() {
        let text = if a.draft.text().is_empty() {
            Line::styled(
                match lane {
                    input::Lane::Docs => "Ask about what is being built…",
                    _ if live => "Queue a follow-up…",
                    input::Lane::Plan => "What should be planned?",
                    input::Lane::Build => "Ask anything… @agent dispatches a subagent",
                },
                hint_style,
            )
        } else {
            line
        };
        f.render_widget(text, Rect::new(text_x, area.y + y + 1 + i as u16, inner, 1));
    }
    if a.mode == Mode::Draft {
        f.set_cursor_position((text_x + col, area.y + y + 1 + (row - first) as u16))
    }
    let name = match a.route {
        Provider::Direct => "Direct",
        Provider::Claude => "Claude Code",
        Provider::Agy => "Antigravity",
        Provider::Codex => "Codex",
        Provider::Dsh => "DeepSeek Harness",
        Provider::OpenCode => "OpenCode",
        Provider::Fake => "Fake",
    };
    let model = match (a.route, &a.gateway) {
        (Provider::Fake, _) => "offline demo".to_owned(),
        (_, Some(g)) => g.label(),
        _ => a.running_model(),
    };
    let mut info = vec![
        Span::styled(lane.label(), style(lane.color()).bold()),
        Span::styled(format!("  {name}"), style(5)),
        Span::styled(format!(" · {model}"), hint_style),
    ];
    if let Some(e) = &a.effort {
        info.push(Span::styled(
            format!(" · {e}"),
            style(theme::SECONDARY).bold(),
        ));
    }
    if a.skip && lane != input::Lane::Plan {
        info.push(Span::styled("  ⚠ no prompts", style(9)));
    }
    let mut extra = vec![];
    let agent = format!("@{}", a.agent);
    let lead = span_width(&info) + agent.width() + 2 <= usize::from(inner) / 2;
    if !a.agent.is_empty() && lead {
        extra.push(agent);
    }
    if !a.queue.is_empty() {
        extra.push(format!("{} queued", a.queue.len()));
    }
    // Prompts from the overseers board or a script, sent after this turn.
    if !a.waiting.is_empty() {
        extra.push(format!("{} waiting", a.waiting.len()));
    }
    if a.rules.durable_drafts {
        extra.push(
            if a.volatile || a.run.is_some() {
                "Draft:RAM"
            } else {
                "Draft:disk"
            }
            .into(),
        );
    }
    let extra = extra.join(" · ");
    // Narrow prompts drop the model before the draft and queue state.
    if span_width(&info) + extra.width() + 2 > usize::from(inner) {
        info.remove(2);
    }
    split(
        f,
        Rect::new(text_x, area.y + y + count as u16 + 1 + gap, inner, 1),
        info,
        vec![Span::styled(extra, hint_style)],
    );

    // Footer: the working animation or notice on the left, the keys that matter on the right.
    let footer = rect(h - 1);
    let mut left = vec![];
    if matches!(a.mode, Mode::Command | Mode::Search(_)) {
        let prefix = match a.mode {
            Mode::Search(true) => '?',
            Mode::Search(false) => '/',
            _ => ':',
        };
        let line = format!("{prefix}{}", a.line);
        f.set_cursor_position((x + (line.width() as u16).min(width - 1), area.y + h - 1));
        left.push(Span::styled(line, style(5)));
    } else if !a.config_error.is_empty() {
        left.push(Span::styled(
            format!("Config: {}", a.config_error),
            style(8),
        ));
    } else if !a.notice.is_empty() {
        left.push(Span::styled(a.notice.clone(), style(10)));
    } else {
        match a.mode {
            Mode::Normal => left.push(Span::styled("NORMAL", accent)),
            Mode::Draft if a.draft.mode() != vim::Mode::Insert => {
                left.push(Span::styled(a.label().to_uppercase(), accent))
            }
            _ => (),
        }
        if live {
            // One cell in, as opencode sets it.
            left.push(Span::raw(if left.is_empty() { " " } else { "  " }));
            left.extend(scanner(
                a.started.unwrap_or_else(Instant::now),
                &colors,
                lane.color(),
            ));
            left.push(Span::styled("  Working", style(lane.color()).bold()));
            if let Some(t) = a.started {
                left.push(Span::styled(format!(" {}", clock(t.elapsed())), style(5)));
            }
            if let Some(rate) = a.run.as_ref().and_then(|r| r.stats.rate) {
                left.push(Span::styled(format!(" · {rate:.0} tok/s"), hint_style));
            }
            left.push(Span::raw("  "));
            left.extend(hint("ctrl+c interrupt", &colors, None).spans);
        }
    }
    let next = lane.next(false).label().to_lowercase();
    let keys = match a.mode {
        Mode::Command => "tab complete  enter run  esc back".to_owned(),
        Mode::Search(_) => "enter find  esc back".to_owned(),
        Mode::Help => "any key closes".to_owned(),
        Mode::Normal if width < 60 => "i type  space menu".to_owned(),
        Mode::Normal if lane == input::Lane::Docs => "1-4 pages  i ask  tab build".to_owned(),
        Mode::Normal if vimish => "i type  space menu  :q quit".to_owned(),
        Mode::Normal => "i type  space menu  ctrl+p commands".to_owned(),
        Mode::Draft if a.draft.mode() != vim::Mode::Insert && vimish => {
            "i insert  space menu  esc transcript".to_owned()
        }
        Mode::Draft if a.draft.mode() != vim::Mode::Insert => "i insert  esc transcript".to_owned(),
        Mode::Draft if live && vimish => "enter queues  esc normal".to_owned(),
        Mode::Draft if live => "enter queues".to_owned(),
        Mode::Draft if vimish && width < 70 => format!("esc normal  tab {next}"),
        Mode::Draft if vimish => format!("esc normal  tab {next}  enter send"),
        Mode::Draft if width < 70 => format!("tab {next}  ctrl+p commands"),
        Mode::Draft if width < 96 => format!("tab {next}  ctrl+x menu  ctrl+p commands"),
        Mode::Draft => format!("tab {next}  ctrl+t effort  ctrl+x menu  ctrl+p commands"),
        _ => String::new(),
    };
    split(
        f,
        footer,
        left,
        if a.pending.is_empty() {
            hint(&keys, &colors, None).spans
        } else {
            vec![]
        },
    );

    // Overlays, drawn last.
    let popup: Option<(Vec<Row3>, usize)> = a
        .completions()
        .map(|list| {
            (
                list.iter()
                    .map(|(_, name, about)| (format!("/{name}"), about.to_string(), String::new()))
                    .collect(),
                a.slash,
            )
        })
        .or_else(|| a.mentions(c).map(|list| (list, a.mention)));
    if let Some((list, sel)) = popup {
        let n = list.len().min(8).min(usize::from(y.saturating_sub(2)));
        let sel = sel.min(list.len() - 1);
        let skip = (sel + 1).saturating_sub(n);
        let top = y.saturating_sub(n as u16);
        let pane = Rect::new(x, area.y + top, width, n as u16);
        f.render_widget(Clear, pane);
        f.render_widget(Block::default().style(style(5).bg(tone(1))), pane);
        let label_w = list
            .iter()
            .map(|r| r.0.width())
            .max()
            .unwrap_or(8)
            .clamp(8, 20)
            + 2;
        for (i, (name, about, note)) in list.iter().enumerate().skip(skip).take(n) {
            let on = i == sel;
            let bg = if on { tone(2) } else { tone(1) };
            let row = Rect::new(text_x, area.y + top + (i - skip) as u16, inner, 1);
            f.render_widget(
                Block::default().style(Style::default().bg(bg)),
                Rect::new(x + 1, row.y, width - 2, 1),
            );
            // Split borders, as opencode's autocomplete.
            for edge in [x, x + width - 1] {
                f.render_widget(
                    Span::styled("┃", style(3).bg(tone(1))),
                    Rect::new(edge, row.y, 1, 1),
                );
            }
            split(
                f,
                row,
                vec![
                    Span::styled(
                        format!("{name:<label_w$}"),
                        style(if on { theme::PRIMARY } else { 5 }).bold().bg(bg),
                    ),
                    Span::styled(
                        fit(
                            about,
                            usize::from(inner).saturating_sub(label_w + note.width() + 2),
                        ),
                        hint_style.bg(bg),
                    ),
                ],
                vec![Span::styled(
                    note.clone(),
                    style(if note == "ready" { 11 } else { 4 }).bg(bg),
                )],
            );
        }
    }
    if !a.pending.is_empty()
        && a.since
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(180))
    {
        whichkey(f, a, c, Rect::new(x, area.y, width, y), leader, &colors);
    }
    if a.mode == Mode::Confirm {
        confirm(f, a, Rect::new(x, area.y, width, y), live, &colors);
    }
    // With side panes the deck draws dialogs over the whole screen instead.
    if !a.panes {
        modal(f, a, c, Rect::new(area.x, area.y, w, h));
    }
}
/// Menus, the connect form and the Agents screen, centered in `area`.
pub fn modal(f: &mut Frame, a: &App, c: &config::Config, area: Rect) {
    let (_, colors) = theme::resolve(c, &a.editor);
    match a.mode {
        Mode::Menu => {
            if a.previous == Mode::Agents {
                a.draw_agents(f, area, c, &colors);
            }
            draw_menu(f, &a.menu, area, &colors)
        }
        Mode::Form => draw_form(f, &a.form, &a.notice, area, &colors),
        Mode::Agents => a.draw_agents(f, area, c, &colors),
        _ => (),
    }
}
fn whichkey(
    f: &mut Frame,
    a: &App,
    c: &config::Config,
    area: Rect,
    leader: &str,
    p: &theme::Palette,
) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let mut next: Vec<(String, String)> = vec![];
    for (key, action) in c.keys.range(a.pending.clone()..) {
        let Some(rest) = key.strip_prefix(&a.pending) else {
            break;
        };
        let Some(k) = rest.chars().next() else {
            continue;
        };
        let k = k.to_string();
        let about = if rest.len() > 1 {
            match k.as_str() {
                "w" => "+windows".to_owned(),
                "g" => "+go".to_owned(),
                _ => "+more".to_owned(),
            }
        } else {
            menu::describe(*action).to_owned()
        };
        if next.last().is_none_or(|(n, _)| *n != k) {
            next.push((k, about));
        }
    }
    if next.is_empty() {
        return;
    }
    // The leader menu lists the most used first; small screens cut the rest.
    if a.pending == " " {
        const ORDER: &str = "nmA@OhljkbdpcrxioafgteIPXw?q";
        next.sort_by_key(|(k, _)| ORDER.find(k.as_str()).unwrap_or(ORDER.len()));
    }
    let cols = if area.width >= 72 { 2 } else { 1 };
    let per = next.len().div_ceil(cols);
    let height = (per as u16 + 2).min(area.height.saturating_sub(1));
    if height < 3 {
        return;
    }
    let title = match a.pending.strip_prefix(' ') {
        Some("") => format!(" {leader} "),
        Some(rest) => format!(" {leader} {rest} "),
        None => format!(" {} ", a.pending),
    };
    let inner = dialog(
        f,
        area,
        area.width,
        area.height - height,
        height,
        style(3),
        style(5),
    );
    f.render_widget(
        Line::styled(title, style(theme::PRIMARY).bold()),
        Rect::new(inner.x, inner.y - 1, inner.width, 1),
    );
    let colw = inner.width / cols as u16;
    for (i, (k, about)) in next.iter().enumerate() {
        let (col, row) = (i / per, i % per);
        if row as u16 >= inner.height {
            continue;
        }
        f.render_widget(
            Line::from(vec![
                Span::styled(format!("{k:<3}"), style(theme::KEY).bold()),
                Span::styled(fit(about, usize::from(colw).saturating_sub(5)), style(5)),
            ]),
            Rect::new(inner.x + colw * col as u16, inner.y + row as u16, colw, 1),
        );
    }
}
fn confirm(f: &mut Frame, a: &App, area: Rect, live: bool, p: &theme::Palette) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let project = if a.project.as_os_str().is_empty() {
        env::current_dir()
            .map(|d| harness::short(&d))
            .unwrap_or_default()
    } else {
        harness::short(&a.project)
    };
    let (title, body, keys): (String, Vec<String>, &str) = match a.ask {
        input::Ask::Quit => {
            let (running, pending) = a
                .sessions
                .iter()
                .skip(1)
                .fold((0, 0), |(r, p), s| (r + s.1, p + s.2));
            let mut body = vec![format!(
                "Stops {} running turns; {} approvals pending.",
                a.other_running + usize::from(live) + running,
                a.total_pending + pending
            )];
            if a.sessions.len() > 1 {
                body.push(format!(
                    "That includes {} other open session{}.",
                    a.sessions.len() - 1,
                    if a.sessions.len() == 2 { "" } else { "s" }
                ));
            }
            ("Quit?".into(), body, "y quit  n stay")
        }
        input::Ask::Trust => (
            "Trust this folder?".into(),
            match (a.previous, a.route) {
                (Mode::Terminal, _) | (_, Provider::Fake) => vec![
                    project,
                    String::new(),
                    "A local shell will run here with your user's access to files.".into(),
                    "Agents you pick later may also run here.".into(),
                ],
                (_, Provider::Direct) => vec![
                    project,
                    String::new(),
                    "koyori's own agent (Direct) will run here. It reads files, and".into(),
                    "edits files or runs commands when you approve them.".into(),
                ],
                (_, p) => vec![
                    project,
                    String::new(),
                    format!(
                        "{} will run here. It reads files, and edits files or runs",
                        p.label()
                    ),
                    "commands when you approve them (or when its own settings allow).".into(),
                ],
            },
            "y trust  n not now",
        ),
        input::Ask::Install(i) => {
            let k = &harness::KNOWN[i];
            (
                format!("Install {}?", k.label),
                vec![
                    format!("Runs the official installer: {}", k.install),
                    "koyori steps aside while it runs, then comes back.".into(),
                ],
                "y install  n cancel",
            )
        }
        input::Ask::Nuke {
            threads,
            inbox,
            kept,
            open,
        } => (
            "Clear the left pane?".into(),
            vec![
                format!(
                    "Archives {threads} finished thread{} and clears {inbox} inbox notice{}.",
                    if threads == 1 { "" } else { "s" },
                    if inbox == 1 { "" } else { "s" }
                ),
                if open {
                    "This thread goes too; a fresh one opens in its place.".into()
                } else {
                    "This thread stays.".into()
                },
                match kept {
                    0 => "Nothing else is running or waiting for you.".into(),
                    1 => {
                        "1 other thread stays: running, waiting for you or holding a draft.".into()
                    }
                    n => format!(
                        "{n} other threads stay: running, waiting for you or holding a draft."
                    ),
                },
                "Archived threads leave the list; their history stays in the database.".into(),
            ],
            "y clear  n keep",
        ),
        input::Ask::Skip => (
            "Skip permission prompts?".into(),
            vec![
                format!(
                    "{} will edit files and run commands in this thread without asking.",
                    a.route.label()
                ),
                "Subagents it starts never get more than this.".into(),
                "/permissions turns prompts back on.".into(),
            ],
            "y skip prompts  n keep asking",
        ),
    };
    let height = body.len() as u16 + 6;
    let top = area.height.saturating_sub(height + 1);
    let inner = dialog(
        f,
        area,
        area.width.min(80),
        top,
        height,
        style(10),
        style(5),
    );
    f.render_widget(
        Line::styled(title, style(10).bold()),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    for (i, line) in body.iter().enumerate() {
        f.render_widget(
            Line::styled(fit(line, usize::from(inner.width)), style(5)),
            Rect::new(inner.x, inner.y + 2 + i as u16, inner.width, 1),
        );
    }
    f.render_widget(
        hint(keys, p, Some(p[1])),
        Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
    );
}
/// `text` wrapped after `lead`, continuation rows indented to match it.
fn led(lines: &mut Vec<Line<'static>>, lead: Vec<Span<'static>>, text: &str, s: Style, width: u16) {
    let indent = span_width(&lead);
    for (i, row) in wrap(text, width.saturating_sub(indent as u16))
        .into_iter()
        .enumerate()
    {
        let mut spans = if i == 0 {
            lead.clone()
        } else {
            vec![Span::raw(" ".repeat(indent))]
        };
        spans.push(Span::styled(row, s));
        lines.push(Line::from(spans));
    }
}
fn ask_card(f: &mut Frame, a: &mut App, area: Rect, p: &theme::Palette) {
    let Some(s) = a.front().and_then(|r| r.sheet.as_ref()) else {
        return;
    };
    question_card(f, s, &a.card, a.route.label(), &a.notice, area, p);
    a.card.visible = true;
}
/// The question card: one question at a time with its choices and a typed
/// answer, then the answers to confirm.
pub fn question_card(
    f: &mut Frame,
    s: &question::Sheet,
    card: &review::Card,
    harness: &str,
    notice: &str,
    area: Rect,
    p: &theme::Palette,
) {
    let area = self::card(f, area, p[theme::PRIMARY], p);
    let style = |i: usize| Style::default().fg(p[i]);
    let (w, h) = (area.width, area.height);
    if h < 6 || w < 8 {
        return;
    }
    let rect = |y: u16| Rect::new(area.x, area.y + y, w, 1);
    let (typing, confirm) = (card.typing, card.confirm);
    let mut lines: Vec<Line<'static>> = vec![];
    // The focused row, and where the caret goes while typing.
    let mut focus = 0;
    let mut caret = None;
    let (title, header, keys, nav) = match confirm {
        Some(true) => {
            for i in 0..s.list.len() {
                led(&mut lines, vec![], &s.name(i), style(4), w);
                led(&mut lines, vec![Span::raw("  ")], &s.shown(i), style(5), w);
            }
            (
                "Send these answers?".to_owned(),
                String::new(),
                "y send  n back",
                "",
            )
        }
        Some(false) => {
            let text = format!("{harness} is told you declined and goes on without answers.");
            led(&mut lines, vec![], &text, style(5), w);
            (
                "Decline to answer?".to_owned(),
                String::new(),
                "y decline  n back",
                "",
            )
        }
        None => {
            let q = s.question();
            led(&mut lines, vec![], &q.text, style(5).bold(), w);
            lines.push(Line::default());
            for row in 0..s.rows() {
                let on = row == s.row;
                if on {
                    focus = lines.len();
                }
                let picked = s.picked(s.at, row);
                let mark = match (q.multi, picked) {
                    (true, true) => "■ ",
                    (true, false) => "□ ",
                    (false, true) => "● ",
                    (false, false) => "○ ",
                };
                let mut lead = vec![
                    Span::styled(if on { "› " } else { "  " }, style(theme::PRIMARY).bold()),
                    Span::styled(mark, style(if picked { theme::PRIMARY } else { 4 })),
                ];
                let named = if on {
                    style(theme::PRIMARY).bold()
                } else {
                    style(5)
                };
                if let Some(c) = q.choices.get(row) {
                    lead.push(Span::styled(format!("{}. ", row + 1), style(theme::KEY)));
                    let indent = span_width(&lead);
                    led(&mut lines, lead, &c.shown, named, w);
                    if !c.about.is_empty() {
                        led(
                            &mut lines,
                            vec![Span::raw(" ".repeat(indent))],
                            &c.about,
                            style(4),
                            w,
                        );
                    }
                    continue;
                }
                // The typed answer, its end in view.
                lead.push(Span::styled("Other: ", named));
                let typed = s.typed(s.at);
                let shown = if q.secret {
                    "•".repeat(typed.chars().count())
                } else {
                    typed.to_owned()
                };
                if shown.is_empty() && !(typing && on) {
                    lead.push(Span::styled("type your own answer", style(3)));
                } else {
                    let room = usize::from(w).saturating_sub(span_width(&lead) + 1);
                    let n = shown.chars().count();
                    let tail: String = shown.chars().skip(n.saturating_sub(room)).collect();
                    if typing && on {
                        caret = Some((lines.len(), span_width(&lead) + tail.width()));
                    }
                    lead.push(Span::styled(tail, style(5)));
                }
                lines.push(Line::from(lead));
            }
            // The keys for this row first, moving about below, so narrow screens keep both.
            let (keys, nav) = if typing {
                (
                    "enter keep  ctrl+u clear",
                    "esc stop typing  tab next question",
                )
            } else if s.on_other() {
                ("enter type  X decline", "↑↓ choose  ←→ question  esc back")
            } else if q.multi {
                (
                    "space toggle  enter next  X decline",
                    "↑↓ choose  ←→ question  esc back",
                )
            } else {
                (
                    "enter pick  1-9 pick  X decline",
                    "↑↓ choose  ←→ question  esc back",
                )
            };
            (
                format!("{harness} asks · {}/{}", s.at + 1, s.list.len()),
                q.header.clone(),
                keys,
                nav,
            )
        }
    };
    let answered = (0..s.list.len()).filter(|i| s.answered(*i)).count();
    let status = if notice.is_empty() {
        format!("{answered} of {} answered", s.list.len())
    } else {
        notice.to_owned()
    };
    // The title, a blank row, the questions, then the status and keys.
    let room = usize::from(h.saturating_sub(5));
    let start = (focus + 3)
        .saturating_sub(room)
        .min(lines.len().saturating_sub(room));
    split(
        f,
        rect(0),
        vec![Span::styled(title, style(theme::PRIMARY).bold())],
        vec![Span::styled(header, style(theme::SECONDARY).bold())],
    );
    for (i, line) in lines.into_iter().skip(start).take(room).enumerate() {
        f.render_widget(line, rect(2 + i as u16));
    }
    if let Some((line, col)) = caret.filter(|(l, _)| (start..start + room).contains(l)) {
        f.set_cursor_position((area.x + col as u16, area.y + 2 + (line - start) as u16));
    }
    f.render_widget(
        Line::styled(fit(&status, usize::from(w)), style(4)),
        rect(h - 3),
    );
    f.render_widget(hint(keys, p, None), rect(h - 2));
    f.render_widget(hint(nav, p, None), rect(h - 1));
}
/// A card as opencode's permission and question prompts: a raised panel
/// under the status row, its bar in `bar`, padded a row above and below and
/// two cells each side. Returns where its content goes.
pub fn card(f: &mut Frame, area: Rect, bar: Color, p: &theme::Palette) -> Rect {
    let panel = Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(1),
    );
    f.render_widget(
        Block::default().style(Style::default().fg(p[5]).bg(p[1])),
        panel,
    );
    for y in panel.y..panel.y + panel.height {
        f.render_widget(
            Span::styled("┃", Style::default().fg(bar).bg(p[1])),
            Rect::new(panel.x, y, 1, 1),
        );
    }
    Rect::new(
        panel.x + 3,
        panel.y + 1,
        panel.width.saturating_sub(5),
        panel.height.saturating_sub(2),
    )
}
fn draw_menu(f: &mut Frame, m: &menu::Menu, area: Rect, p: &theme::Palette) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let rows = m.rows();
    let want = rows.len() as u16 + 5 + u16::from(!m.note.is_empty());
    let height = want.min(area.height.saturating_sub(4)).max(6);
    let top = (area.height.saturating_sub(height)) / 3;
    let inner = dialog(f, area, 84, top, height, style(theme::PRIMARY), style(5));
    split(
        f,
        Rect::new(inner.x, inner.y, inner.width, 1),
        vec![Span::styled(m.title(), style(theme::PRIMARY).bold())],
        hint("esc close", p, Some(p[1])).spans,
    );
    let mut y = inner.y + 1;
    if !m.note.is_empty() {
        f.render_widget(
            Line::styled(fit(&m.note, usize::from(inner.width)), style(4)),
            Rect::new(inner.x, y, inner.width, 1),
        );
        y += 1;
    }
    let filter = if m.filter.is_empty() {
        Span::styled("Search", style(3))
    } else {
        Span::styled(m.filter.clone(), style(5))
    };
    f.render_widget(
        Line::from(vec![Span::styled("> ", style(theme::PRIMARY)), filter]),
        Rect::new(inner.x, y, inner.width, 1),
    );
    f.set_cursor_position((inner.x + 2 + m.filter.width() as u16, y));
    let first = y + 2;
    let room = usize::from((inner.y + inner.height).saturating_sub(first));
    let cursor = m.cursor();
    let skip = cursor.map_or(0, |c| (c + 1).saturating_sub(room));
    if rows.is_empty() {
        f.render_widget(
            Line::styled("No matches", style(4)),
            Rect::new(inner.x, first, inner.width, 1),
        );
    }
    let label_w = rows
        .iter()
        .filter(|r| !r.section)
        .map(|r| r.label.width() + 2)
        .max()
        .unwrap_or(0)
        .min(34)
        .min(usize::from(inner.width) / 2);
    for (i, item) in rows.iter().enumerate().skip(skip).take(room) {
        let y = first + (i - skip) as u16;
        let on = cursor == Some(i);
        let bg = if on { p[2] } else { p[1] };
        let line = Rect::new(inner.x - 1, y, inner.width + 2, 1);
        f.render_widget(Block::default().style(Style::default().bg(bg)), line);
        let row = Rect::new(inner.x, y, inner.width, 1);
        if item.section {
            f.render_widget(
                Line::styled(item.label.clone(), style(theme::SECONDARY).bold()),
                row,
            );
            continue;
        }
        let label = format!("{:<label_w$}", fit(&item.label, label_w));
        let detail_w = usize::from(inner.width).saturating_sub(label_w + item.hint.width() + 3);
        // A chord like "ctrl+x n" is a key; states get their own colors.
        let hint_color = if item.hint.starts_with("ctrl+") || item.hint.starts_with("space ") {
            theme::KEY
        } else {
            match item.hint.as_str() {
                "current" | "connected" | "installed" | "this" | "ready" => 11,
                "declared" => theme::SECONDARY,
                _ => 4,
            }
        };
        split(
            f,
            row,
            vec![
                Span::styled(
                    label,
                    Style::default()
                        .fg(p[if on {
                            theme::PRIMARY
                        } else if item.custom {
                            theme::SECONDARY
                        } else {
                            5
                        }])
                        .bg(bg)
                        .bold(),
                ),
                Span::styled(
                    format!(" {}", fit(&item.detail, detail_w)),
                    Style::default().fg(p[4]).bg(bg),
                ),
            ],
            vec![Span::styled(
                item.hint.clone(),
                Style::default().fg(p[hint_color]).bg(bg).add_modifier(
                    if hint_color == theme::KEY {
                        ratatui::style::Modifier::BOLD
                    } else {
                        ratatui::style::Modifier::empty()
                    },
                ),
            )],
        );
    }
}
fn draw_form(f: &mut Frame, form: &menu::Form, notice: &str, area: Rect, p: &theme::Palette) {
    let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
    let spec = form.spec();
    let height = spec.fields.len() as u16 * 2 + 7;
    let top = (area.height.saturating_sub(height)) / 3;
    let inner = dialog(f, area, 76, top, height, style(theme::PRIMARY), style(5));
    split(
        f,
        Rect::new(inner.x, inner.y, inner.width, 1),
        vec![Span::styled(
            format!("Connect {}", spec.label),
            style(theme::PRIMARY).bold(),
        )],
        hint("esc close", p, Some(p[1])).spans,
    );
    for (i, (field, value)) in spec.fields.iter().zip(&form.values).enumerate() {
        let y = inner.y + 2 + 2 * i as u16;
        let on = i == form.step;
        let shown = if field.secret {
            "•".repeat(value.chars().count().min(48))
        } else {
            value.clone()
        };
        f.render_widget(
            Line::styled(
                field.label,
                style(if on { theme::PRIMARY } else { 4 }).bold(),
            ),
            Rect::new(inner.x, y, inner.width, 1),
        );
        let room = usize::from(inner.width).saturating_sub(3);
        let tail: String = {
            let n = shown.chars().count();
            shown.chars().skip(n.saturating_sub(room)).collect()
        };
        f.render_widget(
            Line::from(vec![
                Span::styled(if on { "> " } else { "  " }, style(theme::PRIMARY)),
                Span::styled(tail.clone(), style(5)),
            ]),
            Rect::new(inner.x, y + 1, inner.width, 1),
        );
        if on {
            f.set_cursor_position((inner.x + 2 + tail.width() as u16, y + 1));
        }
    }
    let bottom = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
    if notice.is_empty() {
        let mut l = Line::styled(format!("{} · ", form.field().help), style(4));
        l.spans
            .extend(hint("enter next  shift+tab back", p, Some(p[1])).spans);
        f.render_widget(l, bottom);
    } else {
        f.render_widget(
            Line::styled(fit(notice, usize::from(inner.width)), style(10)),
            bottom,
        );
    }
}
fn help(
    c: &config::Config,
    leader: &str,
    width: u16,
    vimish: bool,
    p: &theme::Palette,
) -> Vec<Line<'static>> {
    let two = width >= 90;
    let col = if two {
        usize::from(width) / 2
    } else {
        usize::from(width)
    };
    let key = |k: &str| {
        Span::styled(
            format!("  {k:<16}"),
            Style::default().fg(p[theme::KEY]).bold(),
        )
    };
    let text = |t: &str| Span::styled(fit(t, col.saturating_sub(19)), Style::default().fg(p[5]));
    let head = |t: &str| Line::styled(t.to_owned(), Style::default().fg(p[theme::PRIMARY]).bold());
    let mut prompt = vec![head(if vimish {
        "Prompt, inside Vim"
    } else {
        "Prompt"
    })];
    let keys: &[(&str, &str)] = if vimish {
        &[
            ("enter", "send (queues while working)"),
            ("ctrl+j", "newline (also shift+enter)"),
            ("esc", "normal on the prompt, again: read"),
            ("i a o", "insert again"),
            ("space …", "menu from normal, see below"),
            ("ctrl+c", "stop the turn · else leave insert"),
            ("ctrl+w u h r", "as in Vim's insert"),
            ("/", "commands, e.g. /model /effort"),
            ("ctrl+t ctrl+p", "effort · commands (normal)"),
            (":q", "quit"),
        ]
    } else {
        &[
            ("enter", "send (queues while working)"),
            ("shift+enter", "newline (also ctrl+j, alt+enter)"),
            ("↑ ↓", "prompt history"),
            ("ctrl+c", "stop the turn · clear · twice to quit"),
            ("ctrl+p  /", "commands, e.g. /model /effort"),
            ("ctrl+t", "effort: default, low … max"),
            ("ctrl+x …", "menu, see below"),
            ("pgup pgdn", "scroll"),
            ("ctrl+a e k u w", "line start/end, kill, word"),
            ("esc", "reading mode"),
        ]
    };
    for (k, t) in keys {
        prompt.push(Line::from(vec![key(k), text(t)]));
    }
    let mut reading = vec![head("Reading (after esc)")];
    for (k, t) in [
        ("j k", "scroll"),
        ("ctrl+d ctrl+u", "half page"),
        ("gg G", "top · bottom"),
        ("i  enter", "back to the prompt"),
        ("space …", "menu, see below"),
        (":", "command line"),
        ("gt gT", "next · previous thread"),
        ("ctrl+w v s c", "split · close"),
    ] {
        reading.push(Line::from(vec![key(k), text(t)]));
    }
    let _ = leader;
    let mut agents = vec![head("Lanes, panes and subagents")];
    for (k, t) in [
        ("tab shift+tab", "Build → Plan → Docs"),
        ("@agent task", "dispatch a subagent"),
        ("space h/j/k/l", "move between panes"),
        ("space A", "agents and boot order"),
        ("space O", "every project's orchestrator"),
    ] {
        agents.push(Line::from(vec![key(k), text(t)]));
    }
    let mut menu = vec![head(if vimish {
        "Menu: space from normal or while reading"
    } else {
        "Menu: ctrl+x in the prompt, space while reading"
    })];
    for (k, a) in c
        .keys
        .iter()
        .filter_map(|(k, a)| Some((k.strip_prefix(' ')?, a)))
    {
        if k.chars().count() == 1 {
            menu.push(Line::from(vec![key(k), text(menu::describe(*a))]));
        }
    }
    if two {
        // Two columns: prompt and reading on the left, the menu on the right.
        let left: Vec<_> = prompt
            .into_iter()
            .chain([Line::default()])
            .chain(reading)
            .chain([Line::default()])
            .chain(agents)
            .collect();
        let n = left.len().max(menu.len());
        (0..n)
            .map(|i| {
                let mut l = left.get(i).cloned().unwrap_or_default();
                let pad = col.saturating_sub(l.width());
                l.spans.push(Span::raw(" ".repeat(pad)));
                l.spans
                    .extend(menu.get(i).cloned().unwrap_or_default().spans);
                l
            })
            .collect()
    } else {
        prompt
            .into_iter()
            .chain([Line::default()])
            .chain(reading)
            .chain([Line::default()])
            .chain(agents)
            .chain([Line::default()])
            .chain(menu)
            .collect()
    }
}
