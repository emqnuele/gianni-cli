pub mod brand;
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
    line(&format!("{} {}", theme::accent("●"), theme::with_code(msg, theme::muted)));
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
    line(&format!("  {}", theme::with_code(msg, theme::faint)));
}

/// First line of a tool card: `◆ Title  detail`.
pub fn tool_header(title: &str, detail: &str) {
    let width = theme::width();
    let room = width.saturating_sub(theme::visible_width(title) + 5);
    let detail = theme::truncate(detail, room);
    line(&format!("{} {} {}", theme::accent("◆"), Style::new().bold().paint(title), theme::muted(&detail)));
}

/// Result line of a tool card plus optional preview lines.
pub fn tool_result(ok: bool, summary: &str, preview: &[String]) {
    let icon = if ok { theme::ok("✓") } else { theme::err("✗") };
    let summary = if ok { theme::muted(summary) } else { theme::err(summary) };
    line(&format!("  {} {} {}", theme::faint("╰"), icon, summary));
    if ok && theme::prefs().compact {
        return;
    }
    for p in preview {
        line(&format!("    {p}"));
    }
}

/// Desktop/terminal notification (OSC 9 + bell), when enabled.
pub fn notify(msg: &str) {
    if !theme::interactive() || !theme::prefs().notify {
        return;
    }
    let mut err = std::io::stderr();
    let _ = write!(err, "\x1b]9;gianni: {msg}\x07\x07");
    let _ = err.flush();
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
    let mut info = vec![format!(
        "{} {}",
        Style::new().fg(theme::pal().text).bold().paint(&format!("{}.", brand::greeting())),
        theme::faint(&format!("gianni {version}"))
    )];
    info.extend(lines.iter().cloned());
    brand::banner(&info);
}
