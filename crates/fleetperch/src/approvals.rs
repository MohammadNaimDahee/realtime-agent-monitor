//! Answer an agent's permission prompts from the dashboard.
//!
//! Claude Code runs our `PermissionRequest` hook when it is about to ask the user for
//! permission. The hook forwards the request to the daemon and waits on the HTTP response.
//! The daemon parks it here until the user decides in the dashboard, the wait runs out, or the
//! session moves on (answered in the terminal). Only a decision the user made produces output:
//! every other path returns nothing, so Claude Code falls back to its own prompt. Nothing is
//! ever allowed automatically.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::oneshot;

/// Settings key for [`ApprovalPrefs`].
pub const PREFS_KEY: &str = "approvals.prefs";

/// Tools whose prompt is a question for the user, not a permission: answering them needs the
/// user's own input, so they are always left to the terminal.
/// (`AskUserQuestion` is answered through its own `PreToolUse` hook instead.)
const NOT_REMOTE: &[&str] = &[ASK_TOOL, "ExitPlanMode"];

pub use fleetperch_adapters::claude_code::ASK_TOOL;

/// Allowed wait times, in seconds (the hook itself is registered with a longer timeout).
pub const WAIT_CHOICES: &[u32] = &[30, 60, 120, 300];

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct ApprovalPrefs {
    /// Hold permission prompts for an answer from the dashboard.
    pub enabled: bool,
    /// How long to wait before handing the prompt back to the terminal.
    pub wait_secs: u32,
}

impl Default for ApprovalPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            wait_secs: 120,
        }
    }
}

impl ApprovalPrefs {
    pub fn wait_secs(&self) -> u32 {
        // Stay inside the choices even if the stored value was edited by hand.
        if WAIT_CHOICES.contains(&self.wait_secs) {
            self.wait_secs
        } else {
            120
        }
    }
}

/// What the user decided.
#[derive(Debug, Clone)]
pub enum Decision {
    /// Allow, optionally adding one of the rules Claude Code suggested ("always allow").
    Allow {
        rule: Option<Value>,
    },
    Deny {
        message: String,
    },
    /// Answers to an `AskUserQuestion` prompt: question text → chosen label(s) or own words.
    Answer {
        answers: serde_json::Map<String, Value>,
    },
}

impl Decision {
    /// The hook's stdout. `input` is the tool input Claude Code sent with the prompt.
    pub fn claude_output(&self, input: &Value) -> Value {
        let decision = match self {
            Decision::Allow { rule: None } => json!({ "behavior": "allow" }),
            Decision::Allow { rule: Some(r) } => {
                json!({ "behavior": "allow", "updatedPermissions": [r] })
            }
            Decision::Deny { message } => json!({ "behavior": "deny", "message": message }),
            Decision::Answer { answers } => {
                // Documented PreToolUse protocol: echo the whole input back and add `answers`.
                let mut updated = input.clone();
                if let Some(o) = updated.as_object_mut() {
                    o.insert("answers".into(), Value::Object(answers.clone()));
                }
                return json!({ "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "allow",
                    "permissionDecisionReason": format!("Answered in {}", fleetperch_core::brand::NAME),
                    "updatedInput": updated,
                } });
            }
        };
        json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
    }
}

/// A permission prompt waiting for an answer, as the dashboard sees it.
#[derive(Debug, Clone, Serialize)]
pub struct PendingView {
    /// The id of the `permission_request` event (and of its attention item).
    pub id: String,
    pub session_id: String,
    pub agent: String,
    pub tool: String,
    pub input: Value,
    /// Claude Code's suggested "always allow" rules, offered as extra buttons.
    pub suggestions: Vec<Value>,
    /// Set when the call comes from a subagent.
    pub subagent: Option<String>,
    pub created: i64,
    /// When the prompt goes back to the terminal.
    pub expires: i64,
}

struct Pending {
    view: PendingView,
    tx: oneshot::Sender<Decision>,
}

#[derive(Default)]
pub struct Approvals {
    pending: Mutex<HashMap<String, Pending>>,
}

