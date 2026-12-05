//! Interactive chat: input box, slash commands, `!shell` passthrough.

use crate::agent::{Agent, Outcome};
use crate::config::{Config, Mode, SUGGESTED_MODELS};
use crate::ui::editor::{Editor, Input, SlashCmd};
use crate::ui::{self, select, theme, theme::Style};

pub static COMMANDS: &[SlashCmd] = &[
    SlashCmd { name: "/help", args: "", desc: "comandi e scorciatoie" },
    SlashCmd { name: "/clear", args: "", desc: "nuova conversazione" },
    SlashCmd { name: "/compact", args: "[focus]", desc: "riassume la conversazione per liberare contesto" },
    SlashCmd { name: "/model", args: "[id]", desc: "cambia modello" },
    SlashCmd { name: "/mode", args: "[ask|edits|auto|read-only]", desc: "permessi (anche shift+tab)" },
    SlashCmd { name: "/undo", args: "", desc: "annulla le ultime modifiche ai file" },
    SlashCmd { name: "/fix", args: "", desc: "analizza e risolve l'ultimo comando fallito" },
    SlashCmd { name: "/init", args: "", desc: "crea GIANNI.md con le istruzioni del progetto" },
    SlashCmd { name: "/context", args: "", desc: "quanto contesto stai usando" },
    SlashCmd { name: "/cost", args: "", desc: "token e costi della sessione" },
    SlashCmd { name: "/copy", args: "", desc: "copia l'ultima risposta negli appunti" },
    SlashCmd { name: "/think", args: "", desc: "mostra/nascondi il ragionamento del modello" },
    SlashCmd { name: "/exit", args: "", desc: "esci" },
];

pub fn mode_badge(mode: Mode) -> String {
    match mode {
        Mode::Ask => Style::new().fg(theme::MUTED).paint("● ask"),
        Mode::Edits => Style::new().fg(theme::ACCENT2).bold().paint("✎ edits"),
        Mode::Auto => Style::new().fg(theme::WARN).bold().paint("⚡ auto"),
        Mode::ReadOnly => Style::new().fg(theme::OK).paint("◌ read-only"),
    }
}

fn status_line(agent: &Agent) -> String {
    let cwd = theme::tilde(agent.cwd());
    let branch =
        crate::context::git_root(agent.cwd()).and_then(|r| crate::context::git_branch(&r)).map(|b| format!(" ({b})")).unwrap_or_default();
    let model = agent.cfg.model.rsplit('/').next().unwrap_or(&agent.cfg.model).to_string();
    let used = agent.session.est_tokens() * 100 / agent.context_len().max(1);
    let ctx = if used >= 40 { format!(" · contesto {used}%") } else { String::new() };
    let left = format!("  {}  {}{}", mode_badge(agent.mode), theme::faint(&format!("{model} · {cwd}{branch}")), theme::faint(&ctx));
    let right = theme::faint("shift+tab modalità · / comandi");
    let pad = theme::width().saturating_sub(theme::visible_width(&left) + theme::visible_width(&right) + 1);
    if pad < 2 {
        left
    } else {
        format!("{left}{}{right}", " ".repeat(pad))
    }
}

pub async fn run(agent: &mut Agent, show_banner: bool) -> Outcome {
    if show_banner {
        let room = theme::width().saturating_sub(48).max(30);
        let fit = |t: String| theme::truncate(&t, room);
        let branch = crate::context::git_root(agent.cwd())
            .and_then(|r| crate::context::git_branch(&r))
            .map(|b| format!(" ⎇ {b}"))
            .unwrap_or_default();
        let mut lines =
            vec![theme::muted(&fit(agent.cfg.model.clone())), theme::faint(&fit(format!("{}{branch}", theme::tilde(agent.cwd()))))];
        let n = agent.session.messages.iter().filter(|m| m.role == "user").count();
        if n > 0 {
            let title = agent.session.title.as_deref().map(|t| format!(" · \"{}\"", t.trim())).unwrap_or_default();
            lines.push(theme::paint(
                theme::ACCENT2,
                &fit(format!("↺ riprendo da {n} {}{title}", if n == 1 { "messaggio" } else { "messaggi" })),
            ));
        } else {
            lines.push(theme::faint(&fit("/ comandi · @ file · shift+tab permessi".into())));
        }
        if !crate::context::hook_log().exists() && std::env::var("GIANNI_SHELL_PID").is_err() {
            lines.push(theme::faint(&fit("tip: `gianni setup` per collegare la shell".into())));
        }
        ui::banner(env!("CARGO_PKG_VERSION"), &lines);
    }
    let hist = crate::config::path("history.jsonl");
    crate::config::ensure_dir(&crate::config::home());
    let mut editor = Editor::new(hist, COMMANDS, agent.cwd().to_path_buf());
    let mut pending_shell: Vec<String> = Vec::new();
    loop {
        let mut status = status_line(agent);
        let mode_cell = std::cell::Cell::new(agent.mode);
        let input = {
            let mut cycle = || {
                let m = mode_cell.get().next();
                mode_cell.set(m);
                agent.mode = m;
                status_line(agent)
            };
            // the closure borrows agent mutably only inside the editor call
            editor.read(&mut status, &mut cycle)
        };
        let text = match input {
            Input::Exit => break,
            Input::Submit(t) => t,
        };
        let trimmed = text.trim();
        if let Some(cmd) = trimmed.strip_prefix('!') {
            if let Some(note) = shell_passthrough(cmd.trim(), agent).await {
                pending_shell.push(note);
            }
            continue;
        }
        if trimmed.starts_with('/') && !trimmed.starts_with("//") {
            match slash(agent, trimmed).await {
                Flow::Continue => continue,
                Flow::Exit => break,
                Flow::Prompt(p) => {
                    agent.turn(&p, None).await;
                    ui::blank();
                    continue;
                }
            }
        }
        let mut prompt = text.clone();
        if !pending_shell.is_empty() {
            prompt = format!("{}\n\n{}", pending_shell.join("\n"), prompt);
            pending_shell.clear();
        }
        agent.turn(&prompt, None).await;
        ui::blank();
    }
    agent.save();
    ui::brand::goodbye();
    Outcome::Done
}

