//! Renders the reduced DOM as htoon text: an indented Pug-like skeleton with
//! TOON tabular blocks wherever repetition was detected.

use crate::collapse::selector_of;
use crate::dom::{Dom, NodeId, NodeKind, TableGroup};
use crate::toon::{delim_marker, pick_delimiter, quote_value};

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
}

impl Default for EmitOpts {
    fn default() -> Self {
        EmitOpts {
            anchors: Anchors::Landmarks,
            legend: true,
            indent: 2,
        }
    }
}

pub const LEGEND: &str = "\
# htoon v1 — indented HTML. `tag#id.class(attr=val) text`; `>` is a single-child chain.
# `tag[N]{cols}:` is N repeated siblings as TOON rows; `_` is element text, `@a` attribute a.
# `§N` marks the source line. Values follow TOON quoting.";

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
        NodeKind::Element { tag, .. } if is_frame(tag) => {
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
                    .map(|(k, v)| format!("{k}={}", attr_value(v)))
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
                line.push_str(t);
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
            let pad = " ".repeat(depth * opts.indent);
            out.push_str(&format!("{pad}{t}\n"));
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
    let cols = tg.columns.join(&ds);
    let mut header = format!(
        "{pad}{}[{}{}]{{{}}}:",
        tg.row_tag,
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
        assert!(out.contains("a[3]{_,@href}:"), "got:\n{out}");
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
                },
            },
        );
        assert!(out.contains("§2"), "got:\n{out}");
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
