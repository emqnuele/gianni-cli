//! Colors, styles and terminal capabilities.
//!
//! Everything is rendered as raw SGR sequences so that styled text can be
//! measured, wrapped and cached as plain `String`s without extra allocations.

use std::io::IsTerminal;
use std::sync::{OnceLock, RwLock};

pub type Rgb = (u8, u8, u8);

/// A complete color scheme. Every piece of UI reads colors from [`pal`], so
/// switching theme (even live, from `/settings`) restyles everything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub name: &'static str,
    pub blurb: &'static str,
    pub accent: Rgb,
    pub accent2: Rgb,
    pub ok: Rgb,
    pub err: Rgb,
    pub warn: Rgb,
    pub muted: Rgb,
    pub faint: Rgb,
    pub text: Rgb,
    pub code: Rgb,
    pub link: Rgb,
    /// The two i-dots of the wordmark.
    pub flag: (Rgb, Rgb),
    pub user_bg: Rgb,
    pub add_bg: Rgb,
    pub del_bg: Rgb,
    pub add_fg: Rgb,
    pub del_fg: Rgb,
    /// Drop shadow of the pixel wordmark.
    pub shadow: Rgb,
    /// Sunset banner: sky stops from the top down to the horizon.
    pub sky: [Rgb; 4],
    pub sun: Rgb,
    /// Sea: deep, mid, highlight.
    pub sea: [Rgb; 3],
    /// Silhouette color of the letters on the sunset.
    pub ink: Rgb,
    /// Syntect theme used for code.
    pub code_theme: &'static str,
}

