//! Inline arrow-key menu, used for approvals and pickers.

use super::theme::{self, Style};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::io::Write;

pub struct Opt {
    pub label: String,
    /// Secondary text shown faint after the label.
    pub hint: String,
    /// When set, selecting this option opens an inline text field.
    pub feedback: bool,
}

impl Opt {
    pub fn new(label: impl Into<String>) -> Self {
        Opt { label: label.into(), hint: String::new(), feedback: false }
    }
    pub fn with_feedback(label: impl Into<String>) -> Self {
        Opt { label: label.into(), hint: String::new(), feedback: true }
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = h.into();
        self
    }
}

#[derive(Debug, PartialEq)]
pub enum Choice {
    Pick(usize),
    Feedback(usize, String),
    Cancel,
    Interrupt,
}

/// Puts the terminal in raw mode for the guard's lifetime.
pub struct RawGuard;

impl RawGuard {
    pub fn new() -> std::io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(RawGuard)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

pub fn read_key() -> std::io::Result<Option<KeyEvent>> {
    match event::read()? {
        Event::Key(k) if k.kind != KeyEventKind::Release => Ok(Some(k)),
        _ => Ok(None),
    }
}

/// Show the menu and block until the user picks something.
pub fn select(opts: &[Opt], initial: usize, footer: &str) -> Choice {
    let Ok(_raw) = RawGuard::new() else {
        return Choice::Cancel;
    };
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\x1b[?25l");
    let mut idx = initial.min(opts.len().saturating_sub(1));
    let mut text = String::new();
    let mut rows = 0usize;

    let result = loop {
        let width = theme::width().saturating_sub(1);
        let mut lines = Vec::new();
        for (i, o) in opts.iter().enumerate() {
            let sel = i == idx;
            let pointer = if sel { theme::accent("❯") } else { " ".into() };
            let num = format!("{}.", i + 1);
            let mut label = theme::truncate(&o.label, width.saturating_sub(6));
            if o.feedback && sel {
                let shown = if text.is_empty() {
                    theme::faint("scrivi qui… (invio per inviare)")
                } else {
                    let room = width.saturating_sub(theme::visible_width(&label) + 10);
                    let chars: Vec<char> = text.chars().collect();
                    let start = chars.len().saturating_sub(room.max(10));
                    chars[start..].iter().collect::<String>()
                };
                label = format!("{label} {}{}", shown, theme::accent("▏"));
            }
            let mut body = if sel {
                format!("{} {}", Style::new().fg(theme::pal().accent).bold().paint(&num), Style::new().bold().paint(&label))
            } else {
                format!("{} {}", theme::faint(&num), theme::muted(&label))
            };
            let room = width.saturating_sub(theme::visible_width(&body) + 6);
            if !o.hint.is_empty() && room > 8 {
                body.push_str(&theme::faint(&format!("  {}", theme::truncate(&o.hint, room))));
            }
            lines.push(format!(" {pointer} {body}"));
        }
        lines.push(theme::faint(&format!("   {footer}")));
        let mut frame = String::new();
        if rows > 0 {
            frame.push('\r');
            if rows > 1 {
                frame.push_str(&format!("\x1b[{}A", rows - 1));
            }
            frame.push_str("\x1b[J");
        }
        frame.push_str(&lines.join("\r\n"));
        rows = lines.len();
        let _ = err.write_all(frame.as_bytes());
        let _ = err.flush();

        let Ok(Some(key)) = read_key() else { continue };
        let on_feedback = opts.get(idx).is_some_and(|o| o.feedback);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => break Choice::Interrupt,
            KeyCode::Esc => break Choice::Cancel,
            KeyCode::Up => idx = if idx == 0 { opts.len() - 1 } else { idx - 1 },
            KeyCode::Down | KeyCode::Tab => idx = (idx + 1) % opts.len(),
            KeyCode::Enter => {
                if on_feedback {
                    if text.trim().is_empty() {
                        break Choice::Pick(idx);
                    }
                    break Choice::Feedback(idx, text.trim().to_string());
                }
                break Choice::Pick(idx);
            }
            KeyCode::Backspace if on_feedback => {
                text.pop();
            }
            KeyCode::Char('u') if ctrl && on_feedback => text.clear(),
            KeyCode::Char(c) if on_feedback && !ctrl => text.push(c),
            KeyCode::Char('k') if !ctrl => idx = if idx == 0 { opts.len() - 1 } else { idx - 1 },
            KeyCode::Char('j') if !ctrl => idx = (idx + 1) % opts.len(),
            KeyCode::Char(c) if c.is_ascii_digit() => {
                let n = c.to_digit(10).unwrap() as usize;
                if n >= 1 && n <= opts.len() {
                    idx = n - 1;
                    if !opts[idx].feedback {
                        break Choice::Pick(idx);
                    }
                }
            }
            _ => {}
        }
    };

    // erase the menu
    let mut frame = String::from("\r");
    if rows > 1 {
        frame.push_str(&format!("\x1b[{}A", rows - 1));
    }
    frame.push_str("\x1b[J\x1b[?25h");
    let _ = err.write_all(frame.as_bytes());
    let _ = err.flush();
    result
}

/// Read a secret (no echo) from the terminal.
pub fn read_secret(prompt: &str) -> Option<String> {
    let mut err = std::io::stderr();
    let _ = write!(err, "{prompt}");
    let _ = err.flush();
    let _raw = RawGuard::new().ok()?;
    let mut s = String::new();
    loop {
        match event::read().ok()? {
            Event::Key(k) if k.kind != KeyEventKind::Release => match k.code {
                KeyCode::Enter => break,
                KeyCode::Esc => return None,
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return None,
                KeyCode::Backspace => {
                    if s.pop().is_some() {
                        let _ = err.write_all(b"\x08 \x08");
                    }
                }
                KeyCode::Char(c) => {
                    s.push(c);
                    let _ = err.write_all("•".as_bytes());
                }
                _ => {}
            },
            Event::Paste(p) => {
                for _ in p.chars() {
                    let _ = err.write_all("•".as_bytes());
                }
                s.push_str(p.trim());
            }
            _ => {}
        }
        let _ = err.flush();
    }
    let _ = err.write_all(b"\r\n");
    Some(s)
}
