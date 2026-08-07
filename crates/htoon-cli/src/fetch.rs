//! HTTP retrieval for `htoon fetch` and the MCP `html_fetch` tool.

use std::time::Duration;

pub const USER_AGENT: &str = concat!("htoon/", env!("CARGO_PKG_VERSION"));

pub struct Fetched {
    pub body: String,
    /// False when the server returned something that is not markup, in which
    /// case the caller should pass the body through untouched.
    pub is_html: bool,
}

pub fn fetch_html(url: &str, timeout_secs: u64) -> Result<Fetched, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("unsupported scheme in {url} (expected http/https)"));
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("cannot build http client: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("request to {url} failed: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{url} returned HTTP {status}"));
    }

    let declared_html = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|c| c.contains("html"))
        .unwrap_or(false);

    let body = resp
        .text()
        .map_err(|e| format!("cannot read body of {url}: {e}"))?;

    let is_html = declared_html || crate::sniff::looks_like_html(&body);
    Ok(Fetched { body, is_html })
}
