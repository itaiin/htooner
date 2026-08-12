//! Collapses runs of same-shaped sibling elements into tabular blocks.
//!
//! This is where TOON earns its place: a list of 24 product cards stops paying
//! for 24 copies of the same markup and pays for one header plus 24 value rows.

use crate::collapse::selector_of;
use crate::dom::{Dom, NodeId, NodeKind, TableGroup};
use crate::profile::Profile;
use crate::shape::{Shape, dedup_names, shape_of, slot_value, structural_tag, union_shape};

/// Longest sibling cycle considered. Records built from more than four
/// interleaved elements are rare, and every extra period multiplies the
/// chance of matching noise rather than structure.
const MAX_PERIOD: usize = 4;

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
        match best_cycle(&shapes, i, profile) {
            Some(found) => {
                let span = found.period * found.cycles;
                out.push(build_table(
                    dom,
                    parent,
                    &kids[i..i + span],
                    &found.positions,
                    found.cycles,
                ));
                i += span;
            }
            None => {
                out.push(kids[i]);
                i += 1;
            }
        }
    }
    out
}

struct Cycle {
    period: usize,
    cycles: usize,
    /// One union shape per position, covering the optional fields that only
    /// some repetitions carry.
    positions: Vec<Shape>,
}

/// Longest repeating cycle of sibling shapes starting at `start`.
///
/// Period 1 is the common case — a list of identical cards. Longer periods
/// catch the equally common interleaved layout, where each logical record is
/// several sibling elements of *different* shapes: Hacker News, for instance,
/// gives every story a title row and a separate subtext row, so no two
/// consecutive siblings ever match and period-1 detection finds nothing.
fn best_cycle(shapes: &[Option<Shape>], start: usize, profile: &Profile) -> Option<Cycle> {
    let mut best: Option<Cycle> = None;
    for period in 1..=MAX_PERIOD {
        if start + period > shapes.len() {
            break;
        }
        if shapes[start..start + period].iter().any(Option::is_none) {
            continue;
        }
        let cycles = count_cycles(shapes, start, period, profile);
        if cycles < profile.min_rows {
            continue;
        }
        // The union may be wider than any single repetition, so the slot cap
        // has to be judged on the columns actually emitted.
        let positions: Vec<Shape> = (0..period)
            .map(|j| {
                let members: Vec<Shape> = (0..cycles)
                    .filter_map(|m| shapes[start + m * period + j].clone())
                    .collect();
                union_shape(&members)
            })
            .collect();
        let slots: usize = positions.iter().map(|s| s.slots.len()).sum();
        if slots == 0 || slots > profile.max_slots {
            continue;
        }
        // Prefer the cycle covering the most siblings; on a tie the shorter
        // period is the simpler, truer reading of the structure.
        let covers = period * cycles;
        if best.as_ref().is_none_or(|b| covers > b.period * b.cycles) {
            best = Some(Cycle {
                period,
                cycles,
                positions,
            });
        }
    }
    best
}

/// Counts repetitions belonging to the run that starts at `start`.
///
/// Each candidate is matched against the accumulated union of the repetitions
/// so far, not against the first one. The seed is an arbitrary sample: if it
/// happens to be the one card carrying every optional field, comparing to it
/// rejects the plainer cards that follow, and the run stops after a handful.
fn count_cycles(shapes: &[Option<Shape>], start: usize, period: usize, profile: &Profile) -> usize {
    let Some(mut acc) = collect_cycle(shapes, start, period) else {
        return 0;
    };
    let mut cycles = 1;
    loop {
        let base = start + cycles * period;
        let Some(next) = collect_cycle(shapes, base, period) else {
            return cycles;
        };
        if !(0..period).all(|j| acc[j].compatible(&next[j], profile.shape_similarity)) {
            return cycles;
        }
        for (slot, add) in acc.iter_mut().zip(next) {
            *slot = union_shape(&[slot.clone(), add]);
        }
        cycles += 1;
    }
}