pub const PALETTES: &[Palette] = &[
    Palette {
        name: "mediterraneo",
        blurb: "terracotta e limoncello",
        accent: (232, 122, 88),
        accent2: (244, 202, 112),
        ok: (134, 196, 120),
        err: (232, 86, 76),
        warn: (244, 186, 96),
        muted: (160, 150, 138),
        faint: (104, 96, 90),
        text: (238, 230, 216),
        code: (240, 196, 132),
        link: (150, 196, 214),
        flag: ((0, 156, 84), (218, 48, 60)),
        user_bg: (46, 40, 36),
        add_bg: (30, 54, 34),
        del_bg: (68, 30, 28),
        add_fg: (150, 214, 140),
        del_fg: (238, 128, 116),
        shadow: (92, 44, 34),
        sky: [(58, 34, 66), (150, 58, 72), (232, 112, 76), (250, 196, 112)],
        sun: (255, 236, 186),
        sea: [(24, 44, 66), (40, 78, 104), (250, 200, 130)],
        ink: (34, 22, 30),
        code_theme: "base16-ocean.dark",
    },
    Palette {
        name: "amalfi",
        blurb: "limoni, maioliche e mare",
        accent: (240, 200, 60),
        accent2: (96, 196, 220),
        ok: (140, 206, 110),
        err: (236, 96, 80),
        warn: (246, 180, 70),
        muted: (156, 160, 160),
        faint: (96, 104, 108),
        text: (236, 238, 230),
        code: (250, 216, 120),
        link: (110, 200, 236),
        flag: ((0, 156, 84), (218, 48, 60)),
        user_bg: (34, 42, 48),
        add_bg: (28, 54, 36),
        del_bg: (66, 32, 30),
        add_fg: (156, 220, 140),
        del_fg: (240, 136, 120),
        shadow: (20, 70, 110),
        sky: [(22, 74, 128), (46, 130, 186), (122, 196, 226), (236, 232, 170)],
        sun: (255, 244, 170),
        sea: [(10, 52, 96), (22, 96, 150), (210, 240, 250)],
        ink: (16, 34, 58),
        code_theme: "base16-eighties.dark",
    },
    Palette {
        name: "vesuvio",
        blurb: "lava, cenere e brace",
        accent: (246, 96, 56),
        accent2: (255, 170, 70),
        ok: (150, 200, 110),
        err: (255, 76, 70),
        warn: (255, 180, 80),
        muted: (158, 144, 136),
        faint: (100, 88, 84),
        text: (240, 226, 214),
        code: (255, 186, 120),
        link: (240, 160, 130),
        flag: ((0, 156, 84), (218, 48, 60)),
        user_bg: (44, 32, 30),
        add_bg: (34, 52, 30),
        del_bg: (76, 26, 22),
        add_fg: (160, 214, 130),
        del_fg: (255, 130, 110),
        shadow: (90, 26, 18),
        sky: [(22, 14, 16), (84, 22, 20), (186, 50, 28), (255, 136, 48)],
        sun: (255, 214, 120),
        sea: [(18, 12, 12), (52, 22, 18), (255, 120, 50)],
        ink: (14, 10, 10),
        code_theme: "base16-mocha.dark",
    },
    Palette {
        name: "laguna",
        blurb: "Venezia di notte, acqua e oro",
        accent: (110, 176, 236),
        accent2: (232, 200, 130),
        ok: (126, 204, 160),
        err: (236, 104, 110),
        warn: (236, 190, 110),
        muted: (146, 152, 170),
        faint: (88, 94, 112),
        text: (226, 230, 240),
        code: (236, 206, 150),
        link: (150, 200, 250),
        flag: ((0, 156, 84), (218, 48, 60)),
        user_bg: (32, 36, 50),
        add_bg: (24, 50, 44),
        del_bg: (64, 30, 40),
        add_fg: (140, 216, 170),
        del_fg: (240, 140, 150),
        shadow: (30, 40, 80),
        sky: [(10, 12, 30), (26, 34, 76), (68, 70, 132), (220, 170, 110)],
        sun: (250, 230, 170),
        sea: [(8, 18, 34), (22, 44, 76), (240, 206, 130)],
        ink: (6, 8, 20),
        code_theme: "base16-ocean.dark",
    },
    Palette {
        name: "latte",
        blurb: "chiaro, per terminali con sfondo bianco",
        accent: (196, 84, 48),
        accent2: (184, 128, 20),
        ok: (52, 132, 52),
        err: (190, 44, 36),
        warn: (170, 110, 10),
        muted: (112, 102, 92),
        faint: (160, 150, 140),
        text: (40, 34, 30),
        code: (150, 84, 20),
        link: (30, 100, 160),
        flag: ((0, 140, 72), (206, 36, 48)),
        user_bg: (236, 228, 216),
        add_bg: (214, 238, 208),
        del_bg: (248, 218, 212),
        add_fg: (36, 116, 36),
        del_fg: (168, 44, 34),
        shadow: (226, 196, 176),
        sky: [(248, 226, 196), (246, 196, 150), (236, 150, 104), (214, 104, 72)],
        sun: (255, 248, 226),
        sea: [(120, 160, 190), (170, 200, 220), (255, 244, 220)],
        ink: (60, 34, 30),
        code_theme: "InspiredGitHub",
    },
    Palette {
        name: "carbone",
        blurb: "bianco e nero, niente distrazioni",
        accent: (230, 230, 230),
        accent2: (160, 160, 160),
        ok: (190, 190, 190),
        err: (255, 255, 255),
        warn: (210, 210, 210),
        muted: (140, 140, 140),
        faint: (92, 92, 92),
        text: (228, 228, 228),
        code: (200, 200, 200),
        link: (210, 210, 210),
        flag: ((200, 200, 200), (200, 200, 200)),
        user_bg: (40, 40, 40),
        add_bg: (44, 52, 44),
        del_bg: (58, 42, 42),
        add_fg: (210, 230, 210),
        del_fg: (230, 200, 200),
        shadow: (64, 64, 64),
        sky: [(24, 24, 24), (70, 70, 70), (140, 140, 140), (210, 210, 210)],
        sun: (250, 250, 250),
        sea: [(16, 16, 16), (44, 44, 44), (200, 200, 200)],
        ink: (8, 8, 8),
        code_theme: "base16-eighties.dark",
    },
];

static PALETTE: RwLock<Palette> = RwLock::new(PALETTES[0]);

/// The active palette.
pub fn pal() -> Palette {
    *PALETTE.read().unwrap()
}

pub fn palette_by_name(name: &str) -> Option<&'static Palette> {
    let n = name.trim().to_lowercase();
    PALETTES.iter().find(|p| p.name == n)
}

pub fn set_palette(name: &str) -> bool {
    match palette_by_name(name) {
        Some(p) => {
            *PALETTE.write().unwrap() = *p;
            true
        }
        None => false,
    }
}

/// Presentation preferences (a runtime copy of the `ui` config section).
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub banner: String,
    pub spinner: String,
    pub animations: bool,
    pub dither: bool,
    pub compact: bool,
    pub footer: bool,
    pub notify: bool,
    pub code_theme: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            banner: "tramonto".into(),
            spinner: "cometa".into(),
            animations: true,
            dither: true,
            compact: false,
            footer: true,
            notify: true,
            code_theme: "auto".into(),
        }
    }
}