enum Flow {
    Continue,
    Exit,
    Prompt(String),
}

async fn slash(agent: &mut Agent, line: &str) -> Flow {
    let (cmd, arg) = match line.split_once(char::is_whitespace) {
        Some((c, a)) => (c, a.trim()),
        None => (line, ""),
    };
    match cmd {
        "/exit" | "/quit" | "/q" => return Flow::Exit,
        "/help" | "/?" => help(),
        "/clear" | "/new" | "/reset" => {
            agent.reset();
            ui::clear_screen();
            ui::success("nuova conversazione");
        }
        "/compact" => match agent.compact(if arg.is_empty() { None } else { Some(arg) }).await {
            Ok((before, after)) => ui::success(&format!(
                "conversazione compattata: {} → {} token",
                theme::human_tokens(before as u64),
                theme::human_tokens(after as u64)
            )),
            Err(e) => ui::error(&e),
        },
        "/model" => {
            let id = if arg.is_empty() { pick_model(&agent.cfg.model) } else { Some(arg.to_string()) };
            if let Some(id) = id {
                agent.cfg.model = id.clone();
                agent.tools_enabled = true;
                let mut c = Config::load();
                c.model = id.clone();
                let _ = c.save();
                ui::success(&format!("modello: {id}"));
            }
        }
        "/mode" | "/permissions" => {
            let m = if arg.is_empty() {
                let modes = [Mode::Ask, Mode::Edits, Mode::Auto, Mode::ReadOnly];
                let opts: Vec<select::Opt> = modes.iter().map(|m| select::Opt::new(format!("{:<10} {}", m.name(), m.describe()))).collect();
                let cur = modes.iter().position(|m| *m == agent.mode).unwrap_or(0);
                match tokio::task::block_in_place(|| select::select(&opts, cur, "invio conferma · esc annulla")) {
                    select::Choice::Pick(i) => Some(modes[i]),
                    _ => None,
                }
            } else {
                Mode::parse(arg)
            };
            match m {
                Some(m) => {
                    agent.mode = m;
                    ui::success(&format!("modalità {}: {}", m.name(), m.describe()));
                }
                None if !arg.is_empty() => ui::error("modalità: ask, edits, auto, read-only"),
                None => {}
            }
        }
        "/yolo" | "/auto" => {
            agent.mode = Mode::Auto;
            ui::success(&format!("modalità auto: {}", Mode::Auto.describe()));
        }
        "/undo" => undo(agent),
        "/fix" => {
            if let Some(p) = fix_prompt(agent).await {
                return Flow::Prompt(p);
            }
        }
        "/init" => return Flow::Prompt(INIT_PROMPT.into()),
        "/context" => context_report(agent),
        "/cost" | "/usage" => {
            let u = &agent.session.usage;
            ui::line(&format!(
                "  {} richieste · ↑ {} token ({} in cache) · ↓ {} token · {}",
                u.requests,
                theme::human_tokens(u.prompt_tokens),
                theme::human_tokens(u.cached_tokens),
                theme::human_tokens(u.completion_tokens),
                if u.cost > 0.0 { format!("${:.4}", u.cost) } else { "costo n/d".into() }
            ));
        }
        "/copy" => {
            if agent.last_answer.is_empty() {
                ui::warn("nessuna risposta da copiare");
            } else {
                copy_osc52(&agent.last_answer);
                ui::success("risposta copiata negli appunti");
            }
        }
        "/think" | "/reasoning" => {
            agent.show_reasoning = !agent.show_reasoning;
            ui::success(if agent.show_reasoning { "mostro il ragionamento" } else { "ragionamento nascosto" });
        }
        _ => {
            ui::error(&format!("comando sconosciuto: {cmd}"));
            ui::hint("/help per la lista dei comandi");
        }
    }
    Flow::Continue
}

