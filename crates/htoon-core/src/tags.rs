//! Shared HTML tag vocabulary used by more than one pass.

/// Elements that flow inline with text. Whitespace between two of these is
/// meaningful, and a subtree made only of these can render as markdown.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "dfn", "em", "i", "kbd", "mark", "q",
    "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var", "wbr",
];

/// Elements that carry meaning even when they hold no text, attributes, or
/// children, and so must survive empty-element removal. Table cells are here
/// because dropping an empty cell would misalign a tabularized row.
const KEEP_WHEN_EMPTY: &[&str] = &["br", "hr", "img", "input", "svg", "td", "th", "source"];

/// Elements with no closing tag, needed when re-emitting HTML.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Page chrome dropped by the aggressive profile.
const CHROME: &[&str] = &["nav", "footer", "aside", "header"];

pub fn is_inline(tag: &str) -> bool {
    INLINE.contains(&tag)
}

pub fn keep_when_empty(tag: &str) -> bool {
    KEEP_WHEN_EMPTY.contains(&tag)
}

pub fn is_void(tag: &str) -> bool {
    VOID.contains(&tag)
}

pub fn is_chrome(tag: &str) -> bool {
    CHROME.contains(&tag)
}

/// Elements whose content is raw text rather than markup. Their bodies must
/// not be HTML-escaped when re-emitting, or `a > b` inside a stylesheet turns
/// into `a &gt; b`.
pub fn is_raw_text(tag: &str) -> bool {
    matches!(tag, "script" | "style")
}
