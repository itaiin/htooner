//! The hook's contract is that it can never break the tool call it wraps.
//! Every path here asserts either a correct conversion or a clean pass-through.

use std::io::Write;
use std::process::{Command, Stdio};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_htoon")
}

fn run_hook(payload: &str) -> String {
    let mut c = Command::new(bin())
        .arg("hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin
        .as_mut()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let out = c.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "hook must always exit 0; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn big_html() -> String {
    let rows: String = (0..60)
        .map(|i| {
            format!(
                "<li class=\"card x{i}\"><a class=\"title\" href=\"/p/{i}\">Item {i}</a>\
                 <span class=\"price\">{i}.99</span></li>"
            )
        })
        .collect();
    format!(
        "<!doctype html><html><head><style>a{{color:red}}</style></head>\
         <body><ul>{rows}</ul></body></html>"
    )
}

fn payload(tool: &str, input: serde_json::Value, response: &str) -> String {
    serde_json::json!({
        "hook_event_name": "PostToolUse",
        "tool_name": tool,
        "tool_input": input,
        "tool_response": response
    })
    .to_string()
}

fn updated(out: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(out).ok()?;
    Some(
        v.get("hookSpecificOutput")?
            .get("updatedToolOutput")?
            .as_str()?
            .to_string(),
    )
}

#[test]
fn converts_read_of_html_file() {
    let p = payload(
        "Read",
        serde_json::json!({"file_path": "/x/page.html"}),
        &big_html(),
    );
    let got = updated(&run_hook(&p)).expect("expected an updated output");
    assert!(got.contains("[60]{"), "got: {got}");
    assert!(got.len() < big_html().len());
}

#[test]
fn ignores_read_of_non_html_file() {
    let p = payload(
        "Read",
        serde_json::json!({"file_path": "/x/main.rs"}),
        &big_html(),
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn ignores_webfetch() {
    let p = payload(
        "WebFetch",
        serde_json::json!({"url": "https://x/"}),
        &big_html(),
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn ignores_small_inputs() {
    let p = payload(
        "Read",
        serde_json::json!({"file_path": "/x/a.html"}),
        "<html><body><p>hi</p></body></html>",
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn converts_bash_curl_output_that_sniffs_as_html() {
    let p = payload(
        "Bash",
        serde_json::json!({"command": "curl -s https://example.com"}),
        &big_html(),
    );
    assert!(updated(&run_hook(&p)).is_some());
}

#[test]
fn ignores_bash_curl_output_that_is_not_html() {
    let big_json = format!("[{}]", "1,".repeat(2000));
    let p = payload(
        "Bash",
        serde_json::json!({"command": "curl -s https://x/api"}),
        &big_json,
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn ignores_bash_command_that_is_not_a_fetch() {
    let p = payload(
        "Bash",
        serde_json::json!({"command": "cat page.html"}),
        &big_html(),
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn passes_through_when_conversion_would_not_shrink() {
    // Bare prose with no markup at all: there is nothing to prune or
    // tabularize, so htoon only adds its legend. The original must win.
    let prose = "word ".repeat(500);
    assert!(prose.len() > 2048, "must clear the size gate");
    let p = payload(
        "Read",
        serde_json::json!({"file_path": "/x/a.html"}),
        &prose,
    );
    assert_eq!(run_hook(&p).trim(), "{}");
}

#[test]
fn accepts_object_shaped_tool_responses() {
    let v = serde_json::json!({
        "hook_event_name": "PostToolUse",
        "tool_name": "Read",
        "tool_input": {"file_path": "/x/page.html"},
        "tool_response": {"file": {"content": big_html()}}
    })
    .to_string();
    assert!(updated(&run_hook(&v)).is_some());
}

#[test]
fn fails_open_on_malformed_json() {
    assert_eq!(run_hook("not json at all").trim(), "{}");
}

#[test]
fn fails_open_on_empty_input() {
    assert_eq!(run_hook("").trim(), "{}");
}

#[test]
fn fails_open_on_missing_fields() {
    assert_eq!(
        run_hook("{\"hook_event_name\":\"PostToolUse\"}").trim(),
        "{}"
    );
}

#[test]
fn fails_open_on_wrong_field_types() {
    let v = serde_json::json!({
        "tool_name": 42,
        "tool_input": "not an object",
        "tool_response": ["a"]
    })
    .to_string();
    assert_eq!(run_hook(&v).trim(), "{}");
}

#[test]
fn install_prints_a_valid_settings_snippet() {
    let out = Command::new(bin())
        .arg("hook")
        .arg("--install")
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&s).expect("snippet must be valid JSON");
    assert_eq!(
        v["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
        "htoon hook"
    );
}
