use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
#[derive(Default)]
pub struct Card {
    pub target: String,
    pub page: usize,
    pub reviewed: bool,
    pub visible: bool,
    pub size: (u16, u16),
}
impl App {
    pub fn approvals(&self) -> usize {
        self.run.as_ref().map_or(0, |r| r.requests.len())
    }
    pub fn front(&self) -> Option<&wire::Request> {
        self.run.as_ref()?.requests.front()
    }
    pub fn close_stale(&mut self) {
        if matches!(self.mode, Mode::Review | Mode::Decision(_))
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
}
