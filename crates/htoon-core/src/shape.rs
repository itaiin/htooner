//! Subtree shape signatures.
//!
//! Two sibling elements have the same shape when their subtrees agree on
//! structure — tag path, nesting depth, which nodes carry text, which
//! attributes are present — while disagreeing freely on *values*. Those
//! disagreeing values are the slots that become table columns.
//!
//! Real pages rarely repeat a shape exactly: most product cards carry a badge,
//! some do not; most rows have a comment count, the new ones have none. So
//! shapes are also compared *tolerantly*, by how much of their slot set they
//! share, and a run of near-identical siblings tabularizes against the union of
//! their slots with absent cells left empty.

use std::collections::{BTreeSet, HashMap};

use crate::collapse::selector_of;
use crate::dom::{Dom, NodeId, NodeKind};

/// Where a variable value lives inside a row subtree.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SlotKind {
    Text,
    Attr(String),
    /// The element's `id`, which parsing splits out of the attribute list.
    Id,
}

/// One step down the tree, identified by *what* the node is rather than where
/// it sits.
///
/// A child index would be simpler, but it breaks precisely where tolerance is
/// needed: drop one optional `<span>` and every later index shifts, so values
/// would slide into the wrong columns.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Step {
    /// Structural selector of the node — `span.price`, or `#t` for text.
    pub sel: String,
    /// Occurrence among same-selector siblings, so `<span>a</span><span>b</span>`
    /// stays two distinct slots.
    pub nth: usize,
}

