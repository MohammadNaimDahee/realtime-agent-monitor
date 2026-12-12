//! FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents.

mod approvals;
mod auth;
mod daemon;
mod demo;
mod desktop_notify;
mod doctor;
mod export;
mod fsutil;
mod hook;
mod ingest;
mod init;
mod opencode_import;
mod opencode_plugin;
mod otlp;
mod paths;
mod project_logs;
mod remote_notify;
mod run;
mod server;
mod service;
mod tailer;
mod tui;
mod ui;
mod update;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use fleetperch_core::brand;
use fleetperch_core::store::Store;
use notify::Watcher as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "fleetperch", version, about = brand::TAGLINE)]
struct Cli {
    /// Data directory (default: $FLEETPERCH_HOME or ~/.fleetperch).
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the monitor and open the dashboard.
    Start {
        #[arg(long, default_value_t = brand::DEFAULT_PORT)]
        port: u16,
        /// Don't open the browser.
        #[arg(long)]
        no_open: bool,
        /// Import sessions active within this many days on first start.
        #[arg(long, default_value_t = 3)]
        import_days: u64,
        /// Disable desktop notifications.
        #[arg(long)]
        no_notify: bool,
        /// Run in the background, independent of this terminal.
        #[arg(long, short = 'd')]
        detach: bool,
    },
    /// Try the dashboard on made-up sessions, in a separate monitor that never reads your
    /// real agents or data (Ctrl-C stops it and deletes its files).
    Demo {
        /// Port for the demo dashboard (default: any free port).
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Don't open the browser.
        #[arg(long)]
        no_open: bool,
    },
    /// Open the dashboard in your browser, signed in (works once the monitor is running).
    Open {
        /// Print the one-time sign-in link instead of opening a browser.
        #[arg(long)]
        print: bool,
    },
    /// Stop the monitor running in the background.
    Stop,
    /// Restart the monitor (for example after building a new version).
    Restart,
    /// Update to the latest release and restart the monitor.
    Update {
        /// Only check whether a newer version exists.
        #[arg(long)]
        check: bool,
        /// Install without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Import agent history from the last N days without starting the server.
    Import {
        #[arg(long, default_value_t = 30)]
        days: u64,
    },
    /// Set up agent hooks (asks before changing anything).
    Init {
        /// Apply without asking.
        #[arg(long)]
        yes: bool,
        /// Only report whether the installed hooks are current.
        #[arg(long)]
        check: bool,
    },
    /// Remove FleetPerch's agent hooks.
    Uninstall {
        #[arg(long)]
        yes: bool,
    },
    /// Show whether the monitor is running and which agents are detected.
    Status,
    /// Start the monitor at login: install, uninstall or status.
    Service(service::ServiceArgs),
    /// Check the setup and say how to fix problems (changes nothing).
    Doctor,
    /// Export one session as Markdown or JSON.
    Export(export::ExportArgs),
    /// Run any terminal agent under the monitor: `fleetperch run -- aider --model x`.
    Run {
        /// Agent name shown in the dashboard (default: the program's name).
        #[arg(long)]
        name: Option<String>,
        /// Don't record the lines typed into the program (by default they are recorded as
        /// prompts, except while the program reads without echo, such as a password prompt).
        #[arg(long)]
        no_input: bool,
        /// The program and its arguments, after `--`.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Terminal dashboard for the running monitor.
    Tui,
    /// Show how to send agents' OpenTelemetry (OTLP) data to FleetPerch, and choose whether to
    /// keep OTLP data from agents whose session logs are already read.
    Otlp {
        /// Also keep OTLP data from this agent (claude-code, codex or gemini). Repeatable.
        #[arg(long, value_name = "AGENT")]
        include: Vec<String>,
        /// Stop keeping OTLP data from this agent (the default). Repeatable.
        #[arg(long, value_name = "AGENT")]
        exclude: Vec<String>,
        /// Print the access token in the setup lines even when the output is not a terminal
        /// (it is printed by default only to a terminal).
        #[arg(long)]
        show_token: bool,
    },
    /// Extra folders to look in for per-project agent logs (Aider).
    #[command(name = "project-dirs", subcommand)]
    ProjectDirs(ProjectDirsCmd),
    /// Receive a hook payload on stdin (called by agents, not by people).
    #[command(hide = true)]
    Hook {
        agent: String,
        /// The hook event, for agents whose payloads don't name it (GitHub Copilot CLI).
        #[arg(long)]
        event: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProjectDirsCmd {
    /// List the folders searched for Aider chat histories.
    List,
    /// Search this folder, and the folders directly inside it.
    Add { dir: PathBuf },
    /// Stop searching this folder.
    Remove { dir: PathBuf },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Hook { agent, event } = &cli.cmd {
        // Hot path: no logging setup, no runtime.
        hook::run(agent, event.as_deref(), cli.data_dir.as_ref());
        return Ok(());
    }
    if let Command::Run {
        name,
        no_input,
        command,
    } = &cli.cmd
    {
        // No logging setup: the terminal belongs to the wrapped program.
        let opts = run::Options {
            name: name.as_deref(),
            record_input: !no_input,
        };
        std::process::exit(run::run(cli.data_dir.as_ref(), &opts, command));
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("FLEETPERCH_LOG")
                .unwrap_or_else(|_| "fleetperch=info,warn".into()),
        )
        .with_target(false)
        .init();

    match cli.cmd {
        Command::Start {
            port,
            import_days,
            no_notify,
            detach: true,
            ..
        } => {
            let dir = paths::data_dir(cli.data_dir.as_ref())?;
            if let Some(i) = daemon::running(&dir) {
                println!(
                    "{} is already running: http://127.0.0.1:{} (pid {})",
                    brand::NAME,
                    i.port,
                    i.pid
                );
                return Ok(());
            }
            let exe = std::env::current_exe()?;
            let args = daemon::StartArgs {
                port,
                import_days,
                no_notify,
            };
            daemon::print_started(&daemon::spawn(&exe, cli.data_dir.as_ref(), &args)?);
            Ok(())
        }
        Command::Start {
            port,
            no_open,
            import_days,
            no_notify,
            detach: false,
        } => {
            // Already up (e.g. started by the login service): not an error, so a supervisor
            // doesn't keep retrying.
            if let Some(i) = daemon::running(&paths::data_dir(cli.data_dir.as_ref())?) {
                println!(
                    "{} is already running: http://127.0.0.1:{}",
                    brand::NAME,
                    i.port
                );
                if !no_open {
                    open_dashboard(cli.data_dir.as_ref(), false)?;
                }
                return Ok(());
            }
            tokio::runtime::Runtime::new()?.block_on(start(
                cli.data_dir,
                port,
                !no_open,
                import_days,
                !no_notify,
            ))
        }
        Command::Demo { port, no_open } => demo::run(port, !no_open),
        Command::Open { print } => open_dashboard(cli.data_dir.as_ref(), print),
        Command::Import { days } => import(cli.data_dir, days),
        Command::Init { check: true, .. } => init::check(),
        Command::Init { yes, .. } => init::install(yes),
        Command::Stop => {
            let dir = paths::data_dir(cli.data_dir.as_ref())?;
            match daemon::stop(&dir)? {
                Some(_) => {
                    println!("{} stopped.", brand::NAME);
                    service::note_after_stop();
                }
                None => println!("{} is not running.", brand::NAME),
            }
            Ok(())
        }
        Command::Restart => {
            if let Some(info) = service::restart_managed(cli.data_dir.as_ref())? {
                daemon::print_started(&info);
                return Ok(());
            }
            let dir = paths::data_dir(cli.data_dir.as_ref())?;
            let args = daemon::stop(&dir)?.unwrap_or(daemon::StartArgs {
                port: brand::DEFAULT_PORT,
                import_days: 3,
                no_notify: false,
            });
            let exe = std::env::current_exe()?;
            daemon::print_started(&daemon::spawn(&exe, cli.data_dir.as_ref(), &args)?);
            Ok(())
        }
        Command::Update { check, yes } => update::run(cli.data_dir.as_ref(), check, yes),
        Command::Uninstall { yes } => init::uninstall(yes),
        Command::Status => status(cli.data_dir),
        Command::Tui => tui::run(cli.data_dir.as_ref()),
        Command::Service(a) => service::run_cmd(cli.data_dir.as_ref(), a),
        Command::Doctor => doctor::run(cli.data_dir.as_ref()),
        Command::Export(a) => export::run(cli.data_dir.as_ref(), a),
        Command::Otlp {
            include,
            exclude,
            show_token,
        } => otlp_settings(cli.data_dir, &include, &exclude, show_token),
        Command::ProjectDirs(c) => project_dirs(cli.data_dir, c),
        Command::Hook { .. } | Command::Run { .. } => unreachable!(),
    }
}

fn open_store(data_dir: Option<&PathBuf>) -> Result<(PathBuf, Store)> {
    let dir = paths::ensure_data_dir(data_dir)?;
    let store = Store::open(&dir.join("fleetperch.db"))?;
    Ok((dir, store))
}

fn import(data_dir: Option<PathBuf>, days: u64) -> Result<()> {
    let (_, store) = open_store(data_dir.as_ref())?;
    let disabled = store.scope().agents_off.clone();
    let store = Mutex::new(store);
    for a in fleetperch_adapters::all() {
        if disabled.contains(a.id()) {
            println!("{}: off in settings, skipped", a.display_name());
            continue;
        }
        let mut files = tailer::scan(a.as_ref(), Some(Duration::from_secs(days * 86_400)));
        if !a.project_log_names().is_empty() {
            // Per-project logs (Aider): everything the poller would pick up on first start.
            let mut poller = project_logs::Poller::new(Duration::from_secs(days * 86_400));
            let adapters = vec![fleetperch_adapters::by_id(a.id()).context("adapter")?];
            files.extend(
                poller
                    .poll(&store, &adapters, |_| true)
                    .into_iter()
                    .map(|(_, f)| f),
            );
        }
        let mut events = 0;
        let since = window_start(days);
        for f in &files {
            match tailer::process_file(&store, a.as_ref(), f, Some(since)) {
                Ok(o) => events += o.events.len(),
                Err(e) => tracing::warn!("{}: {e:#}", f.display()),
            }
        }
        if a.log_roots().is_empty() && a.project_log_names().is_empty() {
            continue; // no session logs (OpenCode, Cursor): database import or hooks only
        }
        println!(
            "{}: {} files, {} new events",
            a.display_name(),
            files.len(),
            events
        );
    }
    if !disabled.contains(fleetperch_adapters::opencode::ID) {
        if let Some(db) = fleetperch_adapters::opencode::OpenCode::default().database() {
            let since = fleetperch_core::now_ms() - (days as i64).saturating_mul(86_400_000);
            match opencode_import::import(&store, &db, since) {
                Ok(s) => println!(
                    "OpenCode: {} sessions, {} new events",
                    s.sessions,
                    s.outcome.events.len()
                ),
                Err(e) => println!("OpenCode: history not imported: {e:#}"),
            }
        }
    }
    Ok(())
}

fn project_dirs(data_dir: Option<PathBuf>, cmd: ProjectDirsCmd) -> Result<()> {
    let (_, mut store) = open_store(data_dir.as_ref())?;
    let mut dirs: Vec<String> = store.setting(project_logs::DIRS_KEY)?.unwrap_or_default();
    let normalize = |d: &PathBuf| -> Result<String> {
        let c = std::fs::canonicalize(d)
            .with_context(|| format!("{} is not an existing folder", d.display()))?;
        anyhow::ensure!(c.is_dir(), "{} is not a folder", d.display());
        Ok(c.to_string_lossy().into_owned())
    };
    match cmd {
        ProjectDirsCmd::List => {
            if dirs.is_empty() {
                println!("No folders added. Aider histories are looked for in the folders of");
                println!(
                    "sessions {} already knows, their git roots and your home folder.",
                    brand::NAME
                );
            }
            for d in &dirs {
                println!("{d}");
            }
            return Ok(());
        }
        ProjectDirsCmd::Add { dir } => {
            let d = normalize(&dir)?;
            if dirs.contains(&d) {
                println!("Already added: {d}");
                return Ok(());
            }
            println!("Added: {d}");
            dirs.push(d);
        }
        ProjectDirsCmd::Remove { dir } => {
            // The folder may be gone already: match it as typed as well as canonically.
            let typed = dir
                .to_string_lossy()
                .trim_end_matches(['/', '\\'])
                .to_owned();
            let canon = normalize(&dir).ok();
            let before = dirs.len();
            dirs.retain(|d| *d != typed && Some(d) != canon.as_ref());
            if dirs.len() == before {
                println!("Not in the list: {}", dir.display());
                return Ok(());
            }
            println!("Removed: {}", dir.display());
        }
    }
    store.set_setting(project_logs::DIRS_KEY, &dirs)?;
    println!("A running {} picks this up within a minute.", brand::NAME);
    Ok(())
}

/// Per-project logs (Aider): poll the candidate files, process what changed.
async fn poll_project_logs(state: server::Shared, import_days: u64) {
    if !state
        .adapters
        .iter()
        .any(|a| !a.project_log_names().is_empty())
    {
        return;
    }
    let mut poller = project_logs::Poller::new(Duration::from_secs(import_days * 86_400));
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let st = state.clone();
        let res = tokio::task::spawn_blocking(move || {
            let changed = poller.poll(&st.store, &st.adapters, |id| st.monitored(id));
            (poller, changed)
        })
        .await;
        let changed;
        (poller, changed) = match res {
            Ok(r) => r,
            Err(e) => {
                // The poller went down with the task: start a fresh one (files are re-checked;
                // their read offsets are in the store, so nothing is read twice).
                tracing::warn!("project log poll failed: {e}");
                (
                    project_logs::Poller::new(Duration::from_secs(import_days * 86_400)),
                    Vec::new(),
                )
            }
        };
        for (i, path) in changed {
            if state.monitored(state.adapters[i].id()) {
                process(&state, path).await;
            }
        }
    }
}

/// Import recent OpenCode history from its database once, at startup (read-only).
async fn import_opencode(state: &server::Shared, import_days: u64) {
    use fleetperch_adapters::opencode::{OpenCode, ID};
    // Also skipped when the adapter isn't running at all (`fleetperch demo`).
    if !state.monitored(ID) || !state.adapters.iter().any(|a| a.id() == ID) {
        return;
    }
    let Some(db) = OpenCode::default().database() else {
        return;
    };
    let st = state.clone();
    let since = fleetperch_core::now_ms() - (import_days as i64).saturating_mul(86_400_000);
    let res =
        tokio::task::spawn_blocking(move || opencode_import::import(&st.store, &db, since)).await;
    match res {
        Ok(Ok(s)) => {
            tracing::info!(
                "imported {} OpenCode sessions ({} new events)",
                s.sessions,
                s.outcome.events.len()
            );
            state.publish(s.outcome);
        }
        Ok(Err(e)) => tracing::warn!("OpenCode history not imported: {e:#}"),
        Err(e) => tracing::warn!("OpenCode import task failed: {e}"),
    }
}

/// `fleetperch otlp`: how to point each agent's exporter here (with the token), and which
/// log-read agents also keep OTLP data. The running monitor reads the setting on every request,
/// so changes apply at once. The token is printed only to a terminal unless `--show-token`.
fn otlp_settings(
    data_dir: Option<PathBuf>,
    include: &[String],
    exclude: &[String],
    show_token: bool,
) -> Result<()> {
    use fleetperch_adapters::otlp::{OtlpPrefs, PREFS_KEY};
    use std::io::IsTerminal as _;
    let (dir, mut store) = open_store(data_dir.as_ref())?;
    let tailed: Vec<&'static str> = fleetperch_adapters::all().iter().map(|a| a.id()).collect();
    for agent in include.iter().chain(exclude) {
        if !tailed.contains(&agent.as_str()) {
            anyhow::bail!(
                "unknown agent `{agent}`: choose from {}. OTLP data from other agents is always kept.",
                tailed.join(", ")
            );
        }
    }
    let mut prefs: OtlpPrefs = store.setting(PREFS_KEY)?.unwrap_or_default();
    if !include.is_empty() || !exclude.is_empty() {
        prefs.include_tailed.extend(include.iter().cloned());
        for a in exclude {
            prefs.include_tailed.remove(a);
        }
        store.set_setting(PREFS_KEY, &prefs)?;
    }
    let port = paths::read_daemon_info(&dir).map_or(brand::DEFAULT_PORT, |i| i.port);
    let token = paths::load_or_create_token(&dir)?;
    let show = show_token || std::io::stdout().is_terminal();
    print!(
        "{}",
        otlp::setup_text(port, if show { &token } else { "<token>" })
    );
    if !show {
        println!(
            "\n<token> is the contents of {} (printed only to a terminal; add --show-token to print it here).",
            dir.join("token").display()
        );
    }
    println!(
        "\nOTLP data from agents whose session logs {} reads:",
        brand::NAME
    );
    for a in &tailed {
        let kept = prefs.include_tailed.contains(*a);
        println!(
            "  {a}: {}",
            if kept {
                "kept, in separate `otel:` sessions; token usage, cost and \"finished\" come from the session logs only, so nothing is counted twice"
            } else {
                "ignored (default; the session logs already cover it)"
            }
        );
    }
    println!("OTLP data from any other agent is always kept.");
    println!(
        "\nChange with `{} otlp --include <agent>` or `--exclude <agent>`.",
        brand::BIN
    );
    Ok(())
}

fn status(data_dir: Option<PathBuf>) -> Result<()> {
    let dir = paths::data_dir(data_dir.as_ref())?;
    match paths::read_daemon_info(&dir) {
        Some(i)
            if std::net::TcpStream::connect_timeout(
                &([127, 0, 0, 1], i.port).into(),
                Duration::from_millis(300),
            )
            .is_ok() =>
        {
            println!(
                "{} is running: http://127.0.0.1:{} (pid {})",
                brand::NAME,
                i.port,
                i.pid
            );
            println!("  Open the dashboard with `{} open`.", brand::BIN);
        }
        _ => println!(
            "{} is not running. Start it with `{} start`.",
            brand::NAME,
            brand::BIN
        ),
    }
    let disabled = Store::open(&dir.join("fleetperch.db"))
        .map(|s| s.scope().agents_off.clone())
        .unwrap_or_default();
    for a in fleetperch_adapters::all() {
        println!(
            "  {} {}{}",
            if a.detect() { "✓" } else { "·" },
            a.display_name(),
            if disabled.contains(a.id()) {
                " (monitoring off)"
            } else {
                ""
            }
        );
    }
    Ok(())
}

async fn start(
    data_dir: Option<PathBuf>,
    port: u16,
    open: bool,
    import_days: u64,
    notify_enabled: bool,
) -> Result<()> {
    start_with(data_dir, port, open, import_days, notify_enabled, false).await
}

/// `start`, optionally printing a one-time sign-in link when the browser isn't opened (the demo:
/// `fleetperch open` there would open the user's real monitor, not the demo).
async fn start_with(
    data_dir: Option<PathBuf>,
    port: u16,
    open: bool,
    import_days: u64,
    notify_enabled: bool,
    print_sign_in_link: bool,
) -> Result<()> {
    let (dir, store) = open_store(data_dir.as_ref())?;
    let token = paths::load_or_create_token(&dir)?;
    let ui_secret = paths::load_or_create_ui_secret(&dir)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| {
            format!(
                "port {port} is in use. Is {} already running? Try `{} status`.",
                brand::NAME,
                brand::BIN
            )
        })?;
    let port = listener.local_addr()?.port();
    let store = Arc::new(Mutex::new(store));
    let state = Arc::new(server::AppState::new(
        store.clone(),
        token,
        ui_secret,
        port,
        notify_enabled,
        import_days,
    ));
    state.remote.load(&dir);
    let _ = state.db_path.set(dir.join("fleetperch.db"));
    paths::write_daemon_info(
        &dir,
        &paths::DaemonInfo {
            port,
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").into(),
            import_days: Some(import_days),
            no_notify: !notify_enabled,
        },
    )?;

    if notify_enabled {
        desktop_notify::setup(&dir, port);
    }
    tokio::spawn(watch_logs(state.clone(), import_days));
    tokio::spawn(poll_project_logs(state.clone(), import_days));

    println!(
        "{} is watching your agents: http://127.0.0.1:{port}",
        brand::NAME
    );
    if open {
        // Same process: mint the one-time link directly instead of asking over HTTP.
        match state.nonces.issue() {
            Ok(nonce) => open_browser(&format!("http://127.0.0.1:{port}/auth?k={nonce}")),
            Err(e) => tracing::warn!("cannot open the dashboard: {e:#}"),
        }
    } else if print_sign_in_link {
        match state.nonces.issue() {
            Ok(nonce) => println!(
                "Open the dashboard (one-time link, valid for 2 minutes): http://127.0.0.1:{port}/auth?k={nonce}"
            ),
            Err(e) => tracing::warn!("cannot create a sign-in link: {e:#}"),
        }
    } else {
        println!("Open the dashboard with `{} open`.", brand::BIN);
    }
    let stop_requested = state.clone();
    axum::serve(listener, server::router(state))
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate() => {}
                _ = stop_requested.shutdown.notified() => {}
            }
        })
        .await?;
    // Only remove daemon.json if it is still ours (a newer instance may have replaced it).
    if paths::read_daemon_info(&dir).is_some_and(|i| i.pid == std::process::id()) {
        let _ = std::fs::remove_file(dir.join("daemon.json"));
    }
    println!("{} stopped.", brand::NAME);
    Ok(())
}

