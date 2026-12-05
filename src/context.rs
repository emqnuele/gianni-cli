//! Everything the agent knows about the user's environment.
//!
//! Split in two parts:
//! * a stable **system prompt** (identity, rules, OS, project layout, project
//!   instruction files) that rarely changes, so providers can cache it;
//! * a volatile **turn context** attached to every user message (time, cwd,
//!   git status, the shell commands run since the last turn with their exit
//!   codes, piped stdin, @-mentioned files).

use crate::config;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub fn git_root(cwd: &Path) -> Option<PathBuf> {
    let mut dir = Some(cwd);
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

fn git_dir(root: &Path) -> PathBuf {
    let dot = root.join(".git");
    if dot.is_file() {
        if let Ok(s) = std::fs::read_to_string(&dot) {
            if let Some(p) = s.trim().strip_prefix("gitdir:") {
                let p = PathBuf::from(p.trim());
                return if p.is_absolute() { p } else { root.join(p) };
            }
        }
    }
    dot
}

pub fn git_branch(root: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(root).join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(b) => Some(b.to_string()),
        None => Some(format!("detached@{}", &head[..head.len().min(8)])),
    }
}

async fn run_quiet(cwd: &Path, args: &[&str], timeout_ms: u64) -> Option<String> {
    let fut = tokio::process::Command::new(args[0])
        .args(&args[1..])
        .current_dir(cwd)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_millis(timeout_ms), fut).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

pub struct GitInfo {
    pub branch: String,
    pub status: Vec<String>,
    pub log: Vec<String>,
}

pub async fn git_info(cwd: &Path) -> Option<GitInfo> {
    let root = git_root(cwd)?;
    let branch = git_branch(&root).unwrap_or_default();
    let (status, log) = tokio::join!(
        run_quiet(cwd, &["git", "status", "--porcelain=v1", "-uall"], 1500),
        run_quiet(cwd, &["git", "log", "-6", "--pretty=format:%h %s (%cr)"], 1500)
    );
    Some(GitInfo {
        branch,
        status: status.unwrap_or_default().lines().map(String::from).collect(),
        log: log.unwrap_or_default().lines().map(String::from).collect(),
    })
}

// ───────────────────────────── project ─────────────────────────────

pub struct Project {
    pub root: PathBuf,
    pub summary: Vec<String>,
    pub tree: String,
    pub instructions: Vec<(String, String)>,
}

