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

/// Elements whose whitespace is significant. Collapsing runs inside these
/// destroys the very thing they exist for — code indentation, ASCII tables,
/// the column alignment in a standards document.
pub fn is_preformatted(tag: &str) -> bool {
    matches!(tag, "pre" | "textarea" | "plaintext" | "listing")
}

/// Elements whose content is raw text rather than markup. Their bodies must
/// not be HTML-escaped when re-emitting, or `a > b` inside a stylesheet turns
/// into `a &gt; b`.
pub fn is_raw_text(tag: &str) -> bool {
    matches!(tag, "script" | "style")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_inline_versus_block() {
        assert!(is_inline("a") && is_inline("strong") && is_inline("code"));
        assert!(!is_inline("div") && !is_inline("p") && !is_inline("li"));
    }

    #[test]
    fn keeps_meaningful_empty_elements() {
        for t in ["br", "hr", "img", "input", "svg", "td", "th"] {
            assert!(keep_when_empty(t), "{t} must survive empty-element removal");
        }
        assert!(!keep_when_empty("div"));
        assert!(!keep_when_empty("span"));
    }

    #[test]
    fn knows_the_void_elements() {
        assert!(is_void("br") && is_void("img") && is_void("meta") && is_void("input"));
        assert!(!is_void("div") && !is_void("script") && !is_void("p"));
    }

    #[test]
    fn identifies_page_chrome() {
        for t in ["nav", "footer", "aside", "header"] {
            assert!(is_chrome(t));
        }
        assert!(!is_chrome("main") && !is_chrome("article"));
    }

    #[test]
    fn identifies_raw_text_and_preformatted_elements() {
        assert!(is_raw_text("script") && is_raw_text("style"));
        assert!(
            !is_raw_text("pre"),
            "pre holds markup, just significant space"
        );
        assert!(is_preformatted("pre") && is_preformatted("textarea"));
        assert!(!is_preformatted("div"));
    }

    #[test]
    fn void_elements_are_not_treated_as_raw_text() {
        // Emitting a void element's "content" would produce invalid HTML.
        for t in ["br", "img", "meta"] {
            assert!(!is_raw_text(t));
        }
    }
}
