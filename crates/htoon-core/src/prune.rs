//! Removes markup an agent cannot use: noise tags, non-semantic attributes,
//! class soup, structurally empty elements, and runaway text.

use crate::dom::{Dom, NodeId, NodeKind};
use crate::profile::Profile;
use crate::tags;

pub fn prune(dom: &mut Dom, profile: &Profile) {
    let root = dom.root();
    if profile.lossless {
        // Lossless fidelity is defined as normalized-DOM equivalence, which
        // does not preserve insignificant whitespace. Dropping source
        // indentation keeps lossless output from being *larger* than the
        // input, without weakening the round-trip guarantee.
        strip_format_whitespace(dom, root);
        return;
    }
    prune_children(dom, root, profile, false);
}

fn strip_format_whitespace(dom: &mut Dom, parent: NodeId) {
    let kept: Vec<NodeId> = dom
        .children(parent)
        .to_vec()
        .into_iter()
        .filter(|&id| match &dom.node(id).kind {
            NodeKind::Text(t) => !(t.trim().is_empty() && t.contains('\n')),
            _ => true,
        })
        .collect();
    dom.set_children(parent, kept.clone());
    for id in kept {
        strip_format_whitespace(dom, id);
    }
}

/// Rewrites `parent`'s child list, recursing first so a parent sees its
/// children in their final state before deciding whether it is itself empty.
fn prune_children(dom: &mut Dom, parent: NodeId, profile: &Profile, preformatted: bool) {
    let parent_tag = dom.node(parent).tag().unwrap_or_default().to_string();
    let in_head = parent_tag == "head";
    // Significance of whitespace is inherited by the whole subtree: the text
    // that matters is usually inside a `<code>` within the `<pre>`.
    let preformatted = preformatted || tags::is_preformatted(&parent_tag);
    let existing = dom.children(parent).to_vec();
    let mut kept: Vec<NodeId> = Vec::new();

    for id in existing {
        match dom.node(id).kind.clone() {
            NodeKind::Element { ref tag, .. } => {
                let tag = tag.clone();
                if profile.drop_tags.contains(&tag.as_str()) {
                    continue;
                }
                if profile.drop_chrome && tags::is_chrome(&tag) {
                    continue;
                }
                if in_head && !head_keeper(dom, id, &tag) {
                    continue;
                }
                if tag == "svg" {
                    // The inner path data is never useful; the fact that an
                    // icon is present sometimes is.
                    dom.set_children(id, Vec::new());
                } else {
                    prune_children(dom, id, profile, preformatted);
                }
                filter_attrs(dom, id, profile);
                if is_droppable_empty(dom, id, &tag) {
                    continue;
                }
                kept.push(id);
            }
            NodeKind::Text(raw) => {
                let norm = if preformatted {
                    raw.clone()
                } else {
                    normalize_ws(&raw)
                };
                if norm.is_empty() {
                    continue;
                }
                // Whitespace spanning a line break is source indentation, not
                // a word gap. Keeping it produces stray blank lines and, worse,
                // empty columns in tabularized rows.
                if !preformatted && norm.trim().is_empty() && raw.contains('\n') {
                    continue;
                }
                *dom.node_mut(id) = crate::dom::Node {
                    kind: NodeKind::Text(truncate(&norm, profile.max_text)),
                    ..dom.node(id).clone()
                };
                kept.push(id);
            }
            _ => kept.push(id),
        }
    }

    // Whitespace-only text survives only between two inline neighbours, where
    // it is the word gap in `<a>x</a> <a>y</a>`.
    // Both of these exist to strip layout whitespace, which is exactly the
    // content that must survive inside a preformatted block.
    let kept = if preformatted {
        kept
    } else {
        trim_edges(dom, drop_boundary_space(dom, kept))
    };
    dom.set_children(parent, kept);
}

/// An element's own leading and trailing whitespace is presentational, unlike
/// whitespace between its children. Trim it once the child list is final.
fn trim_edges(dom: &mut Dom, kept: Vec<NodeId>) -> Vec<NodeId> {
    if let Some(&first) = kept.first()
        && let NodeKind::Text(t) = &mut dom.node_mut(first).kind
    {
        let trimmed = t.trim_start().to_string();
        *t = trimmed;
    }
    if let Some(&last) = kept.last()
        && let NodeKind::Text(t) = &mut dom.node_mut(last).kind
    {
        let trimmed = t.trim_end().to_string();
        *t = trimmed;
    }
    kept.into_iter()
        .filter(|&id| !matches!(&dom.node(id).kind, NodeKind::Text(t) if t.is_empty()))
        .collect()
}

