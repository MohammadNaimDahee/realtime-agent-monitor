//! `fleetperch service install|uninstall|status`: start the monitor when the user logs in.
//!
//! - macOS: a LaunchAgent (`~/Library/LaunchAgents/<label>.plist`) running `start` in the
//!   foreground under launchd, restarted only after a crash.
//! - Linux: a systemd user unit (`~/.config/systemd/user/fleetperch.service`), or an XDG
//!   autostart entry when `systemctl --user` is unavailable.
//! - Windows: a value under `HKCU\…\CurrentVersion\Run` (no admin rights needed).
//!
//! Everything is per user, shown before it is written, and removed again by `uninstall`.
//! The file generators are plain functions compiled on every platform so they are tested
//! everywhere; only the choice of which one to use depends on the OS.

use crate::paths::{self, DaemonInfo};
use crate::{daemon, init};
use anyhow::{bail, Context, Result};
use fleetperch_core::brand;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, clap::Args)]
pub struct ServiceArgs {
    #[command(subcommand)]
    cmd: ServiceCmd,
}

#[derive(Debug, clap::Subcommand)]
enum ServiceCmd {
    /// Start the monitor automatically when you log in (asks first).
    Install {
        /// Apply without asking.
        #[arg(long)]
        yes: bool,
        #[arg(long, default_value_t = brand::DEFAULT_PORT)]
        port: u16,
        /// Disable desktop notifications.
        #[arg(long)]
        no_notify: bool,
    },
    /// Stop starting at login and remove the service.
    Uninstall {
        /// Apply without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Show whether the login service is installed and running.
    Status,
}

/// How the monitor is started at login on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    LaunchAgent,
    Systemd,
    XdgAutostart,
    WindowsRun,
}

impl Kind {
    pub fn describe(self) -> &'static str {
        match self {
            Self::LaunchAgent => "launchd LaunchAgent",
            Self::Systemd => "systemd user service",
            Self::XdgAutostart => "XDG autostart entry",
            Self::WindowsRun => "Windows sign-in (Run key)",
        }
    }

    /// The service manager keeps it running and can restart it (vs. a one-shot login launch).
    fn supervised(self) -> bool {
        matches!(self, Self::LaunchAgent | Self::Systemd)
    }
}

/// What the login item runs.
#[derive(Debug, Clone)]
pub struct Launch {
    pub exe: PathBuf,
    /// Only set when not the default data directory.
    pub data_dir: Option<PathBuf>,
    pub port: u16,
    pub no_notify: bool,
    /// Where stdout/stderr go (supervised kinds; the others use `start -d`'s own log).
    pub log: PathBuf,
    /// Agent-location variables set in the installing shell. launchd and the systemd user
    /// manager don't inherit the shell's environment, so they are written into the service.
    pub env: Vec<(String, String)>,
}

/// Variables that tell FleetPerch where agents keep their data.
pub const AGENT_ENV: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "COPILOT_HOME",
    "OPENCODE_DATA_DIR",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
];

/// The `AGENT_ENV` variables set (and non-empty) right now.
pub fn agent_env() -> Vec<(String, String)> {
    AGENT_ENV
        .iter()
        .filter_map(|k| {
            let v = std::env::var(k).ok()?;
            (!v.trim().is_empty()).then(|| ((*k).to_owned(), v))
        })
        .collect()
}

impl Launch {
    /// Command-line arguments after the executable. Supervised kinds run in the foreground so
    /// the service manager sees the real process; the others detach.
    fn args(&self, detach: bool) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(d) = &self.data_dir {
            a.push("--data-dir".to_owned());
            a.push(d.to_string_lossy().into_owned());
        }
        a.push("start".to_owned());
        if detach {
            a.push("-d".to_owned());
        }
        a.push("--no-open".to_owned());
        if self.port != brand::DEFAULT_PORT {
            a.push("--port".to_owned());
            a.push(self.port.to_string());
        }
        if self.no_notify {
            a.push("--no-notify".to_owned());
        }
        a
    }
}

