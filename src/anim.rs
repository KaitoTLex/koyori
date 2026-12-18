//! opencode's TUI animations, ported value for value from packages/tui at
//! v2.2.5: the knight-rider scanner that runs under the prompt while an agent
//! works (ui/spinner.ts), the braille spinner beside "Thinking" and in a
//! working tab (component/spinner-frames.ts), the pulse that sweeps a working
//! session's tab (component/tab-pulse.tsx) and the tween (ui/animation.ts).
//! Times are milliseconds; colors blend as RGB in 0..1, as opentui's do.
use crate::theme::Palette;
use ratatui::style::Color;
use std::time::Instant;

pub type Rgb = (f64, f64, f64);

pub fn clamp(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}
pub fn smootherstep(v: f64) -> f64 {
    v * v * v * (v * (v * 6.0 - 15.0) + 10.0)
}
/// The tween's ease.
fn smoothstep(v: f64) -> f64 {
    v * v * (3.0 - 2.0 * v)
}
/// Accelerate over the first fifth, cruise, settle over the last fifth.
pub fn coast(v: f64) -> f64 {
    const RAMP: f64 = 0.2;
    if v < RAMP {
        v * v / (2.0 * RAMP * (1.0 - RAMP))
    } else if v > 1.0 - RAMP {
        1.0 - (1.0 - v) * (1.0 - v) / (2.0 * RAMP * (1.0 - RAMP))
    } else {
        (v - RAMP / 2.0) / (1.0 - RAMP)
    }
}
/// A sweep's strength at a cell: a short soft head ahead of the front, a long tail behind.
pub fn intensity_at(index: f64, front: f64, head: f64, tail: f64) -> f64 {
    let distance = front - index;
    if distance < 0.0 {
        smootherstep(clamp(1.0 + distance / head))
    } else {
        smootherstep(clamp(1.0 - distance / tail))
    }
}
fn fade_out(progress: f64) -> f64 {
    1.0 - smootherstep(progress)
}
/// Rise to peak over the attack fraction, then settle to rest over the remainder.
fn attack_decay(progress: f64, attack: f64, peak: f64, rest: f64) -> f64 {
    if progress < attack {
        peak * smootherstep(clamp(progress / attack))
    } else {
        peak - (peak - rest) * smootherstep(clamp((progress - attack) / (1.0 - attack)))
    }
}
fn glow_intensity_at(index: f64, tail: f64) -> f64 {
    smootherstep(clamp(1.0 - (index - 1.0).max(0.0) / tail))
}

/// The braille spinner, a frame every 80 ms.
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
pub fn spinner(since: Instant) -> &'static str {
    SPINNER[(since.elapsed().as_millis() / 80 % 10) as usize]
}

