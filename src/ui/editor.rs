//! The interactive prompt: a multi-line input box with history, slash-command
//! menu, `@file` completion, paste support and readline-style shortcuts.

use super::select::RawGuard;
use super::theme::{self, Style};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

pub struct SlashCmd {
    pub name: &'static str,
    pub args: &'static str,
    pub desc: &'static str,
}

pub enum Input {
    Submit(String),
    Exit,
}

pub struct Editor {
    history: Vec<String>,
    hist_file: PathBuf,
    commands: &'static [SlashCmd],
    files: Option<Vec<String>>,
    cwd: PathBuf,
}

struct MenuItem {
    value: String,
    label: String,
    desc: String,
}

struct St {
    buf: Vec<char>,
    cur: usize,
    hist_idx: Option<usize>,
    draft: Vec<char>,
    menu_sel: usize,
    /// First visible row of the menu (it scrolls when longer than the screen).
    menu_top: usize,
    menu_hidden: bool,
    rows_above: usize,
    last_ctrl_c: Option<Instant>,
    last_esc: Option<Instant>,
    notice: Option<String>,
}

const MAX_HISTORY: usize = 1000;

impl Editor {
    pub fn new(hist_file: PathBuf, commands: &'static [SlashCmd], cwd: PathBuf) -> Self {
        let history = std::fs::read_to_string(&hist_file)
            .map(|s| s.lines().filter_map(|l| serde_json::from_str::<String>(l).ok()).collect())
            .unwrap_or_default();
        Editor { history, hist_file, commands, files: None, cwd }
    }

