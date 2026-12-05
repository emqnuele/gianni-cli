//! Colored unified diffs with line numbers and syntax highlighting.

use super::highlight::Highlighter;
use super::theme::{self, Style};
use similar::{ChangeTag, TextDiff};

pub struct DiffStats {
    pub added: usize,
    pub removed: usize,
}

pub fn stats(old: &str, new: &str) -> DiffStats {
    let diff = TextDiff::from_lines(old, new);
    let mut s = DiffStats { added: 0, removed: 0 };
    for c in diff.iter_all_changes() {
        match c.tag() {
            ChangeTag::Insert => s.added += 1,
            ChangeTag::Delete => s.removed += 1,
            ChangeTag::Equal => {}
        }
    }
    s
}

/// Render a diff as terminal lines, at most `max_lines` long.
pub fn render(path: &str, old: &str, new: &str, max_lines: usize) -> Vec<String> {
    let diff = TextDiff::from_lines(old, new);
    let width = theme::width().saturating_sub(4);
    let mut hl = Highlighter::for_path(path);
    let max_no = old.lines().count().max(new.lines().count()).max(1);
    let gw = max_no.to_string().len();
    let mut out = Vec::new();
    let mut total = 0usize;

    for (gi, group) in diff.grouped_ops(2).iter().enumerate() {
        if gi > 0 {
            out.push(theme::faint(&format!("{:>gw$}  ⋮", "")));
        }
        for op in group {
            for change in diff.iter_changes(op) {
                total += 1;
                if out.len() >= max_lines {
                    continue;
                }
                let text = change.value().trim_end_matches(['\n', '\r']).replace('\t', "    ");
                let text = theme::truncate(&text, width.saturating_sub(gw + 3));
                let (no, sign, bg, sign_col) = match change.tag() {
                    ChangeTag::Insert => (change.new_index().map(|i| i + 1), "+", Some(theme::pal().add_bg), theme::pal().add_fg),
                    ChangeTag::Delete => (change.old_index().map(|i| i + 1), "-", Some(theme::pal().del_bg), theme::pal().del_fg),
                    ChangeTag::Equal => (change.new_index().map(|i| i + 1), " ", None, theme::pal().faint),
                };
                let no = no.map(|n| n.to_string()).unwrap_or_default();
                let gutter = theme::faint(&format!("{no:>gw$} "));
                let body = if bg.is_some() || hl.is_active() {
                    let painted = hl.line(&text, bg);
                    if bg.is_some() {
                        // pad the background to the full width for a clean block
                        let pad = width.saturating_sub(gw + 3 + theme::visible_width(&text));
                        format!("{painted}{}", Style { bg, ..Default::default() }.paint(&" ".repeat(pad)))
                    } else {
                        Style::new().dim().paint(&theme::strip_ansi(&painted))
                    }
                } else {
                    theme::muted(&text)
                };
                let sign = Style { fg: Some(sign_col), bg, bold: true, ..Default::default() }.paint(sign);
                out.push(format!("{gutter}{sign}{body}"));
            }
        }
    }
    if total > out.len() {
        out.push(theme::faint(&format!(
            "{:>gw$}  … {}",
            "",
            if total - out.len() == 1 { "un'altra riga".to_string() } else { format!("altre {} righe", total - out.len()) }
        )));
    }
    out
}

/// Preview of a brand-new file: first lines highlighted.
pub fn render_new(path: &str, content: &str, max_lines: usize) -> Vec<String> {
    let mut hl = Highlighter::for_path(path);
    let width = theme::width().saturating_sub(8);
    let total = content.lines().count();
    let gw = total.max(1).to_string().len();
    let mut out: Vec<String> = content
        .lines()
        .take(max_lines)
        .enumerate()
        .map(|(i, l)| {
            let l = theme::truncate(&l.replace('\t', "    "), width);
            format!("{} {}", theme::faint(&format!("{:>gw$}", i + 1)), hl.line(&l, None))
        })
        .collect();
    if total > max_lines {
        out.push(theme::faint(&format!(
            "{:>gw$} … {}",
            "",
            if total - max_lines == 1 { "un'altra riga".to_string() } else { format!("altre {} righe", total - max_lines) }
        )));
    }
    out
}
