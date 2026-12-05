//! Secrets never leave the machine.
//!
//! Everything gianni sends to the model (tool output, files, piped stdin,
//! `@` attachments, shell history, project instructions, the user's own
//! message) goes through [`scrub`]. Credentials are swapped for stable
//! placeholders like `[REDACTED:3f9a1c]`: the model can still reason about
//! "the key on line 4", and when it writes a placeholder back into a file
//! (`edit_file`/`write_file`) gianni restores the real value locally, so
//! editing a `.env` works without the value ever being sent.
//!
//! Three layers:
//! 1. **known formats** (OpenAI/Anthropic/OpenRouter, GitHub, GitLab, Slack,
//!    Stripe, AWS, Google, npm, PyPI, Hugging Face, JWT, private keys...);
//! 2. **named values**: `PASSWORD=...`, `"apiKey": "..."`, `token: ...`,
//!    every value of a `.env` file;
//! 3. **exact values** of this machine's secret environment variables and of
//!    gianni's own API key, whatever their format.

use regex::{Captures, Regex};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const TAG_PREFIX: &str = "[REDACTED:";

/// placeholder → real value, for this process only (never persisted).
static VAULT: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static TOTAL: AtomicUsize = AtomicUsize::new(0);
static KNOWN: OnceLock<Vec<(String, String)>> = OnceLock::new();

fn vault() -> &'static Mutex<HashMap<String, String>> {
    VAULT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The placeholder for a value: stable, so the same secret always maps to
/// the same tag (in a session and across sessions).
pub fn tag(secret: &str) -> String {
    let h = Sha256::digest(secret.as_bytes());
    let t = format!("{TAG_PREFIX}{:02x}{:02x}{:02x}]", h[0], h[1], h[2]);
    vault().lock().unwrap().entry(t.clone()).or_insert_with(|| secret.to_string());
    t
}

/// Secrets hidden since gianni started.
pub fn total() -> usize {
    TOTAL.load(Ordering::Relaxed)
}

// ───────────────────────────── names ─────────────────────────────

/// Does a variable/key name look like it holds a credential?
pub fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase().replace(['-', '.'], "_");
    if matches!(n.as_str(), "pwd" | "oldpwd" | "gpg_tty" | "ssh_auth_sock" | "ssh_agent_pid" | "keymap" | "xauthority") {
        return false;
    }
    // things that mention a key but aren't one
    if n.ends_with("_path") || n.ends_with("_file") || n.ends_with("_dir") || n.ends_with("_url_path") || n.contains("keyboard") {
        return false;
    }
    const PARTS: &[&str] = &[
        "apikey",
        "api_key",
        "secret",
        "token",
        "password",
        "passwd",
        "passphrase",
        "credential",
        "private_key",
        "privatekey",
        "access_key",
        "accesskey",
        "auth_key",
        "client_secret",
        "session_key",
        "signing_key",
        "encryption_key",
        "master_key",
        "webhook_secret",
        "dsn",
        "cookie",
    ];
    if PARTS.iter().any(|p| n.contains(p)) {
        return true;
    }
    // FOO_KEY, FOO_PASS, FOO_PWD, FOO_AUTH, DATABASE_URL-like with creds is handled by the URL rule
    n == "key" || n == "pass" || n.ends_with("_key") || n.ends_with("_pass") || n.ends_with("_pwd") || n.ends_with("_auth")
}

/// Values that are obviously not secrets: placeholders, references, types.
fn placeholder(v: &str) -> bool {
    let v = v.trim();
    let l = v.to_ascii_lowercase();
    v.len() < 4
        || v.starts_with(TAG_PREFIX)
        || v.starts_with('$')
        || v.starts_with('<')
        || v.starts_with('{')
        || v.starts_with('%')
        || v.chars().all(|c| c == '*' || c == 'x' || c == 'X' || c == '.' || c == '-' || c == '_')
        || matches!(
            l.as_str(),
            "true"
                | "false"
                | "null"
                | "none"
                | "nil"
                | "undefined"
                | "changeme"
                | "change_me"
                | "secret"
                | "password"
                | "token"
                | "required"
                | "optional"
        )
        || l.starts_with("your")
        || l.starts_with("my_")
        || l.starts_with("example")
        || l.contains("placeholder")
        || l.contains("process.env")
        || l.contains("os.environ")
        || l.contains("getenv")
        || l.starts_with("env(")
        || l.starts_with("env.")
        || l.starts_with("secrets.")
        || l.starts_with("vars.")
}