/// The scanner's cells.
pub const SCANNER: usize = 8;
const HOLD_START: i64 = 30;
const HOLD_END: i64 = 9;
const TRAIL: i64 = 6;
const INACTIVE: f64 = 0.6;
const MIN_ALPHA: f64 = 0.3;
/// One pass: out, a hold, back, a longer hold; a frame every 40 ms.
pub const SCAN_FRAMES: i64 = SCANNER as i64 + HOLD_END + (SCANNER as i64 - 1) + HOLD_START;
struct Scan {
    active: i64,
    holding: bool,
    hold: (i64, i64),
    moved: (i64, i64),
    forward: bool,
}
fn scan(frame: i64) -> Scan {
    let width = SCANNER as i64;
    let back = width - 1;
    let still = |active, hold, forward| Scan {
        active,
        holding: true,
        hold,
        moved: (0, 0),
        forward,
    };
    if frame < width {
        Scan {
            active: frame,
            holding: false,
            hold: (0, 0),
            moved: (frame, width),
            forward: true,
        }
    } else if frame < width + HOLD_END {
        still(width - 1, (frame - width, HOLD_END), true)
    } else if frame < width + HOLD_END + back {
        let b = frame - width - HOLD_END;
        Scan {
            active: width - 2 - b,
            holding: false,
            hold: (0, 0),
            moved: (b, back),
            forward: false,
        }
    } else {
        still(0, (frame - width - HOLD_END - back, HOLD_START), false)
    }
}
/// Position in the trail, 0 at the head; outside 0..TRAIL is unlit.
fn trail(s: &Scan, cell: i64) -> i64 {
    let distance = if s.forward {
        s.active - cell
    } else {
        cell - s.active
    };
    if s.holding {
        distance + s.hold.0
    } else if distance > 0 && distance < TRAIL {
        distance
    } else if distance == 0 {
        0
    } else {
        -1
    }
}
/// One scanner cell: lit (■) or not (⬝), then a brightness factor and an
/// alpha for its color.
pub type Cell = (bool, f64, f64);
pub fn scanner_at(frame: i64) -> [Cell; SCANNER] {
    let s = scan(frame.rem_euclid(SCAN_FRAMES));
    // Unlit cells dim while the head holds and brighten while it moves.
    let fade = if s.holding && s.hold.1 > 0 {
        let p = (s.hold.0 as f64 / s.hold.1 as f64).min(1.0);
        (1.0 - p * (1.0 - MIN_ALPHA)).max(MIN_ALPHA)
    } else if !s.holding && s.moved.1 > 0 {
        let p = (s.moved.0 as f64 / (s.moved.1 - 1).max(1) as f64).min(1.0);
        MIN_ALPHA + p * (1.0 - MIN_ALPHA)
    } else {
        1.0
    };
    std::array::from_fn(|cell| match trail(&s, cell as i64) {
        0 => (true, 1.0, 1.0),
        // A slight bloom behind the head.
        1 => (true, 1.15, 0.9),
        k @ 2..TRAIL => (true, 1.0, 0.65f64.powi(k as i32 - 1)),
        _ => (false, 1.0, INACTIVE * fade),
    })
}
pub fn scanner(since: Instant) -> [Cell; SCANNER] {
    scanner_at((since.elapsed().as_millis() / 40) as i64)
}

const RUN_DURATION: f64 = 2_800.0;
const RUN_ATTACK: f64 = 450.0;
const RUN_HEAD: f64 = 4.0;
const RUN_TAIL: f64 = 18.0;
const RUN_FADE_OUT: f64 = 500.0;
const COMPLETION_DURATION: f64 = 1_200.0;
const COMPLETION_ATTACK: f64 = 0.12;
const COMPLETION_OPACITY: f64 = 0.18;
const EDGE_FLASH_DURATION: f64 = 800.0;
const EDGE_FLASH_ATTACK: f64 = 0.1;
const EDGE_FLASH_OPACITY: f64 = 0.1;
const GLOW_IGNITION_DURATION: f64 = 600.0;
const GLOW_IGNITION_PEAK: f64 = 1.5;
const GLOW_IGNITION_ATTACK: f64 = 0.3;
const GLOW_FADE_OUT: f64 = 200.0;
const GLOW_RELEASE_DURATION: f64 = 900.0;
const GLOW_RELEASE_ATTACK: f64 = 0.12;
const GLOW_RELEASE_PEAK: f64 = 1.25;
pub const GLOW_TAIL: f64 = 12.0;
const GLOW_OPACITY: f64 = 0.16;
fn completion_opacity(p: f64) -> f64 {
    attack_decay(p, COMPLETION_ATTACK, 1.0, 0.0)
}
fn edge_flash(p: f64) -> f64 {
    attack_decay(p, EDGE_FLASH_ATTACK, 1.0, 0.0)
}
fn glow_ignition(p: f64) -> f64 {
    attack_decay(p, GLOW_IGNITION_ATTACK, GLOW_IGNITION_PEAK, 1.0)
}
/// The resting glow drains over the release's first part, the old 200 ms fade.
fn glow_release_drain(p: f64) -> f64 {
    fade_out(clamp(p / (GLOW_FADE_OUT / GLOW_RELEASE_DURATION)))
}
/// The diffusing glow swells above its resting level, then decays to nothing.
fn glow_release_swell(p: f64) -> f64 {
    attack_decay(p, GLOW_RELEASE_ATTACK, GLOW_RELEASE_PEAK, 0.0)
}

