use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_htoon")
}

fn corpus(name: &str) -> String {
    format!("{}/../../corpus/{}", env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn convert_prints_htoon_output() {
    let out = Command::new(bin())
        .arg("convert")
        .arg(corpus("listing.html"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = String::from_utf8_lossy(&out.stdout);
    // The 24 product cards must collapse into a single tabular block.
    assert!(
        s.contains("[24]{"),
        "expected a toon table block, got:\n{s}"
    );
}

#[test]
fn stats_reports_savings() {
    let out = Command::new(bin())
        .arg("stats")
        .arg(corpus("listing.html"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("saved"), "got:\n{s}");
}

#[test]
fn unknown_profile_is_an_error() {
    let out = Command::new(bin())
        .arg("convert")
        .arg("--profile")
        .arg("bogus")
        .arg(corpus("listing.html"))
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn missing_file_is_an_error_not_a_panic() {
    let out = Command::new(bin())
        .arg("convert")
        .arg("/nonexistent/x.html")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(!e.contains("panicked"), "got: {e}");
}

#[test]
fn no_legend_suppresses_the_header() {
    let out = Command::new(bin())
        .arg("convert")
        .arg("--no-legend")
        .arg(corpus("listing.html"))
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        !s.starts_with("# htoon"),
        "got:\n{}",
        &s[..200.min(s.len())]
    );
}

#[test]
fn fetch_rejects_unsupported_scheme() {
    let out = Command::new(bin())
        .arg("fetch")
        .arg("ftp://example.com/x")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(!e.contains("panicked"), "got: {e}");
    assert!(e.contains("unsupported scheme"), "got: {e}");
}

#[test]
fn fetch_reports_connection_failure_cleanly() {
    let out = Command::new(bin())
        .arg("fetch")
        .arg("http://127.0.0.1:1/x")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
}
