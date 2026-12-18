use super::*;
use std::{collections::HashMap, time::Instant};
// Store::reduce only appends turns and answer bytes. Restart at the last
// unfinished logical line, including the fence state on entry to that line.
#[derive(Default)]
pub struct View {
    rows: Rows,
    key: Option<(u16, theme::Palette)>,
    count: usize,
    id: String,
    /// The running turn's prompt block rows, recolored once its lane is known.
    block: (usize, usize),
    tail: usize,
    offset: usize,
    bytes: usize,
    fence: Fence,
    /// Tool row by tool ID, for status updates.
    tools: HashMap<String, usize>,
    info: Info,
    /// The open reasoning block (its header row and number in the turn), the
    /// blocks so far, and both as they were where the last line began.
    thinking: Option<(usize, usize)>,
    blocks: usize,
    at_tail: (Option<(usize, usize)>, usize),
    /// The live header's row and when its block began, for its spinner.
    spin: Option<(usize, Instant)>,
    /// When reasoning blocks seen as they began started and ended, by turn
    /// and block, and the turn followed from before its reasoning. Kept
    /// across redraws from scratch.
    clock: HashMap<(String, usize), (Instant, Option<Instant>)>,
    seen: String,
}
/// What the answer's marker lines say about the turn.
#[derive(Default, Clone)]
struct Info {
    harness: &'static str,
    model: String,
    plan: bool,
    effort: String,
    usage: String,
}
/// Answer lines written by the adapters rather than the model.
enum Marker<'a> {
    /// Harness, model, plan lane, effort ("" for the CLI's own).
    Route(&'static str, &'a str, bool, &'a str),
    Tool(&'a str, &'a str),
    Done(&'a str, bool),
    /// A line of the agent's reasoning.
    Thought(&'a str),
    Approval(&'a str),
    /// An agent's question, and the user's answers to one.
    Question(&'a str),
    Answered(&'a str),
    Outcome(&'a str, bool),
    Usage(&'a str),
    Error(&'a str),
}
fn marker(line: &str) -> Option<Marker<'_>> {
    for (prefix, label) in [
        ("claude · ", "Claude Code"),
        ("agy · ", "Antigravity"),
        ("codex · ", "Codex"),
        ("dsh · ", "DeepSeek Harness"),
        ("opencode · ", "OpenCode"),
        ("direct · ", "Direct"),
    ] {
        let Some(rest) = line.strip_prefix(prefix) else {
            continue;
        };
        // An effort, when one was asked for, follows the mode.
        let (rest, effort) = match rest.rsplit_once(" · ") {
            Some((head, tail))
                if tail
                    .strip_suffix(" effort")
                    .is_some_and(|e| wire::EFFORTS.contains(&e)) =>
            {
                (head, tail.strip_suffix(" effort").unwrap_or_default())
            }
            _ => (rest, ""),
        };
        if let Some((model, mode)) = rest.rsplit_once(" · ")
            && matches!(mode, "manual" | "skip permissions" | "plan")
        {
            return Some(Marker::Route(label, model, mode == "plan", effort));
        }
    }
    if let Some(rest) = line.strip_prefix(wire::THOUGHT) {
        return Some(Marker::Thought(rest));
    }
    if let Some(rest) = line.strip_prefix("Tool ") {
        let (head, last) = rest.rsplit_once(' ').unwrap_or((rest, ""));
        return Some(match last {
            "done" | "failed" | "declined" if !head.contains(' ') => {
                Marker::Done(head, last != "done")
            }
            _ if last.is_empty() => Marker::Tool(rest, ""),
            _ => Marker::Tool(head, last),
        });
    }
    if let Some(rest) = line.strip_prefix("Approval ") {
        return Some(Marker::Approval(
            rest.split_once(" · ").map_or(rest, |(_, r)| r),
        ));
    }
    if let Some((answered, what)) = question::line(line) {
        return Some(if answered {
            Marker::Answered(what)
        } else {
            Marker::Question(what)
        });
    }
    for (prefix, ok) in [
        ("Allowed once ", true),
        ("Declined in plan mode · ", false),
        ("Declined ", false),
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some(Marker::Outcome(rest, ok));
        }
    }
    let words: Vec<&str> = line.split(' ').collect();
    if let [a, "in", "/", b, "out"] = words[..]
        && [a, b].iter().all(|w| *w == "?" || w.parse::<u64>().is_ok())
    {
        return Some(Marker::Usage(line));
    }
    for label in [
        "Claude Code: ",
        "Antigravity: ",
        "Codex: ",
        "DeepSeek Harness: ",
        "OpenCode: ",
        "Fake: ",
    ] {
        if let Some(rest) = line.strip_prefix(label) {
            return Some(Marker::Error(rest));
        }
    }
    None
}
const INDENT: usize = 3;
/// A panel's padding on the right, as opencode's messages and tool blocks.
const PAD: usize = 2;
/// A tool row: indent, status mark, name, target.
fn tool(line: &Line) -> bool {
    line.spans.len() >= 3 && matches!(line.spans[1].content.as_ref(), "⋯ " | "✓ " | "✗ ")
}
/// A row with nothing on it; a panel's padding row is not.
fn blank(line: &Line) -> bool {
    line.style.bg.is_none() && line.spans.iter().all(|s| s.content.trim().is_empty())
}
impl View {
    /// A reasoning block's header, as opencode's: its spinner and "Thinking"
    /// while the agent thinks, then "Thought" and how long it took, when
    /// koyori saw it begin.
    fn header(&self, block: usize, open: bool, p: &theme::Palette) -> Line<'static> {
        // The warning color at 60%, as opencode shows a block in full.
        let color = Style::default().fg(anim::translucent(p, p[10], 1.0, 0.6));
        let mut spans = vec![
            Span::raw(" ".repeat(INDENT)),
            Span::styled("┃ ", Style::default().fg(p[1])),
        ];
        if open {
            spans.push(Span::styled(anim::SPINNER[0], color));
            spans.push(Span::styled(" Thinking", color));
        } else {
            let took = self
                .clock
                .get(&(self.id.clone(), block))
                .and_then(|(start, end)| end.map(|e| e.duration_since(*start)));
            spans.push(Span::styled(
                took.map_or_else(
                    || "Thought".to_owned(),
                    |d| format!("Thought · {}", anim::duration(d.as_millis())),
                ),
                color,
            ));
        }
        Line::from(spans)
    }
    /// The open reasoning block is over: its header says so.
    fn close(&mut self, p: &theme::Palette) {
        let Some((header, block)) = self.thinking.take() else {
            return;
        };
        if let Some(c) = self.clock.get_mut(&(self.id.clone(), block)) {
            c.1.get_or_insert_with(Instant::now);
        }
        let line = self.header(block, false, p);
        if let Some(row) = self.rows.lines.get_mut(header) {
            *row = line;
        }
    }
    fn footer(&self, t: &engine::Turn, p: &theme::Palette) -> Line<'static> {
        let role = |i: usize| Style::default().fg(p[i]);
        let lane = if self.info.plan {
            input::Lane::Plan
        } else {
            input::Lane::Build
        };
        let (state, color) = match t.state.as_str() {
            "running" => ("Working…", 9),
            "completed" => ("Completed", 11),
            "failed" => ("Failed", 8),
            _ => ("Interrupted", 8),
        };
        let mut spans = vec![
            Span::raw(" ".repeat(INDENT)),
            Span::styled("▣ ", role(lane.color())),
            Span::styled(lane.label(), role(lane.color()).bold()),
            Span::styled(
                format!(
                    " · {}",
                    if self.info.harness.is_empty() {
                        "Fake"
                    } else {
                        self.info.harness
                    }
                ),
                role(4),
            ),
        ];
        if !self.info.model.is_empty() {
            spans.push(Span::styled(format!(" · {}", self.info.model), role(4)));
        }
        if !self.info.effort.is_empty() {
            spans.push(Span::styled(
                format!(" · {} effort", self.info.effort),
                role(theme::SECONDARY),
            ));
        }
        if !self.info.usage.is_empty() {
            spans.push(Span::styled(format!(" · {}", self.info.usage), role(4)));
        }
        spans.push(Span::styled(" · ", role(4)));
        spans.push(Span::styled(state, role(color)));
        Line::from(spans)
    }
    /// The prompt as opencode's user message: a raised panel across the
    /// width, its bar in the lane's color, padded a row above and below and
    /// two cells each side.
    fn prompt(&mut self, t: &engine::Turn, width: usize, p: &theme::Palette) {
        let panel = Style::default().bg(p[1]);
        let bar = |color: usize| Span::styled("┃", Style::default().fg(p[color]).bg(p[1]));
        let start = self.rows.lines.len();
        self.rows
            .push(Line::from(vec![bar(theme::BUILD)]).style(panel));
        let mut fence = Fence::default();
        for raw in t.prompt.split('\n') {
            let first = self.rows.lines.len();
            self.rows
                .message(raw, width - INDENT - PAD, INDENT, p, &mut fence);
            for line in &mut self.rows.lines[first..] {
                // The bar takes the indent's first cell; a hanging indent or a
                // code block's rule stays after it.
                let lead: String = line.spans[0].content.chars().skip(1).collect();
                line.spans[0] = bar(theme::BUILD);
                line.spans.insert(1, Span::styled(lead, panel));
                *line = std::mem::take(line).style(panel);
            }
        }
        self.rows
            .push(Line::from(vec![bar(theme::BUILD)]).style(panel));
        self.block = (start, self.rows.lines.len());
    }
    /// A block as opencode's BlockTool: a raised panel across the width whose
    /// bar is in the canvas's color, padded as a message, a muted title, then
    /// each entry a blank row apart. Entries are (muted, plain) text.
    fn block_tool(
        &mut self,
        title: &str,
        entries: &[(&str, &str)],
        width: usize,
        p: &theme::Palette,
    ) {
        let panel = Style::default().bg(p[1]);
        // A bar in the canvas's color (as estimated where the terminal keeps
        // its own) notches the panel; with an unknown canvas a cell of it
        // does, and without colors a plain bar.
        let notch = match (p[1], anim::canvas(p)) {
            (Color::Reset, _) => Span::raw("┃"),
            (raised, Some(canvas)) => Span::styled(
                "┃",
                Style::default().fg(anim::color(canvas, raised)).bg(raised),
            ),
            (_, None) => Span::styled(" ", Style::default().bg(p[0])),
        };
        let room = width.saturating_sub(INDENT + PAD).max(8) as u16;
        let mut push = |text: Option<(String, Style)>| {
            let mut spans = vec![notch.clone()];
            if let Some((text, style)) = text {
                spans.push(Span::styled(" ".repeat(INDENT - 1), panel));
                spans.push(Span::styled(text, style));
            }
            self.rows.push(Line::from(spans).style(panel));
        };
        let muted = Style::default().fg(p[4]);
        let plain = Style::default().fg(p[5]);
        push(None);
        push(Some((title.to_owned(), muted)));
        for (head, body) in entries {
            push(None);
            for (text, style) in [(head, muted), (body, plain)] {
                if !text.is_empty() {
                    for row in ui::wrap(text, room) {
                        push(Some((row, style)));
                    }
                }
            }
        }
        push(None);
    }
    /// Recolor the running prompt block's bar for its lane.
    fn paint(&mut self, p: &theme::Palette) {
        let color = if self.info.plan {
            theme::PLAN
        } else {
            theme::BUILD
        };
        for line in &mut self.rows.lines[self.block.0..self.block.1] {
            if let Some(first) = line.spans.first_mut() {
                first.style = first.style.fg(p[color]);
            }
        }
    }
    fn answer_line(
        &mut self,
        raw: &str,
        width: usize,
        p: &theme::Palette,
        fence: &mut Fence,
        live: bool,
    ) {
        let role = |i: usize| Style::default().fg(p[i]);
        let pad = Span::raw(" ".repeat(INDENT));
        if fence.len > 0 {
            self.rows.message(raw, width - INDENT, INDENT, p, fence);
            return;
        }
        let m = marker(raw);
        // Whatever the agent shows next ends its reasoning, a blank row apart.
        if self.thinking.is_some()
            && !raw.trim().is_empty()
            && !matches!(
                m,
                Some(Marker::Thought(_) | Marker::Route(..) | Marker::Usage(_) | Marker::Done(..))
            )
        {
            self.close(p);
            if !self.rows.lines.last().is_some_and(blank) {
                self.rows.push(Line::default());
            }
        }
        match m {
            Some(Marker::Route(h, model, plan, effort)) => {
                self.info.harness = h;
                self.info.model = model.to_owned();
                self.info.plan = plan;
                self.info.effort = effort.to_owned();
                self.paint(p);
            }
            Some(Marker::Tool(what, id)) => {
                // Consecutive tool calls sit together, as in opencode.
                let n = self.rows.lines.len();
                if n >= 2
                    && n > self.block.1
                    && blank(&self.rows.lines[n - 1])
                    && tool(&self.rows.lines[n - 2])
                {
                    self.rows.lines.pop();
                    self.rows.positions.pop();
                }
                let (name, target) = what.split_once(' ').unwrap_or((what, ""));
                if !id.is_empty() {
                    self.tools.insert(id.to_owned(), self.rows.lines.len());
                }
                // Tools in Koyori's purple, their targets in her light pink.
                self.rows.push(Line::from(vec![
                    pad,
                    Span::styled("⋯ ", role(theme::PRIMARY)),
                    Span::styled(clean(name), role(theme::SECONDARY).bold()),
                    Span::styled(format!(" {}", clean(target)), role(6)),
                ]));
            }
            Some(Marker::Thought(text)) => {
                // Reasoning, as opencode's: a header, a blank row, then the
                // text in muted color behind a bar; one block however it was
                // recorded.
                let n = self.rows.lines.len();
                match self.thinking {
                    Some((header, _)) if n > header + 2 && blank(&self.rows.lines[n - 1]) => {
                        self.rows.lines.pop();
                        self.rows.positions.pop();
                    }
                    Some(_) => {}
                    None => {
                        if n > self.block.1 + 1 && !blank(&self.rows.lines[n - 1]) {
                            self.rows.push(Line::default());
                        }
                        let block = self.blocks;
                        self.blocks += 1;
                        if live {
                            self.clock
                                .entry((self.id.clone(), block))
                                .or_insert((Instant::now(), None));
                        }
                        let header = self.rows.lines.len();
                        let line = self.header(block, true, p);
                        self.rows.push(line);
                        self.rows.push(Line::default());
                        self.thinking = Some((header, block));
                    }
                }
                let bar = Span::styled("┃ ", role(1));
                for row in ui::rows(&clean(text), width.saturating_sub(INDENT + 2).max(8) as u16) {
                    self.rows.push(Line::from(vec![
                        pad.clone(),
                        bar.clone(),
                        Span::styled(row, role(4)),
                    ]));
                }
            }
            Some(Marker::Done(id, failed)) => {
                if let Some(line) = self.tools.get(id).and_then(|i| self.rows.lines.get_mut(*i))
                    && line.spans.len() > 1
                {
                    line.spans[1] = if failed {
                        Span::styled("✗ ", role(8))
                    } else {
                        Span::styled("✓ ", role(11))
                    };
                }
            }
            Some(Marker::Approval(what)) => self.rows.push(Line::from(vec![
                pad,
                Span::styled("⚠ Approval · ", role(10).bold()),
                Span::styled(clean(what), role(10)),
            ])),
            Some(Marker::Question(what)) => self.rows.push(Line::from(vec![
                pad,
                Span::styled("⚠ Question · ", role(10).bold()),
                Span::styled(clean(what), role(10)),
            ])),
            Some(Marker::Answered(what)) => {
                // Answered questions, as opencode's: each question's name
                // above its answer, in a block.
                let what = clean(what);
                let entries: Vec<(&str, &str)> = what
                    .split(" · ")
                    .map(|a| a.split_once(": ").unwrap_or(("", a)))
                    .collect();
                self.block_tool("# Questions", &entries, width, p);
            }
            Some(Marker::Outcome(what, ok)) => self.rows.push(Line::from(vec![
                pad,
                if ok {
                    Span::styled("✓ allowed once ", role(11))
                } else {
                    Span::styled("✗ declined ", role(8))
                },
                Span::styled(clean(what), role(4)),
            ])),
            Some(Marker::Usage(u)) => self.info.usage = u.to_owned(),
            Some(Marker::Error(e)) => {
                for (i, row) in ui::rows(&clean(e), (width - INDENT - 2) as u16)
                    .into_iter()
                    .enumerate()
                {
                    self.rows.push(Line::from(vec![
                        pad.clone(),
                        Span::styled(if i == 0 { "✗ " } else { "  " }, role(8)),
                        Span::styled(row, role(8)),
                    ]));
                }
            }
            None if raw.trim().is_empty()
                && self.rows.lines.last().is_some_and(|l| blank(l))
                && self.rows.lines.len() > self.block.1 + 1 => {}
            None => self.rows.message(raw, width - INDENT, INDENT, p, fence),
        }
    }
    fn update(&mut self, h: &[engine::Turn], w: u16, p: &theme::Palette) {
        let key = Some((w, *p));
        if self.key != key
            || self.count > 0
                && h.get(self.count - 1)
                    .is_none_or(|t| t.id != self.id || t.answer.len() < self.bytes)
        {
            *self = Self {
                key,
                clock: std::mem::take(&mut self.clock),
                seen: std::mem::take(&mut self.seen),
                ..Default::default()
            };
        }
        let width = usize::from(w).max(INDENT + 8);
        for (i, t) in h.iter().enumerate().skip(self.count.saturating_sub(1)) {
            let fresh = i == self.count;
            let running = t.state == "running";
            if fresh {
                self.count += 1;
                self.id.clone_from(&t.id);
                self.info = Info::default();
                self.tools.clear();
                self.thinking = None;
                self.blocks = 0;
                self.at_tail = (None, 0);
                self.prompt(t, width, p);
                self.rows.push(Line::default());
                self.tail = self.rows.lines.len();
                self.offset = 0;
                self.fence = Fence::default();
            }
            if !fresh && self.bytes == t.answer.len() && self.rows.lines.len() > self.tail {
                // Only the state may have changed: redraw the footer, and
                // end any reasoning with the turn.
                if !running {
                    self.close(p);
                }
                let n = self.rows.lines.len();
                self.rows.lines[n - 2] = self.footer(t, p);
                continue;
            }
            self.bytes = t.answer.len();
            self.rows.lines.truncate(self.tail);
            self.rows.positions.truncate(self.tail);
            (self.thinking, self.blocks) = self.at_tail;
            // Time reasoning only in a turn followed from before it began.
            let live = running && self.seen == t.id;
            let mut fence = self.fence;
            for raw in t.answer[self.offset..].split('\n') {
                self.tail = self.rows.lines.len();
                self.fence = fence;
                self.at_tail = (self.thinking, self.blocks);
                self.answer_line(raw, width, p, &mut fence, live);
            }
            self.offset += t.answer[self.offset..].rfind('\n').map_or(0, |i| i + 1);
            if !running {
                self.close(p);
            }
            self.seen.clone_from(&t.id);
            let footer = self.footer(t, p);
            self.rows.push(footer);
            self.rows.push(Line::default());
        }
        self.spin = match (h.last(), self.thinking) {
            (Some(t), Some((row, block))) if t.state == "running" => Some((
                row,
                self.clock
                    .get(&(t.id.clone(), block))
                    .map_or_else(Instant::now, |c| c.0),
            )),
            _ => None,
        };
    }
    pub fn window(
        &mut self,
        h: &[engine::Turn],
        w: u16,
        room: usize,
        p: &theme::Palette,
        scroll: &mut usize,
    ) -> Vec<Line<'static>> {
        // Translate bottom-relative navigation to a logical line and display byte
        // before reflow. Zero always means following the live tail.
        let old = self.rows.lines.len().saturating_sub(room);
        let anchor = if *scroll > 0 && *scroll <= old {
            self.rows.positions.get(old - *scroll).copied()
        } else {
            None
        };
        self.update(h, w, p);
        let bottom = self.rows.lines.len().saturating_sub(room);
        let start = anchor.map_or_else(
            || bottom.saturating_sub(*scroll),
            |pos| {
                self.rows
                    .positions
                    .partition_point(|x| *x <= pos)
                    .saturating_sub(1)
                    .min(bottom)
            },
        );
        *scroll = bottom - start;
        let mut out: Vec<Line<'static>> = self.rows.lines[start..]
            .iter()
            .take(room)
            .cloned()
            .collect();
        // The live header's spinner turns, a frame every 80 ms from when it began.
        if let Some((row, since)) = self.spin
            && let Some(line) = row.checked_sub(start).and_then(|i| out.get_mut(i))
            && let Some(glyph) = line.spans.get_mut(2)
        {
            glyph.content = anim::spinner(since).into();
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_lines() {
        let Some(Marker::Route(h, model, plan, effort)) = marker("claude · opus · manual") else {
            panic!("no route");
        };
        assert_eq!((h, model, plan, effort), ("Claude Code", "opus", false, ""));
        let Some(Marker::Route(h, model, plan, effort)) =
            marker("codex · gpt · 5 · plan · xhigh effort")
        else {
            panic!("no route");
        };
        assert_eq!(
            (h, model, plan, effort),
            ("Codex", "gpt · 5", true, "xhigh")
        );
        assert!(marker("agy · default · manual · huge effort").is_none());
        assert!(matches!(
            marker("\u{2234} check the tests"),
            Some(Marker::Thought("check the tests"))
        ));
        assert!(marker("claude · said · something").is_none());
        let Some(Marker::Route(h, model, ..)) = marker("direct · openrouter/x-ai/grok · manual")
        else {
            panic!("no route");
        };
        assert_eq!((h, model), ("Direct", "openrouter/x-ai/grok"));
    }
}