/// Bare identifiers like `string`, `str`, `getToken`: code, not secrets.
fn identifier(v: &str) -> bool {
    !v.is_empty() && v.chars().all(|c| c.is_ascii_alphabetic() || c == '_') && v.len() <= 24
}

// ───────────────────────────── patterns ─────────────────────────────

struct Rules {
    /// Whole match is the secret.
    formats: Vec<Regex>,
    /// `-----BEGIN ... PRIVATE KEY-----` blocks (also unterminated ones).
    pem: Regex,
    /// `scheme://user:pass@host`.
    url_creds: Regex,
    /// `Authorization: Bearer|Basic|Token xyz`, `--token xyz`, `-p'pw'`.
    headers: Regex,
    flags: Regex,
    /// `NAME=value` anywhere (shell, .env, grep output).
    assign: Regex,
    /// `"name": "value"` / `name = 'value'` / `name: value` (quoted or at line end).
    keyed_quoted: Regex,
    keyed_bare: Regex,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("valid secret regex");
        Rules {
            formats: [
                r"\bsk-(?:ant-(?:api|admin)\d\d-|or-v\d-|proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}",
                r"\b(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,}",
                r"\bwhsec_[A-Za-z0-9+/=]{20,}",
                r"\bgh[pousr]_[A-Za-z0-9]{30,}",
                r"\bgithub_pat_[A-Za-z0-9_]{30,}",
                r"\bglpat-[A-Za-z0-9_-]{20,}",
                r"\bxox[abposr]-[A-Za-z0-9-]{10,}",
                r"https://hooks\.slack\.com/services/[A-Za-z0-9/]+",
                r"https://discord(?:app)?\.com/api/webhooks/\d+/[A-Za-z0-9_-]+",
                r"\b(?:AKIA|ASIA|AGPA|AIDA|AROA)[0-9A-Z]{16}\b",
                r"\bAIza[0-9A-Za-z_-]{35}\b",
                r"\bya29\.[0-9A-Za-z_-]{20,}",
                r"\bnpm_[A-Za-z0-9]{36}\b",
                r"\bpypi-[A-Za-z0-9_-]{50,}",
                r"\bhf_[A-Za-z0-9]{30,}\b",
                r"\bgsk_[A-Za-z0-9]{40,}\b",
                r"\bxai-[A-Za-z0-9]{40,}\b",
                r"\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}",
                r"\bshp(?:at|ca|pa|ss)_[a-fA-F0-9]{32}\b",
                r"\bdop_v1_[a-f0-9]{64}\b",
                r"\bsq0(?:atp|csp)-[A-Za-z0-9_-]{22,}",
                r"\bAC[a-f0-9]{32}\b",
                r"\bey[JI][A-Za-z0-9_-]{10,}\.ey[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
                r"\bage-secret-key-1[0-9A-Z]{58}\b",
            ]
            .iter()
            .map(|p| r(p))
            .collect(),
            pem: r(r"(?s)(-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----)(.*?)(-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----|\z)"),
            url_creds: r(r"\b([a-zA-Z][a-zA-Z0-9+.-]*://[^:/\s@]+:)([^@/\s]{3,})@"),
            headers: r(r#"(?i)\b((?:authorization|proxy-authorization|x-api-key|api-key|x-auth-token)["']?\s*[:=]\s*["']?(?:bearer\s+|basic\s+|token\s+)?)([A-Za-z0-9._~+/=:-]{8,})"#),
            flags: r(r"(?i)(--?(?:api-?key|token|password|passwd|secret|auth-token|access-token|client-secret)(?:=|\s+))([^\s\x27\x22]{4,}|\x27[^\x27]{4,}\x27|\x22[^\x22]{4,}\x22)"),
            assign: r(r#"\b([A-Za-z_][A-Za-z0-9_]*)=("[^"\n]*"|'[^'\n]*'|[^\s"';&|]+)"#),
            keyed_quoted: r(r#"(?i)(["']?)([A-Za-z0-9_.-]{2,48})(["']?\s*(?::|=|=>|:=)\s*)(["'])([^"'\n]{4,})(["'])"#),
            keyed_bare: r(r"(?im)^([ \t]*(?:\d+[:\t]\s*)?[-*]?\s*)([A-Za-z0-9_.-]{2,48})(\s*[:=]\s*)([^\s#;,(){}\[\]<>]{4,})[ \t]*$"),
        }
    })
}

/// Secrets this machine already knows about: secret-named environment
/// variables and gianni's own API key. Matched by exact value.
fn known() -> &'static [(String, String)] {
    KNOWN.get_or_init(|| {
        let mut out: Vec<(String, String)> = std::env::vars()
            .filter(|(k, v)| secret_name(k) && v.len() >= 8 && !v.contains(char::is_whitespace) && !placeholder(v))
            .collect();
        if let Some(k) = crate::config::Config::load().api_key.filter(|k| k.len() >= 8) {
            out.push(("gianni apiKey".into(), k));
        }
        // longest first so a value containing another is replaced whole
        out.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
        out.dedup_by(|a, b| a.1 == b.1);
        out
    })
}

