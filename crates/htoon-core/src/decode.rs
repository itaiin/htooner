//! Reconstructs HTML from lossless htoon.
//!
//! Only the lossless profile is decodable: it performs no wrapper collapse, no
//! markdown inlining, no truncation, and no tabularization, so every line is
//! either an element with an optional attribute group and inline text, or a
//! standalone text line.

use crate::tags;

pub fn decode(input: &str) -> Result<String, String> {
    let mut out = String::new();
    // Open elements as (indent, tag), innermost last.
    let mut stack: Vec<(usize, String)> = Vec::new();

    for (lineno, raw) in input.lines().enumerate() {
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        close_to(&mut stack, indent, &mut out);

        let line = raw.trim_start();
        let in_raw = stack
            .last()
            .map(|(_, t)| tags::is_raw_text(t))
            .unwrap_or(false);
        match parse_line(line).map_err(|e| format!("line {}: {e}", lineno + 1))? {
            Line::Text(t) => out.push_str(&text_body(&t, in_raw)),
            Line::Element { tag, attrs, text } => {
                out.push('<');
                out.push_str(&tag);
                for (k, v) in &attrs {
                    out.push_str(&format!(" {k}=\"{}\"", escape_attr(v)));
                }
                out.push('>');
                if let Some(t) = text {
                    out.push_str(&text_body(&t, tags::is_raw_text(&tag)));
                }
                if !tags::is_void(&tag) {
                    stack.push((indent, tag));
                }
            }
        }
    }
    close_to(&mut stack, 0, &mut out);
    Ok(out)
}

fn close_to(stack: &mut Vec<(usize, String)>, indent: usize, out: &mut String) {
    while let Some((i, _)) = stack.last() {
        if *i >= indent {
            let (_, tag) = stack.pop().expect("checked non-empty");
            out.push_str(&format!("</{tag}>"));
        } else {
            break;
        }
    }
}

enum Line {
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
        text: Option<String>,
    },
    Text(String),
}

/// A line is an element when it starts with a tag-name character; anything
/// else is a bare text line.
fn parse_line(line: &str) -> Result<Line, String> {
    if let Some(t) = line.strip_prefix("| ") {
        return Ok(Line::Text(t.to_string()));
    }
    if line == "|" {
        return Ok(Line::Text(String::new()));
    }
    let first = line.chars().next().ok_or("empty line")?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Ok(Line::Text(line.to_string()));
    }

    let sel_end = line.find(['(', ' ']).unwrap_or(line.len());
    let sel = &line[..sel_end];
    let (tag, id, classes) = split_selector(sel);

    let mut attrs = Vec::new();
    if let Some(i) = id {
        attrs.push(("id".to_string(), i));
    }
    if !classes.is_empty() {
        attrs.push(("class".to_string(), classes.join(" ")));
    }

    let rest = &line[sel_end..];
    let (group, tail) = if rest.starts_with('(') {
        let close = find_attr_close(rest).ok_or("unterminated attribute group")?;
        (&rest[1..close], &rest[close + 1..])
    } else {
        ("", rest)
    };
    attrs.extend(parse_attrs(group)?);

    let text = {
        let t = tail.strip_prefix(' ').unwrap_or(tail);
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    };

    Ok(Line::Element { tag, attrs, text })
}

/// Finds the `)` that closes the group, ignoring parens inside quoted values.
fn find_attr_close(s: &str) -> Option<usize> {
    let mut in_quotes = false;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ')' if !in_quotes => return Some(i),
            _ => {}
        }
    }
    None
}

fn split_selector(sel: &str) -> (String, Option<String>, Vec<String>) {
    let mut tag = String::new();
    let mut id = None;
    let mut classes = Vec::new();
    let mut cur = String::new();
    let mut mode = 0u8; // 0 tag, 1 id, 2 class

    let flush = |mode: u8,
                 cur: &mut String,
                 tag: &mut String,
                 id: &mut Option<String>,
                 classes: &mut Vec<String>| {
        if cur.is_empty() {
            return;
        }
        match mode {
            0 => *tag = std::mem::take(cur),
            1 => *id = Some(std::mem::take(cur)),
            _ => classes.push(std::mem::take(cur)),
        }
    };

    for c in sel.chars() {
        match c {
            '#' => {
                flush(mode, &mut cur, &mut tag, &mut id, &mut classes);
                mode = 1;
            }
            '.' => {
                flush(mode, &mut cur, &mut tag, &mut id, &mut classes);
                mode = 2;
            }
            _ => cur.push(c),
        }
    }
    flush(mode, &mut cur, &mut tag, &mut id, &mut classes);
    (tag, id, classes)
}

