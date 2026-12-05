//! OpenAI-compatible chat client (OpenRouter by default) with SSE streaming,
//! retries and friendly error messages.

use crate::session::{FunctionCall, ToolCall, Usage};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug)]
pub enum ApiError {
    /// Human readable, already explains what to do.
    Fatal(String),
    /// The model rejected the tool definitions.
    NoTools(String),
    Transient(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Fatal(s) | ApiError::NoTools(s) | ApiError::Transient(s) => write!(f, "{s}"),
        }
    }
}

pub enum Event<'a> {
    Text(&'a str),
    Reasoning(&'a str),
    ToolStart { name: &'a str },
    ToolArgs { len: usize },
    Retry { attempt: u32, wait: Duration, why: &'a str },
}

#[derive(Default, Debug)]
pub struct Reply {
    pub text: String,
    pub reasoning: String,
    pub reasoning_details: Vec<Value>,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    pub finish_reason: Option<String>,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl Client {
    pub fn new(base: &str, key: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(concat!("gianni/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Client { http, base: base.trim_end_matches('/').to_string(), key: key.to_string() }
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}{}", self.base, path))
            .bearer_auth(&self.key)
            .header("HTTP-Referer", "https://github.com/emqnuele/gianni-cli")
            .header("X-Title", "gianni")
    }

    /// Stream a chat completion. Retries transient failures that happen before
    /// any token arrives.
    pub async fn stream(&self, body: &Value, on: &mut dyn FnMut(Event)) -> Result<Reply, ApiError> {
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            match self.stream_once(body, on).await {
                Err(ApiError::Transient(why)) if attempt < 5 => {
                    let wait = Duration::from_millis(800 * 2u64.pow(attempt - 1)).min(Duration::from_secs(12));
                    on(Event::Retry { attempt, wait, why: &why });
                    tokio::time::sleep(wait).await;
                }
                Err(ApiError::Transient(why)) => {
                    return Err(ApiError::Fatal(format!("rete non disponibile dopo {attempt} tentativi: {why}")))
                }
                other => return other,
            }
        }
    }

    async fn stream_once(&self, body: &Value, on: &mut dyn FnMut(Event)) -> Result<Reply, ApiError> {
        let res = self.post("/chat/completions").json(body).send().await.map_err(|e| ApiError::Transient(net_error(&e)))?;
        let status = res.status();
        if !status.is_success() {
            let text = res.text().await.unwrap_or_default();
            return Err(classify(status.as_u16(), &text, body));
        }

        let mut reply = Reply::default();
        let mut partial: Vec<(String, String, String)> = Vec::new(); // id, name, args
        let mut stream = res.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        let mut data = String::new();
        let mut got_any = false;

        'outer: while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) if !got_any => return Err(ApiError::Transient(net_error(&e))),
                Err(e) => return Err(ApiError::Fatal(format!("connessione interrotta durante la risposta: {}", net_error(&e)))),
            };
            buf.extend_from_slice(&chunk);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim_end_matches(['\n', '\r']);
                if line.is_empty() {
                    if !data.is_empty() {
                        let d = std::mem::take(&mut data);
                        if d.trim() == "[DONE]" {
                            break 'outer;
                        }
                        got_any |= self.handle_chunk(&d, &mut reply, &mut partial, on)?;
                    }
                    continue;
                }
                if line.starts_with(':') {
                    continue; // keep-alive comment
                }
                if let Some(rest) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                }
            }
        }
        if !data.is_empty() && data.trim() != "[DONE]" {
            self.handle_chunk(&data, &mut reply, &mut partial, on)?;
        }

        for (i, (id, name, args)) in partial.into_iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            let id = if id.is_empty() { format!("call_{}_{i}", crate::session::now()) } else { id };
            reply.tool_calls.push(ToolCall { id, kind: "function".into(), function: FunctionCall { name, arguments: args } });
        }
        Ok(reply)
    }

    fn handle_chunk(
        &self,
        data: &str,
        reply: &mut Reply,
        partial: &mut Vec<(String, String, String)>,
        on: &mut dyn FnMut(Event),
    ) -> Result<bool, ApiError> {
        let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(false) };
        if let Some(err) = v.get("error") {
            let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("errore sconosciuto");
            let code = err.get("code").and_then(|c| c.as_u64()).unwrap_or(0);
            if (code == 429 || code >= 500) && reply.text.is_empty() && reply.tool_calls.is_empty() {
                return Err(ApiError::Transient(msg.to_string()));
            }
            return Err(ApiError::Fatal(format!("il provider ha interrotto la risposta: {msg}")));
        }
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            reply.usage = Some(parse_usage(u));
        }
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else { return Ok(false) };
        if let Some(fr) = choice.get("finish_reason").and_then(|f| f.as_str()) {
            reply.finish_reason = Some(fr.to_string());
        }
        let Some(delta) = choice.get("delta") else { return Ok(false) };
        let mut got = false;
        if let Some(r) = delta.get("reasoning").and_then(|r| r.as_str()).or_else(|| delta.get("reasoning_content").and_then(|r| r.as_str()))
        {
            if !r.is_empty() {
                reply.reasoning.push_str(r);
                on(Event::Reasoning(r));
                got = true;
            }
        }
        if let Some(details) = delta.get("reasoning_details").and_then(|d| d.as_array()) {
            for d in details {
                merge_reasoning_detail(&mut reply.reasoning_details, d);
            }
        }
        if let Some(t) = delta.get("content").and_then(|c| c.as_str()) {
            if !t.is_empty() {
                reply.text.push_str(t);
                on(Event::Text(t));
                got = true;
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(|t| t.as_array()) {
            for tc in calls {
                let id = tc.get("id").and_then(|i| i.as_str()).unwrap_or("");
                let index = tc.get("index").and_then(|i| i.as_u64()).map(|i| i as usize);
                let idx = match index {
                    Some(i) => i,
                    None if !id.is_empty() && !partial.iter().any(|p| p.0 == id) => partial.len(),
                    None => partial.len().saturating_sub(1),
                };
                while partial.len() <= idx {
                    partial.push(Default::default());
                }
                let entry = &mut partial[idx];
                if !id.is_empty() {
                    entry.0 = id.to_string();
                }
                if let Some(f) = tc.get("function") {
                    if let Some(n) = f.get("name").and_then(|n| n.as_str()) {
                        if !n.is_empty() && entry.1.is_empty() {
                            entry.1 = n.to_string();
                            on(Event::ToolStart { name: n });
                        }
                    }
                    if let Some(a) = f.get("arguments").and_then(|a| a.as_str()) {
                        entry.2.push_str(a);
                        on(Event::ToolArgs { len: a.len() });
                    }
                }
                got = true;
            }
        }
        Ok(got)
    }

    /// Non-streaming completion, used for compaction.
    pub async fn complete(&self, model: &str, system: &str, user: &str) -> Result<(String, Usage), ApiError> {
        let body = json!({
            "model": model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "usage": {"include": true},
        });
        let res = self
            .post("/chat/completions")
            .json(&body)
            .timeout(Duration::from_secs(180))
            .send()
            .await
            .map_err(|e| ApiError::Transient(net_error(&e)))?;
        let status = res.status();
        let text = res.text().await.map_err(|e| ApiError::Transient(net_error(&e)))?;
        if !status.is_success() {
            return Err(classify(status.as_u16(), &text, &body));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| ApiError::Fatal(format!("risposta non valida: {e}")))?;
        let content = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let usage = v.get("usage").map(parse_usage).unwrap_or_default();
        Ok((content, usage))
    }

    /// GET a JSON endpoint relative to the base URL.
    pub async fn get_json(&self, path: &str) -> Result<Value, ApiError> {
        let res = self
            .http
            .get(format!("{}{}", self.base, path))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| ApiError::Transient(net_error(&e)))?;
        let status = res.status();
        if !status.is_success() {
            return Err(ApiError::Fatal(format!("HTTP {status}")));
        }
        res.json().await.map_err(|e| ApiError::Fatal(e.to_string()))
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Model ids of a catalog category in the provider's own order. On
    /// OpenRouter `?category=programming` is the live usage ranking for code.
    pub async fn category(&self, category: &str) -> Result<Vec<String>, ApiError> {
        let res = self
            .http
            .get(format!("{}/models?category={category}", self.base))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| ApiError::Transient(net_error(&e)))?;
        if !res.status().is_success() {
            return Err(ApiError::Fatal(format!("HTTP {}", res.status())));
        }
        let v: Value = res.json().await.map_err(|e| ApiError::Fatal(e.to_string()))?;
        Ok(v.get("data")
            .and_then(|d| d.as_array())
            .map(|a| a.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(String::from)).collect())
            .unwrap_or_default())
    }

    pub async fn models(&self) -> Result<Vec<ModelInfo>, ApiError> {
        let res = self
            .http
            .get(format!("{}/models", self.base))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| ApiError::Transient(net_error(&e)))?;
        if !res.status().is_success() {
            return Err(ApiError::Fatal(format!("impossibile leggere la lista modelli (HTTP {})", res.status())));
        }
        let v: Value = res.json().await.map_err(|e| ApiError::Fatal(e.to_string()))?;
        let list = v.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default();
        Ok(list
            .iter()
            .filter_map(|m| {
                let price = |k: &str| {
                    m.pointer(&format!("/pricing/{k}"))
                        .and_then(|p| p.as_str().map(|s| s.parse().unwrap_or(0.0)).or(p.as_f64()))
                        .unwrap_or(0.0)
                };
                Some(ModelInfo {
                    id: m.get("id")?.as_str()?.to_string(),
                    name: m.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                    context_length: m.get("context_length").and_then(|c| c.as_u64()).unwrap_or(0),
                    prompt_price: price("prompt") * 1e6,
                    completion_price: price("completion") * 1e6,
                    tools: m
                        .get("supported_parameters")
                        .and_then(|p| p.as_array())
                        .map(|a| a.iter().any(|x| x.as_str() == Some("tools")))
                        .unwrap_or(true),
                    created: m.get("created").and_then(|c| c.as_i64()).unwrap_or(0),
                })
            })
            .collect())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context_length: u64,
    /// USD per million tokens.
    pub prompt_price: f64,
    pub completion_price: f64,
    pub tools: bool,
    /// Unix time the model was published (0 when unknown).
    #[serde(default)]
    pub created: i64,
}

