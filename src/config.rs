//! Persistent configuration in `~/.gianni/config.json`.
//!
//! Field names stay camelCase so configs written by gianni 1.x keep working.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_MODEL: &str = "moonshotai/kimi-k2.6";
pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Ask before edits, commands and network fetches.
    #[default]
    Ask,
    /// Apply file edits automatically, ask for commands.
    Edits,
    /// Do everything without asking (except clearly destructive commands).
    Auto,
    /// Never modify anything.
    #[serde(alias = "deny", alias = "readonly")]
    ReadOnly,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_lowercase().as_str() {
            "ask" | "default" => Some(Mode::Ask),
            "edits" | "edit" | "accept-edits" => Some(Mode::Edits),
            "auto" | "yolo" => Some(Mode::Auto),
            "read-only" | "readonly" | "deny" | "ro" | "plan" => Some(Mode::ReadOnly),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::Edits => "edits",
            Mode::Auto => "auto",
            Mode::ReadOnly => "read-only",
        }
    }
    pub fn next(self) -> Mode {
        match self {
            Mode::Ask => Mode::Edits,
            Mode::Edits => Mode::Auto,
            Mode::Auto => Mode::ReadOnly,
            Mode::ReadOnly => Mode::Ask,
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            Mode::Ask => "chiede prima di modificare o eseguire",
            Mode::Edits => "modifica i file da solo, chiede per i comandi",
            Mode::Auto => "fa tutto da solo (chiede solo per comandi distruttivi)",
            Mode::ReadOnly => "sola lettura: non modifica nulla",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Permissions {
    pub mode: Mode,
    /// Extra command prefixes considered safe (never asked).
    pub allowlist: Vec<String>,
    /// Command substrings that always require confirmation, even in auto mode.
    pub denylist: Vec<String>,
}

/// Look and feel.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct UiConfig {
    /// mediterraneo | amalfi | vesuvio | laguna | latte | carbone
    pub theme: String,
    /// tramonto | pixel | compatto | off
    pub banner: String,
    /// cometa | onda | pixel | punti
    pub spinner: String,
    pub animations: bool,
    /// Ordered-dither effects on rules and meters.
    pub dither: bool,
    /// One-line tool cards (no output previews).
    pub compact: bool,
    /// Tokens/cost/time line after each answer.
    pub footer: bool,
    /// Terminal notification when a long task finishes.
    pub notify: bool,
    /// Syntax theme for code ("auto" follows the theme).
    pub code_theme: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        let p = crate::ui::theme::Prefs::default();
        UiConfig {
            theme: "mediterraneo".into(),
            banner: p.banner,
            spinner: p.spinner,
            animations: p.animations,
            dither: p.dither,
            compact: p.compact,
            footer: p.footer,
            notify: p.notify,
            code_theme: p.code_theme,
        }
    }
}

impl UiConfig {
    /// Push these settings into the live UI.
    pub fn apply(&self) {
        use crate::ui::theme;
        if !theme::set_palette(&self.theme) {
            theme::set_palette("mediterraneo");
        }
        theme::set_prefs(theme::Prefs {
            banner: self.banner.clone(),
            spinner: self.spinner.clone(),
            animations: self.animations,
            dither: self.dither,
            compact: self.compact,
            footer: self.footer,
            notify: self.notify,
            code_theme: self.code_theme.clone(),
        });
    }
}

pub const BANNERS: &[&str] = &["tramonto", "pixel", "compatto", "off"];
pub const SPINNERS: &[&str] = &["cometa", "onda", "pixel", "punti"];
pub const CODE_THEMES: &[&str] =
    &["auto", "base16-ocean.dark", "base16-eighties.dark", "base16-mocha.dark", "Solarized (dark)", "Solarized (light)", "InspiredGitHub"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub model: String,
    pub base_url: String,
    pub permissions: Permissions,
    /// "low" | "medium" | "high" — forwarded to reasoning models.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub show_reasoning: bool,
    pub history_lines: usize,
    pub max_steps: usize,
    /// Optional cheaper model used for conversation compaction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_model: Option<String>,
    /// Compact the conversation automatically past this % of the context window (0 = off).
    pub auto_compact: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Default spending cap per session, USD.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
    pub ui: UiConfig,
    /// Check GitHub once a day for a newer version.
    pub update_check: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            api_key: None,
            model: DEFAULT_MODEL.into(),
            base_url: DEFAULT_BASE_URL.into(),
            permissions: Permissions::default(),
            reasoning_effort: None,
            show_reasoning: false,
            history_lines: 30,
            max_steps: 60,
            small_model: None,
            auto_compact: 60,
            temperature: None,
            budget: None,
            ui: UiConfig::default(),
            update_check: true,
        }
    }
}

pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("GIANNI_HOME") {
        return PathBuf::from(dir);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".gianni")
}

pub fn path(sub: &str) -> PathBuf {
    home().join(sub)
}

pub fn ensure_dir(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
}

/// Write a file atomically with private permissions.
pub fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_dir(parent);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(data)?;
    }
    std::fs::rename(&tmp, path)
}

impl Config {
    pub fn file() -> PathBuf {
        path("config.json")
    }

    pub fn load() -> Config {
        let mut cfg: Config = std::fs::read_to_string(Self::file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        if cfg.model.trim().is_empty() {
            cfg.model = DEFAULT_MODEL.into();
        }
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = DEFAULT_BASE_URL.into();
        }
        // v1 stored the default allowlist in the file; drop entries we already know
        cfg.permissions.allowlist.retain(|e| !crate::permissions::DEFAULT_SAFE.contains(&e.as_str()));
        cfg
    }

    /// Config with environment overrides applied (not persisted).
    pub fn effective() -> Config {
        let mut cfg = Config::load();
        for var in ["GIANNI_API_KEY", "OPENROUTER_API_KEY"] {
            if let Ok(k) = std::env::var(var) {
                if !k.trim().is_empty() {
                    cfg.api_key = Some(k.trim().to_string());
                    break;
                }
            }
        }
        if let Ok(m) = std::env::var("GIANNI_MODEL") {
            if !m.is_empty() {
                cfg.model = m;
            }
        }
        if let Ok(t) = std::env::var("GIANNI_THEME") {
            if crate::ui::theme::palette_by_name(&t).is_some() {
                cfg.ui.theme = t.to_lowercase();
            }
        }
        if let Ok(u) = std::env::var("GIANNI_BASE_URL") {
            if !u.is_empty() {
                cfg.base_url = u;
            }
        }
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self).expect("config serializes");
        write_private(&Self::file(), json.as_bytes())
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<String, String> {
        let k = key.to_lowercase().replace(['_', '-'], "");
        let parse_bool = |v: &str| match v.to_lowercase().as_str() {
            "true" | "on" | "yes" | "1" | "si" | "sì" => Ok(true),
            "false" | "off" | "no" | "0" => Ok(false),
            _ => Err(format!("valore booleano non valido: {v}")),
        };
        match k.as_str() {
            "model" => self.model = value.to_string(),
            "apikey" | "key" => self.api_key = Some(value.to_string()),
            "permission.mode" | "permissions.mode" | "mode" => {
                self.permissions.mode = Mode::parse(value).ok_or("mode deve essere: ask, edits, auto, read-only")?
            }
            "baseurl" | "url" => self.base_url = value.trim_end_matches('/').to_string(),
            "reasoning" | "reasoningeffort" => {
                self.reasoning_effort = match value {
                    "" | "off" | "none" | "default" => None,
                    "minimal" | "low" | "medium" | "high" => Some(value.to_string()),
                    _ => return Err("reasoning deve essere: off, low, medium, high".into()),
                }
            }
            "showreasoning" => self.show_reasoning = parse_bool(value)?,
            "historylines" => self.history_lines = value.parse().map_err(|_| "numero non valido")?,
            "maxsteps" | "maxiterations" => self.max_steps = value.parse::<usize>().map_err(|_| "numero non valido")?.clamp(1, 500),
            "smallmodel" => self.small_model = if value.is_empty() || value == "off" { None } else { Some(value.into()) },
            "autocompact" => {
                let v = value.trim_end_matches('%');
                self.auto_compact = if v == "off" { 0 } else { v.parse::<u8>().map_err(|_| "percentuale non valida")?.min(95) }
            }
            "temperature" | "temp" => {
                self.temperature = if value.is_empty() || value == "off" || value == "default" {
                    None
                } else {
                    Some(value.parse::<f32>().map_err(|_| "numero non valido")?.clamp(0.0, 2.0))
                }
            }
            "budget" => {
                let v = value.trim().trim_start_matches('$');
                self.budget = if v.is_empty() || v == "off" || v == "0" { None } else { Some(v.parse::<f64>().map_err(|_| "importo non valido")?.max(0.01)) }
            }
            "updatecheck" | "updates" => self.update_check = parse_bool(value)?,
            "theme" | "tema" | "ui.theme" => {
                let p = crate::ui::theme::palette_by_name(value).ok_or_else(|| {
                    format!("temi: {}", crate::ui::theme::PALETTES.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))
                })?;
                self.ui.theme = p.name.into();
            }
            "banner" | "ui.banner" => {
                self.ui.banner = pick(BANNERS, value).ok_or_else(|| format!("banner: {}", BANNERS.join(", ")))?;
            }
            "spinner" | "ui.spinner" => {
                self.ui.spinner = pick(SPINNERS, value).ok_or_else(|| format!("spinner: {}", SPINNERS.join(", ")))?;
            }
            "codetheme" | "ui.codetheme" => {
                self.ui.code_theme = CODE_THEMES
                    .iter()
                    .find(|t| t.eq_ignore_ascii_case(value))
                    .map(|t| t.to_string())
                    .ok_or_else(|| format!("temi codice: {}", CODE_THEMES.join(", ")))?;
            }
            "animations" | "animazioni" | "ui.animations" => self.ui.animations = parse_bool(value)?,
            "dither" | "ui.dither" => self.ui.dither = parse_bool(value)?,
            "compact" | "ui.compact" => self.ui.compact = parse_bool(value)?,
            "footer" | "ui.footer" => self.ui.footer = parse_bool(value)?,
            "notify" | "notifiche" | "ui.notify" => self.ui.notify = parse_bool(value)?,
            "allow" | "allowlist" => self.permissions.allowlist.push(value.to_string()),
            "deny" | "denylist" => self.permissions.denylist.push(value.to_string()),
            _ => {
                return Err(format!(
                    "chiave sconosciuta: {key}\nchiavi: model, apiKey, mode, baseUrl, reasoning, showReasoning, historyLines, maxSteps, smallModel, autoCompact, temperature, budget, updateCheck, theme, banner, spinner, codeTheme, animations, dither, compact, footer, notify, allow, deny"
                ))
            }
        }
        Ok(format!("{key} = {value}"))
    }
}

