//! Streaming markdown renderer.
//!
//! Tokens are printed raw as soon as they arrive so the answer feels instant;
//! when a line completes it is erased and re-printed fully styled (inline
//! formatting, headings, lists, quotes, syntax-highlighted code, word-wrapping
//! with hanging indents). Tables are buffered and re-drawn aligned once they
//! end. When stdout is not a terminal the markdown passes through untouched.

use super::highlight::Highlighter;
use super::theme::{self, Style};
use std::io::Write;
use unicode_width::UnicodeWidthChar;

pub type Span = (String, Style);

pub struct MdStream {
    styled: bool,
    line: String,
    raw_width: usize,
    code: Option<(String, Highlighter)>,
    table: Vec<String>,
    table_rows: usize,
    blank_run: usize,
    pub wrote_any: bool,
}

impl Default for MdStream {
    fn default() -> Self {
        Self::new()
    }
}

impl MdStream {
    pub fn new() -> Self {
        MdStream {
            styled: theme::caps().stdout_tty && theme::caps().color,
            line: String::new(),
            raw_width: 0,
            code: None,
            table: Vec::new(),
            table_rows: 0,
            blank_run: 1, // swallow leading blank lines
            wrote_any: false,
        }
    }

    pub fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut out = std::io::stdout().lock();
        if !self.styled {
            if !self.wrote_any {
                let t = text.trim_start_matches('\n');
                if t.is_empty() {
                    return;
                }
                let _ = out.write_all(t.as_bytes());
            } else {
                let _ = out.write_all(text.as_bytes());
            }
            self.wrote_any = true;
            let _ = out.flush();
            return;
        }
        let mut rest = text;
        while let Some(pos) = rest.find('\n') {
            let (piece, tail) = rest.split_at(pos);
            self.line.push_str(piece);
            self.complete_line(&mut out);
            rest = &tail[1..];
        }
        if !rest.is_empty() {
            let shown = rest.replace('\t', "    ");
            self.line.push_str(rest);
            self.raw_width += theme::visible_width(&shown);
            let _ = out.write_all(shown.as_bytes());
            self.wrote_any = true;
        }
        let _ = out.flush();
    }

    /// Flush whatever is buffered. Leaves the cursor at the start of a line.
    pub fn finish(&mut self) {
        let mut out = std::io::stdout().lock();
        if !self.styled {
            if self.wrote_any {
                let _ = out.write_all(b"\n");
            }
            let _ = out.flush();
            self.wrote_any = false;
            return;
        }
        if !self.line.is_empty() || self.raw_width > 0 {
            self.complete_line(&mut out);
        }
        self.flush_table(&mut out);
        self.code = None;
        let _ = out.flush();
    }

    fn erase_partial(&mut self, out: &mut impl Write) {
        if self.raw_width == 0 {
            return;
        }
        let cols = theme::width();
        let up = (self.raw_width.saturating_sub(1)) / cols;
        let mut s = String::from("\r");
        if up > 0 {
            s.push_str(&format!("\x1b[{up}A"));
        }
        s.push_str("\x1b[J");
        let _ = out.write_all(s.as_bytes());
        self.raw_width = 0;
    }

    fn complete_line(&mut self, out: &mut impl Write) {
        self.erase_partial(out);
        let line = std::mem::take(&mut self.line);
        let line = line.trim_end_matches('\r').to_string();

        if self.code.is_none() && line.trim_start().starts_with('|') {
            // tables are drawn once complete (so they can be aligned whatever
            // their height); meanwhile a single live line says one is coming
            self.table.push(line);
            let n = self.table.len().saturating_sub(2).max(1);
            let mut s = String::new();
            if self.table_rows > 0 {
                s.push_str("\x1b[1A\r\x1b[2K");
            }
            s.push_str(&theme::faint(&format!("  ┄ tabella · {} …", theme::n_of(n, "riga", "righe"))));
            s.push('\n');
            let _ = out.write_all(s.as_bytes());
            self.table_rows = 1;
            self.wrote_any = true;
            return;
        }
        if !self.table.is_empty() {
            self.flush_table(out);
        }
        for l in self.render_line(&line) {
            let _ = out.write_all(l.as_bytes());
            let _ = out.write_all(b"\n");
            self.wrote_any = true;
        }
    }

    fn flush_table(&mut self, out: &mut impl Write) {
        if self.table.is_empty() {
            return;
        }
        let rows = std::mem::take(&mut self.table);
        if std::mem::replace(&mut self.table_rows, 0) > 0 {
            let _ = out.write_all(b"\x1b[1A\r\x1b[2K");
        }
        for l in render_table(&rows, theme::width().saturating_sub(1)) {
            let _ = out.write_all(l.as_bytes());
            let _ = out.write_all(b"\n");
        }
        self.blank_run = 0;
    }

    fn render_line(&mut self, line: &str) -> Vec<String> {
        let width = theme::width().saturating_sub(1).min(120);
        let trimmed = line.trim_start();

        if let Some((fence, hl)) = self.code.as_mut() {
            if trimmed.starts_with(fence.as_str()) && trimmed.trim_start_matches(fence.chars().next().unwrap()).trim().is_empty() {
                self.code = None;
                self.blank_run = 0;
                return vec![];
            }
            let shown = line.replace('\t', "    ");
            return vec![format!("  {}", hl.line(&shown, None))];
        }

        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let ch = trimmed.chars().next().unwrap();
            let fence: String = trimmed.chars().take_while(|c| *c == ch).collect();
            let lang = trimmed[fence.len()..].split_whitespace().next().unwrap_or("").to_string();
            self.code = Some((fence, Highlighter::for_lang(&lang)));
            self.blank_run = 0;
            if lang.is_empty() {
                return vec![];
            }
            return vec![Style::new().fg(theme::pal().faint).italic().paint(&format!("  {lang}"))];
        }

        if trimmed.is_empty() {
            self.blank_run += 1;
            if self.blank_run > 1 {
                return vec![];
            }
            return vec![String::new()];
        }
        self.blank_run = 0;

        // headings
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            if level <= 6 && trimmed[level..].starts_with(' ') {
                let text = trimmed[level..].trim().trim_end_matches('#').trim();
                let base = match level {
                    1 => Style::new().bold().fg(theme::pal().accent),
                    2 => Style::new().bold().fg(theme::pal().accent),
                    _ => Style::new().bold().fg(theme::pal().text),
                };
                return wrap_spans(&inline(text, base), width, ("", 0), ("", 0));
            }
        }

        // horizontal rule
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.len() >= 3
            && (compact.chars().all(|c| c == '-') || compact.chars().all(|c| c == '*') || compact.chars().all(|c| c == '_'))
        {
            return vec![theme::faint(&"─".repeat(width.min(72)))];
        }

        // block quote
        if let Some(rest) = trimmed.strip_prefix('>') {
            let text = rest.strip_prefix(' ').unwrap_or(rest);
            let bar = theme::faint("▎ ");
            return wrap_spans(&inline(text, Style::new().italic().fg(theme::pal().muted)), width, (&bar, 2), (&bar, 2));
        }

        // list items
        let indent = line.len() - trimmed.len();
        if let Some((marker, body)) = list_marker(trimmed) {
            let depth = indent / 2;
            let pad = " ".repeat(indent.min(12));
            let (sym, body) = if let Some(b) = body.strip_prefix("[ ] ") {
                (theme::muted("☐"), b)
            } else if let Some(b) = body.strip_prefix("[x] ").or_else(|| body.strip_prefix("[X] ")) {
                (theme::ok("☑"), b)
            } else if marker.ends_with('.') || marker.ends_with(')') {
                (theme::accent(&marker), body)
            } else {
                let b = ["•", "◦", "▪"][depth % 3];
                (theme::accent(b), body)
            };
            let sym_w = theme::visible_width(&sym);
            let first = format!("{pad}{sym} ");
            let cont = " ".repeat(pad.len() + sym_w + 1);
            let w = pad.len() + sym_w + 1;
            return wrap_spans(&inline(body, Style::new()), width, (&first, w), (&cont, w));
        }

        let pad = " ".repeat(indent.min(8));
        wrap_spans(&inline(trimmed, Style::new()), width, (&pad, pad.len()), (&pad, pad.len()))
    }
}

