//! Best-effort view of the processes the wrapped program starts, by polling the process table.
//! Processes that start and finish between two polls are missed; that is the price of not
//! tracing the program (which would need privileges and could slow it down).

use super::report::Msg;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const POLL: Duration = Duration::from_millis(1000);
const MAX_COMMAND: usize = 4096;

/// Poll until `stop` is set, reporting each new descendant of `root` once.
pub fn watch(root: u32, tx: SyncSender<Msg>, stop: Arc<AtomicBool>) {
    let Ok(mut sys) = System::new() else {
        return;
    };
    let root = Pid::from_u32(root);
    let mut seen: HashSet<Pid> = HashSet::new();
    while !stop.load(Ordering::Relaxed) {
        // Parent links only (cheap), then command lines for the new descendants alone.
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let links: Vec<(Pid, Pid)> = sys
            .processes()
            .iter()
            .filter_map(|(pid, p)| p.parent().map(|parent| (*pid, parent)))
            .collect();
        let fresh: Vec<Pid> = descendants(root, &links)
            .into_iter()
            .filter(|p| seen.insert(*p))
            .collect();
        if !fresh.is_empty() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&fresh),
                false,
                ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet),
            );
            for pid in fresh {
                let Some(p) = sys.process(pid) else { continue };
                let cmd: Vec<String> = p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                let command = if cmd.is_empty() {
                    p.name().to_string_lossy().into_owned()
                } else {
                    super::report::command_line(&cmd)
                };
                if command.is_empty() {
                    continue;
                }
                let command = fleetperch_core::truncate_chars(&command, MAX_COMMAND);
                // Full channel: drop it rather than wait.
                let _ = tx.try_send(Msg::Process {
                    pid: pid.as_u32(),
                    command,
                });
            }
        }
        std::thread::sleep(POLL);
    }
}

/// All processes below `root` in the parent tree (not `root` itself).
fn descendants(root: Pid, links: &[(Pid, Pid)]) -> Vec<Pid> {
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, parent) in links {
        children.entry(*parent).or_default().push(*pid);
    }
    let mut out = Vec::new();
    let mut stack = vec![root];
    let mut visited = HashSet::from([root]);
    while let Some(p) = stack.pop() {
        for c in children.get(&p).into_iter().flatten() {
            if visited.insert(*c) {
                out.push(*c);
                stack.push(*c);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_whole_subtree_only() {
        let p = Pid::from_u32;
        let links = [
            (p(2), p(1)),
            (p(3), p(2)),
            (p(4), p(3)),
            (p(5), p(99)),
            // A cycle must not loop forever.
            (p(1), p(4)),
        ];
        assert_eq!(descendants(p(2), &links), vec![p(1), p(3), p(4)]);
        assert!(descendants(p(42), &links).is_empty());
    }
}
