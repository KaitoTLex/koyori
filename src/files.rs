//! Linux project browser. Pin before inspecting type; never open devices for IO.
use super::*;
use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers as M};
use ratatui::{Frame, layout::Rect, style::Style, text::Line};
use std::{
    fs::File,
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
};

/// A file's lines, `path` relative to the project `root`.
pub(super) fn snapshot(root: &Path, path: &str) -> Result<Vec<String>> {
    preview(&pin(root, path)?)
}
pub(super) fn safe(c: char) -> bool {
    !c.is_control()
        && !matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')
}
/// Open `path` beneath the project `root`, never through the process cwd:
/// one koyori serves windows in several projects.
fn pin(root: &Path, path: &str) -> Result<File> {
    if path != "." {
        ensure!(
            engine::git::allowed(path)?
                && path.chars().all(safe)
                && path.split('/').all(|n| !n.starts_with('.')
                    && !n.to_lowercase().starts_with("id_")
                    && !matches!(
                        n.to_lowercase().as_str(),
                        "auth.json" | "kubeconfig" | "config.json" | "env"
                    )),
            "Restricted path"
        );
    }
    let name = std::ffi::CString::new(path)?;
    let dir = if root.as_os_str().is_empty() {
        None
    } else {
        Some(File::open(root)?)
    };
    // Resolve the entire path beneath the project in one syscall.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir.as_ref().map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd),
            name.as_ptr(),
            &how,
            std::mem::size_of_val(&how),
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let file = unsafe { File::from_raw_fd(fd as i32) };
    let m = file.metadata()?;
    ensure!(
        m.is_dir() || (m.is_file() && m.nlink() == 1),
        "Not a plain file"
    );
    Ok(file)
}
fn pinned(f: &File) -> String {
    format!("/proc/self/fd/{}", f.as_raw_fd())
}
fn preview(f: &File) -> Result<Vec<String>> {
    const MAX: u64 = 128 * 1024;
    let m = f.metadata()?;
    ensure!(m.is_file() && m.len() <= MAX, "Preview limit: 128 KiB");
    let mut bytes = Vec::new();
    File::open(pinned(f))?
        .take(MAX + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX as usize && !bytes.contains(&0),
        "Binary or too large"
    );
    let text = std::str::from_utf8(&bytes).context("Not UTF-8")?;
    Ok(text
        .lines()
        .map(|l| l.chars().map(|c| if safe(c) { c } else { ' ' }).collect())
        .collect())
}
#[derive(Default)]
pub struct Browser {
    /// The project browsed; `dir` is relative to it.
    pub root: PathBuf,
    dir: String,
    entries: Vec<(bool, String)>,
    partial: bool,
    selected: usize,
    filter: String,
    typing: bool,
    lines: Option<Vec<String>>,
    top: usize,
    col: usize,
}
impl Browser {
    pub fn label(&self) -> &'static str {
        if self.lines.is_some() {
            "Preview"
        } else if self.typing {
            "Filter"
        } else {
            "Files"
        }
    }
    fn matches(&self) -> impl Iterator<Item = &(bool, String)> {
        self.entries.iter().filter(|(_, name)| {
            let mut it = name.chars().flat_map(char::to_lowercase);
            self.filter
                .chars()
                .flat_map(char::to_lowercase)
                .all(|c| it.any(|x| x == c))
        })
    }
    fn path(&self) -> Result<String> {
        let (_, name) = self.matches().nth(self.selected).context("No match")?;
        Ok(format!("{}{name}", self.dir))
    }
    fn load(&mut self, dir: String) -> Result<()> {
        ensure!(
            dir.len() < 2048 && dir.matches('/').count() <= 32,
            "Directory depth limit"
        );
        let fd = pin(&self.root, dir.strip_suffix('/').unwrap_or("."))?;
        let mut items = Vec::new();
        let mut iter = std::fs::read_dir(pinned(&fd))?;
        for entry in iter.by_ref().take(1024).flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if let Ok(f) = pin(&self.root, &format!("{dir}{name}")) {
                items.push((!f.metadata()?.is_dir(), name));
            }
        }
        items.sort();
        *self = Self {
            root: std::mem::take(&mut self.root),
            dir,
            entries: items,
            partial: iter.next().is_some(),
            ..Default::default()
        };
        Ok(())
    }
    /// Reload the listing of `root`, the open thread's project: starting at
    /// its top when the project changed.
    pub fn refresh(&mut self, root: &Path) -> Result<()> {
        if self.root != root {
            *self = Self {
                root: root.to_path_buf(),
                ..Default::default()
            };
        }
        let prior = self.path().ok();
        let filter = self.filter.clone();
        if self.load(self.dir.clone()).is_err() {
            self.load(String::new())?;
            return Ok(());
        }
        self.filter = filter;
        let idx = self
            .matches()
            .position(|(_, name)| prior.as_ref() == Some(&format!("{}{name}", self.dir)));
        self.selected = idx.unwrap_or(0);
        Ok(())
    }
}
impl App {
    pub fn file_key(&mut self, k: KeyEvent) -> Result<()> {
        let b = &mut self.files;
        if !(k.modifiers - M::SHIFT).is_empty() {
            return Ok(());
        }
        if b.typing {
            match k.code {
                Esc => {
                    b.filter.clear();
                    b.typing = false
                }
                Enter => b.typing = false,
                Backspace => {
                    b.filter.pop();
                }
                Char(c) if safe(c) && b.filter.len() < 80 => b.filter.push(c),
                _ => (),
            }
            return Ok(());
        }
        if k.code == Char('@') {
            let p = b.path()?;
            ensure!(pin(&b.root, &p)?.metadata()?.is_file(), "Select a file");
            self.mode = Mode::Draft;
            if self.draft.mode() != vim::Mode::Insert {
                self.draft.edit_normal();
                self.draft.key('i');
            }
            self.paste(format!("@{p} "));
            return Ok(());
        }
        let viewing = b.lines.is_some();
        if k.code == Char('e') && self.embedded {
            return self
                .bridge
                .jump(&b.root, &b.path()?, if viewing { b.top + 1 } else { 1 });
        }
        let max = b
            .lines
            .as_ref()
            .map_or_else(|| b.matches().count(), Vec::len)
            .saturating_sub(1);
        let index = if viewing { &mut b.top } else { &mut b.selected };
        match k.code {
            Char('j') | Down => *index = (*index + 1).min(max),
            Char('k') | Up => *index = index.saturating_sub(1),
            PageDown => *index = (*index + 15).min(max),
            PageUp => *index = index.saturating_sub(15),
            Char('G') | End => *index = max,
            Char('g') | Home => *index = 0,
            Esc | Backspace if viewing => b.lines = None,
            Left | Char('h') if viewing => b.col = b.col.saturating_sub(12),
            Right | Char('l') if viewing => b.col = (b.col + 12).min(131072),
            Char('r') if viewing => {
                b.lines = Some(preview(&pin(&b.root, &b.path()?)?)?);
                b.top = 0;
            }
            _ if viewing => (),
            Esc if !b.filter.is_empty() => {
                b.filter.clear();
                b.selected = 0
            }
            Esc => self.mode = self.previous,
            Char('f' | '/') => {
                b.filter.clear();
                b.typing = true;
                b.selected = 0
            }
            Char('r') => {
                let root = b.root.clone();
                b.refresh(&root)?
            }
            Char('h') | Backspace | Left => {
                let parent = b
                    .dir
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map_or(String::new(), |(p, _)| format!("{p}/"));
                b.load(parent)?
            }
            Enter | Right | Char('l') => {
                let p = b.path()?;
                let f = pin(&b.root, &p)?;
                if f.metadata()?.is_dir() {
                    b.load(format!("{p}/"))?
                } else {
                    b.lines = Some(preview(&f)?);
                    b.col = 0;
                    b.top = 0
                }
            }
            _ => (),
        }
        Ok(())
    }
    pub fn draw_files(&self, f: &mut Frame, accent: Style, hint: Style) {
        let b = &self.files;
        let h = f.area().height;
        let room = (h - 4) as usize;
        let width = f.area().width - 2;
        let row = |y| Rect::new(1, y, width, 1);
        let path = if b.lines.is_some() {
            b.path().unwrap_or_default()
        } else {
            format!("./{}  f:{}", b.dir, b.filter)
        };
        let partial = if b.partial { " partial" } else { "" };
        let inbox = self.approvals() + self.board.data.inbox.len();
        let inbox = if inbox > 0 {
            format!(" · Inbox {inbox}")
        } else {
            String::new()
        };
        f.render_widget(
            Line::styled(format!("{}{inbox}{partial}  {path}", b.label()), accent),
            row(0),
        );
        let keys = if let Some(lines) = &b.lines {
            let top = b.top.min(lines.len().saturating_sub(room));
            for (i, l) in lines.iter().skip(top).take(room).enumerate() {
                f.render_widget(
                    Line::raw(format!(
                        "{:>5}  {}",
                        top + i + 1,
                        l.chars().skip(b.col).take(512).collect::<String>()
                    )),
                    row(2 + i as u16),
                )
            }
            "j/k h/l scroll  r reload  @ draft  Esc back"
        } else {
            let top = b.selected.saturating_sub(room - 1);
            if b.matches().next().is_none() {
                f.render_widget("No matching files", row(2))
            }
            for (i, (file, name)) in b.matches().skip(top).take(room).enumerate() {
                let on = i + top == b.selected;
                let mark = if on { ">" } else { " " };
                let suffix = if *file { "" } else { "/" };
                f.render_widget(
                    Line::styled(
                        format!("{mark} {name}{suffix}"),
                        if on { accent } else { Style::default() },
                    ),
                    row(2 + i as u16),
                )
            }
            if b.typing {
                "Enter apply  Esc clear"
            } else {
                "j/k Enter open h up f find @ draft Esc back"
            }
        };
        f.render_widget(Line::styled(self.notice.as_str(), accent), row(h - 2));
        f.render_widget(Line::styled(keys, hint), row(h - 1));
    }
}
