//! `gianni init <shell>`: shell integration that logs every command with its
//! exit code and directory, so the agent knows exactly what just failed.

pub fn detect_shell() -> String {
    crate::context::shell_name()
}

pub fn rc_file(shell: &str) -> Option<std::path::PathBuf> {
    let home = dirs::home_dir()?;
    Some(match shell {
        "zsh" => home.join(".zshrc"),
        "bash" => {
            if cfg!(target_os = "macos") && !home.join(".bashrc").exists() {
                home.join(".bash_profile")
            } else {
                home.join(".bashrc")
            }
        }
        "fish" => home.join(".config/fish/config.fish"),
        _ => return None,
    })
}

pub fn init_line(shell: &str) -> String {
    match shell {
        "fish" => "gianni init fish | source".into(),
        other => format!("eval \"$(gianni init {other})\""),
    }
}

pub fn script(shell: &str) -> Option<&'static str> {
    match shell {
        "zsh" => Some(ZSH),
        "bash" => Some(BASH),
        "fish" => Some(FISH),
        _ => None,
    }
}

const ZSH: &str = r#"# gianni shell integration (zsh)
export GIANNI_SHELL_PID=$$
typeset -g __gianni_log="${GIANNI_HOME:-$HOME/.gianni}/shell/$$.log"
( umask 077; mkdir -p "${__gianni_log:h}" && : >>| "$__gianni_log" ) 2>/dev/null
zmodload zsh/datetime 2>/dev/null
typeset -g __gianni_cmd=""
# a leading space means "don't remember this one" (like HIST_IGNORE_SPACE)
__gianni_preexec() { [[ "$1" == " "* ]] && __gianni_cmd="" || __gianni_cmd="$1" }
__gianni_precmd() {
  local s=$?
  if [[ -n "$__gianni_cmd" ]]; then
    print -r -- "${EPOCHSECONDS:-0}"$'\t'"$s"$'\t'"$PWD"$'\t'"${__gianni_cmd//$'\n'/ ⏎ }" >>| "$__gianni_log"
    __gianni_cmd=""
  fi
  return $s
}
autoload -Uz add-zsh-hook
add-zsh-hook preexec __gianni_preexec
precmd_functions=(__gianni_precmd ${precmd_functions:#__gianni_precmd})
"#;

const BASH: &str = r#"# gianni shell integration (bash)
export GIANNI_SHELL_PID=$$
__gianni_log="${GIANNI_HOME:-$HOME/.gianni}/shell/$$.log"
( umask 077; mkdir -p "$(dirname "$__gianni_log")" && : >> "$__gianni_log" ) 2>/dev/null
__gianni_last=""
__gianni_ready=""
__gianni_precmd() {
  local s=$? line n c
  line=$(HISTTIMEFORMAT= builtin history 1)
  read -r n c <<< "$line"
  if [[ -n "$n" && "$n" != "$__gianni_last" ]]; then
    __gianni_last=$n
    if [[ -n "$__gianni_ready" && -n "$c" ]]; then
      printf '%s\t%s\t%s\t%s\n' "${EPOCHSECONDS:-$(date +%s)}" "$s" "$PWD" "$c" >> "$__gianni_log"
    fi
  fi
  __gianni_ready=1
  return $s
}
case "$PROMPT_COMMAND" in
  *__gianni_precmd*) ;;
  *) PROMPT_COMMAND="__gianni_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
esac
"#;

const FISH: &str = r#"# gianni shell integration (fish)
set -gx GIANNI_SHELL_PID $fish_pid
if set -q GIANNI_HOME
    set -g __gianni_log $GIANNI_HOME/shell/$fish_pid.log
else
    set -g __gianni_log $HOME/.gianni/shell/$fish_pid.log
end
mkdir -p (dirname $__gianni_log) 2>/dev/null; and chmod 700 (dirname $__gianni_log) 2>/dev/null
touch $__gianni_log 2>/dev/null; and chmod 600 $__gianni_log 2>/dev/null
function __gianni_postexec --on-event fish_postexec
    set -l s $status
    test -n "$argv[1]"; or return
    # fish keeps commands typed with a leading space out of history: so do we
    string match -q -- ' *' $argv[1]; and return
    printf '%s\t%s\t%s\t%s\n' (date +%s) $s $PWD (string replace -a \n ' ⏎ ' -- $argv[1]) >> $__gianni_log
end
"#;

/// Append the init line to the user's rc file (idempotent).
pub fn install(shell: &str) -> Result<std::path::PathBuf, String> {
    let rc = rc_file(shell).ok_or_else(|| format!("shell non supportata: {shell} (supportate: zsh, bash, fish)"))?;
    let existing = std::fs::read_to_string(&rc).unwrap_or_default();
    if existing.contains("gianni init") {
        return Ok(rc);
    }
    if let Some(parent) = rc.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&rc).map_err(|e| e.to_string())?;
    use std::io::Write;
    writeln!(f, "\n# gianni: comandi recenti ed exit code come contesto\n{}", init_line(shell)).map_err(|e| e.to_string())?;
    Ok(rc)
}

/// Keep hook logs small and private: owner-only permissions (logs written
/// by older hooks were world-readable), secrets masked when trimmed.
pub fn trim_log() {
    let dir = crate::config::path("shell");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if dir.is_dir() {
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if e.metadata().is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
                    let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
    let path = crate::context::hook_log();
    let Ok(meta) = std::fs::metadata(&path) else { return };
    if meta.len() < 256 * 1024 {
        return;
    }
    if let Ok(s) = std::fs::read_to_string(&path) {
        let lines: Vec<&str> = s.lines().collect();
        let keep = lines[lines.len().saturating_sub(400)..].join("\n") + "\n";
        let _ = crate::config::write_private(&path, crate::privacy::redact(&keep).0.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn scripts_exist_for_supported_shells() {
        for s in ["zsh", "bash", "fish"] {
            assert!(super::script(s).unwrap().contains("GIANNI_SHELL_PID"));
        }
        assert!(super::script("tcsh").is_none());
    }

    #[test]
    fn zsh_hook_skips_space_prefixed_commands() {
        if crate::context::which("zsh").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("gianni-hook-{}", std::process::id()));
        let script = format!(
            "{}\n__gianni_preexec ' export SECRET=1'; false; __gianni_precmd; __gianni_preexec 'ls'; true; __gianni_precmd; stat -c %a \"$__gianni_log\" 2>/dev/null || stat -f %Lp \"$__gianni_log\"",
            super::ZSH
        );
        let out = std::process::Command::new("zsh").args(["-f", "-c", &script]).env("GIANNI_HOME", &dir).output().unwrap();
        let log = std::fs::read_dir(dir.join("shell")).unwrap().flatten().next().unwrap().path();
        let body = std::fs::read_to_string(&log).unwrap();
        assert!(!body.contains("SECRET") && body.contains("\tls"), "{body}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "600");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bash_script_is_valid_syntax() {
        if crate::context::which("bash").is_none() {
            return;
        }
        let out = std::process::Command::new("bash").args(["-n", "-c", super::BASH]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}
