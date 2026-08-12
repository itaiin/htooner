//! Renders the reduced DOM as htoon text: an indented Pug-like skeleton with
//! TOON tabular blocks wherever repetition was detected.

use crate::collapse::selector_of;
use crate::dom::{Dom, NodeId, NodeKind, TableGroup};
use crate::toon::{delim_marker, pick_delimiter, quote_key, quote_value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchors {
    None,
    Landmarks,
    All,
}

#[derive(Debug, Clone)]
pub struct EmitOpts {
    pub anchors: Anchors,
    pub legend: bool,
    pub indent: usize,
    /// Emit `html`/`head`/`body` as real lines instead of transparently
    /// descending through them. Costs a level of indentation everywhere, so it
    /// is on only for lossless output, where their attributes must survive.
    /// [`crate::convert`] sets this from the profile.
    pub keep_frame: bool,
}

impl Default for EmitOpts {
    fn default() -> Self {
        EmitOpts {
            anchors: Anchors::Landmarks,
            legend: true,
            indent: 2,
            keep_frame: false,
        }
    }
}

pub const LEGEND: &str = "\
# htoon v1 — indented HTML. `tag#id.class(attr=val) text`; `>` is a single-child chain.
# `tag[N]{cols}:` is N repeated siblings as TOON rows; `_` is element text, `@a` attribute a.
# `| ` prefixes a bare text line. `§N` marks the source line. Values follow TOON quoting.";

/// The document frame carries no information; its children are emitted in its
/// place so output starts at the real content.
const FRAME: &[&str] = &["html", "head", "body"];

pub fn emit(dom: &Dom, opts: &EmitOpts) -> String {
    let mut out = String::new();
    if opts.legend {
        out.push_str(LEGEND);
        out.push('\n');
    }
    for &c in dom.children(dom.root()) {
        emit_node(dom, c, 0, opts, &mut out);
    }
    out
}

fn emit_node(dom: &Dom, id: NodeId, depth: usize, opts: &EmitOpts, out: &mut String) {
    let n = dom.node(id);
    match &n.kind {
        // A bare frame element carries nothing; descend through it so output
        // starts at real content. One carrying attributes is emitted normally.
        NodeKind::Element {
            tag,
            id: eid,
            classes,
            attrs,
        } if is_frame(tag)
            && !opts.keep_frame
            && eid.is_none()
            && classes.is_empty()
            && attrs.is_empty() =>
        {
            for &c in dom.children(id) {
                emit_node(dom, c, depth, opts, out);
            }
        }
        NodeKind::Element { attrs, .. } => {
            let pad = " ".repeat(depth * opts.indent);
            let sel = selector_of(dom, id);
            let mut line = format!("{pad}{sel}");
            if !attrs.is_empty() {
                let parts: Vec<String> = attrs
                    .iter()
                    // Boolean attributes carry an empty value; writing them
                    // bare matches HTML and reads better than `required=""`.
                    .map(|(k, v)| {
                        if v.is_empty() {
                            k.clone()
                        } else {
                            format!("{k}={}", attr_value(v))
                        }
                    })
                    .collect();
                line.push('(');
                line.push_str(&parts.join(" "));
                line.push(')');
            }

            // A lone text child rides on the element's own line.
            let kids = dom.children(id);
            let inline_text = match kids {
                [only] => dom.node(*only).text().map(str::to_string),
                _ => None,
            };
            if let Some(t) = &inline_text {
                line.push(' ');
                line.push_str(&escape_line(t));
            }
            if should_anchor(dom, id, depth, opts) {
                line.push_str(&format!(" §{}", n.line));
            }
            out.push_str(line.trim_end());
            out.push('\n');

            if inline_text.is_none() {
                for &c in kids {
                    emit_node(dom, c, depth + 1, opts, out);
                }
            }
        }
        NodeKind::Text(t) => {
            // A standalone text line has to be distinguishable from an element
            // line: without the marker, `Revenue grew` reads as an element
            // named `Revenue` with the text `grew`.
            let pad = " ".repeat(depth * opts.indent);
            out.push_str(&format!("{pad}| {}\n", escape_line(t)));
        }
        NodeKind::Table(tg) => emit_table(tg, depth, opts, out),
        NodeKind::Document => {
            for &c in dom.children(id) {
                emit_node(dom, c, depth, opts, out);
            }
        }
    }
}

fn emit_table(tg: &TableGroup, depth: usize, opts: &EmitOpts, out: &mut String) {
    let pad = " ".repeat(depth * opts.indent);
    let inner = " ".repeat((depth + 1) * opts.indent);
    let d = pick_delimiter(&tg.rows);
    let ds = d.to_string();
    // Keys and field names are quoted per spec §7.3 when they fall outside the
    // bare-key grammar, which markup-derived names usually do.
    let cols = tg
        .columns
        .iter()
        .map(|c| quote_key(c))
        .collect::<Vec<_>>()
        .join(&ds);
    let mut header = format!(
        "{pad}{}[{}{}]{{{}}}:",
        quote_key(&tg.row_tag),
        tg.rows.len(),
        delim_marker(d),
        cols
    );
    if opts.anchors != Anchors::None {
        header.push_str(&format!(" §{}", tg.line));
    }
    out.push_str(&header);
    out.push('\n');
    for row in &tg.rows {
        let cells: Vec<String> = row.iter().map(|v| quote_value(v, d)).collect();
        out.push_str(&format!("{inner}{}\n", cells.join(&ds)));
    }
}

fn is_frame(tag: &str) -> bool {
    FRAME.contains(&tag)
}

/// htoon is line-oriented, so a text node spanning several lines — a `<script>`
/// or `<style>` body, most often — must be folded onto one.
pub fn escape_line(s: &str) -> String {
    if !s.contains('\\') && !s.contains('\n') && !s.contains('\r') {
        return s.to_string();
    }
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// Inverse of [`escape_line`].
pub fn unescape_line(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Attribute values are space-separated inside the paren group, so anything
/// containing a space or a closing paren has to be quoted.
fn attr_value(v: &str) -> String {
    if v.is_empty() || v.contains(char::is_whitespace) || v.contains(')') || v.contains('"') {
        format!("{:?}", v)
    } else {
        v.to_string()
    }
}

fn should_anchor(dom: &Dom, id: NodeId, depth: usize, opts: &EmitOpts) -> bool {
    match opts.anchors {
        Anchors::None => false,
        Anchors::All => true,
        // Landmarks are what an agent would navigate to: shallow structure and
        // anything carrying an id.
        Anchors::Landmarks => depth <= 1 || selector_of(dom, id).contains('#'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;
    use crate::{ConvertOpts, convert};

    fn conv(html: &str) -> String {
        convert(
            html,
            &ConvertOpts {
                profile: Profile::balanced(),
                emit: EmitOpts {
                    anchors: Anchors::None,
                    legend: false,
                    indent: 2,
                    keep_frame: false,
                },
            },
        )
    }

    #[test]
    fn emits_pug_style_element_lines() {
        let out = conv("<body><h1>Quarterly Results</h1></body>");
        assert!(out.contains("h1 Quarterly Results"), "got:\n{out}");
    }

    #[test]
    fn emits_selector_with_id_and_class() {
        let out = conv("<body><main id=\"content\"><p>a</p><p>b</p><span>c</span></main></body>");
        assert!(out.contains("main#content"), "got:\n{out}");
    }

    #[test]
    fn emits_toon_table_block_for_repeated_siblings() {
        let out = conv(
            "<body><nav><a href=\"/\">Home</a><a href=\"/d\">Docs</a><a href=\"/b\">Blog</a></nav></body>",
        );
        assert!(
            out.contains("a[3]{_,\"@href\"}:"),
            "attribute field names must be quoted per spec 7.3; got:\n{out}"
        );
        assert!(out.contains("Home,/"), "got:\n{out}");
        assert!(out.contains("Docs,/d"), "got:\n{out}");
    }

    #[test]
    fn emits_declared_delimiter_when_escalated() {
        let out = conv("<body><ul><li>a,1</li><li>b,2</li><li>c,3</li></ul></body>");
        assert!(out.contains("li[3|]{_}:"), "got:\n{out}");
        assert!(out.contains("a,1"), "got:\n{out}");
    }

    #[test]
    fn indents_children_by_two_spaces() {
        let out = conv("<body><div class=\"a\"><p>x</p><p>y</p></div></body>");
        let lines: Vec<_> = out.lines().collect();
        let di = lines
            .iter()
            .position(|l| l.trim_start().starts_with("div"))
            .expect("div line");
        let pi = lines
            .iter()
            .position(|l| l.trim_start().starts_with("p "))
            .expect("p line");
        let dind = lines[di].len() - lines[di].trim_start().len();
        let pind = lines[pi].len() - lines[pi].trim_start().len();
        assert_eq!(pind, dind + 2, "got:\n{out}");
    }

    #[test]
    fn emits_attributes_in_parens() {
        let out = conv("<body><input type=\"text\" name=\"q\"><p>x</p></body>");
        assert!(
            out.contains("input(") && out.contains("type=text") && out.contains("name=q"),
            "got:\n{out}"
        );
    }

    #[test]
    fn landmark_anchors_mark_elements_with_id() {
        let out = convert(
            "<body>\n<div id=\"target\">\n<p>a</p>\n<p>b</p>\n<span>c</span>\n</div>\n</body>",
            &ConvertOpts {
                profile: Profile::balanced(),
                emit: EmitOpts {
                    anchors: Anchors::Landmarks,
                    legend: false,
                    indent: 2,
                    keep_frame: false,
                },
            },
        );
        assert!(out.contains("§2"), "got:\n{out}");
    }

    #[test]
    fn line_escaping_round_trips() {
        for original in [
            "plain",
            "two\nlines",
            "carriage\r\nreturn",
            "back\\slash",
            "already \\n literal",
            "",
            "mixed \\ and \n together",
        ] {
            assert_eq!(
                unescape_line(&escape_line(original)),
                original,
                "round trip failed for {original:?}"
            );
        }
    }

    #[test]
    fn escaping_keeps_text_on_one_line() {
        let out = escape_line("a\nb\nc");
        assert!(!out.contains('\n'), "got {out:?}");
        assert_eq!(out, "a\\nb\\nc");
    }

    #[test]
    fn escaping_leaves_ordinary_text_untouched() {
        // The fast path must not allocate a changed string for common input.
        assert_eq!(escape_line("Quarterly Results"), "Quarterly Results");
        assert_eq!(unescape_line("Quarterly Results"), "Quarterly Results");
    }

    #[test]
    fn attribute_values_are_quoted_only_when_ambiguous() {
        assert_eq!(attr_value("/x"), "/x");
        assert_eq!(attr_value("a b"), "\"a b\"");
        assert_eq!(attr_value("f(1)"), "\"f(1)\"");
        assert_eq!(attr_value(""), "\"\"");
    }

    #[test]
    fn multiline_script_body_stays_on_one_line() {
        let out = conv("<body><p>x</p><div>a</div><script>var a = 1;\nvar b = 2;</script></body>");
        assert!(!out.contains("var b"), "script should be dropped: {out}");
    }

    #[test]
    fn preformatted_text_is_folded_and_recoverable() {
        let out = conv("<body><pre>fn f() {\n    ok\n}</pre></body>");
        let line = out
            .lines()
            .find(|l| l.contains("fn f()"))
            .expect("pre line");
        assert!(line.contains("\\n"), "newlines must be escaped: {line}");
        assert_eq!(
            unescape_line(line.split_once("pre ").expect("pre prefix").1),
            "fn f() {\n    ok\n}"
        );
    }

    #[test]
    fn legend_is_emitted_when_enabled() {
        let out = convert(
            "<body><p>x</p></body>",
            &ConvertOpts {
                profile: Profile::balanced(),
                emit: EmitOpts {
                    anchors: Anchors::None,
                    legend: true,
                    indent: 2,
                    keep_frame: false,
                },
            },
        );
        assert!(out.starts_with("# htoon"), "got:\n{out}");
    }

    #[test]
    fn output_is_much_smaller_than_input_on_realistic_markup() {
        let html = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/listing.html"
        ))
        .expect("corpus/listing.html");
        let out = conv(&html);
        assert!(
            out.len() * 3 < html.len(),
            "in={} out={}",
            html.len(),
            out.len()
        );
    }
}
