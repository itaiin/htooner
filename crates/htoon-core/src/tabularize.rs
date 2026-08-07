//! Collapses runs of same-shaped sibling elements into tabular blocks.
//!
//! This is where TOON earns its place: a list of 24 product cards stops paying
//! for 24 copies of the same markup and pays for one header plus 24 value rows.

use crate::dom::{Dom, NodeId, NodeKind, TableGroup};
use crate::profile::Profile;
use crate::shape::{MAX_SLOTS, Shape, shape_of, slot_value};

pub fn tabularize(dom: &mut Dom, profile: &Profile) {
    if profile.lossless || profile.min_rows == usize::MAX {
        return;
    }
    let root = dom.root();
    visit(dom, root, profile);
}

/// Grouping runs top-down, never bottom-up.
///
/// A row's values are read out of its subtree, so a nested `Table` inside a row
/// would be invisible to the outer row and its data lost. Going top-down gives
/// the outermost run first claim: once a run collapses, its subtrees are
/// already captured as values and are not descended into.
fn visit(dom: &mut Dom, id: NodeId, profile: &Profile) {
    let rebuilt = group_children(dom, id, profile);
    dom.set_children(id, rebuilt.clone());
    for k in rebuilt {
        if !matches!(dom.node(k).kind, NodeKind::Table(_)) {
            visit(dom, k, profile);
        }
    }
}

