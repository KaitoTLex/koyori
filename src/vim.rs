//! Transport-free draft editor. All public offsets are absolute UTF-8 bytes.
//! Own one `Vim` per draft. Route only editing keys here, before app bindings
//! when `pending()` is true. Never redispatch an Invalid or Limit result.
//! `Leave` changes surface focus; the Vim cursor and repeat state survive.
//! No terminal, filesystem, system clipboard, async runtime or harness access.
use std::collections::HashMap;
use unicode_width::UnicodeWidthChar;
pub const LIMIT: usize = 65536;
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
    Line,
    Operator,
}
impl Mode {
    pub fn code(self) -> char {
        match self {
            Self::Normal => 'n',
            Self::Insert => 'i',
            Self::Visual => 'v',
            Self::Line => 'V',
            Self::Operator => 'o',
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub linewise: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Handled,
    Limit,
    Invalid,
    Leave,
    ActionLine,
    Center,
    Search(bool),
    HistoryNext,
    HistoryPrev,
    ReadClipboard,
    WriteClipboard(Register),
    Unavailable,
}
#[derive(Clone, Copy, Debug)]
pub enum Caret {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    Backspace,
    EraseWord,
    ErasePrefix,
    WordLeft,
    WordRight,
    EraseSuffix,
    EraseWordRight,
}
enum Clip {
    Insert,
    Put(usize, bool),
}
use Intent::*;
type Snapshot = (String, usize);
#[derive(Default)]
pub struct Vim {
    replaying: bool,
    shape: Option<(Mode, usize, usize)>,
    clip: Option<Clip>,
    rows: usize,
    query: String,
    reverse: bool,
    searching: Option<(bool, usize)>,
    command: String,
    last: Option<(String, String)>,
    typed: String,
    times: usize,
    editing: bool,
    op: Option<char>,
    prefix: usize,
    reg: Option<char>,
    find: Option<(char, char)>,
    goal: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    s: String,
    p: usize,
    mode: Mode,
    anchor: Option<usize>,
    regs: HashMap<char, Register>,
    count: usize,
    waiting: Option<char>,
}
fn start(s: &str, p: usize) -> usize {
    s[..p].rfind('\n').map_or(0, |i| i + 1)
}
fn end(s: &str, p: usize) -> usize {
    s[p..].find('\n').map_or(s.len(), |i| i + p)
}
fn at(s: &str, p: usize) -> char {
    s[p..].chars().next().unwrap_or('\n')
}
fn combining(c: char) -> bool {
    c.width() == Some(0)
}
fn next(s: &str, p: usize) -> usize {
    if p == s.len() {
        return p;
    }
    let mut i = p + at(s, p).len_utf8();
    if at(s, p) != '\n' {
        while i < s.len() && combining(at(s, i)) {
            i += at(s, i).len_utf8()
        }
    }
    i
}
fn prev(s: &str, p: usize) -> usize {
    let mut i = p;
    for (j, c) in s[..p].char_indices().rev() {
        if i < p && c == '\n' {
            break;
        }
        i = j;
        if !combining(c) {
            break;
        }
    }
    i
}
fn clamp(s: &str, p: usize) -> usize {
    if at(s, p) == '\n' && p > 0 && !s[..p].ends_with('\n') {
        prev(s, p)
    } else {
        p
    }
}
fn first(s: &str, p: usize) -> usize {
    let a = start(s, p);
    let line = &s[a..end(s, p)];
    clamp(s, a + line.len() - line.trim_start().len())
}
impl Vim {
    pub fn recovered(text: &str, caret: usize) -> Option<Self> {
        let mut draft = Self::new(text).ok()?;
        if !text.is_char_boundary(caret) {
            return None;
        }
        draft.p = caret;
        // A gap after the last character is not a Normal-mode position.
        // Keep the gap inside Vim; the surface still starts in Normal.
        if clamp(text, caret) != caret {
            draft.key('i');
        }
        Some(draft)
    }
    pub fn new(text: &str) -> Result<Self, Intent> {
        if text.len() > LIMIT {
            return Err(Limit);
        }
        Ok(Self {
            s: text.into(),
            ..Self::default()
        })
    }
    pub fn text(&self) -> &str {
        &self.s
    }
    /// Complete Ctrl-X v without emitting a surface focus change.
    pub fn edit_normal(&mut self) -> Intent {
        if self.mode == Mode::Insert {
            self.finish()
        } else {
            self.normal();
            Handled
        }
    }
    pub fn set_rows(&mut self, n: usize) {
        self.rows = n
    }
    /// Complete a pending literal search. Empty input reuses the pattern.
    pub fn search(&mut self, t: &str) -> Intent {
        let Some((back, n)) = self.searching.take() else {
            return Invalid;
        };
        if t.len() > LIMIT {
            return Limit;
        }
        if !t.is_empty() {
            self.query = t.into()
        }
        self.reverse = back;
        self.locate(back, n)
    }
    fn locate(&mut self, back: bool, n: usize) -> Intent {
        if self.query.is_empty() {
            return Invalid;
        }
        let hits: Vec<_> = self.s.match_indices(&self.query).map(|(j, _)| j).collect();
        let len = hits.len();
        if len == 0 {
            return Invalid;
        }
        let idx = if back {
            hits.partition_point(|&x| x < self.p) + len - n % len
        } else {
            hits.partition_point(|&x| x <= self.p) + n - 1
        };
        self.p = hits[idx % len];
        self.goal = None;
        Center
    }
    /// Resolve exactly one pending read; None means unavailable. No cached fallback.
    pub fn clipboard(&mut self, value: Option<Register>) -> Intent {
        let Some(action) = self.clip.take() else {
            return Invalid;
        };
        let Some(mut r) = value else {
            return Unavailable;
        };
        if r.text.len() > LIMIT {
            return Limit;
        }
        r.text = clean(&r.text);
        if r.linewise && !r.text.ends_with('\n') {
            r.text.push('\n')
        }
        match action {
            Clip::Insert => self.type_text(&r.text),
            Clip::Put(n, b) => self.put(r, n, b),
        }
    }
    /// Framed terminal paste is data, never parsed as normal or Insert keys.
    pub fn paste(&mut self, t: &str) -> Intent {
        self.cancel();
        if t.len() > LIMIT {
            return Limit;
        }
        let t = clean(t);
        if t.is_empty() {
            return Handled;
        }
        if self.mode == Mode::Normal {
            if t.len() > LIMIT - self.s.len() {
                return Limit;
            }
            // Remember the payload, not a reference to the unnamed register.
            self.key('a');
            self.type_text(&t);
            return self.finish();
        }
        if self.mode != Mode::Insert {
            self.command = "p".into();
            return self.put(
                Register {
                    text: t,
                    linewise: false,
                },
                1,
                false,
            );
        }
        if t.len() > LIMIT - self.s.len() {
            return Limit;
        }
        self.split_insert();
        self.type_text(&t);
        self.split_insert();
        Handled
    }
    fn split_insert(&mut self) {
        if self.editing
            && let Some(last) = &mut self.last
        {
            last.1 = std::mem::take(&mut self.typed)
        }
        self.begin(1, false);
        self.command = "i".into()
    }
    pub fn caret(&mut self, key: Caret) -> Intent {
        use Caret::*;
        if self.mode != Mode::Insert || self.pending() {
            return Invalid;
        }
        let p = self.p;
        let s = &self.s;
        let a = start(s, p);
        let b = end(s, p);
        let goal = self.goal.take();
        let to = match key {
            Left if p > a => prev(s, p),
            Right if p < b => next(s, p),
            Home => a,
            End => b,
            WordLeft => word_start(s, p),
            WordRight => word_end(s, p),
            Up | Down => {
                let row = if matches!(key, Up) {
                    if a == 0 {
                        return HistoryPrev;
                    }
                    up(s, p, 1)
                } else {
                    if b == s.len() {
                        return HistoryNext;
                    }
                    b + 1
                };
                let col = goal.unwrap_or_else(|| column(s, p));
                self.goal = Some(col);
                place(s, row, col, true)
            }
            Delete | Backspace | EraseWord | ErasePrefix | EraseSuffix | EraseWordRight => {
                let (lo, hi) = match key {
                    Delete => (p, next(s, p)),
                    Backspace => (prev(s, p), p),
                    EraseWord => (word(s, p, 'b', 1, false).max(a), p),
                    // At the end of a line both join the next line, as in readline.
                    EraseSuffix | EraseWordRight if p == b => (p, next(s, p)),
                    EraseSuffix => (p, b),
                    EraseWordRight => (p, word_end(s, p).clamp(p, b)),
                    _ => (a, p),
                };
                if lo == hi {
                    return Handled;
                }
                if !self.editing {
                    self.save();
                    self.editing = true
                }
                if hi == p && self.typed.ends_with(&self.s[lo..hi]) {
                    self.typed.truncate(self.typed.len() - (hi - lo))
                } else {
                    self.last = None;
                    self.typed.clear()
                }
                self.s.replace_range(lo..hi, "");
                self.p = lo;
                return Handled;
            }
            _ => p,
        };
        if p != to {
            self.split_insert();
            self.p = to
        }
        Handled
    }
    fn begin(&mut self, n: usize, editing: bool) {
        self.mode = Mode::Insert;
        self.times = n;
        self.typed.clear();
        self.editing = editing
    }
    fn insert_key(&mut self, c: char) -> Intent {
        if self.waiting.take().is_some() {
            if c == '+' {
                self.clip = Some(Clip::Insert);
                return ReadClipboard;
            }
            if c == '\x1b' {
                return Handled;
            }
            let Some(r) = self.register(c).cloned() else {
                return Invalid;
            };
            return self.type_text(&r.text);
        }
        match c {
            '\x1b' => self.edit_normal(),
            '\x12' => {
                self.waiting = Some(c);
                Handled
            }
            '\n' | '\t' => self.type_text(c.encode_utf8(&mut [0; 4])),
            '\x08' | '\x7f' => self.caret(Caret::Backspace),
            '\x17' => self.caret(Caret::EraseWord),
            '\x15' => self.caret(Caret::ErasePrefix),
            _ if !c.is_control() => self.type_text(c.encode_utf8(&mut [0; 4])),
            _ => Invalid,
        }
    }
    fn type_text(&mut self, t: &str) -> Intent {
        if t.len() > LIMIT - self.s.len() {
            return Limit;
        }
        if t.is_empty() {
            return Handled;
        }
        if !self.editing {
            self.save();
            self.editing = true
        }
        self.s.insert_str(self.p, t);
        self.p += t.len();
        self.typed.push_str(t);
        Handled
    }
    fn finish(&mut self) -> Intent {
        if self.editing {
            let extra = self.times.saturating_sub(1);
            let mut unit = self.typed.clone();
            if self.command.ends_with(['o', 'O']) {
                unit.insert(0, '\n')
            }
            if !unit.is_empty() && extra > (LIMIT - self.s.len()) / unit.len() {
                if let Some((text, cursor)) = self.undo.pop() {
                    self.s = text;
                    self.p = cursor;
                }
                self.editing = false;
                self.last = None;
                self.normal();
                return Limit;
            } else if !unit.is_empty() {
                self.s.insert_str(self.p, &unit.repeat(extra));
                self.p += unit.len() * extra
            }
            if let Some(last) = &mut self.last {
                last.1 = std::mem::take(&mut self.typed)
            }
            self.editing = false
        }
        if self.p > start(&self.s, self.p) {
            self.p = prev(&self.s, self.p)
        }
        self.normal();
        Handled
    }
    fn dot(&mut self, n: Option<usize>) -> Intent {
        if self.replaying {
            return Invalid;
        }
        let Some((mut cmd, text)) = self.last.clone() else {
            return Invalid;
        };
        if let Some(n) = n {
            cmd = format!(
                "{n}{}",
                cmd.trim_start_matches(|c: char| c.is_ascii_digit())
            )
        }
        // Stage the command without copying either history. A failed counted
        // insertion must not leave half a change (e.g. just the deletion).
        let mut trial = Self {
            s: self.s.clone(),
            p: self.p,
            regs: self.regs.clone(),
            find: self.find,
            replaying: true,
            ..Self::default()
        };
        if let Some((mode, rows, col)) = self.shape {
            trial.mode = mode;
            trial.anchor = Some(self.p);
            trial.p = if rows == 0 {
                horiz(&self.s, self.p, col, false)
            } else {
                place(&self.s, down(&self.s, self.p, rows), col, false)
            };
        }
        let mut result = Handled;
        for c in cmd.chars() {
            result = trial.key(c);
            if result != Handled {
                break;
            }
        }
        if trial.mode == Mode::Insert {
            let typed = trial.type_text(&text);
            if typed != Handled {
                return typed;
            }
            let end = trial.finish();
            if end != Handled {
                return end;
            }
        }
        if matches!(result, Handled | WriteClipboard(_) | ReadClipboard) {
            if !trial.undo.is_empty() {
                if self.undo.len() == 128 {
                    self.undo.remove(0);
                }
                self.undo.append(&mut trial.undo);
                self.redo.clear()
            }
            trial.undo = std::mem::take(&mut self.undo);
            trial.redo = std::mem::take(&mut self.redo);
            trial.rows = self.rows;
            trial.query = std::mem::take(&mut self.query);
            trial.reverse = self.reverse;
            trial.last = Some((cmd, text));
            trial.shape = self.shape;
            trial.replaying = false;
            *self = trial;
        }
        result
    }
    /// Insert: gap before this byte. Otherwise the active character or empty line.
    pub fn cursor(&self) -> usize {
        self.p
    }
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn register(&self, r: char) -> Option<&Register> {
        self.regs.get(&r.to_ascii_lowercase())
    }
    pub fn pending(&self) -> bool {
        self.clip.is_some()
            || self.searching.is_some()
            || self.op.is_some()
            || self.waiting.is_some()
            || self.count != 0
            || self.reg.is_some()
    }
    pub fn cancel(&mut self) {
        self.clip = None;
        self.searching = None;
        self.op = None;
        self.prefix = 0;
        self.count = 0;
        self.reg = None;
        self.waiting = None;
        if self.mode == Mode::Operator {
            self.mode = Mode::Normal
        }
    }
    fn normal(&mut self) {
        self.cancel();
        self.mode = Mode::Normal;
        self.anchor = None;
        self.goal = None;
        self.p = clamp(&self.s, self.p)
    }
    fn save(&mut self) {
        self.shape = self.anchor.map(|anchor| {
            let Span(a, b, _) = between(anchor, self.p);
            let rows = self.s[a..b].matches('\n').count();
            let mut col = 0;
            if rows == 0 {
                let mut i = a;
                while i < b {
                    i = next(&self.s, i);
                    col += 1
                }
            } else {
                col = column(&self.s, b)
            }
            (self.mode, rows, col)
        });
        self.last = Some((self.command.clone(), String::new()));
        if self.undo.len() == 128 {
            self.undo.remove(0);
        }
        self.undo.push((self.s.clone(), self.p));
        self.redo.clear();
        self.goal = None
    }
    /// Feed a literal Unicode scalar or control character. LF inserts a newline;
    /// CR is not submit. The host owns send, leader, completion and overlays.
    pub fn key(&mut self, c: char) -> Intent {
        if self.clip.is_some() || self.searching.is_some() {
            self.cancel();
            return Invalid;
        }
        if c == '\x1b' && !self.pending() && self.anchor.is_none() {
            if self.mode == Mode::Insert && self.finish() == Limit {
                return Limit;
            }
            return Leave;
        }
        if self.mode == Mode::Insert {
            return self.insert_key(c);
        }
        if !self.pending() {
            self.command.clear()
        }
        if self.command.len() >= 80 {
            self.cancel();
            return Limit;
        }
        self.command.push(c);
        self.dispatch(c)
    }
    fn dispatch(&mut self, c: char) -> Intent {
        if c == '\x1b' {
            self.normal();
            return Handled;
        }
        let wait = self.waiting.take();
        let visual = self.anchor.is_some();
        if wait == Some('"') {
            if valid(c) {
                self.reg = Some(c);
                return Handled;
            }
            self.cancel();
            return Invalid;
        }
        if wait.is_none() {
            if (visual || self.op.is_some()) && "ia".contains(c) {
                self.waiting = Some(c);
                return Handled;
            }
            if c.is_ascii_digit() && (c != '0' || self.count != 0) {
                self.count = (self.count * 10 + c as usize - 48).min(LIMIT + 1);
                return Handled;
            }
            if "zgftFT\"r".contains(c) {
                self.waiting = Some(c);
                return Handled;
            }
            if self.op.is_none() && !visual && "dcy".contains(c) {
                self.op = Some(c);
                self.prefix = std::mem::take(&mut self.count);
                self.mode = Mode::Operator;
                return Handled;
            }
        }
        let op = self.op;
        let reg = self.reg.unwrap_or('"');
        let explicit = self.prefix + self.count > 0;
        let n = self
            .prefix
            .max(1)
            .saturating_mul(self.count.max(1))
            .min(LIMIT + 1);
        self.cancel();
        let p = self.p;
        let s = &self.s;
        if wait == Some('z') {
            return if c == 'z' && op.is_none() {
                Center
            } else {
                Invalid
            };
        }
        if wait.is_none() && op.is_none() {
            match c {
                ':' => return ActionLine,
                '/' | '?' => {
                    self.searching = Some((c == '?', n));
                    return Search(c == '?');
                }
                'n' | 'N' => return self.locate(self.reverse ^ (c == 'N'), n),
                '\x04' | '\x15' => {
                    let num = if explicit { n } else { (self.rows / 2).max(1) };
                    let a = if c == '\x04' {
                        down(s, p, num)
                    } else {
                        up(s, p, num)
                    };
                    self.p = place(s, a, column(s, p), false);
                    return Center;
                }
                _ => (),
            }
        }
        if let Some(k @ ('i' | 'a')) = wait {
            let Some(span) = object(s, p, c, k == 'a', n) else {
                return Invalid;
            };
            if let Some(op) = op {
                return self.apply(op, reg, span);
            }
            if span.0 >= span.1 {
                return Invalid;
            }
            self.mode = Mode::Visual;
            self.anchor = Some(span.0);
            self.p = prev(s, span.1);
            return Handled;
        }
        if wait.is_none() && !visual && op.is_none() {
            if c == '.' {
                return self.dot(if explicit { Some(n) } else { None });
            }
            if "iaIAoO".contains(c) {
                let open = "oO".contains(c);
                if open && s.len() == LIMIT {
                    return Limit;
                }
                let i = match c {
                    'a' if at(s, p) != '\n' => next(s, p),
                    'I' => first(s, p),
                    'A' | 'o' => end(s, p),
                    'O' => start(s, p),
                    _ => p,
                };
                self.begin(n, false);
                if open {
                    self.save();
                    self.editing = true;
                    self.s.insert(i, '\n')
                }
                self.p = i + usize::from(c == 'o');
                return Handled;
            }
        }
        if let Some('r') = wait {
            if visual || op.is_some() || c.is_control() {
                return Invalid;
            }
            let mut b = p;
            for _ in 0..n {
                if at(s, b) == '\n' {
                    return Invalid;
                }
                b = next(s, b)
            }
            if s.len() - (b - p) + c.len_utf8() * n > LIMIT {
                return Limit;
            }
            self.save();
            self.s.replace_range(p..b, &c.to_string().repeat(n));
            self.p = prev(&self.s, p + n * c.len_utf8());
            return Handled;
        }
        if wait.is_none() && op.is_none() {
            match c {
                'v' | 'V' => {
                    let mode = if c == 'v' { Mode::Visual } else { Mode::Line };
                    if mode == self.mode {
                        self.normal()
                    } else {
                        self.anchor.get_or_insert(p);
                        self.mode = mode
                    }
                    return Handled;
                }
                'o' if visual => {
                    std::mem::swap(&mut self.p, self.anchor.as_mut().unwrap());
                    return Handled;
                }
                'd' | 'c' | 'y' | 'x' if visual => {
                    return self.apply(
                        if c == 'x' { 'd' } else { c },
                        reg,
                        self.selection().unwrap(),
                    );
                }
                'p' | 'P' => {
                    if reg == '+' {
                        self.clip = Some(Clip::Put(n, c == 'P'));
                        return ReadClipboard;
                    }
                    let Some(r) = self.register(reg).cloned() else {
                        return Invalid;
                    };
                    return self.put(r, n, c == 'P');
                }
                'u' | '\x12' if !visual => {
                    let (from, to) = if c == 'u' {
                        (&mut self.undo, &mut self.redo)
                    } else {
                        (&mut self.redo, &mut self.undo)
                    };
                    for _ in 0..n {
                        let Some((t, q)) = from.pop() else { break };
                        let pos = if c == 'u' {
                            q.min(self.s.len())
                        } else {
                            self.p
                        };
                        let pos = self.s.floor_char_boundary(pos);
                        to.push((std::mem::replace(&mut self.s, t), pos));
                        self.p = q;
                    }
                    self.normal();
                    return Handled;
                }
                'Y' => return self.apply('y', reg, lines(s, p, down(s, p, n - 1))),
                'D' | 'C' => {
                    return self.apply(
                        c.to_ascii_lowercase(),
                        reg,
                        Span(p, end(s, down(s, p, n - 1)), false),
                    );
                }
                'x' | 'X' => return self.apply('d', reg, between(p, horiz(s, p, n, c == 'X'))),
                _ => (),
            }
        }
        if wait.is_none() && op == Some(c) {
            return self.apply(c, reg, lines(s, p, down(s, p, n - 1)));
        }
        let mut key = wait.unwrap_or(c);
        let mut target = c;
        let repeat = wait.is_none() && ";,".contains(c);
        if repeat {
            let Some((k, t)) = self.find else {
                return Invalid;
            };
            key = if c == ';' {
                k
            } else if k.is_uppercase() {
                k.to_ascii_lowercase()
            } else {
                k.to_ascii_uppercase()
            };
            target = t
        }
        if key == 'g' && (wait.is_none() || c != 'g') {
            return Invalid;
        }
        let vertical = "jkGg".contains(key);
        let goal = self.goal.take();
        let mut inclusive = false;
        let to = match key {
            'h' | 'l' => horiz(s, p, n, key == 'h'),
            '0' => start(s, p),
            '^' => first(s, p),
            '$' => {
                self.goal = Some(usize::MAX);
                inclusive = true;
                clamp(s, end(s, down(s, p, n - 1)))
            }
            'j' | 'k' | 'g' | 'G' => {
                let a = match key {
                    'j' => down(s, p, n),
                    'k' => up(s, p, n),
                    'G' if !explicit => start(s, s.len()),
                    _ => down(s, 0, n - 1),
                };
                if op.is_some() && "jk".contains(key) && a == start(s, p) {
                    return Invalid;
                }
                let col = goal.unwrap_or_else(|| column(s, p));
                self.goal = Some(col);
                place(s, a, col, false)
            }
            'w' | 'W' if op == Some('c') && !at(s, p).is_whitespace() => {
                let last = word(s, p, key, n - 1, false);
                run_end(s, last, key == 'W')
            }
            'w' | 'W' | 'b' | 'B' | 'e' | 'E' => {
                inclusive = "eE".contains(key);
                word(s, p, key, n, op.is_some())
            }
            'f' | 'F' | 't' | 'T' => {
                if !repeat {
                    self.find = Some((key, target))
                }
                let back = key.is_uppercase();
                inclusive = !back;
                let till = "tT".contains(key);
                let mut i = p;
                for j in 0..n {
                    loop {
                        if back {
                            if i == 0 {
                                return Invalid;
                            }
                            i = prev(s, i)
                        } else {
                            i = next(s, i)
                        }
                        if at(s, i) == '\n' {
                            return Invalid;
                        }
                        if at(s, i) == target {
                            let dest = if !till {
                                i
                            } else if back {
                                next(s, i)
                            } else {
                                prev(s, i)
                            };
                            if !(repeat && j == 0 && dest == p) {
                                break;
                            }
                        }
                    }
                }
                if !till {
                    i
                } else if back {
                    next(s, i)
                } else {
                    prev(s, i)
                }
            }
            _ => return Invalid,
        };
        if let Some(op) = op {
            let mut span = between(p, to);
            if vertical {
                span = lines(s, p, to)
            } else if "wWbB".contains(key)
                && span.0 == start(s, span.0)
                && span.1 > end(s, span.0)
                && (span.1 == start(s, span.1) || (at(s, span.1) == '\n' && span.1 < s.len()))
            {
                if span.1 == start(s, span.1) {
                    span.1 -= 1
                }
                span.2 = true;
            } else if inclusive && at(s, span.1) != '\n' {
                span.1 = next(s, span.1)
            }
            self.apply(op, reg, span)
        } else {
            self.p = if visual && key == 'l' {
                to
            } else {
                clamp(s, to)
            };
            Handled
        }
    }
    /// Ordered half-open byte span and linewise flag. Line spans exclude the
    /// final LF, while linewise registers include a synthesized trailing LF.
    pub fn selection(&self) -> Option<Span> {
        let a = self.anchor?;
        let mut span = between(a, self.p);
        if self.mode == Mode::Line {
            span = lines(&self.s, a, self.p)
        } else {
            span.1 = next(&self.s, span.1)
        }
        Some(span)
    }
    fn store(&mut self, r: char, mut value: Register, yank: bool) {
        if r == '_' {
            return;
        }
        let big = value.linewise || value.text.contains('\n');
        if !yank && big {
            for i in (b'2'..=b'9').rev() {
                if let Some(v) = self.regs.remove(&((i - 1) as char)) {
                    self.regs.insert(i as char, v);
                }
            }
            self.regs.insert('1', value.clone());
        }
        let dest = if r != '"' {
            r.to_ascii_lowercase()
        } else if yank {
            '0'
        } else if big {
            '1'
        } else {
            '-'
        };
        if r.is_ascii_uppercase()
            && let Some(old) = self.regs.get(&dest)
        {
            value.text.insert_str(0, &old.text);
            if old.linewise && !value.linewise {
                value.text.push('\n');
                value.linewise = true
            }
        }
        self.regs.insert(dest, value.clone());
        self.regs.insert('"', value);
    }
    fn apply(&mut self, op: char, r: char, Span(a, b, line): Span) -> Intent {
        if a == b && !line {
            return Invalid;
        }
        let mut text = self.s[a..b].to_owned();
        if line {
            text.push('\n')
        }
        if r.is_ascii_uppercase()
            && self
                .register(r)
                .is_some_and(|v| v.text.len() + text.len() + 1 > LIMIT + 1)
        {
            return Limit;
        }
        let value = Register {
            text,
            linewise: line,
        };
        let out = if r == '+' {
            WriteClipboard(value.clone())
        } else {
            Handled
        };
        self.store(if r == '+' { '"' } else { r }, value, op == 'y');
        if op == 'y' {
            if self.anchor.is_some() || !line && a < self.p {
                self.p = a
            }
            self.normal();
            return out;
        }
        self.save();
        let (lo, hi) = if line && op != 'c' {
            if b < self.s.len() {
                (a, b + 1)
            } else {
                (a.saturating_sub(1), b)
            }
        } else {
            (a, b)
        };
        let col = column(&self.s, self.p);
        self.s.replace_range(lo..hi, "");
        self.p = lo;
        self.normal();
        if op == 'c' {
            self.begin(1, true);
            self.p = lo
        } else if line {
            self.p = place(&self.s, start(&self.s, lo), col, false)
        }
        out
    }
    fn put(&mut self, r: Register, n: usize, before: bool) -> Intent {
        if let Some(Span(a, b, line)) = self.selection() {
            if r.text.is_empty() {
                return Invalid;
            }
            if n > (LIMIT - self.s.len() + b - a + usize::from(line && r.linewise)) / r.text.len() {
                return Limit;
            }
            let mut text = r.text.repeat(n);
            if line && r.linewise {
                text.pop();
            } else if r.linewise {
                if text.len() >= LIMIT - self.s.len() + b - a {
                    return Limit;
                }
                text.insert(0, '\n');
            }
            if !before {
                let mut cut = self.s[a..b].to_string();
                if line {
                    cut.push('\n')
                }
                self.store(
                    '"',
                    Register {
                        text: cut,
                        linewise: line,
                    },
                    false,
                )
            }
            self.save();
            self.s.replace_range(a..b, &text);
            self.p = if line {
                first(&self.s, a)
            } else if r.linewise {
                first(&self.s, a + 1)
            } else if text.contains('\n') {
                a
            } else {
                prev(&self.s, a + text.len())
            };
            self.normal();
            return Handled;
        }
        if r.text.is_empty() {
            return Invalid;
        }
        if n > (LIMIT - self.s.len()) / r.text.len() {
            return Limit;
        }
        self.save();
        let mut t = r.text.repeat(n);
        let s = &self.s;
        let p = self.p;
        let mut i = p;
        if r.linewise {
            if before {
                i = start(s, p)
            } else {
                i = end(s, p);
                t.pop();
                t.insert(0, '\n')
            }
        } else if !before && at(s, p) != '\n' {
            i = next(s, p)
        }
        self.s.insert_str(i, &t);
        self.p = if r.linewise {
            first(&self.s, i + usize::from(!before))
        } else if t.contains('\n') {
            i
        } else {
            prev(&self.s, i + t.len())
        };
        self.normal();
        Handled
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span(pub usize, pub usize, pub bool);
fn valid(c: char) -> bool {
    c.is_ascii_alphanumeric() || "\"_-+".contains(c)
}
fn clean(t: &str) -> String {
    t.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect()
}
fn run_end(s: &str, mut i: usize, big: bool) -> usize {
    let t = class(at(s, i), big);
    while at(s, i) != '\n' && class(at(s, i), big) == t {
        i = next(s, i)
    }
    i
}
fn around_spaces(s: &str, mut a: usize, mut b: usize) -> Span {
    let old = b;
    while matches!(at(s, b), ' ' | '\t') {
        b += 1
    }
    if old == b {
        while a > 0 && matches!(s.as_bytes()[a - 1], b' ' | b'\t') {
            a -= 1
        }
    }
    Span(a, b, false)
}
fn object(s: &str, p: usize, c: char, around: bool, n: usize) -> Option<Span> {
    if "wW".contains(c) {
        let big = c == 'W';
        let t = class(at(s, p), big);
        let mut a = p;
        let lo = start(s, p);
        while a > lo && class(at(s, prev(s, a)), big) == t {
            a = prev(s, a)
        }
        let mut b = run_end(s, p, big);
        if around && t == 0 {
            b = run_end(s, b, big)
        }
        for _ in 1..n {
            if around && class(at(s, b), big) == 0 {
                b = run_end(s, b, big)
            }
            if at(s, b) == '\n' {
                break;
            }
            b = run_end(s, b, big)
        }
        return Some(if around && t != 0 {
            around_spaces(s, a, b)
        } else {
            Span(a, b, false)
        });
    }
    if "\"'".contains(c) {
        let mut left = None;
        let mut escape = false;
        let base = start(s, p);
        for (j, ch) in s[base..end(s, p)].char_indices() {
            let i = j + base;
            if !escape && ch == c {
                if let Some(a) = left.take() {
                    if i >= p {
                        return Some(if around {
                            around_spaces(s, a, i + 1)
                        } else if n > 1 {
                            Span(a, i + 1, false)
                        } else {
                            Span(a + 1, i, false)
                        });
                    }
                } else {
                    left = Some(i)
                }
            }
            escape = !escape && ch == '\\'
        }
        return None;
    }
    let (open, close) = match c {
        '(' | ')' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        '{' | '}' => ('{', '}'),
        _ => return None,
    };
    let mut stack = Vec::new();
    let mut depth = 0;
    for (i, ch) in s.char_indices() {
        if ch == open {
            stack.push(i)
        } else if ch == close
            && let Some(a) = stack.pop()
            && a <= p
            && p <= i
        {
            depth += 1;
            if depth == n {
                return Some(if around {
                    Span(a, i + 1, false)
                } else {
                    Span(a + 1, i, false)
                });
            }
        }
    }
    None
}
fn between(a: usize, b: usize) -> Span {
    Span(a.min(b), a.max(b), false)
}
fn lines(s: &str, a: usize, b: usize) -> Span {
    Span(start(s, a.min(b)), end(s, a.max(b)), true)
}
fn down(s: &str, p: usize, n: usize) -> usize {
    let mut a = start(s, p);
    for (j, _) in s[p..].match_indices('\n').take(n) {
        a = p + j + 1
    }
    a
}
fn up(s: &str, p: usize, n: usize) -> usize {
    let mut a = start(s, p);
    for _ in 0..n {
        if a == 0 {
            break;
        }
        a = start(s, a - 1)
    }
    a
}
fn horiz(s: &str, p: usize, n: usize, back: bool) -> usize {
    let mut i = p;
    let bound = if back { start(s, p) } else { end(s, p) };
    for _ in 0..n {
        if i == bound {
            break;
        }
        i = if back { prev(s, i) } else { next(s, i) }
    }
    i
}
fn width(c: char, col: usize) -> usize {
    if c == '\t' {
        8 - col % 8
    } else {
        c.width().unwrap_or(1)
    }
}
fn column(s: &str, p: usize) -> usize {
    s[start(s, p)..p]
        .chars()
        .fold(0, |col, c| col + width(c, col))
}
fn place(s: &str, a: usize, goal: usize, insert: bool) -> usize {
    let mut i = a;
    let mut col = 0;
    while at(s, i) != '\n' {
        col += width(at(s, i), col);
        if col > goal {
            break;
        }
        i = next(s, i)
    }
    if insert { i } else { clamp(s, i) }
}
fn class(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}
fn wordy(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
/// Readline forward-word (Alt-F): past separators, then to the end of the word.
fn word_end(s: &str, mut i: usize) -> usize {
    while i < s.len() && !wordy(at(s, i)) {
        i = next(s, i)
    }
    while i < s.len() && wordy(at(s, i)) {
        i = next(s, i)
    }
    i
}
/// Readline backward-word (Alt-B): back over separators, then to the word start.
fn word_start(s: &str, mut i: usize) -> usize {
    while i > 0 && !wordy(at(s, prev(s, i))) {
        i = prev(s, i)
    }
    while i > 0 && wordy(at(s, prev(s, i))) {
        i = prev(s, i)
    }
    i
}
fn word(s: &str, p: usize, k: char, n: usize, op: bool) -> usize {
    let kind = |i| class(at(s, i), k.is_uppercase());
    let mut i = p;
    for step in 1..=n {
        let last = step == n;
        let old = i;
        match k.to_ascii_lowercase() {
            'b' => {
                while i > 0 && kind(prev(s, i)) == 0 {
                    i = prev(s, i)
                }
                if i > 0 {
                    i = prev(s, i);
                    while i > 0 && kind(prev(s, i)) == kind(i) {
                        i = prev(s, i)
                    }
                }
            }
            'w' => {
                let t = kind(i);
                if t != 0 {
                    while i < s.len() && kind(i) == t {
                        i = next(s, i)
                    }
                }
                while i < s.len() && kind(i) == 0 {
                    if at(s, i) == '\n' && i != old && ((last && op) || s[..i].ends_with('\n')) {
                        break;
                    }
                    i = next(s, i)
                }
            }
            _ => {
                i = next(s, i);
                while i < s.len() && kind(i) == 0 {
                    i = next(s, i)
                }
                while i < s.len() && kind(next(s, i)) == kind(i) {
                    i = next(s, i)
                }
            }
        }
        if i == old || i == s.len() && k != 'b' && k != 'B' {
            break;
        }
    }
    i
}
