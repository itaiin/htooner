//! HTML parsing with source-line capture.
//!
//! `html5ever` does not hand out source positions through `RcDom`, but the
//! `TreeSink` trait has a `set_current_line` callback. We wrap `RcDom` in a
//! delegating sink that records the current line each time an element is
//! created, then lower the resulting `RcDom` into our own arena IR.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, ExpandedName, QualName, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

use crate::dom::{Dom, NodeId, NodeKind};

/// Identity for an `RcDom` handle. `Rc::as_ptr` is stable for the lifetime of
/// the parse, and the whole `RcDom` outlives the line map, so pointers cannot
/// be recycled underneath us.
fn handle_key(h: &Handle) -> usize {
    Rc::as_ptr(h) as usize
}

/// Delegates every `TreeSink` method to an inner `RcDom`, intercepting only the
/// two that let us associate elements with source lines.
struct LineSink {
    inner: RcDom,
    current_line: Cell<u64>,
    lines: RefCell<HashMap<usize, u32>>,
}

impl LineSink {
    fn new() -> Self {
        LineSink {
            inner: RcDom::default(),
            current_line: Cell::new(1),
            lines: RefCell::new(HashMap::new()),
        }
    }
}

impl TreeSink for LineSink {
    type Handle = Handle;
    type Output = (RcDom, HashMap<usize, u32>);
    type ElemName<'a>
        = ExpandedName<'a>
    where
        Self: 'a;

    fn finish(self) -> Self::Output {
        (self.inner, self.lines.into_inner())
    }

    fn set_current_line(&self, line_number: u64) {
        self.current_line.set(line_number);
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        let h = self.inner.create_element(name, attrs, flags);
        self.lines
            .borrow_mut()
            .insert(handle_key(&h), self.current_line.get() as u32);
        h
    }

    fn parse_error(&self, msg: Cow<'static, str>) {
        self.inner.parse_error(msg)
    }