fn list_marker(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    if matches!(first, '-' | '*' | '+') {
        return s[1..].strip_prefix(' ').map(|b| (first.to_string(), b.trim_start()));
    }
    if first.is_ascii_digit() {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() > 3 {
            return None;
        }
        let rest = &s[digits.len()..];
        let punct = rest.chars().next()?;
        if (punct == '.' || punct == ')') && rest[1..].starts_with(' ') {
            return Some((format!("{digits}{punct}"), rest[2..].trim_start()));
        }
    }
    None
}

/// Parse inline markdown into styled spans.
pub fn inline(s: &str, base: Style) -> Vec<Span> {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let mut out: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    let flush = |buf: &mut String, out: &mut Vec<Span>| {
        if !buf.is_empty() {
            out.push((std::mem::take(buf), base));
        }
    };
    while i < n {
        let c = chars[i];
        match c {
            '\\' if i + 1 < n && chars[i + 1].is_ascii_punctuation() => {
                buf.push(chars[i + 1]);
                i += 2;
            }
            '`' => {
                let run = chars[i..].iter().take_while(|c| **c == '`').count();
                let mut j = i + run;
                let mut found = None;
                while j < n {
                    if chars[j] == '`' {
                        let r = chars[j..].iter().take_while(|c| **c == '`').count();
                        if r == run {
                            found = Some(j);
                            break;
                        }
                        j += r;
                    } else {
                        j += 1;
                    }
                }
                if let Some(end) = found {
                    flush(&mut buf, &mut out);
                    let inner: String = chars[i + run..end].iter().collect();
                    let inner = if inner.starts_with(' ') && inner.ends_with(' ') && inner.len() > 2 {
                        inner[1..inner.len() - 1].to_string()
                    } else {
                        inner
                    };
                    let mut st = base;
                    st.fg = Some(theme::pal().code);
                    st.italic = false;
                    out.push((inner, st));
                    i = end + run;
                } else {
                    for _ in 0..run {
                        buf.push('`');
                    }
                    i += run;
                }
            }
            '*' | '_' | '~' => {
                let double = i + 1 < n && chars[i + 1] == c;
                if c == '~' && !double {
                    buf.push(c);
                    i += 1;
                    continue;
                }
                let dl = if double { 2 } else { 1 };
                let prev_alnum = i > 0 && chars[i - 1].is_alphanumeric();
                let next = chars.get(i + dl).copied();
                let opens = next.is_some_and(|ch| !ch.is_whitespace()) && !(c == '_' && prev_alnum);
                let close = if opens { find_closing(&chars, i + dl, c, dl) } else { None };
                if let Some(end) = close {
                    flush(&mut buf, &mut out);
                    let inner: String = chars[i + dl..end].iter().collect();
                    let mut st = base;
                    match (c, dl) {
                        ('~', _) => st.strike = true,
                        (_, 2) => st.bold = true,
                        _ => st.italic = true,
                    }
                    out.extend(inline(&inner, st));
                    i = end + dl;
                } else {
                    for _ in 0..dl {
                        buf.push(c);
                    }
                    i += dl;
                }
            }
            '[' => {
                if let Some((text, url, end)) = parse_link(&chars, i) {
                    flush(&mut buf, &mut out);
                    let mut st = base;
                    st.fg = Some(theme::pal().link);
                    st.underline = true;
                    out.extend(inline(&text, st));
                    if text.trim() != url.trim() && !url.starts_with('#') {
                        let mut ust = base;
                        ust.fg = Some(theme::pal().faint);
                        out.push((format!(" ({url})"), ust));
                    }
                    i = end;
                } else {
                    buf.push(c);
                    i += 1;
                }
            }
            _ => {
                buf.push(c);
                i += 1;
            }
        }
    }
    flush(&mut buf, &mut out);
    out
}

