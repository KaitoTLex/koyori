use super::*;
use std::collections::HashMap;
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
        "Fake: ",
    ] {
        if let Some(rest) = line.strip_prefix(label) {
            return Some(Marker::Error(rest));
        }
    }
    None
}
const INDENT: usize = 3;
/// A tool row: indent, status mark, name, target.
fn tool(line: &Line) -> bool {
    line.spans.len() >= 3 && matches!(line.spans[1].content.as_ref(), "⋯ " | "✓ " | "✗ ")
}
/// A reasoning row: indent, dotted bar, mark, text.
fn thought(line: &Line) -> bool {
    line.spans.len() >= 3 && line.spans[1].content == "┊ "
}
fn blank(line: &Line) -> bool {
    line.spans.iter().all(|s| s.content.trim().is_empty())
}
impl View {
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
                .message(raw, width - INDENT - 1, INDENT, p, &mut fence);
            for line in &mut self.rows.lines[first..] {
                line.spans[0] = bar(theme::BUILD);
                line.spans.insert(1, Span::styled("  ", panel));
                *line = std::mem::take(line).style(panel);
            }
        }
        self.rows
            .push(Line::from(vec![bar(theme::BUILD)]).style(panel));
        self.block = (start, self.rows.lines.len());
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
    fn answer_line(&mut self, raw: &str, width: usize, p: &theme::Palette, fence: &mut Fence) {
        let role = |i: usize| Style::default().fg(p[i]);
        let pad = Span::raw(" ".repeat(INDENT));
        if fence.len > 0 {
            self.rows.message(raw, width - INDENT, INDENT, p, fence);
            return;
        }
        match marker(raw) {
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
                // Reasoning: a dotted plum bar, a pink diamond opening the block,
                // lavender italics; one block however it was recorded.
                let n = self.rows.lines.len();
                if n >= 2
                    && n > self.block.1
                    && blank(&self.rows.lines[n - 1])
                    && thought(&self.rows.lines[n - 2])
                {
                    self.rows.lines.pop();
                    self.rows.positions.pop();
                }
                let first = !self.rows.lines.last().is_some_and(thought);
                let rows = ui::rows(&clean(text), width.saturating_sub(INDENT + 4).max(8) as u16);
                for (i, row) in rows.into_iter().enumerate() {
                    self.rows.push(Line::from(vec![
                        pad.clone(),
                        Span::styled("┊ ", role(3)),
                        Span::styled(if first && i == 0 { "◇ " } else { "  " }, role(6)),
                        Span::styled(row, role(4).italic()),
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
            None => {
                // Text after reasoning starts a paragraph of its own.
                if !raw.trim().is_empty() && self.rows.lines.last().is_some_and(thought) {
                    self.rows.push(Line::default());
                }
                self.rows.message(raw, width - INDENT, INDENT, p, fence)
            }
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
                ..Default::default()
            };
        }
        let width = usize::from(w).max(INDENT + 8);
        for (i, t) in h.iter().enumerate().skip(self.count.saturating_sub(1)) {
            let fresh = i == self.count;
            if fresh {
                self.count += 1;
                self.id.clone_from(&t.id);
                self.info = Info::default();
                self.tools.clear();
                self.prompt(t, width, p);
                self.rows.push(Line::default());
                self.tail = self.rows.lines.len();
                self.offset = 0;
                self.fence = Fence::default();
            }
            if !fresh && self.bytes == t.answer.len() && self.rows.lines.len() > self.tail {
                // Only the state may have changed: redraw the footer.
                let n = self.rows.lines.len();
                self.rows.lines[n - 2] = self.footer(t, p);
                continue;
            }
            self.bytes = t.answer.len();
            self.rows.lines.truncate(self.tail);
            self.rows.positions.truncate(self.tail);
            let mut fence = self.fence;
            for raw in t.answer[self.offset..].split('\n') {
                self.tail = self.rows.lines.len();
                self.fence = fence;
                self.answer_line(raw, width, p, &mut fence);
            }
            self.offset += t.answer[self.offset..].rfind('\n').map_or(0, |i| i + 1);
            let footer = self.footer(t, p);
            self.rows.push(footer);
            self.rows.push(Line::default());
        }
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
        self.rows.lines[start..]
            .iter()
            .take(room)
            .cloned()
            .collect()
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
    }
}