fn parse_attrs(group: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut chars = group.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c == ' ' {
            chars.next();
            continue;
        }
        // key
        let mut key = String::new();
        while let Some(&(_, c)) = chars.peek() {
            if c == '=' || c == ' ' {
                break;
            }
            key.push(c);
            chars.next();
        }
        if key.is_empty() {
            return Err(format!("empty attribute name at offset {start}"));
        }
        // value
        let mut value = String::new();
        if let Some(&(_, '=')) = chars.peek() {
            chars.next();
            if let Some(&(_, '"')) = chars.peek() {
                chars.next();
                let mut escaped = false;
                for (_, c) in chars.by_ref() {
                    if escaped {
                        value.push(unescape_char(c));
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        break;
                    } else {
                        value.push(c);
                    }
                }
            } else {
                while let Some(&(_, c)) = chars.peek() {
                    if c == ' ' {
                        break;
                    }
                    value.push(c);
                    chars.next();
                }
            }
        }
        out.push((key, value));
    }
    Ok(out)
}

fn unescape_char(c: char) -> char {
    match c {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        other => other,
    }
}

/// Restores a text body: unfold the line escaping, then HTML-escape unless the
/// enclosing element holds raw text, where `<` and `&` are literal.
fn text_body(s: &str, raw: bool) -> String {
    let t = crate::emit::unescape_line(s);
    if raw {
        t
    } else {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{Anchors, EmitOpts};
    use crate::profile::Profile;
    use crate::{ConvertOpts, convert};

    fn roundtrip(html: &str) -> String {
        let opts = ConvertOpts {
            profile: Profile::lossless(),
            emit: EmitOpts {
                anchors: Anchors::None,
                legend: false,
                indent: 2,
                keep_frame: false,
            },
        };
        let encoded = convert(html, &opts);
        decode(&encoded).unwrap_or_else(|e| panic!("decode failed: {e}\nencoded:\n{encoded}"))
    }

    fn norm(html: &str) -> String {
        crate::parse::parse_html(html).debug_tree()
    }

    fn assert_roundtrip(html: &str) {
        let back = roundtrip(html);
        assert_eq!(norm(&back), norm(html), "\ndecoded to:\n{back}");
    }

    #[test]
    fn round_trips_nested_elements() {
        assert_roundtrip(
            "<html><body><div id=\"a\" class=\"b c\"><p>hello</p></div></body></html>",
        );
    }

    #[test]
    fn round_trips_attributes_including_non_allowlisted() {
        assert_roundtrip(
            "<html><body><a href=\"/x\" onclick=\"f()\" style=\"color:red\">go</a></body></html>",
        );
    }

    #[test]
    fn round_trips_repeated_siblings_without_tabularizing() {
        assert_roundtrip("<html><body><ul><li>a</li><li>b</li><li>c</li></ul></body></html>");
    }

    #[test]
    fn round_trips_text_with_special_characters() {
        assert_roundtrip("<html><body><p>a &amp; b &lt; c</p></body></html>");
    }

    #[test]
    fn round_trips_void_elements() {
        assert_roundtrip("<html><body><p>a<br>b</p><img src=\"/x.png\" alt=\"x\"></body></html>");
    }

    #[test]
    fn round_trips_inline_formatting_without_markdown_flattening() {
        assert_roundtrip("<html><body><p>Revenue grew <strong>12%</strong> yoy</p></body></html>");
    }

    #[test]
    fn round_trips_a_whole_realistic_page() {
        let html = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/listing.html"
        ))
        .expect("corpus/listing.html");
        assert_roundtrip(&html);
    }

    #[test]
    fn splits_selector_into_tag_id_and_classes() {
        let (tag, id, classes) = split_selector("div#main.a.b");
        assert_eq!(tag, "div");
        assert_eq!(id.as_deref(), Some("main"));
        assert_eq!(classes, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn parses_quoted_attribute_values_containing_spaces_and_parens() {
        let attrs = parse_attrs("onclick=\"f(1, 2)\" id=x").unwrap();
        assert_eq!(attrs[0], ("onclick".to_string(), "f(1, 2)".to_string()));
        assert_eq!(attrs[1], ("id".to_string(), "x".to_string()));
    }

    #[test]
    fn reports_an_error_rather_than_panicking_on_malformed_input() {
        assert!(decode("div(unterminated").is_err());
    }
}
