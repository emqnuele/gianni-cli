//! Lazy syntax highlighting backed by syntect.

use super::theme::{self, caps};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

struct Assets {
    syntaxes: SyntaxSet,
    themes: ThemeSet,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| Assets { syntaxes: SyntaxSet::load_defaults_newlines(), themes: ThemeSet::load_defaults() })
}

/// The syntax theme chosen in the settings (or the palette's own).
fn current_theme() -> &'static Theme {
    let a = assets();
    let pref = theme::prefs().code_theme;
    let name = if pref == "auto" || pref.is_empty() { theme::pal().code_theme.to_string() } else { pref };
    a.themes.themes.get(&name).or_else(|| a.themes.themes.get("base16-ocean.dark")).expect("syntect ships themes")
}

fn find_syntax(token: &str) -> Option<&'static SyntaxReference> {
    let a = assets();
    let t = token.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    let alias = match t.as_str() {
        "ts" | "typescript" | "tsx" | "jsx" | "javascript" | "js" | "mjs" | "cjs" | "node" => "js",
        "sh" | "bash" | "zsh" | "shell" | "console" | "fish" => "sh",
        "py" | "python" | "python3" => "py",
        "rs" | "rust" => "rs",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "dockerfile" | "docker" => "Dockerfile",
        "jsonc" | "json5" => "json",
        "golang" => "go",
        "c++" | "cpp" | "hpp" => "cpp",
        "md" | "markdown" => "md",
        other => other,
    };
    a.syntaxes
        .find_syntax_by_token(alias)
        .or_else(|| a.syntaxes.find_syntax_by_extension(alias))
        .or_else(|| a.syntaxes.find_syntax_by_name(token))
}

pub struct Highlighter {
    inner: Option<HighlightLines<'static>>,
}

impl Highlighter {
    /// Highlighter for a fenced code block language tag.
    pub fn for_lang(lang: &str) -> Self {
        if !caps().color {
            return Highlighter { inner: None };
        }
        let inner = find_syntax(lang).map(|s| HighlightLines::new(s, current_theme()));
        Highlighter { inner }
    }

    /// Highlighter chosen from a file path's extension.
    pub fn for_path(path: &str) -> Self {
        if !caps().color {
            return Highlighter { inner: None };
        }
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_else(|| std::path::Path::new(path).file_name().and_then(|f| f.to_str()).unwrap_or(""));
        Self::for_lang(ext)
    }

    pub fn is_active(&self) -> bool {
        self.inner.is_some()
    }

    /// Highlight one line (without trailing newline). `bg` paints a background
    /// behind every token, used by diffs.
    pub fn line(&mut self, line: &str, bg: Option<theme::Rgb>) -> String {
        let Some(h) = self.inner.as_mut() else {
            let base = theme::Style { fg: Some(theme::pal().code), bg, ..Default::default() };
            return base.paint(line);
        };
        let with_nl = format!("{line}\n");
        let ranges = match h.highlight_line(&with_nl, &assets().syntaxes) {
            Ok(r) => r,
            Err(_) => return line.to_string(),
        };
        let mut out = String::new();
        for (style, text) in ranges {
            let text = text.trim_end_matches('\n');
            if text.is_empty() {
                continue;
            }
            let fg = (style.foreground.r, style.foreground.g, style.foreground.b);
            let st = theme::Style { fg: Some(fg), bg, ..Default::default() };
            out.push_str(&st.paint(text));
        }
        out
    }
}

/// Warm the syntect caches on a background thread so the first code block
/// doesn't stall the stream.
pub fn preload() {
    std::thread::spawn(|| {
        let _ = assets();
    });
}