/// Initial scan, then react to filesystem events, with a periodic rescan as a safety net
/// (file watchers can miss events, e.g. on network filesystems or after sleep).
async fn watch_logs(state: server::Shared, import_days: u64) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let mut watcher =
        match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                for p in ev.paths {
                    let _ = tx.send(p);
                }
            }
        }) {
            Ok(w) => Some(w),
            Err(e) => {
                tracing::warn!("file watching unavailable, falling back to polling: {e}");
                None
            }
        };
    for a in &state.adapters {
        for root in a.log_roots() {
            if root.exists() {
                if let Some(w) = watcher.as_mut() {
                    if let Err(e) = w.watch(&root, notify::RecursiveMode::Recursive) {
                        tracing::warn!("cannot watch {}: {e}", root.display());
                    }
                }
                tracing::info!("watching {} logs in {}", a.display_name(), root.display());
            }
        }
    }

    scan_all(&state, Some(Duration::from_secs(import_days * 86_400))).await;
    import_opencode(&state, import_days).await;

    let mut rescan = tokio::time::interval(Duration::from_secs(20));
    rescan.tick().await;
    loop {
        tokio::select! {
            Some(first) = rx.recv() => {
                // Debounce: collect a burst of changes, then process each file once.
                let mut set = HashSet::from([first]);
                tokio::time::sleep(Duration::from_millis(75)).await;
                while let Ok(p) = rx.try_recv() {
                    set.insert(p);
                }
                for p in set {
                    process(&state, p).await;
                }
            }
            _ = rescan.tick() => scan_all(&state, Some(Duration::from_secs(120))).await,
        }
    }
}