const INIT_PROMPT: &str = "Analizza questo progetto (struttura, linguaggi, comandi di build/test/lint, convenzioni di codice, architettura) e crea o aggiorna il file GIANNI.md nella root con istruzioni sintetiche e utili per un agente che ci lavorerà in futuro: comandi esatti, dove sta cosa, convenzioni, insidie. Massimo ~60 righe, niente ovvietà.";

fn help() {
    let rows: Vec<String> = COMMANDS
        .iter()
        .map(|c| {
            let label = if c.args.is_empty() { c.name.to_string() } else { format!("{} {}", c.name, c.args) };
            format!("  {}{}{}", theme::accent(&label), " ".repeat(34usize.saturating_sub(label.chars().count())), theme::muted(c.desc))
        })
        .collect();
    ui::line(&theme::bold("Comandi"));
    for r in rows {
        ui::line(&r);
    }
    ui::blank();
    ui::line(&theme::bold("Scorciatoie"));
    for (k, d) in [
        ("@percorso", "allega un file o una cartella (tab completa)"),
        ("!comando", "esegue un comando di shell; l'output finisce nel prossimo messaggio"),
        ("\\ + invio, alt+invio, ctrl+j", "va a capo"),
        ("shift+tab", "cambia modalità permessi"),
        ("↑ ↓", "cronologia"),
        ("ctrl+c", "interrompe gianni / svuota l'input / esce"),
        ("esc esc", "svuota l'input"),
        ("ctrl+l", "pulisce lo schermo"),
    ] {
        ui::line(&format!("  {}{}{}", theme::accent(k), " ".repeat(34usize.saturating_sub(k.chars().count())), theme::muted(d)));
    }
}

fn pick_model(current: &str) -> Option<String> {
    let mut ids: Vec<(String, String)> = SUGGESTED_MODELS.iter().map(|m| (m.id.to_string(), m.label.to_string())).collect();
    if !ids.iter().any(|(id, _)| id == current) {
        ids.insert(0, (current.to_string(), "attuale".into()));
    }
    let mut opts: Vec<select::Opt> = ids
        .iter()
        .map(|(id, label)| {
            let mark = if id == current { " ✓" } else { "" };
            select::Opt::new(format!("{id}{mark}  ·  {label}"))
        })
        .collect();
    opts.push(select::Opt::with_feedback("Altro id:"));
    let cur = ids.iter().position(|(id, _)| id == current).unwrap_or(0);
    match tokio::task::block_in_place(|| {
        select::select(&opts, cur, "invio conferma · esc annulla · `gianni model search` per cercarne altri")
    }) {
        select::Choice::Pick(i) if i < ids.len() => Some(ids[i].0.clone()),
        select::Choice::Feedback(_, t) => Some(t),
        _ => None,
    }
}

pub fn undo(agent: &mut Agent) {
    let cps = agent.checkpoints();
    let restored = crate::tools::fs::undo_last(&mut cps.lock().unwrap());
    if restored.is_empty() {
        ui::warn("nessuna modifica da annullare");
        return;
    }
    for (path, what) in &restored {
        ui::line(&format!("  {} {} {}", theme::ok("↶"), theme::tilde(std::path::Path::new(path)), theme::faint(what)));
    }
    agent.session.messages.push(crate::session::Message::user(format!(
        "[note] The user reverted your last file changes with /undo: {}. Those edits are no longer on disk.",
        restored.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>().join(", ")
    )));
    agent.session.messages.push(crate::session::Message::assistant("Ok, noted: those changes were reverted."));
    agent.save();
    ui::success(&format!("annullate le modifiche a {} file", restored.len()));
}

fn context_report(agent: &Agent) {
    let sys = agent.system_prompt().len() / 4;
    let tools = crate::tools::definitions().to_string().len() / 4;
    let msgs: usize = agent.session.messages.iter().map(|m| m.est_tokens()).sum();
    let total = sys + tools + msgs;
    let max = agent.context_len();
    let pct = total * 100 / max.max(1);
    let w = 40;
    let filled = (pct * w / 100).min(w);
    let bar = format!(
        "{}{}",
        theme::gradient(&"█".repeat(filled.max(1)), theme::ACCENT, theme::ACCENT2),
        theme::faint(&"░".repeat(w - filled.max(1)))
    );
    ui::line(&format!("  {bar} {pct}% di {}", theme::human_tokens(max as u64)));
    for (k, v) in [("istruzioni + progetto", sys), ("strumenti", tools), ("conversazione", msgs)] {
        ui::line(&format!("  {} {:>8}", theme::muted(&format!("{k:<24}")), theme::human_tokens(v as u64)));
    }
    if agent.session.summary.is_some() {
        ui::hint("la parte più vecchia è riassunta (compattata)");
    }
}

