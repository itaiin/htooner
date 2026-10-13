//! Benchmark against real pages fetched from the internet.
//!
//! Ignored by default: these tests need network access, and a suite that fails
//! on a train is a suite people stop running. Run them deliberately:
//!
//! ```text
//! cargo test -p htoon-cli --test live -- --ignored --nocapture
//! ```
//!
//! No real page is vendored into the repo. Every URL in `corpus/live-pages.json`
//! is content-stable — Wikipedia `oldid` permalinks, versioned documentation,
//! frozen standards — so the savings floors mean something across runs.

use std::process::Command;
use std::time::Duration;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_htoon")
}

fn corpus_dir() -> String {
    format!("{}/../../corpus", env!("CARGO_MANIFEST_DIR"))
}

#[derive(Debug)]
struct Page {
    name: String,
    url: String,
    min_saved: f64,
}

fn pages() -> Vec<Page> {
    let raw = std::fs::read_to_string(format!("{}/live-pages.json", corpus_dir()))
        .expect("corpus/live-pages.json");
    let v: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON");
    v["pages"]
        .as_array()
        .expect("pages array")
        .iter()
        .map(|p| Page {
            name: p["name"].as_str().expect("name").to_string(),
            url: p["url"].as_str().expect("url").to_string(),
            min_saved: p["min_saved"].as_f64().expect("min_saved"),
        })
        .collect()
}

/// What came back from one page: the raw source and htoon's conversion of it.
enum Fetch {
    Ok {
        source: Vec<u8>,
        converted: Vec<u8>,
    },
    /// The server stayed down (5xx, 429, timeout) through every retry. That is
    /// a third-party outage, not a regression, so callers skip the page.
    Unavailable(String),
    /// Anything else: a 404, a conversion error. These still fail the suite.
    Failed(String),
}

/// Waits between attempts. A gateway that just returned 503 rarely recovers
/// in a second, so back off generously; the job has a 20-minute budget.
const BACKOFF: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(30)];

fn is_transient(stderr: &str) -> bool {
    // Error shapes come from src/fetch.rs: `... returned HTTP 503 ...` for a
    // bad status, `request to ... failed: ...` for connect errors and timeouts.
    stderr.contains("returned HTTP 5")
        || stderr.contains("returned HTTP 429")
        || stderr.contains("request to ")
}

