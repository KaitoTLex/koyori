use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
#[derive(Default)]
pub struct Card {
    pub target: String,
    pub page: usize,
    pub reviewed: bool,
    pub visible: bool,
    pub size: (u16, u16),
    /// Question card: typing an answer of the user's own.
    pub typing: bool,
    /// Question card: asking whether to send the answers (true) or decline.
    pub confirm: Option<bool>,
}
impl App {
    pub fn approvals(&self) -> usize {
        self.run.as_ref().map_or(0, |r| r.requests.len())
    }
    pub fn front(&self) -> Option<&wire::Request> {
        self.run.as_ref()?.requests.front()
    }
    pub fn close_stale(&mut self) {
        if matches!(self.mode, Mode::Review | Mode::Decision(_) | Mode::Question)
            && self.front().is_none_or(|r| r.id != self.card.target)
        {
            self.mode = self.previous;
            self.card = Card::default()
        }
    }
    pub fn modal_key(&mut self, k: KeyEvent, db: &mut Store) -> Result<()> {
        use Mode::*;
        let KeyCode::Char(c) = k.code else {
            return Ok(());
        };
        if !(k.modifiers - KeyModifiers::SHIFT).is_empty() || !self.card.visible {
            return Ok(());
        }
        match self.mode {
            Review => match c {
                'r' if self.draft.text().is_empty() => {
                    self.mode = Normal;
                    self.paste(format!("Reply to request {}: ", self.card.target));
                    self.volatile = true;
                    self.notice = "Draft only; request still pending".into();
                }
                'j' if !self.card.reviewed => {
                    self.card.page += 1;
                    self.card.visible = false;
                }
                'k' => {
                    self.card.page = self.card.page.saturating_sub(1);
                    self.card.visible = false;
                    self.card.reviewed = false
                }
                'X' | 'A'
                    if c == 'X'
                        || (self.card.reviewed && self.front().is_some_and(|r| r.allow)) =>
                {
                    self.mode = Decision(c == 'A');
                    self.card.visible = false
                }
                _ => (),
            },
            Decision(allow) if c == 'y' => {
                let target = &self.card.target;
                self.run
                    .as_mut()
                    .context("request gone")?
                    .answer(target, allow)?;
                db.record(
                    "approval",
                    &format!(
                        "\n{} {target}\n",
                        if allow { "Allowed once" } else { "Declined" }
                    ),
                )?;
                self.close_stale();
            }
            Decision(_) if c == 'n' => self.mode = self.previous,
            _ => (),
        }
        Ok(())
    }
    /// The question card. On the choices: ↑↓ (j k) move, Space picks, 1-9
    /// pick a choice, Enter picks and moves on, ←→ (h l, Tab) change
    /// question, X declines. On the typed answer Enter or Space starts
    /// typing, and Enter keeps what was typed. Esc steps back: out of typing
    /// or the confirmation, then off the card, which keeps the answers.
    pub fn ask_key(&mut self, k: KeyEvent, db: &mut Store) -> Result<()> {
        use KeyCode::*;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if k.code == Esc || (ctrl && k.code == Char('c')) {
            if self.card.confirm.is_some() {
                self.card.confirm = None
            } else if self.card.typing {
                self.card.typing = false
            } else {
                self.mode = self.previous;
                self.card = Card::default()
            }
            return Ok(());
        }
        if !self.card.visible {
            return Ok(());
        }
        if let Some(send) = self.card.confirm {
            match k.code {
                Char('y') if !ctrl => return self.settle(send, db),
                Char('n') if !ctrl => self.card.confirm = None,
                _ => (),
            }
            return Ok(());
        }
        let Some(sheet) = self
            .run
            .as_mut()
            .and_then(|r| r.requests.front_mut())
            .filter(|r| r.id == self.card.target)
            .and_then(|r| r.sheet.as_mut())
        else {
            return Ok(());
        };
        let bare = (k.modifiers - KeyModifiers::SHIFT).is_empty();
        let mut next = false;
        if self.card.typing {
            match k.code {
                Enter => {
                    if sheet.keep_typed() {
                        self.card.typing = false;
                        next = true;
                    } else {
                        self.notice = "Type an answer, or Esc".into()
                    }
                }
                Backspace => sheet.backspace(),
                Char('u') if ctrl => sheet.clear(),
                Up => {
                    self.card.typing = false;
                    sheet.up()
                }
                Tab | BackTab => {
                    self.card.typing = false;
                    let at = sheet.at;
                    sheet.show(if k.code == Tab {
                        at + 1
                    } else {
                        at.saturating_sub(1)
                    })
                }
                Char(c) if bare && !c.is_control() => sheet.type_str(c.encode_utf8(&mut [0; 4])),
                _ => (),
            }
        } else {
            let multi = sheet.question().multi;
            match k.code {
                Up => sheet.up(),
                Down => sheet.down(),
                Char('p') if ctrl => sheet.up(),
                Char('n') if ctrl => sheet.down(),
                Left | BackTab => sheet.show(sheet.at.saturating_sub(1)),
                Right | Tab => sheet.show(sheet.at + 1),
                _ if !bare => (),
                Char('k') => sheet.up(),
                Char('j') => sheet.down(),
                Char('h') => sheet.show(sheet.at.saturating_sub(1)),
                Char('l') => sheet.show(sheet.at + 1),
                Enter | Char(' ') if sheet.on_other() => self.card.typing = true,
                Char(' ') => sheet.pick(),
                Char(c @ '1'..='9') => {
                    let n = c as usize - '1' as usize;
                    if n < sheet.question().choices.len() {
                        sheet.row = n;
                        sheet.pick();
                        next = !multi;
                    }
                }
                // Several allowed: Enter moves on, picking the focused choice if none is.
                Enter => {
                    if !multi || !sheet.answered(sheet.at) {
                        sheet.pick();
                    }
                    next = true;
                }
                Char('X') => self.card.confirm = Some(false),
                _ => (),
            }
        }
        if next {
            match sheet.open() {
                Some(i) => sheet.show(i),
                None => self.card.confirm = Some(true),
            }
        }
        Ok(())
    }
    /// A paste goes into the typed answer when it has focus.
    pub fn ask_paste(&mut self, s: &str) {
        if !self.card.visible || self.card.confirm.is_some() {
            return;
        }
        if let Some(sheet) = self
            .run
            .as_mut()
            .and_then(|r| r.requests.front_mut())
            .filter(|r| r.id == self.card.target)
            .and_then(|r| r.sheet.as_mut())
            .filter(|s| s.on_other())
        {
            self.card.typing = true;
            sheet.type_str(s);
        }
    }
    /// Send the answers, or tell the agent the user declined.
    fn settle(&mut self, send: bool, db: &mut Store) -> Result<()> {
        let target = self.card.target.clone();
        let run = self.run.as_mut().context("request gone")?;
        let line = if send {
            format!("\nAnswered {target} · {}\n", run.reply(&target)?)
        } else {
            run.answer(&target, false)?;
            format!("\nDeclined {target}\n")
        };
        db.record("approval", &line)?;
        self.close_stale();
        Ok(())
    }
    /// Where the question card stands, for the control socket.
    pub fn question_status(&self) -> serde_json::Value {
        let Some(s) = self.front().and_then(|r| r.sheet.as_ref()) else {
            return serde_json::Value::Null;
        };
        serde_json::json!({
            "at": s.at,
            "of": s.list.len(),
            "row": s.row,
            "typing": self.card.typing,
            "confirm": self.card.confirm,
            "answered": (0..s.list.len()).map(|i| s.answered(i)).collect::<Vec<_>>(),
        })
    }
}
