//! Safe replacement of files FleetPerch writes on the user's behalf, including other tools'
//! configuration (`~/.claude/settings.json`, `~/.gemini/settings.json`, `~/.cursor/hooks.json`,
//! Copilot's hooks file, the OpenCode plugin).
//!
//! [`write_atomic`] writes a uniquely named temporary file in the same directory, flushes it to
//! disk, then renames it over the target, so readers see either the old or the new file, never
//! a torn one. The original file's permissions are kept (a `0600` settings file stays `0600`),
//! and a symlinked file (dotfiles managers) is replaced at its target, so the link survives.

use anyhow::{Context, Result};
use fleetperch_core::brand;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Symlink hops followed before giving up (the same limit as most kernels).
const MAX_LINKS: usize = 40;

/// The file a path finally refers to: symlinks followed (even dangling ones, so a link to a file
/// not created yet is still honored). Paths that are not links are returned as they are.
pub fn resolve_symlinks(path: &Path) -> Result<PathBuf> {
    let mut p = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => {
                let target = std::fs::read_link(&p)
                    .with_context(|| format!("reading the link {}", p.display()))?;
                p = if target.is_absolute() {
                    target
                } else {
                    p.parent().unwrap_or_else(|| Path::new("")).join(target)
                };
            }
            _ => return Ok(p),
        }
    }
    anyhow::bail!("too many levels of symbolic links at {}", path.display())
}

/// Prefix of the temporary files [`write_atomic`] creates next to `file_name`, so callers that
/// own a directory can recognize (and clean up) leftovers of an interrupted write.
pub fn tmp_prefix(file_name: &str) -> String {
    format!(".{file_name}.{}-tmp", brand::BIN)
}

fn tmp_path(dir: &Path, file_name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(
        "{}-{}-{n}",
        tmp_prefix(file_name),
        std::process::id()
    ))
}

/// Replace `path` with `bytes` atomically (see the module docs). Creates missing parent
/// directories. A new file gets the default permissions; an existing one keeps its own.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let target = resolve_symlinks(path)?;
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let file_name = target
        .file_name()
        .with_context(|| format!("{} is not a file path", target.display()))?
        .to_string_lossy()
        .into_owned();
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    let tmp = tmp_path(dir, &file_name);
    let written = write_new(&tmp, bytes, perms.as_ref()).and_then(|()| {
        std::fs::rename(&tmp, &target).with_context(|| format!("replacing {}", target.display()))
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_dir(dir);
    Ok(())
}

/// Create `path` (which must not exist), write and flush it, with `perms` when given.
fn write_new(path: &Path, bytes: &[u8], perms: Option<&std::fs::Permissions>) -> Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if let Some(p) = perms {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // Created with the original mode (never wider), so the content is never readable by
        // anyone the original file did not allow.
        opts.mode(p.mode() & 0o777);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .with_context(|| format!("writing {}", path.display()))?;
    if let Some(p) = perms {
        // The umask may have narrowed the mode at creation: set it exactly. (After writing: on
        // Windows a read-only original would otherwise make the write fail.)
        f.set_permissions(p.clone())
            .with_context(|| format!("setting permissions of {}", path.display()))?;
    }
    Ok(())
}

/// Make the rename itself durable (best effort; not possible on Windows).
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Write a new file readable only by the user (`0600` on Unix), failing if it exists.
pub fn write_private_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fp-fsutil-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn replaces_and_creates_without_leftovers() {
        let d = temp("basic");
        let f = d.join("a").join("settings.json");
        write_atomic(&f, b"one").unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(f.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temporary files left: {names:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_writes_through_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("perms");
        let real = d.join("dotfiles").join("settings.json");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, b"{}").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.join("settings.json");
        std::os::unix::fs::symlink("dotfiles/settings.json", &link).unwrap();

        write_atomic(&link, b"{\"a\":1}").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link is kept"
        );
        assert_eq!(std::fs::read(&real).unwrap(), b"{\"a\":1}");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        // A wider mode is kept as it was, too.
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&real, b"x").unwrap();
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);

        let backup = d.join("backup");
        write_private_new(&backup, b"b").unwrap();
        let mode = std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(
            write_private_new(&backup, b"b").is_err(),
            "never overwrites"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_are_an_error() {
        let d = temp("loop");
        std::os::unix::fs::symlink("b", d.join("a")).unwrap();
        std::os::unix::fs::symlink("a", d.join("b")).unwrap();
        assert!(write_atomic(&d.join("a"), b"x").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