/// Partitions `parent`'s children into maximal runs of consecutive elements
/// sharing a shape, replacing each long-enough run with one `Table` node.
fn group_children(dom: &mut Dom, parent: NodeId, profile: &Profile) -> Vec<NodeId> {
    let kids = dom.children(parent).to_vec();
    let shapes: Vec<Option<Shape>> = kids.iter().map(|&k| shape_of(dom, k)).collect();

    let mut out: Vec<NodeId> = Vec::new();
    let mut i = 0;
    while i < kids.len() {
        let Some(shape) = shapes[i].clone() else {
            out.push(kids[i]);
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < kids.len() && shapes[j].as_ref().map(|s| &s.sig) == Some(&shape.sig) {
            j += 1;
        }
        let run = &kids[i..j];
        if run.len() >= profile.min_rows
            && !shape.slots.is_empty()
            && shape.slots.len() <= MAX_SLOTS
        {
            out.push(build_table(dom, parent, run, &shape));
        } else {
            out.extend_from_slice(run);
        }
        i = j;
    }
    out
}

fn build_table(dom: &mut Dom, parent: NodeId, run: &[NodeId], shape: &Shape) -> NodeId {
    let row_tag = dom.node(run[0]).tag().unwrap_or_default().to_string();
    let positional: Vec<String> = shape.slots.iter().map(|s| s.name.clone()).collect();
    // A real `<thead>` names the columns far better than `td.td2` ever could.
    let columns = header_names(dom, parent)
        .filter(|h| h.len() == positional.len())
        .unwrap_or(positional);
    let rows: Vec<Vec<String>> = run
        .iter()
        .map(|&r| shape.slots.iter().map(|s| slot_value(dom, r, s)).collect())
        .collect();
    let line = dom.node(run[0]).line;
    let group = TableGroup {
        row_tag,
        columns,
        rows,
        line,
    };
    // `push` appends to the parent's child list, but `group_children` rebuilds
    // that list wholesale afterwards, so the transient append is discarded.
    dom.push(NodeKind::Table(group), line, Some(parent))
}

/// Column names taken from the enclosing table's header row.
///
/// Passes run top-down and siblings in order, so by the time a `<tbody>` is
/// grouped its `<thead>` has already collapsed into a one-column `th` table
/// holding exactly the header labels.
fn header_names(dom: &Dom, parent: NodeId) -> Option<Vec<String>> {
    let table = enclosing_table(dom, parent)?;
    let names = find_header_row(dom, table)?;
    if names.len() < 2 || names.iter().any(|n| n.is_empty()) {
        return None;
    }
    Some(names.iter().map(|n| sanitize_column(n)).collect())
}

fn enclosing_table(dom: &Dom, mut id: NodeId) -> Option<NodeId> {
    loop {
        let n = dom.node(id);
        // The tag may be a merged selector chain, so match its last segment.
        if let Some(tag) = n.tag() {
            let last = tag.rsplit('>').next().unwrap_or(tag);
            if last.split(['#', '.']).next() == Some("table") {
                return Some(id);
            }
        }
        id = n.parent?;
    }
}

fn find_header_row(dom: &Dom, id: NodeId) -> Option<Vec<String>> {
    if let NodeKind::Table(tg) = &dom.node(id).kind {
        if tg.row_tag == "th" && tg.columns.len() == 1 {
            return Some(tg.rows.iter().filter_map(|r| r.first().cloned()).collect());
        }
        return None;
    }
    dom.children(id)
        .iter()
        .find_map(|&c| find_header_row(dom, c))
}

/// Column names are joined with the block's delimiter and live inside `{...}`,
/// so anything that would collide with the framing is replaced.
fn sanitize_column(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            ',' | '|' | '\t' | '{' | '}' | ':' | ' ' => '_',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_html;

    fn prep(html: &str) -> Dom {
        let mut dom = parse_html(html);
        crate::prune::prune(&mut dom, &Profile::balanced());
        crate::collapse::collapse(&mut dom, &Profile::balanced());
        dom
    }

    fn tables(dom: &Dom) -> Vec<&TableGroup> {
        dom.nodes()
            .filter_map(|n| match &n.kind {
                NodeKind::Table(t) => Some(t),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn collapses_three_uniform_siblings_into_a_table() {
        let mut dom = prep("<ul><li>a</li><li>b</li><li>c</li></ul>");
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "expected one table, got {t:?}");
        assert_eq!(t[0].row_tag, "li");
        assert_eq!(t[0].columns, vec!["_".to_string()]);
        assert_eq!(
            t[0].rows,
            vec![
                vec!["a".to_string()],
                vec!["b".to_string()],
                vec!["c".to_string()]
            ]
        );
    }

    #[test]
    fn does_not_collapse_two_siblings() {
        let mut dom = prep("<ul><li>a</li><li>b</li></ul>");
        tabularize(&mut dom, &Profile::balanced());
        assert_eq!(tables(&dom).len(), 0);
    }

    #[test]
    fn does_not_collapse_mixed_shapes() {
        let mut dom = prep("<ul><li>a</li><li><span>b</span></li><li>c</li></ul>");
        tabularize(&mut dom, &Profile::balanced());
        assert_eq!(tables(&dom).len(), 0);
    }

    #[test]
    fn names_own_attribute_slot_without_tag_prefix() {
        let mut dom =
            prep("<nav><a href=\"/\">Home</a><a href=\"/d\">Docs</a><a href=\"/b\">Blog</a></nav>");
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "got {t:?}");
        assert_eq!(t[0].columns, vec!["_".to_string(), "@href".to_string()]);
        assert_eq!(t[0].rows[0], vec!["Home".to_string(), "/".to_string()]);
    }

    #[test]
    fn names_descendant_slots_with_tag_and_class() {
        let html = "<ul>\
            <li><a class=\"title\" href=\"/p/1\">Widget</a><span class=\"price\">9.99</span></li>\
            <li><a class=\"title\" href=\"/p/2\">Gadget</a><span class=\"price\">19.99</span></li>\
            <li><a class=\"title\" href=\"/p/3\">Doohickey</a><span class=\"price\">4.50</span></li>\
        </ul>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "got {t:?}");
        assert_eq!(
            t[0].columns,
            vec![
                "a.title".to_string(),
                "a@href".to_string(),
                "span.price".to_string()
            ]
        );
        assert_eq!(
            t[0].rows[1],
            vec![
                "Gadget".to_string(),
                "/p/2".to_string(),
                "19.99".to_string()
            ]
        );
    }

    #[test]
    fn disambiguates_colliding_slot_names() {
        let html = "<ul>\
            <li><span>a</span><span>b</span></li>\
            <li><span>c</span><span>d</span></li>\
            <li><span>e</span><span>f</span></li>\
        </ul>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "got {t:?}");
        assert_eq!(t[0].columns, vec!["span".to_string(), "span2".to_string()]);
    }

    #[test]
    fn handles_table_rows() {
        let html = "<table><tr><td>EMEA</td><td>120</td></tr><tr><td>APAC</td><td>88</td></tr><tr><td>AMER</td><td>210</td></tr></table>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "got {t:?}");
        assert_eq!(t[0].row_tag, "tr");
        assert_eq!(t[0].rows.len(), 3);
    }

    #[test]
    fn names_table_columns_from_the_header_row() {
        let html = "<table><thead><tr><th>Region</th><th>Q1</th><th>Head count</th></tr></thead>\
            <tbody>\
            <tr><td>EMEA</td><td>120</td><td>12</td></tr>\
            <tr><td>APAC</td><td>88</td><td>9</td></tr>\
            <tr><td>AMER</td><td>210</td><td>31</td></tr>\
            </tbody></table>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let body = tables(&dom)
            .into_iter()
            .find(|t| t.row_tag == "tr")
            .expect("a tr table");
        assert_eq!(
            body.columns,
            vec![
                "Region".to_string(),
                "Q1".to_string(),
                "Head_count".to_string()
            ]
        );
    }

    #[test]
    fn falls_back_to_positional_names_when_header_width_disagrees() {
        let html = "<table><thead><tr><th>A</th><th>B</th></tr></thead><tbody>\
            <tr><td>1</td><td>2</td><td>3</td></tr>\
            <tr><td>4</td><td>5</td><td>6</td></tr>\
            <tr><td>7</td><td>8</td><td>9</td></tr>\
            </tbody></table>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let body = tables(&dom)
            .into_iter()
            .find(|t| t.row_tag == "tr")
            .expect("a tr table");
        assert_eq!(body.columns.len(), 3);
        assert!(
            body.columns.iter().all(|c| c.starts_with("td")),
            "expected positional names, got {:?}",
            body.columns
        );
    }

    #[test]
    fn respects_min_rows_override() {
        let mut dom = prep("<ul><li>a</li><li>b</li></ul>");
        let mut p = Profile::balanced();
        p.min_rows = 2;
        tabularize(&mut dom, &p);
        assert_eq!(tables(&dom).len(), 1);
    }

    #[test]
    fn skips_shapes_with_too_many_slots() {
        // Distinct tags so the children do not form a uniform run of their
        // own; the only tabularization candidate is the `li` run itself,
        // whose shape has 13 slots and must be rejected.
        let tags = [
            "b", "i", "u", "s", "em", "code", "kbd", "var", "samp", "cite", "dfn", "mark", "small",
        ];
        let cell: String = tags
            .iter()
            .enumerate()
            .map(|(i, t)| format!("<{t}>{i}</{t}>"))
            .collect();
        let html = format!("<ul><li>{cell}</li><li>{cell}</li><li>{cell}</li></ul>");
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        assert!(tags.len() > MAX_SLOTS, "fixture must exceed the slot cap");
        assert_eq!(tables(&dom).len(), 0, "got {:?}", tables(&dom));
    }

    #[test]
    fn tabularizes_inner_run_when_outer_shape_is_too_wide() {
        // 20 uniform spans per row: the spans group, and that grouping leaves
        // the `li` shape slot-free, so no outer table is produced either.
        let cell = (0..20)
            .map(|i| format!("<span>{i}</span>"))
            .collect::<String>();
        let html = format!("<ul><li>{cell}</li><li>{cell}</li><li>{cell}</li></ul>");
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 3, "one span table per li");
        assert!(t.iter().all(|g| g.row_tag == "span"));
    }

    #[test]
    fn tabularizes_only_the_uniform_run_leaving_neighbours_intact() {
        let html = "<ul><li>a</li><li>b</li><li>c</li></ul><p>after</p>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        assert_eq!(tables(&dom).len(), 1);
        let texts: Vec<_> = dom
            .nodes()
            .filter_map(|n| n.text().map(str::to_string))
            .collect();
        assert!(texts.contains(&"after".to_string()), "got {texts:?}");
    }

    #[test]
    fn nested_uniform_run_does_not_swallow_outer_row_values() {
        // The three trailing spans are themselves a uniform run. If they were
        // grouped first, the outer row would read its slots from a subtree
        // whose values had already been folded away, losing them silently.
        let card = "<li><a href=\"/p\">Name</a><span>9.99</span><span>4.5</span><span>In stock</span></li>";
        let mut dom = prep(&format!("<ul>{card}{card}{card}</ul>"));
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "expected only the outer table, got {t:?}");
        assert_eq!(t[0].row_tag, "li");
        assert!(
            t[0].rows[0].contains(&"9.99".to_string()),
            "price lost: {:?}",
            t[0].rows[0]
        );
        assert!(
            t[0].rows[0].contains(&"In stock".to_string()),
            "stock lost: {:?}",
            t[0].rows[0]
        );
    }

    #[test]
    fn lossless_profile_never_tabularizes() {
        let mut dom = parse_html("<ul><li>a</li><li>b</li><li>c</li></ul>");
        tabularize(&mut dom, &Profile::lossless());
        assert_eq!(tables(&dom).len(), 0);
    }
}
