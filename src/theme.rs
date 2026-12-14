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

pub fn wrappers() -> Vec<&'static str> {
    let mut names = vec![];
    if env::var_os("TMUX").is_some() {
        names.push("tmux")
    }
    if env::var_os("ZELLIJ").is_some() || env::var_os("ZELLIJ_SESSION_NAME").is_some() {
        names.push("zellij")
    }
    names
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
    if let Some(p) = config.palette {
        return ("base16", p);
    }
    if let Some(p) = editor.snapshot {
        return ("editor", p);
    }
    let light =
        env::var("COLORFGBG").is_ok_and(|s| matches!(s.rsplit(';').next(), Some("7" | "15")));
    let term = env::var("TERM").unwrap_or_default();
    let dumb = matches!(term.as_str(), "" | "dumb" | "unknown");
    let colorterm = env::var("COLORTERM").unwrap_or_default();
    let extended = term.contains("256") || term.contains("direct") || !colorterm.is_empty();
    match config.theme.as_deref() {
        Some("wave") => ("wave", WAVE.map(rgb)),
        Some("lotus") => ("lotus", LOTUS.map(rgb)),
        None if dumb && light => ("lotus", LOTUS.map(rgb)),
        None if dumb => ("wave", WAVE.map(rgb)),
        Some("terminal") => (
            "terminal",
            indexed(light, wrappers().is_empty() && extended),
        ),
        _ => {
            let depth =
                if wrappers().is_empty() && matches!(colorterm.as_str(), "truecolor" | "24bit") {
                    Depth::Rgb
                } else if extended || !wrappers().is_empty() {
                    Depth::Indexed
                } else {
                    Depth::Ansi
                };
            ("koyori", koyori(light, depth))
        }
    }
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
