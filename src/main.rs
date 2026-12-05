//! gianni — a fast, genuinely useful AI agent for your terminal.

mod agent;
mod api;
mod billing;
mod config;
mod context;
mod models;
mod permissions;
mod privacy;
mod repl;
mod session;
mod settings;
mod shellhook;
mod tools;
mod ui;
mod update;

use agent::{Agent, Outcome};
use config::{Config, Mode};
use session::Session;
use std::io::Read;
use ui::{select, theme, theme::Style};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
struct Opts {
    model: Option<String>,
    mode: Option<Mode>,
    new: bool,
    cont: bool,
    interactive: bool,
    no_history: bool,
    help: bool,
    version: bool,
    words: Vec<String>,
}

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut args = std::env::args().skip(1);
    let mut only_words = false;
    while let Some(a) = args.next() {
        if only_words {
            o.words.push(a);
            continue;
        }
        match a.as_str() {
            "--" => only_words = true,
            "-m" | "--model" => o.model = Some(args.next().ok_or("--model richiede un id")?),
            "--mode" => {
                let v = args.next().ok_or("--mode richiede un valore")?;
                o.mode = Some(Mode::parse(&v).ok_or("mode: ask, edits, auto, read-only")?);
            }
            "-y" | "--yes" | "--yolo" | "--auto" => o.mode = Some(Mode::Auto),
            "-e" | "--edits" => o.mode = Some(Mode::Edits),
            "-r" | "--read-only" | "--readonly" => o.mode = Some(Mode::ReadOnly),
            "-n" | "--new" => o.new = true,
            "-c" | "--continue" => o.cont = true,
            "-i" | "--interactive" => o.interactive = true,
            "--no-history" => o.no_history = true,
            "-h" | "--help" => o.help = true,
            "-v" | "-V" | "--version" => o.version = true,
            s if s.starts_with("--model=") => o.model = Some(s[8..].to_string()),
            s if s.starts_with("--mode=") => o.mode = Some(Mode::parse(&s[7..]).ok_or("mode: ask, edits, auto, read-only")?),
            s if s.starts_with('-') && s.len() > 1 && o.words.is_empty() && !s.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) => {
                return Err(format!("opzione sconosciuta: {s} (gianni --help)"));
            }
            _ => o.words.push(a),
        }
    }
    Ok(o)
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("tokio runtime");
    let code = rt.block_on(async_main());
    ui::restore_terminal();
    rt.shutdown_timeout(std::time::Duration::from_millis(100));
    std::process::exit(code);
}

async fn async_main() -> i32 {
    std::panic::set_hook(Box::new(|info| {
        ui::restore_terminal();
        eprintln!("\n{} gianni è crashato: {info}", theme::err("✗"));
        eprintln!("  segnala il problema su https://github.com/emqnuele/gianni-cli/issues");
    }));
    Config::effective().ui.apply();
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            ui::error(&e);
            return 2;
        }
    };
    if opts.version {
        println!("gianni {VERSION}");
        return 0;
    }
    if opts.help {
        help();
        return 0;
    }
    let words: Vec<&str> = opts.words.iter().map(|s| s.as_str()).collect();
    if let Some(code) = subcommand(&words).await {
        return code;
    }
    agent_main(opts).await
}