    fn remember(&mut self, entry: &str) {
        if entry.trim().is_empty() || self.history.last().is_some_and(|l| l == entry) {
            return;
        }
        self.history.push(entry.to_string());
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(..excess);
            let body: String = self.history.iter().map(|h| serde_json::to_string(h).unwrap() + "\n").collect();
            let _ = std::fs::write(&self.hist_file, body);
        } else if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.hist_file) {
            let _ = writeln!(f, "{}", serde_json::to_string(entry).unwrap());
        }
    }

    /// Read one message. `status` is the pre-styled line under the box;
    /// `on_cycle` is called on shift+tab and returns the new status line.
    pub fn read(&mut self, status: &mut String, on_cycle: &mut dyn FnMut() -> String) -> Input {
        let Ok(_raw) = RawGuard::new() else {
            return self.read_plain();
        };
        let mut err = std::io::stderr();
        let _ = crossterm::execute!(err, crossterm::event::EnableBracketedPaste);
        let mut st = St {
            buf: vec![],
            cur: 0,
            hist_idx: None,
            draft: vec![],
            menu_sel: 0,
            menu_top: 0,
            menu_hidden: false,
            rows_above: 0,
            last_ctrl_c: None,
            last_esc: None,
            notice: None,
        };

        let result = loop {
            let menu = self.menu(&st);
            if st.menu_sel >= menu.len() {
                st.menu_sel = menu.len().saturating_sub(1);
            }
            self.draw(&mut st, status, &menu);

            let ev = match event::read() {
                Ok(e) => e,
                Err(_) => break Input::Exit,
            };
            let key = match ev {
                Event::Paste(p) => {
                    let p = p.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
                    insert(&mut st, &p);
                    continue;
                }
                Event::Resize(..) => continue,
                Event::Key(k) if k.kind != KeyEventKind::Release => k,
                _ => continue,
            };
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let alt = key.modifiers.contains(KeyModifiers::ALT);
            if !(ctrl && key.code == KeyCode::Char('c')) {
                st.last_ctrl_c = None;
                if st.notice.as_deref().is_some_and(|n| n.contains("ctrl+c")) {
                    st.notice = None;
                }
            }
            match key.code {
                KeyCode::Char('c') if ctrl => {
                    if !st.buf.is_empty() {
                        st.buf.clear();
                        st.cur = 0;
                    } else if st.last_ctrl_c.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                        break Input::Exit;
                    } else {
                        st.last_ctrl_c = Some(Instant::now());
                        st.notice = Some("premi di nuovo ctrl+c per uscire".into());
                    }
                }
                KeyCode::Char('d') if ctrl => {
                    if st.buf.is_empty() {
                        break Input::Exit;
                    }
                    if st.cur < st.buf.len() {
                        st.buf.remove(st.cur);
                    }
                }
                KeyCode::Char('l') if ctrl => {
                    let _ = err.write_all(b"\x1b[2J\x1b[H");
                    st.rows_above = 0;
                }
                KeyCode::Enter if alt => insert(&mut st, "\n"),
                KeyCode::Char('j') if ctrl => insert(&mut st, "\n"),
                KeyCode::Enter => {
                    if !menu.is_empty() && !st.menu_hidden {
                        let item = &menu[st.menu_sel];
                        if st.buf.first() == Some(&'/') {
                            let typed: String = st.buf.iter().collect();
                            let cmd = self.commands.iter().find(|c| c.name == item.value);
                            if typed != item.value && cmd.is_some_and(|c| !c.args.is_empty()) {
                                st.buf = format!("{} ", item.value).chars().collect();
                                st.cur = st.buf.len();
                                continue;
                            }
                            st.buf = item.value.chars().collect();
                        } else {
                            accept_completion(&mut st, &item.value);
                            continue;
                        }
                    } else if st.cur > 0 && st.buf.get(st.cur - 1) == Some(&'\\') {
                        st.buf[st.cur - 1] = '\n';
                        continue;
                    }
                    let text: String = st.buf.iter().collect();
                    if text.trim().is_empty() {
                        continue;
                    }
                    break Input::Submit(text);
                }
                KeyCode::Tab => {
                    if let Some(item) = menu.get(st.menu_sel) {
                        if st.buf.first() == Some(&'/') {
                            st.buf = format!("{} ", item.value).chars().collect();
                            st.cur = st.buf.len();
                        } else {
                            accept_completion(&mut st, &item.value);
                        }
                    }
                }
                KeyCode::BackTab => {
                    *status = on_cycle();
                }
                KeyCode::Esc => {
                    if !menu.is_empty() && !st.menu_hidden {
                        st.menu_hidden = true;
                    } else if st.last_esc.is_some_and(|t| t.elapsed() < Duration::from_millis(800)) {
                        st.buf.clear();
                        st.cur = 0;
                    } else {
                        st.last_esc = Some(Instant::now());
                    }
                }
                KeyCode::Up => {
                    if !menu.is_empty() && !st.menu_hidden {
                        st.menu_sel = if st.menu_sel == 0 { menu.len() - 1 } else { st.menu_sel - 1 };
                    } else if !move_vertical(&mut st, -1) {
                        self.history_step(&mut st, -1);
                    }
                }
                KeyCode::Down => {
                    if !menu.is_empty() && !st.menu_hidden {
                        st.menu_sel = (st.menu_sel + 1) % menu.len();
                    } else if !move_vertical(&mut st, 1) {
                        self.history_step(&mut st, 1);
                    }
                }
                KeyCode::PageUp if !menu.is_empty() && !st.menu_hidden => st.menu_sel = st.menu_sel.saturating_sub(menu_rows(menu.len())),
                KeyCode::PageDown if !menu.is_empty() && !st.menu_hidden => {
                    st.menu_sel = (st.menu_sel + menu_rows(menu.len())).min(menu.len() - 1)
                }
                KeyCode::Left if ctrl || alt => st.cur = word_left(&st.buf, st.cur),
                KeyCode::Right if ctrl || alt => st.cur = word_right(&st.buf, st.cur),
                KeyCode::Char('b') if alt => st.cur = word_left(&st.buf, st.cur),
                KeyCode::Char('f') if alt => st.cur = word_right(&st.buf, st.cur),
                KeyCode::Left => st.cur = st.cur.saturating_sub(1),
                KeyCode::Right => st.cur = (st.cur + 1).min(st.buf.len()),
                KeyCode::Home => st.cur = line_start(&st.buf, st.cur),
                KeyCode::End => st.cur = line_end(&st.buf, st.cur),
                KeyCode::Char('a') if ctrl => st.cur = line_start(&st.buf, st.cur),
                KeyCode::Char('e') if ctrl => st.cur = line_end(&st.buf, st.cur),
                KeyCode::Char('u') if ctrl => {
                    let s = line_start(&st.buf, st.cur);
                    st.buf.drain(s..st.cur);
                    st.cur = s;
                }
                KeyCode::Char('k') if ctrl => {
                    let e = line_end(&st.buf, st.cur);
                    st.buf.drain(st.cur..e);
                }
                KeyCode::Char('w') if ctrl => delete_word(&mut st),
                KeyCode::Backspace if alt || ctrl => delete_word(&mut st),
                KeyCode::Backspace => {
                    if st.cur > 0 {
                        st.cur -= 1;
                        st.buf.remove(st.cur);
                        st.menu_hidden = false;
                    }
                }
                KeyCode::Delete => {
                    if st.cur < st.buf.len() {
                        st.buf.remove(st.cur);
                    }
                }
                KeyCode::Char(c) if !ctrl => {
                    let mut tmp = [0u8; 4];
                    insert(&mut st, c.encode_utf8(&mut tmp));
                    st.menu_hidden = false;
                    st.menu_sel = 0;
                    st.menu_top = 0;
                }
                _ => {}
            }
        };

        // collapse the widget into a compact echo of the message
        let mut frame = String::from("\r");
        if st.rows_above > 0 {
            frame.push_str(&format!("\x1b[{}A", st.rows_above));
        }
        frame.push_str("\x1b[J");
        let _ = err.write_all(frame.as_bytes());
        let _ = crossterm::execute!(err, crossterm::event::DisableBracketedPaste);
        if let Input::Submit(text) = &result {
            let _ = err.write_all(echo(text).replace('\n', "\r\n").as_bytes());
            self.remember(text);
        }
        let _ = err.flush();
        result
    }

    fn read_plain(&mut self) -> Input {
        let mut line = String::new();
        eprint!("{} ", theme::accent("›"));
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => Input::Exit,
            Ok(_) => Input::Submit(line.trim_end().to_string()),
        }
    }

    fn history_step(&mut self, st: &mut St, dir: i32) {
        if self.history.is_empty() {
            return;
        }
        let next = match (st.hist_idx, dir) {
            (None, -1) => {
                st.draft = st.buf.clone();
                Some(self.history.len() - 1)
            }
            (None, _) => return,
            (Some(0), -1) => Some(0),
            (Some(i), -1) => Some(i - 1),
            (Some(i), _) if i + 1 >= self.history.len() => None,
            (Some(i), _) => Some(i + 1),
        };
        st.hist_idx = next;
        st.buf = match next {
            Some(i) => self.history[i].chars().collect(),
            None => std::mem::take(&mut st.draft),
        };
        st.cur = st.buf.len();
    }

    fn menu(&mut self, st: &St) -> Vec<MenuItem> {
        if st.menu_hidden {
            return vec![];
        }
        if st.buf.first() == Some(&'/') && !st.buf.iter().any(|c| c.is_whitespace()) {
            let typed: String = st.buf.iter().collect::<String>().to_lowercase();
            let q = typed.trim_start_matches('/');
            // prefix matches first, then anywhere in the name, then in the description
            let score = |c: &SlashCmd| {
                if c.name.starts_with(&typed) {
                    Some(0)
                } else if q.len() >= 2 && c.name.contains(q) {
                    Some(1)
                } else if q.len() >= 3 && c.desc.to_lowercase().contains(q) {
                    Some(2)
                } else {
                    None
                }
            };
            let mut hits: Vec<(usize, &SlashCmd)> = self.commands.iter().filter_map(|c| score(c).map(|s| (s, c))).collect();
            hits.sort_by_key(|(s, _)| *s);
            return hits
                .into_iter()
                .map(|(_, c)| c)
                .map(|c| MenuItem {
                    value: c.name.to_string(),
                    label: if c.args.is_empty() { c.name.to_string() } else { format!("{} {}", c.name, c.args) },
                    desc: c.desc.to_string(),
                })
                .collect();
        }
        if let Some(q) = current_mention(st) {
            if self.files.is_none() {
                self.files = Some(list_files(&self.cwd, 20_000));
            }
            let files = self.files.as_ref().unwrap();
            let mut scored: Vec<(usize, &String)> = files.iter().filter_map(|f| fuzzy(&q, f).map(|s| (s, f))).collect();
            scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.len().cmp(&b.1.len())));
            return scored
                .into_iter()
                .take(50)
                .map(|(_, f)| MenuItem { value: f.clone(), label: f.clone(), desc: String::new() })
                .collect();
        }
        vec![]
    }

    fn draw(&self, st: &mut St, status: &str, menu: &[MenuItem]) {
        let width = theme::width();
        let height = theme::height();
        let cw = width.saturating_sub(3).max(10);
        let (lines, (crow, ccol)) = layout(&st.buf, st.cur, cw);
        // the whole widget must fit on screen, or the cursor-up redraw tears:
        // rule + input + rule + status + menu ≤ height - 1
        let menu_rows = menu_rows(menu.len()).min(height.saturating_sub(6)).max(menu.len().min(2));
        let max_rows = height.saturating_sub(5 + menu_rows).max(1);
        let start = if lines.len() > max_rows { crow.saturating_sub(max_rows - 1).min(lines.len() - max_rows) } else { 0 };
        let end = (start + max_rows).min(lines.len());

        let mut out: Vec<String> = Vec::new();
        let rule = theme::faint(&"─".repeat(width));
        out.push(super::brand::rule(width));
        let prompt = Style::new().fg(theme::pal().accent).bold().paint("❯");
        if st.buf.is_empty() {
            out.push(format!("{prompt} {}", theme::faint(&theme::truncate("Chiedimi qualcosa…  / comandi · @ file · ! shell", cw))));
        } else {
            for (i, l) in lines[start..end].iter().enumerate() {
                let text: String = l.iter().collect();
                let lead = if i + start == 0 { format!("{prompt} ") } else { "  ".into() };
                out.push(format!("{lead}{}", highlight_input(&text)));
            }
        }
        out.push(rule);
        let status_line = match &st.notice {
            Some(n) => format!("  {}", theme::warn(n)),
            None => status.to_string(),
        };
        out.push(status_line);

        st.menu_top = super::select::scroll_top(st.menu_sel, st.menu_top, menu.len(), menu_rows);
        let scrolls = menu.len() > menu_rows;
        // label column sized to the longest label, so descriptions sit close
        let label_w = menu.iter().map(|m| theme::visible_width(&m.label)).max().unwrap_or(0).min(width / 2).max(8);
        let desc_w = width.saturating_sub(label_w + 8 + if scrolls { 2 } else { 0 });
        for (i, item) in menu.iter().enumerate().skip(st.menu_top).take(menu_rows) {
            let sel = i == st.menu_sel;
            let label = theme::truncate(&item.label, label_w);
            let pad = label_w + 2 - theme::visible_width(&label);
            let label = if sel { Style::new().fg(theme::pal().accent).bold().paint(&label) } else { theme::muted(&label) };
            let desc = theme::truncate(&item.desc, desc_w);
            let desc_pad = desc_w.saturating_sub(theme::visible_width(&desc));
            let desc = if sel { Style::new().fg(theme::pal().text).paint(&desc) } else { theme::faint(&desc) };
            let marker = if sel { theme::accent("❯ ") } else { "  ".into() };
            let bar = super::select::scrollbar(i, st.menu_top, menu.len(), menu_rows);
            let tail = if bar.is_empty() { String::new() } else { format!("{} {bar}", " ".repeat(desc_pad)) };
            out.push(format!("  {marker}{label}{}{desc}{tail}", " ".repeat(pad)));
        }
        let mut frame = String::from("\x1b[?25l\r");
        if st.rows_above > 0 {
            frame.push_str(&format!("\x1b[{}A", st.rows_above));
        }
        frame.push_str("\x1b[J");
        frame.push_str(&out.join("\r\n"));
        // position the cursor inside the box
        let cursor_line = 1 + if st.buf.is_empty() { 0 } else { crow - start };
        let up = out.len() - 1 - cursor_line;
        if up > 0 {
            frame.push_str(&format!("\x1b[{up}A"));
        }
        let col = 2 + if st.buf.is_empty() { 0 } else { ccol };
        frame.push('\r');
        if col > 0 {
            frame.push_str(&format!("\x1b[{col}C"));
        }
        frame.push_str("\x1b[?25h");
        st.rows_above = cursor_line;
        let mut err = std::io::stderr();
        let _ = err.write_all(frame.as_bytes());
        let _ = err.flush();
    }
}