fn parse_usage(u: &Value) -> Usage {
    let n = |p: &str| u.pointer(p).and_then(|x| x.as_u64()).unwrap_or(0);
    Usage {
        prompt_tokens: n("/prompt_tokens"),
        completion_tokens: n("/completion_tokens"),
        cached_tokens: n("/prompt_tokens_details/cached_tokens"),
        cost: u.get("cost").and_then(|c| c.as_f64()).unwrap_or(0.0),
        requests: 1,
    }
}

/// Merge a streamed reasoning_details fragment into the accumulated list.
fn merge_reasoning_detail(list: &mut Vec<Value>, d: &Value) {
    let idx = d.get("index").and_then(|i| i.as_u64()).map(|i| i as usize);
    let ty = d.get("type").cloned();
    let existing = match idx {
        Some(i) => list.iter_mut().find(|x| x.get("index").and_then(|v| v.as_u64()) == Some(i as u64) && x.get("type") == ty.as_ref()),
        None => None,
    };
    match existing {
        Some(Value::Object(obj)) => {
            if let Value::Object(new) = d {
                for (k, v) in new {
                    match (obj.get_mut(k), v) {
                        (Some(Value::String(old)), Value::String(add)) if matches!(k.as_str(), "text" | "summary" | "data") => {
                            old.push_str(add)
                        }
                        (_, v) if !v.is_null() => {
                            obj.insert(k.clone(), v.clone());
                        }
                        _ => {}
                    }
                }
            }
        }
        _ => list.push(d.clone()),
    }
}

