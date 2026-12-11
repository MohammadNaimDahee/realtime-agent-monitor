//! Questions an agent asks the user (Claude Code `AskUserQuestion`, Codex `request_user_input`).
//!
//! Adapters normalize them into the event payload as
//! `{"questions": [{"question", "header"?, "id"?, "options": [{"label", "description"?}], "multiSelect"?}], "blocking": bool}`
//! so rules, the dashboard and the daemon read one shape whatever the agent.

use serde_json::{json, Value};

/// A question the agent is waiting on (raises a notification).
pub const QUESTION_RULE: &str = "attention.question";
/// A question posted without blocking the tool call (Codex `request_user_input_async`). The
/// agent usually waits for the reply anyway; it is cleared by the next prompt.
pub const ASYNC_QUESTION_RULE: &str = "attention.question-async";

/// The normalized questions in an event payload, if it carries any.
pub fn questions(payload: &Value) -> Option<&Vec<Value>> {
    payload
        .get("questions")
        .and_then(Value::as_array)
        .filter(|q| !q.is_empty())
}

/// Whether the agent waits for the answer (absent means it does).
pub fn blocking(payload: &Value) -> bool {
    payload
        .get("blocking")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// One line for lists and notifications: "Which framework? (React / Vue) +1 more".
pub fn digest(questions: &[Value]) -> String {
    let Some(first) = questions.first() else {
        return String::new();
    };
    let text = first
        .get("question")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let labels: Vec<&str> = first
        .get("options")
        .and_then(Value::as_array)
        .map(|o| {
            o.iter()
                .filter_map(|x| x.get("label").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let mut out = crate::truncate_chars(text.trim(), 200);
    if !labels.is_empty() {
        out.push_str(&format!(
            " ({})",
            crate::truncate_chars(&labels.join(" / "), 120)
        ));
    }
    if questions.len() > 1 {
        out.push_str(&format!(" +{} more", questions.len() - 1));
    }
    out
}

/// Keep only well-formed questions, in the normalized shape. `text_key` names the field that
/// holds the question text in the agent's own format.
pub fn normalize(raw: &Value, text_key: &str) -> Vec<Value> {
    raw.as_array()
        .map(|qs| {
            qs.iter()
                .take(8)
                .filter_map(|q| {
                    let text = q.get(text_key).and_then(Value::as_str)?.trim();
                    if text.is_empty() {
                        return None;
                    }
                    let options: Vec<Value> = q
                        .get("options")
                        .and_then(Value::as_array)
                        .map(|o| {
                            o.iter()
                                .take(12)
                                .filter_map(|x| match x {
                                    Value::String(l) => Some(json!({ "label": l })),
                                    Value::Object(m) => {
                                        let l = m.get("label")?.as_str()?;
                                        let mut o = json!({ "label": l });
                                        if let Some(d) =
                                            m.get("description").and_then(Value::as_str)
                                        {
                                            o["description"] = json!(d);
                                        }
                                        Some(o)
                                    }
                                    _ => None,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut out = json!({ "question": text, "options": options });
                    for k in ["header", "id"] {
                        if let Some(v) = q.get(k).and_then(Value::as_str) {
                            out[k] = json!(v);
                        }
                    }
                    if q.get("multiSelect").and_then(Value::as_bool) == Some(true) {
                        out["multiSelect"] = json!(true);
                    }
                    Some(out)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_both_agent_shapes() {
        let claude = json!([{ "question": "Which DB?", "header": "DB", "multiSelect": false,
            "options": [{ "label": "Postgres", "description": "relational" }, { "label": "SQLite" }] }]);
        let q = normalize(&claude, "question");
        assert_eq!(q[0]["options"][0]["description"], "relational");
        assert!(q[0].get("multiSelect").is_none());
        assert_eq!(digest(&q), "Which DB? (Postgres / SQLite)");

        let codex_async =
            json!([{ "title": "Ship it?", "options": ["yes", "no"] }, { "title": "" }]);
        let q = normalize(&codex_async, "title");
        assert_eq!(q.len(), 1);
        assert_eq!(q[0]["options"][1]["label"], "no");
        assert!(normalize(&json!("junk"), "question").is_empty());
    }

    #[test]
    fn digest_counts_extra_questions() {
        let q = vec![
            json!({ "question": "A?", "options": [] }),
            json!({ "question": "B?" }),
        ];
        assert_eq!(digest(&q), "A? +1 more");
    }
}