fn pick(list: &[&str], value: &str) -> Option<String> {
    let v = value.trim().to_lowercase();
    list.iter().find(|x| **x == v).map(|x| x.to_string())
}

pub struct SuggestedModel {
    pub id: &'static str,
    pub label: &'static str,
}

pub const SUGGESTED_MODELS: &[SuggestedModel] = &[
    SuggestedModel { id: "moonshotai/kimi-k2.6", label: "Kimi K2.6 · ottimo agente, economico (default)" },
    SuggestedModel { id: "anthropic/claude-sonnet-4.5", label: "Claude Sonnet 4.5 · il migliore per codice" },
    SuggestedModel { id: "anthropic/claude-haiku-4.5", label: "Claude Haiku 4.5 · veloce" },
    SuggestedModel { id: "google/gemini-3.1-pro-preview", label: "Gemini 3.1 Pro Preview · contesto enorme" },
    SuggestedModel { id: "google/gemini-3.1-flash-lite-preview", label: "Gemini 3.1 Flash Lite · rapidissimo" },
    SuggestedModel { id: "qwen/qwen3.6-plus", label: "Qwen 3.6 Plus" },
    SuggestedModel { id: "minimax/minimax-m2.7", label: "MiniMax M2.7" },
    SuggestedModel { id: "minimax/minimax-m2.5:free", label: "MiniMax M2.5 · gratis" },
    SuggestedModel { id: "openai/gpt-oss-120b:free", label: "GPT OSS 120B · gratis" },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_v1_config() {
        let v1 = r#"{"apiKey":"sk-or-x","model":"a/b","permissions":{"mode":"deny","allowlist":["ls","pwd","make test"],"denylist":[]}}"#;
        let cfg: Config = serde_json::from_str(v1).unwrap();
        assert_eq!(cfg.api_key.as_deref(), Some("sk-or-x"));
        assert_eq!(cfg.permissions.mode, Mode::ReadOnly);
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
    }

    #[test]
    fn set_validates() {
        let mut c = Config::default();
        assert!(c.set("permission.mode", "auto").is_ok());
        assert_eq!(c.permissions.mode, Mode::Auto);
        assert!(c.set("mode", "banana").is_err());
        assert!(c.set("nope", "x").is_err());
        assert!(c.set("theme", "vesuvio").is_ok());
        assert_eq!(c.ui.theme, "vesuvio");
        assert!(c.set("theme", "banana").is_err());
        assert!(c.set("autoCompact", "75%").is_ok());
        assert_eq!(c.auto_compact, 75);
        assert!(c.set("banner", "pixel").is_ok());
        assert!(c.set("compact", "sì").is_ok());
        assert!(c.ui.compact);
    }
}