static PREFS: RwLock<Option<Prefs>> = RwLock::new(None);

pub fn prefs() -> Prefs {
    PREFS.read().unwrap().clone().unwrap_or_default()
}

pub fn set_prefs(p: Prefs) {
    *PREFS.write().unwrap() = Some(p);
}

/// Whether motion is allowed (setting on and an interactive terminal).
pub fn animate() -> bool {
    prefs().animations && interactive() && caps().color && std::env::var_os("GIANNI_NO_ANIM").is_none()
}

pub struct Caps {
    pub color: bool,
    pub truecolor: bool,
    pub stdout_tty: bool,
    pub stderr_tty: bool,
    pub stdin_tty: bool,
}

static CAPS: OnceLock<Caps> = OnceLock::new();

pub fn caps() -> &'static Caps {
    CAPS.get_or_init(|| {
        let stderr_tty = std::io::stderr().is_terminal();
        let stdout_tty = std::io::stdout().is_terminal();
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let term = std::env::var("TERM").unwrap_or_default();
        let colorterm = std::env::var("COLORTERM").unwrap_or_default();
        let truecolor = colorterm.contains("truecolor")
            || colorterm.contains("24bit")
            || std::env::var("TERM_PROGRAM").is_ok_and(|p| matches!(p.as_str(), "iTerm.app" | "WezTerm" | "vscode" | "ghostty" | "Hyper"))
            || term.contains("kitty")
            || term.contains("direct")
            || cfg!(windows);
        Caps {
            color: !no_color && term != "dumb" && (stderr_tty || stdout_tty),
            truecolor,
            stdout_tty,
            stderr_tty,
            stdin_tty: std::io::stdin().is_terminal(),
        }
    })
}

/// Whether the interactive chrome (spinner, cards, menus) can be drawn.
pub fn interactive() -> bool {
    caps().stderr_tty
}

pub fn width() -> usize {
    crossterm::terminal::size().map(|(w, _)| w as usize).unwrap_or(80).clamp(20, 400)
}

pub fn height() -> usize {
    crossterm::terminal::size().map(|(_, h)| h as usize).unwrap_or(24).max(5)
}

fn rgb_to_256(r: u8, g: u8, b: u8) -> u8 {
    // grayscale ramp is more precise for unsaturated colors
    if r.abs_diff(g) < 10 && g.abs_diff(b) < 10 {
        let avg = (r as u16 + g as u16 + b as u16) / 3;
        if avg < 8 {
            return 16;
        }
        if avg > 238 {
            return 231;
        }
        return 232 + ((avg - 8) * 24 / 231) as u8;
    }
    let q = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            (v - 35) / 40
        }
    };
    16 + 36 * q(r) + 6 * q(g) + q(b)
}

pub fn fg_code(c: Rgb) -> String {
    if caps().truecolor {
        format!("38;2;{};{};{}", c.0, c.1, c.2)
    } else {
        format!("38;5;{}", rgb_to_256(c.0, c.1, c.2))
    }
}

