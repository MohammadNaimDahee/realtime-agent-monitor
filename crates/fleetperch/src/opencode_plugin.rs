//! The FleetPerch plugin for OpenCode (`integrations/opencode-plugin/`): install, update check
//! and removal, with consent.
//!
//! OpenCode loads every directory under its global `plugins/` directory
//! (`~/.config/opencode/plugins/<name>/index.js`), so installing means adding one directory of
//! our own files: no OpenCode config file is edited. Each file is written atomically, the entry
//! file last, so OpenCode never loads a half-written plugin. A directory FleetPerch did not
//! write is never touched, and `uninstall` removes only our files.

use crate::init::confirm;
use anyhow::{Context, Result};
use fleetperch_adapters::opencode::{self, OpenCode};
use fleetperch_adapters::Adapter;
use fleetperch_core::brand;
use std::path::{Path, PathBuf};

const ENTRY: &str = "index.js";
/// Plugin files, the entry file last (it imports the others).
const FILES: &[(&str, &str)] = &[
    (
        "forwarder.js",
        include_str!(concat!(env!("FLEETPERCH_OPENCODE_PLUGIN"), "/forwarder.js")),
    ),
    (
        ENTRY,
        include_str!(concat!(env!("FLEETPERCH_OPENCODE_PLUGIN"), "/index.js")),
    ),
];

#[derive(Debug, PartialEq, Eq)]
enum State {
    Absent,
    Current,
    Outdated,
    /// Something we did not write lives at our path.
    Foreign,
}

/// The line in the entry file that marks the plugin as ours.
fn marker() -> String {
    format!("Managed by `{} init`", brand::BIN)
}

fn plugin_dir() -> Option<PathBuf> {
    opencode::config_dir().map(|d| d.join("plugins").join(opencode::PLUGIN_DIR))
}

/// Whether a file name is one of our temporary copies of plugin file `file`.
fn is_tmp_of(name: &str, file: &str) -> bool {
    name.starts_with(&crate::fsutil::tmp_prefix(file))
}

/// Whether a file name is one we write (a plugin file or its temporary copy).
fn is_our_name(name: &str) -> bool {
    FILES.iter().any(|(f, _)| name == *f || is_tmp_of(name, f))
}

fn state(dir: &Path) -> State {
    let Ok(entry) = std::fs::read_to_string(dir.join(ENTRY)) else {
        let names: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        return if names.is_empty() {
            State::Absent
        } else if names.iter().all(|n| is_our_name(n)) {
            // An install interrupted before the entry file was written: still ours to finish.
            State::Outdated
        } else {
            State::Foreign
        };
    };
    if !entry.contains(&marker()) {
        return State::Foreign;
    }
    let current = FILES
        .iter()
        .all(|(name, body)| std::fs::read_to_string(dir.join(name)).is_ok_and(|b| b == *body));
    if current {
        State::Current
    } else {
        State::Outdated
    }
}

fn write_files(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for (name, body) in FILES {
        crate::fsutil::write_atomic(&dir.join(name), body.as_bytes())?;
    }
    Ok(())
}