/// A one-shot: level() follows its shape over the duration.
#[derive(Clone, Copy)]
struct Envelope {
    duration: f64,
    shape: fn(f64) -> f64,
    clock: Option<f64>,
}
impl Envelope {
    fn new(duration: f64, shape: fn(f64) -> f64) -> Self {
        Self {
            duration,
            shape,
            clock: None,
        }
    }
    fn start(&mut self) {
        self.clock.get_or_insert(0.0);
    }
    fn stop(&mut self) {
        self.clock = None;
    }
    fn advance(&mut self, delta: f64) {
        if let Some(c) = &mut self.clock {
            *c += delta;
            if *c >= self.duration {
                self.clock = None;
            }
        }
    }
    fn active(&self) -> bool {
        self.clock.is_some()
    }
    fn level(&self) -> f64 {
        self.clock.map_or(0.0, |c| (self.shape)(c / self.duration))
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Idle,
    Attack,
    Sustain,
    Release,
}
/// A gated stage, as a synthesizer's: trigger runs the attack and holds
/// sustain at 1; release fades out from wherever it was at note-off.
#[derive(Clone, Copy)]
struct Gated {
    attack: (f64, fn(f64) -> f64),
    release: (f64, fn(f64) -> f64),
    phase: Phase,
    clock: f64,
    release_scale: f64,
}
impl Gated {
    fn new(attack: (f64, fn(f64) -> f64), release: (f64, fn(f64) -> f64), phase: Phase) -> Self {
        Self {
            attack,
            release,
            phase,
            clock: 0.0,
            release_scale: 1.0,
        }
    }
    fn trigger(&mut self) {
        self.phase = Phase::Attack;
        self.clock = 0.0;
    }
    fn release(&mut self) {
        if self.phase == Phase::Idle {
            return;
        }
        self.release_scale = self.level();
        self.phase = Phase::Release;
        self.clock = 0.0;
    }
    fn settle(&mut self, phase: Phase) {
        self.phase = phase;
        self.clock = 0.0;
    }
    fn advance(&mut self, delta: f64) {
        let duration = match self.phase {
            Phase::Idle | Phase::Sustain => return,
            Phase::Attack => self.attack.0,
            Phase::Release => self.release.0,
        };
        self.clock += delta;
        if self.clock < duration {
            return;
        }
        self.phase = if self.phase == Phase::Attack {
            Phase::Sustain
        } else {
            Phase::Idle
        };
        self.clock = 0.0;
    }
    fn level(&self) -> f64 {
        match self.phase {
            Phase::Idle => 0.0,
            Phase::Sustain => 1.0,
            Phase::Attack => (self.attack.1)(self.clock / self.attack.0),
            Phase::Release => self.release_scale * (self.release.1)(self.clock / self.release.0),
        }
    }
    fn animating(&self) -> bool {
        matches!(self.phase, Phase::Attack | Phase::Release)
    }
    fn release_progress(&self) -> Option<f64> {
        (self.phase == Phase::Release).then(|| self.clock / self.release.0)
    }
}

/// One tab's pulse: the sweep while it works, a flash at the left edge when
/// work starts or stops, a completion pulse, and the glow of unread work.
#[derive(Clone, Copy)]
pub struct Pulse {
    enabled: bool,
    active: bool,
    complete: bool,
    glow: bool,
    completion_pending: bool,
    sweep: f64,
    run: Gated,
    glow_env: Gated,
    completion: Envelope,
    flash: Envelope,
}
/// What a pulsing row blends toward, over its background.
pub struct Tints {
    pub background: Rgb,
    pub running: Rgb,
    pub glow: Rgb,
    pub flash: Rgb,
    pub completion: Rgb,
}
impl Pulse {
    pub fn new(enabled: bool, active: bool, complete: bool, glow: bool) -> Self {
        let mut p = Self {
            enabled,
            active,
            complete,
            glow,
            completion_pending: false,
            sweep: 0.0,
            run: Gated::new(
                (RUN_ATTACK, smootherstep),
                (RUN_FADE_OUT, fade_out),
                Phase::Idle,
            ),
            // A glow there from the start holds without its ignition.
            glow_env: Gated::new(
                (GLOW_IGNITION_DURATION, glow_ignition),
                (GLOW_RELEASE_DURATION, glow_release_drain),
                if glow { Phase::Sustain } else { Phase::Idle },
            ),
            completion: Envelope::new(COMPLETION_DURATION, completion_opacity),
            flash: Envelope::new(EDGE_FLASH_DURATION, edge_flash),
        };
        if enabled && active {
            p.run.trigger();
        }
        p
    }
    /// Something is still moving (a sustained glow is not).
    pub fn live(&self) -> bool {
        self.enabled
            && (self.active
                || self.run.animating()
                || self.glow_env.animating()
                || self.completion.active()
                || self.flash.active())
    }
    pub fn running(&self) -> f64 {
        self.run.level()
    }
    pub fn completion(&self) -> f64 {
        self.completion.level() * COMPLETION_OPACITY
    }
    pub fn flash(&self) -> f64 {
        self.flash.level() * EDGE_FLASH_OPACITY
    }
    pub fn glow_level(&self) -> f64 {
        self.glow_env.level()
    }
    pub fn glow_release_progress(&self) -> Option<f64> {
        self.glow_env.release_progress()
    }
    pub fn glow_release_swell(&self) -> f64 {
        self.glow_env.release_progress().map_or(0.0, |p| {
            glow_release_swell(p) * self.glow_env.release_scale.max(1.0)
        })
    }
    pub fn set_active(&mut self, v: bool) {
        if v == self.active {
            return;
        }
        self.active = v;
        if !self.enabled {
            return;
        }
        if v {
            self.sweep = 0.0;
            self.run.trigger();
            self.completion.stop();
            self.completion_pending = false;
        } else {
            self.run.release();
            self.completion_pending = true;
        }
        self.flash.start();
    }
    pub fn set_complete(&mut self, v: bool) {
        if v == self.complete {
            return;
        }
        self.complete = v;
        if !v {
            self.completion.stop();
            self.completion_pending = false;
        }
        if v && self.completion_pending {
            self.completion_pending = false;
            if self.enabled {
                self.completion.start();
            }
        }
    }
    pub fn set_glow(&mut self, v: bool) {
        if v == self.glow {
            return;
        }
        self.glow = v;
        // Without animations the glow still holds, only without its motion.
        if !self.enabled {
            self.glow_env
                .settle(if v { Phase::Sustain } else { Phase::Idle });
        } else if v {
            self.glow_env.trigger();
        } else {
            self.glow_env.release();
        }
    }
    pub fn advance(&mut self, delta: f64) {
        if !self.live() {
            return;
        }
        // The sweep keeps coasting from note-on through the release fade.
        if self.run.phase != Phase::Idle {
            self.sweep += delta;
        }
        self.run.advance(delta);
        self.glow_env.advance(delta);
        self.completion.advance(delta);
        self.flash.advance(delta);
        if !self.completion_pending {
            return;
        }
        if self.complete {
            self.completion_pending = false;
            self.completion.start();
        } else if self.run.release_progress().is_none() {
            self.completion_pending = false;
        }
    }
    /// The two sweep fronts across `width` cells; the second follows half a cycle behind.
    pub fn fronts(&self, width: usize) -> (f64, f64) {
        let cycles = self.sweep / RUN_DURATION;
        let start = -RUN_HEAD;
        let end = width as f64 - 1.0 + RUN_TAIL;
        let second = if cycles < 0.5 {
            0.0
        } else {
            (cycles + 0.5) % 1.0
        };
        (
            start + coast(cycles % 1.0) * (end - start),
            start + coast(second) * (end - start),
        )
    }
    /// The sweep's strength at one cell, in 32nds; 0 when idle.
    pub fn level_at(&self, cell: usize, width: usize) -> f64 {
        let running = self.running();
        if running == 0.0 || width == 0 {
            return 0.0;
        }
        let (a, b) = self.fronts(width);
        let x = cell as f64;
        let v = intensity_at(x, a, RUN_HEAD, RUN_TAIL).max(intensity_at(x, b, RUN_HEAD, RUN_TAIL))
            * running;
        (v * 32.0).round() / 32.0
    }
    /// Each cell's background, or None while nothing shows.
    pub fn row(
        &self,
        width: usize,
        t: &Tints,
        glow_tail: f64,
        flash_tail: Option<f64>,
    ) -> Option<Vec<Rgb>> {
        let running = self.running();
        let completion = self.completion();
        let flash = self.flash();
        let glow_level = self.glow_level();
        let release = self.glow_release_progress();
        if glow_level == 0.0
            && release.is_none()
            && running == 0.0
            && completion == 0.0
            && flash == 0.0
        {
            return None;
        }
        let w = width as f64;
        let fronts = (running != 0.0).then(|| self.fronts(width));
        let glow_tail = glow_tail.min((w - 2.0).max(1.0));
        let swell = self.glow_release_swell();
        let spread = if swell == 0.0 {
            0.0
        } else {
            glow_tail + smootherstep(release.unwrap_or(0.0)) * w
        };
        let flash_tail = flash_tail.map(|f| f.min((w - 2.0).max(1.0)));
        Some(
            (0..width)
                .map(|i| {
                    let x = i as f64;
                    let sweep = fronts.map_or(0.0, |(a, b)| {
                        intensity_at(x, a, RUN_HEAD, RUN_TAIL)
                            .max(intensity_at(x, b, RUN_HEAD, RUN_TAIL))
                            * 0.14
                            * running
                    });
                    let glow = if glow_level == 0.0 {
                        0.0
                    } else {
                        glow_intensity_at(x, glow_tail) * GLOW_OPACITY * glow_level
                    }
                    .max(if swell == 0.0 {
                        0.0
                    } else {
                        glow_intensity_at(x, spread) * GLOW_OPACITY * swell
                    });
                    let flash = flash_tail.map_or(flash, |f| flash * glow_intensity_at(x, f));
                    let mut out = t.background;
                    if glow != 0.0 {
                        out = mix(out, t.glow, glow);
                    }
                    if sweep != 0.0 {
                        out = mix(out, t.running, sweep);
                    }
                    if flash != 0.0 {
                        out = mix(out, t.flash, flash);
                    }
                    if completion != 0.0 {
                        out = mix(out, t.completion, completion);
                    }
                    out
                })
                .collect(),
        )
    }
}

/// A value that eases toward its target with the tween's smoothstep.
#[derive(Clone, Copy)]
pub struct Tween {
    from: f64,
    to: f64,
    start: Option<Instant>,
    ms: f64,
}
impl Tween {
    pub fn new(value: f64, ms: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: None,
            ms,
        }
    }
    fn progress(&self) -> f64 {
        self.start.map_or(1.0, |t| {
            (t.elapsed().as_secs_f64() * 1000.0 / self.ms).min(1.0)
        })
    }
    pub fn value(&self) -> f64 {
        self.from + (self.to - self.from) * smoothstep(self.progress())
    }
    pub fn jump(&mut self, v: f64) {
        *self = Self::new(v, self.ms);
    }
    pub fn animate(&mut self, to: f64) {
        if to == self.to {
            return;
        }
        self.from = self.value();
        self.to = to;
        self.start = Some(Instant::now());
    }
    pub fn moving(&self) -> bool {
        self.progress() < 1.0
    }
}