/// Copy to the system clipboard through the terminal (works over SSH).
pub fn copy_osc52(text: &str) {
    use std::io::Write;
    let b64 = base64(text.as_bytes());
    let _ = std::io::stderr().write_all(format!("\x1b]52;c;{b64}\x07").as_bytes());
    let _ = std::io::stderr().flush();
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

async fn shell_passthrough(cmd: &str, agent: &Agent) -> Option<String> {
    if cmd.is_empty() {
        return None;
    }
    use tokio::io::AsyncBufReadExt;
    let (sh, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let mut child = tokio::process::Command::new(sh)
        .args([flag, cmd])
        .current_dir(agent.cwd())
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    for stream in [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stream).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let _ = tx.send(l);
            }
        });
    }
    drop(tx);
    let mut captured = String::new();
    while let Some(l) = rx.recv().await {
        println!("{l}");
        captured.push_str(&l);
        captured.push('\n');
    }
    let status = child.wait().await.ok();
    let code = status.and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_else(|| "?".into());
    if code != "0" {
        ui::line(&theme::err(&format!("exit {code}")));
    }
    Some(format!(
        "<shell_run command=\"{}\" exit_code=\"{code}\">\n{}\n</shell_run>",
        cmd.replace('"', "'"),
        crate::tools::clip(captured.trim_end(), 20_000)
    ))
}

/// Build the prompt for `gianni fix`: reruns the last failed command to capture its output.
pub async fn fix_prompt(agent: &Agent) -> Option<String> {
    let (cmds, from_hook) = crate::context::recent_commands(50);
    let candidates: Vec<&crate::context::ShellCmd> = cmds
        .iter()
        .rev()
        .filter(|c| {
            let first = c.cmd.split_whitespace().next().unwrap_or("");
            first != "gianni" && !first.ends_with("/gianni") && !matches!(first, "clear" | "cd" | "ls" | "exit")
        })
        .collect();
    let target = candidates.iter().find(|c| c.exit.is_some_and(|e| e != 0)).or(candidates.first()).copied()?.clone();
    let failed_note = match target.exit {
        Some(0) => " (exit 0)".to_string(),
        Some(n) => format!(" (exit {n})"),
        None => String::new(),
    };
    ui::line(&format!("{} {}{}", theme::accent("◆"), theme::bold(&target.cmd), theme::faint(&failed_note)));
    if !from_hook {
        ui::hint("letto dalla history della shell: con `gianni setup` avrei anche exit code e cartella");
    }
    let rerun = if agent.can_prompt {
        let opts = [
            select::Opt::new("Rieseguilo e analizza l'output"),
            select::Opt::new("Analizza senza rieseguire"),
            select::Opt::new("Annulla"),
        ];
        match tokio::task::block_in_place(|| select::select(&opts, 0, "rieseguire permette di vedere l'errore esatto")) {
            select::Choice::Pick(0) => true,
            select::Choice::Pick(1) => false,
            _ => return None,
        }
    } else {
        false
    };
    let mut output = String::new();
    if rerun {
        let cwd = target.cwd.clone().unwrap_or_else(|| agent.cwd().display().to_string());
        let ctx = crate::tools::Ctx {
            cwd: agent.cwd().to_path_buf(),
            turn: 0,
            checkpoints: Default::default(),
            todos: Default::default(),
            live: true,
        };
        ui::spinner::start("Rieseguo il comando");
        let out = crate::tools::shell::run_command(&serde_json::json!({"command": target.cmd, "cwd": cwd, "timeout": 180}), &ctx).await;
        ui::spinner::stop();
        ui::tool_result(out.ok, &out.summary, &out.preview);
        output = out.content;
    }
    let mut p = format!("Il comando `{}`{} non funziona come dovrebbe.", target.cmd, failed_note);
    if !output.is_empty() {
        p.push_str(&format!(" L'ho rieseguito, ecco l'output:\n```\n{}\n```", crate::tools::clip(&output, 30_000)));
    }
    p.push_str("\nTrova la causa e sistemala (se serve modifica file o esegui comandi), poi verifica che ora funzioni. Spiegami in breve cosa non andava.");
    Some(p)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_encodes() {
        assert_eq!(super::base64(b"ciao"), "Y2lhbw==");
        assert_eq!(super::base64(b"abc"), "YWJj");
    }
}
