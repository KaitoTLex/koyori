use crate::anim;
use anyhow::{Context, Result, ensure};
use ratatui::style::Color::{self, *};
use std::{collections::BTreeMap, env};

pub type Palette = [Color; 16];
pub type Roles = BTreeMap<String, String>;
#[derive(Default)]
pub struct Editor {
    pub owner: Option<String>,
    pub snapshot: Option<Palette>,
    pub revision: u64,
}

pub fn parse(map: &Roles, transparent: bool) -> Result<Palette> {
    ensure!(map.len() == 16, "expected base00..base0F");
    let mut colors = [Reset; 16];
    for (i, item) in colors.iter_mut().enumerate() {
        let v = map
            .get(&format!("base{i:02X}"))
            .context("missing Base16 role")?;
        if transparent && i == 0 && v == "default" {
            continue;
        }
        let v = v.strip_prefix('#').unwrap_or(v);
        ensure!(
            v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid Base16 RGB"
        );
        *item = rgb(u32::from_str_radix(v, 16)?);
    }
    Ok(colors)
}
fn rgb(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Rgb(r, g, b)
}

const WAVE: [u32; 16] = [
    0x1f1f28, 0x2a2a37, 0x2d4f67, 0x727169, 0xc8c093, 0xdcd7ba, 0xe6c384, 0xffffff, 0xe82424,
    0xffa066, 0xe6c384, 0x98bb6c, 0x7fb4ca, 0x7e9cd8, 0x957fb8, 0xd27e99,
];
const LOTUS: [u32; 16] = [
    0xf2ecbc, 0xe5ddb0, 0xc9cbd1, 0x8a8980, 0x545464, 0x545464, 0x43436c, 0x1f1f28, 0xc84053,
    0xcc6d00, 0x77713f, 0x6f894e, 0x597b75, 0x4d699b, 0x624c83, 0xb35b79,
];

