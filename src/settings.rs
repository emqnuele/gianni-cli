//! Interactive settings panel (`/settings`, `gianni settings`) with a live
//! preview: every change restyles the UI immediately.

use crate::config::{Config, BANNERS, CODE_THEMES, SPINNERS};
use crate::ui::{brand, select::RawGuard, theme, theme::Style};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use std::io::Write;
use std::time::Duration;

struct Row {
    section: &'static str,
    label: &'static str,
    key: &'static str,
    choices: Vec<String>,
    help: &'static str,
}

fn yes_no() -> Vec<String> {
    vec!["sì".into(), "no".into()]
}

fn rows() -> Vec<Row> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        Row {
            section: "Aspetto",
            label: "Tema",
            key: "theme",
            choices: theme::PALETTES.iter().map(|p| p.name.to_string()).collect(),
            help: "colori di tutta l'interfaccia",
        },
        Row { section: "Aspetto", label: "Banner", key: "banner", choices: s(BANNERS), help: "cosa vedi all'avvio" },
        Row { section: "Aspetto", label: "Spinner", key: "spinner", choices: s(SPINNERS), help: "animazione mentre gianni lavora" },
        Row { section: "Aspetto", label: "Tema del codice", key: "codeTheme", choices: s(CODE_THEMES), help: "evidenziazione sintassi" },
        Row { section: "Aspetto", label: "Animazioni", key: "animations", choices: yes_no(), help: "dissolvenze, spinner animati" },
        Row { section: "Aspetto", label: "Dither", key: "dither", choices: yes_no(), help: "retinatura Bayer su barre e linee" },
        Row { section: "Chat", label: "Card compatte", key: "compact", choices: yes_no(), help: "strumenti su una riga, senza anteprime" },
        Row {
            section: "Chat",
            label: "Riepilogo risposta",
            key: "footer",
            choices: yes_no(),
            help: "token, costo e tempo dopo ogni risposta",
        },
        Row { section: "Chat", label: "Notifiche", key: "notify", choices: yes_no(), help: "avvisa quando finisce un lavoro lungo" },
        Row { section: "Chat", label: "Ragionamento", key: "showReasoning", choices: yes_no(), help: "mostra il ragionamento del modello" },
        Row {
            section: "Agente",
            label: "Permessi",
            key: "mode",
            choices: s(&["ask", "edits", "auto", "read-only"]),
            help: "cosa può fare senza chiedere",
        },
        Row {
            section: "Agente",
            label: "Sforzo di ragionamento",
            key: "reasoning",
            choices: s(&["off", "low", "medium", "high"]),
            help: "per i modelli che ragionano",
        },
        Row {
            section: "Agente",
            label: "Auto-compattazione",
            key: "autoCompact",
            choices: s(&["off", "40%", "50%", "60%", "70%", "80%", "90%"]),
            help: "riassume la chat oltre questa % di contesto",
        },
        Row {
            section: "Agente",
            label: "Budget per sessione",
            key: "budget",
            choices: s(&["off", "$0.25", "$0.50", "$1", "$2", "$5", "$10", "$20"]),
            help: "chiede conferma quando lo superi",
        },
        Row {
            section: "Agente",
            label: "Temperatura",
            key: "temperature",
            choices: s(&["default", "0", "0.2", "0.5", "0.7", "1"]),
            help: "creatività delle risposte",
        },
        Row {
            section: "Agente",
            label: "Passi massimi",
            key: "maxSteps",
            choices: s(&["20", "40", "60", "100", "200"]),
            help: "chiamate a strumenti per richiesta",
        },
        Row {
            section: "Agente",
            label: "Comandi shell nel contesto",
            key: "historyLines",
            choices: s(&["0", "10", "30", "60", "100"]),
            help: "ultimi comandi del terminale che vede",
        },
    ]
}