/// opencode's elapsed time: 850ms, 12.4s, 3m 5s, 2h 10m, 1d 4h.
pub fn duration(ms: u128) -> String {
    match ms {
        0..1_000 => format!("{ms}ms"),
        1_000..60_000 => format!("{:.1}s", ms as f64 / 1000.0),
        60_000..3_600_000 => format!("{}m {}s", ms / 60_000, ms % 60_000 / 1000),
        3_600_000..86_400_000 => format!("{}h {}m", ms / 3_600_000, ms % 3_600_000 / 60_000),
        _ => format!("{}d {}h", ms / 86_400_000, ms % 86_400_000 / 3_600_000),
    }
}

/// The RGB of a palette color: truecolor as is, an xterm-256 color by its
/// standard table. None for the terminal's own colors and ANSI 0-15, whose
/// values koyori doesn't know.
pub fn rgb(c: Color) -> Option<Rgb> {
    let f = |v: u8| f64::from(v) / 255.0;
    match c {
        Color::Rgb(r, g, b) => Some((f(r), f(g), f(b))),
        Color::Indexed(i) if i >= 16 => Some(xterm(i)),
        _ => None,
    }
}
fn xterm(i: u8) -> Rgb {
    if i >= 232 {
        let v = f64::from(8 + 10 * (i - 232)) / 255.0;
        return (v, v, v);
    }
    let i = i - 16;
    let level = |v: u8| {
        if v == 0 {
            0.0
        } else {
            f64::from(55 + 40 * v) / 255.0
        }
    };
    (level(i / 36), level(i / 6 % 6), level(i % 6))
}
fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}
/// `base` toward `overlay` by `alpha`, in whole channels as opencode's tint.
pub fn tint(base: Rgb, overlay: Rgb, alpha: f64) -> Rgb {
    let (r, g, b) = mix(base, overlay, alpha);
    let whole = |v: f64| (v * 255.0).round() / 255.0;
    (whole(r), whole(g), whole(b))
}
/// For the terminal, at the depth of `like`: truecolor, or the nearest
/// xterm-256 color when `like` is one.
pub fn color(c: Rgb, like: Color) -> Color {
    let byte = |v: f64| (clamp(v) * 255.0).round() as u8;
    if matches!(like, Color::Indexed(_)) {
        let distance = |x: Rgb| (x.0 - c.0).powi(2) + (x.1 - c.1).powi(2) + (x.2 - c.2).powi(2);
        let best = (16..=255u8)
            .min_by(|a, b| distance(xterm(*a)).total_cmp(&distance(xterm(*b))))
            .unwrap_or(16);
        return Color::Indexed(best);
    }
    Color::Rgb(byte(c.0), byte(c.1), byte(c.2))
}
/// The xterm-256 color nearest `c` among those `ok` accepts.
pub fn nearest_where(c: Rgb, ok: impl Fn(Rgb) -> bool) -> Option<Color> {
    let distance = |x: Rgb| (x.0 - c.0).powi(2) + (x.1 - c.1).powi(2) + (x.2 - c.2).powi(2);
    (16..=255u8)
        .filter(|i| ok(xterm(*i)))
        .min_by(|a, b| distance(xterm(*a)).total_cmp(&distance(xterm(*b))))
        .map(Color::Indexed)
}
/// The terminal's own background, which koyori leaves alone: as the
/// terminal said (probe.rs), else estimated halfway from the raised surface
/// toward black (white for a light palette), near enough to fade a glyph over.
pub fn canvas(p: &Palette) -> Option<Rgb> {
    rgb(p[0]).or_else(crate::theme::told_canvas).or_else(|| {
        let raised = rgb(p[1])?;
        let light = 0.299 * raised.0 + 0.587 * raised.1 + 0.114 * raised.2 > 0.5;
        let end = if light { 1.0 } else { 0.0 };
        Some(tint(raised, (end, end, end), 0.5))
    })
}
/// Body text: the palette's own, else its strongest, else its secondary text.
pub fn text(p: &Palette) -> Option<Rgb> {
    rgb(p[5]).or_else(|| rgb(p[7])).or_else(|| rgb(p[4]))
}
/// `c` brightened by `bright`, at `alpha` over the terminal's background, as
/// opentui draws a translucent glyph; `c` itself where either is unknown.
pub fn translucent(p: &Palette, c: Color, bright: f64, alpha: f64) -> Color {
    match (rgb(c), canvas(p)) {
        (Some(v), Some(bg)) => {
            let lit = (
                (v.0 * bright).min(1.0),
                (v.1 * bright).min(1.0),
                (v.2 * bright).min(1.0),
            );
            color(mix(bg, lit, alpha), c)
        }
        _ => c,
    }
}

