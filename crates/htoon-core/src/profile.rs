//! Pruning/collapsing aggressiveness presets.

#[derive(Debug, Clone)]
pub struct Profile {
    pub drop_tags: Vec<&'static str>,
    pub keep_attrs: Vec<&'static str>,
    /// When true, every attribute survives regardless of `keep_attrs`.
    pub keep_all_attrs: bool,
    pub keep_classes: usize,
    pub collapse_wrappers: bool,
    pub inline_markdown: bool,
    pub max_text: usize,
    /// Cap on an attribute value's length. This is insurance against unbounded
    /// values — a base64 data URI has no size limit — rather than a compressor:
    /// across a 52-page sample it saves under 2%, so it is set high enough that
    /// essentially every real URL passes through intact. Truncating a link
    /// breaks it, and a broken link is worse than a long one.
    pub max_attr: usize,
    pub min_rows: usize,
    /// Cap on variable slots in one tabular row, summed across a compound
    /// cycle. Guards readability rather than economics: with three or more
    /// rows a table beats the nested form almost regardless of width, so this
    /// only has to stop a genuinely unreadable row.
    pub max_slots: usize,
    /// How much of their slot set two siblings must share to count as the same
    /// kind of record. Below 1.0 this tolerates optional fields — the badge
    /// most cards carry and some do not.
    pub shape_similarity: f64,
    pub drop_chrome: bool,
    pub lossless: bool,
}

const SEMANTIC_ATTRS: &[&str] = &[
    "href",
    "src",
    "alt",
    "id",
    "role",
    "name",
    "type",
    "value",
    "placeholder",
    "data-testid",
    // Form semantics. Where a form submits and how is exactly the kind of
    // thing an agent reads a page to find out.
    "action",
    "method",
    "for",
    "target",
    "rel",
    "title",
    "required",
    "checked",
    "selected",
    "disabled",
    "colspan",
    "rowspan",
    // Carries the payload of `<meta name=description>`, which survives head
    // reduction and is often the best one-line summary of a page.
    "content",
];

impl Default for Profile {
    fn default() -> Self {
        Profile::balanced()
    }
}

impl Profile {
    pub fn conservative() -> Self {
        Profile {
            drop_tags: vec!["script", "style"],
            keep_attrs: SEMANTIC_ATTRS.to_vec(),
            keep_all_attrs: true,
            keep_classes: usize::MAX,
            collapse_wrappers: false,
            inline_markdown: false,
            max_text: usize::MAX,
            max_attr: usize::MAX,
            min_rows: 3,
            max_slots: 40,
            shape_similarity: 0.6,
            drop_chrome: false,
            lossless: false,
        }
    }

    pub fn balanced() -> Self {
        Profile {
            drop_tags: vec!["script", "style", "noscript", "template"],
            keep_attrs: SEMANTIC_ATTRS.to_vec(),
            keep_all_attrs: false,
            keep_classes: 2,
            collapse_wrappers: true,
            inline_markdown: true,
            // A safety valve against pathological nodes, not a routine
            // compressor: ordinary paragraphs run well past 400 characters,
            // and silently clipping them loses content the agent asked for.
            max_text: 4000,
            max_attr: 1000,
            min_rows: 3,
            max_slots: 40,
            shape_similarity: 0.6,
            drop_chrome: false,
            lossless: false,
        }
    }

    pub fn aggressive() -> Self {
        Profile {
            keep_classes: 0,
            drop_chrome: true,
            max_text: 1000,
            max_attr: 500,
            ..Profile::balanced()
        }
    }

    pub fn lossless() -> Self {
        Profile {
            drop_tags: Vec::new(),
            keep_attrs: Vec::new(),
            keep_all_attrs: true,
            keep_classes: usize::MAX,
            collapse_wrappers: false,
            inline_markdown: false,
            max_text: usize::MAX,
            max_attr: usize::MAX,
            min_rows: usize::MAX,
            max_slots: 40,
            shape_similarity: 0.6,
            drop_chrome: false,
            lossless: true,
        }
    }

    pub fn from_name(name: &str) -> Option<Profile> {
        match name {
            "conservative" => Some(Profile::conservative()),
            "balanced" => Some(Profile::balanced()),
            "aggressive" => Some(Profile::aggressive()),
            "lossless" => Some(Profile::lossless()),
            _ => None,
        }
    }

    pub fn attr_allowed(&self, name: &str) -> bool {
        if self.keep_all_attrs {
            return true;
        }
        if name.starts_with("aria-") {
            return true;
        }
        self.keep_attrs.contains(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_drops_script_and_style() {
        let p = Profile::balanced();
        assert!(p.drop_tags.contains(&"script"));
        assert!(p.drop_tags.contains(&"style"));
    }

    #[test]
    fn conservative_keeps_all_attributes() {
        let p = Profile::conservative();
        assert!(p.attr_allowed("data-anything"));
        assert!(p.attr_allowed("onclick"));
    }

    #[test]
    fn balanced_allows_aria_wildcard_but_not_arbitrary() {
        let p = Profile::balanced();
        assert!(p.attr_allowed("aria-label"));
        assert!(p.attr_allowed("href"));
        assert!(!p.attr_allowed("onclick"));
        assert!(!p.attr_allowed("style"));
    }

    #[test]
    fn aggressive_drops_chrome_and_classes() {
        let p = Profile::aggressive();
        assert!(p.drop_chrome);
        assert_eq!(p.keep_classes, 0);
    }

    #[test]
    fn lossless_keeps_everything() {
        let p = Profile::lossless();
        assert!(p.lossless);
        assert!(!p.collapse_wrappers);
        assert!(!p.inline_markdown);
        assert!(p.attr_allowed("style"));
        assert!(p.drop_tags.is_empty());
    }

    #[test]
    fn from_name_round_trips() {
        assert!(Profile::from_name("balanced").is_some());
        assert!(Profile::from_name("nope").is_none());
    }
}
