//! `fleetperch run [--name <agent>] -- <command> [args...]`: monitor any terminal agent that has
//! no integration of its own.
//!
//! In a terminal the program runs in a pseudo-terminal, so it behaves exactly as if started
//! directly (colors, full-screen UIs, resizing, Ctrl-C), while its output and the lines typed
//! into it are reported to the daemon. When input or output is redirected, the program gets the
//! same redirections it would get without the wrapper, and only redirected output is captured.
//!
//! The wrapped program always comes first: reporting runs on its own thread behind a bounded
//! channel that is only ever `try_send`-ed into, and a missing daemon changes nothing.

mod capture;
mod procs;
mod report;

use anyhow::Context;
use report::{ExitInfo, Msg, RunSession};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Reads queued for the reporter; beyond this, output detail is dropped rather than waiting.
const CHANNEL: usize = 1024;
/// How long to let output drain after the program exits (descendants may hold the terminal).
const DRAIN: Duration = Duration::from_millis(500);
/// How long to wait for the last events to reach the daemon before exiting.
const FINAL_SEND: Duration = Duration::from_secs(2);
const READ_BUF: usize = 16 * 1024;

/// How to run the program.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    /// Agent name shown in the dashboard (default: the program's name).
    pub name: Option<&'a str>,
    /// Record lines typed into the program as prompts (`--no-input` turns it off).
    pub record_input: bool,
}

/// Run the command and return the exit code to leave with.
pub fn run(data_dir: Option<&PathBuf>, opts: &Options, argv: &[String]) -> i32 {
    let Some(program) = argv.first() else {
        eprintln!("{} run: no command given", fleetperch_core::brand::BIN);
        return 2;
    };
    let (tx, rx) = mpsc::sync_channel::<Msg>(CHANNEL);
    let reporter = start_reporter(data_dir, opts.name, argv, rx);

    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let result = match interactive.then(open_pty) {
        Some(Ok(pty)) => run_pty(pty, argv, &tx, opts.record_input),
        Some(Err(e)) => {
            report::debug(&format!(
                "no pseudo-terminal, running with plain pipes: {e:#}"
            ));
            run_piped(argv, &tx)
        }
        None => run_piped(argv, &tx),
    };
    let (code, info) = match result {
        Ok(info) => (info.code, info),
        Err(e) => {
            let code = spawn_error_code(&e);
            eprintln!("{} run: {program}: {e:#}", fleetperch_core::brand::BIN);
            (code, ExitInfo { code, signal: None })
        }
    };
    let _ = tx.try_send(Msg::Exit(info));
    drop(tx);
    if let Some(done) = reporter {
        let _ = done.recv_timeout(FINAL_SEND);
    }
    code
}

/// Start the reporter thread; `None` when there is no data directory to find the daemon in.
/// Returns a channel that closes when the reporter has finished.
fn start_reporter(
    data_dir: Option<&PathBuf>,
    name: Option<&str>,
    argv: &[String],
    rx: Receiver<Msg>,
) -> Option<Receiver<()>> {
    let dir = crate::paths::data_dir(data_dir).ok()?;
    let name = name.map(str::to_owned);
    let argv = argv.to_vec();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("fleetperch-report".into())
        .spawn(move || {
            // Built here, not before the spawn, so the program never waits on it.
            let cwd = std::env::current_dir().ok();
            let session = RunSession::new(name.as_deref(), &argv, cwd.as_deref());
            report::report(dir, session, rx);
            drop(done_tx);
        })
        .ok()?;
    Some(done_rx)
}

/// 127 when the program does not exist, 126 when it cannot be run, like a shell.
fn spawn_error_code(e: &anyhow::Error) -> i32 {
    let io = e.chain().find_map(|c| c.downcast_ref::<std::io::Error>());
    match io.map(std::io::Error::kind) {
        Some(std::io::ErrorKind::PermissionDenied) => 126,
        _ => 127,
    }
}

// ---------- interactive: pseudo-terminal ----------

type Master = Arc<Mutex<Box<dyn portable_pty::MasterPty + Send>>>;

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Puts the user's terminal in raw mode (keys go straight to the program) and restores it on
/// drop, including when unwinding.
struct RawMode;

