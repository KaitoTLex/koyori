//! The Agents screen: the roster as a BIOS-style boot order. Every change is
//! saved to agents.toml at once.
use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use menu::Menu;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use roster::Agent;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub struct Screen {
    pub agents: Vec<Agent>,
    pub settings: Option<roster::Settings>,
    pub selected: usize,
    /// A second `!` within a few seconds turns skipping on for everyone.
    armed: Option<Instant>,
    /// Where Esc returns to.
    pub back: Mode,
}
impl Screen {
    pub fn open(cfg: &config::Config) -> Self {
        Self {
            agents: roster::roster(cfg),
            settings: Some(roster::Settings::of(cfg)),
            selected: 0,
            armed: None,
            back: Mode::Normal,
        }
    }
    fn settings(&self) -> roster::Settings {
        self.settings.clone().unwrap_or(roster::Settings {
            skip: false,
            max_subagents: 3,
            delegate: true,
        })
    }
    fn save(&self) -> Result<()> {
        roster::save(&self.agents, &self.settings())
    }
    pub fn add(&mut self, harness: &str) -> Result<()> {
        ensure!(self.agents.len() < 16, "at most 16 agents");
        let name = roster::fresh_name(&self.agents, harness);
        self.agents.push(Agent::new(&name, harness));
        self.selected = self.agents.len() - 1;
        self.save()
    }
    /// Set the selected agent's model and route from a picker.
    pub fn set_model(
        &mut self,
        i: usize,
        p: Provider,
        route: Option<String>,
        model: Option<String>,
    ) -> Result<()> {
        let a = self.agents.get_mut(i).context("agent gone")?;
        a.harness = p.name().into();
        a.route = route;
        a.model = model;
        a.validate()?;
        self.save()
    }
}
impl App {
    pub fn agents_key(&mut self, k: KeyEvent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        let s = &mut self.agents;
        let n = s.agents.len();
        let shift = k.modifiers.contains(M::SHIFT);
        if !(k.modifiers - M::SHIFT).is_empty() && k.code != Char('c') {
            return Ok(());
        }
        let mut changed = true;
        let mut follow = false;
        match k.code {
            Esc | Char('q') => {
                self.mode = s.back;
                return Ok(());
            }
            Char('c') if k.modifiers.contains(M::CONTROL) => {
                self.mode = s.back;
                return Ok(());
            }
            Char('J') | Down if shift && s.selected + 1 < n => {
                s.agents.swap(s.selected, s.selected + 1);
                s.selected += 1;
            }
            Char('K') | Up if shift && s.selected > 0 => {
                s.agents.swap(s.selected, s.selected - 1);
                s.selected -= 1;
            }
            Char('j') | Down => {
                s.selected = (s.selected + 1).min(n.saturating_sub(1));
                changed = false;
            }
            Char('k') | Up => {
                s.selected = s.selected.saturating_sub(1);
                changed = false;
            }
            Char(' ') if n > 0 => s.agents[s.selected].enabled ^= true,
            Char('s') if n > 0 => {
                let a = &mut s.agents[s.selected];
                a.dangerously_skip_permissions = match a.dangerously_skip_permissions {
                    None => Some(true),
                    Some(true) => Some(false),
                    Some(false) => None,
                };
            }
            Char(c @ ('e' | 'E')) if n > 0 => {
                let a = &mut s.agents[s.selected];
                a.effort = wire::next_effort(a.effort.as_deref(), c == 'E');
                // The thread running this agent follows.
                if self.agent == a.name {
                    self.effort = a.effort.clone();
                    follow = true;
                }
            }
            Char('d' | 'x') if n > 0 => {
                let gone = s.agents.remove(s.selected);
                s.selected = s.selected.min(s.agents.len().saturating_sub(1));
                self.notice = format!("Removed {}", gone.name);
            }
            Char('+' | '=') => {
                let mut t = s.settings();
                t.max_subagents = (t.max_subagents + 1).min(8);
                s.settings = Some(t);
            }
            Char('-') => {
                let mut t = s.settings();
                t.max_subagents = t.max_subagents.saturating_sub(1).max(1);
                s.settings = Some(t);
            }
            Char('t') => {
                let mut t = s.settings();
                t.delegate ^= true;
                s.settings = Some(t);
            }
            Char('!') => {
                let mut t = s.settings();
                if t.skip {
                    t.skip = false;
                } else if s
                    .armed
                    .take()
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
                {
                    t.skip = true;
                } else {
                    s.armed = Some(Instant::now());
                    self.notice =
                        "Press ! again: every agent edits and runs commands without asking".into();
                    return Ok(());
                }
                s.settings = Some(t);
            }
            Char('a' | 'n') => {
                self.menu = Menu::new_agent(cfg);
                self.previous = Mode::Agents;
                self.mode = Mode::Menu;
                return Ok(());
            }
            Char('m') | Char('l') | Right if n > 0 => {
                let a = &s.agents[s.selected];
                let gateway = a.gateway(cfg);
                self.menu = Menu::models(
                    cfg,
                    (a.provider(), gateway.as_ref(), a.model.as_deref()),
                    Some(s.selected),
                );
                self.fetch_models(cfg);
                self.previous = Mode::Agents;
                self.mode = Mode::Menu;
                return Ok(());
            }
            Enter if n > 0 => {
                let a = s.agents[s.selected].clone();
                if let Some(problem) = a.problem(cfg) {
                    self.notice = format!("{} is {problem}", a.name);
                    return Ok(());
                }
                self.mode = s.back;
                return self.use_agent(&a, cfg, db);
            }
            _ => changed = false,
        }
        if changed {
            s.save()?;
            self.reload = true;
        }
        if follow {
            self.save_meta(db)?;
        }
        Ok(())
    }
    /// Run this thread as `a`, or continue in a new thread when the
    /// conversation is pinned to another CLI session.
    pub fn use_agent(&mut self, a: &Agent, cfg: &config::Config, db: &mut Store) -> Result<()> {
        let g = a.gateway(cfg);
        self.select_route(a.provider(), g, a.model.clone(), cfg, db)?;
        if self.carry.is_none() {
            self.agent = a.name.clone();
            self.effort = a.effort.clone();
            self.refresh_skip(cfg);
            self.save_meta(db)?;
            self.notice = format!("Using {} · {}", a.name, a.label());
        } else {
            self.carry_agent = Some(a.clone());
        }
        Ok(())
    }
    pub fn draw_agents(&self, f: &mut Frame, area: Rect, cfg: &config::Config, p: &theme::Palette) {
        let s = &self.agents;
        let style = |i: usize| Style::default().fg(p[i]).bg(p[1]);
        let rows = s.agents.len() as u16;
        let height = (rows + 14).min(area.height.saturating_sub(2)).max(12);
        let top = area.height.saturating_sub(height) / 3;
        let inner = ui::dialog(f, area, 92, top, height, style(theme::PRIMARY), style(5));
        let line = |f: &mut Frame, y: u16, l: Line| {
            if y < inner.y + inner.height {
                f.render_widget(l, Rect::new(inner.x, y, inner.width, 1))
            }
        };
        line(
            f,
            inner.y,
            Line::from(vec![
                Span::styled("Agents", style(theme::PRIMARY).bold()),
                Span::styled("  boot order", style(4)),
            ]),
        );
        for (i, row) in ui::wrap(
            "#1 runs new threads. #2 and on take subagent work in order; agents that are off, missing or failing are skipped.",
            inner.width,
        )
        .into_iter()
        .take(2)
        .enumerate()
        {
            line(f, inner.y + 1 + i as u16, Line::styled(row, style(4)));
        }
        line(
            f,
            inner.y + 3,
            Line::styled(
                format!(
                    "   #  {:<12} {:<34} {}",
                    "agent", "harness · model", "state"
                ),
                style(3),
            ),
        );
        let global = s.settings().skip || cfg.skip_flag;
        for (i, a) in s.agents.iter().enumerate() {
            let on = i == s.selected;
            let bg = if on { p[2] } else { p[1] };
            let y = inner.y + 4 + i as u16;
            if y >= inner.y + inner.height.saturating_sub(6) {
                break;
            }
            f.render_widget(
                ratatui::widgets::Block::default().style(Style::default().bg(bg)),
                Rect::new(inner.x - 1, y, inner.width + 2, 1),
            );
            let state = a.problem(cfg).unwrap_or("ready");
            let state_color = match state {
                "ready" => 11,
                "disabled" => 3,
                _ => 10,
            };
            let mut spans = vec![
                Span::styled(
                    if on { " ▸ " } else { "   " },
                    Style::default().fg(p[theme::PRIMARY]).bg(bg),
                ),
                Span::styled(
                    format!("{:<3}", i + 1),
                    Style::default()
                        .fg(p[if a.enabled { theme::PRIMARY } else { 3 }])
                        .bg(bg)
                        .bold(),
                ),
                Span::styled(
                    format!("{:<12} ", ui::fit(&a.name, 12)),
                    Style::default()
                        .fg(p[if a.enabled { 5 } else { 3 }])
                        .bg(bg)
                        .bold(),
                ),
                Span::styled(
                    format!(
                        "{:<34} ",
                        ui::fit(
                            &match &a.effort {
                                Some(e) => format!("{} · {e}", a.label()),
                                None => a.label(),
                            },
                            34
                        )
                    ),
                    Style::default().fg(p[if a.enabled { 4 } else { 3 }]).bg(bg),
                ),
                Span::styled(state, Style::default().fg(p[state_color]).bg(bg)),
            ];
            if a.skip(global) {
                spans.push(Span::styled(
                    "  ⚠ no prompts",
                    Style::default().fg(p[9]).bg(bg),
                ));
            }
            line(f, y, Line::from(spans));
        }
        if s.agents.is_empty() {
            line(
                f,
                inner.y + 4,
                Line::styled(
                    "   No agents · a adds one, /connect installs a harness",
                    style(4),
                ),
            );
        }
        let t = s.settings();
        let base = inner.y + inner.height.saturating_sub(5);
        let setting = |name: &str, value: String, key: &str, warn: bool| {
            Line::from(vec![
                Span::styled(format!(" {name:<25}"), style(4)),
                Span::styled(
                    format!("{value:<12}"),
                    style(if warn { 9 } else { 5 }).bold(),
                ),
                Span::styled(key.to_owned(), style(theme::KEY).bold()),
            ])
        };
        line(
            f,
            base,
            setting(
                "Subagents at once",
                t.max_subagents.to_string(),
                "- +",
                false,
            ),
        );
        line(
            f,
            base + 1,
            setting(
                "Skip permission prompts",
                match (t.skip, cfg.skip_flag) {
                    (true, _) => "on ⚠",
                    (false, true) => "this run ⚠",
                    (false, false) => "off",
                }
                .into(),
                "!",
                t.skip || cfg.skip_flag,
            ),
        );
        line(
            f,
            base + 2,
            setting(
                "Delegate tool",
                if t.delegate { "on" } else { "off" }.into(),
                "t",
                false,
            ),
        );
        let keys = "j/k select  J/K move  space on/off  m model  e effort  s skip  a add  d remove  enter use here";
        if keys.width() <= usize::from(inner.width) {
            line(f, base + 4, ui::hint(keys, p, Some(p[1])));
        } else {
            line(
                f,
                base + 3,
                ui::hint("j/k select  J/K move  space on/off  m model", p, Some(p[1])),
            );
            line(
                f,
                base + 4,
                ui::hint(
                    "e effort  s skip  a add  d remove  enter use here",
                    p,
                    Some(p[1]),
                ),
            );
        }
    }
}