fn find_closing(chars: &[char], from: usize, c: char, dl: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = from + 1;
    while j + dl <= n {
        if chars[j] == '`' {
            // skip code spans
            if let Some(k) = chars[j + 1..].iter().position(|x| *x == '`') {
                j += k + 2;
                continue;
            }
        }
        let matches = chars[j..j + dl].iter().all(|x| *x == c);
        if matches && !chars[j - 1].is_whitespace() {
            let after = chars.get(j + dl).copied();
            let ok_after = match c {
                '_' => !after.is_some_and(|a| a.is_alphanumeric()),
                _ => true,
            };
            // for single delimiters, don't close on a double run
            let not_double = dl == 2 || after != Some(c);
            if ok_after && not_double {
                return Some(j);
            }
        }
        j += 1;
    }
    None
}

fn parse_link(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let close = chars[start + 1..].iter().position(|c| *c == ']')? + start + 1;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = chars[close + 2..].iter().position(|c| *c == ')')? + close + 2;
    let text: String = chars[start + 1..close].iter().collect();
    let url: String = chars[close + 2..end].iter().collect();
    if url.contains(' ') && !url.contains('"') {
        return None;
    }
    Some((text, url, end + 1))
}

/// Word-wrap styled spans. Prefixes are pre-styled strings with known widths.
pub fn wrap_spans(spans: &[Span], width: usize, first: (&str, usize), cont: (&str, usize)) -> Vec<String> {
    struct Word {
        parts: Vec<Span>,
        w: usize,
    }
    let mut words: Vec<Word> = Vec::new();
    let mut cur = Word { parts: vec![], w: 0 };
    let mut space_before: Vec<bool> = Vec::new();
    let mut pending_space = false;
    for (text, st) in spans {
        for ch in text.chars() {
            if ch.is_whitespace() {
                if cur.w > 0 || !cur.parts.is_empty() {
                    words.push(std::mem::replace(&mut cur, Word { parts: vec![], w: 0 }));
                }
                pending_space = true;
                continue;
            }
            if cur.parts.is_empty() {
                space_before.push(pending_space && !words.is_empty());
                pending_space = false;
            }
            match cur.parts.last_mut() {
                Some((t, s)) if s == st => t.push(ch),
                _ => cur.parts.push((ch.to_string(), *st)),
            }
            cur.w += ch.width().unwrap_or(0);
        }
    }
    if !cur.parts.is_empty() {
        words.push(cur);
    }

    let mut lines: Vec<String> = Vec::new();
    let mut line = first.0.to_string();
    let mut avail = width.saturating_sub(first.1).max(10);
    let mut used = 0usize;
    let paint = |parts: &[Span]| -> String { parts.iter().map(|(t, s)| s.paint(t)).collect() };

    for (idx, word) in words.iter().enumerate() {
        let sp = if space_before.get(idx).copied().unwrap_or(false) && used > 0 { 1 } else { 0 };
        if used > 0 && used + sp + word.w > avail {
            lines.push(std::mem::take(&mut line));
            line = cont.0.to_string();
            avail = width.saturating_sub(cont.1).max(10);
            used = 0;
        } else if sp == 1 {
            line.push(' ');
            used += 1;
        }
        if word.w > avail {
            // hard-break very long words (URLs, paths)
            for (t, s) in &word.parts {
                let mut chunk = String::new();
                for ch in t.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if used + cw > avail {
                        line.push_str(&s.paint(&chunk));
                        chunk.clear();
                        lines.push(std::mem::take(&mut line));
                        line = cont.0.to_string();
                        avail = width.saturating_sub(cont.1).max(10);
                        used = 0;
                    }
                    chunk.push(ch);
                    used += cw;
                }
                line.push_str(&s.paint(&chunk));
            }
            continue;
        }
        line.push_str(&paint(&word.parts));
        used += word.w;
    }
    lines.push(line);
    lines
}

