//! HTTP retrieval for `htoon fetch` and the MCP `html_fetch` tool.

use std::time::Duration;

pub const USER_AGENT: &str = concat!("htoon/", env!("CARGO_PKG_VERSION"));

#[derive(Debug)]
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

#[cfg(test)]
mod tests {
    use super::*;

    // Deliberately offline: no test in this suite may require the network.

    #[test]
    fn rejects_non_http_schemes() {
        for url in [
            "ftp://x/y",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x",
        ] {
            let err = fetch_html(url, 1).expect_err("must reject");
            assert!(err.contains("unsupported scheme"), "{url}: {err}");
        }
    }

    #[test]
    fn reports_connection_failure_without_panicking() {
        // Port 1 refuses immediately on every platform we target.
        let err = fetch_html("http://127.0.0.1:1/x", 5).expect_err("must fail");
        assert!(err.contains("failed"), "got {err}");
    }

    #[test]
    fn user_agent_identifies_the_tool_and_version() {
        assert!(USER_AGENT.starts_with("htoon/"));
        assert!(USER_AGENT.len() > "htoon/".len());
    }
}
