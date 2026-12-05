//! Interactive chat: input box, slash commands, `!shell` passthrough.

use crate::agent::{Agent, Outcome};
use crate::config::{Config, Mode};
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
    SlashCmd { name: "/settings", args: "", desc: "impostazioni con anteprima live" },
    SlashCmd { name: "/theme", args: "[nome]", desc: "cambia tema (mediterraneo, amalfi, vesuvio, laguna, latte, carbone)" },
    SlashCmd { name: "/status", args: "", desc: "modello, contesto, spesa e impostazioni a colpo d'occhio" },
    SlashCmd { name: "/context", args: "", desc: "quanto contesto stai usando" },
    SlashCmd { name: "/cost", args: "", desc: "spesa: sessione, modelli, credito del provider" },
    SlashCmd { name: "/budget", args: "[$|off]", desc: "tetto di spesa per questa sessione" },
    SlashCmd { name: "/autocompact", args: "[%|off]", desc: "soglia di compattazione automatica" },
    SlashCmd { name: "/privacy", args: "", desc: "cosa vede il modello e quali segreti restano sul tuo computer" },
    SlashCmd { name: "/resume", args: "", desc: "riprendi una conversazione precedente" },
    SlashCmd { name: "/copy", args: "", desc: "copia l'ultima risposta negli appunti" },
    SlashCmd { name: "/think", args: "", desc: "mostra/nascondi il ragionamento del modello" },
    SlashCmd { name: "/exit", args: "", desc: "esci" },
];

pub fn mode_badge(mode: Mode) -> String {
    match mode {
        Mode::Ask => Style::new().fg(theme::pal().muted).paint("● ask"),
        Mode::Edits => Style::new().fg(theme::pal().accent2).bold().paint("✎ edits"),
        Mode::Auto => Style::new().fg(theme::pal().warn).bold().paint("⚡ auto"),
        Mode::ReadOnly => Style::new().fg(theme::pal().ok).paint("◌ read-only"),
    }
}