// ---------- file generators (pure, tested) ----------

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// LaunchAgent: started at login (`RunAtLoad`), restarted only when it exits with an error
/// (`KeepAlive.SuccessfulExit = false`), so `fleetperch stop` (a clean exit) stays stopped.
pub fn launchd_plist(label: &str, l: &Launch) -> String {
    let mut args = format!(
        "        <string>{}</string>\n",
        xml_escape(&l.exe.to_string_lossy())
    );
    for a in l.args(false) {
        args.push_str(&format!("        <string>{}</string>\n", xml_escape(&a)));
    }
    let log = xml_escape(&l.log.to_string_lossy());
    let mut env = String::new();
    if !l.env.is_empty() {
        env.push_str("    <key>EnvironmentVariables</key>\n    <dict>\n");
        for (k, v) in &l.env {
            env.push_str(&format!(
                "        <key>{}</key>\n        <string>{}</string>\n",
                xml_escape(k),
                xml_escape(v)
            ));
        }
        env.push_str("    </dict>\n");
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
{args}    </array>
{env}    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>StandardOutPath</key>
    <string>{log}</string>
    <key>StandardErrorPath</key>
    <string>{log}</string>
</dict>
</plist>
"#,
        label = xml_escape(label),
    )
}

/// One systemd command-line word: always quoted, with systemd's specifier (`%`) and
/// variable (`$`) characters doubled so paths are taken literally.
fn systemd_word(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn systemd_unit(l: &Launch) -> String {
    let mut exec = systemd_word(&l.exe.to_string_lossy());
    for a in l.args(false) {
        exec.push(' ');
        exec.push_str(&systemd_word(&a));
    }
    let log: String = l
        .log
        .to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('%', "%%");
    format!(
        "[Unit]\n\
         Description={name} monitor for AI coding agents\n\
         Documentation={home}\n\
         \n\
         [Service]\n\
         Type=simple\n\
         {env}ExecStart={exec}\n\
         Restart=on-failure\n\
         RestartSec=10\n\
         StandardOutput=append:{log}\n\
         StandardError=inherit\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        name = brand::NAME,
        home = env!("CARGO_PKG_HOMEPAGE"),
        env = l
            .env
            .iter()
            .map(|(k, v)| format!("Environment={}\n", systemd_word(&format!("{k}={v}"))))
            .collect::<String>(),
    )
}

/// One word of a desktop entry `Exec=` line (quoted per the Desktop Entry spec, then with
/// backslashes escaped once more for the string value, and `%` doubled).
fn desktop_word(s: &str) -> String {
    let mut quoted = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            c if c.is_control() => {}
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

pub fn xdg_desktop(l: &Launch) -> String {
    let mut exec = desktop_word(&l.exe.to_string_lossy());
    for a in l.args(true) {
        exec.push(' ');
        exec.push_str(&desktop_word(&a));
    }
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={name} monitor for AI coding agents\n\
         Exec={exec}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        name = brand::NAME,
    )
}

/// The `Run` key's command line: Windows quoting (double quotes around words with spaces).
pub fn windows_command(l: &Launch) -> String {
    let word = |s: &str| {
        if s.is_empty() || s.contains([' ', '\t']) {
            format!("\"{}\"", s.replace('"', ""))
        } else {
            s.replace('"', "")
        }
    };
    let mut cmd = format!("\"{}\"", l.exe.to_string_lossy().replace('"', ""));
    for a in l.args(true) {
        cmd.push(' ');
        cmd.push_str(&word(&a));
    }
    cmd
}

/// A Homebrew binary lives in a versioned Cellar directory that disappears on upgrade:
/// point the service at the stable `<prefix>/bin` link instead when it exists.
fn stable_exe(exe: &Path) -> PathBuf {
    let s = exe.to_string_lossy();
    if let Some((prefix, _)) = s.split_once("/Cellar/") {
        let link = Path::new(prefix).join("bin").join(brand::BIN);
        if link.exists() {
            return link;
        }
    }
    exe.to_path_buf()
}

// ---------- where things live ----------

const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn home() -> Result<PathBuf> {
    dirs::home_dir().context("cannot determine home directory")
}

fn launch_agent_path() -> Result<PathBuf> {
    Ok(home()?
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{}.plist", brand::SERVICE_LABEL)))
}

/// `$XDG_CONFIG_HOME` or `~/.config` (Linux conventions, also on other Unixes).
fn xdg_config() -> Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(d) => Ok(PathBuf::from(d)),
        None => Ok(home()?.join(".config")),
    }
}

