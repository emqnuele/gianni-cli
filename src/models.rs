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

static MEM: std::sync::RwLock<Option<std::sync::Arc<Cache>>> = std::sync::RwLock::new(None);

fn cached() -> std::sync::Arc<Cache> {
    if let Some(c) = MEM.read().unwrap().as_ref() {
        return c.clone();
    }
    let c: Cache = std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let c = std::sync::Arc::new(c);
    *MEM.write().unwrap() = Some(c.clone());
    c
}

pub fn load() -> Cache {
    let c = cached();
    Cache { fetched_at: c.fetched_at, models: c.models.clone() }
}

pub fn lookup(id: &str) -> Option<ModelInfo> {
    let base = id.split(':').next().unwrap_or(id);
    let c = cached();
    c.models.iter().find(|m| m.id == id).or_else(|| c.models.iter().find(|m| m.id.split(':').next() == Some(base))).cloned()
}

pub fn is_stale() -> bool {
    crate::session::now() - load().fetched_at > 3 * 86_400
}

pub async fn refresh(client: &Client) -> Result<Vec<ModelInfo>, String> {
    let models = client.models().await.map_err(|e| e.to_string())?;
    let cache = Cache { fetched_at: crate::session::now(), models: models.clone() };
    if let Ok(json) = serde_json::to_vec(&cache) {
        let _ = config::write_private(&file(), &json);
    }
    *MEM.write().unwrap() = Some(std::sync::Arc::new(cache));
    Ok(models)
}

/// Context window to budget for, with a conservative default.
/// Estimated USD cost of a request from the cached price list.
pub fn estimate_cost(id: &str, prompt: u64, cached: u64, completion: u64) -> Option<f64> {
    let m = lookup(id)?;
    if m.prompt_price == 0.0 && m.completion_price == 0.0 {
        return Some(0.0);
    }
    // cached input is usually billed at ~10-25%; assume 25% to stay conservative
    let fresh = prompt.saturating_sub(cached) as f64;
    Some((fresh * m.prompt_price + cached as f64 * m.prompt_price * 0.25 + completion as f64 * m.completion_price) / 1e6)
}

pub fn context_len(id: &str) -> usize {
    lookup(id).map(|m| m.context_length as usize).filter(|n| *n >= 8_000).unwrap_or(128_000)
}

/// One entry of the model picker.
pub struct Pick {
    pub id: String,
    pub label: String,
    pub hint: String,
}

fn price_hint(m: &ModelInfo) -> String {
    let price = if m.prompt_price == 0.0 && m.completion_price == 0.0 {
        "gratis".to_string()
    } else {
        format!("${:.2}/${:.2} per M", m.prompt_price, m.completion_price)
    };
    format!("{price} · {} contesto", crate::ui::theme::human_tokens(m.context_length))
}

/// Providers whose newest models are worth surfacing automatically.
const MAJOR: &[&str] = &["anthropic", "openai", "google", "x-ai", "deepseek", "qwen", "moonshotai", "z-ai", "minimax", "mistralai"];

/// The picker list: the curated suggestions that still exist in the live
/// catalog, the newest tool-capable model of each major provider, and the
/// best free ones. Works offline (curated list only) when there's no cache.
pub fn recommended(current: &str) -> Vec<Pick> {
    let c = cached();
    let have = |id: &str| c.models.iter().find(|m| m.id == id);
    let mut out: Vec<Pick> = Vec::new();
    let push = |out: &mut Vec<Pick>, id: &str, label: String, hint: String| {
        if !out.iter().any(|p| p.id == id) {
            out.push(Pick { id: id.to_string(), label, hint });
        }
    };
    if let Some(m) = have(current) {
        push(&mut out, current, "attuale".into(), price_hint(m));
    } else if !current.is_empty() {
        push(&mut out, current, "attuale".into(), String::new());
    }
    for s in crate::config::SUGGESTED_MODELS {
        match have(s.id) {
            Some(m) => push(&mut out, s.id, s.label.to_string(), price_hint(m)),
            None if c.models.is_empty() => push(&mut out, s.id, s.label.to_string(), String::new()),
            None => {} // retired from the catalog
        }
    }
    if c.models.is_empty() {
        return out;
    }
    let recent = crate::session::now() - 150 * 86_400;
    for prov in MAJOR {
        let newest = c
            .models
            .iter()
            .filter(|m| m.tools && m.created > recent && m.id.starts_with(&format!("{prov}/")) && !m.id.contains(":free"))
            .filter(|m| !m.id.contains("embed") && !m.id.contains("audio") && !m.id.contains("image"))
            .max_by_key(|m| m.created);
        if let Some(m) = newest {
            let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
            push(&mut out, &m.id, format!("novità · {name}"), price_hint(m));
        }
    }
    let mut free: Vec<&ModelInfo> = c.models.iter().filter(|m| m.tools && m.id.ends_with(":free")).collect();
    free.sort_by_key(|m| std::cmp::Reverse((m.context_length / 32_000, m.created)));
    for m in free.into_iter().take(3) {
        let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
        push(&mut out, &m.id, format!("gratis · {name}"), price_hint(m));
    }
    out
}

/// Catalog search: every word must match the id or the name; newest first.
pub fn search(q: &str, limit: usize) -> Vec<Pick> {
    let c = cached();
    let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
    let mut hits: Vec<&ModelInfo> = c
        .models
        .iter()
        .filter(|m| {
            let hay = format!("{} {}", m.id, m.name).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    hits.sort_by_key(|m| (std::cmp::Reverse(m.tools), std::cmp::Reverse(m.created)));
    hits.into_iter()
        .take(limit)
        .map(|m| Pick {
            id: m.id.clone(),
            label: if m.tools { m.name.clone() } else { format!("{} (senza tool)", m.name) },
            hint: price_hint(m),
        })
        .collect()
}

pub fn known(id: &str) -> bool {
    cached().models.iter().any(|m| m.id == id)
}

pub fn catalog_empty() -> bool {
    cached().models.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, created: i64, tools: bool) -> ModelInfo {
        ModelInfo { id: id.into(), name: id.into(), context_length: 128_000, prompt_price: 1.0, completion_price: 2.0, tools, created }
    }

    #[test]
    fn recommends_live_and_curated() {
        let now = crate::session::now();
        let cache = Cache {
            fetched_at: now,
            models: vec![
                m("anthropic/claude-sonnet-4.5", now - 400 * 86_400, true),
                m("anthropic/claude-new-9", now - 5 * 86_400, true),
                m("openai/old-thing", now - 900 * 86_400, true),
                m("qwen/qwen3.6-plus", now - 30 * 86_400, true),
                m("foo/bar:free", now, true),
            ],
        };
        *MEM.write().unwrap() = Some(std::sync::Arc::new(cache));
        let r = recommended("anthropic/claude-sonnet-4.5");
        let ids: Vec<&str> = r.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids[0], "anthropic/claude-sonnet-4.5");
        assert!(ids.contains(&"anthropic/claude-new-9"), "newest per provider: {ids:?}");
        assert!(!ids.contains(&"openai/old-thing"), "old models are not novelties");
        assert!(!ids.contains(&"moonshotai/kimi-k2.6"), "retired curated models are dropped");
        assert!(ids.contains(&"foo/bar:free"));
        assert_eq!(search("claude new", 5)[0].id, "anthropic/claude-new-9");
        *MEM.write().unwrap() = None;
    }
}
