//! Two structural reductions that account for most of the savings on modern
//! markup: merging single-child wrapper chains into one selector, and
//! rendering inline-only subtrees as markdown text.

use crate::dom::{Dom, NodeId, NodeKind};
use crate::profile::Profile;
use crate::tags;

/// Structural elements that never merge into a wrapper chain, so that the
/// emitter can recognise and skip the document frame.
const FRAME: &[&str] = &["html", "head", "body"];

/// Renders inline-only prose subtrees as markdown.
///
/// Runs *before* tabularization so that a row's prose is already one text slot
/// rather than a scatter of formatting elements.
pub fn inline_markdown(dom: &mut Dom, profile: &Profile) {
    if profile.lossless || !profile.inline_markdown {
        return;
    }
    let root = dom.root();
    inline_to_markdown(dom, root);
}

/// Merges single-child wrapper chains into one selector.
///
/// Runs *after* tabularization, and the order is load-bearing. Merging depends
/// on a node having exactly one child, so a record carrying an optional second
/// field collapses differently from one without it — `li>a` versus `li` — and
/// the two stop looking like the same kind of record at all. Tabularizing
/// first lets those rows match on their real structure; the wrappers that
/// survive are outside any table and still collapse here.
pub fn merge_wrapper_chains(dom: &mut Dom, profile: &Profile) {
    if profile.lossless || !profile.collapse_wrappers {
        return;
    }
    let root = dom.root();
    let kids: Vec<NodeId> = dom.children(root).to_vec();
    let merged: Vec<NodeId> = kids.into_iter().map(|k| merge_wrappers(dom, k)).collect();
    dom.set_children(root, merged);
}

/// Both collapse phases back to back, without the tabularization step that
/// normally sits between them.
pub fn collapse(dom: &mut Dom, profile: &Profile) {
    inline_markdown(dom, profile);
    merge_wrapper_chains(dom, profile);
}

// ---------------------------------------------------------------- markdown

fn inline_to_markdown(dom: &mut Dom, id: NodeId) {
    // A preformatted block is flattened whatever it contains. Syntax
    // highlighters wrap every single token in its own `<span class=number>`,
    // and without this each token becomes its own output line: one `Vec` doc
    // page emitted 3,600 lines of them. The highlighting is presentational,
    // the code text is the content, and links inside survive as markdown.
    let pre = is_preformatted_block(dom, id);
    if pre || is_prose(dom, id) {
        let rendered = render_markdown(dom, id, pre);
        let line = dom.node(id).line;
        dom.set_children(id, Vec::new());
        if !rendered.is_empty() {
            dom.push(NodeKind::Text(rendered), line, Some(id));
        }
        return;
    }
    for k in dom.children(id).to_vec() {
        inline_to_markdown(dom, k);
    }
}

fn is_preformatted_block(dom: &Dom, id: NodeId) -> bool {
    let n = dom.node(id);
    let Some(tag) = n.tag() else { return false };
    // Only worth flattening when there is markup to flatten; a `<pre>` already
    // holding one text node is left alone.
    tags::is_preformatted(tag) && n.children.iter().any(|&c| dom.node(c).is_element())
}

/// True for a block element holding running prose: it has bare text of its
/// own, and every element inside it is inline formatting.
///
/// The bare-text requirement is what separates prose from structured content.
/// `<li><a>Widget</a><span>9.99</span></li>` is also inline-only, but it is a
/// data row whose slots `tabularize` needs — flattening it to markdown would
/// destroy the href and the price as separate fields.
fn is_prose(dom: &Dom, id: NodeId) -> bool {
    let n = dom.node(id);
    let NodeKind::Element { tag, .. } = &n.kind else {
        return false;
    };
    if tags::is_inline(tag) {
        return false;
    }
    let has_bare_text = n
        .children
        .iter()
        .any(|&c| matches!(&dom.node(c).kind, NodeKind::Text(t) if !t.trim().is_empty()));
    if !has_bare_text {
        return false;
    }
    n.children.iter().all(|&c| all_inline(dom, c))
}

fn all_inline(dom: &Dom, id: NodeId) -> bool {
    match &dom.node(id).kind {
        NodeKind::Text(_) => true,
        NodeKind::Element { tag, .. } => {
            tags::is_inline(tag) && dom.children(id).iter().all(|&c| all_inline(dom, c))
        }
        _ => false,
    }
}