/// Names of the environment variables whose values are always hidden.
pub fn protected_env() -> Vec<String> {
    known().iter().map(|(k, _)| k.clone()).collect()
}

// ───────────────────────────── scrubbing ─────────────────────────────

/// Replace every credential in `s` with a placeholder. Returns the clean
/// text and how many secrets were hidden.
pub fn redact(s: &str) -> (String, usize) {
    if s.is_empty() {
        return (String::new(), 0);
    }
    let r = rules();
    let mut n = 0usize;
    let mut out = s.to_string();

    for (_, v) in known() {
        if out.contains(v.as_str()) {
            n += out.matches(v.as_str()).count();
            out = out.replace(v.as_str(), &tag(v));
        }
    }
    out = r
        .pem
        .replace_all(&out, |c: &Captures| {
            let body = c[2].trim();
            if body.is_empty() || body.starts_with(TAG_PREFIX) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}\n{}\n{}", &c[1], tag(body), &c[3])
        })
        .into_owned();
    for re in &r.formats {
        if !re.is_match(&out) {
            continue;
        }
        out = re
            .replace_all(&out, |c: &Captures| {
                n += 1;
                tag(&c[0])
            })
            .into_owned();
    }
    out = r
        .url_creds
        .replace_all(&out, |c: &Captures| {
            if placeholder(&c[2]) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{}@", &c[1], tag(&c[2]))
        })
        .into_owned();
    out = r
        .headers
        .replace_all(&out, |c: &Captures| {
            if placeholder(&c[2]) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{}", &c[1], tag(&c[2]))
        })
        .into_owned();
    out = r
        .flags
        .replace_all(&out, |c: &Captures| {
            let v = c[2].trim_matches(['\'', '"']);
            if placeholder(v) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{}", &c[1], tag(v))
        })
        .into_owned();
    out = r
        .assign
        .replace_all(&out, |c: &Captures| {
            let v = c[2].trim_matches(['\'', '"']);
            if !secret_name(&c[1]) || placeholder(v) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}={}", &c[1], tag(v))
        })
        .into_owned();
    out = r
        .keyed_quoted
        .replace_all(&out, |c: &Captures| {
            let v = &c[5];
            if !secret_name(&c[2]) || placeholder(v) || v.contains(char::is_whitespace) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{}{}{}{}{}", &c[1], &c[2], &c[3], &c[4], tag(v), &c[6])
        })
        .into_owned();
    out = r
        .keyed_bare
        .replace_all(&out, |c: &Captures| {
            let v = &c[4];
            let dotted_ref =
                v.contains('.') && v.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '_') && !v.chars().any(|c| c.is_ascii_digit());
            if !secret_name(&c[2]) || placeholder(v) || identifier(v) || dotted_ref {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{}{}{}", &c[1], &c[2], &c[3], tag(v))
        })
        .into_owned();
    (out, n)
}

/// [`redact`] and count it in the session total.
pub fn scrub(s: &str) -> (String, usize) {
    let (out, n) = redact(s);
    TOTAL.fetch_add(n, Ordering::Relaxed);
    (out, n)
}