/// Remove our files (and leftover temporary copies), then the directory if nothing else is
/// left in it.
fn remove_files(dir: &Path) -> Result<()> {
    // Leftovers of an interrupted write, then the files themselves (entry first).
    let leftovers: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    FILES.iter().any(|(f, _)| is_tmp_of(&n, f))
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    let files = FILES.iter().rev().map(|(name, _)| dir.join(name));
    for path in leftovers.into_iter().chain(files) {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {}", path.display()))
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_dir(dir); // fails, harmlessly, if the user added files
    Ok(())
}

/// For `doctor`: OpenCode's presence and the plugin's state. Read-only.
pub enum Health {
    NoOpenCode,
    NotInstalled,
    Current,
    Outdated,
    Foreign,
}

pub fn health() -> Health {
    if !OpenCode::default().detect() {
        return Health::NoOpenCode;
    }
    match plugin_dir().map(|d| state(&d)) {
        None | Some(State::Absent) => Health::NotInstalled,
        Some(State::Current) => Health::Current,
        Some(State::Outdated) => Health::Outdated,
        Some(State::Foreign) => Health::Foreign,
    }
}

pub fn install(yes: bool) -> Result<()> {
    if !OpenCode::default().detect() {
        println!("OpenCode: not found, nothing to set up.");
        return Ok(());
    }
    let Some(dir) = plugin_dir() else {
        return Ok(());
    };
    match state(&dir) {
        State::Current => {
            println!("OpenCode plugin is already installed.");
            return Ok(());
        }
        State::Foreign => {
            println!(
                "OpenCode: {} exists and was not written by {}; leaving it alone.",
                dir.display(),
                brand::NAME
            );
            return Ok(());
        }
        State::Absent | State::Outdated => {}
    }
    println!(
        "OpenCode: add the {name} plugin to {dir} so {name} can show OpenCode sessions live\n\
         and tell you when OpenCode waits for your approval, asks a question or finishes.\n\
         It only reads OpenCode's events and sends them to {name} on 127.0.0.1; it never\n\
         answers or blocks anything, and does nothing when {name} is not running. No OpenCode\n\
         config file is changed. Files:",
        name = brand::NAME,
        dir = dir.display()
    );
    for (name, body) in FILES {
        println!("  {} ({} bytes)", dir.join(name).display(), body.len());
    }
    println!("Needs OpenCode 2 or later. Restart OpenCode afterwards to load it.\n");
    if !yes && !confirm("Install the OpenCode plugin?") {
        println!("No changes made.");
        return Ok(());
    }
    write_files(&dir)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

/// After an update: say whether the installed plugin is older than this version's. Read-only.
pub fn check() -> Result<()> {
    let Some(dir) = plugin_dir() else {
        return Ok(());
    };
    match state(&dir) {
        State::Outdated => println!(
            "This version changes {}'s OpenCode plugin. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        ),
        State::Current => println!("OpenCode plugin is up to date."),
        State::Absent | State::Foreign => {}
    }
    Ok(())
}

pub fn uninstall(yes: bool) -> Result<()> {
    let Some(dir) = plugin_dir() else {
        return Ok(());
    };
    if !matches!(state(&dir), State::Current | State::Outdated) {
        println!("No {} plugin found for OpenCode.", brand::NAME);
        return Ok(());
    }
    if !yes
        && !confirm(&format!(
            "Remove the {} plugin from {}?",
            brand::NAME,
            dir.display()
        ))
    {
        println!("No changes made.");
        return Ok(());
    }
    remove_files(&dir)?;
    println!("Removed. Restart OpenCode to unload it.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fp-oc-plugin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn entry_file_carries_the_marker() {
        let (_, entry) = FILES.last().expect("files");
        assert!(entry.contains(&marker()));
        assert_eq!(FILES.last().map(|f| f.0), Some(ENTRY), "entry written last");
    }

    #[test]
    fn install_update_uninstall_round_trip() {
        let root = temp("rt");
        let dir = root.join("plugins").join("fleetperch");
        assert_eq!(state(&dir), State::Absent);
        write_files(&dir).unwrap();
        assert_eq!(state(&dir), State::Current);
        std::fs::write(dir.join("forwarder.js"), "// old").unwrap();
        assert_eq!(state(&dir), State::Outdated);
        write_files(&dir).unwrap();
        assert_eq!(state(&dir), State::Current);
        assert!(
            std::fs::read_dir(&dir).unwrap().count() == FILES.len(),
            "no temp files left"
        );
        remove_files(&dir).unwrap();
        assert!(!dir.exists());
        assert!(
            root.join("plugins").exists(),
            "OpenCode's own directory kept"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn interrupted_install_is_still_ours() {
        let dir = temp("partial");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("forwarder.js"), "// partial").unwrap();
        let tmp = format!("{}-123-0", crate::fsutil::tmp_prefix(ENTRY));
        std::fs::write(dir.join(tmp), "// partial").unwrap();
        assert_eq!(state(&dir), State::Outdated);
        remove_files(&dir).unwrap();
        assert!(!dir.exists(), "temp files removed too");
    }

    #[test]
    fn foreign_directory_is_left_alone_and_user_files_survive() {
        let root = temp("foreign");
        let dir = root.join("fleetperch");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.js"), "export default {}").unwrap();
        assert_eq!(state(&dir), State::Foreign);

        let mine = root.join("mine");
        write_files(&mine).unwrap();
        std::fs::write(mine.join("notes.txt"), "user file").unwrap();
        remove_files(&mine).unwrap();
        assert!(mine.join("notes.txt").exists());
        assert!(!mine.join("index.js").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
