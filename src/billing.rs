//! Spending and account limits: per-provider detection, OpenRouter credit
//! and usage (refreshed in the background), cost estimates for providers
//! that don't report one.

use crate::api::Client;
use serde_json::Value;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    OpenRouter,
    OpenAi,
    Local,
    Other,
}

impl Provider {
    pub fn of(base_url: &str) -> Provider {
        // explicit override, e.g. for OpenRouter behind a proxy
        match std::env::var("GIANNI_PROVIDER").unwrap_or_default().to_lowercase().as_str() {
            "openrouter" => return Provider::OpenRouter,
            "openai" => return Provider::OpenAi,
            "local" => return Provider::Local,
            _ => {}
        }
        let u = base_url.to_lowercase();
        if u.contains("openrouter.ai") {
            Provider::OpenRouter
        } else if u.contains("api.openai.com") {
            Provider::OpenAi
        } else if u.contains("localhost") || u.contains("127.0.0.1") || u.contains("0.0.0.0") || u.contains("[::1]") {
            Provider::Local
        } else {
            Provider::Other
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Provider::OpenRouter => "OpenRouter",
            Provider::OpenAi => "OpenAI",
            Provider::Local => "locale",
            Provider::Other => "endpoint",
        }
    }

    /// Whether the provider reports the exact cost of each request.
    pub fn reports_cost(self) -> bool {
        self == Provider::OpenRouter
    }

    pub fn is_free(self) -> bool {
        self == Provider::Local
    }
}

/// Account state reported by OpenRouter's `/key` and `/credits`.
#[derive(Clone, Debug, Default)]
pub struct Account {
    /// Spent with this key (all time), USD.
    pub usage: f64,
    pub daily: Option<f64>,
    pub weekly: Option<f64>,
    pub monthly: Option<f64>,
    /// Spending limit of the key, if any.
    pub limit: Option<f64>,
    pub limit_remaining: Option<f64>,
    pub free_tier: bool,
    /// Account-wide credits (`/credits`).
    pub total_credits: Option<f64>,
    pub total_usage: Option<f64>,
}

impl Account {
    /// Money left: the key limit if set, else the account balance.
    pub fn remaining(&self) -> Option<f64> {
        self.limit_remaining.or_else(|| Some(self.total_credits? - self.total_usage?))
    }
    /// The total the remaining amount is measured against.
    pub fn budget(&self) -> Option<f64> {
        self.limit.or(self.total_credits)
    }
}

struct State {
    account: Option<Account>,
    fetched: Option<Instant>,
    inflight: bool,
}

static STATE: Mutex<State> = Mutex::new(State { account: None, fetched: None, inflight: false });

pub fn account() -> Option<Account> {
    STATE.lock().unwrap().account.clone()
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}

pub fn parse_key(v: &Value) -> Account {
    let d = v.get("data").unwrap_or(v);
    Account {
        usage: num(d, "usage").unwrap_or(0.0),
        daily: num(d, "usage_daily"),
        weekly: num(d, "usage_weekly"),
        monthly: num(d, "usage_monthly"),
        limit: num(d, "limit"),
        limit_remaining: num(d, "limit_remaining"),
        free_tier: d.get("is_free_tier").and_then(|x| x.as_bool()).unwrap_or(false),
        total_credits: None,
        total_usage: None,
    }
}

/// Fetch the account state now (OpenRouter only).
pub async fn fetch(client: &Client) -> Option<Account> {
    if Provider::of(client.base()) != Provider::OpenRouter {
        return None;
    }
    let (key, credits) = tokio::join!(client.get_json("/key"), client.get_json("/credits"));
    let mut acc = parse_key(&key.ok()?);
    if let Ok(c) = credits {
        let d = c.get("data").unwrap_or(&c);
        acc.total_credits = num(d, "total_credits");
        acc.total_usage = num(d, "total_usage");
    }
    let mut st = STATE.lock().unwrap();
    st.account = Some(acc.clone());
    st.fetched = Some(Instant::now());
    Some(acc)
}

/// Refresh in the background unless a fresh value (younger than `max_age`
/// seconds) is already there.
pub fn refresh_bg(client: &Client, max_age: u64) {
    if Provider::of(client.base()) != Provider::OpenRouter {
        return;
    }
    {
        let mut st = STATE.lock().unwrap();
        if st.inflight || st.fetched.is_some_and(|t| t.elapsed().as_secs() < max_age) {
            return;
        }
        st.inflight = true;
    }
    let client = client.clone();
    tokio::spawn(async move {
        let _ = fetch(&client).await;
        STATE.lock().unwrap().inflight = false;
    });
}

pub fn money(v: f64) -> String {
    if v == 0.0 {
        "$0".into()
    } else if v < 0.01 {
        format!("${v:.4}")
    } else if v < 100.0 {
        format!("${v:.2}")
    } else {
        format!("${v:.0}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_providers() {
        assert_eq!(Provider::of("https://openrouter.ai/api/v1"), Provider::OpenRouter);
        assert_eq!(Provider::of("http://localhost:11434/v1"), Provider::Local);
        assert_eq!(Provider::of("https://api.openai.com/v1"), Provider::OpenAi);
    }

    #[test]
    fn parses_openrouter_key() {
        let v: Value = serde_json::from_str(
            r#"{"data":{"label":"sk-or-v1-abc","usage":3.5,"usage_daily":0.4,"limit":10,"limit_remaining":6.5,"is_free_tier":false}}"#,
        )
        .unwrap();
        let a = parse_key(&v);
        assert_eq!(a.remaining(), Some(6.5));
        assert_eq!(a.budget(), Some(10.0));
        assert_eq!(a.daily, Some(0.4));
        assert_eq!(money(0.0021), "$0.0021");
        assert_eq!(money(12.3), "$12.30");
    }
}
