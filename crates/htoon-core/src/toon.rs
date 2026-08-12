//! TOON value encoding: quoting, escaping, key quoting and delimiter selection.
//!
//! Implements the TOON spec's §7.1 escape table, §7.2 value quoting and §7.3
//! key grammar, so a tabular block is a valid TOON document on its own.
//!
//! An independent implementation written against the published specification —
//! no TOON source is vendored or derived. TOON is MIT licensed, Copyright (c)
//! 2025-PRESENT Johann Schopplich: <https://github.com/toon-format/toon>.
//!
//! Conformance is checked, not assumed. An earlier version emitted keys bare
//! whatever they contained; every block still decoded, because the reference
//! decoder is lenient, while violating §7.3 for a fifth of block keys and two
//! thirds of field names. See `docs/toon-conformance.md`.

/// Delimiters in escalation order. A block uses the first one that appears in
/// none of its values, so quoting stays rare.
const DELIMS: [char; 3] = [',', '|', '\t'];

pub fn pick_delimiter(rows: &[Vec<String>]) -> char {
    for d in DELIMS {
        if !rows.iter().any(|r| r.iter().any(|v| v.contains(d))) {
            return d;
        }
    }
    // Every candidate occurs in the data; fall back to the last and let
    // quoting carry the ambiguity.
    DELIMS[DELIMS.len() - 1]
}

/// The marker written inside the `[N…]` header to declare a non-default
/// delimiter. Comma is the default and needs no marker.
pub fn delim_marker(d: char) -> &'static str {
    match d {
        '|' => "|",
        '\t' => "\t",
        _ => "",
    }
}

fn looks_numeric(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'-' {
        i += 1;
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return false;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let f = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == f {
            return false;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e {
            return false;
        }
    }
    i == b.len()
}

fn needs_quoting(s: &str, delim: char) -> bool {
    if s.is_empty() {
        return true;
    }
    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return true;
    }
    if matches!(s, "true" | "false" | "null") {
        return true;
    }
    if looks_numeric(s) {
        return true;
    }
    if s.starts_with('-') || s.starts_with('#') {
        return true;
    }
    s.chars().any(|c| {
        c == delim
            || c == ':'
            || c == '"'
            || c == '\\'
            || c == '['
            || c == ']'
            || c == '{'
            || c == '}'
            || c.is_control()
    })
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn quote_value(s: &str, delim: char) -> String {
    if needs_quoting(s, delim) {
        format!("\"{}\"", escape(s))
    } else {
        s.to_string()
    }
}

/// Whether a key may appear bare, per spec §7.3: `^[A-Za-z_][A-Za-z0-9_.]*$`.
///
/// Deliberately narrower than it looks. The names htoon derives from markup
/// routinely fall outside it — `a@href` from an attribute slot, any hyphenated
/// CSS class, `tr.athing+tr` from a compound row — so most of them must be
/// quoted.
fn is_bare_key(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Encodes a block key or field name, quoting it when the grammar requires.
///
/// Applies to the header only — once per block, never per row — so the cost is
/// about 0.2% of output, and without it a strict decoder rejects roughly a
/// fifth of the block headers we emit.
pub fn quote_key(s: &str) -> String {
    if is_bare_key(s) {
        s.to_string()
    } else {
        format!("\"{}\"", escape(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_plain_strings_unquoted() {
        assert_eq!(quote_value("Widget", ','), "Widget");
    }

    #[test]
    fn quotes_numeric_looking_strings() {
        assert_eq!(quote_value("123", ','), "\"123\"");
        assert_eq!(quote_value("-1.5e3", ','), "\"-1.5e3\"");
        assert_eq!(quote_value("9.99", ','), "\"9.99\"");
    }

    #[test]
    fn does_not_treat_version_strings_as_numeric() {
        assert_eq!(quote_value("1.2.3", ','), "1.2.3");
    }

    #[test]
    fn quotes_literals_and_empty() {
        assert_eq!(quote_value("true", ','), "\"true\"");
        assert_eq!(quote_value("null", ','), "\"null\"");
        assert_eq!(quote_value("", ','), "\"\"");
    }

    #[test]
    fn quotes_when_value_contains_active_delimiter() {
        assert_eq!(quote_value("a,b", ','), "\"a,b\"");
        assert_eq!(quote_value("a,b", '|'), "a,b");
    }

    #[test]
    fn quotes_structural_characters_and_leading_markers() {
        assert_eq!(quote_value("k: v", ','), "\"k: v\"");
        assert_eq!(quote_value("#tag", ','), "\"#tag\"");
        assert_eq!(quote_value("-x", ','), "\"-x\"");
        assert_eq!(quote_value(" pad ", ','), "\" pad \"");
        assert_eq!(quote_value("a[0]", ','), "\"a[0]\"");
    }

    #[test]
    fn escapes_backslash_quote_and_newline() {
        assert_eq!(quote_value("a\"b", ','), "\"a\\\"b\"");
        assert_eq!(quote_value("a\\b", ','), "\"a\\\\b\"");
        assert_eq!(quote_value("a\nb", ','), "\"a\\nb\"");
    }

    #[test]
    fn escalates_delimiter_when_commas_present() {
        let rows = vec![vec!["a,b".to_string()]];
        assert_eq!(pick_delimiter(&rows), '|');
        let rows2 = vec![vec!["plain".to_string()]];
        assert_eq!(pick_delimiter(&rows2), ',');
        let rows3 = vec![vec!["a,b|c".to_string()]];
        assert_eq!(pick_delimiter(&rows3), '\t');
    }

    #[test]
    fn leaves_spec_legal_keys_bare() {
        // Exactly the grammar in spec 7.3: ^[A-Za-z_][A-Za-z0-9_.]*$
        for k in [
            "li",
            "span.price",
            "span.card__price",
            "_",
            "a2",
            "Region",
            "x.y.z",
        ] {
            assert_eq!(quote_key(k), k, "{k} should stay bare");
        }
    }

    #[test]
    fn quotes_keys_the_grammar_forbids() {
        // Every one of these is a name htoon actually derives from real markup.
        for k in [
            "a@href",                     // attribute slot
            "li.product-card.card--grid", // hyphenated CSS class
            "tr.athing+tr",               // compound row of an interleaved cycle
            "div>svg.pikchr",             // collapsed wrapper chain
            "Head-count",                 // column name taken from a <thead>
            "2col",                       // leading digit
            "",                           // empty
        ] {
            let q = quote_key(k);
            assert!(
                q.starts_with('"') && q.ends_with('"'),
                "{k:?} must be quoted, got {q}"
            );
        }
    }

    #[test]
    fn escapes_inside_quoted_keys() {
        assert_eq!(quote_key("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_key("a\nb"), "\"a\\nb\"");
    }

    #[test]
    fn declares_only_non_default_delimiters() {
        assert_eq!(delim_marker(','), "");
        assert_eq!(delim_marker('|'), "|");
        assert_eq!(delim_marker('\t'), "\t");
    }
}
