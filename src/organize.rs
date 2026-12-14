use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers};
use engine::board::{Card, Change::*, Snapshot};
use ratatui::{Frame, layout::Rect, style::Style, text::Line};
#[derive(Default)]
pub struct Board {
    pub reply: Option<String>,
    pub confirm: Option<char>,
    pub armed: bool,
    pub data: Snapshot,
    index: usize,
    form: Option<char>,
    buf: String,
    detail: bool,
    offset: usize,
    tab: Tab,
    visible: bool,
    filter: String,
    by_thread: bool,
    results: Vec<Card>,
}
#[derive(Default, PartialEq, Copy, Clone)]
enum Tab {
    #[default]
    Mine,
    Plan,
    Activity,
    Inbox,
}
use self::Tab::*;
impl Board {
    pub fn label(&self) -> &'static str {
        if self.detail {
            "Detail"
        } else {
            match self.tab {
                Mine => "Todos",
                Plan => "Plan",
                Activity => "Activity",
                Inbox => "Inbox",
            }
        }
    }
    pub fn filtered(&self) -> usize {
        if self.filter.is_empty() {
            0
        } else {
            self.results.len()
        }
    }
    fn apply(&mut self) {
        self.results.clear();
        if !self.filter.is_empty() {
            self.results.extend(
                self.data
                    .activity
                    .iter()
                    .filter(|c| {
                        if self.filter == "Decision" && !self.by_thread {
                            c.title == "Decision"
                        } else if self.by_thread {
                            c.session == self.filter
                        } else {
                            c.detail.contains(&self.filter)
                        }
                    })
                    .cloned(),
            );
        }
    }
    fn list(&self) -> &[Card] {
        match self.tab {
            Mine => &self.data.mine,
            Plan => &self.data.plan,
            Activity if !self.filter.is_empty() => &self.results,
            Activity => &self.data.activity,
            Inbox => &self.data.inbox,
        }
    }
    pub fn open(&mut self, action: Action) {
        self.tab = match action {
            Action::Activity => Activity,
            Action::Inbox => Inbox,
            _ => Mine,
        };
        self.index = 0;
        self.detail = false;
        self.confirm = None;
        self.form = None;
    }
    pub fn refresh(&mut self, db: &Store) -> Result<()> {
        let old = self.list().get(self.index).map(|c| (c.id, c.rev));
        self.data = db.board()?;
        self.apply();
        if old != self.list().get(self.index).map(|c| (c.id, c.rev)) {
            self.confirm = None;
            self.detail = false;
            self.form = None;
            self.visible = false;
        }
        self.index = self.index.min(self.list().len().saturating_sub(1));
        Ok(())
    }
    pub fn key(&mut self, k: KeyEvent, db: &mut Store) -> Result<bool> {
        if !(k.modifiers - KeyModifiers::SHIFT).is_empty() {
            return Ok(false);
        }
        let row = self.list().get(self.index).cloned();
        if let Some(key) = self.confirm.take() {
            if self.armed && k.code == Char('y') {
                db.resolve(row.as_ref().context("Stale gate")?, key)?;
                self.detail = false;
                self.refresh(db)?;
            }
            self.armed = false;
            return Ok(false);
        }
        if self.tab == Activity && !self.detail && self.form.is_none() && k.code == Char('d') {
            self.filter = "Decision".into();
            self.by_thread = false;
            self.index = 0;
            self.apply();
            return Ok(false);
        }
        if let Some(c) = &row
            && self.detail
            && self.visible
        {
            if (self.tab == Activity && c.title == "Decision" && k.code == Char('!'))
                || (c.kind == "Gate" && k.code == Char('r'))
            {
                ensure!(db.owns(&c.session)?, "Open the owning thread");
                self.reply = Some(format!(
                    "{} #{} {}: ",
                    if c.kind == "Gate" { "Reply" } else { "Veto" },
                    c.id,
                    if c.kind == "Gate" {
                        c.title.clone()
                    } else {
                        c.detail.replace('\n', " ")
                    }
                ));
                return Ok(true);
            }
            if c.kind == "Gate"
                && let Char(key @ ('A' | 'X')) = k.code
            {
                self.confirm = Some(key);
                self.armed = false;
                return Ok(false);
            }
        }
        if let Some(c) = &row
            && self.form.is_none()
        {
            match k.code {
                Char('m') if self.tab == Activity => {
                    db.acknowledge(c.id)?;
                    return Ok(false);
                }
                Char(key)
                    if (self.tab == Plan && key == 'p')
                        || (self.tab == Inbox
                            && self.detail
                            && self.visible
                            && matches!(key, 'A' | 'X' | 'm')) =>
                {
                    db.resolve(c, key)?;
                    self.detail = false;
                    self.refresh(db)?;
                    return Ok(false);
                }
                _ => (),
            }
        }
        let op = if let Some(form) = self.form {
            match k.code {
                Esc => {
                    self.form = None;
                    return Ok(false);
                }
                Enter if matches!(form, 't' | 'f') && self.tab == Activity => {
                    self.by_thread = form == 't';
                    self.filter = std::mem::take(&mut self.buf);
                    self.index = 0;
                    self.form = None;
                    self.apply();
                    return Ok(false);
                }
                Char(c @ '1'..='4') if form == 's' => {
                    Set(["todo", "doing", "blocked", "done"][c as usize - '1' as usize])
                }
                Enter if form != 's' => match form {
                    '+' => Add(&self.buf),
                    'e' => Edit(&self.buf),
                    _ => Tag(&self.buf),
                },
                _ => {
                    match k.code {
                        Backspace => {
                            self.buf.pop();
                        }
                        Char(c) if form != 's' && self.buf.len() < 512 => self.buf.push(c),
                        _ => (),
                    };
                    return Ok(false);
                }
            }
        } else if self.detail {
            match k.code {
                Esc | Enter => self.detail = false,
                Char('j') | Down => self.offset += 1,
                Char('k') | Up => self.offset = self.offset.saturating_sub(1),
                _ => (),
            };
            return Ok(false);
        } else {
            match k.code {
                Esc => return Ok(true),
                Char('j' | ']') | Down => {
                    self.index = (self.index + 1).min(self.list().len().saturating_sub(1));
                    return Ok(false);
                }
                Char('k' | '[') | Up => {
                    self.index = self.index.saturating_sub(1);
                    return Ok(false);
                }
                Enter if row.is_some() => {
                    self.detail = true;
                    self.visible = false;
                    self.offset = 0;
                    return Ok(false);
                }
                Char(c @ ('1' | '2')) if matches!(self.tab, Mine | Plan) => {
                    self.tab = if c == '1' { Mine } else { Plan };
                    self.index = 0;
                    return Ok(false);
                }
                Char(c @ ('t' | 'f')) if self.tab == Activity => {
                    self.form = Some(c);
                    self.buf.clear();
                    return Ok(false);
                }
                Char('c') if self.tab == Activity => {
                    self.filter.clear();
                    self.index = 0;
                    return Ok(false);
                }
                _ if self.tab != Mine => return Ok(false),
                Char(c @ ('+' | 'e' | 't' | 's')) if c == '+' || row.is_some() => {
                    self.form = Some(c);
                    self.buf.clear();
                    return Ok(false);
                }
                Char('x') => Set(if row.as_ref().is_some_and(|x| x.state == "done") {
                    "todo"
                } else {
                    "done"
                }),
                Char('J') => Move(1),
                Char('K') => Move(-1),
                Char('L') => Link,
                _ => return Ok(false),
            }
        };
        let id = db.change(row.as_ref(), op)?;
        self.form = None;
        self.refresh(db)?;
        self.index = self.list().iter().position(|c| c.id == id).unwrap_or(0);
        Ok(false)
    }
    pub fn draw(
        &mut self,
        f: &mut Frame,
        accent: Style,
        hint: Style,
        notice: &str,
        approvals: usize,
    ) {
        let (w, h) = (f.area().width, f.area().height);
        let rect = |y| Rect::new(1, y, w - 2, 1);
        let title = match self.tab {
            Mine => "1 Mine  2 Plan",
            Plan => "1 Mine  2 Plan (agent)",
            Inbox => "Needs you",
            Activity if w < 60 => "Catch-up",
            Activity => "Activity",
        };
        let mut head = title.to_owned();
        let inbox = self.data.inbox.len() + approvals;
        if inbox > 0 {
            head.push_str(&format!("  Inbox {inbox}"));
        }
        if self.data.unseen > 0 {
            head.push_str(&format!("  new {}", self.data.unseen));
        }
        f.render_widget(Line::styled(head, accent), rect(0));
        if approvals > 0 {
            f.render_widget(
                Line::styled(format!("Approval x{approvals} · Esc :review or gt"), accent),
                rect(1),
            );
        } else if self.tab == Activity && !self.filter.is_empty() {
            f.render_widget(format!("Filter: {}", self.filter), rect(1));
        }
        let room = (h - 5) as usize;
        let keys = if self.detail {
            if let Some(c) = self.list().get(self.index) {
                let lines = ui::rows(
                    &format!(
                        "#{} / {} / {}\n{}\n{}\nThreads: {}\n{}",
                        c.id, c.session, c.state, c.title, c.tag, c.links, c.detail
                    ),
                    w - 2,
                );
                self.visible = self.offset + room >= lines.len();
                self.offset = self.offset.min(lines.len().saturating_sub(room));
                for (i, l) in lines.into_iter().skip(self.offset).take(room).enumerate() {
                    f.render_widget(l, rect(i as u16 + 2));
                }
            }
            match self.list().get(self.index).map(|c| c.kind.as_str()) {
                Some("Gate") if self.visible => "A accept X decline r draft (no resume)",
                _ if self.tab == Activity
                    && self.visible
                    && self
                        .list()
                        .get(self.index)
                        .is_some_and(|c| c.title == "Decision") =>
                {
                    "! veto to draft · Esc back"
                }
                Some("Proposal") if self.visible => "A accept  X reject  Esc back",
                Some("Review" | "Failure") if self.visible => "m mark reviewed  Esc back",
                _ => "j/k scroll  Esc back",
            }
        } else {
            if self.list().is_empty() && approvals == 0 {
                f.render_widget(
                    if self.tab == Inbox {
                        "Nothing needs you"
                    } else {
                        "No items"
                    },
                    rect(2),
                );
            }
            for (i, c) in self
                .list()
                .iter()
                .enumerate()
                .skip(self.index.saturating_sub(room - 1))
                .take(room)
            {
                let selected = i == self.index;
                let line = Line::from(format!(
                    "{}{} {} {} {} {}",
                    if selected { ">" } else { " " },
                    if c.linked { "*" } else { " " },
                    c.state,
                    c.title,
                    c.tag,
                    c.session
                ));
                f.render_widget(
                    if selected { line.style(accent) } else { line },
                    rect(2 + (i - self.index.saturating_sub(room - 1)) as u16),
                );
            }
            match self.tab {
                Mine => "+ add e edit t tag s state x done J/K move",
                Plan => "Read-only  p promote",
                Inbox => "[ ] browse  Enter evidence  Esc back",
                Activity if w < 60 => "m seen  t thread  f find  d decisions  c X",
                Activity => "m seen t thread f find d decisions c clear",
            }
        };
        let prompt = match self.form {
            Some('s') => "1 todo 2 doing 3 blocked 4 done".into(),
            Some(c) => format!("{c} text: {}_", self.buf),
            None if self.tab == Mine => "j/k  L link  Enter detail  Esc back".into(),
            None => "j/k  Enter detail  Esc back".into(),
        };
        f.render_widget(Line::styled(notice, accent), rect(h - 3));
        f.render_widget(Line::styled(keys, hint), rect(h - 2));
        let prompt = if let Some(key) = self.confirm {
            self.armed = true;
            format!(
                "Confirm {key} #{}? y yes / n back",
                self.list()[self.index].id
            )
        } else {
            prompt
        };
        f.render_widget(Line::styled(prompt, accent), rect(h - 1));
    }
}
