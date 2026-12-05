//! Conversation persistence, per terminal.
//!
//! A session is tied to the shell it was started from (via the shell hook's
//! `GIANNI_SHELL_PID`, falling back to the parent pid), expires after a few
//! idle hours, and can be resumed from any terminal with `gianni -c`.

use crate::config::{self, write_private};
use crate::permissions::Rule;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

const IDLE_RESET_SECS: i64 = 6 * 3600;
const KEEP_DAYS: u64 = 14;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_type")]
    pub kind: String,
    pub function: FunctionCall,
}

fn function_type() -> String {
    "function".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Provider reasoning blocks that must be echoed back on tool turns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_details: Vec<Value>,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Message {
            role: "user".into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_details: vec![],
        }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Message { role: "assistant".into(), ..Message::user(content) }
    }
    pub fn tool(id: &str, name: &str, content: impl Into<String>) -> Self {
        Message { role: "tool".into(), tool_call_id: Some(id.into()), name: Some(name.into()), ..Message::user(content) }
    }
    pub fn est_tokens(&self) -> usize {
        let mut n = self.content.len();
        if let Some(tc) = &self.tool_calls {
            n += tc.iter().map(|t| t.function.arguments.len() + t.function.name.len() + 20).sum::<usize>();
        }
        n / 4 + 4
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub turn: usize,
    pub path: String,
    /// None when the file did not exist before.
    pub original: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub cost: f64,
    pub requests: u64,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.cached_tokens += other.cached_tokens;
        self.cost += other.cost;
        self.requests += other.requests;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Todo {
    pub content: String,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub created: i64,
    pub updated: i64,
    pub cwd: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// Summary of older messages removed by compaction.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub todos: Vec<Todo>,
    #[serde(default)]
    pub turn: usize,
    /// Unix time of the last shell command already shown to the model.
    #[serde(default)]
    pub shell_seen: i64,
    /// Tokens the model actually saw on the last request (prompt + reply);
    /// 0 when unknown (e.g. right after compaction).
    #[serde(default)]
    pub context_tokens: u64,
    /// Spending split by model id.
    #[serde(default)]
    pub by_model: std::collections::BTreeMap<String, Usage>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Identifier of the terminal we are running in.
pub fn terminal_key() -> String {
    if let Ok(k) = std::env::var("GIANNI_SESSION") {
        if !k.is_empty() {
            return sanitize(&k);
        }
    }
    if let Ok(p) = std::env::var("GIANNI_SHELL_PID") {
        if !p.is_empty() {
            return sanitize(&p);
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::process::parent_id().to_string()
    }
    #[cfg(not(unix))]
    {
        "default".into()
    }
}

fn sanitize(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect()
}

fn dir() -> PathBuf {
    config::path("sessions")
}

fn pointer(key: &str) -> PathBuf {
    config::path("terminals").join(key)
}

impl Session {
    pub fn new(cwd: &str) -> Self {
        let t = now();
        Session {
            id: format!("{}-{:x}", chrono::Local::now().format("%Y%m%d-%H%M%S"), std::process::id()),
            created: t,
            updated: t,
            cwd: cwd.to_string(),
            title: None,
            messages: vec![],
            summary: None,
            usage: Usage::default(),
            checkpoints: vec![],
            rules: vec![],
            todos: vec![],
            turn: 0,
            shell_seen: 0,
            context_tokens: 0,
            by_model: Default::default(),
        }
    }

    pub fn file(&self) -> PathBuf {
        dir().join(format!("{}.json", self.id))
    }

    fn load_id(id: &str) -> Option<Session> {
        let s = std::fs::read_to_string(dir().join(format!("{}.json", sanitize(id)))).ok()?;
        let mut sess: Session = serde_json::from_str(&s).ok()?;
        sess.repair();
        Some(sess)
    }

    /// The session for this terminal, or a fresh one when idle for too long.
    pub fn for_terminal(cwd: &str) -> Session {
        cleanup();
        let key = terminal_key();
        if let Ok(id) = std::fs::read_to_string(pointer(&key)) {
            if let Some(s) = Session::load_id(id.trim()) {
                if now() - s.updated < IDLE_RESET_SECS {
                    return s;
                }
            }
        }
        Session::new(cwd)
    }

    /// Most recently updated session from any terminal.
    pub fn most_recent() -> Option<Session> {
        let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
        for e in std::fs::read_dir(dir()).ok()?.flatten() {
            let Ok(m) = e.metadata().and_then(|m| m.modified()) else { continue };
            if best.as_ref().is_none_or(|(t, _)| m > *t) {
                best = Some((m, e.path()));
            }
        }
        let (_, path) = best?;
        let id = path.file_stem()?.to_str()?.to_string();
        Session::load_id(&id)
    }

    /// Saved sessions, most recent first.
    pub fn list() -> Vec<(std::time::SystemTime, Session)> {
        let mut list: Vec<(std::time::SystemTime, Session)> = std::fs::read_dir(dir())
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                    .filter_map(|e| {
                        let t = e.metadata().ok()?.modified().ok()?;
                        let s: Session = serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()?;
                        Some((t, s))
                    })
                    .collect()
            })
            .unwrap_or_default();
        list.sort_by_key(|e| std::cmp::Reverse(e.0));
        list
    }

    pub fn save(&mut self) {
        self.updated = now();
        if self.messages.is_empty() && self.checkpoints.is_empty() {
            return;
        }
        if let Ok(json) = serde_json::to_vec(self) {
            let _ = write_private(&self.file(), &json);
            let _ = write_private(&pointer(&terminal_key()), self.id.as_bytes());
        }
    }

    /// Detach this terminal from its session (next run starts fresh).
    pub fn forget_terminal() {
        let _ = std::fs::remove_file(pointer(&terminal_key()));
    }

    /// Make sure every assistant tool call has a matching tool result, which
    /// providers require. v1 could leave dangling calls behind.
    pub fn repair(&mut self) {
        let mut fixed: Vec<Message> = Vec::with_capacity(self.messages.len());
        let msgs = std::mem::take(&mut self.messages);
        let mut i = 0;
        while i < msgs.len() {
            let m = msgs[i].clone();
            i += 1;
            if m.role == "tool" {
                // orphan tool result: drop unless the previous assistant asked for it
                let wanted = fixed
                    .iter()
                    .rev()
                    .find(|x| x.role == "assistant")
                    .and_then(|a| a.tool_calls.as_ref())
                    .is_some_and(|tc| tc.iter().any(|t| Some(&t.id) == m.tool_call_id.as_ref()));
                if wanted {
                    fixed.push(m);
                }
                continue;
            }
            let calls = m.tool_calls.clone().unwrap_or_default();
            fixed.push(m);
            if calls.is_empty() {
                continue;
            }
            let mut seen = Vec::new();
            while i < msgs.len() && msgs[i].role == "tool" {
                let id = msgs[i].tool_call_id.clone().unwrap_or_default();
                if calls.iter().any(|c| c.id == id) && !seen.contains(&id) {
                    seen.push(id);
                    fixed.push(msgs[i].clone());
                }
                i += 1;
            }
            for c in calls {
                if !seen.contains(&c.id) {
                    fixed.push(Message::tool(&c.id, &c.function.name, "(interrupted: no result)"));
                }
            }
        }
        self.messages = fixed;
    }

    pub fn est_tokens(&self) -> usize {
        self.messages.iter().map(|m| m.est_tokens()).sum::<usize>() + self.summary.as_ref().map(|s| s.len() / 4).unwrap_or(0)
    }
}

/// Delete sessions untouched for two weeks (at most once a day).
fn cleanup() {
    let marker = config::path("sessions/.cleanup");
    let fresh = std::fs::metadata(&marker).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default().as_secs() < 86_400);
    if fresh {
        return;
    }
    config::ensure_dir(&dir());
    let _ = std::fs::write(&marker, b"");
    let cutoff = std::time::Duration::from_secs(KEEP_DAYS * 86_400);
    for sub in ["sessions", "terminals"] {
        if let Ok(rd) = std::fs::read_dir(config::path(sub)) {
            for e in rd.flatten() {
                let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > cutoff);
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_adds_missing_tool_results() {
        let mut s = Session::new("/");
        s.messages.push(Message::user("hi"));
        let mut a = Message::assistant("");
        a.tool_calls = Some(vec![
            ToolCall {
                id: "1".into(),
                kind: "function".into(),
                function: FunctionCall { name: "read_file".into(), arguments: "{}".into() },
            },
            ToolCall {
                id: "2".into(),
                kind: "function".into(),
                function: FunctionCall { name: "read_file".into(), arguments: "{}".into() },
            },
        ]);
        s.messages.push(a);
        s.messages.push(Message::tool("1", "read_file", "ok"));
        s.messages.push(Message::tool("zzz", "read_file", "orphan"));
        s.repair();
        let ids: Vec<_> = s.messages.iter().filter(|m| m.role == "tool").map(|m| m.tool_call_id.clone().unwrap()).collect();
        assert_eq!(ids, vec!["1", "2"]);
    }
}