fn net_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "impossibile connettersi al server".into()
    } else {
        let mut s = e.to_string();
        let mut src = std::error::Error::source(e);
        while let Some(inner) = src {
            s = format!("{s}: {inner}");
            src = inner.source();
        }
        s
    }
}

fn classify(status: u16, text: &str, body: &Value) -> ApiError {
    let msg = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| {
            let m = v.pointer("/error/message").and_then(|m| m.as_str())?.to_string();
            let raw = v
                .pointer("/error/metadata/raw")
                .and_then(|r| r.as_str())
                .map(|r| format!(" ({})", crate::ui::theme::truncate(r, 200)))
                .unwrap_or_default();
            Some(format!("{m}{raw}"))
        })
        .unwrap_or_else(|| crate::ui::theme::truncate(text.trim(), 300));
    let model = body.get("model").and_then(|m| m.as_str()).unwrap_or("?");
    let lower = msg.to_lowercase();
    if body.get("tools").is_some()
        && (lower.contains("tool use") || lower.contains("tools") && lower.contains("support") || lower.contains("function calling"))
    {
        return ApiError::NoTools(msg);
    }
    match status {
        401 => ApiError::Fatal(format!("API key non valida o scaduta ({msg}).\n  imposta una nuova chiave con: gianni key set")),
        402 => ApiError::Fatal(format!(
            "credito esaurito sul provider ({msg}).\n  ricarica su https://openrouter.ai/settings/credits oppure usa un modello :free"
        )),
        403 => ApiError::Fatal(format!("richiesta rifiutata dal provider: {msg}")),
        404 => ApiError::Fatal(format!(
            "modello `{model}` non trovato o non disponibile: {msg}\n  cerca un modello con: gianni model search <nome>"
        )),
        400 if lower.contains("context") || lower.contains("too long") || lower.contains("maximum") => {
            ApiError::Fatal(format!("conversazione troppo lunga per il modello: {msg}\n  usa /compact o /clear"))
        }
        408 | 409 | 425 | 429 | 500..=599 => ApiError::Transient(format!("HTTP {status}: {msg}")),
        _ => ApiError::Fatal(format!("errore HTTP {status}: {msg}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_reasoning_fragments() {
        let mut list = vec![];
        merge_reasoning_detail(&mut list, &json!({"type": "reasoning.text", "index": 0, "text": "Hel"}));
        merge_reasoning_detail(&mut list, &json!({"type": "reasoning.text", "index": 0, "text": "lo", "signature": "abc"}));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["text"], "Hello");
        assert_eq!(list[0]["signature"], "abc");
    }

    #[test]
    fn classifies_errors() {
        let body = json!({"model": "x/y", "tools": []});
        assert!(matches!(classify(429, "{}", &body), ApiError::Transient(_)));
        assert!(matches!(classify(401, "{}", &body), ApiError::Fatal(_)));
        let no_tools = r#"{"error":{"message":"No endpoints found that support tool use"}}"#;
        assert!(matches!(classify(404, no_tools, &body), ApiError::NoTools(_)));
    }
}