/// Current value of a row, as one of its choices when possible.
fn current(cfg: &Config, key: &str) -> String {
    let b = |v: bool| if v { "sì" } else { "no" }.to_string();
    match key {
        "theme" => cfg.ui.theme.clone(),
        "banner" => cfg.ui.banner.clone(),
        "spinner" => cfg.ui.spinner.clone(),
        "codeTheme" => cfg.ui.code_theme.clone(),
        "animations" => b(cfg.ui.animations),
        "dither" => b(cfg.ui.dither),
        "compact" => b(cfg.ui.compact),
        "footer" => b(cfg.ui.footer),
        "notify" => b(cfg.ui.notify),
        "showReasoning" => b(cfg.show_reasoning),
        "mode" => cfg.permissions.mode.name().into(),
        "reasoning" => cfg.reasoning_effort.clone().unwrap_or_else(|| "off".into()),
        "autoCompact" => {
            if cfg.auto_compact == 0 {
                "off".into()
            } else {
                format!("{}%", cfg.auto_compact)
            }
        }
        "budget" => {
            cfg.budget.map(|v| if v.fract() == 0.0 { format!("${v:.0}") } else { format!("${v:.2}") }).unwrap_or_else(|| "off".into())
        }
        "temperature" => cfg.temperature.map(|t| format!("{t}")).unwrap_or_else(|| "default".into()),
        "maxSteps" => cfg.max_steps.to_string(),
        "historyLines" => cfg.history_lines.to_string(),
        _ => String::new(),
    }
}

/// The value as `Config::set` expects it.
fn to_set_value(v: &str) -> String {
    match v {
        "sì" => "true".into(),
        "no" => "false".into(),
        other => other.trim_start_matches('$').trim_end_matches('%').to_string(),
    }
}

