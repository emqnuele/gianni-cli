//! Filesystem tools: read, list, find, grep, write, edit.

use super::{clip, display_path, resolve, Ctx, Output, MAX_OUTPUT};
use crate::session::Checkpoint;
use crate::ui::diff;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_READ_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

fn str_arg<'a>(args: &'a Value, k: &str) -> &'a str {
    args.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|b| *b == 0)
}

pub fn read_file(args: &Value, ctx: &Ctx) -> Output {
    let mut paths: Vec<String> = args
        .get("paths")
        .and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if paths.is_empty() {
        let p = str_arg(args, "path");
        if p.is_empty() {
            return Output::err("missing `path`");
        }
        paths.push(p.to_string());
    }
    let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let limit = args.get("limit").and_then(|v| v.as_u64()).map(|l| l as usize).unwrap_or(MAX_READ_LINES).clamp(1, 10_000);
    let budget = if paths.len() > 1 { MAX_OUTPUT * 2 / paths.len() } else { MAX_OUTPUT * 2 };

    let mut out = String::new();
    let mut total_lines = 0;
    let mut errors = 0;
    let mut redacted = 0;
    for p in &paths {
        let target = resolve(&ctx.cwd, p);
        let shown = display_path(&ctx.cwd, &target);
        if paths.len() > 1 {
            out.push_str(&format!("==> {shown} <==\n"));
        }
        match read_one(&target, offset, limit, budget, &mut redacted) {
            Ok((text, n)) => {
                total_lines += n;
                out.push_str(&text);
            }
            Err(e) => {
                errors += 1;
                out.push_str(&format!("Error: {e}\n"));
            }
        }
        if paths.len() > 1 {
            out.push('\n');
        }
    }
    if errors == paths.len() {
        return Output::err(out.trim_start_matches("Error: ").trim().to_string());
    }
    let summary = if paths.len() > 1 {
        format!("{} file · {}", paths.len(), crate::ui::theme::n_of(total_lines, "riga", "righe"))
    } else {
        crate::ui::theme::n_of(total_lines, "riga", "righe")
    };
    let mut o = Output::ok(out, summary);
    o.redacted = redacted;
    o
}

fn read_one(target: &Path, offset: usize, limit: usize, budget: usize, redacted: &mut usize) -> Result<(String, usize), String> {
    let meta = std::fs::metadata(target).map_err(|e| format!("{}: {e}", target.display()))?;
    if meta.is_dir() {
        let tree = list_tree(target, 1, 200);
        return Ok((format!("(directory)\n{tree}"), tree.lines().count()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("file too large ({} MB); use grep or run_code to inspect it", meta.len() / 1_048_576));
    }
    let bytes = std::fs::read(target).map_err(|e| e.to_string())?;
    if is_binary(&bytes) {
        return Ok((format!("(binary file, {} bytes)\n", bytes.len()), 0));
    }
    let mut text = String::from_utf8_lossy(&bytes);
    if target.file_name().and_then(|n| n.to_str()).is_some_and(crate::privacy::is_env_file) {
        let (clean, n) = crate::privacy::redact_env_file(&text);
        text = clean.into();
        *redacted += n;
    }
    let total = text.lines().count();
    if total == 0 {
        return Ok(("(empty file)\n".into(), 0));
    }
    if offset > total {
        return Err(format!("offset {offset} is past the end of the file ({total} lines)"));
    }
    let mut out = String::new();
    let mut n = 0;
    let width = (offset + limit).min(total).to_string().len().max(4);
    for (i, line) in text.lines().enumerate().skip(offset - 1).take(limit) {
        let line = if line.len() > MAX_LINE_CHARS {
            format!("{}… [line truncated]", &line[..super::floor(line, MAX_LINE_CHARS)])
        } else {
            line.to_string()
        };
        out.push_str(&format!("{:>width$}\t{}\n", i + 1, line));
        n += 1;
        if out.len() > budget {
            out.push_str(&format!("[... output limit reached at line {}; continue with offset={}]\n", i + 1, i + 2));
            return Ok((out, n));
        }
    }
    let end = offset - 1 + n;
    if end < total {
        out.push_str(&format!("[... file has {total} lines; showing {offset}-{end}. Use offset={} to continue]\n", end + 1));
    }
    Ok((out, n))
}

fn human_size(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1}M", n as f64 / 1_048_576.0)
    } else if n >= 1 << 10 {
        format!("{:.1}K", n as f64 / 1024.0)
    } else {
        format!("{n}B")
    }
}

