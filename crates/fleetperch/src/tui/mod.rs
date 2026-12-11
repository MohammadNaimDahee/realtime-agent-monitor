//! `fleetperch tui`: a terminal dashboard for the running monitor.
//!
//! The UI runs on the calling thread (crossterm input + ratatui drawing); a small Tokio
//! runtime owns all network I/O and talks to it over two bounded channels.

mod app;
mod client;
mod format;
mod view;

use crate::{daemon, paths};
use anyhow::{bail, Context, Result};
use app::{Action, App, Update};
use fleetperch_core::brand;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Redraw at least this often so ages and elapsed times keep ticking.
const TICK: Duration = Duration::from_secs(1);

pub fn run(data_dir: Option<&PathBuf>) -> Result<()> {
    let dir = paths::data_dir(data_dir)?;
    let Some(info) = daemon::running(&dir) else {
        bail!(
            "{} is not running (looked in {}).\nStart it with `{} start -d`, then run `{} tui` again.",
            brand::NAME,
            dir.display(),
            brand::BIN,
            brand::BIN
        );
    };
    let api = client::Api::new(info.port, read_token(&dir))?;
    let agent_names: HashMap<String, String> = fleetperch_adapters::all()
        .iter()
        .map(|a| (a.id().to_owned(), a.display_name().to_owned()))
        .collect();
    let app = App::new(format!("127.0.0.1:{}", info.port), agent_names);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("starting the network runtime")?;
    let (cmd_tx, cmd_rx) = mpsc::channel(32);
    let (update_tx, update_rx) = mpsc::channel(64);
    rt.spawn(client::sync(api, cmd_rx, update_tx));

    // `init` also installs a panic hook that restores the terminal first.
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, app, &cmd_tx, update_rx);
    ratatui::restore();
    drop(cmd_tx);
    rt.shutdown_timeout(Duration::from_millis(200));
    result
}

/// The token for mutating requests. Read only: the daemon creates it.
fn read_token(dir: &Path) -> Option<String> {
    let t = std::fs::read_to_string(dir.join("token")).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    mut app: App,
    commands: &mpsc::Sender<app::Command>,
    mut updates: mpsc::Receiver<Update>,
) -> Result<()> {
    let mut dirty = true;
    let mut last_draw = Instant::now();
    loop {
        if dirty || last_draw.elapsed() >= TICK {
            let now = fleetperch_core::now_ms();
            terminal.draw(|f| view::draw(f, &app, now))?;
            dirty = false;
            last_draw = Instant::now();
        }
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    match app.handle_key(k) {
                        Action::Quit => return Ok(()),
                        Action::Send(cmd) => {
                            if commands.try_send(cmd).is_err() {
                                app.notice = Some("Still busy, try again in a moment.".into());
                            }
                        }
                        Action::None => {}
                    }
                    dirty = true;
                }
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }
        loop {
            match updates.try_recv() {
                Ok(u) => {
                    app.apply(u);
                    dirty = true;
                }
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    bail!("the connection to {} stopped unexpectedly", brand::NAME)
                }
            }
        }
    }
}