async fn scan_all(state: &server::Shared, max_age: Option<Duration>) {
    for i in 0..state.adapters.len() {
        scan_adapter(state, i, max_age).await;
    }
}

/// Scan one adapter's log roots and process what changed. Skips agents switched off.
pub(crate) async fn scan_adapter(state: &server::Shared, i: usize, max_age: Option<Duration>) {
    if !state.monitored(state.adapters[i].id()) {
        return;
    }
    let st = state.clone();
    let files = tokio::task::spawn_blocking(move || tailer::scan(st.adapters[i].as_ref(), max_age))
        .await
        .unwrap_or_default();
    for f in files {
        process(state, f).await;
    }
}

/// Start of an import window of `days` days, in epoch ms.
fn window_start(days: u64) -> i64 {
    let span = i64::try_from(days)
        .unwrap_or(i64::MAX)
        .saturating_mul(86_400_000);
    fleetperch_core::now_ms().saturating_sub(span)
}

async fn process(state: &server::Shared, path: PathBuf) {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let Some(adapter) = tailer::owner(&st.adapters, &path) else {
            return Ok(None);
        };
        if !st.monitored(adapter.id()) {
            return Ok(None);
        }
        let since = window_start(st.import_days);
        tailer::process_file(&st.store, adapter, &path, Some(since)).map(Some)
    })
    .await;
    match res {
        Ok(Ok(Some(out))) => state.publish(out),
        Ok(Ok(None)) => {}
        Ok(Err(e)) => tracing::warn!("tail error: {e:#}"),
        Err(e) => tracing::warn!("tail task failed: {e}"),
    }
}

#[cfg(unix)]
async fn terminate() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut s) => {
            s.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn terminate() {
    std::future::pending::<()>().await
}

/// `fleetperch open`: ask the running monitor for a one-time sign-in link and open it.
fn open_dashboard(data_dir: Option<&PathBuf>, print: bool) -> Result<()> {
    let dir = paths::data_dir(data_dir)?;
    let Some(info) = daemon::running(&dir) else {
        anyhow::bail!(
            "{} is not running. Start it with `{} start`.",
            brand::NAME,
            brand::BIN
        );
    };
    let url = daemon::sign_in_url(&dir, info.port)?;
    if print {
        println!("{url}");
        eprintln!("This link works once, within two minutes.");
    } else {
        open_browser(&url);
    }
    Ok(())
}

fn open_browser(url: &str) {
    let r = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        // `start` treats `&` as a command separator unless the URL is quoted; ours has none
        // (`/auth?k=<hex>`), and the empty first argument is the window title.
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if r.is_err() {
        println!("Open {url} in your browser (this link works once, within two minutes).");
    }
}
