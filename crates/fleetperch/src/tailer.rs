//! Tails agent session logs. Byte offsets and per-file parser context are persisted in the
//! store, so restarts resume exactly where they left off. Only complete lines are parsed.

use fleetperch_adapters::Adapter;
use fleetperch_core::store::{IngestOutcome, Store};
use fleetperch_core::{now_ms, Batch};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Max bytes read per pass, so one huge file cannot starve the others.
const CHUNK: u64 = 4 * 1024 * 1024;
/// A single line longer than this is skipped (protects memory against corrupt files).
const MAX_LINE: usize = 16 * 1024 * 1024;

/// Recursively list log files of an adapter modified within `max_age`.
pub fn scan(adapter: &dyn Adapter, max_age: Option<Duration>) -> Vec<PathBuf> {
    let cutoff = max_age.and_then(|a| SystemTime::now().checked_sub(a));
    let mut out = Vec::new();
    for root in adapter.log_roots() {
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                let p = entry.path();
                if ft.is_dir() {
                    stack.push(p);
                } else if ft.is_file() && adapter.is_log_file(&p) {
                    let fresh = match cutoff {
                        None => true,
                        Some(c) => entry
                            .metadata()
                            .and_then(|m| m.modified())
                            .map(|m| m >= c)
                            .unwrap_or(false),
                    };
                    if fresh {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

/// Which adapter owns a path (by root prefix and file pattern).
pub fn owner<'a>(adapters: &'a [Box<dyn Adapter>], path: &Path) -> Option<&'a dyn Adapter> {
    adapters
        .iter()
        .find(|a| a.is_log_file(path) && a.log_roots().iter().any(|r| path.starts_with(r)))
        .map(|b| b.as_ref())
}

/// Read new complete lines of `path` and ingest them. Returns everything that changed.
pub fn process_file(
    store: &Mutex<Store>,
    adapter: &dyn Adapter,
    path: &Path,
) -> anyhow::Result<IngestOutcome> {
    let key = path.to_string_lossy().into_owned();
    let mut total = IngestOutcome::default();
    loop {
        let (mut offset, mut ctx) = lock(store).tail_state(&key)?.unwrap_or((0, Value::Null));
        let mut f = match File::open(path) {
            Ok(f) => f,
            Err(_) => return Ok(total), // deleted/rotated meanwhile
        };
        let len = f.metadata()?.len();
        if len < offset {
            // Truncated or replaced: start over (IDs are deterministic, so no duplicates).
            offset = 0;
            ctx = Value::Null;
        }
        if len == offset {
            return Ok(total);
        }
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::with_capacity((len - offset).min(CHUNK) as usize);
        f.by_ref().take(CHUNK).read_to_end(&mut buf)?;

        let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else {
            if buf.len() >= MAX_LINE {
                // Pathological line with no newline: skip past it.
                lock(store).set_tail_state(
                    &key,
                    adapter.id(),
                    offset + buf.len() as u64,
                    &ctx,
                    now_ms(),
                )?;
                continue;
            }
            return Ok(total); // partial line: wait for the rest
        };
        let complete = &buf[..=last_nl];
        let mut batch = Batch::default();
        for raw in complete.split(|&b| b == b'\n') {
            if raw.is_empty() || raw.len() > MAX_LINE {
                continue;
            }
            let Ok(line) = std::str::from_utf8(raw) else {
                continue;
            };
            batch.extend(adapter.parse_line(path, line.trim_end_matches('\r'), &mut ctx));
        }
        let new_offset = offset + complete.len() as u64;
        {
            let mut st = lock(store);
            let out = st.ingest(batch, now_ms())?;
            st.set_tail_state(&key, adapter.id(), new_offset, &ctx, now_ms())?;
            total.events.extend(out.events);
            total.attention.extend(out.attention);
            for s in out.sessions {
                if let Some(existing) = total.sessions.iter_mut().find(|x| x.id == s.id) {
                    *existing = s;
                } else {
                    total.sessions.push(s);
                }
            }
        }
        if new_offset >= len {
            return Ok(total);
        }
    }
}

pub fn lock(store: &Mutex<Store>) -> std::sync::MutexGuard<'_, Store> {
    // A panic while holding the lock leaves the SQLite connection usable; recover.
    store.lock().unwrap_or_else(|e| e.into_inner())
}
