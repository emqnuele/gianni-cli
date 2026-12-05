//! Cached model metadata (context length, pricing, tool support).

use crate::api::{Client, ModelInfo};
use crate::config;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
pub struct Cache {
    pub fetched_at: i64,
    pub models: Vec<ModelInfo>,
    /// Live "most used for programming" ranking (OpenRouter), best first.
    #[serde(default)]
    pub ranking: Vec<String>,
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
    Cache { fetched_at: c.fetched_at, models: c.models.clone(), ranking: c.ranking.clone() }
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
    let ranked = crate::billing::Provider::of(client.base()) == crate::billing::Provider::OpenRouter;
    let (models, ranking) = tokio::join!(client.models(), async {
        if ranked {
            client.category("programming").await.unwrap_or_default()
        } else {
            vec![]
        }
    });
    let models = models.map_err(|e| e.to_string())?;
    // a server that ignores `category` returns the whole catalog: that's no ranking
    let ranking = if ranking.len() >= models.len() { vec![] } else { ranking };
    let cache = Cache { fetched_at: crate::session::now(), models: models.clone(), ranking };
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

/// Models that can drive an agent: tool calling, text chat, a real id
/// (no batch endpoints or floating `~latest` aliases).
fn usable(m: &ModelInfo) -> bool {
    let id = m.id.to_ascii_lowercase();
    m.tools
        && !id.starts_with('~')
        // routing variants (`:batch`, `:tee`, `:nitro`, `:thinking`...) aren't separate models
        && id.split_once(':').is_none_or(|(_, v)| v == "free")
        && !["embed", "-image", "audio", "tts", "whisper", "moderation", "guard", "rerank"].iter().any(|w| id.contains(w))
}

fn lab(id: &str) -> &str {
    id.split('/').next().unwrap_or(id)
}

fn display_name(m: &ModelInfo) -> String {
    let n = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
    // OpenRouter names are "Lab: Model"; the lab is already in the id
    n.split_once(": ").map(|(_, r)| r.to_string()).unwrap_or(n)
}

/// The picker list, built only from the live catalog (nothing hardcoded):
/// 1. the current model;
/// 2. OpenRouter's live ranking of the most used models for programming;
/// 3. the newest releases from the labs in that ranking;
/// 4. the best free models.
///
/// Without a ranking (other providers, local servers) it falls back to the
/// newest tool-capable models of the catalog.
pub fn recommended(current: &str) -> Vec<Pick> {
    let c = cached();
    let have = |id: &str| c.models.iter().find(|m| m.id == id);
    let mut out: Vec<Pick> = Vec::new();
    let push = |out: &mut Vec<Pick>, m: &ModelInfo, label: String| {
        if !out.iter().any(|p| p.id == m.id) {
            out.push(Pick { id: m.id.clone(), label, hint: price_hint(m) });
        }
    };
    match have(current) {
        Some(m) => push(&mut out, m, format!("{} · attuale", display_name(m))),
        None if !current.is_empty() => out.push(Pick { id: current.into(), label: "attuale".into(), hint: String::new() }),
        None => {}
    }
    let ranked: Vec<&ModelInfo> = c.ranking.iter().filter_map(|id| have(id)).filter(|m| usable(m)).collect();
    for (i, m) in ranked.iter().take(7).enumerate() {
        let tag = if i == 0 { "il più usato per programmare".to_string() } else { format!("#{} per programmare", i + 1) };
        push(&mut out, m, format!("{} · {tag}", display_name(m)));
    }

    let now = crate::session::now();
    let labs: Vec<&str> = if ranked.is_empty() {
        // no ranking: the labs that published the most agent models this year
        let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for m in c.models.iter().filter(|m| usable(m) && m.created > now - 365 * 86_400) {
            *count.entry(lab(&m.id)).or_default() += 1;
        }
        let mut v: Vec<(&str, usize)> = count.into_iter().collect();
        v.sort_by_key(|(l, n)| (std::cmp::Reverse(*n), *l));
        v.into_iter().take(8).map(|(l, _)| l).collect()
    } else {
        let mut v: Vec<&str> = Vec::new();
        for m in ranked.iter().take(15) {
            if !v.contains(&lab(&m.id)) {
                v.push(lab(&m.id));
            }
        }
        v
    };
    let fresh_days = if ranked.is_empty() { 365 } else { 60 };
    let mut fresh: Vec<&ModelInfo> = labs
        .iter()
        .filter_map(|l| {
            c.models
                .iter()
                .filter(|m| usable(m) && lab(&m.id) == *l && !m.id.contains(":free") && m.created > now - fresh_days * 86_400)
                .max_by_key(|m| m.created)
        })
        .collect();
    fresh.sort_by_key(|m| std::cmp::Reverse(m.created));
    let limit = if ranked.is_empty() { 8 } else { 4 };
    for m in fresh.into_iter().take(limit) {
        let days = (now - m.created) / 86_400;
        let when = match days {
            0 => "oggi".to_string(),
            1 => "ieri".to_string(),
            d => format!("{d} giorni fa"),
        };
        push(&mut out, m, format!("{} · novità, uscito {when}", display_name(m)));
    }

    let mut free: Vec<&ModelInfo> = c.models.iter().filter(|m| usable(m) && m.id.ends_with(":free")).collect();
    let rank_of = |m: &ModelInfo| {
        let base = m.id.trim_end_matches(":free");
        c.ranking.iter().position(|r| r == base).unwrap_or(usize::MAX)
    };
    free.sort_by_key(|m| (rank_of(m), std::cmp::Reverse(m.context_length / 64_000), std::cmp::Reverse(m.created)));
    for m in free.into_iter().take(3) {
        push(&mut out, m, display_name(m));
    }

    // local servers often report no dates or pricing: just list what's there
    if out.len() <= 1 {
        let mut all: Vec<&ModelInfo> = c.models.iter().filter(|m| usable(m)).collect();
        all.sort_by(|a, b| b.created.cmp(&a.created).then(a.id.cmp(&b.id)));
        for m in all.into_iter().take(15) {
            push(&mut out, m, display_name(m));
        }
    }
    out
}

/// The model to use when none was chosen: the top of the live ranking, or
/// the best guess from the catalog.
pub fn auto_pick() -> Option<String> {
    recommended("").into_iter().next().map(|p| p.id)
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
    // real models first: aliases (`~…-latest`) and routing variants (`:batch`) after
    let rank = |m: &ModelInfo| c.ranking.iter().position(|r| *r == m.id).unwrap_or(usize::MAX);
    hits.sort_by_key(|m| (!usable(m), !m.tools, rank(m), std::cmp::Reverse(m.created)));
    hits.into_iter()
        .take(limit)
        .map(|m| Pick {
            id: m.id.clone(),
            label: if m.tools { display_name(m) } else { format!("{} (senza tool)", display_name(m)) },
            hint: price_hint(m),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, created: i64, tools: bool) -> ModelInfo {
        ModelInfo { id: id.into(), name: id.into(), context_length: 128_000, prompt_price: 1.0, completion_price: 2.0, tools, created }
    }

    #[test]
    fn recommends_from_live_data_only() {
        let now = crate::session::now();
        let cache = Cache {
            fetched_at: now,
            models: vec![
                m("lab-a/coder-3", now - 200 * 86_400, true),
                m("lab-a/coder-4", now - 5 * 86_400, true),
                m("lab-b/fast-1", now - 90 * 86_400, true),
                m("lab-b/fast-1:batch", now - 90 * 86_400, true),
                m("lab-a/coder-4:tee", now - 2 * 86_400, true),
                m("~lab-b/fast-latest", now, true),
                m("lab-c/old-thing", now - 900 * 86_400, true),
                m("lab-c/embed-1", now, true),
                m("lab-d/chat-only", now - 3 * 86_400, false),
                m("lab-b/fast-1:free", now - 90 * 86_400, true),
                m("foo/bar:free", now, true),
            ],
            ranking: vec!["lab-b/fast-1".into(), "lab-a/coder-3".into(), "lab-d/chat-only".into()],
        };
        *MEM.write().unwrap() = Some(std::sync::Arc::new(cache));
        let r = recommended("lab-a/coder-3");
        let ids: Vec<&str> = r.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids[0], "lab-a/coder-3", "current first");
        assert_eq!(ids[1], "lab-b/fast-1", "then the live ranking");
        assert!(ids.contains(&"lab-a/coder-4"), "newest from a ranked lab: {ids:?}");
        assert!(!ids.contains(&"lab-d/chat-only"), "no tool support");
        assert!(!ids.iter().any(|i| i.starts_with('~') || i.ends_with(":batch") || i.contains("embed")), "{ids:?}");
        assert!(!ids.contains(&"lab-c/old-thing"));
        let free: Vec<&&str> = ids.iter().filter(|i| i.ends_with(":free")).collect();
        assert_eq!(free[0], &"lab-b/fast-1:free", "free variants of ranked models first");
        assert_eq!(auto_pick().as_deref(), Some("lab-b/fast-1"));
        assert_eq!(search("coder 4", 5)[0].id, "lab-a/coder-4");

        // no ranking (another provider): newest agent models instead
        let cache =
            Cache { fetched_at: now, models: vec![m("x/a", now - 10 * 86_400, true), m("x/b", now - 2 * 86_400, true)], ranking: vec![] };
        *MEM.write().unwrap() = Some(std::sync::Arc::new(cache));
        assert_eq!(auto_pick().as_deref(), Some("x/b"));
        *MEM.write().unwrap() = None;
    }
}
