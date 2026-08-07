//! Corpus-level acceptance: does htoon actually save tokens, and does it keep
//! the information the savings are supposed to be free of?

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_htoon")
}

fn corpus_dir() -> String {
    format!("{}/../../corpus", env!("CARGO_MANIFEST_DIR"))
}

/// Byte-savings floors, set below the measured values so they act as
/// regression guards rather than aspirations. Lowering one means htoon got
/// worse; record why in the README before you touch a number here.
const FIXTURES: &[(&str, f64)] = &[
    ("docs.html", 0.35),
    ("search.html", 0.50),
    ("listing.html", 0.78),
    ("table.html", 0.65),
    ("spa.html", 0.80),
    // Lower than the others by design: a hand-written template is already
    // terse, and the form-semantics attributes htoon keeps (action, method,
    // for, required) are most of what is left.
    ("template.html", 0.33),
];

fn convert(name: &str) -> String {
    let out = Command::new(bin())
        .arg("convert")
        .arg("--no-legend")
        .arg(format!("{}/{}", corpus_dir(), name))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn every_fixture_meets_its_savings_floor() {
    for (name, floor) in FIXTURES {
        let raw = std::fs::read_to_string(format!("{}/{}", corpus_dir(), name)).unwrap();
        let out = convert(name);
        let saved = 1.0 - (out.len() as f64 / raw.len() as f64);
        assert!(
            saved >= *floor,
            "{name}: saved {:.1}%, floor {:.1}%",
            saved * 100.0,
            floor * 100.0
        );
    }
}

/// The compression number alone is not a quality signal: output that is 90%
/// smaller but has dropped the answer is a net loss. Every fixture carries
/// questions whose answers must survive conversion.
#[test]
fn every_expected_answer_survives_conversion() {
    let qs: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{}/questions.json", corpus_dir())).unwrap(),
    )
    .unwrap();
    let mut checked = 0;
    for (fixture, items) in qs.as_object().unwrap() {
        let out = convert(fixture);
        for item in items.as_array().unwrap() {
            let needle = item["answer_substring"].as_str().unwrap();
            assert!(
                out.contains(needle),
                "{fixture}: answer {needle:?} to {:?} was lost in conversion\n{out}",
                item["q"].as_str().unwrap()
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 20,
        "expected a meaningful question set, got {checked}"
    );
}

#[test]
fn emitter_output_is_stable() {
    for (name, _) in FIXTURES {
        insta::assert_snapshot!(*name, convert(name));
    }
}

#[test]
fn lossless_round_trips_every_fixture() {
    for (name, _) in FIXTURES {
        let path = format!("{}/{}", corpus_dir(), name);
        let raw = std::fs::read_to_string(&path).unwrap();
        let enc = Command::new(bin())
            .args(["convert", "--lossless", "--no-legend", &path])
            .output()
            .unwrap();
        assert!(enc.status.success());
        let encoded = String::from_utf8_lossy(&enc.stdout).to_string();
        let decoded = htoon_core::decode::decode(&encoded)
            .unwrap_or_else(|e| panic!("{name}: decode failed: {e}"));
        assert_eq!(
            htoon_core::parse::parse_html(&decoded).debug_tree(),
            htoon_core::parse::parse_html(&raw).debug_tree(),
            "{name}: lossless round-trip diverged"
        );
    }
}