/// A tag with any `#id` stripped from every segment of a collapsed chain.
///
/// Ids are values, not structure: an id is unique by definition, so leaving it
/// in the signature makes every repeated record look different and defeats
/// tabularization entirely. Real pages hit this constantly — Hacker News gives
/// each story row an id derived from its item number.
pub fn structural_tag(tag: &str) -> String {
    tag.split('>')
        .map(|seg| match seg.find('#') {
            // Classes may follow the id, so keep everything after them.
            Some(h) => {
                let rest = &seg[h + 1..];
                let tail = rest.find('.').map(|d| &rest[d..]).unwrap_or("");
                format!("{}{}", &seg[..h], tail)
            }
            None => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join(">")
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Slot {
    /// Column name before duplicate resolution.
    pub base: String,
    /// Column name, unique within its shape.
    pub name: String,
    pub kind: SlotKind,
    /// Structural path from the row element down to the node holding the value.
    pub key: Vec<Step>,
}

impl Slot {
    /// Stable identity, independent of naming. Two slots in different rows are
    /// the same field exactly when their identities match.
    pub fn identity(&self) -> String {
        let path: Vec<String> = self
            .key
            .iter()
            .map(|s| format!("{}[{}]", s.sel, s.nth))
            .collect();
        format!("{}|{:?}", path.join("/"), self.kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    /// Exact structural fingerprint. Equal fingerprints mean interchangeable
    /// rows; unequal ones may still be compatible.
    pub sig: String,
    /// Tag name of the row element, without classes or id.
    pub row_tag: String,
    pub slots: Vec<Slot>,
    /// Slot identities, precomputed because similarity is compared repeatedly.
    pub ids: BTreeSet<String>,
}

impl Shape {
    /// How completely the smaller slot set is contained in the larger, in
    /// `0.0..=1.0`.
    ///
    /// Containment rather than Jaccard, because that is what optional fields
    /// actually look like: a card missing its badge and rating is a *subset*
    /// of a fully-populated one, not a half-match for it. Jaccard would score
    /// a 3-slot row against a 7-slot row at 0.43 and split the run, which is
    /// exactly the case this exists to handle.
    pub fn similarity(&self, other: &Shape) -> f64 {
        if self.ids.is_empty() && other.ids.is_empty() {
            return 1.0;
        }
        let smaller = self.ids.len().min(other.ids.len());
        if smaller == 0 {
            return 0.0;
        }
        let shared = self.ids.intersection(&other.ids).count();
        shared as f64 / smaller as f64
    }

    /// Whether two siblings represent the same kind of record.
    ///
    /// The row tag must agree — a `<li>` and a `<form>` are not two takes on
    /// one record however much their contents overlap — and enough of the slot
    /// set must be shared that the difference reads as optional fields rather
    /// than a different structure.
    pub fn compatible(&self, other: &Shape, min_similarity: f64) -> bool {
        if self.sig == other.sig {
            return true;
        }
        if self.row_tag != other.row_tag {
            return false;
        }
        self.similarity(other) >= min_similarity
    }
}

/// Merges a run of compatible shapes into one covering every slot any member
/// has, in order of first appearance.
pub fn union_shape(members: &[Shape]) -> Shape {
    let mut slots: Vec<Slot> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for m in members {
        for slot in &m.slots {
            if seen.insert(slot.identity()) {
                slots.push(slot.clone());
            }
        }
    }
    let names = dedup_names(slots.iter().map(|s| s.base.clone()).collect());
    for (slot, name) in slots.iter_mut().zip(names) {
        slot.name = name;
    }
    let ids = slots.iter().map(Slot::identity).collect();
    Shape {
        sig: members.first().map(|m| m.sig.clone()).unwrap_or_default(),
        row_tag: members
            .first()
            .map(|m| m.row_tag.clone())
            .unwrap_or_default(),
        slots,
        ids,
    }
}

pub fn shape_of(dom: &Dom, id: NodeId) -> Option<Shape> {
    let n = dom.node(id);
    if !n.is_element() {
        return None;
    }
    let mut sig = String::new();
    let mut raw: Vec<(String, SlotKind, Vec<Step>)> = Vec::new();
    walk(dom, id, &mut Vec::new(), 0, &mut sig, &mut raw, true);
    let slots = name_slots(raw);
    let ids = slots.iter().map(Slot::identity).collect();
    let row_tag = bare_tag(&structural_tag(n.tag().unwrap_or_default()));
    Some(Shape {
        sig,
        row_tag,
        slots,
        ids,
    })
}

/// Tag name alone, dropping classes and any collapsed chain below it.
fn bare_tag(sel: &str) -> String {
    sel.split('>')
        .next()
        .unwrap_or(sel)
        .split(['.', '#'])
        .next()
        .unwrap_or(sel)
        .to_string()
}

/// Structural selector of a node, used as the identity of one path step.
pub fn node_sel(dom: &Dom, id: NodeId) -> String {
    match &dom.node(id).kind {
        NodeKind::Text(_) => "#t".to_string(),
        NodeKind::Element { .. } => structural_tag(&selector_of(dom, id)),
        NodeKind::Table(_) => "#tbl".to_string(),
        NodeKind::Document => "#doc".to_string(),
    }
}

fn walk(
    dom: &Dom,
    id: NodeId,
    path: &mut Vec<Step>,
    depth: usize,
    sig: &mut String,
    slots: &mut Vec<(String, SlotKind, Vec<Step>)>,
    is_row: bool,
) {
    let n = dom.node(id);
    match &n.kind {
        NodeKind::Element {
            tag,
            id: eid,
            classes,
            attrs,
        } => {
            let structural = structural_tag(tag);
            sig.push_str(&format!("({depth}:{structural}"));
            let _ = classes;
            // Whether an element carries an id is structural; which id it
            // carries is a value, and becomes a column.
            if eid.is_some() || tag.contains('#') {
                sig.push('#');
            }
            let mut keys: Vec<&String> = attrs.iter().map(|(k, _)| k).collect();
            keys.sort();
            for k in &keys {
                sig.push_str(&format!("@{k}"));
            }
            sig.push(')');

            // Children before own attributes, so an element's text column
            // precedes its attribute columns: `a.title` then `a@href`.
            let mut counts: HashMap<String, usize> = HashMap::new();
            for &c in n.children.iter() {
                let sel = node_sel(dom, c);
                let nth = counts.entry(sel.clone()).or_insert(0);
                path.push(Step { sel, nth: *nth });
                *nth += 1;
                walk(dom, c, path, depth + 1, sig, slots, false);
                path.pop();
            }

            // Attribute columns use the bare tag; the class hint belongs to
            // the text column, where it disambiguates siblings.
            let prefix = if is_row {
                String::new()
            } else {
                last_segment(&structural).to_string()
            };
            if eid.is_some() {
                slots.push((format!("{prefix}@id"), SlotKind::Id, path.clone()));
            }
            for k in keys {
                slots.push((
                    format!("{prefix}@{k}"),
                    SlotKind::Attr(k.clone()),
                    path.clone(),
                ));
            }
        }
        NodeKind::Text(_) => {
            sig.push_str(&format!("({depth}:#t)"));
            // A text slot is attributed to its owning element, so `<li>a</li>`
            // yields `_` and `<li><span>a</span></li>` yields `span`.
            let name = if path.len() <= 1 {
                "_".to_string()
            } else {
                owner_name(dom, id)
            };
            slots.push((name, SlotKind::Text, path.clone()));
        }
        _ => {}
    }
}

/// The final element of a merged wrapper chain. Column names built from a full
/// chain like `div.card__media>img.card__img` are far longer than the values
/// they label, which defeats the point; the innermost element is what actually
/// identifies the slot.
fn last_segment(tag: &str) -> &str {
    tag.rsplit('>').next().unwrap_or(tag)
}

fn owner_name(dom: &Dom, id: NodeId) -> String {
    let Some(p) = dom.node(id).parent else {
        return "_".to_string();
    };
    match &dom.node(p).kind {
        NodeKind::Element { tag, classes, .. } => {
            let structural = structural_tag(tag);
            let mut b = last_segment(&structural).to_string();
            // A merged chain already carries its classes inside the tag string.
            if !tag.contains('>')
                && let Some(c) = classes.first()
            {
                b.push('.');
                b.push_str(c);
            }
            b
        }
        _ => "_".to_string(),
    }
}

/// Resolves duplicate column names by appending an ordinal to later ones.
fn name_slots(raw: Vec<(String, SlotKind, Vec<Step>)>) -> Vec<Slot> {
    let bases: Vec<String> = raw.iter().map(|(n, _, _)| n.clone()).collect();
    let names = dedup_names(bases.clone());
    raw.into_iter()
        .zip(bases)
        .zip(names)
        .map(|(((_, kind, key), base), name)| Slot {
            base,
            name,
            kind,
            key,
        })
        .collect()
}

/// Appends an ordinal to repeat occurrences so column names stay unique.
/// Shared with compound rows, whose columns come from several shapes.
///
/// The generated name is registered alongside the originals, because a naive
/// counter collides: `a@href` renamed to `a@href2` would otherwise clash with
/// a genuine `a@href2` appearing later in the same row.
pub fn dedup_names(names: Vec<String>) -> Vec<String> {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        if used.insert(name.clone()) {
            out.push(name);
            continue;
        }
        let mut n = 2usize;
        loop {
            let candidate = format!("{name}{n}");
            if used.insert(candidate.clone()) {
                out.push(candidate);
                break;
            }
            n += 1;
        }
    }
    out
}

/// Reads the value occupying `slot` within the row rooted at `id`, or an empty
/// string when this row does not have that optional field.
pub fn slot_value(dom: &Dom, id: NodeId, slot: &Slot) -> String {
    let mut cur = id;
    for step in &slot.key {
        match find_step(dom, cur, step) {
            Some(next) => cur = next,
            None => return String::new(),
        }
    }
    match &slot.kind {
        SlotKind::Text => dom.node(cur).text().unwrap_or_default().to_string(),
        SlotKind::Id => match &dom.node(cur).kind {
            NodeKind::Element { id, .. } => id.clone().unwrap_or_default(),
            _ => String::new(),
        },
        SlotKind::Attr(k) => match &dom.node(cur).kind {
            NodeKind::Element { attrs, .. } => attrs
                .iter()
                .find(|(ak, _)| ak == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default(),
            _ => String::new(),
        },
    }
}

fn find_step(dom: &Dom, parent: NodeId, step: &Step) -> Option<NodeId> {
    let mut seen = 0usize;
    for &c in dom.children(parent) {
        if node_sel(dom, c) == step.sel {
            if seen == step.nth {
                return Some(c);
            }
            seen += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_html;
    use crate::profile::Profile;

    /// Mirrors the real pipeline up to (but not including) tabularization:
    /// wrapper merging runs after it, not before.
    fn prep(html: &str) -> Dom {
        let mut dom = parse_html(html);
        crate::prune::prune(&mut dom, &Profile::balanced());
        crate::collapse::inline_markdown(&mut dom, &Profile::balanced());
        dom
    }

    /// Children of the widest element in the tree — the row container in every
    /// fixture here.
    fn rows(dom: &Dom) -> Vec<NodeId> {
        let mut best = (0usize, dom.root());
        for id in dom.reachable_ids() {
            let n = dom.children(id).len();
            if n > best.0 {
                best = (n, id);
            }
        }
        dom.children(best.1).to_vec()
    }

    fn child_shapes(dom: &Dom) -> Vec<Shape> {
        rows(dom)
            .into_iter()
            .filter_map(|c| shape_of(dom, c))
            .collect()
    }

    fn slot_named<'a>(shape: &'a Shape, needle: &str) -> &'a Slot {
        shape
            .slots
            .iter()
            .find(|x| x.base.contains(needle))
            .unwrap_or_else(|| panic!("no slot matching {needle:?} in {:?}", shape.slots))
    }

    #[test]
    fn strips_ids_but_keeps_classes() {
        assert_eq!(structural_tag("a#up_12.link"), "a.link");
        assert_eq!(structural_tag("div#main>a#x.b"), "div>a.b");
        assert_eq!(structural_tag("span.price"), "span.price");
        assert_eq!(structural_tag("li"), "li");
    }

    #[test]
    fn identical_siblings_are_fully_similar() {
        let dom = prep("<ul><li><a href=\"/1\">x</a></li><li><a href=\"/2\">y</a></li></ul>");
        let s = child_shapes(&dom);
        assert_eq!(s[0].sig, s[1].sig);
        assert_eq!(s[0].similarity(&s[1]), 1.0);
        assert!(s[0].compatible(&s[1], 0.6));
    }

    #[test]
    fn one_optional_field_leaves_shapes_compatible() {
        let dom = prep(
            "<ul>\
             <li><a href=\"/1\">x</a><span class=\"badge\">New</span></li>\
             <li><a href=\"/2\">y</a></li></ul>",
        );
        let s = child_shapes(&dom);
        assert_ne!(s[0].sig, s[1].sig, "sigs must genuinely differ");
        assert!(
            s[0].similarity(&s[1]) >= 0.6,
            "similarity {}",
            s[0].similarity(&s[1])
        );
        assert!(s[0].compatible(&s[1], 0.6));
    }

    #[test]
    fn unrelated_siblings_are_not_compatible() {
        let dom = prep("<div><p>prose</p><form action=\"/go\"><input name=\"q\"></form></div>");
        let s = child_shapes(&dom);
        assert!(!s[0].compatible(&s[1], 0.6));
    }

    #[test]
    fn same_slots_under_a_different_row_tag_are_not_compatible() {
        let dom = prep("<div><li><a href=\"/1\">x</a></li><p><a href=\"/2\">y</a></p></div>");
        let s = child_shapes(&dom);
        assert_ne!(s[0].row_tag, s[1].row_tag);
        assert!(!s[0].compatible(&s[1], 0.0), "row tag must gate regardless");
    }

    #[test]
    fn slot_keys_survive_a_missing_earlier_sibling() {
        // The price is the second span in one row and the first in the other;
        // a child-index path would read the wrong node.
        let dom = prep(
            "<ul>\
             <li><span class=\"badge\">New</span><span class=\"price\">9.99</span></li>\
             <li><span class=\"price\">4.50</span></li></ul>",
        );
        let s = child_shapes(&dom);
        let price = slot_named(&s[0], "price");
        let kids = rows(&dom);
        assert_eq!(slot_value(&dom, kids[0], price), "9.99");
        assert_eq!(slot_value(&dom, kids[1], price), "4.50");
    }

    #[test]
    fn absent_optional_slot_reads_as_empty() {
        let dom = prep(
            "<ul>\
             <li><span class=\"price\">9.99</span><span class=\"badge\">New</span></li>\
             <li><span class=\"price\">4.50</span></li></ul>",
        );
        let s = child_shapes(&dom);
        let badge = slot_named(&s[0], "badge");
        let kids = rows(&dom);
        assert_eq!(slot_value(&dom, kids[0], badge), "New");
        assert_eq!(slot_value(&dom, kids[1], badge), "");
    }

    #[test]
    fn union_covers_every_members_slots_once() {
        let dom = prep(
            "<ul>\
             <li><span class=\"price\">9.99</span></li>\
             <li><span class=\"price\">4.50</span><span class=\"badge\">New</span></li>\
             <li><span class=\"price\">1.00</span></li></ul>",
        );
        let s = child_shapes(&dom);
        let u = union_shape(&s);
        assert_eq!(u.slots.len(), 2, "{:?}", u.slots);
        let ids: Vec<_> = u.slots.iter().map(|x| x.base.as_str()).collect();
        assert!(ids.iter().any(|n| n.contains("price")));
        assert!(ids.iter().any(|n| n.contains("badge")));
    }

    #[test]
    fn union_names_stay_unique() {
        let dom = prep(
            "<ul>\
             <li><span>a</span><span>b</span></li>\
             <li><span>c</span></li>\
             <li><span>d</span><span>e</span></li></ul>",
        );
        let u = union_shape(&child_shapes(&dom));
        let unique: BTreeSet<_> = u.slots.iter().map(|s| s.name.clone()).collect();
        assert_eq!(unique.len(), u.slots.len(), "{:?}", u.slots);
    }

    #[test]
    fn dedup_avoids_colliding_with_a_later_real_name() {
        let out = dedup_names(vec!["a".into(), "a".into(), "a2".into(), "a".into()]);
        let unique: BTreeSet<_> = out.iter().cloned().collect();
        assert_eq!(unique.len(), out.len(), "{out:?}");
    }

    #[test]
    fn distinct_same_tag_siblings_get_distinct_keys() {
        let dom = prep("<ul><li><span>a</span><span>b</span></li></ul>");
        let s = &child_shapes(&dom)[0];
        let ids: BTreeSet<_> = s.slots.iter().map(Slot::identity).collect();
        assert_eq!(ids.len(), s.slots.len(), "{:?}", s.slots);
    }
}
