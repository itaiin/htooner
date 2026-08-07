//! Content sniffing, shared by `fetch` and the hook.

/// Looks for a markup marker near the start of the payload. Used when a
/// Content-Type is absent or when inspecting captured command output, where
/// there is no header to trust.
pub fn looks_like_html(s: &str) -> bool {
    let head: String = s
        .chars()
        .take(1024)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("<!doctype html") || head.contains("<html") || head.contains("<body")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_doctype_and_tags() {
        assert!(looks_like_html("<!DOCTYPE html><html><body>x"));
        assert!(looks_like_html("  <html lang=\"en\">"));
        assert!(looks_like_html("<BODY>"));
    }

    #[test]
    fn rejects_json_and_plain_text() {
        assert!(!looks_like_html("{\"a\": 1}"));
        assert!(!looks_like_html("total 4\ndrwxr-xr-x 2 itai itai 4096 x"));
        assert!(!looks_like_html("<svg><path d=\"M0 0\"/></svg>"));
    }

    #[test]
    fn only_inspects_the_head_of_the_payload() {
        let s = format!("{}<html>", " ".repeat(4000));
        assert!(!looks_like_html(&s));
    }
}