    fn get_document(&self) -> Handle {
        self.inner.get_document()
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        self.inner.create_comment(text)
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Handle {
        self.inner.create_pi(target, data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.inner.append(parent, child)
    }

    fn append_before_sibling(&self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        self.inner.append_before_sibling(sibling, new_node)
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        self.inner
            .append_based_on_parent_node(element, prev_element, child)
    }

    fn append_doctype_to_document(&self, n: StrTendril, p: StrTendril, s: StrTendril) {
        self.inner.append_doctype_to_document(n, p, s)
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        self.inner.add_attrs_if_missing(target, attrs)
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.inner.remove_from_parent(target)
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        self.inner.reparent_children(node, new_parent)
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        self.inner.get_template_contents(target)
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        self.inner.same_node(x, y)
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        self.inner.elem_name(target)
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.inner.set_quirks_mode(mode)
    }
}

pub fn parse_html(html: &str) -> Dom {
    let parsed = parse_document(LineSink::new(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes());

    // `read_from` over an in-memory slice cannot fail, but the signature is
    // fallible; an empty document is the honest fallback rather than a panic.
    let (rcdom, lines) = match parsed {
        Ok(v) => v,
        Err(_) => return Dom::new(),
    };

    let mut dom = Dom::new();
    let root = dom.root();
    lower_children(&rcdom.document, &lines, &mut dom, root);
    dom
}

fn lower_children(h: &Handle, lines: &HashMap<usize, u32>, dom: &mut Dom, parent: NodeId) {
    for child in h.children.borrow().iter() {
        lower(child, lines, dom, parent);
    }
}

fn lower(h: &Handle, lines: &HashMap<usize, u32>, dom: &mut Dom, parent: NodeId) {
    let parent_line = dom.node(parent).line;
    match &h.data {
        NodeData::Element { name, attrs, .. } => {
            let line = lines.get(&handle_key(h)).copied().unwrap_or(parent_line);
            let mut id = None;
            let mut classes = Vec::new();
            let mut kept = Vec::new();
            for a in attrs.borrow().iter() {
                let key = a.name.local.to_string();
                let val = a.value.to_string();
                match key.as_str() {
                    "id" => id = Some(val),
                    "class" => {
                        classes = val.split_whitespace().map(str::to_string).collect();
                    }
                    _ => kept.push((key, val)),
                }
            }
            let node = dom.push(
                NodeKind::Element {
                    tag: name.local.to_string(),
                    id,
                    classes,
                    attrs: kept,
                },
                line,
                Some(parent),
            );
            lower_children(h, lines, dom, node);
        }
        NodeData::Text { contents } => {
            let t = contents.borrow().to_string();
            if !t.is_empty() {
                dom.push(NodeKind::Text(t), parent_line, Some(parent));
            }
        }
        // Comments, doctypes, and processing instructions carry nothing an
        // agent needs; drop them at the boundary rather than in `prune`.
        _ => lower_children(h, lines, dom, parent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags_with_lines(dom: &Dom) -> Vec<(String, u32)> {
        dom.nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Element { tag, .. } => Some((tag.clone(), n.line)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn records_source_line_for_each_element() {
        let html =
            "<html>\n<body>\n<div id=\"a\">\n<p>one</p>\n\n<p>two</p>\n</div>\n</body>\n</html>\n";
        let dom = parse_html(html);
        let tags = tags_with_lines(&dom);
        assert!(tags.contains(&("div".to_string(), 3)), "got {tags:?}");
        assert!(tags.contains(&("p".to_string(), 4)), "got {tags:?}");
        assert!(tags.contains(&("p".to_string(), 6)), "got {tags:?}");
    }

    #[test]
    fn splits_id_and_classes_out_of_attrs() {
        let dom = parse_html("<div id=\"main\" class=\"a b\" data-x=\"1\"></div>");
        let mut found = false;
        for n in dom.nodes() {
            if let NodeKind::Element {
                tag,
                id,
                classes,
                attrs,
            } = &n.kind
                && tag == "div"
            {
                found = true;
                assert_eq!(id.as_deref(), Some("main"));
                assert_eq!(classes, &["a".to_string(), "b".to_string()]);
                assert_eq!(attrs, &[("data-x".to_string(), "1".to_string())]);
            }
        }
        assert!(found, "no div parsed");
    }

    #[test]
    fn keeps_text_nodes() {
        let dom = parse_html("<p>hello</p>");
        let texts: Vec<_> = dom
            .nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["hello".to_string()]);
    }

    #[test]
    fn decodes_character_entities() {
        let dom = parse_html("<p>a &amp; b &lt; c &quot;d&quot; &#39;e&#39;</p>");
        let t: String = dom
            .nodes()
            .filter_map(|n| n.text().map(str::to_string))
            .collect();
        assert_eq!(t, "a & b < c \"d\" 'e'");
    }

    #[test]
    fn synthesises_tbody_like_a_browser() {
        // html5ever inserts the implied <tbody>; slot paths depend on it.
        let dom = parse_html("<table><tr><td>x</td></tr></table>");
        let tags = tags_with_lines(&dom);
        assert!(
            tags.iter().any(|(t, _)| t == "tbody"),
            "expected an implied tbody, got {tags:?}"
        );
    }

    #[test]
    fn drops_comments_and_doctype() {
        let dom = parse_html("<!doctype html><!-- note --><p>x</p>");
        let t: String = dom
            .nodes()
            .filter_map(|n| n.text().map(str::to_string))
            .collect();
        assert_eq!(t, "x");
    }

    #[test]
    fn keeps_raw_text_of_script_and_style_verbatim() {
        let dom = parse_html("<style>a > b { content: \"<\" }</style>");
        let t: String = dom
            .nodes()
            .filter_map(|n| n.text().map(str::to_string))
            .collect();
        assert!(t.contains("a > b"), "got {t:?}");
    }

    #[test]
    fn empty_input_yields_a_document_frame() {
        let dom = parse_html("");
        assert_eq!(dom.node(dom.root()).parent, None);
        assert!(!dom.reachable_ids().is_empty());
    }

    #[test]
    fn attributes_are_lowercased_and_deduplicated_by_the_parser() {
        let dom = parse_html("<div CLASS=\"a\" DATA-X=\"1\"></div>");
        for n in dom.nodes() {
            if let NodeKind::Element {
                tag,
                classes,
                attrs,
                ..
            } = &n.kind
                && tag == "div"
            {
                assert_eq!(classes, &["a".to_string()]);
                assert_eq!(attrs, &[("data-x".to_string(), "1".to_string())]);
            }
        }
    }

    #[test]
    fn recovers_from_malformed_html() {
        let dom = parse_html("<div><p>unclosed<div>nested");
        assert!(dom.nodes().count() > 1);
    }
}
