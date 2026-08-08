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
    // Cards with irregularly-present badges, ratings, shipping notes and
    // stock warnings. Exact shape matching manages only ~39% here.
    ("optional.html", 0.70),
    // Reference docs: per-token syntax highlighting, an ASCII diagram, and
    // links that URL-encode the code sample beside them.
    ("code.html", 0.50),
    // Lower than the others by design: a hand-written template is already
    // terse, and the form-semantics attributes htoon keeps (action, method,
    // for, required) are most of what is left.
    ("template.html", 0.33),
];

/// Cards whose optional fields appear irregularly must still land in one
/// table, with a column per optional field. Exact shape matching splits this
/// fixture into five short runs and leaves several cards ungrouped.
#[test]
fn irregular_optional_fields_still_form_one_table() {
    let out = convert("optional.html");
    let header = out
        .lines()
        .find(|l| l.trim_start().starts_with("li.card["))
        .unwrap_or_else(|| panic!("no card table in:\n{out}"));
    assert!(
        header.contains("li.card[30]"),
        "expected all 30 cards in one table: {header}"
    );
    for optional in ["card__badge", "card__rating", "card__ship", "card__note"] {
        assert!(
            header.contains(optional),
            "optional column {optional} missing from: {header}"
        );
    }
    // Exactly one block, not several short runs.
    assert_eq!(
        out.lines()
            .filter(|l| l.trim_start().starts_with("li.card["))
            .count(),
        1,
        "cards were split across runs:\n{out}"
    );
}

/// Syntax highlighters wrap every token in its own span. Left alone each one
/// becomes an output line — a single real doc page produced over 3,600 — so a
/// code block must arrive as exactly one line, with its indentation intact.
#[test]
fn highlighted_code_blocks_do_not_explode_into_one_line_per_token() {
    let out = convert("code.html");
    assert!(
        !out.lines().any(|l| l.trim_start().starts_with("span")),
        "highlighting spans reached the output:\n{out}"
    );

    let code_lines: Vec<&str> = out
        .lines()
        .filter(|l| l.contains("let mut v = Vec::new();"))
        .collect();
    assert_eq!(code_lines.len(), 1, "code block was split: {code_lines:?}");
    assert!(
        code_lines[0].contains("\\n    "),
        "code indentation lost: {}",
        code_lines[0]
    );

    // The ASCII diagram is alignment and nothing else.
    let diagram = out
        .lines()
        .find(|l| l.contains("+-----------+"))
        .expect("diagram line");
    assert!(
        diagram.contains("| ptr       | len    |"),
        "column alignment lost: {diagram}"
    );
}

/// Raising the bar past pure containment must split the run again — proof the
/// knob is wired to the behaviour and not silently ignored.
#[test]
fn shape_similarity_is_honoured() {
    let out = Command::new(bin())
        .args([
            "convert",
            "--no-legend",
            "--min-rows",
            "30",
            &format!("{}/optional.html", corpus_dir()),
        ])
        .output()
        .unwrap();
    let relaxed = String::from_utf8_lossy(&out.stdout);
    assert!(relaxed.contains("li.card[30]"), "got:\n{relaxed}");

    let out = Command::new(bin())
        .args([
            "convert",
            "--no-legend",
            "--min-rows",
            "31",
            &format!("{}/optional.html", corpus_dir()),
        ])
        .output()
        .unwrap();
    let strict = String::from_utf8_lossy(&out.stdout);
    assert!(
        !strict.contains("li.card["),
        "min-rows above the run length must prevent the table:\n{strict}"
    );
}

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
