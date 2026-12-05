//! Self-update from GitHub releases, plus a non-blocking daily check that
//! tells the user when a newer version is out.

use crate::config;
use crate::ui::{self, theme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REPO: &str = "emqnuele/gianni-cli";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TARGET: &str = env!("GIANNI_TARGET");

/// Parse "v2.1.0" / "2.1.0" / "2.1.0-beta" into a comparable triple.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Check {
    checked_at: i64,
    latest: String,
}

fn check_file() -> PathBuf {
    config::path("update.json")
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("gianni/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .expect("http client")
}

/// Latest release tag from GitHub.
/// Test/mirror override: `<base>/latest` answers like GitHub's API and
/// assets live at `<base>/download/<tag>/<name>`.
fn mirror() -> Option<String> {
    std::env::var("GIANNI_RELEASE_MIRROR").ok().filter(|s| !s.is_empty()).map(|s| s.trim_end_matches('/').to_string())
}

pub async fn latest_tag() -> Result<String, String> {
    let url = match mirror() {
        Some(m) => format!("{m}/latest"),
        None => format!("https://api.github.com/repos/{REPO}/releases/latest"),
    };
    let res = http()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("rete: {e}"))?;
    if res.status().as_u16() == 404 {
        return Err("nessuna release pubblicata".into());
    }
    if !res.status().is_success() {
        return Err(format!("GitHub ha risposto HTTP {}", res.status()));
    }
    let v: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    v.get("tag_name").and_then(|t| t.as_str()).map(|t| t.to_string()).ok_or_else(|| "risposta di GitHub senza tag".into())
}

fn disabled() -> bool {
    std::env::var_os("GIANNI_NO_UPDATE_CHECK").is_some() || std::env::var_os("CI").is_some() || !config::Config::load().update_check
}

/// The newer version recorded by the last background check, if any.
pub fn available() -> Option<String> {
    if disabled() {
        return None;
    }
    let c: Check = serde_json::from_str(&std::fs::read_to_string(check_file()).ok()?).ok()?;
    is_newer(&c.latest, VERSION).then(|| c.latest.trim_start_matches('v').to_string())
}

/// Refresh the cached "latest version" at most once a day, in the background.
pub fn check_in_background() {
    if disabled() {
        return;
    }
    let last: Check = std::fs::read_to_string(check_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if crate::session::now() - last.checked_at < 86_400 {
        return;
    }
    tokio::spawn(async {
        let latest = tokio::time::timeout(Duration::from_secs(8), latest_tag()).await;
        let latest = match latest {
            Ok(Ok(t)) => t,
            _ => return,
        };
        let c = Check { checked_at: crate::session::now(), latest };
        if let Ok(json) = serde_json::to_vec(&c) {
            let _ = config::write_private(&check_file(), &json);
        }
    });
}

fn asset_name() -> String {
    if cfg!(windows) {
        format!("gianni-{TARGET}.exe")
    } else {
        format!("gianni-{TARGET}")
    }
}

async fn download(url: &str) -> Result<Vec<u8>, String> {
    let res = http().get(url).timeout(Duration::from_secs(300)).send().await.map_err(|e| format!("rete: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("download fallito (HTTP {}): {url}", res.status()));
    }
    Ok(res.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Expected checksum of `name` from a `sha256sum`-style file.
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name).then(|| hash.to_lowercase())
    })
}

/// Replace the running executable with `data`.
fn replace_exe(exe: &Path, data: &[u8]) -> Result<(), String> {
    let dir = exe.parent().ok_or("percorso dell'eseguibile non valido")?;
    let tmp = dir.join(format!(".gianni-update-{}", std::process::id()));
    std::fs::write(&tmp, data).map_err(|e| format!("non posso scrivere in {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        // a running .exe can't be overwritten, but it can be renamed away
        let old = exe.with_extension("old.exe");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, exe).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("non posso sostituire {}: {e}", exe.display())
    })
}

/// `gianni update`.
pub async fn run(force: bool) -> Result<(), String> {
    if TARGET.is_empty() {
        return Err("piattaforma sconosciuta: reinstalla con install.sh".into());
    }
    ui::spinner::start("Controllo l'ultima versione");
    let tag = latest_tag().await;
    ui::spinner::stop();
    let tag = tag?;
    let latest = tag.trim_start_matches('v');
    if !force && !is_newer(&tag, VERSION) {
        ui::success(&format!("sei già all'ultima versione ({VERSION})"));
        let _ = config::write_private(
            &check_file(),
            &serde_json::to_vec(&Check { checked_at: crate::session::now(), latest: tag.clone() }).unwrap_or_default(),
        );
        return Ok(());
    }
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    let base = match mirror() {
        Some(m) => format!("{m}/download/{tag}"),
        None => format!("https://github.com/{REPO}/releases/download/{tag}"),
    };
    let name = asset_name();
    ui::spinner::start(&format!("Scarico gianni {latest} per {TARGET}"));
    let (bin_url, sums_url) = (format!("{base}/{name}"), format!("{base}/SHA256SUMS"));
    let (bin, sums) = tokio::join!(download(&bin_url), download(&sums_url));
    ui::spinner::stop();
    let bin = bin?;
    let sums = String::from_utf8_lossy(&sums?).to_string();
    let expected = checksum_for(&sums, &name).ok_or("checksum mancante nella release: aggiornamento annullato")?;
    let actual = hex(&Sha256::digest(&bin));
    if actual != expected {
        return Err("checksum non valido: il file scaricato è corrotto, aggiornamento annullato".into());
    }
    replace_exe(&exe, &bin)?;
    let _ = config::write_private(
        &check_file(),
        &serde_json::to_vec(&Check { checked_at: crate::session::now(), latest: tag.clone() }).unwrap_or_default(),
    );
    ui::success(&format!("aggiornato: {VERSION} → {latest} ({})", theme::tilde(&exe)));
    ui::hint(&format!("novità: https://github.com/{REPO}/releases/tag/{tag}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(is_newer("v2.0.10", "2.0.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("v1.9.9", "2.0.0"));
        assert!(!is_newer("nightly", "2.0.0"));
        assert_eq!(parse_version("v3.1"), Some((3, 1, 0)));
    }

    #[test]
    fn reads_checksum_files() {
        let sums = "abc123  gianni-x86_64-unknown-linux-gnu\nDEF456 *gianni-x86_64-pc-windows-msvc.exe\n";
        assert_eq!(checksum_for(sums, "gianni-x86_64-unknown-linux-gnu").as_deref(), Some("abc123"));
        assert_eq!(checksum_for(sums, "gianni-x86_64-pc-windows-msvc.exe").as_deref(), Some("def456"));
        assert_eq!(checksum_for(sums, "nope"), None);
        assert_eq!(hex(&Sha256::digest(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn knows_its_target() {
        assert!(!TARGET.is_empty());
    }
}
