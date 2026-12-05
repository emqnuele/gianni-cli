//! Colors, styles and terminal capabilities.
//!
//! Everything is rendered as raw SGR sequences so that styled text can be
//! measured, wrapped and cached as plain `String`s without extra allocations.

use std::io::IsTerminal;
use std::sync::OnceLock;

pub type Rgb = (u8, u8, u8);

// Palette "mediterranea": terracotta, limoncello, basilico, pomodoro on warm greys.
pub const ACCENT: Rgb = (232, 122, 88); // terracotta
pub const ACCENT2: Rgb = (244, 202, 112); // limoncello
pub const OK: Rgb = (134, 196, 120); // basilico
pub const ERR: Rgb = (232, 86, 76); // pomodoro
pub const WARN: Rgb = (244, 186, 96); // albicocca
pub const MUTED: Rgb = (160, 150, 138);
pub const FAINT: Rgb = (104, 96, 90);
pub const TEXT: Rgb = (238, 230, 216); // crema
pub const CODE: Rgb = (240, 196, 132);
pub const LINK: Rgb = (150, 196, 214); // azzurro mare
pub const VERDE: Rgb = (0, 156, 84);
pub const ROSSO: Rgb = (218, 48, 60);
pub const USER_BG: Rgb = (46, 40, 36);
pub const ADD_BG: Rgb = (30, 54, 34);
pub const DEL_BG: Rgb = (68, 30, 28);
pub const ADD_FG: Rgb = (150, 214, 140);
pub const DEL_FG: Rgb = (238, 128, 116);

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
    paint(ACCENT, s)
}
pub fn muted(s: &str) -> String {
    paint(MUTED, s)
}
pub fn faint(s: &str) -> String {
    paint(FAINT, s)
}
pub fn ok(s: &str) -> String {
    paint(OK, s)
}
pub fn err(s: &str) -> String {
    paint(ERR, s)
}
pub fn warn(s: &str) -> String {
    paint(WARN, s)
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
    for c in s.chars() {
        let c = if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c };
        let cw = c.width().unwrap_or(0);
        if w + cw > max {
            // make room for the ellipsis
            while w + 1 > max {
                if let Some(last) = out.pop() {
                    w -= last.width().unwrap_or(0);
                } else {
                    break;
                }
            }
            out.push('…');
            return out;
        }
        w += cw;
        out.push(c);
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
