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
    /// The element's `id`, which parsing splits out of the attribute list.
    Id,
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
            let has_id = eid.is_some() || tag.contains('#');
            if has_id {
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
            for (i, &c) in n.children.iter().enumerate() {
                path.push(i);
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
fn name_slots(raw: Vec<(String, SlotKind, Vec<usize>)>) -> Vec<Slot> {
    let (names, rest): (Vec<String>, Vec<(SlotKind, Vec<usize>)>) =
        raw.into_iter().map(|(n, k, p)| (n, (k, p))).unzip();
    dedup_names(names)
        .into_iter()
        .zip(rest)
        .map(|(name, (kind, path))| Slot { name, kind, path })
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
