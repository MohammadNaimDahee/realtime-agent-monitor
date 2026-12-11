//! FleetPerch desktop app (preview): the dashboard in its own window, a tray icon, and the
//! monitor started for you. The dashboard is the same one `fleetperch start` serves; this
//! app only hosts it.

// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod monitor;

use fleetperch_core::brand;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const MAIN: &str = "main";

/// What the app knows about the monitor it shows.
struct Monitor {
    dir: PathBuf,
    /// 0 until the monitor answers.
    port: AtomicU16,
    /// Started by this app (so quitting the app stops it again).
    started_here: AtomicBool,
}

fn main() {
    let dir = match monitor::data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{}: {e:#}", brand::NAME);
            std::process::exit(1);
        }
    };
    let state = Arc::new(Monitor {
        dir,
        port: AtomicU16::new(0),
        started_here: AtomicBool::new(false),
    });

    let result = tauri::Builder::default()
        // Must be the first plugin: a second launch just brings the running app forward.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_main(app);
        }))
        .manage(state.clone())
        .on_window_event(|window, event| {
            // Closing the window keeps the app (and the monitor) running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == MAIN {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(move |app| {
            let window = main_window(app.handle(), state.clone())?;
            let pause = build_tray(app.handle(), state.clone())?;
            let state = state.clone();
            // Starting the monitor can take a few seconds: keep the UI thread free.
            std::thread::spawn(move || connect(&window, &pause, &state));
            Ok(())
        })
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|_app, _event| {
            // macOS: clicking the Dock icon brings the hidden window back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main(_app);
            }
        }),
        Err(e) => {
            eprintln!("{}: {e}", brand::NAME);
            std::process::exit(1);
        }
    }
}

/// The window starts on a bundled "Starting…" page and moves to the dashboard once the
/// monitor answers. Navigation is limited to that page and the local dashboard; other
/// links open in the default browser.
fn main_window(app: &AppHandle, state: Arc<Monitor>) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title(brand::NAME)
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .on_navigation(move |url| {
            let port = state.port.load(Ordering::Relaxed);
            if is_app_page(url) || is_dashboard(url, port) {
                return true;
            }
            if matches!(url.scheme(), "http" | "https") {
                open_in_browser(url);
            }
            false
        })
        .build()
}

/// The app's own pages: `tauri://localhost` (macOS, Linux) or `http://tauri.localhost`
/// (Windows). Scheme and host must both match.
fn is_app_page(url: &Url) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => true,
        ("http", Some("tauri.localhost")) => url.port().is_none(),
        _ => false,
    }
}

fn is_dashboard(url: &Url, port: u16) -> bool {
    port != 0
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(port)
}

/// Returns the "Pause notifications" item so its tick can follow the monitor's setting.
fn build_tray(app: &AppHandle, state: Arc<Monitor>) -> tauri::Result<CheckMenuItem<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", "Open dashboard", true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(
        app,
        "pause",
        "Pause notifications",
        false,
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        app,
        "quit",
        format!("Quit {}", brand::NAME),
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &PredefinedMenuItem::separator(app)?,
            &pause,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id("tray")
        .tooltip(brand::NAME)
        .menu(&menu)
        .show_menu_on_left_click(true);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    let pause_item = pause.clone();
    tray.on_menu_event(move |app, event| match event.id().as_ref() {
        "open" => show_main(app),
        "pause" => {
            let paused = pause_item.is_checked().unwrap_or(false);
            let state = state.clone();
            std::thread::spawn(move || {
                let port = state.port.load(Ordering::Relaxed);
                if port != 0 {
                    if let Err(e) = monitor::set_notifications(&state.dir, port, !paused) {
                        eprintln!("{}: could not change notifications: {e:#}", brand::NAME);
                    }
                }
            });
        }
        "quit" => quit_app(app, state.clone()),
        _ => {}
    })
    .build(app)?;
    Ok(pause)
}

/// Attach to (or start) the monitor, then show the dashboard.
fn connect(window: &WebviewWindow, pause: &CheckMenuItem<tauri::Wry>, state: &Monitor) {
    match monitor::ensure_running(&state.dir) {
        Ok((port, started)) => {
            state.port.store(port, Ordering::Relaxed);
            state.started_here.store(started, Ordering::Relaxed);
            if let Ok(enabled) = monitor::notifications_enabled(&state.dir, port) {
                let _ = pause.set_checked(!enabled);
                let _ = pause.set_enabled(true);
            }
            // Sign the webview in: `/auth` sets the dashboard cookie and redirects to `/`.
            // Should that fail, the dashboard itself explains how to sign in.
            let path = monitor::sign_in_path(&state.dir, port).unwrap_or_else(|e| {
                eprintln!("{}: could not sign the window in: {e:#}", brand::NAME);
                "/".to_owned()
            });
            match Url::parse(&format!("http://127.0.0.1:{port}{path}")) {
                Ok(url) => {
                    if let Err(e) = window.navigate(url) {
                        show_error(window, &format!("Could not open the dashboard: {e}"));
                    }
                }
                Err(e) => show_error(window, &format!("Bad dashboard address: {e}")),
            }
        }
        Err(e) => {
            show_error(
                window,
                &format!(
                    "{e:#}\n\nYou can also start it yourself with `{} start -d`, then reopen this app.",
                    brand::BIN
                ),
            );
        }
    }
}

fn show_error(window: &WebviewWindow, message: &str) {
    // JSON-encode so the message is passed as a string literal, never as code.
    match serde_json::to_string(message) {
        Ok(lit) => {
            let _ = window.eval(format!("window.showError({lit})"));
        }
        Err(e) => eprintln!("{}: {e}", brand::NAME),
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Quit the app. A monitor this app started is stopped too; one started from a terminal keeps
/// running, since something else relies on it.
fn quit_app(app: &AppHandle, state: Arc<Monitor>) {
    let app = app.clone();
    std::thread::spawn(move || {
        if state.started_here.load(Ordering::Relaxed) {
            if let Err(e) = monitor::stop() {
                eprintln!("{}: {e:#}", brand::NAME);
            }
        }
        app.exit(0);
    });
}

/// Open an external link in the user's browser. The URL is already parsed, and it is passed
/// as a single argument (no shell).
fn open_in_browser(url: &Url) {
    let url = url.as_str();
    let r = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = r {
        eprintln!("{}: cannot open {url}: {e}", brand::NAME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).expect("url")
    }

    #[test]
    fn navigation_allow_list() {
        assert!(is_app_page(&url("tauri://localhost/index.html")));
        assert!(is_app_page(&url("http://tauri.localhost/index.html")));
        assert!(is_dashboard(&url("http://127.0.0.1:7420/sessions"), 7420));
        // The sign-in link the window opens first.
        assert!(is_dashboard(
            &url("http://127.0.0.1:7420/auth?k=00ff"),
            7420
        ));
        assert!(!is_dashboard(&url("http://127.0.0.1:7421/"), 7420));
        assert!(!is_dashboard(&url("http://127.0.0.1:7420/"), 0));
        assert!(!is_dashboard(&url("http://localhost:7420/"), 7420));
        assert!(!is_dashboard(&url("https://127.0.0.1:7420/"), 7420));
        assert!(!is_app_page(&url("https://example.com/")));
        // The host alone is not enough: the scheme must be the app's too.
        assert!(!is_app_page(&url("ftp://tauri.localhost/")));
        assert!(!is_app_page(&url("ws://tauri.localhost/")));
        assert!(!is_app_page(&url("tauri://evil.example/")));
        assert!(!is_app_page(&url("http://tauri.localhost:8080/")));
    }
}
