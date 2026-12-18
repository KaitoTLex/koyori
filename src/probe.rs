//! The terminal's own background and text colors, asked once as a window
//! starts (OSC 11 and 10), as opencode asks its terminal. koyori keeps that
//! background, so its panels have to be placed a step from it, which no fixed
//! color does on every theme. Only terminals known to answer are asked (a
//! multiplexer answers for the one it runs in). Every terminal answers device
//! attributes after the color queries, so that reply ends the wait at once,
//! and a second bounds it. Keys typed meanwhile are kept for the window.
use crate::theme;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use std::{
    env,
    io::Write,
    time::{Duration, Instant},
};

pub const QUERY: &[u8] = b"\x1b]11;?\x1b\\\x1b]10;?\x1b\\\x1b[c";
/// Long enough for a terminal across SSH.
const WAIT: Duration = Duration::from_secs(1);

/// What the terminal said, and what was typed while it did.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub canvas: Option<[u8; 3]>,
    pub text: Option<[u8; 3]>,
    /// The device attributes reply came: nothing more is on its way.
    pub done: bool,
    pub typed: Vec<u8>,
}

/// Fill in `profile` the terminal's colors where it is known to tell them,
/// and return the keys typed meanwhile, for the window to read first.
pub fn fill(profile: &mut theme::Profile) -> Vec<Event> {
    if !wanted(profile) {
        return vec![];
    }
    let raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if !raw && crossterm::terminal::enable_raw_mode().is_err() {
        return vec![];
    }
    let answer = ask();
    if !raw {
        let _ = crossterm::terminal::disable_raw_mode();
    }
    profile.canvas = answer.canvas;
    profile.text = answer.text;
    keys(&answer.typed)
}

/// Terminals that answer: by name, by the variables they set, or through a
/// multiplexer. Not inside Vim or Neovim, whose float sends the editor's
/// colors instead, nor without colors.
fn wanted(p: &theme::Profile) -> bool {
    let tty = unsafe { libc::isatty(0) == 1 && libc::isatty(1) == 1 };
    if !tty || p.no_color || p.inside_vim() || matches!(p.term.as_str(), "" | "dumb" | "unknown") {
        return false;
    }
    let program = env::var("TERM_PROGRAM").unwrap_or_default();
    !p.wrappers().is_empty()
        || matches!(p.colorterm.as_str(), "truecolor" | "24bit")
        || theme::truecolor_term(&p.term)
        || [
            "KITTY_WINDOW_ID",
            "WEZTERM_PANE",
            "ALACRITTY_WINDOW_ID",
            "GHOSTTY_RESOURCES_DIR",
            "VTE_VERSION",
            "KONSOLE_VERSION",
            "WT_SESSION",
        ]
        .iter()
        .any(|k| env::var_os(k).is_some())
        || matches!(
            program.as_str(),
            "iTerm.app" | "WezTerm" | "ghostty" | "Apple_Terminal" | "vscode"
        )
}

/// Ask, in raw mode, and read until the device attributes reply or the
/// deadline.
fn ask() -> Answer {
    let mut out = std::io::stdout();
    if out.write_all(QUERY).and_then(|()| out.flush()).is_err() {
        return Answer::default();
    }
    let end = Instant::now() + WAIT;
    let mut got = vec![];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut fd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = left.as_millis().clamp(1, 1000) as i32;
        let ready = unsafe { libc::poll(&mut fd, 1, ms) };
        if ready < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if ready <= 0 {
            break;
        }
        let mut buf = [0u8; 4096];
        let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        got.extend_from_slice(&buf[..n as usize]);
        if parse(&got).done {
            break;
        }
    }
    parse(&got)
}

/// Split what came into the color replies, the end of the answers (the
/// device attributes reply) and anything else, which was typed. A reply cut
/// off at the end is dropped.
pub fn parse(b: &[u8]) -> Answer {
    let mut a = Answer::default();
    let mut i = 0;
    while i < b.len() {
        if b[i] == 0x1b && b.get(i + 1) == Some(&b']') {
            // An OSC reply, up to BEL or ESC \.
            let mut j = i + 2;
            let end = loop {
                match b.get(j) {
                    None => break None,
                    Some(0x07) => break Some((j, j + 1)),
                    Some(0x1b) if b.get(j + 1) == Some(&b'\\') => break Some((j, j + 2)),
                    Some(_) => j += 1,
                }
            };
            let Some((stop, next)) = end else { break };
            let body = String::from_utf8_lossy(&b[i + 2..stop]);
            if let Some((which, value)) = body.split_once(';') {
                match which {
                    "11" => a.canvas = color(value).or(a.canvas),
                    "10" => a.text = color(value).or(a.text),
                    _ => (),
                }
            }
            i = next;
            continue;
        }
        if b[i..].starts_with(b"\x1b[?") {
            // Device attributes: ESC [ ? digits and semicolons, then c.
            let mut j = i + 3;
            while b.get(j).is_some_and(|c| c.is_ascii_digit() || *c == b';') {
                j += 1;
            }
            match b.get(j) {
                Some(b'c') => {
                    a.done = true;
                    i = j + 1;
                    continue;
                }
                None => break,
                Some(_) => (),
            }
        }
        a.typed.push(b[i]);
        i += 1;
    }
    a
}