/// Returns Some(exit code) when the words form a known command.
async fn subcommand(w: &[&str]) -> Option<i32> {
    let ok = |r: Result<(), String>| match r {
        Ok(()) => 0,
        Err(e) => {
            ui::error(&e);
            1
        }
    };
    Some(match w {
        ["help"] => {
            help();
            0
        }
        ["version"] => {
            println!("gianni {VERSION}");
            0
        }
        ["model"] => {
            let cfg = Config::effective();
            println!("{}", cfg.model);
            0
        }
        ["model", "list"] | ["models"] => {
            model_list().await;
            0
        }
        ["model", "set", id] => ok(set_model(id).await),
        ["model", "pick"] | ["model", "scegli"] => {
            let mut cfg = Config::effective();
            fresh_catalog(&cfg).await;
            if let Some(id) = repl::pick_model(&cfg.model) {
                cfg.model = id;
                let mut saved = Config::load();
                saved.model = cfg.model.clone();
                let _ = saved.save();
                ui::success(&format!("modello: {}", cfg.model));
            }
            0
        }
        ["model", "search", q @ ..] if !q.is_empty() => ok(model_search(&q.join(" ")).await),
        ["model", "search"] => ok(model_search("").await),
        ["key"] | ["key", "status"] => {
            key_status();
            0
        }
        ["key", "set"] => ok(key_set(None)),
        ["key", "set", k] => ok(key_set(Some(k))),
        ["key", "unset" | "remove" | "delete"] => {
            let mut c = Config::load();
            c.api_key = None;
            ok(c.save().map_err(|e| e.to_string()).map(|_| ui::success("API key rimossa")))
        }
        ["config"] => {
            config_show();
            0
        }
        ["config", "path"] => {
            println!("{}", Config::file().display());
            0
        }
        ["config", "get", k] => {
            let v = serde_json::to_value(Config::load()).unwrap_or_default();
            let key = k.replace("permission.", "permissions.");
            let found = key.split('.').try_fold(&v, |acc, part| acc.get(part));
            match found {
                Some(val) if *k != "apiKey" => println!("{}", val.as_str().map(String::from).unwrap_or_else(|| val.to_string())),
                _ => {
                    ui::error(&format!("chiave non trovata: {k}"));
                    return Some(1);
                }
            }
            0
        }
        ["config", "set", k, v @ ..] if !v.is_empty() => {
            let mut c = Config::load();
            ok(c.set(k, &v.join(" ")).and_then(|msg| {
                c.save().map_err(|e| e.to_string())?;
                ui::success(&if k.to_lowercase().contains("key") { "API key salvata".into() } else { msg });
                Ok(())
            }))
        }
        ["init"] => {
            let sh = shellhook::detect_shell();
            match shellhook::script(&sh) {
                Some(s) if !theme::caps().stdout_tty => print!("{s}"),
                _ => {
                    ui::line(&format!(
                        "Aggiungi questa riga al file di configurazione della shell ({}):",
                        theme::tilde(&shellhook::rc_file(&sh).unwrap_or_default())
                    ));
                    ui::line(&format!("  {}", theme::accent(&shellhook::init_line(&sh))));
                    ui::hint("oppure esegui `gianni setup` e lo faccio io");
                }
            }
            0
        }
        ["init", sh] => match shellhook::script(sh) {
            Some(s) => {
                print!("{s}");
                0
            }
            None => {
                ui::error(&format!("shell non supportata: {sh} (zsh, bash, fish)"));
                1
            }
        },
        ["setup"] => ok(setup().await),
        ["undo"] => {
            let cfg = Config::effective();
            let cwd = std::env::current_dir().unwrap_or_default();
            let session = Session::for_terminal(&cwd.display().to_string());
            let mut agent = Agent::new(cfg, session, Mode::Ask, &cwd);
            repl::undo(&mut agent);
            0
        }
        ["reset"] | ["clear"] | ["new"] => {
            Session::forget_terminal();
            ui::success("conversazione azzerata: il prossimo messaggio parte da zero");
            0
        }
        ["settings"] | ["impostazioni"] => {
            let mut cfg = Config::load();
            if !theme::interactive() {
                ui::error("serve un terminale interattivo (oppure: gianni config set <chiave> <valore>)");
                return Some(1);
            }
            let changes = crate::settings::run(&mut cfg, None);
            if !changes.is_empty() {
                return Some(ok(cfg.save().map_err(|e| e.to_string()).map(|_| ui::success("impostazioni salvate"))));
            }
            0
        }
        ["theme"] | ["tema"] => {
            let cur = Config::load().ui.theme;
            for p in theme::PALETTES {
                let mark = if p.name == cur { theme::accent(" ◆") } else { "  ".into() };
                ui::line(&format!("{mark} {} {:<14}{}", ui::brand::swatch(p, 18), p.name, theme::faint(p.blurb)));
            }
            ui::hint("gianni theme <nome> · anteprima live con gianni settings");
            0
        }
        ["theme", name] | ["tema", name] => {
            let mut c = Config::load();
            let r = c.set("theme", name).and_then(|m| c.save().map(|_| m).map_err(|e| e.to_string()));
            ok(r.map(|m| {
                c.ui.apply();
                ui::success(&m)
            }))
        }
        ["cost"] | ["credit"] | ["credito"] | ["spesa"] => {
            let cfg = Config::effective();
            let client = api::Client::new(&cfg.base_url, cfg.api_key.as_deref().unwrap_or(""));
            if billing::Provider::of(&cfg.base_url) != billing::Provider::OpenRouter {
                ui::info("il saldo è disponibile solo con OpenRouter");
                return Some(0);
            }
            match billing::fetch(&client).await {
                Some(a) => {
                    let parts: Vec<String> = [("oggi", a.daily), ("settimana", a.weekly), ("mese", a.monthly), ("totale", Some(a.usage))]
                        .iter()
                        .filter_map(|(k, v)| v.map(|v| format!("{k} {}", billing::money(v))))
                        .collect();
                    ui::line(&format!("  {} {}", theme::muted("spesa"), parts.join(" · ")));
                    if let (Some(rem), Some(tot)) = (a.remaining(), a.budget()) {
                        ui::line(&format!(
                            "  {} {} {} {}",
                            theme::muted("credito"),
                            ui::brand::meter(1.0 - (rem / tot.max(1e-9)) as f32, 20),
                            theme::bold(&billing::money(rem)),
                            theme::faint(&format!("di {}", billing::money(tot)))
                        ));
                    }
                    0
                }
                None => {
                    ui::error("impossibile leggere il saldo (key valida?)");
                    1
                }
            }
        }
        ["update"] | ["upgrade"] | ["aggiorna"] => ok(update::run(false).await),
        ["update", "--force"] => ok(update::run(true).await),
        ["sessions"] => {
            sessions();
            0
        }
        _ => return None,
    })
}

