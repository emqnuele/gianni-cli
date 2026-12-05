pub mod diff;
pub mod editor;
pub mod highlight;
pub mod markdown;
pub mod select;
pub mod spinner;
pub mod theme;

use std::io::Write;
use theme::Style;

/// Write UI chrome to stderr (stops the spinner first).
pub fn line(s: &str) {
    spinner::stop();
    let mut err = std::io::stderr().lock();
    let text = if theme::caps().color { s.to_string() } else { theme::strip_ansi(s) };
    let _ = writeln!(err, "{text}");
    let _ = err.flush();
}

pub fn blank() {
    line("");
}

pub fn info(msg: &str) {
    line(&format!("{} {}", theme::accent("●"), theme::muted(msg)));
}

pub fn success(msg: &str) {
    line(&format!("{} {}", theme::ok("✓"), msg));
}

pub fn warn(msg: &str) {
    line(&format!("{} {}", theme::warn("▲"), theme::warn(msg)));
}

pub fn error(msg: &str) {
    line(&format!("{} {}", theme::err("✗"), theme::err(msg)));
}

pub fn hint(msg: &str) {
    line(&format!("  {}", theme::faint(msg)));
}

/// First line of a tool card: `◆ Title  detail`.
pub fn tool_header(title: &str, detail: &str) {
    let width = theme::width();
    let room = width.saturating_sub(theme::visible_width(title) + 5);
    let detail = theme::truncate(detail, room);
    line(&format!(
        "{} {} {}",
        theme::paint(theme::ACCENT2, "◆"),
        Style::new().bold().paint(title),
        theme::muted(&detail)
    ));
}

/// Result line of a tool card plus optional preview lines.
pub fn tool_result(ok: bool, summary: &str, preview: &[String]) {
    let icon = if ok { theme::ok("✓") } else { theme::err("✗") };
    let summary = if ok { theme::muted(summary) } else { theme::err(summary) };
    line(&format!("  {} {} {}", theme::faint("└"), icon, summary));
    for p in preview {
        line(&format!("    {p}"));
    }
}

pub fn clear_screen() {
    spinner::stop();
    let _ = std::io::stderr().write_all(b"\x1b[2J\x1b[3J\x1b[H");
}

/// Restore the terminal to a sane state (cursor visible, raw mode off).
pub fn restore_terminal() {
    spinner::stop();
    let _ = crossterm::terminal::disable_raw_mode();
    if theme::interactive() {
        let _ = std::io::stderr().write_all(b"\x1b[?25h\x1b[?2004l");
        let _ = std::io::stderr().flush();
    }
}

/// Animated wordmark shown when the interactive session starts.
pub fn banner(version: &str, lines: &[String]) {
    let word = "gianni";
    let mut err = std::io::stderr();
    if theme::interactive() && theme::caps().color {
        let _ = err.write_all(b"\x1b[?25l");
        for step in 0..=12 {
            let t = step as f32 / 12.0;
            let mut s = String::from("\r  ");
            for (i, ch) in word.chars().enumerate() {
                let local = (t * 1.6 - i as f32 * 0.1).clamp(0.0, 1.0);
                let target = theme::lerp(theme::ACCENT, theme::ACCENT2, i as f32 / 5.0);
                let c = theme::lerp((30, 32, 40), target, local);
                s.push_str(&format!("\x1b[1;{}m{}", theme::fg_code(c), ch));
            }
            s.push_str("\x1b[0m");
            let spark = ["  ", " ·", " ✧", " ✦"][(step / 3).min(3)];
            s.push_str(&theme::paint(theme::ACCENT2, spark));
            let _ = err.write_all(s.as_bytes());
            let _ = err.flush();
            std::thread::sleep(std::time::Duration::from_millis(18));
        }
        let _ = err.write_all(format!("  {}\x1b[?25h\n", theme::faint(&format!("v{version}"))).as_bytes());
    } else {
        let _ = writeln!(err, "  {word} v{version}");
    }
    for l in lines {
        let _ = writeln!(err, "  {l}");
    }
    let _ = writeln!(err);
}