/// `in_pre` suppresses the code-span backticks: the text is already inside
/// a preformatted block, so marking it up again only adds noise.
fn render_markdown(dom: &Dom, id: NodeId, in_pre: bool) -> String {
    let mut out = String::new();
    for &c in dom.children(id) {
        match &dom.node(c).kind {
            NodeKind::Text(t) => out.push_str(t),
            NodeKind::Element { tag, attrs, .. } => {
                let inner = render_markdown(dom, c, in_pre);
                match tag.as_str() {
                    "strong" | "b" => {
                        out.push_str("**");
                        out.push_str(&inner);
                        out.push_str("**");
                    }
                    "em" | "i" => {
                        out.push('*');
                        out.push_str(&inner);
                        out.push('*');
                    }
                    "code" | "samp" | "kbd" if !in_pre => {
                        out.push('`');
                        out.push_str(&inner);
                        out.push('`');
                    }
                    "a" => {
                        let href = attrs.iter().find(|(k, _)| k == "href").map(|(_, v)| v);
                        match href {
                            Some(h) => out.push_str(&format!("[{inner}]({h})")),
                            None => out.push_str(&inner),
                        }
                    }
                    "br" => out.push(' '),
                    _ => out.push_str(&inner),
                }
            }
            _ => {}
        }
    }
    out
}

// ------------------------------------------------------------ wrapper chain

/// Collapses this subtree bottom-up, returning the id that should take this
/// node's place in its parent's child list.
fn merge_wrappers(dom: &mut Dom, id: NodeId) -> NodeId {
    let kids: Vec<NodeId> = dom.children(id).to_vec();
    let merged: Vec<NodeId> = kids.into_iter().map(|k| merge_wrappers(dom, k)).collect();
    dom.set_children(id, merged);

    if !mergeable(dom, id) {
        return id;
    }
    let child = dom.children(id)[0];
    let chain = format!("{}>{}", selector_of(dom, id), selector_of(dom, child));
    let line = dom.node(id).line;
    if let NodeKind::Element {
        tag,
        id: cid,
        classes,
        ..
    } = &mut dom.node_mut(child).kind
    {
        // The selector chain already carries them; keeping them would emit
        // the id and classes twice.
        *tag = chain;
        *cid = None;
        classes.clear();
    }
    dom.node_mut(child).line = line;
    child
}

fn mergeable(dom: &Dom, id: NodeId) -> bool {
    let n = dom.node(id);
    let NodeKind::Element { tag, attrs, .. } = &n.kind else {
        return false;
    };
    if FRAME.contains(&tag.as_str()) {
        return false;
    }
    // Merging discards the wrapper's own attributes, so only wrappers that
    // carry none (beyond id/class, which go into the selector) may merge.
    if !attrs.is_empty() {
        return false;
    }
    if n.children.len() != 1 {
        return false;
    }
    dom.node(n.children[0]).is_element()
}