impl RawMode {
    fn enable() -> anyhow::Result<Self> {
        crossterm::terminal::enable_raw_mode().context("cannot switch the terminal to raw mode")?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn terminal_size() -> portable_pty::PtySize {
    // Some terminals (and `script` without one) report 0×0: use the classic default instead.
    let (cols, rows) = crossterm::terminal::size()
        .ok()
        .filter(|&(c, r)| c > 0 && r > 0)
        .unwrap_or((80, 24));
    portable_pty::PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Everything that can fail before the program starts; on failure it runs with plain pipes.
fn open_pty() -> anyhow::Result<(portable_pty::PtyPair, RawMode)> {
    let pair = portable_pty::native_pty_system()
        .openpty(terminal_size())
        .context("cannot open a pseudo-terminal")?;
    Ok((pair, RawMode::enable()?))
}

fn run_pty(
    (pair, raw): (portable_pty::PtyPair, RawMode),
    argv: &[String],
    tx: &SyncSender<Msg>,
    record_input: bool,
) -> anyhow::Result<ExitInfo> {
    let mut cmd = portable_pty::CommandBuilder::from_argv(argv.iter().map(Into::into).collect());
    // Without this the program would start in the home directory.
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }
    let mut child = pair.slave.spawn_command(cmd)?;
    // Only the child may hold the terminal side, so reads end when it (and its children) exit.
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let master: Master = Arc::new(Mutex::new(pair.master));
    let stop = Arc::new(AtomicBool::new(false));

    // Program → screen.
    let (out_done, out_drained) = mpsc::channel::<()>();
    let out_tx = tx.clone();
    spawn("fleetperch-out", move || {
        let mut stdout = std::io::stdout();
        let mut buf = vec![0u8; READ_BUF];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if stdout
                        .write_all(&buf[..n])
                        .and_then(|()| stdout.flush())
                        .is_err()
                    {
                        break;
                    }
                    let _ = out_tx.try_send(Msg::Output(buf[..n].to_vec()));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break, // EIO once the program is gone
            }
        }
        drop(out_done);
    });

    // Keyboard → program. This thread may stay blocked on stdin after the program exits; the
    // process exits right after, so it is never joined.
    let in_tx = tx.clone();
    let in_master = master.clone();
    spawn("fleetperch-in", move || {
        let mut stdin = std::io::stdin();
        let mut lines = capture::LineCapture::default();
        let mut buf = vec![0u8; 4096];
        loop {
            let n = match stdin.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            // Echo state both before and after the keys reach the program: a password prompt
            // that turns echo off (or back on) around this very read is still caught.
            let before = record_input.then(|| input_hidden(&in_master)).flatten();
            if writer
                .write_all(&buf[..n])
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
            if !record_input {
                continue;
            }
            let after = input_hidden(&in_master);
            if let Some(hidden) = capture::hidden_either(before, after) {
                for line in lines.feed(&buf[..n], hidden) {
                    let _ = in_tx.try_send(Msg::Prompt(line));
                }
            }
        }
    });

    // Window resizes, polled so it works the same on every platform.
    let resize_master = master.clone();
    let resize_stop = stop.clone();
    spawn("fleetperch-resize", move || {
        let mut last = terminal_size();
        while !resize_stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
            let now = terminal_size();
            if (now.rows, now.cols) != (last.rows, last.cols) {
                let _ = lock(&resize_master).resize(now);
                last = now;
            }
        }
    });

    if let Some(pid) = child.process_id() {
        watch_processes(pid, tx, &stop);
    }

    let status = child.wait();
    stop.store(true, Ordering::Relaxed);
    let _ = out_drained.recv_timeout(DRAIN);
    drop(raw);
    let status = status.context("waiting for the program")?;
    Ok(match status.signal() {
        Some(sig) => ExitInfo {
            code: 128 + signal_number(sig).unwrap_or(0),
            signal: Some(sig.to_owned()),
        },
        None => ExitInfo {
            code: i32::try_from(status.exit_code()).unwrap_or(1),
            signal: None,
        },
    })
}

/// Whether the program is reading a line without echoing it (a password prompt): echo off in
/// line mode. Raw-mode programs that draw their own input count as visible. `None` (don't
/// capture) when this can't be known, and always on Windows.
#[cfg(unix)]
fn input_hidden(master: &Master) -> Option<bool> {
    use nix::sys::termios::LocalFlags;
    let t = lock(master).get_termios()?;
    let flags = t.local_flags;
    Some(!flags.contains(LocalFlags::ECHO) && flags.contains(LocalFlags::ICANON))
}

#[cfg(not(unix))]
fn input_hidden(_master: &Master) -> Option<bool> {
    None
}