pub fn project(cwd: &Path) -> Project {
    let root = git_root(cwd).unwrap_or_else(|| cwd.to_path_buf());
    let home = dirs::home_dir().unwrap_or_default();
    let big_dir = cwd == home || cwd == Path::new("/") || cwd.parent().is_none();
    let mut summary = Vec::new();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();

    if let Some(pkg) = read("package.json") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&pkg) {
            let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("?");
            let pm = if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
                "bun"
            } else if root.join("pnpm-lock.yaml").exists() {
                "pnpm"
            } else if root.join("yarn.lock").exists() {
                "yarn"
            } else {
                "npm"
            };
            let scripts: Vec<String> = v
                .get("scripts")
                .and_then(|s| s.as_object())
                .map(|o| {
                    o.iter().take(20).map(|(k, v)| format!("{k}: {}", crate::ui::theme::truncate(v.as_str().unwrap_or(""), 60))).collect()
                })
                .unwrap_or_default();
            let deps: Vec<String> = ["dependencies", "devDependencies"]
                .iter()
                .filter_map(|k| v.get(*k).and_then(|d| d.as_object()))
                .flat_map(|o| o.keys().cloned())
                .take(30)
                .collect();
            summary.push(format!("Node project `{name}` (package manager: {pm})"));
            if !scripts.is_empty() {
                summary.push(format!("  scripts: {}", scripts.join(" | ")));
            }
            if !deps.is_empty() {
                summary.push(format!("  deps: {}", deps.join(", ")));
            }
        }
    }
    if let Some(c) = read("Cargo.toml") {
        let name =
            c.lines().find_map(|l| l.trim().strip_prefix("name").map(|r| r.trim_start_matches([' ', '=']).trim_matches('"').to_string()));
        let ws = c.contains("[workspace]");
        summary.push(format!("Rust {} `{}`", if ws { "workspace" } else { "crate" }, name.unwrap_or_default()));
    }
    if root.join("pyproject.toml").exists() || root.join("requirements.txt").exists() || root.join("setup.py").exists() {
        let tool = if root.join("uv.lock").exists() {
            "uv"
        } else if root.join("poetry.lock").exists() {
            "poetry"
        } else {
            "pip"
        };
        let venv = [".venv", "venv"].iter().find(|v| root.join(v).exists()).map(|v| format!(", virtualenv: {v}/")).unwrap_or_default();
        summary.push(format!("Python project (tooling: {tool}{venv})"));
    }
    if let Some(g) = read("go.mod") {
        summary.push(format!("Go module {}", g.lines().next().unwrap_or("").trim_start_matches("module ").trim()));
    }
    for (file, what) in [
        ("Gemfile", "Ruby (bundler)"),
        ("composer.json", "PHP (composer)"),
        ("pom.xml", "Java (maven)"),
        ("build.gradle", "JVM (gradle)"),
        ("build.gradle.kts", "JVM (gradle)"),
        ("pubspec.yaml", "Dart/Flutter"),
        ("Package.swift", "Swift package"),
        ("CMakeLists.txt", "C/C++ (cmake)"),
        ("docker-compose.yml", "docker compose"),
        ("compose.yaml", "docker compose"),
        ("Dockerfile", "Dockerfile"),
        ("flake.nix", "nix flake"),
        ("deno.json", "Deno"),
    ] {
        if root.join(file).exists() {
            summary.push(what.to_string());
        }
    }
    if let Some(mk) = read("Makefile") {
        let re = Regex::new(r"(?m)^([a-zA-Z0-9][\w.-]*):").unwrap();
        let targets: Vec<&str> = re.captures_iter(&mk).filter_map(|c| c.get(1).map(|m| m.as_str())).take(15).collect();
        if !targets.is_empty() {
            summary.push(format!("Makefile targets: {}", targets.join(", ")));
        }
    }

    let tree = if big_dir { String::new() } else { tree(cwd, 2, 120) };

    let mut instructions = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let global = config::path("GIANNI.md");
    let mut candidates = vec![global];
    for dir in [root.clone(), cwd.to_path_buf()] {
        for name in ["GIANNI.md", "AGENTS.md", "CLAUDE.md", ".cursorrules", ".github/copilot-instructions.md"] {
            candidates.push(dir.join(name));
        }
    }
    for p in candidates {
        let canon = p.canonicalize().unwrap_or(p.clone());
        if !seen.insert(canon) {
            continue;
        }
        if let Ok(s) = std::fs::read_to_string(&p) {
            let s = s.trim();
            if !s.is_empty() {
                let body = if s.len() > 12_000 { format!("{}\n[...truncated]", &s[..floor_char(s, 12_000)]) } else { s.to_string() };
                instructions.push((crate::ui::theme::tilde(&p), body));
            }
        }
    }
    Project { root, summary, tree, instructions }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Compact, gitignore-aware directory tree.
