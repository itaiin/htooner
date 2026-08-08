//! Flat arena IR that every pass operates on.
//!
//! Nodes live in a `Vec` and refer to each other by index. Passes restructure
//! the tree by rewriting child lists rather than moving nodes, so indices stay
//! stable for the lifetime of a `Dom`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub usize);

/// A tabular block: a run of sibling elements that shared a subtree shape and
/// collapsed into rows. Produced by the `tabularize` pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableGroup {
    pub row_tag: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Element {
        /// Tag, or a merged selector chain like `div.wrap>div.inner>p` after
        /// the collapse pass.
        tag: String,
        id: Option<String>,
        classes: Vec<String>,
        attrs: Vec<(String, String)>,
    },
    Text(String),
    Table(TableGroup),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub line: u32,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

impl Node {
    pub fn tag(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Element { tag, .. } => Some(tag.as_str()),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Text(t) => Some(t.as_str()),
            _ => None,
        }
    }

    pub fn is_element(&self) -> bool {
        matches!(self.kind, NodeKind::Element { .. })
    }
}

#[derive(Debug, Clone)]
pub struct Dom {
    nodes: Vec<Node>,
    root: NodeId,
}

impl Default for Dom {
    fn default() -> Self {
        Self::new()
    }
}

impl Dom {
    pub fn new() -> Self {
        let root = Node {
            kind: NodeKind::Document,
            line: 0,
            parent: None,
            children: Vec::new(),
        };
        Dom {
            nodes: vec![root],
            root: NodeId(0),
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn push(&mut self, kind: NodeKind, line: u32, parent: Option<NodeId>) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(Node {
            kind,
            line,
            parent,
            children: Vec::new(),
        });
        if let Some(p) = parent {
            self.nodes[p.0].children.push(id);
        }
        id
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0]
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id.0].children
    }

    /// Iterates every node in the arena, including ones detached from the tree.
    /// Passes that need only live nodes should walk from `root()` instead.
    pub fn all_nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter()
    }

    /// Iterates the nodes currently reachable from the root, in document order.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.reachable_ids()
            .into_iter()
            .map(move |id| self.node(id))
    }

    /// Reachable node ids in document order, root first.
    pub fn reachable_ids(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            out.push(id);
            for &c in self.nodes[id.0].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    pub fn set_children(&mut self, id: NodeId, children: Vec<NodeId>) {
        for &c in &children {
            self.nodes[c.0].parent = Some(id);
        }
        self.nodes[id.0].children = children;
    }

    /// Canonical, indented rendering used to compare two DOMs for equivalence
    /// without depending on insignificant whitespace or attribute ordering.
    pub fn debug_tree(&self) -> String {
        let mut out = String::new();
        for &c in self.children(self.root) {
            self.debug_node(c, 0, &mut out);
        }
        out
    }

    fn debug_node(&self, id: NodeId, depth: usize, out: &mut String) {
        let n = self.node(id);
        let pad = "  ".repeat(depth);
        match &n.kind {
            NodeKind::Element {
                tag,
                id: eid,
                classes,
                attrs,
            } => {
                out.push_str(&pad);
                out.push_str(tag);
                if let Some(i) = eid {
                    out.push('#');
                    out.push_str(i);
                }
                let mut cs = classes.clone();
                cs.sort();
                for c in cs {
                    out.push('.');
                    out.push_str(&c);
                }
                let mut ats = attrs.clone();
                ats.sort();
                if !ats.is_empty() {
                    out.push('[');
                    let parts: Vec<String> = ats.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    out.push_str(&parts.join(","));
                    out.push(']');
                }
                out.push('\n');
            }
            NodeKind::Text(t) => {
                let t = t.trim();
                if !t.is_empty() {
                    out.push_str(&pad);
                    out.push_str("#text ");
                    out.push_str(t);
                    out.push('\n');
                }
            }
            NodeKind::Table(tg) => {
                out.push_str(&pad);
                out.push_str(&format!("#table {} {:?}\n", tg.row_tag, tg.columns));
            }
            NodeKind::Document => {}
        }
        for &c in self.children(id) {
            self.debug_node(c, depth + 1, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(tag: &str) -> NodeKind {
        NodeKind::Element {
            tag: tag.to_string(),
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
        }
    }

    #[test]
    fn push_links_child_to_parent_both_ways() {
        let mut dom = Dom::new();
        let root = dom.root();
        let a = dom.push(el("div"), 1, Some(root));
        assert_eq!(dom.children(root), &[a]);
        assert_eq!(dom.node(a).parent, Some(root));
        assert_eq!(dom.node(a).line, 1);
    }

    #[test]
    fn reachable_ids_are_in_document_order() {
        let mut dom = Dom::new();
        let root = dom.root();
        let a = dom.push(el("a"), 1, Some(root));
        let b = dom.push(el("b"), 2, Some(a));
        let c = dom.push(el("c"), 3, Some(root));
        assert_eq!(dom.reachable_ids(), vec![root, a, b, c]);
    }

    #[test]
    fn set_children_reparents_and_detaches() {
        let mut dom = Dom::new();
        let root = dom.root();
        let a = dom.push(el("a"), 1, Some(root));
        let b = dom.push(el("b"), 2, Some(root));
        dom.set_children(root, vec![b]);
        assert_eq!(dom.children(root), &[b]);
        // `a` is unreachable but still in the arena, so ids stay stable.
        assert!(!dom.reachable_ids().contains(&a));
        assert!(dom.all_nodes().count() > dom.reachable_ids().len());
    }

    #[test]
    fn node_accessors_discriminate_kinds() {
        let mut dom = Dom::new();
        let root = dom.root();
        let e = dom.push(el("p"), 1, Some(root));
        let t = dom.push(NodeKind::Text("hi".into()), 1, Some(e));
        assert_eq!(dom.node(e).tag(), Some("p"));
        assert_eq!(dom.node(e).text(), None);
        assert!(dom.node(e).is_element());
        assert_eq!(dom.node(t).text(), Some("hi"));
        assert_eq!(dom.node(t).tag(), None);
        assert!(!dom.node(t).is_element());
    }

    #[test]
    fn debug_tree_sorts_classes_and_attributes() {
        let mut dom = Dom::new();
        let root = dom.root();
        dom.push(
            NodeKind::Element {
                tag: "div".into(),
                id: Some("m".into()),
                classes: vec!["z".into(), "a".into()],
                attrs: vec![("z".into(), "1".into()), ("a".into(), "2".into())],
            },
            1,
            Some(root),
        );
        assert_eq!(dom.debug_tree(), "div#m.a.z[a=2,z=1]\n");
    }

    #[test]
    fn debug_tree_ignores_whitespace_only_text() {
        let mut dom = Dom::new();
        let root = dom.root();
        let p = dom.push(el("p"), 1, Some(root));
        dom.push(NodeKind::Text("   ".into()), 1, Some(p));
        assert_eq!(dom.debug_tree(), "p\n");
    }

    #[test]
    fn equivalent_documents_share_a_debug_tree() {
        // The comparison used for lossless round-trips must ignore attribute
        // order and insignificant whitespace.
        let a = crate::parse::parse_html("<div class=\"b a\" id=\"x\"><p>hi</p></div>");
        let b = crate::parse::parse_html("<div id=\"x\" class=\"a b\">\n  <p>hi</p>\n</div>");
        assert_eq!(a.debug_tree(), b.debug_tree());
    }
}