fn status_line(agent: &Agent) -> String {
    let width = theme::width();
    let p = theme::pal();
    let model = agent.cfg.model.rsplit('/').next().unwrap_or(&agent.cfg.model).to_string();
    // right: context meter, tokens, spend, credit
    let used = agent.context_used();
    let max = agent.context_len();
    let frac = used as f32 / max.max(1) as f32;
    let mut right = vec![format!(
        "{} {}",
        ui::brand::meter(frac, 8),
        theme::faint(&format!("{}/{}", theme::human_tokens(used as u64), theme::human_tokens(max as u64)))
    )];
    let spent = agent.session.usage.cost;
    if spent > 0.0 {
        let est = if agent.provider().reports_cost() { "" } else { "~" };
        right.push(theme::paint(p.accent2, &format!("{est}{}", crate::billing::money(spent))));
    } else if agent.provider().is_free() {
        right.push(theme::faint("gratis"));
    }
    if let Some(acc) = crate::billing::account() {
        if let Some(rem) = acc.remaining() {
            let low = acc.budget().is_some_and(|b| b > 0.0 && rem / b < 0.15) || rem < 1.0;
            let txt = format!("credito {}", crate::billing::money(rem));
            right.push(if low { theme::warn(&txt) } else { theme::faint(&txt) });
        }
    }
    let right = right.join(&theme::faint(" · "));
    let cwd = theme::tilde(agent.cwd());
    let branch =
        crate::context::git_root(agent.cwd()).and_then(|r| crate::context::git_branch(&r)).map(|b| format!(" ({b})")).unwrap_or_default();
    let full = format!("  {}  {}", mode_badge(agent.mode), theme::faint(&format!("{model} · {cwd}{branch}")));
    let short = format!("  {}  {}", mode_badge(agent.mode), theme::faint(&model));
    let rw = theme::visible_width(&right);
    for left in [full, short] {
        let lw = theme::visible_width(&left);
        if lw + rw + 3 <= width {
            return format!("{left}{}{right}", " ".repeat(width - lw - rw - 1));
        }
    }
    format!("  {}  {}", mode_badge(agent.mode), right)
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
                theme::pal().accent2,
                &fit(format!("↺ riprendo da {n} {}{title}", if n == 1 { "messaggio" } else { "messaggi" })),
            ));
        } else {
            lines.push(theme::faint(&fit("/ comandi · @ file · shift+tab permessi".into())));
        }
        if let Some(v) = crate::update::available() {
            lines.push(theme::paint(theme::pal().accent2, &fit(format!("↑ gianni {v} è disponibile · gianni update"))));
        } else if !crate::context::hook_log().exists() && std::env::var("GIANNI_SHELL_PID").is_err() {
            lines.push(theme::with_code(&fit("tip: `gianni setup` per collegare la shell".into()), theme::faint));
        }
        ui::banner(env!("CARGO_PKG_VERSION"), &lines);
    }
    crate::billing::refresh_bg(&agent.client, 60);
    crate::update::check_in_background();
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
            // `/model kimi` opens the picker already filtered; an exact id is used as is
            let exact =
                !arg.is_empty() && (crate::models::lookup(arg).is_some_and(|m| m.id == arg) || crate::models::load().models.is_empty());
            let id = if exact { Some(arg.to_string()) } else { pick_model_query(&agent.cfg.model, arg) };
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
        "/privacy" | "/segreti" => privacy_report(agent).await,
        "/cost" | "/usage" | "/spesa" => cost_report(agent).await,
        "/status" => status_report(agent).await,
        "/settings" | "/config" | "/impostazioni" => open_settings(agent, None),
        "/theme" | "/tema" => {
            if arg.is_empty() {
                open_settings(agent, Some("theme"));
            } else {
                apply_setting(agent, "theme", arg);
            }
        }
        "/autocompact" => {
            if arg.is_empty() {
                let cur = agent.cfg.auto_compact;
                ui::info(&if cur == 0 {
                    "compattazione automatica disattivata · /autocompact 70 per attivarla".to_string()
                } else {
                    format!("compatto da solo oltre il {cur}% del contesto · /autocompact <10-95|off>")
                });
            } else {
                apply_setting(agent, "autoCompact", arg);
            }
        }
        "/budget" => {
            if arg.is_empty() {
                let spent = agent.session.usage.cost;
                match agent.budget {
                    Some(b) => ui::line(&format!(
                        "  {} {} di {} · /budget <importo|off>",
                        ui::brand::meter((spent / b) as f32, 16),
                        crate::billing::money(spent),
                        crate::billing::money(b)
                    )),
                    None => ui::info(&format!("nessun budget · spesi {} · /budget 2 per fermarti a $2", crate::billing::money(spent))),
                }
            } else {
                let v = arg.trim_start_matches('$');
                if v == "off" || v == "0" {
                    agent.budget = None;
                    ui::success("budget rimosso");
                } else if let Ok(b) = v.parse::<f64>() {
                    agent.budget = Some(b.max(0.01));
                    ui::success(&format!("budget della sessione: {} (ti chiedo conferma quando lo superi)", crate::billing::money(b)));
                    ui::hint("per tutte le sessioni: gianni config set budget <importo>");
                } else {
                    ui::error("importo non valido, es. /budget 1.5");
                }
            }
        }
        "/resume" | "/sessions" => resume(agent),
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
        ("↑ ↓", "cronologia · nei menu: scegli (pagsu/paggiù per saltare)"),
        ("/model, /resume", "scrivi subito per cercare: filtra mentre digiti"),
        ("/model kimi", "apre la scelta già filtrata"),
        (" comando (con spazio)", "nella shell: non finisce nel contesto di gianni"),
        ("ctrl+c", "interrompe gianni / svuota l'input / esce"),
        ("esc esc", "svuota l'input"),
        ("ctrl+l", "pulisce lo schermo"),
    ] {
        ui::line(&format!("  {}{}{}", theme::accent(k), " ".repeat(34usize.saturating_sub(k.chars().count())), theme::muted(d)));
    }
}