/// The terminal a window runs in, as its environment describes it. A
/// standalone koyori reads its own; the service gets one per window from
/// that window's client (see service.rs) and draws each with its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub term: String,
    pub colorterm: String,
    pub colorfgbg: String,
    pub tmux: bool,
    pub zellij: bool,
    pub no_color: bool,
    /// In a Neovim terminal (`in_neovim`).
    pub nvim: bool,
    /// In Vim's `:terminal` (`$VIM_TERMINAL`).
    pub vim_terminal: bool,
    /// The terminal's own background and text, as it answered when the
    /// window started (probe.rs); None where it wasn't asked or didn't say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canvas: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<[u8; 3]>,
}
impl Profile {
    pub fn from_env() -> Self {
        let var = |k| env::var(k).unwrap_or_default();
        let set = |k| env::var_os(k).is_some();
        Self {
            term: var("TERM"),
            colorterm: var("COLORTERM"),
            colorfgbg: var("COLORFGBG"),
            tmux: set("TMUX"),
            zellij: set("ZELLIJ") || set("ZELLIJ_SESSION_NAME"),
            no_color: set("NO_COLOR"),
            nvim: in_neovim(),
            vim_terminal: set("VIM_TERMINAL"),
            canvas: None,
            text: None,
        }
    }
    /// Vim editing is the default and koyori keeps to Vim's keys.
    pub fn inside_vim(&self) -> bool {
        self.nvim || self.vim_terminal
    }
    pub fn wrappers(&self) -> Vec<&'static str> {
        let mut names = vec![];
        if self.tmux {
            names.push("tmux")
        }
        if self.zellij {
            names.push("zellij")
        }
        names
    }
}
/// In a Neovim terminal. Neovim sets `$NVIM`, its socket, for its terminal
/// jobs, and everything started from one inherits it: a tmux or zellij
/// server started there, every pane of it, an agent's shell. Where the socket
/// names the editor's process (`nvim.PID.N`, Neovim's default) and /proc can
/// tell, only a process that editor is an ancestor of is in it; otherwise
/// `$NVIM` alone says so.
pub fn in_neovim() -> bool {
    let Some(socket) = env::var_os("NVIM") else {
        return false;
    };
    let editor = std::path::Path::new(&socket)
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("nvim."))
        .and_then(|n| n.split('.').next())
        .and_then(|n| n.parse::<u32>().ok());
    let parent = |pid: u32| -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // After the command name, which may hold spaces: state, then parent.
        stat.get(stat.rfind(')')? + 1..)?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    };
    let mut pid = std::process::id();
    let (Some(editor), Some(_)) = (editor, parent(pid)) else {
        return true;
    };
    for _ in 0..256 {
        if pid == editor {
            return true;
        }
        match parent(pid) {
            Some(p) if p > 0 => pid = p,
            _ => return false,
        }
    }
    false
}
static PROFILE: std::sync::Mutex<Option<Profile>> = std::sync::Mutex::new(None);
/// The terminal being drawn or keyed now: this process's own unless a
/// service window set its own with `use_profile`.
pub fn profile() -> Profile {
    let mut p = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    p.get_or_insert_with(Profile::from_env).clone()
}
pub fn use_profile(p: &Profile) {
    let mut cur = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    if cur.as_ref() != Some(p) {
        *cur = Some(p.clone());
    }
}
pub fn wrappers() -> Vec<&'static str> {
    profile().wrappers()
}
fn rgb8([r, g, b]: [u8; 3]) -> anim::Rgb {
    let f = |v: u8| f64::from(v) / 255.0;
    (f(r), f(g), f(b))
}
/// The background of the terminal being drawn, where it said (probe.rs).
pub fn told_canvas() -> Option<anim::Rgb> {
    let p = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    p.as_ref().and_then(|p| p.canvas).map(rgb8)
}
fn told_text() -> Option<anim::Rgb> {
    let p = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    p.as_ref().and_then(|p| p.text).map(rgb8)
}
/// Terminals that take 24-bit color whatever COLORTERM says (which SSH
/// doesn't carry), also through zellij.
pub fn truecolor_term(term: &str) -> bool {
    [
        "kitty",
        "ghostty",
        "foot",
        "wezterm",
        "alacritty",
        "contour",
        "direct",
    ]
    .iter()
    .any(|n| term.contains(n))
}
/// Slots with a fixed role in koyori's UI, in Base16 order.
pub const PRIMARY: usize = 13;
pub const SECONDARY: usize = 14;
/// Keys in hints, menus and help.
pub const KEY: usize = SECONDARY;
/// Build, Plan and Docs lanes.
pub const BUILD: usize = 11;
pub const PLAN: usize = PRIMARY;
pub const DOCS: usize = SECONDARY;
pub const NAMES: [&str; 4] = ["koyori", "terminal", "wave", "lotus"];
pub fn resolve(config: &crate::config::Config, editor: &Editor) -> (&'static str, Palette) {
    if config.mono {
        return ("mono", [Reset; 16]);
    }
    let (name, p) = source(config, editor);
    (name, surfaces(p))
}
fn source(config: &crate::config::Config, editor: &Editor) -> (&'static str, Palette) {
    if let Some(p) = config.palette {
        return ("base16", p);
    }
    if let Some(p) = editor.snapshot {
        return ("editor", p);
    }
    let profile = profile();
    // The terminal's own background, where it said, else COLORFGBG.
    let light = profile.canvas.map_or_else(
        || matches!(profile.colorfgbg.rsplit(';').next(), Some("7" | "15")),
        |c| lightness(rgb8(c)) >= 50.0,
    );
    let term = profile.term.as_str();
    let dumb = matches!(term, "" | "dumb" | "unknown");
    let colorterm = profile.colorterm.as_str();
    let extended = term.contains("256") || term.contains("direct") || !colorterm.is_empty();
    let wrapped = !profile.wrappers().is_empty();
    match config.theme.as_deref() {
        Some("wave") => ("wave", WAVE.map(rgb)),
        Some("lotus") => ("lotus", LOTUS.map(rgb)),
        None if dumb && light => ("lotus", LOTUS.map(rgb)),
        None if dumb => ("wave", WAVE.map(rgb)),
        Some("terminal") => ("terminal", indexed(light, !wrapped && extended)),
        _ => {
            // zellij passes 24-bit color through; tmux only when set up to.
            let truecolor = matches!(colorterm, "truecolor" | "24bit") || truecolor_term(term);
            let depth = if truecolor && !profile.tmux {
                Depth::Rgb
            } else if extended || wrapped {
                Depth::Indexed
            } else {
                Depth::Ansi
            };
            ("koyori", koyori(light, depth))
        }
    }
}
/// How light a color looks: CIE L*, 0 black to 100 white. Surfaces are
/// placed in steps of it, which read alike on any canvas, where steps of RGB
/// vanish on a mid-dark one.
pub fn lightness(c: anim::Rgb) -> f64 {
    let linear = |v: f64| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(c.0) + 0.7152 * linear(c.1) + 0.0722 * linear(c.2);
    if y > 216.0 / 24389.0 {
        116.0 * y.cbrt() - 16.0
    } else {
        y * 24389.0 / 27.0
    }
}
/// Steps of lightness from the canvas, as opencode's dark theme steps its
/// raised surface (messages, its sidebar) and then its prompt over its own
/// near-black canvas (#141414 and #202020 over #0A0A0A, about 4 and 10),
/// further, as terminals' backgrounds are lighter and a box must read as one.
const RAISED: f64 = 9.0;
/// The prompt, beyond the raised surface.
const PROMPT: f64 = 7.0;
const SELECTED: f64 = 24.0;
/// A palette's own surfaces stay when this far from what they sit on.
const OWN: f64 = 6.0;
const OWN_SELECTED: f64 = 5.0;
/// Raised surfaces that show in every theme and depth, so the prompt,
/// messages and dialogs read as boxes; NO_COLOR keeps characters only.
/// Sixteen colors have no tinted neutrals: base01 becomes bright black (ANSI
/// 8), against which a selection in the terminal's own background (base02)
/// still stands out. Wherever the canvas is known (a Base16 or editor
/// palette's base00, or the terminal's background as it said), base01 and
/// base02 that sit too near it, or on its far side (an editor float darker
/// than its text area), are placed from it toward the text instead.
pub fn surfaces(p: Palette) -> Palette {
    surfaces_on(p, told_canvas(), told_text())
}
/// `surfaces` over a terminal whose background and text are as given.
pub fn surfaces_on(mut p: Palette, canvas: Option<anim::Rgb>, text: Option<anim::Rgb>) -> Palette {
    if p[1] == Reset {
        p[1] = Indexed(8);
    }
    if anim::rgb(p[1]).is_none() {
        return p;
    }
    let Some(canvas) = anim::rgb(p[0]).or(canvas) else {
        return p;
    };
    let dark = lightness(canvas) < 50.0;
    let toward = toward(canvas, anim::text(&p).or(text), dark);
    let like = p[1];
    if !beyond(p[1], canvas, OWN, dark) {
        p[1] = at_depth(lift(canvas, toward, RAISED), like, canvas, RAISED / 2.0);
    }
    let raised = anim::rgb(p[1]).unwrap_or(canvas);
    if !beyond(p[2], raised, OWN_SELECTED, dark) {
        p[2] = at_depth(lift(canvas, toward, SELECTED), like, raised, OWN_SELECTED);
    }
    // Hints and the prompt's placeholder (base04) stay readable on the
    // prompt, the lightest surface they sit on: an editor's line numbers
    // (koyori.nvim's base04) can be too dim for it.
    let panel = anim::rgb(prompt_on(&p, Some(canvas))).unwrap_or(raised);
    let side = if dark { 1.0 } else { -1.0 };
    if let (Some(hint), Some(text)) = (anim::rgb(p[4]), anim::text(&p).or(text))
        && (lightness(hint) - lightness(panel)) * side < READABLE
        && (lightness(text) - lightness(panel)) * side > READABLE
    {
        let step = (lightness(panel) + side * READABLE - lightness(hint)).abs();
        p[4] = at_depth(lift(hint, text, step), p[4], panel, READABLE);
    }
    p
}
/// Lightness between secondary text and the prompt it sits on.
const READABLE: f64 = 25.0;
/// `c` lies `by` or more lighter than `from` on a dark canvas, darker on a
/// light one.
fn beyond(c: Color, from: anim::Rgb, by: f64, dark: bool) -> bool {
    let side = if dark { 1.0 } else { -1.0 };
    anim::rgb(c).is_some_and(|c| (lightness(c) - lightness(from)) * side >= by)
}
/// What surfaces lighten toward on a dark canvas (darken toward on a light
/// one): the text, which keeps the theme's hue, unless it lies too near the
/// canvas for the steps; then white or black.
fn toward(canvas: anim::Rgb, text: Option<anim::Rgb>, dark: bool) -> anim::Rgb {
    let end = if dark {
        (1.0, 1.0, 1.0)
    } else {
        (0.0, 0.0, 0.0)
    };
    text.filter(|t| {
        let side = if dark { 1.0 } else { -1.0 };
        (lightness(*t) - lightness(canvas)) * side >= 2.0 * SELECTED
    })
    .unwrap_or(end)
}
/// `from` blended toward `to` until it is `step` lighter or darker, or all
/// the way.
fn lift(from: anim::Rgb, to: anim::Rgb, step: f64) -> anim::Rgb {
    let start = lightness(from);
    if (lightness(to) - start).abs() <= step {
        return to;
    }
    let (mut short, mut far) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (short + far) / 2.0;
        if (lightness(anim::tint(from, to, mid)) - start).abs() < step {
            short = mid;
        } else {
            far = mid;
        }
    }
    anim::tint(from, to, far)
}
/// `c` at the depth of `like`; at 256 colors the nearest xterm color still
/// `min` lighter (or darker) than `from`, so a step survives rounding.
fn at_depth(c: anim::Rgb, like: Color, from: anim::Rgb, min: f64) -> Color {
    let q = anim::color(c, like);
    if !matches!(q, Indexed(_)) {
        return q;
    }
    let side = if lightness(c) >= lightness(from) {
        1.0
    } else {
        -1.0
    };
    let ok = |x: anim::Rgb| (lightness(x) - lightness(from)) * side >= min;
    if anim::rgb(q).is_some_and(ok) {
        return q;
    }
    anim::nearest_where(c, ok).unwrap_or(q)
}
/// The prompt's panel, as opencode's: a step further from the canvas than
/// the raised surface its messages use (opencode's dark theme: #202020 over
/// #141414), at the palette's depth, and apart from the selection, which
/// marks text selected in it. The raised surface itself in 16 colors.
pub fn prompt(p: &Palette) -> Color {
    prompt_on(p, told_canvas())
}
/// `prompt` over a terminal whose background is as given.
pub fn prompt_on(p: &Palette, canvas: Option<anim::Rgb>) -> Color {
    const APART: f64 = 3.0;
    let Some(raised) = anim::rgb(p[1]) else {
        return p[1];
    };
    let dark = lightness(anim::rgb(p[0]).or(canvas).unwrap_or(raised)) < 50.0;
    let (end, side) = if dark {
        ((1.0, 1.0, 1.0), 1.0)
    } else {
        ((0.0, 0.0, 0.0), -1.0)
    };
    let mut step = PROMPT;
    if let Some(selected) = anim::rgb(p[2]) {
        // Too near the selection: halfway to it where there is room, else past it.
        let gap = (lightness(selected) - lightness(raised)) * side;
        if (gap - step).abs() < APART {
            step = if gap >= 2.0 * APART {
                gap / 2.0
            } else {
                gap + APART
            };
        }
    }
    at_depth(lift(raised, end, step), p[1], raised, step / 2.0)
}
#[derive(Clone, Copy, PartialEq)]
pub enum Depth {
    Ansi,
    Indexed,
    Rgb,
}
/// Hakui Koyori's colors: pink first, purple for the rest, a teal accent.
const KOYORI: [u32; 16] = [
    0, 0x2b2231, 0x47334f, 0x6e5c79, 0xa796b5, 0, 0xffbde1, 0xffffff, 0xff6188, 0xffab70, 0xffd787,
    0x8be0a4, 0x52dfce, 0xff95c8, 0x9d6fff, 0xf461a8,
];
const KOYORI_LIGHT: [u32; 16] = [
    0, 0xfbeff5, 0xf6d3e5, 0xc9afc9, 0x8c7394, 0, 0xe96ba8, 0x1f1f28, 0xd7385e, 0xc76a1a, 0x9a7400,
    0x2e9e5b, 0x138a7e, 0xd6337f, 0x7a4be0, 0xc2185b,
];
// Nearest xterm-256 entries for terminals without truecolor.
const KOYORI_256: [u8; 16] = [
    0, 236, 238, 243, 139, 0, 218, 231, 204, 215, 222, 114, 80, 212, 135, 205,
];
const KOYORI_LIGHT_256: [u8; 16] = [
    0, 255, 225, 249, 96, 0, 169, 235, 161, 166, 136, 29, 30, 162, 98, 125,
];
pub fn koyori(light: bool, depth: Depth) -> Palette {
    let mut p = match (depth, light) {
        (Depth::Rgb, false) => KOYORI.map(rgb),
        (Depth::Rgb, true) => KOYORI_LIGHT.map(rgb),
        (_, false) => KOYORI_256.map(Indexed),
        (_, true) => KOYORI_LIGHT_256.map(Indexed),
    };
    if depth == Depth::Ansi {
        // Sixteen colors: magentas for pink and purple, no tinted surfaces.
        p = [
            Reset,
            Reset,
            Reset,
            Reset,
            Reset,
            Reset,
            Indexed(13),
            Reset,
            Indexed(1),
            Indexed(3),
            Indexed(3),
            Indexed(2),
            Indexed(6),
            Indexed(13),
            Indexed(5),
            Indexed(5),
        ];
    }
    // The terminal's own background and text stay; only accents and surfaces change.
    p[0] = Reset;
    p[5] = Reset;
    p
}
pub fn indexed(light: bool, extended: bool) -> Palette {
    // Keep the terminal's actual defaults and ANSI accents. Only approximate neutrals.
    let mut p = [
        Reset,
        Indexed(236),
        Indexed(238),
        Indexed(243),
        Indexed(250),
        Reset,
        Reset,
        Reset,
        Indexed(1),
        Indexed(3),
        Indexed(3),
        Indexed(2),
        Indexed(6),
        Indexed(4),
        Indexed(5),
        Indexed(1),
    ];
    if light {
        p[1..5].copy_from_slice(&[Indexed(254), Indexed(251), Indexed(245), Indexed(240)])
    }
    if !extended {
        p[1..5].fill(Reset)
    }
    p
}
