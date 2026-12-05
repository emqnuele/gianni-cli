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

/// First visible row of a scrolling list so that `sel` stays on screen,
/// with one row of look-ahead when possible.
pub fn scroll_top(sel: usize, top: usize, len: usize, rows: usize) -> usize {
    if len <= rows || rows == 0 {
        return 0;
    }
    let max_top = len - rows;
    let mut top = top.min(max_top);
    if sel < top + 1 && sel > 0 {
        top = sel - 1;
    } else if sel == 0 {
        top = 0;
    }
    if sel + 2 > top + rows {
        top = (sel + 2).saturating_sub(rows).min(max_top);
    }
    if sel == len - 1 {
        top = max_top;
    }
    top
}

/// One cell of a scrollbar for row `i` (absolute index) of a list showing
/// `rows` items from `top`. Empty when everything fits.
pub fn scrollbar(i: usize, top: usize, len: usize, rows: usize) -> String {
    if len <= rows || rows == 0 {
        return String::new();
    }
    let r = i - top;
    let thumb = (rows * rows).div_ceil(len).clamp(1, rows);
    let pos = if len == rows { 0 } else { (top * (rows - thumb) + (len - rows) / 2) / (len - rows) };
    if r >= pos && r < pos + thumb {
        theme::accent("┃")
    } else {
        theme::faint("│")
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
    let mut top = 0usize;

    let result = loop {
        let width = theme::width().saturating_sub(3);
        // never draw more rows than the terminal has, or redraws break
        let visible = theme::height().saturating_sub(3).clamp(3, 14).min(opts.len());
        top = scroll_top(idx, top, opts.len(), visible);
        let mut lines = Vec::new();
        for (i, o) in opts.iter().enumerate().skip(top).take(visible) {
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
            let bar = scrollbar(i, top, opts.len(), visible);
            if bar.is_empty() {
                lines.push(format!(" {pointer} {body}"));
            } else {
                let pad = (width + 1).saturating_sub(theme::visible_width(&body) + 3);
                lines.push(format!(" {pointer} {body}{}{bar}", " ".repeat(pad)));
            }
        }
        let more = if opts.len() > visible { format!("{}/{} · ", idx + 1, opts.len()) } else { String::new() };
        lines.push(theme::faint(&format!("   {more}{footer}")));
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
            KeyCode::PageUp => idx = idx.saturating_sub(10),
            KeyCode::PageDown => idx = (idx + 10).min(opts.len() - 1),
            KeyCode::Home if !on_feedback => idx = 0,
            KeyCode::End if !on_feedback => idx = opts.len() - 1,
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

/// A row of a [`search_select`] list.
#[derive(Clone)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub hint: String,
}

/// A list you filter by typing: the search field is always live, arrows move,
/// enter picks. With an empty query it shows `base`; otherwise `search(query)`.
/// When nothing matches and `free_text` is set, the typed text itself can be
/// picked (e.g. an exact model id).
pub fn search_select(
    title: &str,
    base: &[Row],
    current: Option<&str>,
    search: &dyn Fn(&str) -> Vec<Row>,
    free_text: bool,
    initial_query: &str,
) -> Option<String> {
    let _raw = RawGuard::new().ok()?;
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\x1b[?25l");
    let mut query = initial_query.to_string();
    let mut rows_drawn = 0usize;
    let mut idx = current.and_then(|c| base.iter().position(|r| r.id == c)).unwrap_or(0);
    let mut top = 0usize;
    let mut list: Vec<Row> = base.to_vec();
    let mut last_query = String::new();

    let result = loop {
        if query != last_query {
            list = if query.trim().is_empty() { base.to_vec() } else { search(query.trim()) };
            if list.is_empty() && free_text && !query.trim().is_empty() {
                list.push(Row {
                    id: query.trim().to_string(),
                    label: "usa questo id così com'è".into(),
                    hint: "nessun modello trovato con questo nome".into(),
                });
            }
            idx = 0;
            top = 0;
            last_query = query.clone();
        }
        let width = theme::width().saturating_sub(3);
        let visible = theme::height().saturating_sub(5).clamp(3, 14).min(list.len().max(1));
        top = scroll_top(idx, top, list.len(), visible);
        let id_w = list.iter().map(|r| theme::visible_width(&r.id)).max().unwrap_or(10).min(width / 2).max(10);

        let mut lines = Vec::new();
        let field = if query.is_empty() {
            format!("{}{}", theme::accent("▏"), theme::faint("scrivi per cercare…"))
        } else {
            format!("{}{}", Style::new().bold().paint(&query), theme::accent("▏"))
        };
        lines.push(format!(" {} {}  {}", theme::accent("⌕"), theme::muted(title), field));
        if list.is_empty() {
            let msg =
                if query.is_empty() { "lista vuota: scrivi per cercare".to_string() } else { format!("nessun risultato per \"{query}\"") };
            lines.push(theme::faint(&format!("   {msg}")));
        }
        for (i, r) in list.iter().enumerate().skip(top).take(visible) {
            let sel = i == idx;
            let pointer = if sel { theme::accent("❯") } else { " ".into() };
            let cur = current == Some(r.id.as_str());
            let id = theme::truncate(&r.id, id_w);
            let pad = " ".repeat(id_w.saturating_sub(theme::visible_width(&id)));
            let id =
                if sel { Style::new().fg(theme::pal().accent).bold().paint(&id) } else { Style::new().fg(theme::pal().text).paint(&id) };
            let mark = if cur { theme::ok("✓") } else { " ".into() };
            let mut body = format!("{id}{pad} {mark} {}", if sel { Style::new().bold().paint(&r.label) } else { theme::muted(&r.label) });
            let room = width.saturating_sub(theme::visible_width(&body) + 6);
            if !r.hint.is_empty() && room > 8 {
                body.push_str(&theme::faint(&format!("  {}", theme::truncate(&r.hint, room))));
            }
            let body = theme::truncate(&body, width.saturating_sub(3));
            let bar = scrollbar(i, top, list.len(), visible);
            let pad = (width + 1).saturating_sub(theme::visible_width(&body) + 3);
            lines.push(format!(" {pointer} {body}{}{bar}", if bar.is_empty() { String::new() } else { " ".repeat(pad) }));
        }
        let pos = if list.len() > visible { format!("{}/{} · ", idx + 1, list.len()) } else { String::new() };
        let esc = if query.is_empty() { "esc annulla" } else { "esc pulisce" };
        lines.push(theme::faint(&format!("   {pos}↑↓ scegli · invio conferma · {esc}")));

        let mut frame = String::new();
        if rows_drawn > 0 {
            frame.push('\r');
            if rows_drawn > 1 {
                frame.push_str(&format!("\x1b[{}A", rows_drawn - 1));
            }
            frame.push_str("\x1b[J");
        }
        frame.push_str(&lines.join("\r\n"));
        rows_drawn = lines.len();
        let _ = err.write_all(frame.as_bytes());
        let _ = err.flush();

        let ev = match event::read() {
            Ok(e) => e,
            Err(_) => break None,
        };
        let key = match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => k,
            Event::Paste(p) => {
                query.push_str(p.trim());
                continue;
            }
            _ => continue,
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let n = list.len();
        match key.code {
            KeyCode::Char('c') if ctrl => break None,
            KeyCode::Esc if !query.is_empty() => query.clear(),
            KeyCode::Esc => break None,
            KeyCode::Enter => break list.get(idx).map(|r| r.id.clone()),
            KeyCode::Up if n > 0 => idx = if idx == 0 { n - 1 } else { idx - 1 },
            KeyCode::Down | KeyCode::Tab if n > 0 => idx = (idx + 1) % n,
            KeyCode::Char('p') if ctrl && n > 0 => idx = if idx == 0 { n - 1 } else { idx - 1 },
            KeyCode::Char('n') if ctrl && n > 0 => idx = (idx + 1) % n,
            KeyCode::PageUp => idx = idx.saturating_sub(10),
            KeyCode::PageDown if n > 0 => idx = (idx + 10).min(n - 1),
            KeyCode::Backspace => {
                query.pop();
            }
            KeyCode::Char('u') | KeyCode::Char('w') if ctrl => query.clear(),
            KeyCode::Char(c) if !ctrl => query.push(c),
            _ => {}
        }
    };

    let mut frame = String::from("\r");
    if rows_drawn > 1 {
        frame.push_str(&format!("\x1b[{}A", rows_drawn - 1));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_keeps_selection_visible() {
        let (len, rows) = (20, 8);
        let mut top = 0;
        for sel in (0..len).chain((0..len).rev()) {
            top = scroll_top(sel, top, len, rows);
            assert!(sel >= top && sel < top + rows, "sel {sel} top {top}");
            assert!(top + rows <= len);
        }
        assert_eq!(scroll_top(19, 0, 20, 8), 12);
        assert_eq!(scroll_top(0, 12, 20, 8), 0);
        assert_eq!(scroll_top(5, 0, 4, 8), 0);
    }
}
