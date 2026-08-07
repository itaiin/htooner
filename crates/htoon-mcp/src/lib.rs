//! Minimal MCP server over stdio.
//!
//! Only `initialize`, `tools/list`, and `tools/call` are needed to expose two
//! tools, so the protocol is implemented directly rather than pulling in an SDK.
//! Fetching is injected by the caller, which keeps this crate free of an HTTP
//! dependency and lets tests run offline.

use std::io::{BufRead, Write};

use htoon_core::emit::{Anchors, EmitOpts};
use htoon_core::profile::Profile;
use htoon_core::{ConvertOpts, convert};
use serde_json::{Value, json};

pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// Retrieves a URL and returns its body. Injected so the server has no
/// opinion about HTTP and tests need no network.
pub type Fetcher = dyn Fn(&str) -> Result<String, String> + Send + Sync;

pub struct Server {
    fetcher: Box<Fetcher>,
}

impl Server {
    pub fn new(fetcher: Box<Fetcher>) -> Self {
        Server { fetcher }
    }

    /// A server whose fetch tool always reports that fetching is unavailable.
    pub fn offline() -> Self {
        Server::new(Box::new(|_| {
            Err("fetching is not available in this build".to_string())
        }))
    }

    /// Handles one JSON-RPC request, returning the response to write back, or
    /// `None` for a notification that takes no reply.
    pub fn handle_rpc(&self, input: &str) -> Option<String> {
        let req: Value = match serde_json::from_str(input) {
            Ok(v) => v,
            Err(e) => {
                return Some(error_response(
                    Value::Null,
                    -32700,
                    &format!("parse error: {e}"),
                ));
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");

        // Notifications carry no id and expect no response.
        if id.is_null() && method.starts_with("notifications/") {
            return None;
        }

        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "htoon", "version": env!("CARGO_PKG_VERSION") },
            })),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.call_tool(req.get("params")),
            other => {
                return Some(error_response(
                    id,
                    -32601,
                    &format!("unknown method: {other}"),
                ));
            }
        };

        Some(match result {
            Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }).to_string(),
            Err(msg) => error_response(id, -32602, &msg),
        })
    }

    fn call_tool(&self, params: Option<&Value>) -> Result<Value, String> {
        let params = params.ok_or("missing params")?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or("missing tool name")?;
        let args = params.get("arguments").cloned().unwrap_or(json!({}));

        let profile_name = args
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("balanced");
        let profile =
            Profile::from_name(profile_name).ok_or(format!("unknown profile: {profile_name}"))?;

        let (html, anchors) = match name {
            "html_convert" => match (args.get("html"), args.get("path")) {
                (Some(Value::String(h)), _) => (h.clone(), Anchors::None),
                (_, Some(Value::String(p))) => (
                    std::fs::read_to_string(p).map_err(|e| format!("cannot read {p}: {e}"))?,
                    Anchors::Landmarks,
                ),
                _ => return Err("html_convert needs either `html` or `path`".to_string()),
            },
            "html_fetch" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or("html_fetch needs `url`")?;
                ((self.fetcher)(url)?, Anchors::None)
            }
            other => return Err(format!("unknown tool: {other}")),
        };

        let text = convert(
            &html,
            &ConvertOpts {
                profile,
                emit: EmitOpts {
                    anchors,
                    legend: true,
                    indent: 2,
                    keep_frame: false,
                },
            },
        );
        Ok(json!({ "content": [{ "type": "text", "text": text }] }))
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "html_convert",
            "description": "Transcode HTML into htoon, a dense LLM-legible dialect. \
                            Supply either inline `html` or a local file `path`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "html": { "type": "string", "description": "Inline HTML source." },
                    "path": { "type": "string", "description": "Path to a local .html file." },
                    "profile": {
                        "type": "string",
                        "enum": ["conservative", "balanced", "aggressive", "lossless"],
                        "description": "Pruning aggressiveness. Defaults to balanced."
                    }
                }
            }
        },
        {
            "name": "html_fetch",
            "description": "Fetch a URL and transcode the response into htoon.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "http(s) URL to fetch." },
                    "profile": {
                        "type": "string",
                        "enum": ["conservative", "balanced", "aggressive", "lossless"],
                        "description": "Pruning aggressiveness. Defaults to balanced."
                    }
                },
                "required": ["url"]
            }
        }
    ])
}

fn error_response(id: Value, code: i32, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
    .to_string()
}

/// Reads line-delimited JSON-RPC from stdin and writes responses to stdout.
pub fn serve_stdio(server: &Server) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("stdin: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(resp) = server.handle_rpc(&line) {
            writeln!(stdout, "{resp}").map_err(|e| format!("stdout: {e}"))?;
            stdout.flush().map_err(|e| format!("stdout: {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server::new(Box::new(|url| {
            if url == "https://example.com/" {
                Ok("<html><body><ul><li>a</li><li>b</li><li>c</li></ul></body></html>".to_string())
            } else {
                Err(format!("no stub for {url}"))
            }
        }))
    }

    fn call(name: &str, args: Value) -> Value {
        let req = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args }
        })
        .to_string();
        serde_json::from_str(&server().handle_rpc(&req).unwrap()).unwrap()
    }

    fn text_of(resp: &Value) -> String {
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn initialize_reports_tool_capability() {
        let resp = server()
            .handle_rpc(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
            .unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(v["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert!(v["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn tools_list_advertises_both_tools() {
        let resp = server()
            .handle_rpc(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
            .unwrap();
        assert!(resp.contains("html_convert"));
        assert!(resp.contains("html_fetch"));
    }

    #[test]
    fn tools_call_converts_inline_html() {
        let resp = call(
            "html_convert",
            json!({"html": "<body><ul><li>a</li><li>b</li><li>c</li></ul></body>"}),
        );
        assert!(text_of(&resp).contains("li[3]{_}:"), "got {resp}");
    }

    #[test]
    fn tools_call_fetches_through_the_injected_fetcher() {
        let resp = call("html_fetch", json!({"url": "https://example.com/"}));
        assert!(text_of(&resp).contains("li[3]{_}:"), "got {resp}");
    }

    #[test]
    fn fetch_failure_becomes_a_json_rpc_error() {
        let resp = call("html_fetch", json!({"url": "https://nope/"}));
        assert!(resp["error"].is_object(), "got {resp}");
    }

    #[test]
    fn honours_the_profile_argument() {
        let resp = call(
            "html_convert",
            json!({"html": "<body><div><div><p>hi</p></div></div></body>", "profile": "conservative"}),
        );
        // Conservative does not merge wrapper chains.
        assert!(!text_of(&resp).contains("div>div"), "got {resp}");
    }

    #[test]
    fn unknown_profile_is_an_error() {
        let resp = call(
            "html_convert",
            json!({"html": "<p>x</p>", "profile": "nope"}),
        );
        assert!(resp["error"].is_object(), "got {resp}");
    }

    #[test]
    fn unknown_method_returns_a_json_rpc_error() {
        let resp = server()
            .handle_rpc(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#)
            .unwrap();
        assert!(resp.contains("error"));
    }

    #[test]
    fn unknown_tool_returns_a_json_rpc_error() {
        let resp = call("html_teleport", json!({}));
        assert!(resp["error"].is_object(), "got {resp}");
    }

    #[test]
    fn malformed_json_returns_a_parse_error() {
        let resp = server().handle_rpc("{not json").unwrap();
        assert!(resp.contains("-32700"), "got {resp}");
    }

    #[test]
    fn notifications_get_no_response() {
        assert!(
            server()
                .handle_rpc(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );
    }
}
