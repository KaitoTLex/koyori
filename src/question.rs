//! Questions an agent asks the user mid-turn: Claude Code's AskUserQuestion
//! and Codex's request_user_input. A sheet holds the questions, what the
//! user has picked or typed so far and where the card is. It lives on the
//! pending request, so closing the card keeps the answers.
use serde_json::{Map, Value as V, json};
use std::collections::HashSet;

/// The free-form row's label in Codex's own client, sent along with a note.
const NONE: &str = "None of the above";
const QUESTIONS: usize = 8;
const CHOICES: usize = 12;
const TYPED: usize = 4000;

pub struct Choice {
    /// As the agent sent it: an answer names the choice by its label.
    label: String,
    pub shown: String,
    pub about: String,
}
pub struct Question {
    /// Codex's question id; Claude Code keys answers by the question's text.
    key: String,
    pub header: String,
    pub text: String,
    pub choices: Vec<Choice>,
    pub multi: bool,
    /// The user may type an answer of their own.
    pub other: bool,
    /// Codex's isSecret: masked on screen and left out of the transcript.
    pub secret: bool,
}
pub struct Sheet {
    pub list: Vec<Question>,
    /// Per question, whether each choice is picked; the last entry is the
    /// typed answer.
    picks: Vec<Vec<bool>>,
    typed: Vec<String>,
    /// The question on screen and its focused row: the choices, then the
    /// typed answer.
    pub at: usize,
    pub row: usize,
}
/// A transcript line koyori wrote about a question, "Question ID · … ·
/// :review" or "Answered ID · …": whether it holds the answers, and its
/// text after the request ID.
pub fn line(l: &str) -> Option<(bool, &str)> {
    let (answered, rest) = match l.strip_prefix("Question ") {
        Some(rest) => (false, rest),
        None => (true, l.strip_prefix("Answered ")?),
    };
    let (id, text) = rest.split_once(" · ")?;
    if id.is_empty() || id.contains(' ') {
        return None;
    }
    if answered {
        Some((true, text))
    } else {
        Some((false, text.strip_suffix(" · :review")?))
    }
}
/// Text for the card: controls become spaces, and bidi and zero-width marks,
/// which could reorder or hide text, show as �. At most `n` characters.
pub fn plain(s: &str, n: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i == n {
            out.push('…');
            break;
        }
        out.push(match c {
            c if c.is_control() => ' ',
            '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => '\u{fffd}',
            c => c,
        });
    }
    out
}
fn choices(options: &V) -> Option<Vec<Choice>> {
    let list = match options {
        V::Null => return Some(vec![]),
        o => o.as_array()?,
    };
    list.iter()
        .map(|o| {
            let label = o["label"].as_str().filter(|l| !l.trim().is_empty())?;
            Some(Choice {
                label: label.to_owned(),
                shown: plain(label, 200),
                about: plain(o["description"].as_str().unwrap_or_default(), 600),
            })
        })
        .collect()
}
fn text(q: &V) -> Option<&str> {
    q["question"].as_str().filter(|t| !t.trim().is_empty())
}
impl Sheet {
    /// AskUserQuestion's input: questions with a header, options (label and
    /// description) and multiSelect. Claude Code always takes a typed answer.
    pub fn from_claude(input: &V) -> Option<Self> {
        let mut list = vec![];
        for q in input["questions"].as_array()? {
            let asked = text(q)?;
            list.push(Question {
                key: asked.to_owned(),
                header: plain(q["header"].as_str().unwrap_or_default(), 40),
                text: plain(asked, 2000),
                choices: choices(&q["options"])?,
                multi: q["multiSelect"] == true,
                other: true,
                secret: false,
            });
        }
        Self::new(list)
    }
    /// request_user_input's params: questions by id, with options or none
    /// (free-form only); isOther adds a typed answer to the options.
    pub fn from_codex(params: &V) -> Option<Self> {
        let mut list = vec![];
        for q in params["questions"].as_array()? {
            let choices = choices(&q["options"])?;
            list.push(Question {
                key: q["id"].as_str().filter(|i| !i.is_empty())?.to_owned(),
                header: plain(q["header"].as_str().unwrap_or_default(), 40),
                text: plain(text(q)?, 2000),
                other: q["isOther"] == true || choices.is_empty(),
                choices,
                multi: false,
                secret: q["isSecret"] == true,
            });
        }
        Self::new(list)
    }
    fn new(list: Vec<Question>) -> Option<Self> {
        let keys: HashSet<&str> = list.iter().map(|q| q.key.as_str()).collect();
        let fits = !list.is_empty()
            && list.len() <= QUESTIONS
            && keys.len() == list.len()
            && list.iter().all(|q| q.choices.len() <= CHOICES);
        fits.then(|| Self {
            picks: list
                .iter()
                .map(|q| vec![false; q.choices.len() + 1])
                .collect(),
            typed: vec![String::new(); list.len()],
            list,
            at: 0,
            row: 0,
        })
    }
    pub fn question(&self) -> &Question {
        &self.list[self.at]
    }
    /// Rows of the question on screen: its choices, then the typed answer.
    pub fn rows(&self) -> usize {
        let q = self.question();
        q.choices.len() + usize::from(q.other)
    }
    pub fn on_other(&self) -> bool {
        self.question().other && self.row == self.question().choices.len()
    }
    pub fn picked(&self, i: usize, row: usize) -> bool {
        self.picks[i][row]
    }
    pub fn typed(&self, i: usize) -> &str {
        &self.typed[i]
    }
    pub fn answered(&self, i: usize) -> bool {
        !self.parts(i).is_empty()
    }
    /// The first question without an answer.
    pub fn missing(&self) -> Option<usize> {
        (0..self.list.len()).find(|i| !self.answered(*i))
    }
    /// After question `at`, the next one without an answer, coming round.
    pub fn open(&self) -> Option<usize> {
        let n = self.list.len();
        (1..=n)
            .map(|d| (self.at + d) % n)
            .find(|i| !self.answered(*i))
    }
    pub fn up(&mut self) {
        self.row = self.row.saturating_sub(1);
    }
    pub fn down(&mut self) {
        self.row = (self.row + 1).min(self.rows() - 1);
    }
    /// Show question `i`, focused on its first pick.
    pub fn show(&mut self, i: usize) {
        self.at = i.min(self.list.len() - 1);
        let first = self.picks[self.at].iter().position(|p| *p).unwrap_or(0);
        self.row = first.min(self.rows() - 1);
    }
    /// Pick the focused row: the only pick, or toggled where several are
    /// allowed. The typed answer counts only with text.
    pub fn pick(&mut self) {
        let (i, row) = (self.at, self.row);
        if self.on_other() && self.typed[i].trim().is_empty() {
            return;
        }
        if self.list[i].multi {
            self.picks[i][row] ^= true;
        } else {
            self.picks[i].fill(false);
            self.picks[i][row] = true;
        }
    }
    /// Pick the typed answer, if there is one.
    pub fn keep_typed(&mut self) -> bool {
        let i = self.at;
        if self.typed[i].trim().is_empty() {
            return false;
        }
        if !self.list[i].multi {
            self.picks[i].fill(false);
        }
        let n = self.list[i].choices.len();
        self.picks[i][n] = true;
        true
    }
    /// Type into the answer of the question on screen; while it has text it
    /// is picked (the only pick unless several are allowed).
    pub fn type_str(&mut self, s: &str) {
        let i = self.at;
        let room = TYPED.saturating_sub(self.typed[i].chars().count());
        self.typed[i].extend(
            s.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(room),
        );
        self.retyped();
    }
    pub fn backspace(&mut self) {
        self.typed[self.at].pop();
        self.retyped();
    }
    pub fn clear(&mut self) {
        self.typed[self.at].clear();
        self.retyped();
    }
    fn retyped(&mut self) {
        if !self.keep_typed() {
            let n = self.list[self.at].choices.len();
            self.picks[self.at][n] = false;
        }
    }
    /// What question `i` is answered with: picked labels, then typed text.
    fn parts(&self, i: usize) -> Vec<&str> {
        let q = &self.list[i];
        let mut out: Vec<&str> = q
            .choices
            .iter()
            .zip(&self.picks[i])
            .filter(|(_, p)| **p)
            .map(|(c, _)| c.label.as_str())
            .collect();
        let typed = self.typed[i].trim();
        if self.picks[i][q.choices.len()] && !typed.is_empty() {
            out.push(typed);
        }
        out
    }
    /// Claude Code's answers: each question's text names the picked label,
    /// several joined with ", ", or the typed answer.
    pub fn claude_answers(&self) -> V {
        V::Object(
            self.list
                .iter()
                .enumerate()
                .map(|(i, q)| (q.key.clone(), json!(self.parts(i).join(", "))))
                .collect(),
        )
    }
    /// Codex's answers by question id, as its own client sends them: the
    /// picked label, or a typed answer as a note after "None of the above".
    pub fn codex_answers(&self) -> V {
        let mut map = Map::new();
        for (i, q) in self.list.iter().enumerate() {
            let mut list: Vec<String> = q
                .choices
                .iter()
                .zip(&self.picks[i])
                .filter(|(_, p)| **p)
                .map(|(c, _)| c.label.clone())
                .collect();
            let typed = self.typed[i].trim();
            if self.picks[i][q.choices.len()] && !typed.is_empty() {
                if !q.choices.is_empty() {
                    list.push(NONE.into());
                }
                list.push(format!("user_note: {typed}"));
            }
            map.insert(q.key.clone(), json!({ "answers": list }));
        }
        json!({ "answers": map })
    }
    /// Question `i`'s answer for the card; a secret one as dots.
    pub fn shown(&self, i: usize) -> String {
        let q = &self.list[i];
        let mut out: Vec<String> = q
            .choices
            .iter()
            .zip(&self.picks[i])
            .filter(|(_, p)| **p)
            .map(|(c, _)| c.shown.clone())
            .collect();
        let typed = self.typed[i].trim();
        if self.picks[i][q.choices.len()] && !typed.is_empty() {
            out.push(if q.secret {
                "•".repeat(8)
            } else {
                plain(typed, 400)
            });
        }
        out.join(", ")
    }
    /// A short name for question `i`: its header, else its text.
    pub fn name(&self, i: usize) -> String {
        let q = &self.list[i];
        if q.header.trim().is_empty() {
            plain(&q.text, 60)
        } else {
            q.header.clone()
        }
    }
    /// The first question on one line, for the banner, inbox and transcript.
    pub fn headline(&self) -> String {
        let q = &self.list[0];
        let mut line = if q.header.trim().is_empty() {
            plain(&q.text, 160)
        } else {
            plain(&format!("{}: {}", q.header, q.text), 160)
        };
        if self.list.len() > 1 {
            line.push_str(&format!(" (+{} more)", self.list.len() - 1));
        }
        line
    }
    /// The answers on one line for the transcript; secret ones stay out.
    pub fn record(&self) -> String {
        (0..self.list.len())
            .map(|i| {
                let answer = if self.list[i].secret {
                    "(hidden)".to_owned()
                } else {
                    plain(&self.shown(i), 400)
                };
                format!("{}: {answer}", self.name(i))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn claude() -> Sheet {
        Sheet::from_claude(&json!({"questions":[
            {"question":"Which color?","header":"Color","multiSelect":false,
             "options":[{"label":"Pink","description":"warm"},{"label":"Purple","description":"cool"}]},
            {"question":"Which parts?","header":"Parts","multiSelect":true,
             "options":[{"label":"Intro","description":""},{"label":"Outro"}]}]}))
        .unwrap()
    }
    #[test]
    fn claude_answers_by_question_text() {
        let mut s = claude();
        assert_eq!(s.missing(), Some(0));
        s.row = 1;
        s.pick();
        assert_eq!(s.open(), Some(1));
        s.show(1);
        assert_eq!(s.row, 0);
        s.pick();
        s.down();
        s.pick();
        assert!(s.missing().is_none());
        assert_eq!(
            s.claude_answers(),
            json!({"Which color?":"Purple","Which parts?":"Intro, Outro"})
        );
        // Toggled off again; a typed answer joins the picked labels.
        s.pick();
        s.down();
        assert!(s.on_other());
        s.type_str("Credits\n");
        assert_eq!(s.claude_answers()["Which parts?"], json!("Intro, Credits"));
        assert_eq!(s.record(), "Color: Purple · Parts: Intro, Credits");
        assert_eq!(s.headline(), "Color: Which color? (+1 more)");
    }
    #[test]
    fn one_pick_unless_several_are_allowed() {
        let mut s = claude();
        s.pick();
        s.down();
        s.pick();
        assert_eq!(s.shown(0), "Purple");
        // Typing replaces a single pick; clearing it leaves none.
        s.down();
        s.type_str("teal");
        assert_eq!(s.shown(0), "teal");
        assert!(!s.picked(0, 1));
        s.clear();
        assert!(!s.answered(0));
        // An empty typed answer can't be picked.
        s.pick();
        assert!(!s.answered(0));
        s.type_str("x");
        s.backspace();
        assert!(!s.keep_typed() && !s.answered(0));
    }
    #[test]
    fn codex_answers_like_its_own_client() {
        let mut s = Sheet::from_codex(&json!({"threadId":"t","turnId":"u","itemId":"i","isBlocking":true,
            "questions":[
                {"id":"db","header":"Database","question":"Which one?","isOther":true,"isSecret":false,
                 "options":[{"label":"Postgres (Recommended)","description":"robust"},{"label":"SQLite","description":"simple"}]},
                {"id":"key","header":"Key","question":"Your API key?","isOther":false,"isSecret":true,"options":null}]}))
        .unwrap();
        assert!(s.list[0].other && s.list[1].other && s.list[1].secret);
        s.pick();
        s.show(1);
        assert!(s.on_other());
        s.type_str("sk-123");
        assert_eq!(
            s.codex_answers(),
            json!({"answers":{"db":{"answers":["Postgres (Recommended)"]},"key":{"answers":["user_note: sk-123"]}}})
        );
        assert_eq!(s.shown(1), "••••••••");
        assert_eq!(
            s.record(),
            "Database: Postgres (Recommended) · Key: (hidden)"
        );
        s.show(0);
        s.down();
        s.down();
        s.type_str("MySQL");
        assert_eq!(
            s.codex_answers()["answers"]["db"],
            json!({"answers":["None of the above","user_note: MySQL"]})
        );
    }
    #[test]
    fn malformed_questions_are_refused() {
        for input in [
            json!({}),
            json!({"questions":[]}),
            json!({"questions":[{"question":"","options":[]}]}),
            json!({"questions":[{"question":"Q","options":[{"label":""}]}]}),
            json!({"questions":[{"question":"Q","options":[]},{"question":"Q","options":[]}]}),
        ] {
            assert!(Sheet::from_claude(&input).is_none(), "{input}");
        }
        assert!(
            Sheet::from_codex(&json!({"questions":[{"question":"Q","options":null}]})).is_none()
        );
        let free =
            Sheet::from_claude(&json!({"questions":[{"question":"Q","options":[]}]})).unwrap();
        assert_eq!(free.rows(), 1);
    }
    #[test]
    fn transcript_lines() {
        assert_eq!(
            line("Question ask1 · Color: Which? · :review"),
            Some((false, "Color: Which?"))
        );
        assert_eq!(
            line("Answered 3f-2a · Color: Pink · Parts: A, B"),
            Some((true, "Color: Pink · Parts: A, B"))
        );
        // The agent's own words are not koyori's lines.
        assert_eq!(line("Question 1: what now?"), None);
        assert_eq!(line("Answered the question · twice"), None);
        assert_eq!(line("Question ask1 · without the card"), None);
    }
    #[test]
    fn plain_text_cannot_hide_or_reorder() {
        assert_eq!(plain("a\u{202e}b\u{200b}c\nd", 99), "a\u{fffd}b\u{fffd}c d");
        assert_eq!(plain("abcdef", 3), "abc…");
    }
}