/// Model picker: curated + live catalog (newest per provider, free ones),
/// with an inline search.
pub fn pick_model(current: &str) -> Option<String> {
    pick_model_query(current, "")
}

/// The model picker, optionally opened with a search already typed.
pub fn pick_model_query(current: &str, query: &str) -> Option<String> {
    let row = |p: crate::models::Pick| select::Row { id: p.id, label: p.label, hint: p.hint };
    let base: Vec<select::Row> = crate::models::recommended(current).into_iter().map(row).collect();
    let total = crate::models::load().models.len();
    let title = if total > 0 { format!("modello · {total} nel catalogo") } else { "modello".to_string() };
    let search = |q: &str| crate::models::search(q, 60).into_iter().map(row).collect::<Vec<_>>();
    let cur = (!current.is_empty()).then_some(current);
    tokio::task::block_in_place(|| select::search_select(&title, &base, cur, &search, true, query))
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

fn row(k: &str, v: String) {
    ui::line(&format!("  {}{v}", theme::muted(&format!("{k:<24}"))));
}

fn heading(t: &str) {
    ui::line(&format!("  {}", Style::new().fg(theme::pal().accent).bold().paint(&t.to_uppercase())));
}

async fn privacy_report(agent: &Agent) {
    ui::blank();
    heading("privacy");
    let hook = std::env::var("GIANNI_SHELL_PID").is_ok_and(|v| !v.is_empty());
    let lines = agent.cfg.history_lines;
    let history = if !agent.include_history || lines == 0 {
        theme::muted("disattivata")
    } else if hook {
        format!("ultimi {lines} comandi del terminale · testo, exit code e cartella · {}", theme::faint("mai l'output"))
    } else {
        format!("ultimi {lines} comandi dalla history della shell · {}", theme::faint("mai l'output"))
    };
    row("comandi della shell", history);
    row("segreti oscurati", format!("{} da quando hai aperto gianni", theme::accent(&crate::privacy::total().to_string())));
    let env = crate::privacy::protected_env();
    row(
        "variabili protette",
        if env.is_empty() {
            theme::muted("nessuna chiave nell'ambiente")
        } else {
            format!("{} {}", theme::truncate(&env.join(", "), theme::width().saturating_sub(40)), theme::faint("(il valore non parte mai)"))
        },
    );
    row("file con conferma", theme::muted(".env*, ~/.ssh, ~/.aws, ~/.kube, *.pem, *.key, .netrc, .npmrc, credentials…"));
    row("comandi con conferma", theme::muted("env, printenv, export -p, echo $SEGRETO, cat .env, gh auth token…"));
    ui::blank();
    heading("cosa vede il modello al prossimo messaggio");
    let (block, _) = crate::context::turn_context(
        agent.cwd(),
        agent.cfg.history_lines,
        agent.session.shell_seen,
        agent.session.messages.is_empty(),
        agent.include_history,
    )
    .await;
    let (block, _) = crate::privacy::redact(&block);
    let w = theme::width().saturating_sub(6);
    for l in block.lines() {
        let l = theme::truncate(l, w);
        let shown: String = l
            .split_inclusive(']')
            .map(|part| match part.find("[REDACTED:") {
                Some(i) => format!("{}{}", theme::muted(&part[..i]), theme::ok(&format!("🔒{}", &part[i..]))),
                None => theme::muted(part),
            })
            .collect();
        ui::line(&format!("  {} {shown}", theme::faint("│")));
    }
    ui::blank();
    ui::hint("i segreti partono come [REDACTED:…] e tornano veri solo sul tuo disco");
    ui::hint("un comando preceduto da uno spazio resta fuori · historyLines 0 in /settings");
}

fn context_report(agent: &Agent) {
    let overhead = agent.overhead_tokens();
    let msgs: usize = agent.session.messages.iter().map(|m| m.est_tokens()).sum();
    let summary = agent.session.summary.as_ref().map(|s| s.len() / 4).unwrap_or(0);
    let used = agent.context_used();
    let max = agent.context_len();
    let frac = used as f32 / max.max(1) as f32;
    heading("Contesto");
    ui::line(&format!(
        "  {} {} {}",
        ui::brand::meter(frac, 36),
        theme::bold(&format!("{}%", (frac * 100.0).round())),
        theme::faint(&format!("{} di {} token", theme::human_tokens(used as u64), theme::human_tokens(max as u64)))
    ));
    if agent.cfg.auto_compact > 0 {
        let at = agent.cfg.auto_compact as usize;
        let pos = (36 * at / 100).min(35);
        ui::line(&format!("  {}{} {}", " ".repeat(pos), theme::accent("▲"), theme::faint(&format!("compattazione automatica al {at}%"))));
    }
    row("istruzioni + strumenti", theme::human_tokens(overhead as u64));
    row("conversazione", format!("{} · {} messaggi", theme::human_tokens(msgs as u64), agent.session.messages.len()));
    if summary > 0 {
        row("riassunto", format!("{} (la parte più vecchia è compattata)", theme::human_tokens(summary as u64)));
    }
    if agent.session.context_tokens > 0 {
        ui::hint("misura reale dall'ultima richiesta al modello");
    } else {
        ui::hint("stima: il valore esatto arriva con la prossima risposta");
    }
    ui::hint("/compact [focus] per liberare spazio · /autocompact <%> per la soglia");
}

async fn cost_report(agent: &Agent) {
    let u = &agent.session.usage;
    let prov = agent.provider();
    let est = if prov.reports_cost() { "" } else { "~" };
    heading("Spesa");
    row(
        "questa sessione",
        format!(
            "{}  {}",
            theme::bold(&format!("{est}{}", crate::billing::money(u.cost))),
            theme::faint(&format!(
                "{} · ↑ {} (cache {}%) · ↓ {}",
                theme::n_of(u.requests as usize, "richiesta", "richieste"),
                theme::human_tokens(u.prompt_tokens),
                u.cached_tokens * 100 / u.prompt_tokens.max(1),
                theme::human_tokens(u.completion_tokens)
            ))
        ),
    );
    if agent.last_turn_usage.requests > 0 {
        row("ultima risposta", format!("{est}{}", crate::billing::money(agent.last_turn_usage.cost)));
    }
    if agent.session.by_model.len() > 1 || agent.session.by_model.keys().any(|k| *k != agent.cfg.model) {
        for (m, mu) in &agent.session.by_model {
            row(
                &format!("  {}", theme::truncate(m.rsplit('/').next().unwrap_or(m), 20)),
                format!(
                    "{est}{} {}",
                    crate::billing::money(mu.cost),
                    theme::faint(&format!("· {}", theme::n_of(mu.requests as usize, "richiesta", "richieste")))
                ),
            );
        }
    }
    if let Some(b) = agent.budget {
        row(
            "budget",
            format!("{} {} di {}", ui::brand::meter((u.cost / b) as f32, 12), crate::billing::money(u.cost), crate::billing::money(b)),
        );
    }
    if let Some(m) = crate::models::lookup(&agent.cfg.model) {
        row(
            "prezzo modello",
            format!("${:.2} in · ${:.2} out {}", m.prompt_price, m.completion_price, theme::faint("per milione di token")),
        );
    }
    ui::blank();
    heading(prov.name());
    match prov {
        crate::billing::Provider::OpenRouter => {
            ui::spinner::start("Chiedo il saldo a OpenRouter");
            let acc = crate::billing::fetch(&agent.client).await;
            ui::spinner::stop();
            match acc {
                Some(a) => {
                    let mut spent = vec![];
                    for (k, v) in [("oggi", a.daily), ("settimana", a.weekly), ("mese", a.monthly)] {
                        if let Some(v) = v {
                            spent.push(format!("{k} {}", crate::billing::money(v)));
                        }
                    }
                    spent.push(format!("totale {}", crate::billing::money(a.usage)));
                    row("spesa con questa key", spent.join(theme::faint(" · ").as_str()));
                    if let (Some(rem), Some(tot)) = (a.remaining(), a.budget()) {
                        let used = 1.0 - (rem / tot.max(1e-9)) as f32;
                        row(
                            if a.limit.is_some() { "limite della key" } else { "credito" },
                            format!(
                                "{} {} {}",
                                ui::brand::meter(used, 16),
                                theme::bold(&crate::billing::money(rem)),
                                theme::faint(&format!("rimasti di {}", crate::billing::money(tot)))
                            ),
                        );
                    } else if let Some(rem) = a.remaining() {
                        row("credito", theme::bold(&crate::billing::money(rem)));
                    }
                    if a.free_tier {
                        ui::hint("account free tier: i modelli :free hanno limiti giornalieri");
                    }
                }
                None => ui::hint("saldo non disponibile (key senza permessi o rete assente)"),
            }
        }
        crate::billing::Provider::Local => ui::hint("modello locale: nessun costo"),
        _ => ui::hint("questo provider non riporta i costi: stima dai prezzi in cache (`gianni model list`)"),
    }
}

async fn status_report(agent: &Agent) {
    let p = theme::pal();
    heading("Stato");
    row("modello", format!("{} {}", agent.cfg.model, theme::faint(&format!("· {}", agent.provider().name()))));
    row("permessi", format!("{} {}", mode_badge(agent.mode), theme::faint(agent.mode.describe())));
    let used = agent.context_used();
    let max = agent.context_len();
    row(
        "contesto",
        format!(
            "{} {}",
            ui::brand::meter(used as f32 / max.max(1) as f32, 16),
            theme::faint(&format!("{}/{} token", theme::human_tokens(used as u64), theme::human_tokens(max as u64)))
        ),
    );
    row("auto-compattazione", if agent.cfg.auto_compact == 0 { "off".into() } else { format!("al {}%", agent.cfg.auto_compact) });
    let est = if agent.provider().reports_cost() { "" } else { "~" };
    let mut spend = format!("{est}{}", crate::billing::money(agent.session.usage.cost));
    if let Some(b) = agent.budget {
        spend.push_str(&theme::faint(&format!(" di {}", crate::billing::money(b))));
    }
    if let Some(rem) = crate::billing::account().and_then(|a| a.remaining()) {
        spend.push_str(&theme::faint(&format!(" · credito {}", crate::billing::money(rem))));
    }
    row("spesa", spend);
    let n = agent.session.messages.iter().filter(|m| m.role == "user").count();
    row(
        "sessione",
        format!(
            "{} {}",
            agent.session.title.as_deref().unwrap_or("(nuova)"),
            theme::faint(&format!("· {n} messaggi · {}", agent.session.id))
        ),
    );
    row("cartella", theme::tilde(agent.cwd()));
    let prefs = theme::prefs();
    row(
        "aspetto",
        format!(
            "{} {}",
            ui::brand::swatch(&p, 10),
            theme::faint(&format!(
                "{} · banner {} · spinner {} · animazioni {}",
                p.name,
                prefs.banner,
                prefs.spinner,
                if prefs.animations { "sì" } else { "no" }
            ))
        ),
    );
    if !crate::context::hook_log().exists() {
        ui::hint("shell non collegata: `gianni setup` per dare a gianni exit code e cartelle dei tuoi comandi");
    }
}

/// Apply one setting to the running agent and persist it.
fn apply_setting(agent: &mut Agent, key: &str, value: &str) {
    match agent.cfg.set(key, value) {
        Ok(msg) => {
            let mut disk = Config::load();
            let _ = disk.set(key, value);
            let _ = disk.save();
            sync_runtime(agent, key);
            ui::success(&msg);
        }
        Err(e) => ui::error(&e),
    }
}

/// Mirror config changes that the agent keeps in its own fields.
fn sync_runtime(agent: &mut Agent, key: &str) {
    match key {
        "mode" => agent.mode = agent.cfg.permissions.mode,
        "showReasoning" => agent.show_reasoning = agent.cfg.show_reasoning,
        "budget" => agent.budget = agent.cfg.budget,
        _ => {}
    }
    agent.cfg.ui.apply();
}

fn open_settings(agent: &mut Agent, focus: Option<&str>) {
    let changes = tokio::task::block_in_place(|| crate::settings::run(&mut agent.cfg, focus));
    if changes.is_empty() {
        return;
    }
    let mut disk = Config::load();
    for (k, v) in &changes {
        let _ = disk.set(k, v);
        sync_runtime(agent, k);
    }
    match disk.save() {
        Ok(()) => ui::success(&format!("salvato: {}", changes.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", "))),
        Err(e) => ui::error(&format!("impossibile salvare la configurazione: {e}")),
    }
}

