//! run_command and run_code.

use super::{clip, resolve, Ctx, Output, MAX_OUTPUT};
use crate::ui::{spinner, theme};
use serde_json::Value;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};

const DEFAULT_TIMEOUT: u64 = 120;
const MAX_TIMEOUT: u64 = 600;

fn shell() -> (String, &'static str) {
    if cfg!(windows) {
        return ("cmd".into(), "/C");
    }
    for s in ["/bin/bash", "/usr/bin/bash", "/usr/local/bin/bash"] {
        if std::path::Path::new(s).exists() {
            return (s.into(), "-c");
        }
    }
    ("/bin/sh".into(), "-c")
}

/// Kills the whole process group when dropped (timeouts, ctrl+c).
struct GroupGuard {
    #[allow(dead_code)]
    pgid: Option<u32>,
    armed: bool,
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.armed {
            if let Some(pid) = self.pgid {
                unsafe {
                    libc::killpg(pid as i32, libc::SIGTERM);
                }
                std::thread::sleep(Duration::from_millis(50));
                unsafe {
                    libc::killpg(pid as i32, libc::SIGKILL);
                }
            }
        }
    }
}

fn base_command(program: &str, args: &[&str], cwd: &std::path::Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .env("GIANNI", "1")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("EDITOR", "true")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("NO_COLOR", "1")
        .env("CLICOLOR", "0")
        .env("FORCE_COLOR", "0")
        .env("PYTHONUNBUFFERED", "1")
        .env("HOMEBREW_NO_AUTO_UPDATE", "1");
    #[cfg(unix)]
    cmd.process_group(0);
    cmd
}

struct RunResult {
    output: String,
    code: Option<i32>,
    timed_out: bool,
    elapsed: Duration,
    lines: usize,
}

async fn run(mut cmd: tokio::process::Command, timeout: Duration, live: bool) -> Result<RunResult, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let start = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("cannot start process: {e}"))?;
    let mut guard = GroupGuard { pgid: child.id(), armed: true };
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let tx2 = tx.clone();
    tokio::spawn(async move {
        let mut r = BufReader::new(stdout).split(b'\n');
        while let Ok(Some(l)) = r.next_segment().await {
            if tx.send(String::from_utf8_lossy(&l).to_string()).is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        let mut r = BufReader::new(stderr).split(b'\n');
        while let Ok(Some(l)) = r.next_segment().await {
            if tx2.send(String::from_utf8_lossy(&l).to_string()).is_err() {
                break;
            }
        }
    });

    let mut out = String::new();
    let mut lines = 0usize;
    let mut capped = false;
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut timed_out = false;
    let mut status = None;
    let mut streams_open = true;
    loop {
        tokio::select! {
            line = rx.recv(), if streams_open => match line {
                Some(l) => {
                    let l = l.trim_end_matches('\r');
                    // handle progress bars that redraw with \r
                    let l = l.rsplit('\r').next().unwrap_or(l);
                    lines += 1;
                    if live {
                        spinner::push_tail(l);
                    }
                    if out.len() < MAX_OUTPUT * 8 {
                        out.push_str(l);
                        out.push('\n');
                    } else if !capped {
                        capped = true;
                    } else {
                        // keep a rolling tail once the cap is reached
                        out.push_str(l);
                        out.push('\n');
                        if out.len() > MAX_OUTPUT * 10 {
                            let cut = super::ceil(&out, out.len() - MAX_OUTPUT * 8);
                            out.drain(..cut);
                        }
                    }
                }
                None => streams_open = false,
            },
            st = child.wait(), if status.is_none() => {
                status = Some(st.map_err(|e| e.to_string())?);
            }
            _ = &mut deadline => {
                timed_out = true;
                break;
            }
        }
        if status.is_some() && !streams_open {
            break;
        }
    }
    if !timed_out {
        guard.armed = status.is_none();
    }
    drop(guard);
    Ok(RunResult { output: out, code: status.and_then(|s| s.code()), timed_out, elapsed: start.elapsed(), lines })
}