#[cfg(test)]
mod oracle;
#[cfg(test)]
mod tests {
    use super::oracle::*;
    use super::*;
    fn hex(c: Rgb) -> String {
        let b = |v: f64| (clamp(v) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", b(c.0), b(c.1), b(c.2))
    }
    fn of(v: u32) -> Rgb {
        let [_, r, g, b] = v.to_be_bytes();
        (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
    }
    #[test]
    fn scanner_is_opencodes() {
        for (f, want) in FRAMES.iter().enumerate() {
            let got: String = scanner_at(f as i64)
                .iter()
                .map(|c| if c.0 { '■' } else { '⬝' })
                .collect();
            assert_eq!(&got, want, "frame {f}");
        }
        assert_eq!(
            scanner_at(SCAN_FRAMES).map(|c| c.0),
            scanner_at(0).map(|c| c.0)
        );
        let base = of(0x8be0a4);
        for (f, cell, r, g, b, a) in CELLS {
            let (_, bright, alpha) = scanner_at(f)[cell];
            let lit = (
                (base.0 * bright).min(1.0),
                (base.1 * bright).min(1.0),
                (base.2 * bright).min(1.0),
            );
            let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
            assert!(
                near(lit.0, r) && near(lit.1, g) && near(lit.2, b) && near(alpha, a),
                "frame {f} cell {cell}: {lit:?} at {alpha}"
            );
        }
    }
    #[test]
    fn pulse_is_opencodes() {
        let bg = of(0x2b2231);
        let (white, accent) = ((1.0, 1.0, 1.0), of(0xff95c8));
        let t = Tints {
            background: bg,
            running: tint(bg, white, 0.25),
            glow: tint(bg, accent, 0.45),
            flash: tint(bg, white, 0.7),
            completion: tint(bg, accent, 0.45),
        };
        assert_eq!(
            [hex(t.running), hex(t.flash), hex(t.glow)],
            ["#605965", "#bfbdc1", "#8a5675"]
        );
        // A run starts; 6 s later it ends complete and unread; 3 s after
        // that the tab is viewed.
        let mut p = Pulse::new(true, false, false, false);
        let mut seen = vec![];
        p.set_active(true);
        seen.push(p);
        for _ in 0..120 {
            p.advance(50.0);
            seen.push(p);
        }
        p.set_active(false);
        p.set_complete(true);
        p.set_glow(true);
        seen.push(p);
        for _ in 0..60 {
            p.advance(50.0);
            seen.push(p);
        }
        p.set_complete(false);
        p.set_glow(false);
        seen.push(p);
        for _ in 0..24 {
            p.advance(50.0);
            seen.push(p);
        }
        let near = |x: f64, y: f64| (x - y).abs() < 1e-9;
        for (i, running, completion, flash, glow, release, swell, live, a, b, level) in STEPS {
            let s = seen[i];
            assert!(
                near(s.running(), running)
                    && near(s.completion(), completion)
                    && near(s.flash(), flash)
                    && near(s.glow_level(), glow)
                    && near(s.glow_release_progress().unwrap_or(-1.0), release)
                    && near(s.glow_release_swell(), swell)
                    && s.live() == live,
                "step {i}"
            );
            if running != 0.0 {
                let (fa, fb) = s.fronts(31);
                assert!(near(fa, a) && near(fb, b), "step {i}: fronts {fa} {fb}");
            }
            assert!(
                near(s.level_at(1, 31), (level * 32.0).round() / 32.0),
                "step {i}"
            );
        }
        for (i, want) in ROWS {
            let got = seen[i].row(31, &t, GLOW_TAIL, Some(8.0)).expect("visible");
            let got: Vec<String> = got.into_iter().map(hex).collect();
            assert_eq!(got, want, "step {i}");
        }
        assert!(seen[200].row(31, &t, GLOW_TAIL, Some(8.0)).is_none());
    }
    #[test]
    fn colors_and_durations() {
        assert_eq!(
            rgb(Color::Indexed(236)).map(hex).as_deref(),
            Some("#303030")
        );
        assert_eq!(
            rgb(Color::Indexed(212)).map(hex).as_deref(),
            Some("#ff87d7")
        );
        assert_eq!(rgb(Color::Indexed(5)), None);
        assert_eq!(
            color(of(0x313131), Color::Indexed(236)),
            Color::Indexed(236)
        );
        assert_eq!(
            color(of(0x2b2231), Color::Rgb(0, 0, 0)),
            Color::Rgb(43, 34, 49)
        );
        assert_eq!(
            [850, 12_400, 185_000, 7_800_000, 100_800_000].map(duration),
            ["850ms", "12.4s", "3m 5s", "2h 10m", "1d 4h"]
        );
    }
}