pub fn bg_code(c: Rgb) -> String {
    if caps().truecolor {
        format!("48;2;{};{};{}", c.0, c.1, c.2)
    } else {
        format!("48;5;{}", rgb_to_256(c.0, c.1, c.2))
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Style {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

impl Style {
    pub const fn new() -> Self {
        Style { fg: None, bg: None, bold: false, dim: false, italic: false, underline: false, strike: false }
    }
    pub const fn fg(mut self, c: Rgb) -> Self {
        self.fg = Some(c);
        self
    }
    pub const fn bg(mut self, c: Rgb) -> Self {
        self.bg = Some(c);
        self
    }
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
    pub const fn strike(mut self) -> Self {
        self.strike = true;
        self
    }
    pub const fn dim(mut self) -> Self {
        self.dim = true;
        self
    }

    pub fn is_plain(&self) -> bool {
        *self == Style::new()
    }

    pub fn prefix(&self) -> String {
        if !caps().color || self.is_plain() {
            return String::new();
        }
        let mut parts: Vec<String> = Vec::with_capacity(4);
        if self.bold {
            parts.push("1".into());
        }
        if self.dim {
            parts.push("2".into());
        }
        if self.italic {
            parts.push("3".into());
        }
        if self.underline {
            parts.push("4".into());
        }
        if self.strike {
            parts.push("9".into());
        }
        if let Some(c) = self.fg {
            parts.push(fg_code(c));
        }
        if let Some(c) = self.bg {
            parts.push(bg_code(c));
        }
        format!("\x1b[{}m", parts.join(";"))
    }

    pub fn paint(&self, s: &str) -> String {
        if !caps().color || self.is_plain() || s.is_empty() {
            return s.to_string();
        }
        format!("{}{}\x1b[0m", self.prefix(), s)
    }
}

pub fn paint(c: Rgb, s: &str) -> String {
    Style::new().fg(c).paint(s)
}
pub fn bold(s: &str) -> String {
    Style::new().bold().paint(s)
}
pub fn accent(s: &str) -> String {
    paint(pal().accent, s)
}
pub fn muted(s: &str) -> String {
    paint(pal().muted, s)
}
pub fn faint(s: &str) -> String {
    paint(pal().faint, s)
}
pub fn ok(s: &str) -> String {
    paint(pal().ok, s)
}
pub fn err(s: &str) -> String {
    paint(pal().err, s)
}
pub fn warn(s: &str) -> String {
    paint(pal().warn, s)
}

/// Linear interpolation between two colors, `t` in 0..=1.
pub fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Paint each char with a horizontal gradient.
pub fn gradient(s: &str, from: Rgb, to: Rgb) -> String {
    if !caps().color {
        return s.to_string();
    }
    let n = s.chars().count().max(2) - 1;
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        let c = lerp(from, to, i as f32 / n as f32);
        out.push_str(&format!("\x1b[{}m{}", fg_code(c), ch));
    }
    out.push_str("\x1b[0m");
    out
}

/// Display width of a string, ignoring ANSI escape sequences.
pub fn visible_width(s: &str) -> usize {
    use unicode_width::UnicodeWidthChar;
    let mut w = 0;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI ... final byte, or OSC ... BEL/ST
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if c == '\t' {
            w += 4;
            continue;
        }
        w += c.width().unwrap_or(0);
    }
    w
}

/// Truncate plain text to a display width, adding an ellipsis when cut.
pub fn truncate(s: &str, max: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    if max == 0 {
        return String::new();
    }
    let mut w = 0;
    let mut out = String::new();
    // widths of the visible chars in `out`, so the ellipsis can make room
    let mut widths: Vec<(usize, usize)> = Vec::new(); // (byte index, width)
    let mut styled = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // copy a whole escape sequence: it takes no room on screen
            styled = true;
            out.push(c);
            if chars.peek() == Some(&'[') {
                out.push(chars.next().unwrap());
                for e in chars.by_ref() {
                    out.push(e);
                    if e.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        let c = if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c };
        let cw = c.width().unwrap_or(0);
        if w + cw > max {
            while w + 1 > max {
                match widths.pop() {
                    Some((at, cw)) => {
                        out.truncate(at);
                        w -= cw;
                    }
                    None => break,
                }
            }
            out.push('…');
            if styled {
                out.push_str("\x1b[0m");
            }
            return out;
        }
        widths.push((out.len(), cw));
        out.push(c);
        w += cw;
    }
    out
}

/// Strip ANSI sequences (used when output is not a terminal).
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

pub fn human_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.0}k", n as f64 / 1e3)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

pub fn human_duration(d: std::time::Duration) -> String {
    let s = d.as_secs_f64();
    if s < 1.0 {
        format!("{}ms", d.as_millis())
    } else if s < 60.0 {
        format!("{s:.1}s")
    } else {
        format!("{}m{:02}s", (s / 60.0) as u64, (s % 60.0) as u64)
    }
}

/// Italian count with the right noun form: `n_of(1, "riga", "righe")` → "1 riga".
pub fn n_of(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Shorten a path by replacing the home dir with `~`.
pub fn tilde(path: &std::path::Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(rest) = path.strip_prefix(&home) {
            if rest.as_os_str().is_empty() {
                return "~".into();
            }
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Style a UI message, rendering `backtick` spans as code instead of
/// showing the backticks.
pub fn with_code(s: &str, base: fn(&str) -> String) -> String {
    if !s.contains('`') {
        return base(s);
    }
    s.split('`').enumerate().map(|(i, part)| if i % 2 == 1 { paint(pal().code, part) } else { base(part) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_ignores_ansi() {
        assert_eq!(visible_width("\x1b[1;38;5;10mciao\x1b[0m"), 4);
        assert_eq!(visible_width("日本"), 4);
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("hello world", 5), "hell…");
        assert_eq!(truncate("hi", 5), "hi");
    }

    #[test]
    fn gray_maps_to_ramp() {
        assert!(rgb_to_256(128, 128, 128) >= 232);
    }
}