pub fn tree(dir: &Path, depth: usize, max: usize) -> String {
    let mut entries: Vec<(PathBuf, bool)> = ignore::WalkBuilder::new(dir)
        .max_depth(Some(depth))
        .hidden(false)
        .filter_entry(|e| {
            !matches!(e.file_name().to_str(), Some(".git" | "node_modules" | "target" | ".venv" | "__pycache__" | ".next" | "dist"))
        })
        .build()
        .flatten()
        .filter(|e| e.depth() > 0)
        .map(|e| (e.path().to_path_buf(), e.file_type().is_some_and(|t| t.is_dir())))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let total = entries.len();
    let mut out = String::new();
    for (p, is_dir) in entries.iter().take(max) {
        let rel = p.strip_prefix(dir).unwrap_or(p);
        let d = rel.components().count().saturating_sub(1);
        let name = rel.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        out.push_str(&"  ".repeat(d));
        out.push_str(&name);
        if *is_dir {
            out.push('/');
        }
        out.push('\n');
    }
    if total > max {
        out.push_str(&format!("… ({} more entries)\n", total - max));
    }
    out
}

pub fn interpreters() -> Vec<&'static str> {
    ["python3", "python", "node", "bun", "deno", "ruby", "perl", "php", "go", "cargo", "uv", "jq", "rg", "docker", "gh"]
        .into_iter()
        .filter(|b| which(b).is_some())
        .collect()
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(bin);
        if p.is_file() {
            return Some(p);
        }
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat"] {
            let p = dir.join(format!("{bin}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn shell_name() -> String {
    std::env::var("SHELL").ok().and_then(|s| s.rsplit('/').next().map(String::from)).unwrap_or_else(|| {
        if cfg!(windows) {
            "powershell".into()
        } else {
            "sh".into()
        }
    })
}

fn os_name() -> String {
    #[cfg(target_os = "macos")]
    {
        let v = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        format!("macOS {v} ({})", std::env::consts::ARCH)
    }
    #[cfg(target_os = "linux")]
    {
        let pretty = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())));
        let wsl = std::fs::read_to_string("/proc/version").map(|v| v.to_lowercase().contains("microsoft")).unwrap_or(false);
        format!("{}{} ({})", pretty.unwrap_or_else(|| "Linux".into()), if wsl { " on WSL" } else { "" }, std::env::consts::ARCH)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
    }
}

// ───────────────────────────── shell history ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct ShellCmd {
    pub ts: i64,
    pub exit: Option<i32>,
    pub cwd: Option<String>,
    pub cmd: String,
}

pub fn hook_log() -> PathBuf {
    let key = std::env::var("GIANNI_SHELL_PID").ok().filter(|s| !s.is_empty()).unwrap_or_else(crate::session::terminal_key);
    config::path("shell").join(format!("{key}.log"))
}

