use fleetperch_core::truncate_chars;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub fn i(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// First non-empty line, truncated: the one-line summary for timelines.
pub fn one_line(text: &str, max: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    truncate_chars(line, max)
}

/// Remove `<system-reminder>…</system-reminder>` and similar injected blocks from prompts.
pub fn strip_injected(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?s)<(system-reminder|local-command-caveat|local-command-stdout|local-command-stderr)>.*?</(?:system-reminder|local-command-caveat|local-command-stdout|local-command-stderr)>")
            .expect("valid regex")
    });
    // Pasted text arrives wrapped as <pasted_content id="…">…</pasted_content id="…">: keep the
    // text, drop the wrapper tags.
    static WRAP: OnceLock<Regex> = OnceLock::new();
    let wrap = WRAP.get_or_init(|| Regex::new(r"</?pasted_content\b[^>]*>").expect("valid regex"));
    let text = re.replace_all(text, "");
    wrap.replace_all(&text, "").trim().to_owned()
}

/// The prompt's own words: the text outside pasted blocks (empty when it is only a paste).
/// Used for one-line summaries, so "<paste> why is this broken?" reads as the question.
pub fn own_words(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?s)<pasted_content\b[^>]*>.*?</pasted_content\b[^>]*>").expect("valid regex")
    });
    strip_injected(&re.replace_all(text, " "))
}

/// Cap big strings (tool output can be megabytes) so the DB and UI stay fast.
pub const MAX_TEXT: usize = 64 * 1024;

pub fn cap(text: &str) -> String {
    if text.len() <= MAX_TEXT {
        return text.to_owned();
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… [truncated {} bytes]", &text[..end], text.len() - end)
}

/// Flatten content that may be a string or an array of `{type:"text", text}` blocks.
pub fn flatten_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| match b {
                Value::String(s) => Some(s.clone()),
                _ => b.get("text").and_then(Value::as_str).map(str::to_owned),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_injected_blocks_and_paste_wrappers() {
        let raw = "<system-reminder>ctx</system-reminder><pasted_content id=\"ab12\">\nAgents\nClaude Code\n</pasted_content id=\"ab12\">\n\n these links do nothing";
        assert_eq!(
            strip_injected(raw),
            "Agents\nClaude Code\n\n\n these links do nothing"
        );
        assert_eq!(own_words(raw), "these links do nothing");
        assert_eq!(
            own_words("<pasted_content id=\"x\">only</pasted_content id=\"x\">"),
            ""
        );
    }
}
