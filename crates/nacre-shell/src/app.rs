// SPDX-License-Identifier: GPL-3.0-only
//! On-demand app mode (B0052, ADR 0005). The same binary runs as `nacre-shell --app NAME [ARG]`:
//! one window or the selector prompt's panel, its own daemon connection as a plain client (never a
//! second UI provider), no bar and no primary surface. The process ends when its window or panel
//! closes. The AI sidebar is not an app: it is a panel group of the shell (`popouts::chat`).
//!
//! Two halves share this file: [`Host`] runs in the always-on shell (find the running app and
//! forward the request, or start it) and [`run`] is the app process. The shell holds no app
//! state beyond one path; everything an app allocates dies with its process.
use crate::{
    colors as colors_app, nacre_source, placement, prefs, prompt, settings, welcome, widgets,
};
use bead::{
    render::Palette,
    services::ipc::{self, Call, Reply},
    wayland::{Options, Panels},
};
use serde_json::{Value, json};
use std::os::unix::fs::FileTypeExt;
use std::{
    collections::BTreeMap,
    error::Error,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Apps the shell can start. A third-party app adds a branch to [`run`] and a route in
/// `commands::map_views`; the launch, single-instance and exit rules are shared.
pub const APPS: [&str; 7] = [
    "settings", "colors", "welcome", "prompt", "widgets", "brain", "ai",
];

/// Topics every app follows: Nacre's text catalog and the settings that shape the look.
const TOPICS: [&str; 7] = [
    "daemon",
    "i18n",
    prefs::DESKTOP,
    prefs::DASHBOARD,
    prefs::PROFILE,
    prefs::LAUNCHER_LAYOUT,
    prefs::POWER,
];

pub struct Host {
    exe: PathBuf,
    /// Effective shell command socket (`nacre clipboard` and other routed commands).
    command: PathBuf,
    /// Parent shell command socket for app-originated events, when this host is itself an app.
    parent: Option<PathBuf>,
    app_name: Option<String>,
    dir: PathBuf,
    daemon: Option<PathBuf>,
    palette: PathBuf,
    /// `nacre-helper`, whose `launch-app` starts apps in their own scope (N0216).
    launcher: PathBuf,
}
static HOST: OnceLock<Host> = OnceLock::new();
/// The shell's compositor backend, set once it exists: an app opened again is brought into focus through it.
static BACKEND: OnceLock<Arc<crate::backends::Native>> = OnceLock::new();
pub fn set_backend(backend: Arc<crate::backends::Native>) {
    let _ = BACKEND.set(backend);
}
/// The presentation palette the shell last committed (B0056): an app starts with it, so it wears the wallpaper's colours
/// and not the bundle's static ones.
static LIVE: std::sync::Mutex<Option<BTreeMap<String, [u8; 4]>>> = std::sync::Mutex::new(None);
pub fn configured() -> bool {
    HOST.get().is_some()
}
pub fn set_live_palette(palette: &BTreeMap<String, [u8; 4]>) {
    *LIVE.lock().unwrap_or_else(|p| p.into_inner()) = Some(palette.clone());
}
/// Orient format 1 file of the live palette beside the app sockets (owner-only directory), if one has arrived.
fn live_palette_file(dir: &Path) -> Option<PathBuf> {
    let live = LIVE.lock().unwrap_or_else(|p| p.into_inner()).clone()?;
    let colours: serde_json::Map<String, Value> = live
        .iter()
        .map(|(role, c)| {
            (
                role.clone(),
                json!(format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])),
            )
        })
        .collect();
    let path = dir.join("palette-live.json");
    std::fs::write(
        &path,
        json!({"formatVersion": 1, "colours": colours}).to_string(),
    )
    .ok()?;
    Some(path)
}

/// Called once by the shell: app sockets live beside its command socket (owner-only directory).
pub fn configure(command_socket: &Path, daemon: Option<PathBuf>, palette: PathBuf) {
    configure_host(command_socket, None, None, daemon, palette);
}