impl Approvals {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Park a prompt; the receiver resolves when the user decides (or errors when cancelled).
    pub fn park(&self, view: PendingView) -> oneshot::Receiver<Decision> {
        let (tx, rx) = oneshot::channel();
        self.lock().insert(view.id.clone(), Pending { view, tx });
        rx
    }

    pub fn list(&self) -> Vec<PendingView> {
        let mut v: Vec<PendingView> = self.lock().values().map(|p| p.view.clone()).collect();
        v.sort_by_key(|p| p.created);
        v
    }

    pub fn has_session(&self, session_id: &str) -> bool {
        self.lock()
            .values()
            .any(|p| p.view.session_id == session_id)
    }

    /// Hand a decision to the waiting hook. `None` when the prompt is no longer waiting.
    pub fn decide(&self, id: &str, d: Decision) -> Option<PendingView> {
        let p = self.lock().remove(id)?;
        let view = p.view.clone();
        // The hook may have given up a moment ago; then the terminal prompt is showing.
        p.tx.send(d).ok().map(|()| view)
    }

    /// Forget a prompt (timed out, or answered elsewhere); its hook returns no decision.
    pub fn drop_one(&self, id: &str) {
        self.lock().remove(id);
    }

    /// The session moved on after `ts` (tool ran, new prompt, turn ended): any prompt parked
    /// before that was answered in the terminal. Returns the ids dropped.
    pub fn session_moved_on(&self, session_id: &str, ts: i64) -> Vec<String> {
        let mut map = self.lock();
        let ids: Vec<String> = map
            .values()
            .filter(|p| p.view.session_id == session_id && ts > p.view.created)
            .map(|p| p.view.id.clone())
            .collect();
        for id in &ids {
            map.remove(id);
        }
        ids
    }
}

/// Whether this hook payload is a prompt the dashboard can answer.
pub fn answerable(payload: &Value) -> bool {
    payload.get("hook_event_name").and_then(Value::as_str) == Some("PermissionRequest")
        && payload
            .get("tool_name")
            .and_then(Value::as_str)
            .is_some_and(|t| !NOT_REMOTE.contains(&t))
}

/// Whether this hook payload is a question the dashboard can answer (Claude Code runs our
/// `PreToolUse` hook for `AskUserQuestion` before it shows the question).
pub fn answerable_question(payload: &Value) -> bool {
    payload.get("hook_event_name").and_then(Value::as_str) == Some("PreToolUse")
        && payload.get("tool_name").and_then(Value::as_str) == Some(ASK_TOOL)
        && payload
            .get("tool_input")
            .and_then(|i| i.get("questions"))
            .and_then(Value::as_array)
            .is_some_and(|q| !q.is_empty())
}

/// Check the dashboard's answers against the questions: every question answered, nothing else,
/// each answer non-empty. Returns the answers map Claude Code expects, or `None`.
pub fn validate_answers(input: &Value, answers: &Value) -> Option<serde_json::Map<String, Value>> {
    let questions = input.get("questions")?.as_array()?;
    let given = answers.as_object()?;
    let mut out = serde_json::Map::new();
    for q in questions {
        let text = q.get("question")?.as_str()?;
        let a = given.get(text)?.as_str()?.trim();
        if a.is_empty() || a.chars().count() > 2000 {
            return None;
        }
        out.insert(text.to_owned(), json!(a));
    }
    (out.len() == given.len()).then_some(out)
}

