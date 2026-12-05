//! Cached model metadata (context length, pricing, tool support).

use crate::api::{Client, ModelInfo};
use crate::config;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
pub struct Cache {
    pub fetched_at: i64,
    pub models: Vec<ModelInfo>,
}

fn file() -> std::path::PathBuf {
    config::path("models.json")
}

pub fn load() -> Cache {
    std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn lookup(id: &str) -> Option<ModelInfo> {
    let base = id.split(':').next().unwrap_or(id);
    let c = load();
    c.models.iter().find(|m| m.id == id).or_else(|| c.models.iter().find(|m| m.id.split(':').next() == Some(base))).cloned()
}

pub fn is_stale() -> bool {
    crate::session::now() - load().fetched_at > 3 * 86_400
}

pub async fn refresh(client: &Client) -> Result<Vec<ModelInfo>, String> {
    let models = client.models().await.map_err(|e| e.to_string())?;
    if !models.is_empty() {
        let cache = Cache { fetched_at: crate::session::now(), models: models.clone() };
        if let Ok(json) = serde_json::to_vec(&cache) {
            let _ = config::write_private(&file(), &json);
        }
    }
    Ok(models)
}

/// Context window to budget for, with a conservative default.
pub fn context_len(id: &str) -> usize {
    lookup(id).map(|m| m.context_length as usize).filter(|n| *n >= 8_000).unwrap_or(128_000)
}