/// Signal names as `strsignal` writes them (Linux "Interrupt", macOS "Interrupt: 2").
fn signal_number(name: &str) -> Option<i32> {
    if let Some(n) = name.rsplit(':').next().and_then(|n| n.trim().parse().ok()) {
        return Some(n);
    }
    let n = name.to_ascii_lowercase();
    [
        ("hangup", 1),
        ("interrupt", 2),
        ("quit", 3),
        ("abort", 6),
        ("killed", 9),
        ("segmentation", 11),
        ("broken pipe", 13),
        ("terminated", 15),
    ]
    .into_iter()
    .find(|(k, _)| n.starts_with(k))
    .map(|(_, v)| v)
}

// ---------- redirected: plain pipes ----------

fn run_piped(argv: &[String], tx: &SyncSender<Msg>) -> anyhow::Result<ExitInfo> {
    use std::process::{Command, Stdio};
    // Capture a stream only when it is redirected anyway, so the program sees the same
    // terminal-or-not it would see without the wrapper.
    let capture_out = !std::io::stdout().is_terminal();
    let capture_err = !std::io::stderr().is_terminal();
    let pipe = |on: bool| if on { Stdio::piped() } else { Stdio::inherit() };
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::inherit())
        .stdout(pipe(capture_out))
        .stderr(pipe(capture_err))
        .spawn()?;
    ignore_interrupts();
    let stop = Arc::new(AtomicBool::new(false));

    let mut drained = Vec::new();
    if let Some(out) = child.stdout.take() {
        drained.push(copy_stream(out, std::io::stdout(), tx.clone()));
    }
    if let Some(err) = child.stderr.take() {
        drained.push(copy_stream(err, std::io::stderr(), tx.clone()));
    }
    watch_processes(child.id(), tx, &stop);

    let status = child.wait();
    stop.store(true, Ordering::Relaxed);
    let deadline = std::time::Instant::now() + DRAIN;
    for d in drained {
        let _ = d.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()));
    }
    let status = status.context("waiting for the program")?;
    if let Some(code) = status.code() {
        return Ok(ExitInfo { code, signal: None });
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return Ok(ExitInfo {
                code: 128 + sig,
                signal: Some(format!("{sig}")),
            });
        }
    }
    Ok(ExitInfo {
        code: 1,
        signal: None,
    })
}

/// Copy one of the program's output streams through, reporting it. The returned channel
/// closes when the stream ends.
fn copy_stream(
    mut from: impl Read + Send + 'static,
    mut to: impl Write + Send + 'static,
    tx: SyncSender<Msg>,
) -> Receiver<()> {
    let (done, drained) = mpsc::channel::<()>();
    spawn("fleetperch-copy", move || {
        let mut buf = vec![0u8; READ_BUF];
        loop {
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    // Keep draining even if our own output is gone, so the program never blocks.
                    let _ = to.write_all(&buf[..n]).and_then(|()| to.flush());
                    let _ = tx.try_send(Msg::Output(buf[..n].to_vec()));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        drop(done);
    });
    drained
}

/// Ctrl-C reaches the whole foreground group: let the program decide what it means and stay
/// alive to record how it ended. Set after the spawn, so the program keeps default handling.
#[cfg(unix)]
fn ignore_interrupts() {
    use nix::sys::signal::{signal, SigHandler, Signal};
    for s in [Signal::SIGINT, Signal::SIGQUIT] {
        // SAFETY: installing SIG_IGN runs no handler code, so there is nothing to be
        // async-signal-unsafe; the child was already spawned and keeps its own dispositions.
        let _ = unsafe { signal(s, SigHandler::SigIgn) };
    }
}

#[cfg(not(unix))]
fn ignore_interrupts() {}

// ---------- shared ----------

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.to_owned()).spawn(f) {
        report::debug(&format!("cannot start thread {name}: {e}"));
    }
}

fn watch_processes(pid: u32, tx: &SyncSender<Msg>, stop: &Arc<AtomicBool>) {
    if std::env::var_os("FLEETPERCH_RUN_NO_PROCS").is_some() {
        return;
    }
    let tx = tx.clone();
    let stop = stop.clone();
    spawn("fleetperch-procs", move || procs::watch(pid, tx, stop));
}

#[cfg(test)]
mod tests {
    use super::signal_number;

    #[test]
    fn signal_names_map_to_numbers() {
        assert_eq!(signal_number("Interrupt: 2"), Some(2));
        assert_eq!(signal_number("Interrupt"), Some(2));
        assert_eq!(signal_number("Terminated"), Some(15));
        assert_eq!(signal_number("Something odd"), None);
    }
}