fn collect_cycle(shapes: &[Option<Shape>], base: usize, period: usize) -> Option<Vec<Shape>> {
    if base + period > shapes.len() {
        return None;
    }
    shapes[base..base + period].iter().cloned().collect()
}

/// Builds one tabular block. `positions` holds one shape per element of the
/// cycle, so a period-1 run has a single shape and an interleaved layout has
/// one per sibling in the repeating group.
fn build_table(
    dom: &mut Dom,
    parent: NodeId,
    run: &[NodeId],
    positions: &[Shape],
    cycles: usize,
) -> NodeId {
    let period = positions.len();
    // Ids differ per row, so the header must not assert the first row's.
    let row_tag = (0..period)
        .map(|j| structural_tag(&selector_of(dom, run[j])))
        .collect::<Vec<_>>()
        .join("+");

    let positional = dedup_names(
        positions
            .iter()
            .flat_map(|s| s.slots.iter().map(|s| s.name.clone()))
            .collect(),
    );
    // A real `<thead>` names the columns far better than `td.td2` ever could.
    let columns = header_names(dom, parent)
        .filter(|h| h.len() == positional.len())
        .unwrap_or(positional);

    let mut rows: Vec<Vec<String>> = Vec::with_capacity(cycles);
    for m in 0..cycles {
        let mut row = Vec::new();
        for (j, shape) in positions.iter().enumerate() {
            let node = run[m * period + j];
            for slot in &shape.slots {
                row.push(slot_value(dom, node, slot));
            }
        }
        rows.push(row);
    }
    let (columns, rows) = drop_separator_columns(columns, rows);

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

/// Removes columns that hold the same punctuation in every row.
///
/// Markup uses literal separators between fields — `(`, `)`, `·`, ` | ` — and
/// each becomes a slot. A column whose value never varies carries no per-row
/// information, and one made purely of punctuation carries no meaning either,
/// so it is pure noise once tabularized. Constant columns containing letters
/// or digits are kept: those are labels, and a reader may want them.
fn drop_separator_columns(
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
) -> (Vec<String>, Vec<Vec<String>>) {
    let keep: Vec<bool> = (0..columns.len())
        .map(|c| {
            let first = rows.first().and_then(|r| r.get(c));
            let constant = rows
                .iter()
                .all(|r| r.get(c).map(String::as_str) == first.map(String::as_str));
            let punctuation = first.is_some_and(|v| !v.chars().any(char::is_alphanumeric));
            !(constant && punctuation)
        })
        .collect();

    if keep.iter().all(|&k| k) || !keep.iter().any(|&k| k) {
        return (columns, rows);
    }
    let filter = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .zip(&keep)
            .filter_map(|(x, &k)| k.then_some(x))
            .collect()
    };
    (filter(columns), rows.into_iter().map(filter).collect())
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
        // Match the tag alone: a row tag is a full selector, so a header row
        // whose cells carry a class arrives as `th.th`, not `th`.
        let tag = tg
            .row_tag
            .split('>')
            .next()
            .unwrap_or(&tg.row_tag)
            .split(['.', '#'])
            .next()
            .unwrap_or(&tg.row_tag);
        if tag == "th" && tg.columns.len() == 1 {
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

    /// Mirrors the real pipeline up to (but not including) tabularization:
    /// wrapper merging runs after it, not before.
    fn prep(html: &str) -> Dom {
        let mut dom = parse_html(html);
        crate::prune::prune(&mut dom, &Profile::balanced());
        crate::collapse::inline_markdown(&mut dom, &Profile::balanced());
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
    fn finds_the_header_row_even_when_its_cells_carry_classes() {
        // A row tag is a full selector, so a classed header row arrives as
        // `th.th`. Matching the whole selector silently lost the real names.
        let html = "<table><thead><tr><th class=\"th\">Region</th><th class=\"th\">Q1</th>\
            <th class=\"th\">Q2</th></tr></thead><tbody>\
            <tr class=\"row\"><td>EMEA</td><td>1</td><td>2</td></tr>\
            <tr class=\"row\"><td>APAC</td><td>3</td><td>4</td></tr>\
            <tr class=\"row\"><td>AMER</td><td>5</td><td>6</td></tr>\
            </tbody></table>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        let body = tables(&dom)
            .into_iter()
            .find(|t| t.row_tag.starts_with("tr"))
            .expect("a tr table");
        assert_eq!(
            body.columns,
            vec!["Region".to_string(), "Q1".to_string(), "Q2".to_string()],
            "header names were lost"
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
    fn groups_interleaved_rows_as_one_record() {
        // The Hacker News shape: every story is a title row plus a separate
        // subtext row, so no two consecutive siblings ever match.
        let story = |i: u32| {
            format!(
                "<tr class=\"athing\"><td class=\"title\"><a href=\"/s/{i}\">Story {i}</a></td></tr>\
                 <tr><td class=\"subtext\"><span class=\"score\">{i} points</span></td></tr>"
            )
        };
        let html = format!(
            "<table><tbody>{}{}{}</tbody></table>",
            story(1),
            story(2),
            story(3)
        );
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "expected one compound table, got {t:?}");
        // Wrapper merging runs after tabularization, so each position is the
        // row element's own selector, joined by `+`.
        assert_eq!(t[0].row_tag, "tr.athing+tr");
        assert_eq!(t[0].rows.len(), 3, "one row per story");
        assert!(
            t[0].rows[1].contains(&"Story 2".to_string())
                && t[0].rows[1].contains(&"2 points".to_string()),
            "title and subtext must land in the same record: {:?}",
            t[0].rows[1]
        );
    }

    #[test]
    fn groups_rows_that_differ_only_by_an_optional_field() {
        // The commonest real-world shape: most cards carry a badge, some do
        // not. Exact matching splits these into runs too short to tabularize.
        let card = |name: &str, badge: Option<&str>| {
            let b = badge
                .map(|b| format!("<span class=\"badge\">{b}</span>"))
                .unwrap_or_default();
            format!(
                "<li><a class=\"title\" href=\"/p/{name}\">{name}</a>\
                 <span class=\"price\">9.99</span>{b}</li>"
            )
        };
        let html = format!(
            "<ul>{}{}{}{}</ul>",
            card("a", Some("New")),
            card("b", None),
            card("c", Some("Sale")),
            card("d", None),
        );
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "expected one table, got {t:?}");
        assert_eq!(t[0].rows.len(), 4);
        assert!(
            t[0].columns.iter().any(|c| c.contains("badge")),
            "optional column missing: {:?}",
            t[0].columns
        );
        // The row lacking the badge keeps its other values and leaves the
        // optional cell empty rather than shifting later columns into it.
        let badge_col = t[0]
            .columns
            .iter()
            .position(|c| c.contains("badge"))
            .unwrap();
        assert_eq!(t[0].rows[0][badge_col], "New");
        assert_eq!(t[0].rows[1][badge_col], "");
        assert_eq!(t[0].rows[2][badge_col], "Sale");
        let price_col = t[0]
            .columns
            .iter()
            .position(|c| c.contains("price"))
            .unwrap();
        assert!(t[0].rows.iter().all(|r| r[price_col] == "9.99"));
    }

    #[test]
    fn still_refuses_to_group_genuinely_different_siblings() {
        // Tolerance must not become "group anything": these share no slots.
        let html = "<div>\
            <p>some prose here</p>\
            <table><tbody><tr><td>x</td></tr></tbody></table>\
            <form action=\"/go\"><input name=\"q\"></form>\
            <p>more prose</p></div>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        assert!(
            tables(&dom).iter().all(|t| t.row_tag != "p"),
            "unrelated siblings were grouped: {:?}",
            tables(&dom)
        );
    }

    #[test]
    fn drops_constant_punctuation_columns() {
        let row =
            |a: &str, b: &str| format!("<li><span>{a}</span><span> | </span><span>{b}</span></li>");
        let html = format!(
            "<ul>{}{}{}</ul>",
            row("x", "1"),
            row("y", "2"),
            row("z", "3")
        );
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t[0].columns.len(), 2, "separator column survived: {t:?}");
        assert_eq!(t[0].rows[0], vec!["x".to_string(), "1".to_string()]);
    }

    #[test]
    fn keeps_a_constant_column_that_carries_words() {
        let row = |a: &str| format!("<li><span>{a}</span><span>points</span></li>");
        let html = format!("<ul>{}{}{}</ul>", row("1"), row("2"), row("3"));
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t[0].columns.len(), 2, "label column was dropped: {t:?}");
    }

    #[test]
    fn generated_column_names_never_collide_with_real_ones() {
        // `a@href` renames to `a@href2`, which must not clash with the genuine
        // second `a@href` slot in the same row.
        let row = "<li><a href=\"/1\">x</a><a href=\"/2\">y</a><a href=\"/3\">z</a></li>";
        let html = format!("<ul>{row}{row}{row}</ul>");
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let cols = &tables(&dom)[0].columns;
        let unique: std::collections::HashSet<_> = cols.iter().collect();
        assert_eq!(unique.len(), cols.len(), "duplicate columns: {cols:?}");
    }

    #[test]
    fn prefers_period_one_when_both_would_match() {
        // Four identical siblings match at period 1 and period 2 equally;
        // the simpler reading must win.
        let mut dom = prep("<ul><li>a</li><li>b</li><li>c</li><li>d</li></ul>");
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1);
        assert_eq!(
            t[0].row_tag, "li",
            "expected period 1, got {:?}",
            t[0].row_tag
        );
        assert_eq!(t[0].rows.len(), 4);
    }

    #[test]
    fn ignores_a_cycle_with_too_few_repetitions() {
        // A/B/A/B is only two cycles — below the threshold, so it stays nested.
        let html = "<div><p>a</p><span>1</span><p>b</p><span>2</span></div>";
        let mut dom = prep(html);
        tabularize(&mut dom, &Profile::balanced());
        assert_eq!(tables(&dom).len(), 0);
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
        let mut p = Profile::balanced();
        p.max_slots = 5;
        assert!(tags.len() > p.max_slots, "fixture must exceed the slot cap");
        tabularize(&mut dom, &p);
        assert_eq!(tables(&dom).len(), 0, "got {:?}", tables(&dom));
    }

    #[test]
    fn wide_uniform_rows_collapse_into_a_single_outer_table() {
        // 20 uniform spans per row. A wide table over 3 rows still beats three
        // copies of the nested markup, so the outer run wins.
        let cell = (0..20)
            .map(|i| format!("<span>{i}</span>"))
            .collect::<String>();
        let html = format!("<ul><li>{cell}</li><li>{cell}</li><li>{cell}</li></ul>");
        let mut dom = prep(&html);
        tabularize(&mut dom, &Profile::balanced());
        let t = tables(&dom);
        assert_eq!(t.len(), 1, "got {t:?}");
        assert_eq!(t[0].row_tag, "li");
        assert_eq!(t[0].columns.len(), 20);
    }

    #[test]
    fn tabularizes_inner_run_when_outer_shape_exceeds_the_cap() {
        let cell = (0..20)
            .map(|i| format!("<span>{i}</span>"))
            .collect::<String>();
        let html = format!("<ul><li>{cell}</li><li>{cell}</li><li>{cell}</li></ul>");
        let mut dom = prep(&html);
        let mut p = Profile::balanced();
        p.max_slots = 15; // narrower than the 20-slot `li` shape
        tabularize(&mut dom, &p);
        let t = tables(&dom);
        assert_eq!(t.len(), 3, "one span table per li, got {t:?}");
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
