//! FleetPerch core: the normalized event model shared by every agent adapter,
//! the SQLite store, secret redaction and the attention rules engine.

pub mod brand;
pub mod question;
pub mod redact;
pub mod rules;
pub mod schema;
pub mod scope;
pub mod store;
pub mod summary;

pub use schema::*;

/// Current time in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Parse an RFC 3339 timestamp (as written by agents) into epoch milliseconds.
pub fn parse_ts(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// Stable 64-bit FNV-1a hash, used for deterministic IDs when a source record has none.
pub fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Truncate to at most `max` characters (not bytes), appending an ellipsis when cut.
pub fn truncate_chars(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i >= max {
            out.push('…');
            return out;
        }
        out.push(c);
    }
    out
}
