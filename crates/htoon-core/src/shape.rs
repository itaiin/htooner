//! Subtree shape signatures.
//!
//! Two sibling elements have the same shape when their subtrees agree on
//! structure — tag path, nesting depth, which nodes carry text, which
//! attributes are present — while disagreeing freely on *values*. Those
//! disagreeing values are the slots that become table columns.

use crate::dom::{Dom, NodeId, NodeKind};

/// Where a variable value lives inside a row subtree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SlotKind {
    Text,
    Attr(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Slot {
    /// Column name, e.g. `a.title`, `a@href`, `_`, `@href`.
    pub name: String,
    pub kind: SlotKind,
    /// Child-index path from the row element down to the owning node.
    pub path: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shape {
    /// Structural fingerprint. Equal fingerprints mean interchangeable rows.
    pub sig: String,
    pub slots: Vec<Slot>,
}

/// Above this many variable slots a tabular block stops being an improvement
/// over the nested form.
pub const MAX_SLOTS: usize = 12;

pub fn shape_of(dom: &Dom, id: NodeId) -> Option<Shape> {
    let n = dom.node(id);
    if !n.is_element() {
        return None;
    }
    let mut sig = String::new();
    let mut raw: Vec<(String, SlotKind, Vec<usize>)> = Vec::new();
    walk(dom, id, &mut Vec::new(), 0, &mut sig, &mut raw, true);
    let slots = name_slots(raw);
    Some(Shape { sig, slots })
}

fn walk(
    dom: &Dom,
    id: NodeId,
    path: &mut Vec<usize>,
    depth: usize,
    sig: &mut String,
    slots: &mut Vec<(String, SlotKind, Vec<usize>)>,
    is_row: bool,
) {
    let n = dom.node(id);
    match &n.kind {
        NodeKind::Element {
            tag, classes, attrs, ..
        } => {
            sig.push_str(&format!("({depth}:{tag}"));
            let _ = classes;
            let mut keys: Vec<&String> = attrs.iter().map(|(k, _)| k).collect();
            keys.sort();
            for k in &keys {
                sig.push_str(&format!("@{k}"));
            }
            sig.push(')');

            // Children before own attributes, so an element's text column
            // precedes its attribute columns: `a.title` then `a@href`.
            for (i, &c) in n.children.iter().enumerate() {
                path.push(i);
                walk(dom, c, path, depth + 1, sig, slots, false);
                path.pop();
            }
            for k in keys {
                // Attribute columns use the bare tag; the class hint belongs
                // to the text column, where it disambiguates siblings.
                let name = if is_row {
                    format!("@{k}")
                } else {
                    format!("{}@{k}", last_segment(tag))
                };
                slots.push((name, SlotKind::Attr(k.clone()), path.clone()));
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
            let mut b = last_segment(tag).to_string();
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
fn name_slots(raw: Vec<(String, SlotKind, Vec<usize>)>) -> Vec<Slot> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(raw.len());
    for (name, kind, path) in raw {
        let n = counts.entry(name.clone()).or_insert(0);
        *n += 1;
        let final_name = if *n == 1 {
            name
        } else {
            format!("{name}{n}")
        };
        out.push(Slot {
            name: final_name,
            kind,
            path,
        });
    }
    out
}

/// Reads the value occupying `slot` within the row rooted at `id`.
pub fn slot_value(dom: &Dom, id: NodeId, slot: &Slot) -> String {
    let mut cur = id;
    for &step in &slot.path {
        let kids = dom.children(cur);
        match kids.get(step) {
            Some(&next) => cur = next,
            None => return String::new(),
        }
    }
    match &slot.kind {
        SlotKind::Text => dom.node(cur).text().unwrap_or_default().to_string(),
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
