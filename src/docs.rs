use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use engine::docs::Journal;

#[derive(serde::Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Preset {
    harness: String,
    route: String,
    model: String,
    effort: String,
    prompt: String,
    tokens: i64,
}
impl Default for Preset {
    fn default() -> Self {
        Self{harness:String::new(),route:"offline".into(),model:"extract".into(),effort:"low".into(),tokens:0,prompt:"Explain purpose, fit, reading order, risks and undecided points. Cite file:line. Say when unsure. No praise or diff repetition.".into()}
    }
}
impl Preset {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.harness == "fixture"
                && self.route == "offline"
                && self.model == "extract"
                && self.effort == "low"
                && (1..=100000000).contains(&self.tokens)
                && self.prompt.len() <= 512
                && !self.prompt.trim().is_empty(),
            "Docs requires offline fixture and positive token budget"
        );
        Ok(())
    }
}

#[derive(Default)]
pub struct View {
    pub session: Option<fixture::Session>,
    preset: Option<Preset>,
    pub usage: (i64, i64, i64),
    answer: String,
    pub confirm: bool,
    pub journal: Journal,
    page: usize,
    depth: Option<usize>,
    draft: String,
    preview: Option<String>,
    link: usize,
    scroll: usize,
    loaded: bool,
}
fn clean(s: &str, n: usize) -> String {
    s.chars()
        .take(n)
        .map(|c| if files::safe(c) { c } else { ' ' })
        .collect()
}
fn links(map: &str) -> Vec<&str> {
    map.lines()
        .filter_map(|s| s.split_whitespace().next())
        .collect()
}
fn revise(root: &Path, old: &str, text: &str) -> String {
    let mut rows = Vec::new();
    for word in text.split_whitespace().take(100) {
        let word = word.trim_matches(['`', '"', '\'', ',', '(', ')', ';']);
        let mut parts = word.split(':');
        let path = parts.next().unwrap_or_default();
        if !path.contains('.') || path.len() > 200 || path.starts_with('/') {
            continue;
        }
        let line = parts
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(1);
        let Ok(lines) = files::snapshot(root, path) else {
            continue;
        };
        if line == 0 || line > lines.len() {
            continue;
        }
        let relation = lines
            .iter()
            .map(|s| s.trim())
            .find(|s| {
                ["mod ", "use ", "import ", "from ", "pub mod "]
                    .iter()
                    .any(|p| s.starts_with(p))
            })
            .unwrap_or("connections unknown");
        let row = format!("{path}:{line}  {}", clean(relation, 96));
        if !rows.contains(&row) {
            rows.push(row);
        }
        if rows.len() == 8 {
            break;
        }
    }
    for row in old.lines() {
        if rows.len() == 24 {
            break;
        }
        if !rows
            .iter()
            .any(|r| r.split_once(' ').map(|a| a.0) == row.split_once(' ').map(|a| a.0))
        {
            rows.push(row.into());
        }
    }
    rows.join("\n")
}
impl View {
    pub fn open(&mut self) {
        self.page = 0;
        self.loaded = false;
        self.scroll = 0;
        self.preview = None;
        self.link = 0;
    }
    pub fn suspend(&mut self) {
        self.stop();
        self.loaded = false;
    }
    pub fn stop(&mut self) {
        self.session = None;
        self.confirm = false;
    }
    fn request(&mut self, db: &Store, q: &str, source: &str, link: &str) -> Result<(String, i64)> {
        let s = self
            .session
            .as_mut()
            .context("Ask disabled: evidence only")?;
        let p = self.preset.as_ref().context("No preset")?;
        let frame = format!(
            "{}\t{}\t{}\t{}\t{}",
            clean(&p.prompt, 512),
            self.depth.unwrap_or(1),
            clean(q, 256),
            clean(source, 160),
            clean(link, 96)
        );
        db.reserve_docs((frame.len() + fixture::MAX) as i64, p.tokens)?;
        let answer = s.request(&frame);
        if answer.is_err() {
            self.stop();
        }
        answer.map(|reply| {
            let cost = (frame.len() + reply.len()) as i64;
            (reply, cost)
        })
    }
    pub fn sync(&mut self, db: &Store, preset: Option<&Preset>) -> Result<bool> {
        if !self.loaded || self.preset.as_ref() != preset {
            self.stop();
            self.preset = preset.cloned();
            self.usage = db.docs_usage()?;
            if preset.is_some() && self.usage.1 == 0 {
                self.session = fixture::Session::start().ok();
            }
            self.journal = db.journal()?;
            self.loaded = true;
        }
        let pending = db.pending_docs()?;
        let more = pending.len() == 8;
        for e in pending {
            let goal = clean(&e.goal, 240);
            let result = clean(&e.result, 480);
            let diff = if db.history().last().is_some_and(|t| t.id == e.turn)
                && db.checkpoint == "ready"
            {
                db.diff(1).unwrap_or_default()
            } else {
                String::new()
            };
            let paths = diff
                .lines()
                .filter_map(|s| s.strip_prefix("+++ b/"))
                .take(8)
                .collect::<Vec<_>>()
                .join(" ");
            let map = revise(
                db.root().unwrap_or(Path::new("")),
                &self.journal.map,
                &format!("{goal} {paths} {result}"),
            );
            let mut body = format!(
                "#{}  {goal}\nReported: {result}\nObserved paths: {}",
                e.seq,
                if paths.is_empty() { "unknown" } else { &paths }
            );
            let mut cost = None;
            if self.session.is_some()
                && let Ok((reply, n)) = self.request(
                    db,
                    "",
                    &body,
                    map.lines().next().unwrap_or("no verified link"),
                )
            {
                body.push_str(&format!("\nFixture: {reply}"));
                cost = Some(n);
            }
            db.document(&e, &body, &map, cost)?;
            self.usage = db.docs_usage()?;
            self.journal = db.journal()?;
        }
        Ok(more)
    }
    fn depth(&self) -> usize {
        self.depth.unwrap_or(1)
    }
    fn follow(&mut self, root: &Path) -> Result<()> {
        let (path, n) = links(&self.journal.map)
            .get(self.link)
            .and_then(|s| s.rsplit_once(':'))
            .context("No file link")?;
        let n = n.parse::<usize>()?;
        let lines = files::snapshot(root, path)?;
        ensure!(n > 0 && n <= lines.len(), "Line no longer available");
        let mut s = format!("{path}:{n}\n");
        for (i, line) in lines.iter().enumerate().skip(n - 1).take(100) {
            s.push_str(&format!("{}  {line}\n", i + 1));
        }
        self.preview = Some(s);
        self.scroll = 0;
        Ok(())
    }
}
impl View {
    /// Ask about the latest work; the answer shows on the Ask page.
    pub fn ask(&mut self, db: &mut Store, question: &str) -> Result<()> {
        let question = clean(question.trim(), 256);
        let source = self
            .journal
            .entries
            .first()
            .cloned()
            .unwrap_or_else(|| "No completed turns".into());
        let map = self.journal.map.clone();
        self.page = 3;
        self.preview = None;
        self.scroll = 0;
        let (reply, cost) = self.request(
            db,
            &question,
            &source,
            map.lines().nth(self.link).unwrap_or("no verified link"),
        )?;
        db.settle_docs(cost, false)?;
        self.usage = db.docs_usage()?;
        self.draft = question;
        self.answer = reply;
        Ok(())
    }
    /// Close an open file preview; false when there was none.
    pub fn close_preview(&mut self) -> bool {
        self.scroll = 0;
        self.preview.take().is_some()
    }
    pub fn page(&self) -> &'static str {
        ["Now", "Walkthrough", "Map", "Ask"][self.page]
    }
    /// One status line: depth, usage, the selected file link.
    pub fn status(&self) -> String {
        let meter = if let (Some(_), Some(p)) = (&self.session, &self.preset) {
            format!(
                "{} tokens · {} left",
                self.usage.0,
                (p.tokens - self.usage.0).max(0)
            )
        } else {
            "evidence only".into()
        };
        format!(
            "{} · {meter} · {}",
            ["skim", "normal", "teach"][self.depth()],
            links(&self.journal.map)
                .get(self.link)
                .unwrap_or(&"no file links")
        )
    }
    /// The latest journal entry's first line, for the side pane.
    pub fn latest(&self) -> Option<&str> {
        self.journal.entries.first()?.lines().next()
    }
    /// The page body as rows of `width`, scrolled to fit `room`.
    pub fn rows(&mut self, history: &[engine::Turn], width: u16, room: usize) -> Vec<String> {
        let depth = self.depth();
        let body = if let Some(s) = &self.preview {
            s.clone()
        } else {
            match self.page {
                0 => history
                    .last()
                    .map(|t| {
                        format!(
                            "Worker {}\n{}",
                            t.state,
                            clean(&t.prompt, usize::from(width) * 2)
                        )
                    })
                    .unwrap_or_else(|| "Worker idle".into()),
                1 if self.journal.entries.is_empty() => {
                    "Nothing documented yet. Finished turns appear here as they complete.".into()
                }
                1 => self
                    .journal
                    .entries
                    .iter()
                    .map(|s| {
                        if depth == 0 {
                            s.lines().next().unwrap_or_default()
                        } else {
                            s
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                2 => format!("Recent references / dependencies\n{}", self.journal.map),
                _ if self.draft.is_empty() => {
                    "Type a question in the prompt and press enter.".into()
                }
                _ => format!("Q: {}\n\n{}", self.draft, self.answer),
            }
        };
        let mut rows = ui::rows(&body, width);
        if depth == 2 && self.preview.is_none() && self.page < 3 {
            rows.extend(ui::rows("Read file:line first. Rust mod declares a module; use imports names. Reports are not proof of a change.",width));
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(room));
        rows.into_iter().skip(self.scroll).take(room).collect()
    }
}
impl App {
    /// Reading keys in the Docs lane: pages, scrolling, file links.
    pub fn docs_nav(&mut self, k: KeyEvent, db: &mut Store) -> Result<bool> {
        let d = &mut self.docs;
        if !(k.modifiers - M::SHIFT).is_empty() {
            return Ok(false);
        }
        if std::mem::take(&mut d.confirm) {
            if k.code == Char('y') {
                db.change(None, engine::board::Change::Add(&d.answer))?;
                self.notice = "Added to Mine".into();
            }
            return Ok(true);
        }
        match k.code {
            Char('z') => d.depth = Some((d.depth() + 1) % 3),
            Char('t') if d.page == 3 && !d.answer.is_empty() && d.preview.is_none() => {
                d.confirm = true;
                self.notice = "Add the answer as a todo? y / any key".into();
            }
            Char(c @ '1'..='4') => {
                d.page = c as usize - '1' as usize;
                d.preview = None;
                d.scroll = 0;
            }
            Char('j') | Down => d.scroll = d.scroll.saturating_add(1),
            Char('k') | Up => d.scroll = d.scroll.saturating_sub(1),
            Char('[' | ']') => {
                let n = links(&d.journal.map).len().max(1);
                d.link = (d.link + if k.code == Char(']') { 1 } else { n - 1 }) % n;
            }
            Char('e') => d.follow(&self.project)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}