fn resume(agent: &mut Agent) {
    let cwd = agent.cwd().display().to_string();
    let mut list: Vec<crate::session::Session> = crate::session::Session::list()
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.id != agent.session.id && s.messages.iter().any(|m| m.role == "user"))
        .collect();
    // this folder first
    list.sort_by_key(|s| (s.cwd != cwd, std::cmp::Reverse(s.updated)));
    if list.is_empty() {
        ui::info("nessun'altra conversazione salvata");
        return;
    }
    let now = crate::session::now();
    let rows: Vec<(select::Row, String)> = list
        .iter()
        .map(|s| {
            let ago = theme::human_duration(std::time::Duration::from_secs((now - s.updated).max(0) as u64));
            let n = s.messages.iter().filter(|m| m.role == "user").count();
            let place = if s.cwd == cwd { "qui".to_string() } else { theme::tilde(std::path::Path::new(&s.cwd)) };
            let title = s.title.clone().unwrap_or_else(|| "(senza titolo)".into());
            let hay = format!("{title} {}", s.cwd).to_lowercase();
            (select::Row { id: s.id.clone(), label: theme::truncate(&title, 60), hint: format!("{ago} fa · {n} msg · {place}") }, hay)
        })
        .collect();
    let base: Vec<select::Row> = rows.iter().take(30).map(|(r, _)| r.clone()).collect();
    let search = |q: &str| {
        let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
        rows.iter().filter(|(_, hay)| words.iter().all(|w| hay.contains(w.as_str()))).map(|(r, _)| r.clone()).take(60).collect::<Vec<_>>()
    };
    let title = format!("conversazioni · {}", list.len());
    let Some(id) = tokio::task::block_in_place(|| select::search_select(&title, &base, None, &search, false, "")) else { return };
    let Some(pick) = list.iter().position(|s| s.id == id) else { return };
    agent.save();
    let chosen = list.swap_remove(pick);
    agent.session = chosen;
    agent.session.repair();
    *agent.checkpoints().lock().unwrap() = agent.session.checkpoints.clone();
    let n = agent.session.messages.iter().filter(|m| m.role == "user").count();
    ui::success(&format!("↺ ripreso \"{}\" ({n} messaggi)", agent.session.title.as_deref().unwrap_or("conversazione")));
    if let Some(last) = agent.session.messages.iter().rev().find(|m| m.role == "assistant" && !m.content.trim().is_empty()) {
        for l in last.content.lines().filter(|l| !l.trim().is_empty()).take(3) {
            ui::hint(&theme::truncate(l, theme::width().saturating_sub(6)));
        }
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
