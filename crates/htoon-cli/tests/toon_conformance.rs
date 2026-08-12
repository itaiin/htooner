//! Every tabular block htoon emits must conform to the TOON grammar.
//!
//! This is checked rather than asserted because the claim was once wrong: the
//! blocks decoded fine against the reference implementation, which is lenient,
//! while violating the written grammar for roughly a fifth of block keys and
//! two thirds of field names. A lenient decoder is not a specification.
//!
//! The reference implementation is TypeScript, so a cross-check against it
//! needs Node and lives outside `cargo test` — see `docs/toon-conformance.md`.
//! What follows validates the emitted syntax directly, with no extra runtime.

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_htoon")
}

fn corpus_dir() -> String {
    format!("{}/../../corpus", env!("CARGO_MANIFEST_DIR"))
}

fn fixtures() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(corpus_dir())
        .expect("corpus")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "html"))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    v.sort();
    assert!(v.len() >= 5, "expected a corpus, found {}", v.len());
    v
}

/// Converts with anchors off. `§N` is an htoon annotation with no place in the
/// TOON grammar, so a block carrying one is not a TOON document — which is why
/// `fetch` defaults to no anchors.
fn convert(path: &str) -> String {
    let out = Command::new(bin())
        .args(["convert", "--no-legend", "--anchors", "none", path])
        .output()
        .expect("run htoon");
    assert!(out.status.success(), "convert failed for {path}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A tabular block header: `key[N]{fields}:`, with an optional delimiter mark.
struct Header {
    key: String,
    fields: Vec<String>,
    delim: char,
    rows: usize,
}

fn parse_header(line: &str) -> Option<Header> {
    let line = line.trim_start();
    let open = line.find('[')?;
    let close = line[open..].find(']')? + open;
    let brace = line[close..].find('{')? + close;
    if !line.ends_with("}:") {
        return None;
    }
    let inner = &line[open + 1..close];
    let (count, delim) = match inner.chars().last() {
        Some('|') => (&inner[..inner.len() - 1], '|'),
        Some('\t') => (&inner[..inner.len() - 1], '\t'),
        _ => (inner, ','),
    };
    let rows: usize = count.parse().ok()?;
    let fields = line[brace + 1..line.len() - 2].to_string();
    Some(Header {
        key: line[..open].to_string(),
        fields: split_fields(&fields, delim),
        delim,
        rows,
    })
}

/// Splits on the delimiter, ignoring one inside a quoted name.
fn split_fields(s: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in s.chars() {
        match c {
            _ if escaped => {
                cur.push(c);
                escaped = false;
            }
            '\\' if quoted => {
                cur.push(c);
                escaped = true;
            }
            '"' => {
                cur.push(c);
                quoted = !quoted;
            }
            c if c == delim && !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() || !out.is_empty() {
        out.push(cur);
    }
    out
}

/// Spec §7.3: a bare key matches `^[A-Za-z_][A-Za-z0-9_.]*$`. Anything else
/// has to arrive quoted.
fn is_spec_legal(name: &str) -> bool {
    if name.starts_with('"') && name.ends_with('"') && name.len() >= 2 {
        return true;
    }
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn headers(text: &str) -> Vec<Header> {
    text.lines().filter_map(parse_header).collect()
}

#[test]
fn every_block_key_and_field_name_is_bare_or_quoted() {
    let mut checked = 0;
    for path in fixtures() {
        let out = convert(&path);
        for h in headers(&out) {
            checked += 1;
            assert!(
                is_spec_legal(&h.key),
                "{path}: block key {:?} is neither a bare key nor quoted",
                h.key
            );
            for f in &h.fields {
                assert!(
                    is_spec_legal(f),
                    "{path}: field name {f:?} is neither a bare key nor quoted"
                );
            }
        }
    }
    assert!(checked >= 10, "expected blocks to check, found {checked}");
}

#[test]
fn the_names_that_need_quoting_actually_get_quoted() {
    // Guards against the check passing because nothing needed quoting: real
    // markup produces `@`, `-` and `>` in names constantly.
    let mut quoted = 0;
    for path in fixtures() {
        for h in headers(&convert(&path)) {
            quoted += h.fields.iter().filter(|f| f.starts_with('"')).count();
            if h.key.starts_with('"') {
                quoted += 1;
            }
        }
    }
    assert!(
        quoted > 0,
        "no name required quoting — the conformance check is vacuous"
    );
}

#[test]
fn declared_row_count_matches_the_rows_that_follow() {
    for path in fixtures() {
        let out = convert(&path);
        let lines: Vec<&str> = out.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let Some(h) = parse_header(line) else {
                continue;
            };
            let indent = line.len() - line.trim_start().len();
            let actual = lines[i + 1..]
                .iter()
                .take_while(|l| {
                    l.len() > indent
                        && l.starts_with(&" ".repeat(indent + 2))
                        && !l.trim().is_empty()
                })
                .count();
            assert_eq!(
                h.rows, actual,
                "{path}: header declares {} rows, {actual} follow: {line}",
                h.rows
            );
        }
    }
}

#[test]
fn every_row_has_exactly_as_many_values_as_the_header_declares() {
    // A value hiding an unquoted delimiter would split into an extra field and
    // silently shift every later column.
    for path in fixtures() {
        let out = convert(&path);
        let lines: Vec<&str> = out.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let Some(h) = parse_header(line) else {
                continue;
            };
            let indent = line.len() - line.trim_start().len();
            for row in lines[i + 1..].iter().take(h.rows) {
                let values = split_fields(row.trim_start(), h.delim);
                assert_eq!(
                    values.len(),
                    h.fields.len(),
                    "{path}: row has {} values, header declares {}: {row}",
                    values.len(),
                    h.fields.len()
                );
            }
            let _ = indent;
        }
    }
}