fn fetch_page(p: &Page) -> Fetch {
    let mut attempt = 0;
    let converted = loop {
        let out = Command::new(bin())
            .args(["fetch", "--no-legend", &p.url])
            .output()
            .expect("run htoon fetch");
        if out.status.success() {
            break out.stdout;
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !is_transient(&err) {
            return Fetch::Failed(format!("{}: fetch failed: {err}", p.name));
        }
        let Some(wait) = BACKOFF.get(attempt) else {
            return Fetch::Unavailable(format!("{}: {err}", p.name));
        };
        eprintln!("{}: transient failure, retrying in {wait:?}: {err}", p.name);
        std::thread::sleep(*wait);
        attempt += 1;
    };

    // curl retries transient statuses itself. If it still comes back empty
    // just after htoon fetched the page fine, the server is flapping.
    let raw = Command::new("curl")
        .args([
            "-sSfL",
            "--max-time",
            "60",
            "--retry",
            "3",
            "--retry-delay",
            "5",
        ])
        .arg(&p.url)
        .output()
        .expect("run curl");
    if !raw.status.success() || raw.stdout.is_empty() {
        return Fetch::Unavailable(format!("{}: could not fetch the original", p.name));
    }
    Fetch::Ok {
        source: raw.stdout,
        converted,
    }
}

/// Skips are reported, but a run where most of the manifest was unreachable
/// (no network at all, say) proves nothing and must not pass.
fn check_availability(unavailable: &[String], total: usize) {
    for u in unavailable {
        eprintln!("SKIPPED (server unavailable) {u}");
    }
    assert!(
        unavailable.len() * 3 <= total,
        "{} of {total} pages unreachable; the run measured too little:\n{}",
        unavailable.len(),
        unavailable.join("\n")
    );
}

#[test]
fn live_page_list_is_well_formed_and_stable() {
    // Runs offline: the manifest is a repo artifact, so its shape and the
    // stability of its URLs are checkable without touching the network.
    let list = pages();
    assert!(
        list.len() >= 4,
        "want a spread of page shapes, got {}",
        list.len()
    );

    let mut names = std::collections::HashSet::new();
    for p in &list {
        assert!(names.insert(p.name.clone()), "duplicate name {}", p.name);
        assert!(
            p.url.starts_with("https://"),
            "{} must be fetched over https",
            p.name
        );
        assert!(
            (0.0..1.0).contains(&p.min_saved),
            "{} has an out-of-range floor {}",
            p.name,
            p.min_saved
        );
        // A bare wiki article URL would silently change under us.
        if p.url.contains("wikipedia.org") {
            assert!(
                p.url.contains("oldid="),
                "{} must pin a revision with oldid=, got {}",
                p.name,
                p.url
            );
        }
    }
}

#[test]
#[ignore = "requires network access; run with --ignored"]
fn every_live_page_meets_its_savings_floor() {
    let all = pages();
    let total = all.len();
    let mut failures = Vec::new();
    let mut unavailable = Vec::new();
    for p in all {
        let (original, converted) = match fetch_page(&p) {
            Fetch::Ok { source, converted } => (source.len(), converted.len()),
            Fetch::Unavailable(why) => {
                unavailable.push(why);
                continue;
            }
            Fetch::Failed(why) => {
                failures.push(why);
                continue;
            }
        };

        let saved = 1.0 - converted as f64 / original as f64;
        println!(
            "{:<28} {:>9} -> {:>8} bytes  {:>6.1}% saved (floor {:.0}%)",
            p.name,
            original,
            converted,
            saved * 100.0,
            p.min_saved * 100.0
        );
        if saved < p.min_saved {
            failures.push(format!(
                "{}: saved {:.1}%, floor {:.1}%",
                p.name,
                saved * 100.0,
                p.min_saved * 100.0
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "live benchmark regressions:\n{}",
        failures.join("\n")
    );
    check_availability(&unavailable, total);
}

#[test]
#[ignore = "requires network access; run with --ignored"]
fn live_pages_keep_their_headings_and_links() {
    // Savings mean nothing if the page stops being readable, so check that the
    // things a reader navigates by survive. What to require is derived from the
    // source rather than assumed: RFC 2616 is a bare `<pre>` document with no
    // `<title>` at all, and demanding one would only test the fixture.
    let all = pages();
    let total = all.len();
    let mut checked = 0usize;
    let mut unavailable = Vec::new();
    for p in all {
        let (raw, converted) = match fetch_page(&p) {
            Fetch::Ok { source, converted } => (source, converted),
            Fetch::Unavailable(why) => {
                unavailable.push(why);
                continue;
            }
            Fetch::Failed(why) => panic!("{why}"),
        };
        // Kept in its original case: href values are compared verbatim below.
        let source = String::from_utf8_lossy(&raw).to_string();
        let text = String::from_utf8_lossy(&converted);

        if source.to_lowercase().contains("<title") {
            assert!(
                text.lines().any(|l| l.trim_start().starts_with("title ")),
                "{}: lost its <title>",
                p.name
            );
        }
        // Count link *targets*, not the attribute name. A tabularized column
        // writes `@href` once in its header and then a hundred URLs in the
        // rows, so counting `href` would undercount enormously.
        // Pages legitimately vary: a scraping sandbox may carry eight links and
        // an encyclopedia article a thousand. Check retention where there are
        // enough links for the ratio to mean anything, and assert separately
        // that the check was not vacuous across the manifest.
        let targets = href_values(&source);
        if targets.len() >= 20 {
            checked += 1;
            let kept = targets.iter().filter(|t| text.contains(*t)).count();
            assert!(
                kept * 10 >= targets.len() * 8,
                "{}: only {kept} of {} link targets survived",
                p.name,
                targets.len()
            );
        }
    }
    check_availability(&unavailable, total);
    assert!(
        checked * 2 >= total - unavailable.len(),
        "link retention was only exercised on {checked} of {total} pages"
    );
}

/// Distinct `href` values in a document, ignoring in-page anchors and the
/// `<link>` elements in `<head>`, neither of which is content.
fn href_values(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut rest = source;
    while let Some(i) = rest.find("href=\"") {
        rest = &rest[i + 6..];
        let Some(end) = rest.find('"') else { break };
        let value = &rest[..end];
        rest = &rest[end..];
        // Entity-encoded values will not match the decoded output verbatim,
        // and assets are not content an agent reads the page for.
        let is_asset = value.contains("load.php")
            || value.contains("/static/")
            || value.contains("action=edit")
            || value.contains("rest.php");
        if value.is_empty() || value.starts_with('#') || value.len() < 4 {
            continue;
        }
        if value.contains("&amp;") || is_asset {
            continue;
        }
        if seen.insert(value.to_string()) {
            out.push(value.to_string());
        }
    }
    out
}

#[test]
#[ignore = "requires network access; run with --ignored"]
fn preformatted_pages_keep_their_column_alignment() {
    // A standards document *is* its alignment; collapsing runs of spaces
    // silently destroys every ASCII table and code block on the page.
    let rfc = pages()
        .into_iter()
        .find(|p| p.name == "rfc-2616")
        .expect("rfc-2616 in the manifest");
    let converted = match fetch_page(&rfc) {
        Fetch::Ok { converted, .. } => converted,
        Fetch::Unavailable(why) => {
            eprintln!("SKIPPED (server unavailable) {why}");
            return;
        }
        Fetch::Failed(why) => panic!("{why}"),
    };
    let text = String::from_utf8_lossy(&converted);
    assert!(
        text.contains("Network Working Group") && text.contains("R. Fielding"),
        "header block missing"
    );
    assert!(
        text.contains("  "),
        "all multi-space alignment was collapsed"
    );
}