async fn agent_main(opts: Opts) -> i32 {
    let mut cfg = Config::effective();
    if let Some(m) = &opts.model {
        cfg.model = m.clone();
    }
    if cfg.api_key.as_deref().is_none_or(|k| k.trim().is_empty()) && !onboarding(&mut cfg).await {
        return 1;
    }
    if cfg.model.is_empty() && !choose_default_model(&mut cfg).await {
        return 1;
    }

    let mut stdin_data = None;
    if !theme::caps().stdin_tty {
        let mut buf = Vec::new();
        let _ = std::io::stdin().take(4 * 1024 * 1024).read_to_end(&mut buf);
        let s = String::from_utf8_lossy(&buf).to_string();
        if !s.trim().is_empty() {
            stdin_data = Some(s);
        }
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let cwd_s = cwd.display().to_string();
    let session = if opts.new {
        Session::forget_terminal();
        Session::new(&cwd_s)
    } else if opts.cont {
        Session::most_recent().unwrap_or_else(|| Session::new(&cwd_s))
    } else {
        Session::for_terminal(&cwd_s)
    };
    let mode = opts.mode.unwrap_or(cfg.permissions.mode);
    shellhook::trim_log();
    ui::highlight::preload();
    agent::install_signal_handler();

    let mut agent = Agent::new(cfg, session, mode, &cwd);
    agent.include_history = !opts.no_history;
    if models::is_stale() {
        let c = agent.client.clone();
        tokio::spawn(async move {
            let _ = models::refresh(&c).await;
        });
    }

    let mut prompt = opts.words.join(" ");
    if prompt.trim().is_empty() && stdin_data.is_some() {
        prompt = "Analizza l'input che ti ho passato (stdin) e dimmi cosa è importante.".into();
    }
    if prompt.trim().is_empty() {
        if !theme::interactive() || crossterm::terminal::size().is_err() {
            ui::error("nessuna domanda. Uso: gianni \"<domanda>\"  (oppure avvialo in un terminale per la chat)");
            return 2;
        }
        repl::run(&mut agent, true).await;
        return 0;
    }

    let out = agent.turn(&prompt, stdin_data).await;
    if opts.interactive && theme::interactive() {
        ui::blank();
        repl::run(&mut agent, false).await;
        return 0;
    }
    match out {
        Outcome::Done | Outcome::Stopped => 0,
        Outcome::Interrupted => 130,
        Outcome::Error => 1,
    }
}

/// After a key is entered: check it, load the live catalog and let the user
/// pick a model from it.
async fn after_key(cfg: &mut Config) {
    let client = api::Client::new(&cfg.base_url, cfg.api_key.as_deref().unwrap_or(""));
    ui::spinner::start("Controllo la chiave e scarico il catalogo dei modelli");
    let (acc, _) = tokio::join!(billing::fetch(&client), models::refresh(&client));
    ui::spinner::stop();
    match acc {
        Some(a) => {
            let credit = a.remaining().map(|r| format!(" · credito {}", billing::money(r))).unwrap_or_default();
            ui::success(&format!("chiave valida{credit}{}", if a.free_tier { " · account gratuito" } else { "" }));
        }
        None if billing::Provider::of(&cfg.base_url) == billing::Provider::OpenRouter => {
            ui::warn("non riesco a verificare la chiave: controlla che sia corretta (gianni key set)")
        }
        None => {}
    }
    if !theme::caps().stdin_tty {
        return;
    }
    ui::line(&theme::muted("Scegli il modello (lo cambi quando vuoi con /model):"));
    if let Some(id) = repl::pick_model(&cfg.model) {
        cfg.model = id.clone();
        let mut saved = Config::load();
        saved.model = id.clone();
        let _ = saved.save();
        ui::success(&format!("modello: {id}"));
    }
}

/// No model configured (fresh install, or `model` removed from the config):
/// take the top of the live catalog rather than a hardcoded id.
async fn choose_default_model(cfg: &mut Config) -> bool {
    fresh_catalog(cfg).await;
    let Some(id) = models::auto_pick() else {
        ui::error("nessun modello configurato e catalogo non disponibile");
        ui::hint("scegline uno con: gianni model set <id>   (oppure GIANNI_MODEL=<id>)");
        return false;
    };
    let why =
        if models::load().ranking.is_empty() { "il più recente del catalogo" } else { "il più usato per programmare su OpenRouter" };
    ui::info(&format!("uso {id} ({why}) · /model per cambiarlo"));
    let mut saved = Config::load();
    saved.model = id.clone();
    let _ = saved.save();
    cfg.model = id;
    true
}

async fn onboarding(cfg: &mut Config) -> bool {
    if !theme::interactive() || !theme::caps().stdin_tty {
        ui::error("API key non configurata.");
        ui::hint("imposta la chiave con: gianni key set   (oppure la variabile OPENROUTER_API_KEY)");
        return false;
    }
    ui::banner(VERSION, &[theme::muted("Benvenuto! Serve una API key di OpenRouter (gratis): https://openrouter.ai/keys")]);
    let Some(key) = select::read_secret(&format!("  {} ", theme::accent("API key ›"))) else {
        return false;
    };
    let key = key.trim().to_string();
    if key.is_empty() {
        ui::error("nessuna chiave inserita");
        return false;
    }
    let mut saved = Config::load();
    saved.api_key = Some(key.clone());
    if let Err(e) = saved.save() {
        ui::error(&format!("impossibile salvare la configurazione: {e}"));
        return false;
    }
    cfg.api_key = Some(key);
    ui::success(&format!("chiave salvata in {}", theme::tilde(&Config::file())));
    after_key(cfg).await;
    ui::hint("suggerimento: `gianni setup` collega anche la shell (comandi falliti + exit code come contesto)");
    ui::blank();
    true
}

async fn setup() -> Result<(), String> {
    ui::banner(VERSION, &[theme::muted("configurazione guidata")]);
    let mut cfg = Config::load();
    if cfg.api_key.is_none() {
        ui::line(&theme::muted("1. API key OpenRouter (gratis su https://openrouter.ai/keys)"));
        let key = select::read_secret(&format!("  {} ", theme::accent("API key ›"))).ok_or("annullato")?;
        if !key.trim().is_empty() {
            cfg.api_key = Some(key.trim().to_string());
            cfg.save().map_err(|e| e.to_string())?;
            ui::success("chiave salvata");
            after_key(&mut cfg).await;
            cfg = Config { api_key: cfg.api_key.clone(), model: cfg.model.clone(), ..Config::load() };
        }
    } else {
        ui::success("API key già configurata");
    }
    let sh = shellhook::detect_shell();
    let rc = shellhook::rc_file(&sh);
    ui::line(&theme::muted(&format!("2. integrazione con {sh}: gianni vedrà i comandi recenti con exit code e cartella")));
    if let Some(rc) = rc {
        let opts = [select::Opt::new(format!("Sì, aggiungi a {}", theme::tilde(&rc))), select::Opt::new("No, grazie")];
        if select::select(&opts, 0, "invio conferma") == select::Choice::Pick(0) {
            let path = shellhook::install(&sh)?;
            ui::success(&format!("aggiunto a {} · apri un nuovo terminale (o `source` del file) per attivarlo", theme::tilde(&path)));
        }
    } else {
        ui::warn(&format!("shell {sh} non supportata per l'integrazione"));
    }
    ui::line(&theme::muted("3. modalità permessi"));
    let modes = [Mode::Ask, Mode::Edits, Mode::Auto, Mode::ReadOnly];
    let opts: Vec<select::Opt> = modes.iter().map(|m| select::Opt::new(format!("{:<10} {}", m.name(), m.describe()))).collect();
    let cur = modes.iter().position(|m| *m == cfg.permissions.mode).unwrap_or(0);
    if let select::Choice::Pick(i) = select::select(&opts, cur, "invio conferma") {
        cfg.permissions.mode = modes[i];
        cfg.save().map_err(|e| e.to_string())?;
        ui::success(&format!("modalità: {}", modes[i].name()));
    }
    ui::blank();
    ui::line(&format!("Fatto. Prova: {}", theme::accent("gianni \"cosa fa questo progetto?\"")));
    Ok(())
}

fn key_set(k: Option<&str>) -> Result<(), String> {
    let key = match k {
        Some(k) => {
            ui::hint("suggerimento: `gianni key set` senza argomento non lascia la chiave nella history della shell");
            k.to_string()
        }
        None => select::read_secret(&format!("{} ", theme::accent("API key ›"))).ok_or("annullato")?,
    };
    let key = key.trim();
    if key.is_empty() {
        return Err("chiave vuota".into());
    }
    let mut c = Config::load();
    c.api_key = Some(key.to_string());
    c.save().map_err(|e| e.to_string())?;
    ui::success(&format!("API key salvata ({})", mask(key)));
    Ok(())
}

fn mask(k: &str) -> String {
    if k.len() < 14 {
        return "••••".into();
    }
    format!("{}…{}", &k[..8], &k[k.len() - 4..])
}

fn key_status() {
    let c = Config::effective();
    match c.api_key {
        Some(k) if !k.is_empty() => {
            let src = if std::env::var("GIANNI_API_KEY").is_ok() || std::env::var("OPENROUTER_API_KEY").is_ok() {
                " (da variabile d'ambiente)"
            } else {
                ""
            };
            ui::success(&format!("API key configurata: {}{src}", mask(&k)));
        }
        _ => ui::error("API key non configurata: gianni key set"),
    }
}

fn config_show() {
    let c = Config::effective();
    let row = |k: &str, v: String| ui::line(&format!("  {}{}", theme::muted(&format!("{k:<16}")), v));
    ui::line(&theme::bold("Configurazione"));
    row("model", theme::accent(&c.model));
    row("apiKey", c.api_key.as_deref().map(|k| theme::ok(&mask(k))).unwrap_or_else(|| theme::err("non configurata")));
    row("mode", format!("{} {}", c.permissions.mode.name(), theme::faint(&format!("· {}", c.permissions.mode.describe()))));
    row("baseUrl", c.base_url.clone());
    row("reasoning", c.reasoning_effort.clone().unwrap_or_else(|| "default".into()));
    row("showReasoning", c.show_reasoning.to_string());
    row("historyLines", c.history_lines.to_string());
    row("maxSteps", c.max_steps.to_string());
    row("smallModel", c.small_model.clone().unwrap_or_else(|| "(stesso modello)".into()));
    row("autoCompact", if c.auto_compact == 0 { "off".into() } else { format!("{}%", c.auto_compact) });
    row("budget", c.budget.map(billing::money).unwrap_or_else(|| "off".into()));
    row("temperature", c.temperature.map(|t| t.to_string()).unwrap_or_else(|| "default".into()));
    row(
        "ui",
        format!(
            "tema {} · banner {} · spinner {} · animazioni {} · dither {}",
            c.ui.theme, c.ui.banner, c.ui.spinner, c.ui.animations, c.ui.dither
        ),
    );
    if !c.permissions.allowlist.is_empty() {
        row("allow", c.permissions.allowlist.join(", "));
    }
    if !c.permissions.denylist.is_empty() {
        row("deny", c.permissions.denylist.join(", "));
    }
    ui::hint(&format!("file: {} · gianni settings per cambiarle con anteprima", theme::tilde(&Config::file())));
}

/// Refresh the model catalog (and the live ranking) when it's old or missing.
async fn fresh_catalog(cfg: &Config) {
    if !models::is_stale() && !models::load().models.is_empty() {
        return;
    }
    let client = api::Client::new(&cfg.base_url, cfg.api_key.as_deref().unwrap_or(""));
    ui::spinner::start("Scarico il catalogo e la classifica dei modelli");
    let res = models::refresh(&client).await;
    ui::spinner::stop();
    if let Err(e) = res {
        ui::warn(&format!("catalogo non aggiornato ({e})"));
    }
}

async fn model_list() {
    let cfg = Config::effective();
    fresh_catalog(&cfg).await;
    let picks = models::recommended(&cfg.model);
    if picks.is_empty() {
        ui::warn("catalogo dei modelli non disponibile: controlla la chiave e la rete");
        return;
    }
    let ranked = !models::load().ranking.is_empty();
    ui::line(&theme::bold(if ranked {
        "Modelli consigliati · dalla classifica live di OpenRouter"
    } else {
        "Modelli consigliati · dal catalogo del provider"
    }));
    let w = picks.iter().map(|p| p.id.len()).max().unwrap_or(20).min(44);
    for p in &picks {
        let active = p.id == cfg.model;
        let id = format!("{:<w$}", theme::truncate(&p.id, w));
        let id = if active { Style::new().fg(theme::pal().accent).bold().paint(&id) } else { theme::accent(&id) };
        let mark = if active { theme::ok("✓ ") } else { "  ".into() };
        ui::line(&format!("  {mark}{id}  {}  {}", theme::muted(&p.label), theme::faint(&p.hint)));
    }
    ui::blank();
    ui::hint("gianni model set <id>  ·  gianni model search <testo> per tutto il catalogo");
}

async fn set_model(id: &str) -> Result<(), String> {
    let mut c = Config::load();
    let mut id = id.to_string();
    let exact = models::lookup(&id).is_some_and(|m| m.id == id);
    if !exact && !models::load().models.is_empty() {
        // not an id: treat it as a search ("gianni model set opus")
        let hits = models::search(&id, 5);
        if hits.is_empty() {
            return Err(format!("nessun modello corrisponde a \"{id}\" · gianni model search <testo>"));
        }
        if theme::interactive() && theme::caps().stdin_tty {
            match repl::pick_model_query(&c.model, &id) {
                Some(p) => id = p,
                None => return Ok(()),
            }
        } else if hits.len() == 1 || hits[0].id.ends_with(&format!("/{id}")) {
            id = hits[0].id.clone();
        } else {
            let names: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
            return Err(format!("\"{id}\" non è un id esatto. Forse: {}", names.join(", ")));
        }
    }
    if models::lookup(&id).is_some_and(|m| !m.tools) {
        ui::warn("questo modello non supporta gli strumenti: potrà solo rispondere, non agire");
    }
    c.model = id.clone();
    c.save().map_err(|e| e.to_string())?;
    ui::success(&format!("modello impostato: {id}"));
    Ok(())
}

async fn model_search(q: &str) -> Result<(), String> {
    let cfg = Config::effective();
    let client = api::Client::new(&cfg.base_url, cfg.api_key.as_deref().unwrap_or(""));
    ui::spinner::start("Scarico la lista dei modelli");
    let res = models::refresh(&client).await;
    ui::spinner::stop();
    let all = match res {
        Ok(m) => m,
        Err(e) => {
            let cached = models::load().models;
            if cached.is_empty() {
                return Err(e);
            }
            ui::warn(&format!("uso la cache locale ({e})"));
            cached
        }
    };
    let ql = q.to_lowercase();
    let terms: Vec<&str> = ql.split_whitespace().collect();
    let mut hits: Vec<&api::ModelInfo> =
        all.iter().filter(|m| terms.iter().all(|t| m.id.to_lowercase().contains(t) || m.name.to_lowercase().contains(t))).collect();
    hits.sort_by(|a, b| a.id.cmp(&b.id));
    if hits.is_empty() {
        ui::warn("nessun modello trovato");
        return Ok(());
    }
    let w = hits.iter().map(|m| m.id.len()).max().unwrap_or(20).min(50);
    for m in hits.iter().take(60) {
        let price = if m.prompt_price == 0.0 && m.completion_price == 0.0 {
            theme::ok("gratis")
        } else {
            theme::muted(&format!("${:.2}/${:.2}", m.prompt_price, m.completion_price))
        };
        let tools = if m.tools { theme::ok("tools") } else { theme::faint("no tools") };
        ui::line(&format!(
            "  {}{}  {:>6}  {}  {}",
            theme::accent(&theme::truncate(&m.id, w)),
            " ".repeat(w.saturating_sub(m.id.chars().count().min(w))),
            theme::faint(&format!("{}k", m.context_length / 1000)),
            price,
            tools
        ));
    }
    if hits.len() > 60 {
        ui::hint(&format!("… altri {} (affina la ricerca)", hits.len() - 60));
    }
    ui::hint("prezzi in $ per milione di token (input/output) · gianni model set <id>");
    Ok(())
}

fn sessions() {
    let list = Session::list();
    if list.is_empty() {
        ui::info("nessuna sessione salvata");
        return;
    }
    for (t, s) in list.iter().take(20) {
        let ago = t.elapsed().map(|d| theme::human_duration(std::time::Duration::from_secs(d.as_secs()))).unwrap_or_default();
        let n = s.messages.iter().filter(|m| m.role == "user").count();
        ui::line(&format!(
            "  {}  {}  {}",
            theme::faint(&format!("{ago:>8} fa")),
            theme::truncate(s.title.as_deref().unwrap_or("(senza titolo)"), 60),
            theme::faint(&format!("{n} msg · {}", theme::tilde(std::path::Path::new(&s.cwd))))
        ));
    }
    ui::hint("gianni -c riprende la più recente da qualsiasi terminale");
}

fn help() {
    let b = |s: &str| theme::bold(s);
    let a = |s: &str| theme::accent(s);
    let m = |s: &str| theme::muted(s);
    let rows: &[(&str, &str)] = &[
        ("gianni", "chat interattiva"),
        ("gianni \"<domanda>\"", "chiede e torna alla shell (la conversazione continua al prossimo comando)"),
        ("cat log | gianni \"perché?\"", "passa dati via stdin"),
        ("gianni fix", "rianalizza e risolve l'ultimo comando fallito"),
        ("gianni setup", "configurazione guidata (key, shell, permessi)"),
        ("gianni model [list|set <id>|search <q>]", "modelli"),
        ("gianni key [set|status|unset]", "API key OpenRouter"),
        ("gianni config [set <k> <v>|get <k>|path]", "configurazione"),
        ("gianni init <zsh|bash|fish>", "script di integrazione shell"),
        ("gianni undo", "annulla le ultime modifiche ai file"),
        ("gianni reset", "nuova conversazione in questo terminale"),
        ("gianni sessions", "conversazioni recenti"),
        ("gianni update", "aggiorna gianni all'ultima versione"),
        ("gianni settings", "impostazioni con anteprima live"),
        ("gianni theme [nome]", "temi: mediterraneo, amalfi, vesuvio, laguna, latte, carbone"),
        ("gianni cost", "quanto hai speso e quanto credito resta (OpenRouter)"),
    ];
    let opts: &[(&str, &str)] = &[
        ("-m, --model <id>", "usa un modello solo per questa volta"),
        ("-y, --yes", "modalità auto: nessuna conferma (tranne comandi distruttivi)"),
        ("-e, --edits", "modifica i file senza chiedere, chiede per i comandi"),
        ("-r, --read-only", "sola lettura"),
        ("-n, --new", "nuova conversazione"),
        ("-c, --continue", "riprende l'ultima conversazione (anche da altri terminali)"),
        ("-i, --interactive", "dopo la risposta resta in chat"),
        ("--no-history", "non usare la history della shell come contesto"),
    ];
    println!(
        "{} {}  {}\n",
        theme::gradient("gianni", theme::pal().accent, theme::pal().accent2),
        m(&format!("v{VERSION}")),
        m("l'agente AI nel tuo terminale")
    );
    println!("{}", b("Uso"));
    for (k, d) in rows {
        println!("  {}{}{}", a(k), " ".repeat(44usize.saturating_sub(k.chars().count())), m(d));
    }
    println!("\n{}", b("Opzioni"));
    for (k, d) in opts {
        println!("  {}{}{}", a(k), " ".repeat(44usize.saturating_sub(k.chars().count())), m(d));
    }
    println!("\n{}", b("Esempi"));
    for e in [
        "gianni \"perché il server non parte?\"",
        "gianni -y \"aggiorna le dipendenze e fai girare i test\"",
        "git diff | gianni \"scrivi il messaggio di commit\"",
        "gianni \"spiegami @src/main.rs\"",
    ] {
        println!("  {}", theme::faint(e));
    }
    println!(
        "\n{}",
        theme::faint("Variabili: OPENROUTER_API_KEY, GIANNI_MODEL, GIANNI_BASE_URL (qualsiasi API compatibile OpenAI), GIANNI_HOME")
    );
}