/// `.env`-style files: every value is hidden, whatever its name, except
/// harmless ones (booleans, small numbers, plain hosts/paths, URLs without
/// credentials).
pub fn redact_env_file(s: &str) -> (String, usize) {
    static LINE: OnceLock<Regex> = OnceLock::new();
    let re = LINE.get_or_init(|| Regex::new(r#"(?m)^(\s*(?:export\s+)?[A-Za-z_][A-Za-z0-9_.-]*\s*=\s*)(.*?)\s*$"#).unwrap());
    let mut n = 0;
    let out = re
        .replace_all(s, |c: &Captures| {
            let raw = c[2].trim();
            let (q, v) = match raw.chars().next() {
                Some(ch @ ('"' | '\'')) if raw.len() >= 2 && raw.ends_with(ch) => (ch.to_string(), &raw[1..raw.len() - 1]),
                _ => (String::new(), raw.split(" #").next().unwrap_or(raw).trim()),
            };
            if harmless_env_value(v) {
                return c[0].to_string();
            }
            n += 1;
            format!("{}{q}{}{q}", &c[1], tag(v))
        })
        .into_owned();
    TOTAL.fetch_add(n, Ordering::Relaxed);
    let (out, m) = scrub(&out);
    (out, n + m)
}

fn harmless_env_value(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    if placeholder(v) || v.is_empty() {
        return true;
    }
    if matches!(
        l.as_str(),
        "yes"
            | "no"
            | "on"
            | "off"
            | "dev"
            | "development"
            | "prod"
            | "production"
            | "test"
            | "staging"
            | "debug"
            | "info"
            | "warn"
            | "error"
            | "localhost"
    ) {
        return true;
    }
    if v.len() <= 6 && v.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return true; // ports, versions, small numbers
    }
    if (l.starts_with("http://") || l.starts_with("https://") || l.contains("://"))
        && !l.contains('@')
        && !l.contains("token=")
        && !l.contains("key=")
    {
        return true;
    }
    v.starts_with('/') || v.starts_with("./") || v.starts_with("~/")
}

/// Files whose whole content is credentials (read with [`redact_env_file`]).
pub fn is_env_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n == ".env" || n.starts_with(".env.") || n.ends_with(".env") || n == ".envrc" || n == ".dev.vars")
        && !n.ends_with(".example")
        && !n.ends_with(".sample")
        && !n.ends_with(".template")
        && !n.ends_with(".dist")
        && !n.ends_with(".defaults")
}

// ───────────────────────────── restoring ─────────────────────────────

/// Put real values back in text the model wrote (file edits). Fails when a
/// placeholder can't be restored (e.g. it came from a previous run), so a
/// literal `[REDACTED:…]` never ends up on disk in place of a secret.
pub fn restore(s: &str) -> Result<String, String> {
    if !s.contains(TAG_PREFIX) {
        return Ok(s.to_string());
    }
    static TAG: OnceLock<Regex> = OnceLock::new();
    let re = TAG.get_or_init(|| Regex::new(r"\[REDACTED:[0-9a-f]{6}\]").unwrap());
    let v = vault().lock().unwrap();
    let mut missing = Vec::new();
    let out = re
        .replace_all(s, |c: &Captures| match v.get(&c[0]) {
            Some(real) => real.clone(),
            None => {
                missing.push(c[0].to_string());
                c[0].to_string()
            }
        })
        .into_owned();
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(format!(
            "{} is a placeholder for a secret gianni can no longer restore (it was hidden in an earlier session). Read the file again to get a fresh placeholder, or ask the user to set the value themselves.",
            missing.join(", ")
        ))
    }
}