/// Rows the completion menu may use (before fitting it to the terminal).
fn menu_rows(len: usize) -> usize {
    len.min(10)
}

/// Styled echo of a submitted message, as it stays in the scrollback.
pub fn echo(text: &str) -> String {
    let width = theme::width();
    let bg = theme::pal().user_bg;
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        let lead = if i == 0 { "❯ " } else { "  " };
        let body = theme::truncate(line, width.saturating_sub(3));
        let pad = width.saturating_sub(2 + theme::visible_width(&body) + 1);
        let st = Style::new().bg(bg).fg(theme::pal().text);
        if theme::caps().color {
            out.push_str(&format!(
                "{}{}{}\n",
                Style::new().bg(bg).fg(theme::pal().accent).bold().paint(lead),
                st.paint(&body),
                st.paint(&" ".repeat(pad))
            ));
        } else {
            out.push_str(&format!("{lead}{body}\n"));
        }
    }
    out
}

fn highlight_input(text: &str) -> String {
    if !theme::caps().color {
        return text.to_string();
    }
    let mut out = String::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if word.starts_with('@') && word.len() > 1 {
            out.push_str(&theme::paint(theme::pal().accent2, word));
        } else if i == 0 && word.starts_with('/') {
            out.push_str(&theme::accent(word));
        } else {
            out.push_str(word);
        }
    }
    out
}