/// Show the panel. Returns the (key, value) pairs that changed, already
/// applied to `cfg` and to the live UI; on cancel restores everything.
pub fn run(cfg: &mut Config, focus: Option<&str>) -> Vec<(String, String)> {
    let rows = rows();
    let original = cfg.clone();
    let Ok(_raw) = RawGuard::new() else { return vec![] };
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\x1b[?25l");
    let mut idx = focus.and_then(|f| rows.iter().position(|r| r.key == f)).unwrap_or(0);
    let mut drawn = 0usize;
    let mut frame = 0usize;
    let mut saved = false;
    loop {
        frame += 1;
        let lines = draw(cfg, &rows, idx, frame);
        let mut out = String::new();
        if drawn > 0 {
            out.push('\r');
            if drawn > 1 {
                out.push_str(&format!("\x1b[{}A", drawn - 1));
            }
        }
        out.push_str("\x1b[J");
        out.push_str(&lines.join("\r\n"));
        drawn = lines.len();
        let _ = err.write_all(out.as_bytes());
        let _ = err.flush();

        if !event::poll(Duration::from_millis(70)).unwrap_or(false) {
            continue;
        }
        let Ok(Event::Key(k)) = event::read() else { continue };
        if k.kind == KeyEventKind::Release {
            continue;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let step = |dir: i32, cfg: &mut Config| {
            let row = &rows[idx];
            let cur = current(cfg, row.key);
            let n = row.choices.len() as i32;
            let pos = row.choices.iter().position(|c| *c == cur).map(|p| p as i32).unwrap_or(if dir > 0 { -1 } else { 0 });
            let next = &row.choices[((pos + dir).rem_euclid(n)) as usize];
            if cfg.set(row.key, &to_set_value(next)).is_ok() {
                cfg.ui.apply();
            }
        };
        match k.code {
            KeyCode::Char('c') if ctrl => break,
            KeyCode::Esc | KeyCode::Char('q') => break,
            KeyCode::Enter => {
                saved = true;
                break;
            }
            KeyCode::Up | KeyCode::Char('k') => idx = if idx == 0 { rows.len() - 1 } else { idx - 1 },
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => idx = (idx + 1) % rows.len(),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => step(1, cfg),
            KeyCode::Left | KeyCode::Char('h') => step(-1, cfg),
            _ => {}
        }
    }
    let mut out = String::from("\r");
    if drawn > 1 {
        out.push_str(&format!("\x1b[{}A", drawn - 1));
    }
    out.push_str("\x1b[J\x1b[?25h");
    let _ = err.write_all(out.as_bytes());
    let _ = err.flush();
    if !saved {
        *cfg = original;
        cfg.ui.apply();
        return vec![];
    }
    rows.iter()
        .filter(|r| current(cfg, r.key) != current(&original, r.key))
        .map(|r| (r.key.to_string(), to_set_value(&current(cfg, r.key))))
        .collect()
}

fn draw(cfg: &Config, rows: &[Row], idx: usize, frame: usize) -> Vec<String> {
    let p = theme::pal();
    let width = theme::width().saturating_sub(1);
    let mut out = Vec::new();
    out.push(format!(
        "  {}  {}",
        Style::new().fg(p.text).bold().paint("Impostazioni"),
        theme::faint(&format!("{}", Config::file().display()))
    ));
    let mut section = "";
    for (i, r) in rows.iter().enumerate() {
        if r.section != section {
            section = r.section;
            out.push(String::new());
            out.push(format!("  {}", Style::new().fg(p.accent).bold().paint(&section.to_uppercase())));
        }
        let sel = i == idx;
        let val = current(cfg, r.key);
        let label = format!("{:<28}", r.label);
        let value = if sel {
            format!("{} {} {}", theme::accent("‹"), Style::new().fg(p.accent2).bold().paint(&val), theme::accent("›"))
        } else {
            format!("  {}  ", theme::paint(p.text, &val))
        };
        let pointer = if sel { theme::accent("❯") } else { " ".into() };
        let label = if sel { Style::new().bold().paint(&label) } else { theme::muted(&label) };
        let help = if sel { format!("  {}", theme::faint(r.help)) } else { String::new() };
        let line = format!("  {pointer} {label}{value}{help}");
        out.push(if theme::visible_width(&line) > width { format!("  {pointer} {label}{value}") } else { line });
    }
    out.push(String::new());
    // live preview
    let room = theme::height().saturating_sub(out.len() + 3);
    let mut preview = vec![
        format!("{}  {}", brand::swatch(&p, 24), theme::faint(&format!("{} · {}", p.name, p.blurb))),
        format!(
            "{} {} {}",
            brand::spinner_glyph(frame),
            theme::paint(theme::lerp(p.muted, p.text, 0.35), "Assaggio il sugo"),
            theme::faint("(3s · ↓ 412 tok · $0.0031)")
        ),
        format!("{} {} {}", theme::accent("◆"), theme::bold("Modifico"), theme::muted("src/main.rs")),
        format!("    {}", Style::new().bg(p.del_bg).fg(p.del_fg).paint(&format!("{:<34}", "-     return a / (n - 1)"))),
        format!("    {}", Style::new().bg(p.add_bg).fg(p.add_fg).paint(&format!("{:<34}", "+     return a / n"))),
        format!("{} {}", brand::meter(0.42, 12), theme::faint("84k/200k · $0.12 · credito $7.60")),
    ];
    let banner = brand::banner_preview(&cfg.ui.banner);
    if room > preview.len() + banner.len() {
        let mut b: Vec<String> = banner.into_iter().collect();
        b.push(String::new());
        b.append(&mut preview);
        preview = b;
    }
    for l in preview.into_iter().take(room.max(2)) {
        out.push(format!("    {l}"));
    }
    out.push(String::new());
    out.push(theme::faint("  ↑↓ scegli · ←→ cambia · invio salva · esc annulla"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_round_trips_through_config_set() {
        let mut cfg = Config::default();
        for r in rows() {
            for c in &r.choices {
                cfg.set(r.key, &to_set_value(c)).unwrap_or_else(|e| panic!("{} = {c}: {e}", r.key));
                assert_eq!(&current(&cfg, r.key), c, "{}", r.key);
            }
        }
    }
}
