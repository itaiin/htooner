//! TOON value encoding: quoting, escaping, and delimiter selection.
//!
//! Follows the TOON spec's §7.1 escape table and §7.2 quoting rules so that a
//! conforming TOON decoder reads our tabular blocks without special cases.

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
    fn declares_only_non_default_delimiters() {
        assert_eq!(delim_marker(','), "");
        assert_eq!(delim_marker('|'), "|");
        assert_eq!(delim_marker('\t'), "\t");
    }
}