fn insert(st: &mut St, s: &str) {
    for c in s.chars() {
        st.buf.insert(st.cur, c);
        st.cur += 1;
    }
    st.hist_idx = None;
}

fn delete_word(st: &mut St) {
    let s = word_left(&st.buf, st.cur);
    st.buf.drain(s..st.cur);
    st.cur = s;
}

fn word_left(buf: &[char], mut i: usize) -> usize {
    while i > 0 && buf[i - 1].is_whitespace() {
        i -= 1;
    }
    while i > 0 && !buf[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn word_right(buf: &[char], mut i: usize) -> usize {
    while i < buf.len() && buf[i].is_whitespace() {
        i += 1;
    }
    while i < buf.len() && !buf[i].is_whitespace() {
        i += 1;
    }
    i
}

fn line_start(buf: &[char], mut i: usize) -> usize {
    while i > 0 && buf[i - 1] != '\n' {
        i -= 1;
    }
    i
}

fn line_end(buf: &[char], mut i: usize) -> usize {
    while i < buf.len() && buf[i] != '\n' {
        i += 1;
    }
    i
}

/// Move the cursor one visual row; returns false at the edges.
fn move_vertical(st: &mut St, dir: i32) -> bool {
    let cw = theme::width().saturating_sub(3).max(10);
    let (lines, (row, col)) = layout(&st.buf, st.cur, cw);
    let target = row as i32 + dir;
    if target < 0 || target as usize >= lines.len() {
        return false;
    }
    // walk the buffer to find the index at (target, col)
    let target = target as usize;
    let mut r = 0;
    let mut c = 0;
    for i in 0..=st.buf.len() {
        if r == target && (c >= col || i == st.buf.len() || st.buf[i] == '\n') {
            st.cur = i;
            return true;
        }
        if r > target {
            st.cur = i.saturating_sub(1);
            return true;
        }
        if i == st.buf.len() {
            break;
        }
        let ch = st.buf[i];
        if ch == '\n' {
            r += 1;
            c = 0;
            continue;
        }
        let w = ch.width().unwrap_or(0);
        if c + w > cw {
            r += 1;
            c = 0;
            if r == target && c >= col {
                st.cur = i;
                return true;
            }
        }
        c += w;
    }
    st.cur = st.buf.len();
    true
}

/// Soft-wrap the buffer into visual lines and locate the cursor.
fn layout(buf: &[char], cur: usize, cw: usize) -> (Vec<Vec<char>>, (usize, usize)) {
    let mut lines: Vec<Vec<char>> = vec![vec![]];
    let mut w = 0;
    let mut pos = (0, 0);
    for (i, &ch) in buf.iter().enumerate() {
        if i == cur {
            pos = (lines.len() - 1, w);
        }
        if ch == '\n' {
            lines.push(vec![]);
            w = 0;
            continue;
        }
        let cw_ch = ch.width().unwrap_or(0);
        if w + cw_ch > cw {
            lines.push(vec![]);
            w = 0;
            if i == cur {
                pos = (lines.len() - 1, 0);
            }
        }
        lines.last_mut().unwrap().push(ch);
        w += cw_ch;
    }
    if cur >= buf.len() {
        if w >= cw {
            lines.push(vec![]);
            pos = (lines.len() - 1, 0);
        } else {
            pos = (lines.len() - 1, w);
        }
    }
    (lines, pos)
}

fn current_mention(st: &St) -> Option<String> {
    let start = word_left_strict(&st.buf, st.cur);
    if st.buf.get(start) != Some(&'@') {
        return None;
    }
    Some(st.buf[start + 1..st.cur].iter().collect())
}

fn word_left_strict(buf: &[char], mut i: usize) -> usize {
    while i > 0 && !buf[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn accept_completion(st: &mut St, value: &str) {
    let start = word_left_strict(&st.buf, st.cur);
    let end = word_right(&st.buf, st.cur);
    let repl: Vec<char> = format!("@{value} ").chars().collect();
    st.buf.splice(start..end, repl.iter().copied());
    st.cur = start + repl.len();
    st.menu_hidden = true;
}

fn fuzzy(q: &str, path: &str) -> Option<usize> {
    if q.is_empty() {
        return Some(path.matches('/').count() * 10);
    }
    let ql = q.to_lowercase();
    let pl = path.to_lowercase();
    let base = pl.rsplit('/').next().unwrap_or(&pl);
    if base.starts_with(&ql) {
        return Some(0);
    }
    if base.contains(&ql) {
        return Some(1);
    }
    if pl.contains(&ql) {
        return Some(2);
    }
    let mut it = pl.chars();
    if ql.chars().all(|c| it.any(|p| p == c)) {
        return Some(3);
    }
    None
}

pub fn list_files(root: &Path, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let walker = ignore::WalkBuilder::new(root).hidden(true).max_depth(Some(12)).build();
    for entry in walker.flatten() {
        if out.len() >= max {
            break;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else { continue };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let mut s = rel.to_string_lossy().replace('\\', "/");
        if entry.file_type().is_some_and(|t| t.is_dir()) {
            s.push('/');
        }
        out.push(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_wraps_and_tracks_cursor() {
        let buf: Vec<char> = "abcdef\ngh".chars().collect();
        let (lines, pos) = layout(&buf, 9, 4);
        assert_eq!(lines.len(), 3);
        assert_eq!(pos, (2, 2));
        let (_, pos) = layout(&buf, 4, 4);
        assert_eq!(pos, (1, 0));
    }

    #[test]
    fn fuzzy_ranks_basename_prefix_first() {
        assert_eq!(fuzzy("main", "src/main.rs"), Some(0));
        assert_eq!(fuzzy("smr", "src/main.rs"), Some(3));
        assert_eq!(fuzzy("zzz", "src/main.rs"), None);
    }

    #[test]
    fn word_motion() {
        let b: Vec<char> = "hello big world".chars().collect();
        assert_eq!(word_left(&b, 15), 10);
        assert_eq!(word_right(&b, 0), 5);
    }
}