fn finish(r: RunResult, timeout: Duration) -> Output {
    let body = clip(r.output.trim_end(), MAX_OUTPUT);
    let preview: Vec<String> = {
        let ls: Vec<&str> = r.output.trim_end().lines().filter(|l| !l.trim().is_empty()).collect();
        let n = ls.len();
        let take = if r.code == Some(0) { 3 } else { 8 };
        let mut p: Vec<String> =
            ls.iter().skip(n.saturating_sub(take)).map(|l| theme::faint(&theme::truncate(l, theme::width().saturating_sub(8)))).collect();
        if n > take {
            p.insert(0, theme::faint(&format!("… {} sopra", theme::n_of(n - take, "riga", "righe"))));
        }
        p
    };
    let el = theme::human_duration(r.elapsed);
    if r.timed_out {
        let content = format!("Command timed out after {}s and was killed.\nOutput so far:\n{body}", timeout.as_secs());
        return Output { ok: false, content, summary: format!("timeout dopo {}s", timeout.as_secs()), preview, redacted: 0 };
    }
    let code = r.code.map(|c| c.to_string()).unwrap_or_else(|| "killed by signal".into());
    let content = if body.is_empty() { format!("exit code: {code}\n(no output)") } else { format!("exit code: {code}\n{body}") };
    let ok = r.code == Some(0);
    let summary = if ok { format!("{el} · {}", theme::n_of(r.lines, "riga", "righe")) } else { format!("exit {code} · {el}") };
    Output { ok, content, summary, preview, redacted: 0 }
}

fn timeout_of(args: &Value) -> Duration {
    Duration::from_secs(args.get("timeout").and_then(|t| t.as_u64()).unwrap_or(DEFAULT_TIMEOUT).clamp(1, MAX_TIMEOUT))
}

pub async fn run_command(args: &Value, ctx: &Ctx) -> Output {
    let command = args.get("command").and_then(|c| c.as_str()).unwrap_or("").trim();
    if command.is_empty() {
        return Output::err("missing `command`");
    }
    let cwd = match args.get("cwd").and_then(|c| c.as_str()) {
        Some(c) if !c.is_empty() => resolve(&ctx.cwd, c),
        _ => ctx.cwd.clone(),
    };
    if !cwd.is_dir() {
        return Output::err(format!("cwd does not exist: {}", cwd.display()));
    }
    let (sh, flag) = shell();
    if args.get("background").and_then(|b| b.as_bool()).unwrap_or(false) {
        return background(command, &cwd, &sh, flag).await;
    }
    let timeout = timeout_of(args);
    let cmd = base_command(&sh, &[flag, command], &cwd);
    match run(cmd, timeout, ctx.live).await {
        Ok(r) => finish(r, timeout),
        Err(e) => Output::err(e),
    }
}

