//! Parent can insert data but cannot synthesize input events. One mailbox
//! per terminal, not per tab. Only local key paths can enqueue requests.
use super::*;
use serde_json::{Value, json};

#[derive(Clone, serde::Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Op {
    Attach { version: u32, migrated: bool },
    Poll,
    Detach,
    Insert { thread: String, text: String },
    Save { id: String, text: String },
    Cancel { id: String },
}
struct Edit {
    id: String,
    thread: String,
    before: String,
    /// An instructions text rather than the prompt.
    file: Option<Box<instructions::Edit>>,
}
#[derive(Default)]
pub struct Bridge {
    pub token: Option<String>,
    last: Option<Instant>,
    migrated: bool,
    event: Option<Value>,
    edit: Option<Edit>,
}
impl Bridge {
    /// The prompt changed or the window moved: a prompt edit is stale. An
    /// instructions text's edit doesn't depend on either.
    pub fn invalidate_edit(&mut self) {
        if self.edit.as_ref().is_some_and(|e| e.file.is_some()) {
            return;
        }
        self.edit = None;
        if self.event.as_ref().is_some_and(|e| e["kind"] == "edit") {
            self.event = None;
        }
    }
    pub fn new(token: Option<String>) -> Self {
        Self {
            token: token.filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())),
            ..Self::default()
        }
    }
    pub fn enabled(&self) -> bool {
        self.token.is_some()
    }
    fn alive(&self) -> bool {
        self.last
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }
    pub fn migrated(&self) -> bool {
        self.alive() && self.migrated
    }
    fn post(&mut self, event: Value) -> Result<()> {
        ensure!(self.alive(), "Reconnect parent editor");
        ensure!(self.event.is_none(), "Parent busy");
        self.event = Some(event);
        Ok(())
    }
    pub fn hide(&mut self) -> Result<()> {
        self.post(json!({"kind":"hide","id":engine::id()}))
    }
    /// Ask the parent editor to open `path` (relative to the project `root`).
    pub fn jump(&mut self, root: &Path, path: &str, line: usize) -> Result<()> {
        ensure!(self.alive(), "Reconnect parent editor");
        ensure!(
            path.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-./_ ".contains(&b))
                && line > 0
                && line <= files::snapshot(root, path)?.len().max(1),
            "Invalid file:line"
        );
        self.post(json!({"kind":"jump","id":engine::id(),"path":path,"line":line}))
    }
    /// Ask the parent editor to edit an instructions text, as it edits the
    /// prompt; saving it there saves the file.
    pub fn edit_file(&mut self, edit: instructions::Edit) -> Result<()> {
        ensure!(
            valid(&edit.before),
            "Unsafe characters in {} · edit it with $EDITOR",
            edit.name()
        );
        let id = engine::id();
        self.post(json!({"kind":"edit","id":id,"text":edit.before,"name":edit.name()}))?;
        self.edit = Some(Edit {
            id,
            thread: String::new(),
            before: edit.before.clone(),
            file: Some(Box::new(edit)),
        });
        Ok(())
    }
}
fn valid(text: &str) -> bool {
    text.len() <= vim::LIMIT
        && text
            .chars()
            .all(|c| files::safe(c) || matches!(c, '\n' | '\t'))
}
impl App {
    pub fn parent_edit(&mut self, db: &Store) -> Result<()> {
        ensure!(
            matches!(self.mode, Mode::Normal | Mode::Draft),
            "Work draft only"
        );
        let id = engine::id();
        self.bridge
            .post(json!({"kind":"edit","id":id,"text":self.draft.text()}))?;
        self.bridge.edit = Some(Edit {
            id,
            thread: db.thread.clone(),
            before: self.draft.text().into(),
            file: None,
        });
        Ok(())
    }
    pub fn editor_op(&mut self, op: Op, thread: &str) -> std::result::Result<Value, &'static str> {
        let ready = matches!(self.mode, Mode::Normal | Mode::Draft)
            && self.pending.is_empty()
            && !self.draft.pending();
        let b = &mut self.bridge;
        match op {
            Op::Attach { version, migrated } => {
                if version != 1 {
                    return Err("version_mismatch");
                }
                if !b.alive() {
                    b.event = None;
                    b.edit = None;
                }
                b.last = Some(Instant::now());
                b.migrated = migrated;
                Ok(json!({"version":1,"thread":thread}))
            }
            _ if !b.alive() => Err("forbidden"),
            Op::Detach => {
                *b = Bridge::default();
                Ok(json!({"state":"detached"}))
            }
            Op::Poll => {
                b.last = Some(Instant::now());
                Ok(json!({"thread":thread,"event":b.event.take()}))
            }
            Op::Insert {
                thread: target,
                text,
            } => {
                if target != thread
                    || !ready
                    || (self.mode == Mode::Draft && self.draft.mode() != vim::Mode::Insert)
                {
                    return Err("stale");
                }
                if text.is_empty()
                    || text.len() + self.draft.text().len() > vim::LIMIT
                    || !valid(&text)
                {
                    return Err("invalid_args");
                }
                self.paste(text);
                Ok(json!({"state":"inserted"}))
            }
            Op::Cancel { id } => {
                if !b.edit.as_ref().is_some_and(|e| e.id == id) {
                    return Err("stale");
                }
                b.edit = None;
                Ok(json!({"state":"cancelled"}))
            }
            Op::Save { id, text } => {
                if !valid(&text) {
                    return Err("invalid_args");
                }
                let e = b.edit.as_ref().filter(|e| e.id == id).ok_or("stale")?;
                // An instructions text goes to its file, whatever the prompt does.
                if let Some(file) = e.file.as_ref() {
                    let saved = file.finish(&text);
                    b.edit = None;
                    return match saved {
                        Ok(notice) => {
                            self.notice = notice;
                            Ok(json!({"state":"saved"}))
                        }
                        Err(e) => {
                            self.notice = e.to_string();
                            Err("storage")
                        }
                    };
                }
                if !ready || e.thread != thread || e.before != self.draft.text() {
                    b.edit = None;
                    return Err("stale");
                }
                b.edit = None;
                self.draft = vim::Vim::new("").expect("empty draft");
                self.mode = Mode::Normal;
                self.paste(text);
                Ok(json!({"state":"saved"}))
            }
        }
    }
}
