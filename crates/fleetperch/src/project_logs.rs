//! Agent logs that live inside each project instead of under one root (Aider's
//! `.aider.chat.history.md`). They are found by looking in known project folders:
//!
//! - the working folders of sessions FleetPerch already recorded (any agent), and the git
//!   root above each (Aider writes its history at the git root);
//! - folders the user added with `fleetperch project-dirs add <dir>`, and the folders directly
//!   inside them (so adding `~/code` covers every repository in it);
//! - the home folder (Aider started outside any repository).
//!
//! Candidate files are polled (a `stat` each, every couple of seconds) rather than watched:
//! watching whole repositories would wake FleetPerch on every build output.

use crate::tailer;
use anyhow::Result;
use fleetperch_adapters::Adapter;
use fleetperch_core::store::Store;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Setting holding the folders added with `fleetperch project-dirs`.
pub const DIRS_KEY: &str = "project_dirs";
/// Session folders considered (most recently active first).
const MAX_SESSION_DIRS: i64 = 500;
/// Children listed per added folder.
const MAX_CHILDREN: usize = 1_000;
/// How often the list of folders is rebuilt.
const REFRESH: Duration = Duration::from_secs(30);

/// The folders added by the user.
pub fn configured(store: &Store) -> Vec<PathBuf> {
    store
        .setting::<Vec<String>>(DIRS_KEY)
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

/// The nearest folder at or above `dir` that holds `.git`, stopping at the home folder.
fn git_root(dir: &Path, home: Option<&Path>) -> Option<PathBuf> {
    for d in dir.ancestors().take(32) {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        if Some(d) == home {
            break;
        }
    }
    None
}

/// Pure apart from filesystem lookups (tested): every folder to look in, canonical and unique.
pub fn candidate_dirs(cwds: &[String], added: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let mut out = BTreeSet::new();
    let mut add = |p: &Path| {
        if let Ok(c) = std::fs::canonicalize(p) {
            if c.is_dir() {
                out.insert(c);
            }
        }
    };
    for cwd in cwds {
        let dir = Path::new(cwd);
        add(dir);
        if let Some(root) = git_root(dir, home) {
            add(&root);
        }
    }
    for dir in added {
        add(dir);
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten().take(MAX_CHILDREN) {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    add(&e.path());
                }
            }
        }
    }
    if let Some(h) = home {
        add(h);
    }
    out.into_iter().collect()
}

/// Existing log files of `adapter` in `dirs`.
pub fn log_files(adapter: &dyn Adapter, dirs: &[PathBuf]) -> Vec<PathBuf> {
    let names = adapter.project_log_names();
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .filter(|p| p.is_file())
        .collect()
}

/// Rebuild the folder list from the store.
fn discover(store: &Mutex<Store>) -> Result<Vec<PathBuf>> {
    let (cwds, added) = {
        let st = tailer::lock(store);
        (st.session_cwds(MAX_SESSION_DIRS)?, configured(&st))
    };
    let home = dirs::home_dir();
    Ok(candidate_dirs(&cwds, &added, home.as_deref()))
}

/// Remembers what each candidate file looked like, and reports the ones that changed.
pub struct Poller {
    dirs: Vec<PathBuf>,
    refreshed: Option<Instant>,
    seen: HashMap<PathBuf, (u64, Option<SystemTime>)>,
    /// Files not modified within this window are skipped until they change.
    first_window: Duration,
}

impl Poller {
    pub fn new(first_window: Duration) -> Self {
        Self {
            dirs: Vec::new(),
            refreshed: None,
            seen: HashMap::new(),
            first_window,
        }
    }

    /// Log files (with their adapter's index) that are new and recent, or changed since the
    /// last call. Agents for which `monitored` is false are skipped (and not remembered, so
    /// they catch up once switched back on). Blocking: run it off the async runtime.
    pub fn poll(
        &mut self,
        store: &Mutex<Store>,
        adapters: &[Box<dyn Adapter>],
        monitored: impl Fn(&str) -> bool,
    ) -> Vec<(usize, PathBuf)> {
        if self.refreshed.is_none_or(|t| t.elapsed() >= REFRESH) {
            match discover(store) {
                Ok(d) => self.dirs = d,
                Err(e) => tracing::warn!("finding project folders: {e:#}"),
            }
            self.refreshed = Some(Instant::now());
        }
        let cutoff = SystemTime::now().checked_sub(self.first_window);
        let mut changed = Vec::new();
        for (i, a) in adapters.iter().enumerate() {
            if a.project_log_names().is_empty() || !monitored(a.id()) {
                continue;
            }
            for f in log_files(a.as_ref(), &self.dirs) {
                let Ok(meta) = std::fs::metadata(&f) else {
                    continue;
                };
                let now = (meta.len(), meta.modified().ok());
                match self.seen.insert(f.clone(), now) {
                    Some(before) if before == now => {}
                    Some(_) => changed.push((i, f)),
                    None => {
                        let recent = match (now.1, cutoff) {
                            (Some(m), Some(c)) => m >= c,
                            _ => true,
                        };
                        if recent {
                            changed.push((i, f));
                        }
                    }
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_git_roots_added_folders_and_their_children() {
        let base = std::env::temp_dir().join(format!("fp-projects-{}", std::process::id()));
        let repo = base.join("code").join("repo");
        let sub = repo.join("src");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let other = base.join("code").join("other");
        std::fs::create_dir_all(&other).unwrap();

        let canon = |p: &Path| std::fs::canonicalize(p).unwrap();
        let dirs = candidate_dirs(
            &[sub.to_string_lossy().into_owned(), "/no/such/dir".into()],
            &[],
            Some(&base),
        );
        assert!(dirs.contains(&canon(&sub)));
        assert!(dirs.contains(&canon(&repo)), "git root of a session folder");
        assert!(!dirs.contains(&canon(&other)));

        let dirs = candidate_dirs(&[], &[base.join("code")], None);
        assert!(dirs.contains(&canon(&other)), "child of an added folder");
        assert!(dirs.contains(&canon(&repo)));

        let adapter = fleetperch_adapters::aider::Aider;
        std::fs::write(repo.join(".aider.chat.history.md"), "").unwrap();
        assert_eq!(
            log_files(&adapter, &dirs),
            vec![canon(&repo).join(".aider.chat.history.md")]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn poller_reports_new_and_changed_files_once() {
        let base = std::env::temp_dir().join(format!("fp-poll-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join(".aider.chat.history.md");
        std::fs::write(&file, "a\n").unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store
            .set_setting(DIRS_KEY, &vec![base.to_string_lossy().into_owned()])
            .unwrap();
        let store = Mutex::new(store);
        let adapters = fleetperch_adapters::all();
        let mut p = Poller::new(Duration::from_secs(3600));
        assert_eq!(
            p.poll(&store, &adapters, |_| true).len(),
            1,
            "new and recent"
        );
        assert!(p.poll(&store, &adapters, |_| true).is_empty(), "unchanged");
        std::fs::write(&file, "a\nbb\n").unwrap();
        assert_eq!(p.poll(&store, &adapters, |_| true).len(), 1, "grew");
        let _ = std::fs::remove_dir_all(&base);
    }
}