async fn background(command: &str, cwd: &std::path::Path, sh: &str, flag: &str) -> Output {
    let dir = crate::config::path("bg");
    crate::config::ensure_dir(&dir);
    let log = dir.join(format!("{}.log", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
    let file = match std::fs::File::create(&log) {
        Ok(f) => f,
        Err(e) => return Output::err(format!("cannot create log file: {e}")),
    };
    let err_file = match file.try_clone() {
        Ok(f) => f,
        Err(e) => return Output::err(e.to_string()),
    };
    let mut cmd = base_command(sh, &[flag, command], cwd);
    cmd.stdout(Stdio::from(file)).stderr(Stdio::from(err_file)).kill_on_drop(false);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Output::err(format!("cannot start process: {e}")),
    };
    let pid = child.id().unwrap_or(0);
    // give it a moment to fail fast or print its banner
    let exited = tokio::time::timeout(Duration::from_secs(4), child.wait()).await;
    let head = std::fs::read_to_string(&log).unwrap_or_default();
    let head = clip(&head, 6000);
    match exited {
        Ok(Ok(st)) => Output {
            ok: st.success(),
            content: format!("Process exited immediately with {st}.\nOutput:\n{head}"),
            summary: format!("terminato subito ({st})"),
            preview: vec![],
            redacted: 0,
        },
        _ => {
            std::mem::forget(child);
            Output::ok(
                format!("Started in background (pid {pid}). Log file: {}\nInitial output:\n{head}\nUse `tail -n 50 {}` to check it later and `kill {pid}` to stop it.", log.display(), log.display()),
                format!("pid {pid} · log {}", theme::tilde(&log)),
            )
        }
    }
}

struct Lang {
    ext: &'static str,
    candidates: &'static [&'static [&'static str]],
}

fn lang(name: &str) -> Option<Lang> {
    let l = match name.to_lowercase().as_str() {
        "python" | "py" | "python3" => Lang { ext: "py", candidates: &[&["python3"], &["python"], &["uv", "run", "--no-project"]] },
        "javascript" | "js" | "node" => Lang { ext: "mjs", candidates: &[&["node"], &["bun", "run"], &["deno", "run", "-A"]] },
        "typescript" | "ts" => Lang { ext: "ts", candidates: &[&["bun", "run"], &["deno", "run", "-A"], &["npx", "--yes", "tsx"]] },
        "bash" | "sh" | "shell" | "zsh" => Lang { ext: "sh", candidates: &[&["bash"], &["sh"]] },
        "ruby" | "rb" => Lang { ext: "rb", candidates: &[&["ruby"]] },
        "perl" | "pl" => Lang { ext: "pl", candidates: &[&["perl"]] },
        "php" => Lang { ext: "php", candidates: &[&["php"]] },
        _ => return None,
    };
    Some(l)
}

pub async fn run_code(args: &Value, ctx: &Ctx) -> Output {
    let language = args.get("language").and_then(|l| l.as_str()).unwrap_or("");
    let code = args.get("code").and_then(|c| c.as_str()).unwrap_or("");
    if code.trim().is_empty() {
        return Output::err("missing `code`");
    }
    let Some(l) = lang(language) else {
        return Output::err(format!("unsupported language `{language}` (python, javascript, typescript, bash, ruby, perl, php)"));
    };
    let Some(interp) = l.candidates.iter().find(|c| crate::context::which(c[0]).is_some()) else {
        let names: Vec<&str> = l.candidates.iter().map(|c| c[0]).collect();
        return Output::err(format!("no interpreter found for {language} (looked for: {}). Use another language.", names.join(", ")));
    };
    let dir = std::env::temp_dir().join("gianni-scripts");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("script-{}-{}.{}", std::process::id(), chrono::Local::now().format("%H%M%S%3f"), l.ext));
    let mut src = code.to_string();
    if l.ext == "php" && !src.trim_start().starts_with("<?php") {
        src = format!("<?php\n{src}");
    }
    if let Err(e) = std::fs::write(&file, src) {
        return Output::err(format!("cannot write temp script: {e}"));
    }
    let file_s = file.display().to_string();
    let mut argv: Vec<&str> = interp[1..].to_vec();
    argv.push(&file_s);
    let timeout = timeout_of(args);
    let cmd = base_command(interp[0], &argv, &ctx.cwd);
    let res = run(cmd, timeout, ctx.live).await;
    let _ = std::fs::remove_file(&file);
    match res {
        Ok(r) => finish(r, timeout),
        Err(e) => Output::err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx { cwd: std::env::temp_dir(), turn: 0, checkpoints: Default::default(), todos: Default::default(), live: false }
    }

    #[tokio::test]
    async fn runs_commands_and_reports_exit_codes() {
        let o = run_command(&serde_json::json!({"command": "echo hello && echo err >&2"}), &ctx()).await;
        assert!(o.ok);
        assert!(o.content.contains("hello") && o.content.contains("err"));
        let o = run_command(&serde_json::json!({"command": "exit 3"}), &ctx()).await;
        assert!(!o.ok);
        assert!(o.content.contains("exit code: 3"));
    }

    #[tokio::test]
    async fn timeouts_kill_the_process() {
        let start = Instant::now();
        let o = run_command(&serde_json::json!({"command": "sleep 30", "timeout": 1}), &ctx()).await;
        assert!(!o.ok);
        assert!(o.content.contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn runs_scripts() {
        let o = run_code(&serde_json::json!({"language": "bash", "code": "for i in 1 2 3; do echo n$i; done"}), &ctx()).await;
        assert!(o.ok, "{}", o.content);
        assert!(o.content.contains("n3"));
    }
}
