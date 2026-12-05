//! fetch_url and web_search.

use super::Output;
use futures_util::StreamExt;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

const MAX_BYTES: usize = 5 * 1024 * 1024;
const UA: &str = concat!("Mozilla/5.0 (compatible; gianni/", env!("CARGO_PKG_VERSION"), "; +https://github.com/emqnuele/gianni-cli)");

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(25))
            .redirect(reqwest::redirect::Policy::limited(8))
            .build()
            .expect("http client")
    })
}

async fn get(url: &str) -> Result<(String, Vec<u8>, String), String> {
    let res = client()
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml,application/json,text/plain;q=0.9,*/*;q=0.5")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let final_url = res.url().to_string();
    let ctype = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let mut body = Vec::new();
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            body.truncate(MAX_BYTES);
            break;
        }
    }
    Ok((ctype, body, final_url))
}

pub async fn fetch_url(args: &Value) -> Output {
    let url = args.get("url").and_then(|u| u.as_str()).unwrap_or("").trim();
    if url.is_empty() {
        return Output::err("missing `url`");
    }
    let url = if url.starts_with("http://") || url.starts_with("https://") { url.to_string() } else { format!("https://{url}") };
    let max = args.get("max_chars").and_then(|m| m.as_u64()).unwrap_or(20_000).clamp(500, 100_000) as usize;
    let offset = args.get("offset").and_then(|m| m.as_u64()).unwrap_or(0) as usize;
    let (ctype, body, final_url) = match get(&url).await {
        Ok(x) => x,
        Err(e) => return Output::err(format!("fetch failed: {e}")),
    };
    let is_html = ctype.contains("html")
        || (ctype.is_empty()
            && body
                .iter()
                .take(512)
                .collect::<Vec<_>>()
                .windows(5)
                .any(|w| w.iter().map(|b| (**b as char).to_ascii_lowercase()).collect::<String>() == "<html"));
    let text = if is_html {
        html_to_text(&body)
    } else if ctype.contains("json")
        || ctype.starts_with("text/")
        || ctype.contains("xml")
        || ctype.contains("javascript")
        || ctype.is_empty()
    {
        if body.iter().take(4096).any(|b| *b == 0) {
            return Output::err(format!("binary content ({ctype}), {} bytes", body.len()));
        }
        let s = String::from_utf8_lossy(&body).to_string();
        if ctype.contains("json") {
            serde_json::from_str::<Value>(&s).ok().and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or(s)
        } else {
            s
        }
    } else {
        return Output::err(format!(
            "unsupported content type `{ctype}` ({} bytes); download it with run_command (curl) if needed",
            body.len()
        ));
    };
    let chars: Vec<char> = text.chars().collect();
    let total = chars.len();
    if offset >= total && total > 0 {
        return Output::err(format!("offset {offset} beyond document length {total}"));
    }
    let end = (offset + max).min(total);
    let mut out: String = chars[offset..end].iter().collect();
    let mut header = String::new();
    if final_url != url {
        header.push_str(&format!("(redirected to {final_url})\n"));
    }
    if end < total {
        out.push_str(&format!("\n\n[... document continues: {} more chars. Call again with offset={end}]", total - end));
    }
    header.push_str(&out);
    Output::ok(header, format!("{} caratteri", end - offset))
}

pub fn html_to_text(body: &[u8]) -> String {
    let cleaned = strip_noise(&String::from_utf8_lossy(body));
    let text = html2text::config::plain()
        .no_table_borders()
        .string_from_read(cleaned.as_bytes(), 110)
        .unwrap_or_else(|_| String::from_utf8_lossy(body).to_string());
    // collapse runs of blank lines
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for l in text.lines() {
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l.trim_end());
        out.push('\n');
    }
    out
}

fn strip_noise(html: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?is)<(script|style|noscript|svg|iframe|nav|footer)\b.*?</(script|style|noscript|svg|iframe|nav|footer)>|<!--.*?-->")
            .unwrap()
    });
    re.replace_all(html, "").to_string()
}

pub async fn web_search(args: &Value) -> Output {
    let query = args.get("query").and_then(|q| q.as_str()).unwrap_or("").trim();
    if query.is_empty() {
        return Output::err("missing `query`");
    }
    let max = args.get("max_results").and_then(|m| m.as_u64()).unwrap_or(8).clamp(1, 20) as usize;
    let res = client()
        .post("https://html.duckduckgo.com/html/")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("q={}&kl=wt-wt", encode(query)))
        .send()
        .await;
    let html = match res {
        Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
        Ok(r) => return Output::err(format!("search failed: HTTP {}", r.status())),
        Err(e) => return Output::err(format!("search failed: {e}")),
    };
    let results = parse_ddg(&html, max);
    if results.is_empty() {
        if html.contains("anomaly") || html.contains("captcha") {
            return Output::err("search engine rate-limited the request; try fetch_url on a known documentation site");
        }
        return Output::ok("No results.", "nessun risultato");
    }
    let mut out = String::new();
    for (i, (title, url, snippet)) in results.iter().enumerate() {
        out.push_str(&format!("{}. {title}\n   {url}\n   {snippet}\n", i + 1));
    }
    Output::ok(out, crate::ui::theme::n_of(results.len(), "risultato", "risultati"))
}

pub fn parse_ddg(html: &str, max: usize) -> Vec<(String, String, String)> {
    static A: OnceLock<Regex> = OnceLock::new();
    static S: OnceLock<Regex> = OnceLock::new();
    let a = A.get_or_init(|| Regex::new(r#"(?s)<a[^>]*class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap());
    let s = S.get_or_init(|| Regex::new(r#"(?s)class="result__snippet"[^>]*>(.*?)</(?:a|td|div)>"#).unwrap());
    let snippets: Vec<String> = s.captures_iter(html).map(|c| clean(&c[1])).collect();
    a.captures_iter(html)
        .enumerate()
        .filter_map(|(i, c)| {
            let href = decode_entities(&c[1]);
            let url = if let Some(pos) = href.find("uddg=") {
                let rest = &href[pos + 5..];
                decode(rest.split('&').next().unwrap_or(rest))
            } else if href.starts_with("//") {
                format!("https:{href}")
            } else {
                href
            };
            if url.contains("duckduckgo.com/y.js") {
                return None; // ads
            }
            Some((clean(&c[2]), url, snippets.get(i).cloned().unwrap_or_default()))
        })
        .take(max)
        .collect()
}

fn clean(s: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    decode_entities(&tag.replace_all(s, "")).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_duckduckgo_results() {
        let html = r#"<div><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fdocs.rs%2Ftokio&amp;rut=x">Tokio <b>docs</b></a>
        <a class="result__snippet" href="x">The <b>async</b> runtime</a></div>"#;
        let r = parse_ddg(html, 5);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0, "Tokio docs");
        assert_eq!(r[0].1, "https://docs.rs/tokio");
        assert_eq!(r[0].2, "The async runtime");
    }

    #[test]
    fn html_conversion_drops_scripts() {
        let t = html_to_text(b"<html><script>var x=1;</script><h1>Title</h1><p>Body <a href='https://a.b'>link</a></p></html>");
        assert!(t.contains("Title") && t.contains("Body"));
        assert!(!t.contains("var x"));
    }

    #[test]
    fn url_codec() {
        assert_eq!(encode("a b/c"), "a+b%2Fc");
        assert_eq!(decode("https%3A%2F%2Fx.y%2Fa"), "https://x.y/a");
    }
}