/// `rgb:R/G/B` with one to four hex digits each (`rgba:` too), or `#RRGGBB`.
fn color(v: &str) -> Option<[u8; 3]> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16)
            .ok()
            .filter(|_| hex.len() == 6)?;
        let [_, r, g, b] = n.to_be_bytes();
        return Some([r, g, b]);
    }
    let mut parts = v
        .strip_prefix("rgb:")
        .or_else(|| v.strip_prefix("rgba:"))?
        .split('/');
    let mut out = [0u8; 3];
    for o in &mut out {
        let p = parts.next().filter(|p| (1..=4).contains(&p.len()))?;
        let n = u32::from_str_radix(p, 16).ok()?;
        let max = (1u32 << (4 * p.len())) - 1;
        *o = (f64::from(n) / f64::from(max) * 255.0).round() as u8;
    }
    Some(out)
}

/// Keys typed while the terminal answered, as crossterm reads them: text,
/// Enter, Tab, Backspace, Esc and Ctrl-letters. Escape sequences (arrows,
/// function keys) are dropped.
pub fn keys(b: &[u8]) -> Vec<Event> {
    let key = |code, m| Event::Key(KeyEvent::new(code, m));
    let none = KeyModifiers::NONE;
    let text = String::from_utf8_lossy(b);
    let mut chars = text.chars().peekable();
    let mut out = vec![];
    while let Some(c) = chars.next() {
        match c {
            '\r' | '\n' => out.push(key(KeyCode::Enter, none)),
            '\t' => out.push(key(KeyCode::Tab, none)),
            '\x7f' | '\x08' => out.push(key(KeyCode::Backspace, none)),
            '\x1b' => match chars.peek() {
                Some('O') => {
                    chars.next();
                    chars.next();
                }
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&n) {
                            break;
                        }
                    }
                }
                _ => out.push(key(KeyCode::Esc, none)),
            },
            '\x01'..='\x1a' => out.push(key(
                KeyCode::Char(char::from(c as u8 - 1 + b'a')),
                KeyModifiers::CONTROL,
            )),
            c if c.is_uppercase() => out.push(key(KeyCode::Char(c), KeyModifiers::SHIFT)),
            c if !c.is_control() => out.push(key(KeyCode::Char(c), none)),
            _ => (),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_split_from_typed_keys() {
        // kitty and zellij: ST-terminated, four digits a channel, then DA1.
        let a =
            parse(b"\x1b]11;rgb:1d1d/1a1a/1b1b\x1b\\\x1b]10;rgb:dbdb/d1d1/caca\x1b\\\x1b[?62;52c");
        assert_eq!(a.canvas, Some([0x1d, 0x1a, 0x1b]));
        assert_eq!(a.text, Some([0xdb, 0xd1, 0xca]));
        assert!(a.done && a.typed.is_empty());
        // BEL-terminated, two and one digits, typed text around the replies.
        let a = parse(b"hi\x1b]11;rgb:02/0a/1c\x07x\x1b]10;rgb:f/f/f\x07\x1b[?1;2c!");
        assert_eq!(a.canvas, Some([0x02, 0x0a, 0x1c]));
        assert_eq!(a.text, Some([255, 255, 255]));
        assert_eq!((a.done, a.typed.as_slice()), (true, b"hix!".as_slice()));
        // Nothing yet, a reply cut off, a terminal without OSC 11.
        assert_eq!(parse(b""), Answer::default());
        let a = parse(b"a\x1b]11;rgb:1d1d/1a");
        assert_eq!(
            (a.canvas, a.done, a.typed.as_slice()),
            (None, false, b"a".as_slice())
        );
        let a = parse(b"\x1b[?62;c");
        assert!(a.done && a.canvas.is_none());
        // Other forms and junk.
        assert_eq!(color("rgba:ffff/0000/8080/ffff"), Some([255, 0, 128]));
        assert_eq!(color("#1D1A1B"), Some([0x1d, 0x1a, 0x1b]));
        for bad in [
            "",
            "rgb:",
            "rgb:1/2",
            "rgb:12345/0/0",
            "rgb:zz/0/0",
            "#12345",
            "red",
        ] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }
    #[test]
    fn typed_keys_kept() {
        let k = |c: char, m| Event::Key(KeyEvent::new(KeyCode::Char(c), m));
        let n = KeyModifiers::NONE;
        assert_eq!(
            keys(b"aB\r\x7f\x03\x1b[A\x1bOPz\x1b"),
            vec![
                k('a', n),
                k('B', KeyModifiers::SHIFT),
                Event::Key(KeyEvent::new(KeyCode::Enter, n)),
                Event::Key(KeyEvent::new(KeyCode::Backspace, n)),
                k('c', KeyModifiers::CONTROL),
                k('z', n),
                Event::Key(KeyEvent::new(KeyCode::Esc, n)),
            ]
        );
        assert_eq!(keys("é".as_bytes()), vec![k('é', n)]);
    }
}