fn head_keeper(dom: &Dom, id: NodeId, tag: &str) -> bool {
    match tag {
        "title" => true,
        "meta" => match &dom.node(id).kind {
            NodeKind::Element { attrs, .. } => attrs
                .iter()
                .any(|(k, v)| k == "name" && v.eq_ignore_ascii_case("description")),
            _ => false,
        },
        _ => false,
    }
}

fn filter_attrs(dom: &mut Dom, id: NodeId, profile: &Profile) {
    if let NodeKind::Element { attrs, classes, .. } = &mut dom.node_mut(id).kind {
        attrs.retain(|(k, _)| profile.attr_allowed(k));
        if classes.len() > profile.keep_classes {
            classes.truncate(profile.keep_classes);
        }
    }
}

fn is_droppable_empty(dom: &Dom, id: NodeId, tag: &str) -> bool {
    if tags::keep_when_empty(tag) {
        return false;
    }
    let n = dom.node(id);
    if !n.children.is_empty() {
        return false;
    }
    match &n.kind {
        NodeKind::Element {
            id: eid,
            classes,
            attrs,
            ..
        } => eid.is_none() && classes.is_empty() && attrs.is_empty(),
        _ => false,
    }
}

/// Collapses whitespace runs to a single space, preserving edge spaces so that
/// inter-element word gaps survive.
fn normalize_ws(s: &str) -> String {
    let lead = s.starts_with(char::is_whitespace);
    let trail = s.ends_with(char::is_whitespace);
    let core = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if core.is_empty() {
        return if s.is_empty() {
            String::new()
        } else {
            " ".into()
        };
    }
    let mut out = String::new();
    if lead {
        out.push(' ');
    }
    out.push_str(&core);
    if trail {
        out.push(' ');
    }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if max == usize::MAX || s.chars().count() <= max {
        return s.to_string();
    }
    let total = s.chars().count();
    let head: String = s.chars().take(max).collect();
    format!("{head}…[+{} chars]", total - max)
}