/// Renders an element's selector: `tag#id.class1.class2`.
pub fn selector_of(dom: &Dom, id: NodeId) -> String {
    match &dom.node(id).kind {
        NodeKind::Element {
            tag,
            id: eid,
            classes,
            ..
        } => {
            let mut s = tag.clone();
            if let Some(i) = eid {
                s.push('#');
                s.push_str(i);
            }
            for c in classes {
                s.push('.');
                s.push_str(c);
            }
            s
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_html;

    fn sels(dom: &Dom) -> Vec<String> {
        dom.reachable_ids()
            .into_iter()
            .filter(|&id| dom.node(id).is_element())
            .map(|id| selector_of(dom, id))
            .collect()
    }

    fn text_of(dom: &Dom) -> String {
        dom.nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    fn prep(html: &str) -> Dom {
        let mut dom = parse_html(html);
        crate::prune::prune(&mut dom, &Profile::balanced());
        dom
    }

    #[test]
    fn merges_single_child_wrapper_chain() {
        let mut dom = prep("<div class=\"wrap\"><div class=\"inner\"><p>hi</p></div></div>");
        collapse(&mut dom, &Profile::balanced());
        let s = sels(&dom);
        assert!(s.iter().any(|x| x == "div.wrap>div.inner>p"), "got {s:?}");
    }

    #[test]
    fn preserves_id_in_merged_selector() {
        let mut dom = prep("<div id=\"main\"><p>hi</p></div>");
        collapse(&mut dom, &Profile::balanced());
        let s = sels(&dom);
        assert!(s.iter().any(|x| x == "div#main>p"), "got {s:?}");
    }

    #[test]
    fn does_not_merge_when_parent_has_multiple_children() {
        let mut dom = prep("<div class=\"wrap\"><p>a</p><p>b</p></div>");
        collapse(&mut dom, &Profile::balanced());
        let s = sels(&dom);
        assert!(s.iter().any(|x| x == "div.wrap"), "got {s:?}");
    }

    #[test]
    fn renders_inline_formatting_as_markdown() {
        let mut dom = prep("<p>Revenue grew <strong>12%</strong> yoy</p>");
        collapse(&mut dom, &Profile::balanced());
        assert_eq!(text_of(&dom), "Revenue grew **12%** yoy");
        assert!(!sels(&dom).contains(&"strong".to_string()));
    }

    #[test]
    fn renders_links_as_markdown() {
        let mut dom = prep("<p>see <a href=\"/docs\">the docs</a> now</p>");
        collapse(&mut dom, &Profile::balanced());
        assert_eq!(text_of(&dom), "see [the docs](/docs) now");
    }

    #[test]
    fn renders_code_spans() {
        let mut dom = prep("<p>run <code>cargo test</code></p>");
        collapse(&mut dom, &Profile::balanced());
        assert_eq!(text_of(&dom), "run `cargo test`");
    }

    #[test]
    fn leaves_block_children_alone() {
        let mut dom = prep("<div><p>a</p><div><p>b</p></div></div>");
        collapse(&mut dom, &Profile::balanced());
        assert!(text_of(&dom).contains('a'));
        assert!(text_of(&dom).contains('b'));
    }

    #[test]
    fn conservative_profile_does_not_collapse() {
        let mut dom = prep("<div class=\"wrap\"><div class=\"inner\"><p>hi</p></div></div>");
        collapse(&mut dom, &Profile::conservative());
        let s = sels(&dom);
        assert!(s.iter().any(|x| x == "div.wrap"), "got {s:?}");
    }

    #[test]
    fn flattens_syntax_highlighted_code_into_one_text_node() {
        // Highlighters wrap every token in its own span. Left alone, each one
        // becomes an output line: a single `Vec` doc page produced over 3,600.
        let mut dom = prep(
            "<pre><code><span class=\"kw\">let</span> <span class=\"ident\">x</span> \
             <span class=\"op\">=</span> <span class=\"number\">1</span>;</code></pre>",
        );
        collapse(&mut dom, &Profile::balanced());
        assert!(
            !sels(&dom).iter().any(|s| s.starts_with("span")),
            "highlighting spans survived: {:?}",
            sels(&dom)
        );
        assert_eq!(text_of(&dom), "let x = 1;");
    }

    #[test]
    fn flattening_a_pre_keeps_its_whitespace_and_links() {
        let mut dom = prep("<pre>fn main() {\n    <a href=\"/std/vec\">Vec</a>::new()\n}</pre>");
        collapse(&mut dom, &Profile::balanced());
        let t = text_of(&dom);
        assert!(t.contains("\n    "), "indentation lost: {t:?}");
        assert!(t.contains("[Vec](/std/vec)"), "link lost: {t:?}");
    }

    #[test]
    fn a_pre_holding_only_text_is_left_alone() {
        let mut dom = prep("<pre>plain\n  text</pre>");
        collapse(&mut dom, &Profile::balanced());
        assert_eq!(text_of(&dom), "plain\n  text");
    }

    #[test]
    fn does_not_swallow_a_standalone_link_element() {
        // A bare `<a>` in a nav is a row candidate for tabularize; turning it
        // into markdown text here would destroy the href slot.
        let mut dom = prep("<nav><a href=\"/\">Home</a><a href=\"/d\">Docs</a></nav>");
        collapse(&mut dom, &Profile::balanced());
        let s = sels(&dom);
        assert_eq!(
            s.iter().filter(|x| x.ends_with('a')).count(),
            2,
            "got {s:?}"
        );
    }
}
