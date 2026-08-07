//! Claude Code `PostToolUse` hook.
//!
//! Returning `hookSpecificOutput.updatedToolOutput` replaces a tool's result
//! before the model sees it, so an agent's existing `Read` and `curl` habits
//! benefit with no prompt changes and the raw HTML never enters context.
//!
//! Everything here is built around one rule: **fail open**. This runs on every
//! `Read`. A hook that can break reading is worse than no hook, so any error,
//! panic, or unrecognised payload yields `{}` and the original output stands.

use htoon_core::emit::{Anchors, EmitOpts};
use htoon_core::profile::Profile;
use htoon_core::{ConvertOpts, convert};
use serde_json::Value;

use crate::sniff::looks_like_html;

/// Below this, the transform cannot save enough to justify itself.
const MIN_BYTES: usize = 2048;

const PASS_THROUGH: &str = "{}";

pub const INSTALL_SNIPPET: &str = r#"{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Read|Bash",
        "hooks": [{ "type": "command", "command": "htoon hook" }]
      }
    ]
  }
}"#;

/// Never returns an error and never panics: the caller prints whatever comes
/// back verbatim.
pub fn handle(input: &str) -> String {
    std::panic::catch_unwind(|| try_handle(input).unwrap_or_else(|| PASS_THROUGH.to_string()))
        .unwrap_or_else(|_| PASS_THROUGH.to_string())
}

fn try_handle(input: &str) -> Option<String> {
    let v: Value = serde_json::from_str(input).ok()?;
    let tool = v.get("tool_name")?.as_str()?;
    let tool_input = v.get("tool_input")?;
    let body = tool_response_text(v.get("tool_response")?)?;

    if body.len() < MIN_BYTES {
        return None;
    }

    let anchors = match tool {
        // A local file can be reopened at a line, so landmarks earn their keep.
        "Read" => {
            let path = tool_input.get("file_path")?.as_str()?;
            if !is_html_path(path) {
                return None;
            }
            Anchors::Landmarks
        }
        // Only fetch-shaped commands, and only when the payload really is
        // markup — `curl` against a JSON API must pass through untouched.
        "Bash" => {
            let cmd = tool_input.get("command")?.as_str()?;
            if !is_fetch_command(cmd) || !looks_like_html(&body) {
                return None;
            }
            Anchors::None
        }
        // `WebFetch` already returns markdown; there is little left to win.
        _ => return None,
    };

    let opts = ConvertOpts {
        profile: Profile::balanced(),
        emit: EmitOpts {
            anchors,
            legend: true,
            indent: 2,
            keep_frame: false,
        },
    };
    let converted = convert(&body, &opts);

    // If the transform did not actually help, leave the original alone.
    if converted.len() >= body.len() {
        return None;
    }

    let out = serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PostToolUse",
            "updatedToolOutput": converted,
        }
    });
    serde_json::to_string(&out).ok()
}

fn is_html_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".html") || p.ends_with(".htm")
}

/// Matches the command word only, so `cat curl-notes.txt` is not treated as a
/// fetch.
fn is_fetch_command(cmd: &str) -> bool {
    cmd.split(|c: char| c.is_whitespace() || c == '|' || c == ';' || c == '&')
        .filter(|s| !s.is_empty())
        .any(|word| {
            let base = word.rsplit('/').next().unwrap_or(word);
            base == "curl" || base == "wget"
        })
}

/// A tool response is sometimes a bare string and sometimes an object wrapping
/// the text under one of several keys.
fn tool_response_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => {
            for key in ["output", "stdout", "content", "text", "file"] {
                match map.get(key) {
                    Some(Value::String(s)) => return Some(s.clone()),
                    Some(inner @ Value::Object(_)) => {
                        if let Some(s) = tool_response_text(inner) {
                            return Some(s);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_the_command_word() {
        assert!(is_fetch_command("curl -s https://x"));
        assert!(is_fetch_command("/usr/bin/wget https://x"));
        assert!(is_fetch_command("set -e; curl https://x"));
        assert!(!is_fetch_command("cat curl-notes.txt"));
        assert!(!is_fetch_command("echo curling"));
    }

    #[test]
    fn recognises_html_paths_case_insensitively() {
        assert!(is_html_path("/a/b.html"));
        assert!(is_html_path("/a/B.HTM"));
        assert!(!is_html_path("/a/b.rs"));
        assert!(!is_html_path("/a/b.html.bak"));
    }

    #[test]
    fn unwraps_nested_tool_response_shapes() {
        assert_eq!(
            tool_response_text(&serde_json::json!("hi")).as_deref(),
            Some("hi")
        );
        assert_eq!(
            tool_response_text(&serde_json::json!({"stdout": "hi"})).as_deref(),
            Some("hi")
        );
        assert_eq!(
            tool_response_text(&serde_json::json!({"file": {"content": "hi"}})).as_deref(),
            Some("hi")
        );
        assert_eq!(tool_response_text(&serde_json::json!(42)), None);
    }
}
