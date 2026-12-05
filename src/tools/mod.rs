//! Tools the model can call.

pub mod fs;
pub mod shell;
pub mod web;

use crate::permissions::Kind;
use crate::session::{Checkpoint, Todo};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Max characters of a single tool result sent to the model.
pub const MAX_OUTPUT: usize = 40_000;

#[derive(Clone)]
pub struct Ctx {
    pub cwd: PathBuf,
    pub turn: usize,
    pub checkpoints: Arc<Mutex<Vec<Checkpoint>>>,
    pub todos: Arc<Mutex<Vec<Todo>>>,
    /// Show live command output in the spinner.
    pub live: bool,
}

pub struct Output {
    pub ok: bool,
    /// What the model sees.
    pub content: String,
    /// One-line summary for the UI.
    pub summary: String,
    /// Optional preview lines (diff, command tail, todo list...).
    pub preview: Vec<String>,
    /// Secrets already hidden by the tool itself (e.g. `.env` values).
    pub redacted: usize,
}

impl Output {
    pub fn ok(content: impl Into<String>, summary: impl Into<String>) -> Self {
        Output { ok: true, content: content.into(), summary: summary.into(), preview: vec![], redacted: 0 }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        let m: String = msg.into();
        Output {
            ok: false,
            summary: crate::ui::theme::truncate(m.lines().next().unwrap_or(""), 120),
            content: format!("Error: {m}"),
            preview: vec![],
            redacted: 0,
        }
    }
    pub fn with_preview(mut self, p: Vec<String>) -> Self {
        self.preview = p;
        self
    }
}

pub fn resolve(cwd: &Path, p: &str) -> PathBuf {
    let p = p.trim();
    let expanded = if p == "~" {
        dirs::home_dir().unwrap_or_default()
    } else if let Some(rest) = p.strip_prefix("~/") {
        dirs::home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(p)
    };
    let joined = if expanded.is_absolute() { expanded } else { cwd.join(expanded) };
    normalize(&joined)
}

fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Path as shown to the user/model: relative to cwd when inside it.
pub fn display_path(cwd: &Path, p: &Path) -> String {
    match p.strip_prefix(cwd) {
        Ok(r) if r.as_os_str().is_empty() => ".".to_string(),
        Ok(r) => r.display().to_string(),
        _ => crate::ui::theme::tilde(p),
    }
}

/// Keep the head and tail of long output.
pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let head = floor(s, max * 2 / 5);
    let tail_start = ceil(s, s.len() - max * 3 / 5);
    let omitted = s[head..tail_start].lines().count();
    format!("{}\n\n[... {omitted} lines omitted ...]\n\n{}", &s[..head], &s[tail_start..])
}

