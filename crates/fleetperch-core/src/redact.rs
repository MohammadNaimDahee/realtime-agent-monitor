//! Secret redaction applied to every event before it is stored, broadcast or notified.
//! Errs on the side of masking: a false positive costs a few characters, a miss leaks a key.

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const MASK: &str = "[REDACTED]";

struct Patterns {
    /// Whole-match secrets (the full match is replaced).
    whole: Vec<Regex>,
    /// `key = value` style: group 1 is kept, group 2 (the value) is masked.
    keyed: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let whole = [
            // Private key blocks.
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            // Anthropic / OpenAI style keys.
            r"\bsk-(?:ant-)?[A-Za-z0-9_\-]{20,}",
            // GitHub tokens.
            r"\bgh[pousr]_[A-Za-z0-9]{30,}",
            r"\bgithub_pat_[A-Za-z0-9_]{40,}",
            // AWS access key id.
            r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
            // Google API key.
            r"\bAIza[0-9A-Za-z_\-]{35}\b",
            // Slack tokens.
            r"\bxox[abposr]-[A-Za-z0-9-]{10,}",
            // Stripe live/test secret keys.
            r"\b[rs]k_(?:live|test)_[A-Za-z0-9]{16,}",
            // JWTs.
            r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
            // Bearer tokens in headers.
            r"(?i)\bbearer\s+[A-Za-z0-9._~+/\-]{20,}=*",
            // Credentials embedded in URLs.
            r"(?i)\b[a-z][a-z0-9+.\-]*://[^\s/:@]+:[^\s/@]+@",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("valid redaction regex"))
        .collect();
        let keyed = Regex::new(
            r#"(?i)(\b[A-Z0-9_]*(?:API[_-]?KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE[_-]?KEY|ACCESS[_-]?KEY|CLIENT[_-]?SECRET)[A-Z0-9_]*["']?\s*[:=]\s*["']?)([^\s"',;]{6,})"#,
        )
        .expect("valid keyed regex");
        Patterns { whole, keyed }
    })
}

/// Redact secrets in a string.
pub fn redact_str(input: &str) -> String {
    let p = patterns();
    let mut out = std::borrow::Cow::Borrowed(input);
    for re in &p.whole {
        if re.is_match(&out) {
            out = std::borrow::Cow::Owned(re.replace_all(&out, MASK).into_owned());
        }
    }
    if p.keyed.is_match(&out) {
        out = std::borrow::Cow::Owned(
            p.keyed
                .replace_all(&out, |c: &regex::Captures| {
                    if c[2].starts_with('[') || c[2].starts_with('$') || c[2].starts_with('<') {
                        // Placeholders / env references like ${API_KEY}, <token>: keep.
                        c[0].to_string()
                    } else {
                        format!("{}{}", &c[1], MASK)
                    }
                })
                .into_owned(),
        );
    }
    out.into_owned()
}

/// Redact secrets in every string inside a JSON value, in place.
pub fn redact_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            let r = redact_str(s);
            if r != *s {
                *s = r;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact_value),
        Value::Object(o) => o.values_mut().for_each(redact_value),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_known_key_formats() {
        let cases = [
            "export ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstuvwxyz012345",
            "token ghp_abcdefghijklmnopqrstuvwxyz0123456789AB",
            "aws AKIAABCDEFGHIJKLMNOP",
            "curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456'",
            "postgres://admin:hunter2pass@db.example.com/app",
            "DB_PASSWORD=correcthorsebattery",
        ];
        for c in cases {
            let r = redact_str(c);
            assert!(r.contains(MASK), "not redacted: {c} -> {r}");
        }
        assert!(!redact_str(cases[0]).contains("abcdefghijklmnop"));
        assert!(!redact_str(cases[5]).contains("correcthorse"));
    }

    #[test]
    fn leaves_normal_text_and_placeholders() {
        for c in [
            "cargo test --workspace",
            "let token_count = 5;",
            "API_KEY=${API_KEY}",
            "the password field is required",
        ] {
            assert_eq!(redact_str(c), c);
        }
    }

    #[test]
    fn redacts_nested_json() {
        let mut v = serde_json::json!({"a": ["x", {"cmd": "SECRET_TOKEN=abcdef123456"}]});
        redact_value(&mut v);
        assert_eq!(v["a"][1]["cmd"], format!("SECRET_TOKEN={MASK}"));
    }
}