/// Called by an app child with its own panel socket and the parent shell socket.
fn configure_host(
    command_socket: &Path,
    parent: Option<PathBuf>,
    app_name: Option<String>,
    daemon: Option<PathBuf>,
    palette: PathBuf,
) {
    let (Some(dir), Ok(exe)) = (command_socket.parent(), std::env::current_exe()) else {
        return;
    };
    let _ = HOST.set(Host {
        exe,
        command: parent.clone().unwrap_or_else(|| command_socket.into()),
        parent,
        app_name,
        dir: dir.into(),
        daemon,
        palette,
        launcher: crate::prompt::helper_binary(),
    });
}
fn configure_child(
    command_socket: &Path,
    parent: Option<PathBuf>,
    app_name: String,
    daemon: Option<PathBuf>,
    palette: PathBuf,
) {
    configure_host(command_socket, parent, Some(app_name), daemon, palette);
}
#[derive(Debug, PartialEq, Eq)]
struct WidgetRuntimePaths {
    directory: PathBuf,
    daemon: PathBuf,
    command: PathBuf,
    parent: PathBuf,
    palette: PathBuf,
}
fn widget_runtime_paths(
    runtime_dir: Option<&Path>,
    daemon_env: Option<&Path>,
) -> Option<WidgetRuntimePaths> {
    let runtime_dir = runtime_dir.filter(|path| path.is_absolute());
    let daemon_env = daemon_env.filter(|path| path.is_absolute());
    let directory = runtime_dir
        .map(|path| path.join("nacre"))
        .or_else(|| daemon_env.and_then(Path::parent).map(Path::to_path_buf))?;
    Some(WidgetRuntimePaths {
        daemon: daemon_env
            .map(Path::to_path_buf)
            .unwrap_or_else(|| directory.join("daemon.sock")),
        command: directory.join("app-widgets.sock"),
        parent: directory.join("bead-command.sock"),
        palette: directory.join("palette-live.json"),
        directory,
    })
}
fn is_socket(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket())
}
/// Fill only absent paths for the no-argument Widgets entry. Other app modes and explicit/private
/// app invocations keep their caller-owned sockets, palette, output and daemon settings.
fn apply_widget_runtime_defaults(
    name: &str,
    daemon: &mut Option<PathBuf>,
    command: &mut Option<PathBuf>,
    parent: &mut Option<PathBuf>,
    palette: &mut PathBuf,
    palette_explicit: bool,
    paths: Option<WidgetRuntimePaths>,
) -> bool {
    if name != "widgets" {
        return false;
    }
    let Some(paths) = paths else { return false };
    if daemon.is_none() && is_socket(&paths.daemon) {
        *daemon = Some(paths.daemon.clone());
    }
    if paths.directory.is_dir() {
        if command.is_none() {
            *command = Some(paths.command.clone());
        }
        if parent.is_none() && is_socket(&paths.parent) {
            *parent = Some(paths.parent.clone());
        }
    }
    if !palette_explicit && paths.palette.is_file() {
        *palette = paths.palette;
    }
    true
}
fn open_existing_widget(socket: &Path) -> Result<bool, String> {
    if !is_socket(socket) {
        return Ok(false);
    }
    let call = Call {
        version: 1,
        id: 1,
        target: "bead.window".into(),
        method: "open".into(),
        args: Vec::new(),
        output: None,
    };
    match ipc::call(socket, &call, Duration::from_millis(300)) {
        Ok(reply) => match reply.error {
            Some(error) => Err(error.message),
            None => Ok(true),
        },
        Err(_) => Ok(false),
    }
}
/// Let the running shell supply its current palette and single-instance launch arguments.
fn open_parent_widget(socket: &Path) -> Result<bool, String> {
    if !is_socket(socket) {
        return Ok(false);
    }
    let call = Call {
        version: 1,
        id: 1,
        target: "widgets".into(),
        method: "open".into(),
        args: Vec::new(),
        output: None,
    };
    match ipc::call(socket, &call, Duration::from_millis(300)) {
        Ok(reply) => match reply.error {
            Some(error) => Err(error.message),
            None => Ok(true),
        },
        Err(_) => Ok(false),
    }
}
/// Runs a no-argument `nacre <method>` command through the shell's own socket (a tile that opens the launcher).
pub fn command(method: &str) -> bool {
    command_with(method, &[])
}
/// As [`command`], with string arguments (`nacre mode wallpaper` opens Strand).
pub fn command_with(method: &str, args: &[&str]) -> bool {
    shell_call("nacre", method, args)
}
/// Opens (`open`) or toggles (`toggle`) the AI sidebar, a panel group of the shell.
pub fn chat(method: &str) -> bool {
    shell_call("bead.panel", method, &["chat"])
}
fn shell_call(target: &str, method: &str, args: &[&str]) -> bool {
    let Some(host) = HOST.get() else {
        return false;
    };
    let call = Call {
        version: 1,
        id: 1,
        target: target.into(),
        method: method.into(),
        args: args.iter().map(|a| Value::String((*a).into())).collect(),
        output: None,
    };
    ipc::call(&host.command, &call, Duration::from_millis(800))
        .is_ok_and(|reply| reply.error.is_none())
}
/// Widgets app children use the owner-only parent command socket for the private drag bridge.
pub(crate) fn widget_private_call_timeout(
    method: &str,
    payload: Value,
    timeout: Duration,
) -> Result<(), String> {
    let host = HOST.get().ok_or("app host unavailable")?;
    if !is_widgets_child(host.app_name.as_deref()) {
        return Err("private Widgets relay is available only to the Widgets app".into());
    }
    let parent = host
        .parent
        .as_ref()
        .ok_or("Widgets app has no parent host")?;
    let call = Call {
        version: 1,
        id: 1,
        target: "bead.widgets".into(),
        method: method.into(),
        args: vec![payload],
        output: None,
    };
    let reply = ipc::call(parent, &call, timeout)?;
    if let Some(error) = reply.error {
        return Err(error.message);
    }
    Ok(())
}
fn is_widgets_child(app_name: Option<&str>) -> bool {
    app_name == Some("widgets")
}
/// Send a terminal Widgets drag outcome to the already-running app's private window socket.
fn widget_feedback_at(
    socket: &Path,
    pid: u32,
    generation: u64,
    epoch: u64,
    success: bool,
    error: &str,
) -> Result<(), String> {
    let call = Call {
        version: 1,
        id: 1,
        target: "bead.widgets".into(),
        method: "drag-feedback".into(),
        args: vec![
            json!({"app":"nacre-widgets","pid":pid,"generation":generation,"epoch":epoch,
            "success":success,"error":error}),
        ],
        output: None,
    };
    let reply = ipc::call(socket, &call, Duration::from_millis(150))?;
    if let Some(error) = reply.error {
        return Err(error.message);
    }
    Ok(())
}
pub(crate) fn widget_feedback(
    pid: u32,
    generation: u64,
    epoch: u64,
    success: bool,
    error: &str,
) -> Result<(), String> {
    let host = HOST.get().ok_or("app host unavailable")?;
    if host.app_name.is_some() {
        return Err("Widgets feedback is parent-only".into());
    }
    widget_feedback_at(
        &host.socket("widgets"),
        pid,
        generation,
        epoch,
        success,
        error,
    )
}
pub(crate) fn widget_history_feedback(
    pid: u32,
    generation: u64,
    epoch: Option<u64>,
    previous_document: Value,
    previous_revision: u64,
    document: Value,
    revision: u64,
) -> Result<(), String> {
    let host = HOST.get().ok_or("app host unavailable")?;
    if host.app_name.is_some() {
        return Err("Widgets feedback is parent-only".into());
    }
    let mut payload = json!({"app":"nacre-widgets","pid":pid,"generation":generation,
        "kind":"history","success":true,"error":"","previous_document":previous_document,
        "previous_revision":previous_revision,"document":document,"revision":revision});
    if let Some(epoch) = epoch {
        payload["epoch"] = json!(epoch)
    }
    let call = Call {
        version: 1,
        id: 1,
        target: "bead.widgets".into(),
        method: "drag-feedback".into(),
        args: vec![payload],
        output: None,
    };
    let reply = ipc::call(&host.socket("widgets"), &call, Duration::from_millis(150))?;
    if let Some(error) = reply.error {
        return Err(error.message);
    }
    Ok(())
}
/// Open, deep-link or toggle an app for a routed command. Never blocks on the app's startup.
pub fn route(id: u64, name: &str, method: &str, args: &[Value]) -> Reply {
    route_on(id, name, method, args, None)
}
/// B0194: the compositor-focused output, set once by the shell.
static FOCUSED: OnceLock<bead::wayland::FocusedOutput> = OnceLock::new();
pub fn set_focused_output(probe: bead::wayland::FocusedOutput) {
    let _ = FOCUSED.set(probe);
}
/// As [`route`], for an app panel that opens on `output`; none means the focused output
/// (keyboard and IPC), while pointer-driven callers pass the output under the pointer.
pub fn route_on(id: u64, name: &str, method: &str, args: &[Value], output: Option<&str>) -> Reply {
    let focused = output
        .is_none()
        .then(|| FOCUSED.get().and_then(|probe| probe()))
        .flatten();
    let output = output.or(focused.as_deref());
    match HOST.get() {
        Some(host) => host.route_on(id, name, method, args, output),
        None => Reply::error(id, "unavailable", "apps are not configured in this shell"),
    }
}