/// Word-wrap plain text to `w` columns (hard-breaking words that don't fit).
fn wrap_plain(text: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        loop {
            let cur = lines.last_mut().unwrap();
            let used = theme::visible_width(cur);
            let ww = theme::visible_width(&word);
            let gap = usize::from(used > 0);
            if used + gap + ww <= w {
                if gap == 1 {
                    cur.push(' ');
                }
                cur.push_str(&word);
                break;
            }
            if used > 0 {
                lines.push(String::new());
                continue;
            }
            // a single word longer than the column
            let mut head = String::new();
            let mut hw = 0;
            let mut rest = String::new();
            for ch in word.chars() {
                let cw = ch.width().unwrap_or(0);
                if hw + cw <= w && rest.is_empty() {
                    head.push(ch);
                    hw += cw;
                } else {
                    rest.push(ch);
                }
            }
            cur.push_str(&head);
            if rest.is_empty() {
                break;
            }
            lines.push(String::new());
            word = rest;
        }
    }
    lines
}

fn render_table(rows: &[String], max_width: usize) -> Vec<String> {
    let parse = |r: &str| -> Vec<String> {
        let t = r.trim();
        let t = t.strip_prefix('|').unwrap_or(t);
        let t = t.strip_suffix('|').unwrap_or(t);
        t.split('|').map(|c| c.trim().to_string()).collect()
    };
    let is_sep =
        |cells: &[String]| !cells.is_empty() && cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
    let mut parsed: Vec<Vec<String>> = Vec::new();
    let mut header_rows = 0;
    for r in rows {
        let cells = parse(r);
        if is_sep(&cells) {
            header_rows = parsed.len();
            continue;
        }
        parsed.push(cells);
    }
    let ncols = parsed.iter().map(|r| r.len()).max().unwrap_or(0);
    if ncols == 0 {
        return rows.to_vec();
    }
    let rendered: Vec<Vec<String>> = parsed
        .iter()
        .enumerate()
        .map(|(ri, r)| {
            (0..ncols)
                .map(|ci| {
                    let text = r.get(ci).map(|s| s.as_str()).unwrap_or("");
                    let base = if ri < header_rows { Style::new().bold() } else { Style::new() };
                    inline(text, base).iter().map(|(t, s)| s.paint(t)).collect::<String>()
                })
                .collect()
        })
        .collect();
    let mut widths: Vec<usize> =
        (0..ncols).map(|ci| rendered.iter().map(|r| theme::visible_width(&r[ci])).max().unwrap_or(0).max(1)).collect();
    let overhead = ncols * 3 + 1;
    let fits = widths.iter().sum::<usize>() + overhead <= max_width;
    if !fits {
        let budget = max_width.saturating_sub(overhead).max(ncols * 4);
        while widths.iter().sum::<usize>() > budget {
            let (imax, _) = widths.iter().enumerate().max_by_key(|(_, w)| **w).unwrap();
            if widths[imax] <= 4 {
                break;
            }
            widths[imax] -= 1;
        }
    }
    let border = |l: &str, m: &str, r: &str| -> String {
        let segs: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
        theme::faint(&format!("{l}{}{r}", segs.join(m)))
    };
    let mut out = vec![border("┌", "┬", "┐")];
    let bar = theme::faint("│");
    for (ri, r) in rendered.iter().enumerate() {
        // cells wider than their column wrap onto extra lines
        let cells: Vec<Vec<String>> = r
            .iter()
            .enumerate()
            .map(|(ci, cell)| {
                if theme::visible_width(cell) <= widths[ci] {
                    vec![cell.clone()]
                } else {
                    wrap_plain(&theme::strip_ansi(cell), widths[ci])
                }
            })
            .collect();
        let height = cells.iter().map(|c| c.len()).max().unwrap_or(1);
        for k in 0..height {
            let mut line = bar.clone();
            for (ci, c) in cells.iter().enumerate() {
                let cell = c.get(k).cloned().unwrap_or_default();
                let pad = widths[ci].saturating_sub(theme::visible_width(&cell));
                line.push_str(&format!(" {}{} {}", cell, " ".repeat(pad), bar));
            }
            out.push(line);
        }
        if header_rows > 0 && ri + 1 == header_rows {
            out.push(border("├", "┼", "┤"));
        }
    }
    out.push(border("└", "┴", "┘"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(spans: &[Span]) -> Vec<(String, bool, bool)> {
        spans.iter().map(|(t, s)| (t.clone(), s.bold, s.italic)).collect()
    }

    #[test]
    fn inline_bold_italic_code() {
        let s = inline("a **b** *c* `d` e", Style::new());
        let t = texts(&s);
        assert!(t.contains(&("b".into(), true, false)));
        assert!(t.contains(&("c".into(), false, true)));
        assert!(s.iter().any(|(t, st)| t == "d" && st.fg == Some(theme::pal().code)));
    }

    #[test]
    fn snake_case_is_not_italic() {
        let s = inline("use my_var_name here", Style::new());
        assert!(s.iter().all(|(_, st)| !st.italic));
    }

    #[test]
    fn unclosed_star_is_literal() {
        let s = inline("2 * 3 = 6", Style::new());
        let joined: String = s.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "2 * 3 = 6");
    }

    #[test]
    fn links() {
        let s = inline("see [docs](https://x.y)", Style::new());
        let joined: String = s.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "see docs (https://x.y)");
    }

    #[test]
    fn wraps_with_hanging_indent() {
        let spans = vec![("one two three four five six".to_string(), Style::new())];
        let lines = wrap_spans(&spans, 14, ("- ", 2), ("  ", 2));
        assert_eq!(lines, vec!["- one two", "  three four", "  five six"]);
    }

    #[test]
    fn list_markers() {
        assert_eq!(list_marker("- item").unwrap().1, "item");
        assert_eq!(list_marker("12. item").unwrap().0, "12.");
        assert!(list_marker("-item").is_none());
        assert!(list_marker("2025. was a year").is_none());
    }

    #[test]
    fn long_cells_wrap_instead_of_vanishing() {
        let rows = vec![
            "| progetto | note |".to_string(),
            "|---|---|".to_string(),
            "| omni-streaming-base | una descrizione molto lunga che non entra nella colonna e deve andare a capo |".to_string(),
        ];
        let out = render_table(&rows, 50);
        let plain: Vec<String> = out.iter().map(|l| theme::strip_ansi(l)).collect();
        assert!(plain.iter().all(|l| theme::visible_width(l) <= 50), "{plain:#?}");
        let body = plain.join("\n");
        assert!(body.contains("deve") && body.contains("andare a capo"), "{body}");
        assert_eq!(wrap_plain("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn table_render() {
        let rows = vec!["| a | bb |".to_string(), "|---|---|".to_string(), "| ccc | d |".to_string()];
        let out = render_table(&rows, 80);
        assert_eq!(out.len(), 5);
        let plain: Vec<String> = out.iter().map(|l| theme::strip_ansi(l)).collect();
        assert_eq!(plain[1], "│ a   │ bb │");
    }
}