/// Restore placeholders in the string fields of a file-edit tool call.
pub fn restore_args(args: &mut serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    match args {
        Value::String(s) => {
            if s.contains(TAG_PREFIX) {
                *s = restore(s)?;
            }
        }
        Value::Array(a) => {
            for x in a {
                restore_args(x)?;
            }
        }
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k != "path" {
                    restore_args(x)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub const PROMPT_NOTE: &str = "- Secrets are hidden from you: credentials in files, command output, history and messages arrive as placeholders like `[REDACTED:3f9a1c]`. Never try to reveal, guess or work around them. You may copy a placeholder into edit_file/write_file: gianni restores the real value locally. To use a secret in a command, reference its environment variable (`$OPENAI_API_KEY`) or `source` the file instead of the value.";

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(s: &str) -> String {
        redact(s).0
    }

    #[test]
    fn known_formats() {
        // fake fixtures, assembled at runtime so they never appear literally in the source
        for parts in [
            ["sk-or-v1-", "0123456789abcdef0123456789abcdef"],
            ["sk-ant-api03-", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"],
            ["sk-proj-", "AAAAAAAAAAAAAAAAAAAAAAAA1234"],
            ["sk_live_", "51HabcdefghijklmnopQRST"],
            ["ghp_", "abcdefghijklmnopqrstuvwxyz0123456789"],
            ["github_pat_", "11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyz"],
            ["glpat-", "abcdefghij0123456789"],
            ["xoxb-", "1234567890-abcdefghij"],
            ["AKIA", "IOSFODNN7EXAMPLE"],
            ["AIza", "SyA-abcdefghijklmnopqrstuvwxyz01234"],
            ["npm_", "abcdefghijklmnopqrstuvwxyz0123456789"],
            ["hf_", "abcdefghijklmnopqrstuvwxyzABCDEFGH"],
            ["eyJ", "hbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"],
        ] {
            let secret = parts.concat();
            let secret = secret.as_str();
            let out = clean(&format!("value: {secret} end"));
            assert!(!out.contains(secret), "{secret} leaked: {out}");
            assert!(out.contains("[REDACTED:"), "{out}");
        }
    }

    #[test]
    fn named_values() {
        let s = clean("export OPENAI_API_KEY=abc123def456 && MYSQL_PWD=hunter22 mysql -u root");
        assert!(!s.contains("abc123def456") && !s.contains("hunter22"), "{s}");
        let s = clean(r#"{"apiKey": "f00b4rb4zqux", "name": "gianni"}"#);
        assert!(!s.contains("f00b4rb4zqux") && s.contains("gianni"), "{s}");
        let s = clean("password: Sup3r!Secret\nuser: admin");
        assert!(!s.contains("Sup3r!Secret") && s.contains("admin"), "{s}");
        let s = clean("curl -H 'Authorization: Bearer abcdefghijklmnop' https://u:pw1234@x.com");
        assert!(!s.contains("abcdefghijklmnop") && !s.contains("pw1234") && s.contains("https://u:"), "{s}");
        assert!(!clean("git push --token=abc123xyz").contains("abc123xyz"));
        let k = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\nAAAA\n-----END OPENSSH PRIVATE KEY-----";
        let s = clean(k);
        assert!(!s.contains("b3BlbnNzaC1rZXktdjEAAAAA") && s.contains("END OPENSSH PRIVATE KEY"), "{s}");
    }

    #[test]
    fn leaves_code_alone() {
        for code in [
            "const token = req.headers.authorization;",
            "  password: string;",
            "  password: string",
            "let api_key = std::env::var(\"API_KEY\")?;",
            "API_KEY=${API_KEY}",
            "OPENAI_API_KEY=your-key-here",
            "token: process.env.GITHUB_TOKEN",
            "fn get_token(&self) -> String {",
            "secret_key = settings.SECRET_KEY",
            "PWD=/home/user",
            "ls -la && git status",
            "SSH_KEY_PATH=/home/u/.ssh/id_rsa",
        ] {
            assert_eq!(clean(code), code, "touched: {code}");
        }
    }

    #[test]
    fn env_files_hide_every_value() {
        let src = format!(
            "# db\nDATABASE_HOST=localhost\nPORT=5432\nSTRIPE={}\nMY_SERVICE=abc123xyzw\nDEBUG=true\nAPI_URL=https://api.example.com\n",
            ["sk", "_live_", "abcdefghijklmnopqrst"].concat()
        );
        let (out, n) = redact_env_file(&src);
        assert!(out.contains("DATABASE_HOST=localhost") && out.contains("PORT=5432") && out.contains("DEBUG=true"));
        assert!(out.contains("API_URL=https://api.example.com"));
        assert!(!out.contains("abc123xyzw") && !out.contains("sk_live"), "{out}");
        assert_eq!(n, 2);
        assert!(is_env_file(".env.local") && is_env_file("prod.env") && !is_env_file(".env.example"));
    }

    #[test]
    fn placeholders_round_trip() {
        let (out, _) = redact("TOKEN=s3cr3t-value-123");
        assert!(!out.contains("s3cr3t"));
        let tag = out.trim_start_matches("TOKEN=").to_string();
        assert_eq!(restore(&format!("NEW_TOKEN={tag}")).unwrap(), "NEW_TOKEN=s3cr3t-value-123");
        assert!(restore("x=[REDACTED:000000]").is_err());
        assert_eq!(redact(&out).0, out, "redaction is idempotent");
        let mut args = serde_json::json!({"path": "a", "edits": [{"old_string": tag.clone(), "new_string": "b"}]});
        restore_args(&mut args).unwrap();
        assert_eq!(args["edits"][0]["old_string"], "s3cr3t-value-123");
    }

    #[test]
    fn names() {
        for n in ["OPENAI_API_KEY", "GITHUB_TOKEN", "DB_PASSWORD", "aws_secret_access_key", "SENTRY_DSN", "clientSecret", "apiKey"] {
            assert!(secret_name(n), "{n}");
        }
        for n in ["PATH", "HOME", "PWD", "OLDPWD", "SSH_AUTH_SOCK", "KEY_PATH", "TERM", "NODE_ENV", "keyboard_layout"] {
            assert!(!secret_name(n), "{n}");
        }
    }
}