fn drop_boundary_space(dom: &Dom, kept: Vec<NodeId>) -> Vec<NodeId> {
    let inline_ish = |id: NodeId| match &dom.node(id).kind {
        NodeKind::Text(_) => true,
        NodeKind::Element { tag, .. } => tags::is_inline(tag),
        _ => false,
    };
    let mut out = Vec::with_capacity(kept.len());
    for (i, &id) in kept.iter().enumerate() {
        let space_only = matches!(&dom.node(id).kind, NodeKind::Text(t) if t.trim().is_empty());
        if space_only {
            let prev_inline = i > 0 && inline_ish(kept[i - 1]);
            let next_inline = i + 1 < kept.len() && inline_ish(kept[i + 1]);
            if !(prev_inline && next_inline) {
                continue;
            }
        }
        out.push(id);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_html;

    fn render_tags(dom: &Dom) -> Vec<String> {
        dom.nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Element { tag, .. } => Some(tag.clone()),
                _ => None,
            })
            .collect()
    }

    fn all_text(dom: &Dom) -> String {
        dom.nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn drops_script_and_style_subtrees() {
        let mut dom =
            parse_html("<body><script>var x=1</script><style>a{}</style><p>keep</p></body>");
        prune(&mut dom, &Profile::balanced());
        let tags = render_tags(&dom);
        assert!(!tags.contains(&"script".to_string()));
        assert!(!tags.contains(&"style".to_string()));
        assert!(tags.contains(&"p".to_string()));
        assert_eq!(all_text(&dom), "keep");
    }

    #[test]
    fn filters_attributes_by_profile() {
        let mut dom = parse_html("<a href=\"/x\" onclick=\"evil()\" data-testid=\"t\">go</a>");
        prune(&mut dom, &Profile::balanced());
        let mut seen = false;
        for n in dom.nodes() {
            if let NodeKind::Element { tag, attrs, .. } = &n.kind
                && tag == "a"
            {
                seen = true;
                let keys: Vec<_> = attrs.iter().map(|(k, _)| k.as_str()).collect();
                assert!(keys.contains(&"href"));
                assert!(keys.contains(&"data-testid"));
                assert!(!keys.contains(&"onclick"));
            }
        }
        assert!(seen, "no anchor survived");
    }

    #[test]
    fn truncates_long_text_with_marker() {
        let long = "x".repeat(500);
        let mut dom = parse_html(&format!("<p>{long}</p>"));
        let mut p = Profile::balanced();
        p.max_text = 100;
        prune(&mut dom, &p);
        let t = all_text(&dom);
        assert!(t.starts_with(&"x".repeat(100)), "got {t}");
        assert!(t.contains("[+400 chars]"), "got {t}");
    }

    #[test]
    fn removes_truly_empty_elements() {
        let mut dom = parse_html("<div><span></span><p>hi</p></div>");
        prune(&mut dom, &Profile::balanced());
        assert!(!render_tags(&dom).contains(&"span".to_string()));
    }

    #[test]
    fn keeps_empty_element_that_carries_an_id() {
        let mut dom = parse_html("<div><span id=\"anchor\"></span></div>");
        prune(&mut dom, &Profile::balanced());
        assert!(render_tags(&dom).contains(&"span".to_string()));
    }

    #[test]
    fn replaces_svg_with_placeholder() {
        let mut dom = parse_html("<div><svg><path d=\"M0 0\"/></svg></div>");
        prune(&mut dom, &Profile::balanced());
        let tags = render_tags(&dom);
        assert!(tags.contains(&"svg".to_string()), "got {tags:?}");
        assert!(!tags.contains(&"path".to_string()));
    }

    #[test]
    fn normalizes_whitespace() {
        let mut dom = parse_html("<p>  hello   world \n </p>");
        prune(&mut dom, &Profile::balanced());
        assert_eq!(all_text(&dom), "hello world");
    }

    #[test]
    fn preserves_whitespace_inside_pre() {
        let mut dom = parse_html("<pre>fn main() {\n    let x = 1;\n}</pre>");
        prune(&mut dom, &Profile::balanced());
        assert_eq!(all_text(&dom), "fn main() {\n    let x = 1;\n}");
    }

    #[test]
    fn preserves_whitespace_nested_below_pre() {
        // Highlighted code puts the text inside a `<code>` within the `<pre>`.
        let mut dom = parse_html("<pre><code>a\n    b\n</code></pre>");
        prune(&mut dom, &Profile::balanced());
        assert!(
            all_text(&dom).contains("a\n    b"),
            "got {:?}",
            all_text(&dom)
        );
    }

    #[test]
    fn preserves_column_alignment_in_preformatted_text() {
        // Standards documents and ASCII tables are alignment, and nothing else.
        let mut dom = parse_html("<pre>Name      Value\nalpha       1\n</pre>");
        prune(&mut dom, &Profile::balanced());
        assert!(
            all_text(&dom).contains("Name      Value"),
            "got {:?}",
            all_text(&dom)
        );
    }

    #[test]
    fn still_collapses_whitespace_outside_pre() {
        let mut dom = parse_html("<div><pre>a   b</pre><p>c   d</p></div>");
        prune(&mut dom, &Profile::balanced());
        let t = all_text(&dom);
        assert!(t.contains("a   b"), "pre lost its spacing: {t:?}");
        assert!(t.contains("c d"), "prose was not collapsed: {t:?}");
    }

    #[test]
    fn aggressive_drops_nav_and_footer() {
        let mut dom = parse_html(
            "<body><nav><a href=\"/\">h</a></nav><main><p>x</p></main><footer>f</footer></body>",
        );
        prune(&mut dom, &Profile::aggressive());
        let tags = render_tags(&dom);
        assert!(!tags.contains(&"nav".to_string()));
        assert!(!tags.contains(&"footer".to_string()));
        assert!(tags.contains(&"main".to_string()));
    }

    #[test]
    fn lossless_profile_changes_nothing_structural() {
        let mut dom = parse_html("<div><span></span><script>x</script></div>");
        let before = dom.nodes().count();
        prune(&mut dom, &Profile::lossless());
        assert_eq!(dom.nodes().count(), before);
    }

    #[test]
    fn reduces_head_to_title_and_description() {
        let mut dom = parse_html(
            "<html><head><title>T</title><meta name=\"description\" content=\"D\"><meta name=\"viewport\" content=\"w\"><link rel=\"stylesheet\" href=\"a.css\"></head><body><p>x</p></body></html>",
        );
        prune(&mut dom, &Profile::balanced());
        let tags = render_tags(&dom);
        assert!(tags.contains(&"title".to_string()), "got {tags:?}");
        assert!(!tags.contains(&"link".to_string()), "got {tags:?}");
        assert_eq!(
            tags.iter().filter(|t| *t == "meta").count(),
            1,
            "got {tags:?}"
        );
    }
}