fn unit_name() -> String {
    format!("{}.service", brand::BIN)
}

fn systemd_unit_path() -> Result<PathBuf> {
    Ok(xdg_config()?.join("systemd").join("user").join(unit_name()))
}

fn autostart_path() -> Result<PathBuf> {
    Ok(xdg_config()?
        .join("autostart")
        .join(format!("{}.desktop", brand::BIN)))
}

/// Run a command quietly; error with its output when it fails.
fn run(prog: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {prog}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = if msg.trim().is_empty() {
            String::from_utf8_lossy(&out.stdout)
        } else {
            msg
        };
        bail!("`{prog} {}` failed: {}", args.join(" "), msg.trim());
    }
    Ok(())
}

fn succeeds(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn launchd_domain() -> Result<String> {
    let out = Command::new("id")
        .arg("-u")
        .output()
        .context("running id -u")?;
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || uid.is_empty() || !uid.chars().all(|c| c.is_ascii_digit()) {
        bail!("cannot determine the user ID");
    }
    Ok(format!("gui/{uid}"))
}

fn systemd_user_available() -> bool {
    succeeds("systemctl", &["--user", "show-environment"])
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let dir = path
        .parent()
        .context("service file has no parent directory")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// The login item that would be installed on this OS now.
fn platform_kind() -> Result<Kind> {
    if cfg!(target_os = "macos") {
        Ok(Kind::LaunchAgent)
    } else if cfg!(windows) {
        Ok(Kind::WindowsRun)
    } else if cfg!(unix) {
        Ok(if systemd_user_available() {
            Kind::Systemd
        } else {
            Kind::XdgAutostart
        })
    } else {
        bail!("starting at login is not supported on this OS")
    }
}

/// An installed login item (read-only check).
#[derive(Debug)]
pub struct Installed {
    pub kind: Kind,
    /// File path, or the registry value for Windows.
    pub location: String,
    /// The file's text (empty for Windows), to see which data directory it serves.
    content: String,
}

pub fn installed() -> Option<Installed> {
    let file = |kind: Kind, path: Result<PathBuf>| {
        let path = path.ok()?;
        let content = std::fs::read_to_string(&path).ok()?;
        Some(Installed {
            kind,
            location: path.display().to_string(),
            content,
        })
    };
    if cfg!(target_os = "macos") {
        file(Kind::LaunchAgent, launch_agent_path())
    } else if cfg!(windows) {
        succeeds("reg", &["query", WINDOWS_RUN_KEY, "/v", brand::NAME]).then(|| Installed {
            kind: Kind::WindowsRun,
            location: format!(r"{WINDOWS_RUN_KEY}\{}", brand::NAME),
            content: String::new(),
        })
    } else {
        file(Kind::Systemd, systemd_unit_path())
            .or_else(|| file(Kind::XdgAutostart, autostart_path()))
    }
}

/// The `--data-dir` the service should pass: only when not the default.
fn service_data_dir(data_dir: Option<&PathBuf>) -> Result<Option<PathBuf>> {
    let explicit = data_dir.is_some() || std::env::var_os(brand::ENV_HOME).is_some();
    if !explicit {
        return Ok(None);
    }
    let d = paths::data_dir(data_dir)?;
    Ok(Some(std::path::absolute(&d).unwrap_or(d)))
}

impl Installed {
    /// Whether this login item runs the monitor for `dir_arg` (see `service_data_dir`).
    fn serves(&self, dir_arg: Option<&Path>) -> bool {
        match dir_arg {
            None => !self.content.contains("--data-dir"),
            Some(d) => self.content.contains(&*d.to_string_lossy()),
        }
    }
}

fn wait_running(dir: &Path, timeout: Duration) -> Option<DaemonInfo> {
    let end = Instant::now() + timeout;
    loop {
        if let Some(i) = daemon::running(dir) {
            return Some(i);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// If a supervising service (launchd / systemd) runs the monitor for this data directory,
/// restart it through the service so it stays supervised. `None`: no such service.
pub fn restart_managed(data_dir: Option<&PathBuf>) -> Result<Option<DaemonInfo>> {
    let Some(inst) = installed().filter(|i| i.kind.supervised()) else {
        return Ok(None);
    };
    if !inst.serves(service_data_dir(data_dir)?.as_deref()) {
        return Ok(None);
    }
    let dir = paths::data_dir(data_dir)?;
    // A clean stop first: the service manager does not restart a clean exit, and a monitor
    // started outside the service would otherwise keep the port.
    daemon::stop(&dir)?;
    match inst.kind {
        Kind::LaunchAgent => {
            let target = format!("{}/{}", launchd_domain()?, brand::SERVICE_LABEL);
            if run("launchctl", &["kickstart", "-k", &target]).is_err() {
                // Not loaded (for example after `launchctl bootout`): load it again.
                run(
                    "launchctl",
                    &["bootstrap", &launchd_domain()?, &inst.location],
                )?;
            }
        }
        Kind::Systemd => run("systemctl", &["--user", "restart", &unit_name()])?,
        Kind::XdgAutostart | Kind::WindowsRun => return Ok(None),
    }
    match wait_running(&dir, Duration::from_secs(15)) {
        Some(i) => Ok(Some(i)),
        None => bail!(
            "the {} did not start {}. See {}",
            inst.kind.describe(),
            brand::NAME,
            dir.join("daemon.log").display()
        ),
    }
}

/// After `fleetperch stop`: say that a login service will start it again.
pub fn note_after_stop() {
    if let Some(i) = installed() {
        println!(
            "It starts again at your next login ({}). `{} service uninstall` turns that off.",
            i.kind.describe(),
            brand::BIN
        );
    }
}

pub fn run_cmd(data_dir: Option<&PathBuf>, args: ServiceArgs) -> Result<()> {
    match args.cmd {
        ServiceCmd::Install {
            yes,
            port,
            no_notify,
        } => install(data_dir, yes, port, no_notify),
        ServiceCmd::Uninstall { yes } => uninstall(data_dir, yes),
        ServiceCmd::Status => status(data_dir),
    }
}

fn install(data_dir: Option<&PathBuf>, yes: bool, port: u16, no_notify: bool) -> Result<()> {
    let kind = platform_kind()?;
    let dir = paths::ensure_data_dir(data_dir)?;
    let exe = std::env::current_exe().context("locating the fleetperch binary")?;
    let exe = stable_exe(&exe);
    if exe.components().any(|c| c.as_os_str() == "target") {
        eprintln!(
            "note: the service will run a development build ({}).",
            exe.display()
        );
    }
    let launch = Launch {
        exe,
        data_dir: service_data_dir(data_dir)?,
        port,
        no_notify,
        log: dir.join("daemon.log"),
        env: agent_env(),
    };

    let (location, content, then) = match kind {
        Kind::LaunchAgent => {
            let p = launch_agent_path()?;
            let domain = launchd_domain()?;
            let then = vec![format!("launchctl bootstrap {domain} {}", p.display())];
            (p, launchd_plist(brand::SERVICE_LABEL, &launch), then)
        }
        Kind::Systemd => (
            systemd_unit_path()?,
            systemd_unit(&launch),
            vec![
                "systemctl --user daemon-reload".to_owned(),
                format!("systemctl --user enable --now {}", unit_name()),
            ],
        ),
        Kind::XdgAutostart => (autostart_path()?, xdg_desktop(&launch), Vec::new()),
        Kind::WindowsRun => {
            let cmd = windows_command(&launch);
            println!(
                "{} will start when you sign in to Windows. This adds the value \"{}\" to\n{WINDOWS_RUN_KEY}:\n\n  {cmd}\n",
                brand::NAME,
                brand::NAME
            );
            if !yes && !init::confirm("Apply this change?") {
                println!("No changes made.");
                return Ok(());
            }
            run(
                "reg",
                &[
                    "add",
                    WINDOWS_RUN_KEY,
                    "/v",
                    brand::NAME,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &cmd,
                    "/f",
                ],
            )?;
            println!(
                "Done. {} starts at your next sign-in. Undo with `{} service uninstall`.",
                brand::NAME,
                brand::BIN
            );
            return Ok(());
        }
    };

    let current = std::fs::read_to_string(&location).ok();
    if current.as_deref() == Some(content.as_str()) && wait_running(&dir, Duration::ZERO).is_some()
    {
        println!(
            "{} is already installed as a {} ({}).",
            brand::NAME,
            kind.describe(),
            location.display()
        );
        return Ok(());
    }
    println!(
        "{} will start when you log in, as a {}.\n",
        brand::NAME,
        kind.describe()
    );
    println!(
        "{} {}:\n",
        if current.is_some() {
            "Replace"
        } else {
            "Write"
        },
        location.display()
    );
    println!("{content}");
    if !then.is_empty() {
        println!("Then run:\n");
        for c in &then {
            println!("  {c}");
        }
        println!();
    }
    if kind.supervised() && daemon::running(&dir).is_some() {
        println!("The running monitor is restarted under the service.\n");
    }
    if !yes && !init::confirm("Apply this change?") {
        println!("No changes made.");
        return Ok(());
    }

    match kind {
        Kind::LaunchAgent => {
            let domain = launchd_domain()?;
            // Unload an earlier version of ours, then make sure nothing else holds the port.
            let _ = run(
                "launchctl",
                &["bootout", &format!("{domain}/{}", brand::SERVICE_LABEL)],
            );
            daemon::stop(&dir)?;
            write_atomic(&location, &content)?;
            run(
                "launchctl",
                &["bootstrap", &domain, &location.to_string_lossy()],
            )?;
        }
        Kind::Systemd => {
            daemon::stop(&dir)?;
            write_atomic(&location, &content)?;
            run("systemctl", &["--user", "daemon-reload"])?;
            run("systemctl", &["--user", "enable", &unit_name()])?;
            run("systemctl", &["--user", "restart", &unit_name()])?;
        }
        Kind::XdgAutostart => {
            write_atomic(&location, &content)?;
            println!(
                "Done. {} starts at your next login. Undo with `{} service uninstall`.",
                brand::NAME,
                brand::BIN
            );
            if daemon::running(&dir).is_none() {
                println!("Start it now with `{} start -d`.", brand::BIN);
            }
            return Ok(());
        }
        Kind::WindowsRun => {}
    }
    match wait_running(&dir, Duration::from_secs(15)) {
        Some(i) => daemon::print_started(&i),
        None => println!(
            "Installed, but {} did not answer yet. See {}",
            brand::NAME,
            launch.log.display()
        ),
    }
    println!("Undo with `{} service uninstall`.", brand::BIN);
    Ok(())
}

fn uninstall(data_dir: Option<&PathBuf>, yes: bool) -> Result<()> {
    let Some(inst) = installed() else {
        println!("No {} login service is installed.", brand::NAME);
        return Ok(());
    };
    if !yes
        && !init::confirm(&format!(
            "Remove the {} {} ({})? The monitor stops if the service is running it.",
            brand::NAME,
            inst.kind.describe(),
            inst.location
        ))
    {
        println!("No changes made.");
        return Ok(());
    }
    match inst.kind {
        Kind::LaunchAgent => {
            let target = format!("{}/{}", launchd_domain()?, brand::SERVICE_LABEL);
            // Fails harmlessly when it is not loaded.
            let _ = run("launchctl", &["bootout", &target]);
            std::fs::remove_file(&inst.location)
                .with_context(|| format!("removing {}", inst.location))?;
        }
        Kind::Systemd => {
            if let Err(e) = run("systemctl", &["--user", "disable", "--now", &unit_name()]) {
                tracing::warn!("{e:#}");
            }
            std::fs::remove_file(&inst.location)
                .with_context(|| format!("removing {}", inst.location))?;
            let _ = run("systemctl", &["--user", "daemon-reload"]);
        }
        Kind::XdgAutostart => std::fs::remove_file(&inst.location)
            .with_context(|| format!("removing {}", inst.location))?,
        Kind::WindowsRun => run("reg", &["delete", WINDOWS_RUN_KEY, "/v", brand::NAME, "/f"])?,
    }
    println!("Removed. {} no longer starts at login.", brand::NAME);
    let dir = paths::data_dir(data_dir)?;
    if daemon::running(&dir).is_none() {
        println!("Start it by hand with `{} start -d`.", brand::BIN);
    }
    Ok(())
}

fn status(data_dir: Option<&PathBuf>) -> Result<()> {
    let dir = paths::data_dir(data_dir)?;
    match installed() {
        None => println!(
            "No login service. Install one with `{} service install`.",
            brand::BIN
        ),
        Some(i) => {
            let state = match i.kind {
                Kind::LaunchAgent => {
                    let target = format!("{}/{}", launchd_domain()?, brand::SERVICE_LABEL);
                    if succeeds("launchctl", &["print", &target]) {
                        "loaded"
                    } else {
                        "not loaded (it loads at your next login)"
                    }
                }
                Kind::Systemd => {
                    if succeeds(
                        "systemctl",
                        &["--user", "is-enabled", "--quiet", &unit_name()],
                    ) {
                        "enabled"
                    } else {
                        "disabled"
                    }
                }
                Kind::XdgAutostart | Kind::WindowsRun => "starts at login",
            };
            println!(
                "Installed: {} at {} ({state})",
                i.kind.describe(),
                i.location
            );
            if !i.serves(service_data_dir(data_dir)?.as_deref()) {
                println!("  note: it runs the monitor for a different data directory.");
            }
        }
    }
    match daemon::running(&dir) {
        Some(i) => println!(
            "{} is running: http://127.0.0.1:{} (pid {})",
            brand::NAME,
            i.port,
            i.pid
        ),
        None => println!("{} is not running.", brand::NAME),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch {
            exe: PathBuf::from("/Users/me/My Apps/fleetperch"),
            data_dir: None,
            port: brand::DEFAULT_PORT,
            no_notify: false,
            env: vec![],
            log: PathBuf::from("/Users/me/.fleetperch/daemon.log"),
        }
    }

    #[test]
    fn plist_runs_foreground_start_and_restarts_only_on_crash() {
        let p = launchd_plist(brand::SERVICE_LABEL, &launch());
        assert!(p.contains("<key>Label</key>\n    <string>com.fleetperch.daemon</string>"));
        assert!(p.contains(
            "<array>\n        <string>/Users/me/My Apps/fleetperch</string>\n        <string>start</string>\n        <string>--no-open</string>\n    </array>"
        ));
        assert!(
            !p.contains("<string>-d</string>"),
            "launchd must supervise the real process"
        );
        assert!(p.contains("<key>SuccessfulExit</key>\n        <false/>"));
        assert!(p.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(p.contains("<string>/Users/me/.fleetperch/daemon.log</string>"));
    }

    #[test]
    fn plist_escapes_xml_and_passes_options() {
        let mut l = launch();
        l.exe = PathBuf::from("/tmp/a&b<c>/fleetperch");
        l.data_dir = Some(PathBuf::from("/data/x\"y"));
        l.port = 7500;
        l.no_notify = true;
        let p = launchd_plist(brand::SERVICE_LABEL, &l);
        assert!(p.contains("<string>/tmp/a&amp;b&lt;c&gt;/fleetperch</string>"));
        assert!(p.contains(
            "<string>--data-dir</string>\n        <string>/data/x&quot;y</string>\n        <string>start</string>"
        ));
        assert!(p.contains("<string>--port</string>\n        <string>7500</string>"));
        assert!(p.contains("<string>--no-notify</string>"));
    }

    #[test]
    fn agent_locations_are_written_into_the_service() {
        let mut l = launch();
        l.env = vec![("CODEX_HOME".into(), "/data/my codex&co".into())];
        let plist = launchd_plist("com.example", &l);
        assert!(plist.contains("<key>EnvironmentVariables</key>"));
        assert!(
            plist.contains("<key>CODEX_HOME</key>\n        <string>/data/my codex&amp;co</string>")
        );
        let unit = systemd_unit(&l);
        assert!(unit.contains("Environment=\"CODEX_HOME=/data/my codex&co\"\nExecStart="));
        assert!(!launchd_plist("com.example", &launch()).contains("EnvironmentVariables"));
    }

    #[test]
    fn systemd_unit_quotes_and_escapes() {
        let mut l = launch();
        l.exe = PathBuf::from("/home/me/bin dir/fleet%perch");
        l.log = PathBuf::from("/home/me/.fleetperch/daemon.log");
        let u = systemd_unit(&l);
        assert!(
            u.contains("ExecStart=\"/home/me/bin dir/fleet%%perch\" \"start\" \"--no-open\"\n"),
            "{u}"
        );
        assert!(u.contains("Restart=on-failure\n"));
        assert!(u.contains("StandardOutput=append:/home/me/.fleetperch/daemon.log\n"));
        assert!(u.contains("[Install]\nWantedBy=default.target\n"));
        assert_eq!(systemd_word("a\"b\\c$d"), "\"a\\\"b\\\\c$$d\"");
    }

    #[test]
    fn desktop_entry_detaches() {
        let d = xdg_desktop(&launch());
        assert!(d.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(
            d.contains("Exec=\"/Users/me/My Apps/fleetperch\" \"start\" \"-d\" \"--no-open\"\n"),
            "{d}"
        );
        assert_eq!(desktop_word("a$b\\c%"), "\"a\\\\$b\\\\\\\\c%%\"");
    }

    #[test]
    fn windows_command_quotes_paths() {
        let mut l = launch();
        l.exe = PathBuf::from(r"C:\Program Files\FleetPerch\fleetperch.exe");
        l.data_dir = Some(PathBuf::from(r"D:\my data"));
        assert_eq!(
            windows_command(&l),
            r#""C:\Program Files\FleetPerch\fleetperch.exe" --data-dir "D:\my data" start -d --no-open"#
        );
    }

    #[test]
    fn serves_matches_data_dir() {
        let inst = |content: &str| Installed {
            kind: Kind::Systemd,
            location: String::new(),
            content: content.into(),
        };
        let default = inst(&systemd_unit(&launch()));
        assert!(default.serves(None));
        assert!(!default.serves(Some(Path::new("/other"))));
        let mut l = launch();
        l.data_dir = Some(PathBuf::from("/other"));
        let custom = inst(&systemd_unit(&l));
        assert!(custom.serves(Some(Path::new("/other"))));
        assert!(!custom.serves(None));
    }

    #[test]
    fn homebrew_cellar_path_is_kept_when_no_stable_link() {
        let p = Path::new("/nonexistent-prefix/Cellar/fleetperch/0.2.0/bin/fleetperch");
        assert_eq!(stable_exe(p), p);
    }
}