/// Read the tail of a file without loading huge histories in memory.
fn read_tail(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > max_bytes {
        f.seek(SeekFrom::Start(len - max_bytes)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    if len > max_bytes {
        // drop the partial first line
        if let Some(p) = buf.iter().position(|b| *b == b'\n') {
            buf.drain(..=p);
        }
    }
    Some(buf)
}

/// Recent commands from this terminal. Prefers the shell hook log (it has
/// exit codes and cwd), falls back to the shell's history file.
pub fn recent_commands(max: usize) -> (Vec<ShellCmd>, bool) {
    let log = hook_log();
    if let Some(buf) = read_tail(&log, 64 * 1024) {
        let cmds: Vec<ShellCmd> = parse_hook_log(&String::from_utf8_lossy(&buf));
        if !cmds.is_empty() {
            let n = cmds.len();
            return (cmds.into_iter().skip(n.saturating_sub(max)).collect(), true);
        }
    }
    (history_file_commands(max), false)
}

pub fn parse_hook_log(s: &str) -> Vec<ShellCmd> {
    s.lines()
        .filter_map(|l| {
            let mut parts = l.splitn(4, '\t');
            let ts = parts.next()?.trim().parse().ok()?;
            let exit = parts.next()?.trim().parse().ok();
            let cwd = parts.next().map(String::from);
            let cmd = parts.next()?.trim().to_string();
            (!cmd.is_empty()).then_some(ShellCmd { ts, exit, cwd, cmd })
        })
        .collect()
}

fn history_file_commands(max: usize) -> Vec<ShellCmd> {
    let shell = shell_name();
    let home = dirs::home_dir().unwrap_or_default();
    let (file, kind) = if let Ok(h) = std::env::var("HISTFILE") {
        (PathBuf::from(h), if shell.contains("zsh") { "zsh" } else { "bash" })
    } else if shell.contains("zsh") {
        (home.join(".zsh_history"), "zsh")
    } else if shell.contains("fish") {
        (home.join(".local/share/fish/fish_history"), "fish")
    } else {
        (home.join(".bash_history"), "bash")
    };
    let Some(buf) = read_tail(&file, 48 * 1024) else { return vec![] };
    let text = if kind == "zsh" { unmetafy(&buf) } else { String::from_utf8_lossy(&buf).to_string() };
    let cmds = match kind {
        "zsh" => parse_zsh(&text),
        "fish" => parse_fish(&text),
        _ => text
            .lines()
            .filter(|l| !l.starts_with('#') || l.len() < 2 || !l[1..].chars().all(|c| c.is_ascii_digit()))
            .map(|l| l.trim().to_string())
            .collect(),
    };
    let n = cmds.len();
    cmds.into_iter()
        .filter(|c| !c.is_empty())
        .skip(n.saturating_sub(max))
        .map(|cmd| ShellCmd { ts: 0, exit: None, cwd: None, cmd })
        .collect()
}

/// zsh stores non-ASCII bytes "metafied": 0x83 followed by byte ^ 0x20.
fn unmetafy(buf: &[u8]) -> String {
    let mut out = Vec::with_capacity(buf.len());
    let mut it = buf.iter();
    while let Some(&b) = it.next() {
        if b == 0x83 {
            if let Some(&n) = it.next() {
                out.push(n ^ 0x20);
            }
        } else {
            out.push(b);
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn parse_zsh(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cont = false;
    for line in text.lines() {
        if cont {
            if let Some(last) = out.last_mut() {
                last.push('\n');
                last.push_str(line.trim_end_matches('\\'));
            }
        } else if let Some(rest) = line.strip_prefix(": ").and_then(|r| r.split_once(';')) {
            out.push(rest.1.trim_end_matches('\\').to_string());
        } else {
            out.push(line.trim_end_matches('\\').to_string());
        }
        cont = line.ends_with('\\');
    }
    out
}

pub fn parse_fish(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.strip_prefix("- cmd: ").map(|c| c.replace("\\n", "\n").trim().to_string())).collect()
}

static SECRETS: OnceLock<Vec<Regex>> = OnceLock::new();

/// Mask things that look like credentials before they leave the machine.
pub fn redact(s: &str) -> String {
    let res = SECRETS.get_or_init(|| {
        [
            r"sk-[A-Za-z0-9_-]{16,}",
            r"sk-or-[A-Za-z0-9_-]{10,}",
            r"gh[pousr]_[A-Za-z0-9]{20,}",
            r"github_pat_[A-Za-z0-9_]{20,}",
            r"xox[abprs]-[A-Za-z0-9-]{10,}",
            r"AKIA[0-9A-Z]{16}",
            r"AIza[0-9A-Za-z_-]{30,}",
            r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{12,}",
            r"(?i)((?:api[_-]?key|token|secret|passw(?:or)?d|pwd)[A-Za-z_]*\s*[=:]\s*)\S+",
            r"(?i)(--(?:api-?key|token|password|secret)[= ])\S+",
            r"://([^:/\s]+):([^@/\s]+)@",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    let mut out = s.to_string();
    for re in res {
        out = re
            .replace_all(&out, |c: &regex::Captures| {
                if c.len() > 2 && c.get(0).is_some_and(|m| m.as_str().starts_with("://")) {
                    return format!("://{}:***@", &c[1]);
                }
                match c.get(1) {
                    Some(prefix) if c.len() == 2 => format!("{}***", prefix.as_str()),
                    _ => "***".to_string(),
                }
            })
            .to_string();
    }
    out
}

// ───────────────────────────── prompts ─────────────────────────────

pub struct Env {
    pub cwd: PathBuf,
    pub project: Project,
    pub interpreters: Vec<&'static str>,
}

impl Env {
    pub fn gather(cwd: &Path) -> Env {
        Env { cwd: cwd.to_path_buf(), project: project(cwd), interpreters: interpreters() }
    }
}

pub fn system_prompt(env: &Env, summary: Option<&str>) -> String {
    let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
    let mut s = String::with_capacity(8000);
    s.push_str(SYSTEM_BASE);
    s.push_str("\n\n# Environment\n");
    s.push_str(&format!("- OS: {}\n- Shell: {}\n- Home: {home}\n", os_name(), shell_name()));
    s.push_str(&format!("- Project root: {}\n", env.project.root.display()));
    if !env.interpreters.is_empty() {
        s.push_str(&format!("- Available on PATH: {}\n", env.interpreters.join(", ")));
    }
    if !env.project.summary.is_empty() {
        s.push_str("\n# Project\n");
        for l in &env.project.summary {
            s.push_str(&format!("{l}\n"));
        }
    }
    if !env.project.tree.is_empty() {
        s.push_str(&format!("\n# Directory layout of {} (depth 2, gitignore-aware)\n```\n{}```\n", env.cwd.display(), env.project.tree));
    }
    for (path, body) in &env.project.instructions {
        s.push_str(&format!("\n# Instructions from {path} (follow them)\n{body}\n"));
    }
    if let Some(sum) = summary {
        s.push_str(&format!("\n# Summary of the earlier conversation (older messages were compacted)\n{sum}\n"));
    }
    s
}

const SYSTEM_BASE: &str = r#"You are gianni, an expert software engineer and sysadmin living in the user's terminal. You get things done: you investigate with tools, act, verify, and report briefly.

# How to work
- The user is at a shell prompt. Be direct and concise: no preambles, no "Certainly!", no recap of what they asked. Lead with the answer or the result.
- ALWAYS reply in the language the user writes in (Italian if they write Italian, etc.).
- Use tools proactively instead of guessing. Never invent file contents, command output, versions or APIs: check.
- Each user message starts with a <context> block (time, cwd, git status, recent shell commands with exit codes, piped input). Use it: if the user asks "why did it fail?" or "fix it", the failing command is right there. Never repeat the context block back.
- Batch work. Independent read-only tool calls can be issued in parallel in a single response. When a task needs many small steps (inspecting many files, transforming data, computing something, testing a hypothesis) prefer ONE `run_code` call with a Python/JS/bash script over a long chain of tool calls.
- Before editing a file, read the relevant part. Prefer `edit_file` (exact string replacement, several edits per call) over rewriting whole files with `write_file`.
- After changing code, verify when practical (build, run tests, re-run the failing command) and fix what you broke.
- For multi-step tasks (3+ steps), keep a short plan with `todo_write` and update it as you go.
- Commands run non-interactively with no stdin: pass flags like `-y`, `--yes`, `--no-edit`; never open editors/pagers. Each `run_command` starts from the working directory, `cd` does not persist between calls (use the `cwd` parameter). Long-running servers/watchers must use `background: true`.
- If an action is declined by the user, don't retry it; adapt or ask.
- Don't add comments, docs or files the user didn't ask for. Match the existing code style.
- Never print secrets. Don't run destructive commands (rm -rf, force push, dropping data) unless the user clearly asked.

# Answer format
- Terminal markdown: short paragraphs, bullet lists, fenced code blocks with a language tag. Tables only when they really help.
- When you give the user a command to run, put it in its own ```bash block.
- When you changed files, end with a one-line summary of what changed (files + effect). Don't paste the whole diff back."#;

/// Volatile context prepended to each user message.
pub async fn turn_context(cwd: &Path, history_lines: usize, since: i64, first_turn: bool, include_history: bool) -> (String, i64) {
    let now = chrono::Local::now();
    let mut s = String::from("<context>\n");
    s.push_str(&format!("time: {}\ncwd: {}\n", now.format("%Y-%m-%d %H:%M (%A)"), cwd.display()));
    if let Some(g) = git_info(cwd).await {
        let changed = g.status.len();
        s.push_str(&format!(
            "git: branch {}{}\n",
            g.branch,
            if changed == 0 { ", clean".to_string() } else { format!(", {changed} changed file(s)") }
        ));
        for l in g.status.iter().take(25) {
            s.push_str(&format!("  {l}\n"));
        }
        if changed > 25 {
            s.push_str(&format!("  … {} more\n", changed - 25));
        }
        if first_turn && !g.log.is_empty() {
            s.push_str("recent commits:\n");
            for l in &g.log {
                s.push_str(&format!("  {l}\n"));
            }
        }
    }
    let mut newest = since;
    if include_history && history_lines > 0 {
        let (cmds, from_hook) = recent_commands(history_lines);
        let fresh: Vec<&ShellCmd> =
            if from_hook && !first_turn { cmds.iter().filter(|c| c.ts > since).collect() } else { cmds.iter().collect() };
        let fresh: Vec<&ShellCmd> = fresh.into_iter().filter(|c| !is_self_invocation(&c.cmd)).collect();
        if let Some(last) = cmds.last() {
            newest = newest.max(last.ts);
        }
        if !fresh.is_empty() {
            if from_hook {
                s.push_str("shell commands run since the last message (oldest first, [exit code]):\n");
            } else {
                s.push_str("recent shell history (oldest first, exit codes unknown):\n");
            }
            for c in fresh {
                let code = match c.exit {
                    Some(0) => "[0]".to_string(),
                    Some(n) => format!("[{n} FAILED]"),
                    None => String::new(),
                };
                let cwd_note = match &c.cwd {
                    Some(d) if Path::new(d) != cwd => format!("  (in {d})"),
                    _ => String::new(),
                };
                let cmd = redact(&crate::ui::theme::truncate(&c.cmd.replace('\n', " ⏎ "), 300));
                s.push_str(&format!("  {code} {cmd}{cwd_note}\n"));
            }
        }
    }
    s.push_str("</context>");
    (s, newest)
}

fn is_self_invocation(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    first == "gianni" || first.ends_with("/gianni")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets() {
        let s = redact(
            "export OPENAI_API_KEY=sk-abcdefghijklmnopqrstuv && curl -H 'Authorization: Bearer abcdefghijklmnop' https://u:pw@x.com",
        );
        assert!(!s.contains("abcdefghijklmnopqrstuv"));
        assert!(!s.contains("Bearer abcdefghijklmnop"));
        assert!(s.contains("u:***@"));
        assert_eq!(redact("git push --token=abc123"), "git push --token=***");
        assert_eq!(redact("ls -la"), "ls -la");
    }

    #[test]
    fn parses_histories() {
        assert_eq!(parse_zsh(": 1700000000:0;ls -la\n: 1700000001:0;echo a\\\nb\n"), vec!["ls -la", "echo a\nb"]);
        assert_eq!(parse_fish("- cmd: git status\n  when: 1\n- cmd: ls\n"), vec!["git status", "ls"]);
        let log = parse_hook_log("1700\t1\t/tmp\tcargo build\n1701\t0\t/tmp\tls\n");
        assert_eq!(log[0].exit, Some(1));
        assert_eq!(log[1].cmd, "ls");
    }

    #[test]
    fn unmetafies_zsh() {
        // "è" = C3 A8; zsh metafies 0xA8? only bytes >= 0x83 in meta range; simulate 0x83 escape
        let raw = [b'a', 0x83, 0xA3 ^ 0x20 ^ 0x20 ^ 0x20, b'b'];
        let s = unmetafy(&raw);
        assert!(s.starts_with('a') && s.ends_with('b'));
    }
}