fn list_tree(dir: &Path, depth: usize, max: usize) -> String {
    let mut entries: Vec<(PathBuf, bool, u64)> = ignore::WalkBuilder::new(dir)
        .max_depth(Some(depth))
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter(|e| e.depth() > 0)
        .map(|e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            let size = if is_dir { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
            (e.path().to_path_buf(), is_dir, size)
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let total = entries.len();
    let mut out = String::new();
    for (p, is_dir, size) in entries.iter().take(max) {
        let rel = p.strip_prefix(dir).unwrap_or(p);
        let d = rel.components().count().saturating_sub(1);
        let name = rel.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if *is_dir {
            out.push_str(&format!("{}{name}/\n", "  ".repeat(d)));
        } else {
            out.push_str(&format!("{}{name}  ({})\n", "  ".repeat(d), human_size(*size)));
        }
    }
    if total > max {
        out.push_str(&format!("… {} more entries (increase specificity)\n", total - max));
    }
    if out.is_empty() {
        out.push_str("(empty)\n");
    }
    out
}

pub fn list_dir(args: &Value, ctx: &Ctx) -> Output {
    let p = str_arg(args, "path");
    let target = resolve(&ctx.cwd, if p.is_empty() { "." } else { p });
    if !target.is_dir() {
        return Output::err(format!("not a directory: {}", target.display()));
    }
    let depth = args.get("depth").and_then(|d| d.as_u64()).unwrap_or(2).clamp(1, 6) as usize;
    let tree = list_tree(&target, depth, 400);
    let n = tree.lines().count();
    Output::ok(tree, format!("{n} voci"))
}

pub fn find_files(args: &Value, ctx: &Ctx) -> Output {
    let pattern = str_arg(args, "pattern").trim();
    if pattern.is_empty() {
        return Output::err("missing `pattern`");
    }
    let p = str_arg(args, "path");
    let root = resolve(&ctx.cwd, if p.is_empty() { "." } else { p });
    let pat = if pattern.contains('/') { pattern.trim_start_matches("./").to_string() } else { format!("**/{pattern}") };
    let glob = match globset::GlobBuilder::new(&pat).literal_separator(false).build() {
        Ok(g) => g.compile_matcher(),
        Err(e) => return Output::err(format!("invalid glob: {e}")),
    };
    let mut hits: Vec<(std::time::SystemTime, String)> = Vec::new();
    for e in ignore::WalkBuilder::new(&root).hidden(false).filter_entry(|e| e.file_name() != ".git").build().flatten() {
        let Ok(rel) = e.path().strip_prefix(&root) else { continue };
        if rel.as_os_str().is_empty() || !glob.is_match(rel) {
            continue;
        }
        let m = e.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(std::time::UNIX_EPOCH);
        let mut s = display_path(&ctx.cwd, e.path());
        if e.file_type().is_some_and(|t| t.is_dir()) {
            s.push('/');
        }
        hits.push((m, s));
        if hits.len() > 5000 {
            break;
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let n = hits.len();
    if n == 0 {
        return Output::ok("No files found.", "nessun file");
    }
    let mut out: String = hits.iter().take(300).map(|(_, s)| format!("{s}\n")).collect();
    if n > 300 {
        out.push_str(&format!("… {} more (narrow the pattern)\n", n - 300));
    }
    Output::ok(out, format!("{n} file"))
}

pub fn grep(args: &Value, ctx: &Ctx) -> Output {
    let pattern = str_arg(args, "pattern");
    if pattern.is_empty() {
        return Output::err("missing `pattern`");
    }
    let ignore_case = args.get("ignore_case").and_then(|v| v.as_bool()).unwrap_or(false);
    let re = match regex::RegexBuilder::new(pattern).case_insensitive(ignore_case).size_limit(50 << 20).build() {
        Ok(r) => r,
        Err(e) => return Output::err(format!("invalid regex: {e}")),
    };
    let p = str_arg(args, "path");
    let root = resolve(&ctx.cwd, if p.is_empty() { "." } else { p });
    let context = args.get("context").and_then(|v| v.as_u64()).unwrap_or(0).min(5) as usize;
    let files_only = args.get("files_only").and_then(|v| v.as_bool()).unwrap_or(false);
    let max = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(150).clamp(1, 2000) as usize;
    let glob = str_arg(args, "glob");
    let mut builder = ignore::WalkBuilder::new(&root);
    builder.hidden(false).filter_entry(|e| e.file_name() != ".git");
    if !glob.is_empty() {
        let mut ob = ignore::overrides::OverrideBuilder::new(&root);
        for g in glob.split(',') {
            if let Err(e) = ob.add(g.trim()) {
                return Output::err(format!("invalid glob: {e}"));
            }
        }
        match ob.build() {
            Ok(o) => {
                builder.overrides(o);
            }
            Err(e) => return Output::err(format!("invalid glob: {e}")),
        }
    }

    // per-file results: (path, matches)
    let results: Mutex<Vec<(String, Vec<String>, usize)>> = Mutex::new(Vec::new());
    let count = std::sync::atomic::AtomicUsize::new(0);
    builder.build_parallel().run(|| {
        let re = &re;
        let results = &results;
        let count = &count;
        let cwd = &ctx.cwd;
        Box::new(move |entry| {
            use ignore::WalkState;
            if count.load(std::sync::atomic::Ordering::Relaxed) >= max * 4 {
                return WalkState::Quit;
            }
            let Ok(e) = entry else { return WalkState::Continue };
            if !e.file_type().is_some_and(|t| t.is_file()) {
                return WalkState::Continue;
            }
            if e.metadata().map(|m| m.len() > 4 << 20).unwrap_or(true) {
                return WalkState::Continue;
            }
            let Ok(bytes) = std::fs::read(e.path()) else { return WalkState::Continue };
            if is_binary(&bytes) {
                return WalkState::Continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            if !re.is_match(&text) {
                return WalkState::Continue;
            }
            let lines: Vec<&str> = text.lines().collect();
            let mut out = Vec::new();
            let mut n = 0;
            let mut last_printed: Option<usize> = None;
            for (i, l) in lines.iter().enumerate() {
                if !re.is_match(l) {
                    continue;
                }
                n += 1;
                if files_only {
                    break;
                }
                let from = i.saturating_sub(context);
                let to = (i + context).min(lines.len() - 1);
                if let Some(lp) = last_printed {
                    if from > lp + 1 && context > 0 {
                        out.push("--".to_string());
                    }
                }
                for (j, line) in lines.iter().enumerate().take(to + 1).skip(from) {
                    if last_printed.is_some_and(|lp| j <= lp) {
                        continue;
                    }
                    let sep = if j == i { ':' } else { '-' };
                    let t = if line.len() > 300 { format!("{}…", &line[..super::floor(line, 300)]) } else { line.to_string() };
                    out.push(format!("{}{sep} {}", j + 1, t.trim_end()));
                    last_printed = Some(j);
                }
            }
            count.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
            results.lock().unwrap().push((display_path(cwd, e.path()), out, n));
            WalkState::Continue
        })
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let total: usize = results.iter().map(|r| r.2).sum();
    if total == 0 {
        return Output::ok("No matches.", "nessun risultato");
    }
    let mut out = String::new();
    let mut shown = 0;
    for (path, lines, _) in &results {
        if files_only {
            out.push_str(&format!("{path}\n"));
            continue;
        }
        if shown >= max {
            break;
        }
        for l in lines {
            out.push_str(&format!("{path}:{l}\n"));
            if !l.starts_with("--") && l.split_once(':').is_some_and(|(n, _)| n.chars().all(|c| c.is_ascii_digit())) {
                shown += 1;
            }
            if shown >= max {
                break;
            }
        }
    }
    if total > shown && !files_only {
        out.push_str(&format!("[... {} more matches not shown; refine the pattern or use glob/path]\n", total - shown));
    }
    Output::ok(clip(&out, MAX_OUTPUT), format!("{} in {} file", crate::ui::theme::n_of(total, "risultato", "risultati"), results.len()))
}

// ───────────────────────────── writing ─────────────────────────────

pub struct Edit {
    pub old: String,
    pub new: String,
    pub all: bool,
}

fn parse_edits(args: &Value) -> Result<Vec<Edit>, String> {
    let mut edits = Vec::new();
    if let Some(arr) = args.get("edits").and_then(|e| e.as_array()) {
        for e in arr {
            edits.push(Edit {
                old: e.get("old_string").and_then(|v| v.as_str()).ok_or("each edit needs `old_string`")?.to_string(),
                new: e.get("new_string").and_then(|v| v.as_str()).ok_or("each edit needs `new_string`")?.to_string(),
                all: e.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false),
            });
        }
    } else if let Some(old) = args.get("old_string").and_then(|v| v.as_str()) {
        edits.push(Edit {
            old: old.to_string(),
            new: str_arg(args, "new_string").to_string(),
            all: args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    if edits.is_empty() {
        return Err("no edits given".into());
    }
    Ok(edits)
}

/// Apply edits to content. Handles CRLF files transparently.
pub fn apply_edits(content: &str, edits: &[Edit]) -> Result<String, String> {
    let crlf = content.contains("\r\n");
    let mut text = content.to_string();
    for (i, e) in edits.iter().enumerate() {
        let n = i + 1;
        if e.old.is_empty() {
            if text.is_empty() {
                text = e.new.clone();
                continue;
            }
            return Err(format!("edit {n}: old_string is empty (use write_file to create files)"));
        }
        if e.old == e.new {
            return Err(format!("edit {n}: old_string and new_string are identical"));
        }
        let (old, new) = if crlf && !e.old.contains("\r\n") {
            (e.old.replace('\n', "\r\n"), e.new.replace('\n', "\r\n"))
        } else {
            (e.old.clone(), e.new.clone())
        };
        let count = text.matches(&old).count();
        if count == 0 {
            // help the model: point at the closest line
            let first = e.old.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            let hint = if first.is_empty() {
                String::new()
            } else {
                text.lines()
                    .enumerate()
                    .find(|(_, l)| l.trim() == first)
                    .map(|(i, _)| format!(" The first line of old_string appears at line {} with different surrounding text/indentation; re-read the file.", i + 1))
                    .unwrap_or_else(|| " Re-read the file to get the exact current text.".into())
            };
            return Err(format!("edit {n}: old_string not found in file.{hint}"));
        }
        if count > 1 && !e.all {
            return Err(format!(
                "edit {n}: old_string matches {count} places; add more surrounding context to make it unique, or set replace_all"
            ));
        }
        text = if e.all { text.replace(&old, &new) } else { text.replacen(&old, &new, 1) };
    }
    Ok(text)
}

fn checkpoint(ctx: &Ctx, path: &Path, original: Option<String>) {
    let mut cps = ctx.checkpoints.lock().unwrap();
    let p = path.display().to_string();
    // only the first snapshot per file per turn matters for undo
    if !cps.iter().any(|c| c.turn == ctx.turn && c.path == p) {
        cps.push(Checkpoint { turn: ctx.turn, path: p, original });
    }
}

/// Compute the change a write/edit would make, without applying it.
fn planned(name: &str, args: &Value, cwd: &Path) -> Result<(PathBuf, Option<String>, String), String> {
    let p = str_arg(args, "path");
    if p.is_empty() {
        return Err("missing `path`".into());
    }
    let target = resolve(cwd, p);
    if target.is_dir() {
        return Err(format!("{} is a directory", target.display()));
    }
    let old = match std::fs::read(&target) {
        Ok(b) => {
            if is_binary(&b) {
                return Err("refusing to modify a binary file".into());
            }
            Some(String::from_utf8_lossy(&b).to_string())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let new = if name == "write_file" {
        let c = args.get("content").and_then(|c| c.as_str()).ok_or("missing `content`")?;
        c.to_string()
    } else {
        let Some(old) = old.as_deref() else {
            return Err(format!("{} does not exist (use write_file to create it)", display_path(cwd, &target)));
        };
        apply_edits(old, &parse_edits(args)?)?
    };
    Ok((target, old, new))
}

pub fn preview_change(name: &str, args: &Value, cwd: &Path) -> Result<Vec<String>, String> {
    let (target, old, new) = planned(name, args, cwd)?;
    let shown = display_path(cwd, &target);
    Ok(match old {
        Some(old) => diff::render(&shown, &old, &new, 60),
        None => diff::render_new(&shown, &new, 20),
    })
}

fn commit(name: &str, args: &Value, ctx: &Ctx) -> Output {
    let (target, old, new) = match planned(name, args, &ctx.cwd) {
        Ok(x) => x,
        Err(e) => return Output::err(e),
    };
    let shown = display_path(&ctx.cwd, &target);
    if old.as_deref() == Some(new.as_str()) {
        return Output::ok(format!("{shown} unchanged (content identical)."), "nessuna modifica");
    }
    if let Some(parent) = target.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return Output::err(format!("cannot create {}: {e}", parent.display()));
        }
    }
    // preserve permissions (e.g. executable scripts)
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    let tmp = target.with_file_name(format!(".{}.gianni-tmp", target.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    if let Err(e) = std::fs::write(&tmp, new.as_bytes()) {
        return Output::err(format!("cannot write {shown}: {e}"));
    }
    if let Some(p) = perms {
        let _ = std::fs::set_permissions(&tmp, p);
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        // rename can fail across devices; fall back to a direct write
        if let Err(e2) = std::fs::write(&target, new.as_bytes()) {
            return Output::err(format!("cannot write {shown}: {e} / {e2}"));
        }
    }
    let created = old.is_none();
    checkpoint(ctx, &target, old.clone());
    let (summary, preview) = match &old {
        Some(o) => {
            let st = diff::stats(o, &new);
            (format!("+{} −{}", st.added, st.removed), diff::render(&shown, o, &new, 40))
        }
        None => {
            (format!("nuovo file · {}", crate::ui::theme::n_of(new.lines().count(), "riga", "righe")), diff::render_new(&shown, &new, 8))
        }
    };
    let content = if created {
        format!("Created {shown} ({} lines).", new.lines().count())
    } else {
        let st = diff::stats(old.as_deref().unwrap_or(""), &new);
        format!("Updated {shown} (+{} -{} lines).", st.added, st.removed)
    };
    Output::ok(content, summary).with_preview(preview)
}

pub fn write_file(args: &Value, ctx: &Ctx) -> Output {
    commit("write_file", args, ctx)
}

pub fn edit_file(args: &Value, ctx: &Ctx) -> Output {
    commit("edit_file", args, ctx)
}

/// Restore files changed in the most recent turn that has checkpoints.
pub fn undo_last(cps: &mut Vec<Checkpoint>) -> Vec<(String, &'static str)> {
    let Some(turn) = cps.iter().map(|c| c.turn).max() else { return vec![] };
    let mut restored = Vec::new();
    let (undo, keep): (Vec<Checkpoint>, Vec<Checkpoint>) = cps.drain(..).partition(|c| c.turn == turn);
    *cps = keep;
    for c in undo.into_iter().rev() {
        let res = match &c.original {
            Some(content) => std::fs::write(&c.path, content).map(|_| "ripristinato"),
            None => std::fs::remove_file(&c.path).map(|_| "eliminato"),
        };
        restored.push((c.path.clone(), res.unwrap_or("errore")));
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(old: &str, new: &str) -> Edit {
        Edit { old: old.into(), new: new.into(), all: false }
    }

    #[test]
    fn edits_apply_in_order() {
        let r = apply_edits("a\nb\nc\n", &[e("b", "B"), e("B\nc", "X")]).unwrap();
        assert_eq!(r, "a\nX\n");
    }

    #[test]
    fn edit_rejects_ambiguous_and_missing() {
        assert!(apply_edits("x x", &[e("x", "y")]).unwrap_err().contains("2 places"));
        assert!(apply_edits("abc", &[e("zzz", "y")]).unwrap_err().contains("not found"));
        let all = Edit { old: "x".into(), new: "y".into(), all: true };
        assert_eq!(apply_edits("x x", &[all]).unwrap(), "y y");
    }

    #[test]
    fn edit_handles_crlf() {
        let r = apply_edits("one\r\ntwo\r\n", &[e("one\ntwo", "1\n2")]).unwrap();
        assert_eq!(r, "1\r\n2\r\n");
    }

    #[test]
    fn write_edit_undo_roundtrip() {
        let dir = std::env::temp_dir().join(format!("gianni-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = Ctx { cwd: dir.clone(), turn: 1, checkpoints: Default::default(), todos: Default::default(), live: false };
        let w = write_file(&serde_json::json!({"path": "a.txt", "content": "hello\nworld\n"}), &ctx);
        assert!(w.ok);
        let ed = edit_file(&serde_json::json!({"path": "a.txt", "edits": [{"old_string": "world", "new_string": "gianni"}]}), &ctx);
        assert!(ed.ok, "{}", ed.content);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "hello\ngianni\n");
        let r = read_file(&serde_json::json!({"path": "a.txt"}), &ctx);
        assert!(r.content.contains("   2\tgianni"));
        let g = grep(&serde_json::json!({"pattern": "gian+i"}), &ctx);
        assert!(g.content.contains("a.txt:2: gianni"), "{}", g.content);
        let mut cps = ctx.checkpoints.lock().unwrap().clone();
        undo_last(&mut cps);
        assert!(!dir.join("a.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