/// The suggested permission rules in a `PermissionRequest` payload (Claude Code's
/// `permission_suggestions`), kept only when they have the documented shape.
pub fn suggestions(payload: &Value) -> Vec<Value> {
    payload
        .get("permission_suggestions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|s| s.get("type").and_then(Value::as_str).is_some())
                .take(4)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(id: &str, session: &str, created: i64) -> PendingView {
        PendingView {
            id: id.into(),
            session_id: session.into(),
            agent: "claude-code".into(),
            tool: "Bash".into(),
            input: json!({ "command": "ls" }),
            suggestions: vec![],
            subagent: None,
            created,
            expires: created + 1000,
        }
    }

    #[test]
    fn outputs_match_claude_code_hook_protocol() {
        let allow = Decision::Allow { rule: None }.claude_output(&Value::Null);
        assert_eq!(
            allow["hookSpecificOutput"]["hookEventName"],
            "PermissionRequest"
        );
        assert_eq!(allow["hookSpecificOutput"]["decision"]["behavior"], "allow");
        let rule = json!({ "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm test" }], "behavior": "allow", "destination": "localSettings" });
        let always = Decision::Allow {
            rule: Some(rule.clone()),
        }
        .claude_output(&Value::Null);
        assert_eq!(
            always["hookSpecificOutput"]["decision"]["updatedPermissions"][0],
            rule
        );
        let deny = Decision::Deny {
            message: "no".into(),
        }
        .claude_output(&Value::Null);
        assert_eq!(deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(deny["hookSpecificOutput"]["decision"]["message"], "no");
    }

    #[test]
    fn answers_echo_the_questions_back() {
        let input = json!({ "questions": [
            { "question": "Which DB?", "header": "DB", "options": [{ "label": "Postgres" }], "multiSelect": false },
            { "question": "Tests?", "options": [{ "label": "Yes" }, { "label": "No" }] }
        ] });
        let answers = validate_answers(
            &input,
            &json!({ "Which DB?": "Postgres", "Tests?": " my own words " }),
        )
        .unwrap();
        let out = Decision::Answer { answers }.claude_output(&input);
        let h = &out["hookSpecificOutput"];
        assert_eq!(h["hookEventName"], "PreToolUse");
        assert_eq!(h["permissionDecision"], "allow");
        assert_eq!(h["updatedInput"]["questions"], input["questions"]);
        assert_eq!(h["updatedInput"]["answers"]["Tests?"], "my own words");

        assert!(validate_answers(&input, &json!({ "Which DB?": "Postgres" })).is_none());
        assert!(validate_answers(&input, &json!({ "Which DB?": "x", "Tests?": "" })).is_none());
        assert!(validate_answers(
            &input,
            &json!({ "Which DB?": "x", "Tests?": "y", "z": "w" })
        )
        .is_none());
        assert!(answerable_question(
            &json!({ "hook_event_name": "PreToolUse",
            "tool_name": "AskUserQuestion", "tool_input": input })
        ));
        assert!(!answerable_question(
            &json!({ "hook_event_name": "PreToolUse",
            "tool_name": "Bash", "tool_input": input })
        ));
    }

    #[test]
    fn only_permission_prompts_for_real_tools_are_answerable() {
        assert!(answerable(
            &json!({ "hook_event_name": "PermissionRequest", "tool_name": "Bash" })
        ));
        assert!(!answerable(
            &json!({ "hook_event_name": "PermissionRequest", "tool_name": "AskUserQuestion" })
        ));
        assert!(!answerable(
            &json!({ "hook_event_name": "Notification", "tool_name": "Bash" })
        ));
    }

    #[tokio::test]
    async fn decide_reaches_the_waiting_hook_once() {
        let a = Approvals::default();
        let rx = a.park(view("e1", "s1", 10));
        assert_eq!(a.list().len(), 1);
        assert!(a
            .decide(
                "e1",
                Decision::Deny {
                    message: "x".into()
                }
            )
            .is_some());
        assert!(matches!(rx.await, Ok(Decision::Deny { .. })));
        assert!(a.decide("e1", Decision::Allow { rule: None }).is_none());
    }

    #[tokio::test]
    async fn terminal_answer_cancels_only_older_prompts_of_that_session() {
        let a = Approvals::default();
        let rx1 = a.park(view("e1", "s1", 10));
        let _rx2 = a.park(view("e2", "s2", 10));
        let _rx3 = a.park(view("e3", "s1", 50));
        assert_eq!(a.session_moved_on("s1", 20), vec!["e1".to_owned()]);
        assert!(rx1.await.is_err(), "hook gets no decision");
        assert_eq!(a.list().len(), 2);
    }

    #[test]
    fn wait_falls_back_to_a_known_choice() {
        let p = ApprovalPrefs {
            enabled: true,
            wait_secs: 9999,
        };
        assert_eq!(p.wait_secs(), 120);
    }
}