/// The selector prompt route (`menuPrompt open|cancel ID`).
pub fn prompt(id: u64, method: &str, ident: &str) -> Reply {
    match HOST.get() {
        Some(host) => host.prompt(id, method, ident),
        None => Reply::error(id, "unavailable", "apps are not configured in this shell"),
    }
}

impl Host {
    pub fn socket(&self, name: &str) -> PathBuf {
        self.dir.join(format!("app-{name}.sock"))
    }
    #[cfg(test)]
    pub fn route(&self, id: u64, name: &str, method: &str, args: &[Value]) -> Reply {
        self.route_on(id, name, method, args, None)
    }
    pub fn route_on(
        &self,
        id: u64,
        name: &str,
        method: &str,
        args: &[Value],
        output: Option<&str>,
    ) -> Reply {
        if !APPS.contains(&name) {
            return Reply::error(id, "unknown_app", "no such app");
        }
        // Windows take the open call (a second open deep-links the running one); the prompt's
        // panel the given panel method.
        let (target, method) = if matches!(
            name,
            "settings" | "colors" | "welcome" | "widgets" | "brain" | "ai"
        ) {
            ("bead.window", "open")
        } else {
            ("bead.panel", method)
        };
        let call = Call {
            version: 1,
            id: 1,
            target: target.into(),
            method: method.into(),
            args: args.to_vec(),
            output: output.map(str::to_owned),
        };
        let window = target == "bead.window";
        // A deploy swaps the binary: a window app still running the old one is quit and started fresh.
        if !(window && self.replace_stale(name)) {
            match ipc::call(&self.socket(name), &call, Duration::from_millis(800)) {
                Ok(reply) if reply.error.is_none() => {
                    if window {
                        focus_window(&format!("nacre-{name}"));
                    }
                    return Reply::ok(id, Value::Null);
                }
                Ok(reply) => {
                    let error = reply.error.expect("checked");
                    return Reply::error(id, &error.code, error.message);
                }
                Err(_) => {}
            }
        }
        match self.spawn(name, args) {
            Ok(()) => Reply::ok(id, Value::Null),
            Err(error) => Reply::error(id, "spawn", error),
        }
    }
    /// True when the running window app was replaced and has quit (its socket is gone), so the caller starts a
    /// fresh one. A stale app that stays up (no clean quit) is kept and focused instead; nothing is ever killed.
    fn replace_stale(&self, name: &str) -> bool {
        let socket = self.socket(name);
        let (Some(exe), Ok(current)) = (peer_exe(&socket), std::env::current_exe()) else {
            return false;
        };
        if !stale_exe(&exe, &current.to_string_lossy()) {
            return false;
        }
        quit_window(&socket, name, 20)
    }
    /// B0093 selector prompt. `open` starts the prompt app for a request. One that is still up is the previous
    /// prompt closing (a chained `pick` then `input`) or a stale one of a killed tool (the tool's own lock makes
    /// two live prompts impossible): it is closed and given a second to leave before the new one starts.
    /// `cancel` closes the prompt that is up and never starts one.
    pub fn prompt(&self, id: u64, method: &str, ident: &str) -> Reply {
        let call = |method: &str| Call {
            version: 1,
            id: 1,
            target: "bead.panel".into(),
            method: method.into(),
            args: vec![],
            output: None,
        };
        let socket = self.socket("prompt");
        let up = || ipc::call(&socket, &call("state"), Duration::from_millis(300)).is_ok();
        if method == "cancel" {
            if up() {
                let _ = ipc::call(&socket, &call("close"), Duration::from_millis(800));
            }
            return Reply::ok(id, Value::Null);
        }
        if up() {
            let _ = ipc::call(&socket, &call("close"), Duration::from_millis(800));
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                if !up() {
                    break;
                }
            }
            if up() {
                return Reply::error(id, "busy", "another selector is still open");
            }
        }
        match self.spawn("prompt", &[json!(ident)]) {
            Ok(()) => Reply::ok(id, Value::Null),
            Err(error) => Reply::error(id, "spawn", error),
        }
    }
    /// Starts the app detached from the shell's stdio. Single-instance is the socket bind: a
    /// second process that loses the race exits at once.
    fn spawn(&self, name: &str, args: &[Value]) -> Result<(), String> {
        use std::os::unix::process::CommandExt;
        let mut app = vec![self.exe.to_string_lossy().into_owned()];
        app.extend(["--app".into(), name.into()]);
        for arg in args.iter().filter_map(Value::as_str) {
            app.push(arg.into());
        }
        app.extend([
            "--command-socket".into(),
            self.socket(name).to_string_lossy().into_owned(),
        ]);
        app.extend([
            "--host-socket".into(),
            self.command.to_string_lossy().into_owned(),
        ]);
        app.extend([
            "--palette".into(),
            live_palette_file(&self.dir)
                .unwrap_or_else(|| self.palette.clone())
                .to_string_lossy()
                .into_owned(),
        ]);
        if let Some(daemon) = &self.daemon {
            app.extend([
                "--daemon-socket".into(),
                daemon.to_string_lossy().into_owned(),
            ]);
        }
        // Harness only: keep an app's profile output (BEAD_APP_LOG_DIR) instead of discarding it.
        let stdout = std::env::var_os("BEAD_APP_LOG_DIR")
            .and_then(|dir| {
                std::fs::File::create(std::path::Path::new(&dir).join(format!("app-{name}.log")))
                    .ok()
            })
            .map_or_else(Stdio::null, Stdio::from);
        let mut child = bead::services::process::command(&self.launcher)
            .arg("launch-app")
            .args(app)
            .stdin(Stdio::null())
            .stdout(stdout)
            // An app's diagnostics (errors, LIP_TAB) join the shell's journal instead of vanishing.
            .stderr(Stdio::inherit())
            .process_group(0)
            .spawn()
            .map_err(|e| format!("{name}: {e}"))?;
        // Reap the scoped-launch bridge when it exits; closing the app leaves no zombie.
        std::thread::Builder::new()
            .name("bead-app-reap".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let _ = child.wait();
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Asks a window app to quit through `bead.window close`, the path its own window close takes (it saves what it saves
/// on close). The app host reports no unsaved state, so an app that does not answer or leave within `polls` x 50 ms is
/// kept and focused, never killed.
fn quit_window(socket: &Path, name: &str, polls: u32) -> bool {
    let close = Call {
        version: 1,
        id: 1,
        target: "bead.window".into(),
        method: "close".into(),
        args: vec![],
        output: None,
    };
    if ipc::call(socket, &close, Duration::from_millis(800)).is_ok_and(|r| r.error.is_none()) {
        for _ in 0..polls {
            if ipc::call(socket, &close, Duration::from_millis(50)).is_err() {
                eprintln!("APP_STALE name={name} kept=false");
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    eprintln!("APP_STALE name={name} kept=true reason=no_quit");
    false
}
/// The AI sidebar is the shell's own panel group now (panel-apps Addendum A). The parked chat child an older shell
/// started (`--app chat --parked`, in its own scope) outlives the upgrade's shell restart and would hold its memory,
/// its `ai.chat` lease and any open panel until logout: it is asked once to quit, off the start path.
// shortcut: remove after one release, once no desktop can still run the parked chat child.
pub fn quit_old_chat() {
    if let Some(socket) = HOST.get().map(|host| host.socket("chat")) {
        let _ = std::thread::Builder::new()
            .name("bead-old-chat".into())
            .spawn(move || quit_parked_chat(&socket));
    }
}
fn quit_parked_chat(socket: &Path) {
    use std::os::unix::fs::FileTypeExt;
    if !std::fs::symlink_metadata(socket).is_ok_and(|meta| meta.file_type().is_socket()) {
        return;
    }
    quit_window(socket, "chat", 20);
    // Gone, or nothing listening: the path is stale. A child that stays up keeps it (nothing is killed).
    if std::os::unix::net::UnixStream::connect(socket).is_err() {
        let _ = std::fs::remove_file(socket);
    }
}
const DELETED: &str = " (deleted)";
/// A deploy replaces the shell binary: an app whose `/proc/PID/exe` differs from the running shell's is stale.
/// A shell that is itself stale (its own link ends in " (deleted)") cannot name a binary to start, so nothing is.
fn stale_exe(app_exe: &str, shell_exe: &str) -> bool {
    !shell_exe.ends_with(DELETED) && app_exe != shell_exe
}
/// The executable of the process listening on an app socket, from the socket's peer credentials.
fn peer_exe(socket: &Path) -> Option<String> {
    use std::os::fd::AsRawFd;
    let stream = std::os::unix::net::UnixStream::connect(socket).ok()?;
    let mut cred = nix::libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of::<nix::libc::ucred>() as nix::libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for SO_PEERCRED's output on a connected socket.
    let rc = unsafe {
        nix::libc::getsockopt(
            stream.as_raw_fd(),
            nix::libc::SOL_SOCKET,
            nix::libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    (rc == 0)
        .then(|| std::fs::read_link(format!("/proc/{}/exe", cred.pid)).ok())
        .flatten()
        .map(|path| path.to_string_lossy().into_owned())
}
/// The first window with this app_id, or None.
fn app_window<'a>(
    windows: &'a [bead::backends::Window],
    app_id: &str,
) -> Option<&'a bead::backends::Id> {
    windows.iter().find(|w| w.app_id == app_id).map(|w| &w.id)
}
/// Bead cannot raise a window it already has, so the compositor focuses it (and switches to its workspace): an app's
/// window, or a panel app's (D1 section 3.3). No such window (a running app whose window is closed) leaves things as
/// they were. Off the caller's thread: a compositor request has no read timeout, and callers include the panel loop.
pub(crate) fn focus_window(app_id: &str) {
    use bead::backends::{Action, Backend};
    let Some(backend) = BACKEND.get().cloned() else {
        return;
    };
    let app_id = app_id.to_owned();
    let focus = move || {
        let snapshot = backend.snapshot();
        if let Some(window) = app_window(&snapshot.windows, &app_id)
            && let Err(error) = backend.action(Action::FocusWindow {
                window: window.clone(),
            })
        {
            eprintln!("APP_FOCUS_ERROR app_id={app_id} {error}");
        }
    };
    let _ = std::thread::Builder::new()
        .name("window-focus".into())
        .spawn(focus);
}
/// The panel app whose window has the keyboard (Super+Ctrl+D docks it).
pub(crate) fn focused_panel_app() -> Option<&'static str> {
    use bead::backends::Backend;
    let snapshot = BACKEND.get()?.snapshot();
    let focused = snapshot.windows.iter().find(|w| w.focused)?;
    let mut apps = ["dashboard", "control", "chat", "bottom"].into_iter();
    apps.find(|app| crate::popouts::window_app_id(app) == focused.app_id)
}
/// `bead.panel <method> <view>` (its form args) on the shell's own socket.
fn panel_call(method: &str, view: &str) {
    let args = crate::popouts::form_args(view);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if !shell_call("bead.panel", method, &args) {
        eprintln!("PANEL_FORM_ERROR method={method} args={args:?}");
    }
}
/// `bead.panel <method> <view>` from a thread of its own: a view's host action must not wait on the loop that
/// answers it.
pub(crate) fn panel(method: &'static str, view: String) {
    let call = move || panel_call(method, &view);
    let _ = std::thread::Builder::new()
        .name("panel-form".into())
        .spawn(call);
}
/// How long a lifted window may take to show in niri's list, how often to look, and how long a dock waits for the
/// floated window to reach its docked rect.
const TILE_WAIT: Duration = Duration::from_secs(2);
const TILE_POLL: Duration = Duration::from_millis(16);
const DOCK_FLOAT: Duration = Duration::from_millis(300);
/// Each glide and each dock of a panel app's window takes the app's next turn: a glide tiles only while the turn it
/// took is the newest, so a window a dock has just floated is never tiled again.
static FORM_TURNS: std::sync::Mutex<BTreeMap<&'static str, u64>> =
    std::sync::Mutex::new(BTreeMap::new());
fn next_turn(app_id: &'static str) -> u64 {
    let mut turns = FORM_TURNS.lock().unwrap_or_else(|p| p.into_inner());
    let turn = turns.entry(app_id).or_default();
    *turn += 1;
    *turn
}
/// The glide still applies: no dock (or newer lift) took the app's turn, and niri still lists the window floating
/// (not closed, not tiled by hand).
fn still_lifted(
    windows: &[bead::backends::Window],
    app_id: &str,
    window: &bead::backends::Id,
    turn: u64,
) -> bool {
    let turns = FORM_TURNS.lock().unwrap_or_else(|p| p.into_inner());
    turns.get(app_id) == Some(&turn) && tile_target(windows, app_id) == Some(window)
}
/// A panel app's window that is floating: a lift's, which glides into the tiling.
fn tile_target<'a>(
    windows: &'a [bead::backends::Window],
    app_id: &str,
) -> Option<&'a bead::backends::Id> {
    let lifted = |w: &&bead::backends::Window| w.app_id == app_id && w.floating;
    windows.iter().find(lifted).map(|w| &w.id)
}
/// D1 Addendum E.1, the glide: the window a detach lifted (floating at the docked rect) moves into the tiling once
/// the docked layer has settled over it, and niri animates it into a column. niri only.
/// shortcut: niri listing the window stands in for its first presented frame; if Platform sees it tile early, Bead's
/// own event for that frame replaces the poll.
pub(crate) fn tile_when_settled(app_id: &'static str) {
    use bead::backends::{Action, Backend};
    let Some(backend) = BACKEND.get().cloned() else {
        return;
    };
    let turn = next_turn(app_id);
    let glide = move || {
        let start = Instant::now();
        let window = loop {
            if let Some(window) = tile_target(&backend.snapshot().windows, app_id) {
                break window.clone();
            }
            if start.elapsed() > TILE_WAIT {
                return;
            }
            std::thread::sleep(TILE_POLL);
        };
        std::thread::sleep(crate::popouts::LIFT_SETTLE + Duration::from_millis(50));
        if !still_lifted(&backend.snapshot().windows, app_id, &window, turn) {
            return;
        }
        let tile = Action::SetFloating {
            window,
            floating: false,
        };
        if let Err(error) = backend.action(tile) {
            eprintln!("PANEL_TILE_ERROR app_id={app_id} {error}");
        }
    };
    let _ = std::thread::Builder::new()
        .name("panel-tile".into())
        .spawn(glide);
}
/// Docks `view`'s window (D1 Addendum E.1, the mirror of the lift): on niri with the frame, the window floats first
/// and the docked layer maps over it; elsewhere it docks at once with its slide.
pub(crate) fn dock_window(view: String) {
    use bead::backends::{Action, Backend};
    let app_id = crate::popouts::panel_app(&view).map(crate::popouts::window_app_id);
    // A glide still waiting for this window must not tile it again.
    if let Some(app_id) = app_id {
        next_turn(app_id);
    }
    let backend = BACKEND.get().cloned().filter(|_| crate::popouts::lifts());
    let dock = move || {
        let window = |backend: &crate::backends::Native, app_id| {
            app_window(&backend.snapshot().windows, app_id).cloned()
        };
        if let (Some(backend), Some(app_id)) = (backend, app_id)
            && let Some(window) = window(&backend, app_id)
        {
            let float = Action::SetFloating {
                window,
                floating: true,
            };
            match backend.action(float) {
                Ok(()) => std::thread::sleep(DOCK_FLOAT),
                Err(error) => eprintln!("PANEL_FLOAT_ERROR app_id={app_id} {error}"),
            }
        }
        panel_call("dock", &view);
    };
    let _ = std::thread::Builder::new()
        .name("panel-dock".into())
        .spawn(dock);
}

/// The app process: `cli` is everything after `--app`.
pub fn run(cli: &[String]) -> Result<(), Box<dyn Error>> {
    let name = cli.first().ok_or("--app needs a name")?.as_str();
    if !APPS.contains(&name) {
        return Err(format!("unknown app: {name}").into());
    }
    let mut args = Vec::new();
    let mut daemon = None;
    let mut command_socket = None;
    let mut parent_socket = None;
    let mut palette = PathBuf::from("shell/palette.json");
    let mut palette_explicit = false;
    let mut output = None;
    let mut rest = cli[1..].iter();
    while let Some(arg) = rest.next() {
        let mut value = |what: &str| rest.next().cloned().ok_or(format!("{arg} needs {what}"));
        match arg.as_str() {
            "--daemon-socket" => daemon = Some(PathBuf::from(value("a path")?)),
            "--command-socket" => command_socket = Some(PathBuf::from(value("a path")?)),
            "--host-socket" => parent_socket = Some(PathBuf::from(value("a path")?)),
            "--palette" => {
                palette = value("a path")?.into();
                palette_explicit = true;
            }
            "--output" => output = Some(value("a name")?),
            flag if flag.starts_with("--") => {
                return Err(format!("unknown argument: {flag}").into());
            }
            positional => args.push(json!(positional)),
        }
    }
    if name == "widgets" && cli.len() == 1 {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let daemon_env = std::env::var_os("NACRE_DAEMON_SOCKET").map(PathBuf::from);
        apply_widget_runtime_defaults(
            name,
            &mut daemon,
            &mut command_socket,
            &mut parent_socket,
            &mut palette,
            palette_explicit,
            widget_runtime_paths(runtime_dir.as_deref(), daemon_env.as_deref()),
        );
        if let Some(socket) = command_socket.as_deref() {
            match open_existing_widget(socket) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if let Some(socket) = parent_socket.as_deref() {
            match open_parent_widget(socket) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    let colors = Palette::read(&palette)
        .or_else(|_| Palette::parse(include_bytes!("../../../shell/palette.json")))?;
    crate::i18n::init();
    // An app that opens another (Welcome's tiles) calls it the way the shell does.
    if let Some(socket) = &command_socket {
        configure_child(
            socket,
            parent_socket.clone(),
            name.to_owned(),
            daemon.clone(),
            palette.clone(),
        );
    }
    // A plain client of the daemon: it follows topics and calls methods, registers nothing.
    let client = daemon
        .map(|socket| {
            let mut topics: Vec<String> = TOPICS.iter().map(|t| t.to_string()).collect();
            if name == "welcome" {
                topics.push(welcome::SHORTCUTS.into());
            }
            if name == "colors" {
                topics.extend(colors_app::TOPICS.iter().map(|t| t.to_string()));
            } else {
                // Every app wears the live palette (B0068): the wallpaper topic carries it.
                topics.push(colors_app::ACTIVE.to_string());
            }
            if name == "widgets" {
                topics.push(crate::widgets::TOPIC.to_owned());
                topics.push("displays".to_owned());
                topics.push("compositor".to_owned());
            }
            let mut config = nacre_source::Config::new(socket, topics);
            config.client = format!("nacre-app-{name}");
            nacre_source::Client::start(config)
        })
        .transpose()
        .map_err(|e| e.to_string())?;
    let topic = |client: &nacre_source::Client, topic: &str| {
        client
            .topic(topic)
            .ok()
            .map(|t| Arc::new(t) as Arc<dyn bead::core::source::Source>)
    };
    let _i18n = client.as_ref().and_then(|client| {
        let sink: crate::i18n_source::Sink = Arc::new(crate::i18n::install);
        crate::i18n_source::Service::start(topic(client, "i18n")?, sink).ok()
    });
    // The look follows the owner's settings like the shell's: motion, text style, frame size.
    let prefs_gate = crate::shell_control::Gate::new();
    let motion_policy = prefs::MotionPolicy::new();
    let (first, first_seen) = std::sync::mpsc::sync_channel::<()>(1);
    let _prefs = client.as_ref().and_then(|client| {
        prefs::Service::start_with(
            topic(client, prefs::DESKTOP)?,
            topic(client, prefs::DASHBOARD)?,
            topic(client, prefs::PROFILE),
            topic(client, prefs::LAUNCHER_LAYOUT),
            {
                let motion_policy = motion_policy.clone();
                Arc::new(move |p: &prefs::Prefs| {
                    prefs_gate.apply(p);
                    motion_policy.apply_user(p.reduce_motion);
                    crate::theme::apply(p);
                    placement::set_sheen(p.frame_sheen);
                    placement::Frame::set_current(placement::Frame::from_settings(
                        &p.frame_settings(),
                    ));
                    let _ = first.try_send(());
                })
            },
        )
        .ok()
    });
    if let Some(client) = &client
        && let (Some(power), Ok(battery)) =
            (topic(client, prefs::POWER), client.view_topic("battery"))
    {
        motion_policy.bind(power, battery);
    }
    let mut options = Options::default();
    options.namespace = format!("nacre-app-{name}");
    options.command_socket = command_socket;
    options.output = output;
    options.interactive = true;
    options.keyboard_focus = true;
    options.trace_state = cfg!(feature = "trace")
        && std::env::var("BEAD_TRACE_STATE").is_ok_and(|value| value == "1");
    options.app = Some(args.clone());
    let fill = colors.get("surface")?;
    // B0068: the live palette at start and on every change (the file above only covers a start
    // after the shell saw the first palette).
    options.palette_feed = client
        .as_ref()
        .and_then(|client| client.topic(colors_app::ACTIVE).ok())
        .map(|t| crate::wallpaper::Feed::new(t) as Arc<dyn bead::wayland::PaletteFeed>);
    let root = PathBuf::from("shell");
    match name {
        "welcome" => {
            options.window = Some(welcome::window_spec(
                root,
                palette,
                colors,
                client.clone(),
                false,
            )?);
        }
        "settings" => {
            options.window = Some(settings::window_spec(
                root,
                palette,
                colors,
                client.clone(),
                false,
            )?);
        }
        "colors" => {
            options.window = Some(colors_app::window_spec(
                root,
                palette,
                colors,
                client.clone(),
                false,
            )?);
        }
        "widgets" => {
            options.window = Some(widgets::window_spec(
                root,
                palette,
                colors,
                client.clone(),
                false,
            )?);
        }
        "brain" => {
            options.window = Some(crate::brain::window_spec(root, palette, colors, false)?);
        }
        "ai" => {
            options.window = Some(crate::ai_app::window_spec(
                root,
                palette,
                colors,
                client.clone(),
                false,
            )?);
        }
        _ => {
            let ident = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let helper = prompt::helper_binary();
            let request = prompt::Request::read(&helper, &ident).inspect_err(|_| {
                // Answer the waiting tool at once instead of leaving it to its timeout.
                let _ = prompt::respond(
                    &helper,
                    &ident,
                    "",
                    true,
                    &crate::i18n::tr("bead.prompt.unavailable", &[]),
                );
            })?;
            let _ = first_seen.recv_timeout(Duration::from_millis(150));
            let spec = prompt::panel(palette, colors, helper, ident, request, false)?;
            options.panels = Some(Panels::new(
                "prompt".into(),
                BTreeMap::from([("prompt".into(), spec)]),
            )?);
        }
    }
    // The window or panel is closed: end the process now. Waiting on the daemon client's and
    // settings services' destructors could leave a windowless app running.
    let result = bead::wayland::run(options, crate::sound::fallback(fill));
    if let Err(error) = &result {
        eprintln!("Error: {error}");
    }
    std::process::exit(i32::from(result.is_err()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};

    #[test]
    fn stale_exe_means_replaced_since_it_started() {
        let shell = "/home/u/.local/bin/nacre-shell";
        assert!(!stale_exe(shell, shell));
        assert!(stale_exe(&format!("{shell}{DELETED}"), shell));
        assert!(stale_exe("/old/dir/nacre-shell", shell));
        // A stale shell has no binary to start: nothing is replaced.
        let gone = format!("{shell}{DELETED}");
        assert!(!stale_exe(shell, &gone));
        assert!(!stale_exe(&gone, &gone));
    }
    #[test]
    fn peer_exe_reads_the_listener_executable() {
        let dir = private_dir("peer-exe");
        let socket = dir.join("app-x.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        let current = std::env::current_exe().unwrap();
        assert_eq!(peer_exe(&socket).as_deref(), current.to_str());
        assert_eq!(peer_exe(&dir.join("none.sock")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_stale_app_that_quits_is_replaced_and_one_that_does_not_is_kept() {
        let dir = private_dir("quit-window");
        // Quits: its socket goes away after the close call.
        let socket = dir.join("app-brain.sock");
        let (tx, rx) = std::sync::mpsc::channel();
        let server = ipc::Server::bind(socket.clone(), move |call| {
            tx.send(call.method.clone()).unwrap();
            Reply::ok(call.id, Value::Null)
        })
        .unwrap();
        let closer = std::thread::spawn(move || {
            assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), "close");
            drop(server);
        });
        assert!(quit_window(&socket, "brain", 20));
        closer.join().unwrap();
        // Stays up (or refuses): kept, so the caller opens and focuses the old window.
        for (name, refuse) in [("up", false), ("refuses", true)] {
            let socket = dir.join(format!("app-{name}.sock"));
            let _server = ipc::Server::bind(socket.clone(), move |call| {
                if refuse {
                    Reply::error(call.id, "window", "busy")
                } else {
                    Reply::ok(call.id, Value::Null)
                }
            })
            .unwrap();
            assert!(!quit_window(&socket, name, 2));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    /// An older shell's parked chat child is asked to quit as a window close does, and its socket path goes; a
    /// missing path or a file that is no socket is left alone.
    #[test]
    fn the_parked_chat_child_of_an_older_shell_is_quit_and_its_socket_removed() {
        let dir = private_dir("old-chat");
        let socket = dir.join("app-chat.sock");
        quit_parked_chat(&socket);
        std::fs::write(&socket, b"").unwrap();
        quit_parked_chat(&socket);
        assert!(socket.exists(), "not a socket: left alone");
        std::fs::remove_file(&socket).unwrap();
        // A live child hears `bead.window close` and leaves.
        let (tx, rx) = std::sync::mpsc::channel();
        let server = ipc::Server::bind(socket.clone(), move |call| {
            let _ = tx.send(format!("{} {}", call.target, call.method));
            Reply::ok(call.id, Value::Null)
        })
        .unwrap();
        let closer = std::thread::spawn(move || {
            let call = rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(call, "bead.window close");
            drop(server);
        });
        quit_parked_chat(&socket);
        closer.join().unwrap();
        assert!(!socket.exists(), "the quit child's path is gone");
        // A dead child's socket is only a stale path.
        drop(UnixListener::bind(&socket).unwrap());
        assert!(socket.exists());
        quit_parked_chat(&socket);
        assert!(!socket.exists(), "the stale path is gone");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn the_window_to_focus_is_found_by_the_apps_app_id() {
        let window = |id: &str, app_id: &str| bead::backends::Window {
            id: bead::backends::Id(id.into()),
            title: String::new(),
            app_id: app_id.into(),
            workspace: None,
            output: None,
            focused: false,
            floating: false,
            fullscreen: None,
            urgent: false,
        };
        let windows = [window("a", "kitty"), window("b", "nacre-brain")];
        assert_eq!(
            app_window(&windows, "nacre-brain").map(|id| id.0.as_str()),
            Some("b")
        );
        assert_eq!(app_window(&windows, "nacre-settings"), None);
        // The glide tiles a lifted panel-app window: its own, and only while it floats.
        let mut lifted = window("c", "nacre-control-centre");
        lifted.floating = true;
        let mut other = window("d", "nacre-chat");
        other.floating = true;
        let tiled = window("e", "nacre-dashboard");
        let windows = [tiled, other, lifted];
        let target = |app_id| tile_target(&windows, app_id).map(|id| id.0.as_str());
        assert_eq!(target("nacre-control-centre"), Some("c"));
        assert_eq!(target("nacre-dashboard"), None);
        assert_eq!(target("nacre-launcher"), None);
        // A glide tiles only while its turn is the app's newest (a dock takes the next) and the window still floats.
        let app_id = "nacre-control-centre";
        let lifted = bead::backends::Id("c".into());
        let turn = next_turn(app_id);
        assert!(still_lifted(&windows, app_id, &lifted, turn));
        let floated_back = next_turn(app_id);
        assert!(!still_lifted(&windows, app_id, &lifted, turn));
        assert!(
            !still_lifted(&windows[..2], app_id, &lifted, floated_back),
            "closed"
        );
    }
    #[test]
    fn widgets_private_relay_uses_the_app_mode_name() {
        assert!(is_widgets_child(Some("widgets")));
        assert!(!is_widgets_child(Some("nacre-widgets")));
        assert!(!is_widgets_child(Some("settings")));
    }

    fn host(dir: &Path, exe: &Path) -> Host {
        // A fake launcher that drops `launch-app` and runs the app directly.
        let launcher = dir.join("fake-launcher.sh");
        std::fs::write(&launcher, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).unwrap();
        Host {
            exe: exe.into(),
            command: dir.join("command.sock"),
            parent: None,
            app_name: None,
            dir: dir.into(),
            daemon: Some("/run/fake/daemon.sock".into()),
            palette: "shell/palette.json".into(),
            launcher,
        }
    }
    fn private_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bead-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }
    #[test]
    fn bare_widgets_uses_the_parent_launch_route() {
        let dir = private_dir("widget-parent-route");
        let socket = dir.join("bead-command.sock");
        let _server = ipc::Server::bind(socket.clone(), move |call| {
            assert_eq!(call.target, "widgets");
            assert_eq!(call.method, "open");
            Reply::ok(call.id, Value::Null)
        })
        .unwrap();
        assert!(open_parent_widget(&socket).unwrap());
        drop(_server);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn bare_widgets_defaults_follow_packaged_runtime_sockets() {
        let dir = private_dir("widget-defaults");
        let runtime = dir.join("runtime");
        let socket_dir = runtime.join("nacre");
        std::fs::create_dir_all(&socket_dir).unwrap();
        let parent = UnixListener::bind(socket_dir.join("bead-command.sock")).unwrap();
        let daemon = UnixListener::bind(socket_dir.join("daemon.sock")).unwrap();
        let palette = socket_dir.join("palette-live.json");
        std::fs::write(&palette, "{}").unwrap();
        let mut daemon_socket = None;
        let mut command_socket = None;
        let mut parent_socket = None;
        let mut selected_palette = PathBuf::from("shell/palette.json");
        assert!(apply_widget_runtime_defaults(
            "widgets",
            &mut daemon_socket,
            &mut command_socket,
            &mut parent_socket,
            &mut selected_palette,
            false,
            widget_runtime_paths(Some(&runtime), None)
        ));
        assert_eq!(command_socket, Some(socket_dir.join("app-widgets.sock")));
        assert_eq!(parent_socket, Some(socket_dir.join("bead-command.sock")));
        assert_eq!(daemon_socket, Some(socket_dir.join("daemon.sock")));
        assert_eq!(selected_palette, palette);

        let external_daemon = dir.join("custom-daemon.sock");
        let _custom = UnixListener::bind(&external_daemon).unwrap();
        let paths = widget_runtime_paths(None, Some(&external_daemon)).unwrap();
        assert_eq!(paths.directory, dir);
        assert_eq!(paths.daemon, external_daemon);
        drop((parent, daemon));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn explicit_widget_paths_and_non_widget_modes_are_preserved() {
        let dir = private_dir("widget-explicit");
        let mut daemon = Some(dir.join("explicit-daemon.sock"));
        let mut command = Some(dir.join("explicit-app.sock"));
        let mut parent = Some(dir.join("explicit-parent.sock"));
        let mut palette = PathBuf::from("private-palette.json");
        assert!(apply_widget_runtime_defaults(
            "widgets",
            &mut daemon,
            &mut command,
            &mut parent,
            &mut palette,
            true,
            widget_runtime_paths(Some(&dir), None)
        ));
        assert_eq!(daemon, Some(dir.join("explicit-daemon.sock")));
        assert_eq!(command, Some(dir.join("explicit-app.sock")));
        assert_eq!(parent, Some(dir.join("explicit-parent.sock")));
        assert_eq!(palette, PathBuf::from("private-palette.json"));
        let before = (
            daemon.clone(),
            command.clone(),
            parent.clone(),
            palette.clone(),
        );
        assert!(!apply_widget_runtime_defaults(
            "settings",
            &mut daemon,
            &mut command,
            &mut parent,
            &mut palette,
            false,
            widget_runtime_paths(Some(&dir), None)
        ));
        assert_eq!((daemon, command, parent, palette), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bare_widgets_opens_an_existing_window_socket() {
        let dir = private_dir("widget-existing");
        let socket = dir.join("app-widgets.sock");
        let (tx, rx) = std::sync::mpsc::channel();
        let server = ipc::Server::bind(socket.clone(), move |call| {
            tx.send(call.clone()).unwrap();
            Reply::ok(call.id, Value::Null)
        })
        .unwrap();
        assert!(open_existing_widget(&socket).unwrap());
        let call = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(call.target, "bead.window");
        assert_eq!(call.method, "open");
        drop(server);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn unknown_apps_are_refused_and_an_unconfigured_shell_says_so() {
        let dir = private_dir("unknown");
        let reply = host(&dir, Path::new("/bin/true")).route(7, "nope", "toggle", &[]);
        assert_eq!(reply.error.unwrap().code, "unknown_app");
        let reply = route(8, "settings", "open", &[]);
        assert_eq!(reply.id, 8);
        assert_eq!(reply.error.unwrap().code, "unavailable");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn widget_feedback_uses_the_private_window_socket_and_keeps_gesture_identity() {
        let dir = private_dir("widgets-feedback");
        let socket = dir.join("app-widgets.sock");
        let (tx, rx) = std::sync::mpsc::channel();
        let _server = ipc::Server::bind(socket.clone(), move |call| {
            tx.send(call.clone()).unwrap();
            Reply::ok(call.id, serde_json::Value::Null)
        })
        .unwrap();
        widget_feedback_at(&socket, 23, 7, 11, false, "validation rejected").unwrap();
        let call = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(call.target, "bead.widgets");
        assert_eq!(call.method, "drag-feedback");
        assert_eq!(call.args[0]["pid"], json!(23));
        assert_eq!(call.args[0]["generation"], json!(7));
        assert_eq!(call.args[0]["epoch"], json!(11));
        assert_eq!(call.args[0]["success"], json!(false));
        assert_eq!(call.args[0]["error"], json!("validation rejected"));
        drop(_server);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_app_is_started_with_its_page_socket_and_daemon() {
        let dir = private_dir("spawn");
        let out = dir.join("argv.txt");
        let script = dir.join("fake-app.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n", out.display()),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let reply = host(&dir, &script).route(3, "settings", "open", &[json!("appearance")]);
        assert!(reply.error.is_none());
        let started = std::time::Instant::now();
        while !out.exists() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        let argv = std::fs::read_to_string(&out).unwrap();
        let lines: Vec<_> = argv.lines().collect();
        let socket = dir.join("app-settings.sock");
        let host_socket = dir.join("command.sock");
        assert_eq!(
            lines,
            [
                "--app",
                "settings",
                "appearance",
                "--command-socket",
                socket.to_str().unwrap(),
                "--host-socket",
                host_socket.to_str().unwrap(),
                "--palette",
                "shell/palette.json",
                "--daemon-socket",
                "/run/fake/daemon.sock"
            ]
        );
        // The AI sidebar is a panel group of the shell, no longer an app to start.
        let reply = host(&dir, &script).route(4, "chat", "toggle", &[]);
        assert_eq!(reply.error.unwrap().code, "unknown_app");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn widgets_app_receives_its_initial_search_argument() {
        assert!(APPS.contains(&"widgets"));
        let dir = private_dir("widgets-window");
        let out = dir.join("argv.txt");
        let script = dir.join("fake-app.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n", out.display()),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let reply = host(&dir, &script).route(3, "widgets", "open", &[json!("clock")]);
        assert!(reply.error.is_none());
        let started = std::time::Instant::now();
        while !out.exists() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let argv = std::fs::read_to_string(&out).unwrap();
        let lines: Vec<_> = argv.lines().collect();
        assert_eq!(&lines[..3], ["--app", "widgets", "clock"]);
        assert!(lines.windows(2).any(|pair| pair
            == [
                "--command-socket",
                dir.join("app-widgets.sock").to_str().unwrap()
            ]));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn widgets_routes_to_the_running_window_instead_of_a_panel() {
        let dir = private_dir("widgets-route");
        let (tx, rx) = std::sync::mpsc::channel();
        let _server = ipc::Server::bind(dir.join("app-widgets.sock"), move |call| {
            let _ = tx.send((call.target.clone(), call.method.clone(), call.args.clone()));
            Reply::ok(call.id, Value::Null)
        })
        .unwrap();
        let reply = host(&dir, Path::new("/unused")).route(8, "widgets", "open", &[]);
        assert!(reply.error.is_none());
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            ("bead.window".into(), "open".into(), Vec::new())
        );
        drop(_server);
        let _ = std::fs::remove_dir_all(dir);
    }
}
