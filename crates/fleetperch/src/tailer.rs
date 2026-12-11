//! Tails agent session logs. Byte offsets and per-file parser context are persisted in the
//! store, so restarts resume exactly where they left off. Only complete lines are parsed.

use fleetperch_adapters::Adapter;
use fleetperch_core::store::{IngestOutcome, Store};
use fleetperch_core::{now_ms, Batch};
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

/// Which adapter owns a path: by root prefix and file pattern, or by file name for agents that
/// keep their log in each project folder.
pub fn owner<'a>(adapters: &'a [Box<dyn Adapter>], path: &Path) -> Option<&'a dyn Adapter> {
    adapters
        .iter()
        .find(|a| {
            a.is_log_file(path)
                && (a.log_roots().iter().any(|r| path.starts_with(r))
                    || path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| a.project_log_names().contains(&n)))
        })
        .map(|b| b.as_ref())
}

/// Read new complete lines of `path` and ingest them. Returns everything that changed.
/// `since` (epoch ms) is the start of the import window, for adapters that skip old sessions
/// inside a file they read for the first time (see [`Adapter::initial_context`]).
pub fn process_file(
    store: &Mutex<Store>,
    adapter: &dyn Adapter,
    path: &Path,
    since: Option<i64>,
) -> anyhow::Result<IngestOutcome> {
    let key = path.to_string_lossy().into_owned();
    let mut total = IngestOutcome::default();
    loop {
        let (mut offset, mut ctx) = lock(store)
            .tail_state(&key)?
            .unwrap_or_else(|| (0, adapter.initial_context(since)));
        let mut f = match File::open(path) {
            Ok(f) => f,
            Err(_) => return Ok(total), // deleted/rotated meanwhile
        };
        let len = f.metadata()?.len();
        if len < offset {
            // Truncated or replaced: start over (IDs are deterministic, so no duplicates).
            offset = 0;
            ctx = adapter.initial_context(since);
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
        // Every line up to the last newline, blank ones included (they separate paragraphs in
        // markdown logs; JSONL adapters skip them).
        for raw in buf[..last_nl].split(|&b| b == b'\n') {
            if raw.len() > MAX_LINE {
                continue;
            }
            let Ok(line) = std::str::from_utf8(raw) else {
                continue;
            };
            batch.extend(adapter.parse_line(path, line.trim_end_matches('\r'), &mut ctx));
        }
        batch.extend(adapter.end_of_read(path, &mut ctx));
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

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_adapters::copilot::Copilot;
    use std::io::Write;

    const SID: &str = "33333333-3333-4333-8333-333333333333";

    fn fixture() -> Vec<u8> {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/copilot/session-state")
            .join(SID)
            .join("events.jsonl");
        std::fs::read(p).unwrap()
    }

    /// Tail `bytes` written in pieces of `chunk` bytes; return the stored event ids in order.
    fn tail_in_chunks(bytes: &[u8], chunk: usize, tag: &str) -> Vec<String> {
        let root = std::env::temp_dir().join(format!("fp-tail-{}-{tag}", std::process::id()));
        let file = root.join(SID).join("events.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&file);
        let adapter = Copilot {
            root: Some(root.clone()),
        };
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let mut ids = Vec::new();
        let mut out = std::fs::File::create(&file).unwrap();
        assert_eq!(scan(&adapter, None), vec![file.clone()]);
        assert!(owner(
            &[Box::new(Copilot {
                root: Some(root.clone())
            }) as Box<dyn Adapter>],
            &file
        )
        .is_some());
        for piece in bytes.chunks(chunk) {
            out.write_all(piece).unwrap();
            out.flush().unwrap();
            let got = process_file(&store, &adapter, &file, None).unwrap();
            ids.extend(got.events.into_iter().map(|e| e.id));
        }
        let _ = std::fs::remove_dir_all(&root);
        ids
    }

    #[test]
    fn chunked_tailing_equals_whole_file_and_waits_for_partial_lines() {
        let bytes = fixture();
        let whole = tail_in_chunks(&bytes, bytes.len(), "whole");
        assert!(whole.len() > 20);
        for chunk in [1, 7, 64, 333] {
            assert_eq!(
                tail_in_chunks(&bytes, chunk, &chunk.to_string()),
                whole,
                "chunk size {chunk}"
            );
        }
    }

    /// Aider's history lives in a project folder; tail it in pieces. Event ids match a whole
    /// read, except the end-of-turn reports, which depend on when the writes paused.
    fn tail_aider_in_chunks(bytes: &[u8], chunk: usize) -> Vec<String> {
        use fleetperch_adapters::aider::{Aider, HISTORY_FILE};
        // One path for every chunk size: the path is part of the session id.
        let dir = std::env::temp_dir().join(format!("fp-tail-aider-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(HISTORY_FILE);
        let mut out = std::fs::File::create(&file).unwrap();
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(Aider)];
        assert!(owner(&adapters, &file).is_some(), "owned by file name");
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let mut ids = Vec::new();
        for piece in bytes.chunks(chunk) {
            out.write_all(piece).unwrap();
            out.flush().unwrap();
            let got = process_file(&store, &Aider, &file, None).unwrap();
            ids.extend(
                got.events
                    .into_iter()
                    .filter(|e| e.kind != fleetperch_core::EventKind::Idle)
                    .map(|e| e.id),
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
        ids
    }

    #[test]
    fn aider_chunked_tailing_equals_whole_file() {
        let bytes = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/aider/.aider.chat.history.md"),
        )
        .unwrap();
        let whole = tail_aider_in_chunks(&bytes, bytes.len());
        assert!(whole.len() > 12);
        for chunk in [1, 5, 64, 300] {
            assert_eq!(
                tail_aider_in_chunks(&bytes, chunk),
                whole,
                "chunk size {chunk}"
            );
        }
    }
}