fn floor(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil(s: &str, mut i: usize) -> usize {
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub fn kind(name: &str) -> Kind {
    match name {
        "read_file" | "list_dir" | "find_files" | "grep" => Kind::Read,
        "write_file" | "edit_file" => Kind::Write,
        "run_command" | "run_code" => Kind::Exec,
        "fetch_url" | "web_search" => Kind::Network,
        _ => Kind::Meta,
    }
}

/// Human title + detail for the tool card.
pub fn describe(name: &str, args: &Value, cwd: &Path) -> (String, String) {
    let s = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let path = |k: &str| {
        let p = s(k);
        if p.is_empty() {
            ".".to_string()
        } else {
            display_path(cwd, &resolve(cwd, &p))
        }
    };
    match name {
        "read_file" => {
            let paths = args
                .get("paths")
                .and_then(|p| p.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| display_path(cwd, &resolve(cwd, x))).collect::<Vec<_>>().join(", "));
            let range = match (args.get("offset").and_then(|v| v.as_u64()), args.get("limit").and_then(|v| v.as_u64())) {
                (Some(o), Some(l)) => format!(" :{o}-{}", o + l),
                (Some(o), None) => format!(" :{o}-"),
                _ => String::new(),
            };
            ("Leggo".into(), paths.unwrap_or_else(|| path("path")) + &range)
        }
        "list_dir" => ("Esploro".into(), path("path")),
        "find_files" => ("Cerco file".into(), format!("{} in {}", s("pattern"), path("path"))),
        "grep" => {
            let g = s("glob");
            (
                "Cerco".into(),
                format!("/{}/ in {}{}", s("pattern"), path("path"), if g.is_empty() { String::new() } else { format!(" ({g})") }),
            )
        }
        "write_file" => ("Scrivo".into(), path("path")),
        "edit_file" => {
            let n = args.get("edits").and_then(|e| e.as_array()).map(|a| a.len()).unwrap_or(1);
            ("Modifico".into(), format!("{}{}", path("path"), if n > 1 { format!(" ({n} modifiche)") } else { String::new() }))
        }
        "run_command" => {
            let bg = args.get("background").and_then(|b| b.as_bool()).unwrap_or(false);
            (if bg { "Avvio in background".into() } else { "Eseguo".into() }, s("command").replace('\n', " ⏎ "))
        }
        "run_code" => {
            let code = s("code");
            let first = code
                .lines()
                .find(|l| {
                    !l.trim().is_empty()
                        && !l.trim_start().starts_with('#')
                        && !l.trim_start().starts_with("//")
                        && !l.trim_start().starts_with("import ")
                })
                .unwrap_or("");
            (
                format!("Script {}", s("language")),
                format!("{} · {}", crate::ui::theme::n_of(code.lines().count(), "riga", "righe"), first.trim()),
            )
        }
        "fetch_url" => ("Scarico".into(), s("url")),
        "web_search" => ("Cerco sul web".into(), s("query")),
        "todo_write" => ("Piano".into(), String::new()),
        other => (other.to_string(), crate::ui::theme::truncate(&args.to_string(), 80)),
    }
}

/// Lines shown in the approval card before the user decides.
pub fn approval_preview(name: &str, args: &Value, cwd: &Path) -> Vec<String> {
    match name {
        "write_file" | "edit_file" => fs::preview_change(name, args, cwd).unwrap_or_else(|e| vec![crate::ui::theme::err(&e)]),
        "run_code" => {
            let code = args.get("code").and_then(|c| c.as_str()).unwrap_or("");
            let lang = args.get("language").and_then(|c| c.as_str()).unwrap_or("");
            let mut hl = crate::ui::highlight::Highlighter::for_lang(lang);
            let width = crate::ui::theme::width().saturating_sub(8);
            let total = code.lines().count();
            let mut out: Vec<String> =
                code.lines().take(24).map(|l| hl.line(&crate::ui::theme::truncate(&l.replace('\t', "    "), width), None)).collect();
            if total > 24 {
                out.push(crate::ui::theme::faint(&format!("… altre {} righe", total - 24)));
            }
            out
        }
        "run_command" => {
            let cmd = args.get("command").and_then(|c| c.as_str()).unwrap_or("");
            let mut hl = crate::ui::highlight::Highlighter::for_lang("bash");
            let mut out: Vec<String> =
                cmd.lines().take(12).map(|l| format!("{} {}", crate::ui::theme::faint("$"), hl.line(l, None))).collect();
            if let Some(c) = args.get("cwd").and_then(|c| c.as_str()) {
                out.push(crate::ui::theme::faint(&format!("in {c}")));
            }
            out
        }
        _ => vec![],
    }
}

pub async fn execute(name: &str, args: &Value, ctx: &Ctx) -> Output {
    match name {
        "read_file" => fs::read_file(args, ctx),
        "list_dir" => fs::list_dir(args, ctx),
        "find_files" => fs::find_files(args, ctx),
        "grep" => {
            let (a, c) = (args.clone(), ctx.clone());
            tokio::task::spawn_blocking(move || fs::grep(&a, &c)).await.unwrap_or_else(|e| Output::err(e.to_string()))
        }
        "write_file" => fs::write_file(args, ctx),
        "edit_file" => fs::edit_file(args, ctx),
        "run_command" => shell::run_command(args, ctx).await,
        "run_code" => shell::run_code(args, ctx).await,
        "fetch_url" => web::fetch_url(args).await,
        "web_search" => web::web_search(args).await,
        "todo_write" => todo_write(args, ctx),
        other => Output::err(format!("unknown tool `{other}`")),
    }
}

fn todo_write(args: &Value, ctx: &Ctx) -> Output {
    let Some(items) = args.get("todos").and_then(|t| t.as_array()) else {
        return Output::err("`todos` must be an array");
    };
    let todos: Vec<Todo> = items
        .iter()
        .filter_map(|t| {
            Some(Todo {
                content: t.get("content")?.as_str()?.to_string(),
                status: t.get("status").and_then(|s| s.as_str()).unwrap_or("pending").to_string(),
            })
        })
        .collect();
    let preview = render_todos(&todos);
    let done = todos.iter().filter(|t| t.status == "completed").count();
    let total = todos.len();
    *ctx.todos.lock().unwrap() = todos;
    Output::ok(format!("Todo list updated ({done}/{total} completed)."), format!("{done}/{total} completati")).with_preview(preview)
}

pub fn render_todos(todos: &[Todo]) -> Vec<String> {
    use crate::ui::theme::{self, Style};
    todos
        .iter()
        .map(|t| match t.status.as_str() {
            "completed" => format!("{} {}", theme::ok("✔"), Style::new().fg(theme::pal().faint).strike().paint(&t.content)),
            "in_progress" => format!("{} {}", theme::accent("▸"), Style::new().bold().paint(&t.content)),
            _ => format!("{} {}", theme::faint("○"), t.content),
        })
        .collect()
}

pub fn definitions() -> Value {
    json!([
        {"type": "function", "function": {
            "name": "read_file",
            "description": "Read text files with line numbers (cat -n style). Pass `paths` to read several files at once. Use offset/limit (1-based lines) for big files; by default reads up to 2000 lines. Directories are listed instead.",
            "parameters": {"type": "object", "properties": {
                "path": {"type": "string", "description": "File path, relative to cwd or absolute"},
                "paths": {"type": "array", "items": {"type": "string"}, "description": "Several files to read in one call"},
                "offset": {"type": "integer", "description": "First line to read (1-based)"},
                "limit": {"type": "integer", "description": "Max number of lines"}
            }}
        }},
        {"type": "function", "function": {
            "name": "list_dir",
            "description": "Show a directory tree (respects .gitignore) with file sizes.",
            "parameters": {"type": "object", "properties": {
                "path": {"type": "string", "description": "Directory (default: cwd)"},
                "depth": {"type": "integer", "description": "Max depth (default 2, max 6)"}
            }}
        }},
        {"type": "function", "function": {
            "name": "find_files",
            "description": "Find files by glob pattern, e.g. `**/*.rs`, `src/**/test_*.py`, `Dockerfile`. Respects .gitignore. Newest files first.",
            "parameters": {"type": "object", "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string", "description": "Directory to search (default: cwd)"}
            }, "required": ["pattern"]}
        }},
        {"type": "function", "function": {
            "name": "grep",
            "description": "Fast regex search in file contents (ripgrep-like, respects .gitignore, skips binaries). Returns `path:line: text`.",
            "parameters": {"type": "object", "properties": {
                "pattern": {"type": "string", "description": "Regex (Rust syntax)"},
                "path": {"type": "string", "description": "File or directory (default: cwd)"},
                "glob": {"type": "string", "description": "Only files matching this glob, e.g. `*.ts`"},
                "ignore_case": {"type": "boolean"},
                "context": {"type": "integer", "description": "Lines of context around matches (0-5)"},
                "files_only": {"type": "boolean", "description": "Only list matching file paths"},
                "max_results": {"type": "integer", "description": "Default 150"}
            }, "required": ["pattern"]}
        }},
        {"type": "function", "function": {
            "name": "edit_file",
            "description": "Edit a file by exact string replacement. Each `old_string` must match the file exactly (including indentation) and be unique unless `replace_all` is set; include surrounding lines to make it unique. Several edits are applied in order, atomically. Read the file first.",
            "parameters": {"type": "object", "properties": {
                "path": {"type": "string"},
                "edits": {"type": "array", "items": {"type": "object", "properties": {
                    "old_string": {"type": "string"},
                    "new_string": {"type": "string"},
                    "replace_all": {"type": "boolean"}
                }, "required": ["old_string", "new_string"]}}
            }, "required": ["path", "edits"]}
        }},
        {"type": "function", "function": {
            "name": "write_file",
            "description": "Create a file, or overwrite one completely. Parent directories are created. For changes to existing files prefer edit_file.",
            "parameters": {"type": "object", "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            }, "required": ["path", "content"]}
        }},
        {"type": "function", "function": {
            "name": "run_command",
            "description": "Run a shell command (bash/sh) in the working directory and get combined stdout/stderr plus exit code. Non-interactive: stdin is closed. Default timeout 120s (max 600). Use `background: true` for servers/watchers: it returns after a few seconds with the initial output and a log file path.",
            "parameters": {"type": "object", "properties": {
                "command": {"type": "string"},
                "cwd": {"type": "string", "description": "Working directory (default: current)"},
                "timeout": {"type": "integer", "description": "Seconds"},
                "background": {"type": "boolean"}
            }, "required": ["command"]}
        }},
        {"type": "function", "function": {
            "name": "run_code",
            "description": "Execute a script and return its output. Ideal to do many things in ONE step: inspect/transform many files, parse JSON/CSV/logs, compute, call APIs, try snippets, verify hypotheses. Languages: python, javascript (node/bun/deno), typescript (bun/deno/tsx), bash, ruby, perl, php. Runs in the working directory with a 120s default timeout. Print what you need to see.",
            "parameters": {"type": "object", "properties": {
                "language": {"type": "string", "enum": ["python", "javascript", "typescript", "bash", "ruby", "perl", "php"]},
                "code": {"type": "string"},
                "timeout": {"type": "integer", "description": "Seconds (max 600)"}
            }, "required": ["language", "code"]}
        }},
        {"type": "function", "function": {
            "name": "fetch_url",
            "description": "Fetch a URL. HTML is converted to readable text with links; JSON/text returned as-is. Use offset to page through long documents.",
            "parameters": {"type": "object", "properties": {
                "url": {"type": "string"},
                "max_chars": {"type": "integer", "description": "Default 20000"},
                "offset": {"type": "integer", "description": "Start at this character offset"}
            }, "required": ["url"]}
        }},
        {"type": "function", "function": {
            "name": "web_search",
            "description": "Search the web. Returns titles, URLs and snippets; then use fetch_url to read a page. Use for docs, error messages, recent versions.",
            "parameters": {"type": "object", "properties": {
                "query": {"type": "string"},
                "max_results": {"type": "integer", "description": "Default 8"}
            }, "required": ["query"]}
        }},
        {"type": "function", "function": {
            "name": "todo_write",
            "description": "Create/update the task plan shown to the user. Send the full list every time. Exactly one item should be in_progress while working.",
            "parameters": {"type": "object", "properties": {
                "todos": {"type": "array", "items": {"type": "object", "properties": {
                    "content": {"type": "string"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                }, "required": ["content", "status"]}}
            }, "required": ["todos"]}
        }}
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_paths() {
        let cwd = Path::new("/a/b");
        assert_eq!(resolve(cwd, "c/../d.txt"), PathBuf::from("/a/b/d.txt"));
        assert_eq!(resolve(cwd, "/x/y"), PathBuf::from("/x/y"));
        assert_eq!(display_path(cwd, Path::new("/a/b/src/x.rs")), "src/x.rs");
    }

    #[test]
    fn clip_keeps_head_and_tail() {
        let s: String = (0..10_000).map(|i| format!("line {i}\n")).collect();
        let c = clip(&s, 2000);
        assert!(c.len() < 2200);
        assert!(c.starts_with("line 0"));
        assert!(c.trim_end().ends_with("line 9999"));
        assert!(c.contains("omitted"));
    }
}
