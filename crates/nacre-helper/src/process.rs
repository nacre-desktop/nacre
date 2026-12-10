//! Bounded capture without a shell; drain both pipes while waiting for the child.
use crate::Result;
use std::{
    io::{Read, Write},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

#[cfg(test)]
pub(crate) static SCOPE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// This executable's path, also after an update replaced the file under a running process:
/// Linux then names it "<path> (deleted)", and the updated program is at <path>.
pub fn current_exe() -> std::io::Result<std::path::PathBuf> {
    std::env::current_exe().map(live_path)
}
fn live_path(exe: std::path::PathBuf) -> std::path::PathBuf {
    match exe
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
    {
        Some(path) => path.into(),
        None => exe,
    }
}

/// Configure only the daemon, before its runtime or backend threads start.
pub(crate) fn configure_daemon_allocator() {
    #[cfg(target_env = "gnu")]
    #[allow(unsafe_code)]
    // SAFETY: called during single-threaded daemon startup, with a valid glibc
    // parameter. Keep the default 128 KiB threshold static: its dynamic growth
    // otherwise moves later raster buffers into persistent thread arenas. One
    // arena: short-lived helper threads otherwise each keep a heap of slack.
    unsafe {
        nix::libc::mallopt(nix::libc::M_MMAP_THRESHOLD, 128 * 1024);
        nix::libc::mallopt(nix::libc::M_ARENA_MAX, 1);
    }
}

/// Return freed burst allocations to the OS after their owning scope has ended.
pub(crate) fn reclaim_unused_memory() {
    #[cfg(target_env = "gnu")]
    #[allow(unsafe_code)]
    // SAFETY: malloc_trim accepts no pointers and is thread-safe.
    unsafe {
        nix::libc::malloc_trim(0);
    }
}

pub fn run(
    program: &str,
    arguments: &[String],
    input: Option<&str>,
    timeout: Duration,
) -> Result<Output> {
    run_bytes(program, arguments, input.map(str::as_bytes), timeout)
}
pub fn run_bytes(
    program: &str,
    arguments: &[String],
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<Output> {
    let mut command = Command::new(program);
    command.args(arguments);
    capture(command, input, timeout)
}
pub fn capture(mut command: Command, input: Option<&[u8]>, timeout: Duration) -> Result<Output> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    restore_child_signals(&mut command);
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().ok_or("Missing child output")?;
    let mut stderr = child.stderr.take().ok_or("Missing child error output")?;
    let output = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let error = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).map(|_| bytes)
    });
    // Start the deadline while stdin is being written too. A sync peer that
    // stops reading must not hold a large vault request past its timeout.
    let input_writer = input.and_then(|input| {
        child.stdin.take().map(|mut stream| {
            let input = input.to_vec();
            thread::spawn(move || stream.write_all(&input))
        })
    });
    let status = match child.wait_timeout(timeout)? {
        Some(status) => status,
        None => {
            child.kill()?;
            child.wait()?;
            if let Some(writer) = input_writer {
                let _ = writer.join();
            }
            output.join().map_err(|_| "Child output reader failed")??;
            error.join().map_err(|_| "Child error reader failed")??;
            return Err(format!("Command timed out after {} seconds", timeout.as_secs()).into());
        }
    };
    if let Some(writer) = input_writer {
        if let Err(error) = writer.join().map_err(|_| "Child input writer failed")? {
            // Like subprocess.communicate, preserve an early child's own
            // exit status and stderr when it closes stdin without reading it.
            if error.kind() != std::io::ErrorKind::BrokenPipe {
                return Err(error.into());
            }
        }
    }
    Ok(Output {
        status,
        stdout: output.join().map_err(|_| "Child output reader failed")??,
        stderr: error.join().map_err(|_| "Child error reader failed")??,
    })
}

pub fn checked(
    program: &str,
    arguments: &[String],
    input: Option<&str>,
    timeout: Duration,
) -> Result<Output> {
    let output = run(program, arguments, input, timeout)?;
    if !output.status.success() {
        return Err(format!(
            "Command failed with exit status {}",
            output.status.code().unwrap_or(1)
        )
        .into());
    }
    Ok(output)
}

/// Preserve Python's start_new_session for explicit user-launched desktop apps.
#[allow(unsafe_code)]
pub fn spawn_detached(program: &str, arguments: &[String]) -> Result<std::process::Child> {
    spawn_detached_io(program, arguments, false)
}

/// A long-lived launch must not inherit a one-shot helper response pipe.
pub fn spawn_detached_quiet(program: &str, arguments: &[String]) -> Result<std::process::Child> {
    spawn_detached_io(program, arguments, true)
}

/// Build a transient user scope so an application is owned by the user manager,
/// not by whichever Nacre service happened to start it.
pub fn scope_command(argv: &[String]) -> Result<Command> {
    scope_command_at(argv, None)
}

pub fn scope_command_at(argv: &[String], cwd: Option<&std::path::Path>) -> Result<Command> {
    let (program, arguments) = argv.split_first().ok_or("Empty application command")?;
    if !application_available(program, cwd) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{program}: {}", std::io::Error::from_raw_os_error(2)),
        )
        .into());
    }
    let unit = format!("nacre-app-{}.scope", uuid::Uuid::new_v4());
    let token = crate::compositor::niri_transport::prepare_inherited_launch(Some(&unit));
    let mut command = Command::new("systemd-run");
    command.args(["--user", "--scope", "--collect", "--quiet"]);
    if let Some(token) = token {
        command.args(scope_token_args(&unit, &token));
    }
    command.args([
        "env",
        "-u",
        "LD_LIBRARY_PATH",
        "-u",
        "QML_IMPORT_PATH",
        "-u",
        "QML2_IMPORT_PATH",
        "-u",
        "QT_PLUGIN_PATH",
        "-u",
        "NACRE_LIB_DIR",
        "-u",
        "NOTIFY_SOCKET",
        "-u",
        "WATCHDOG_USEC",
        "-u",
        "WATCHDOG_PID",
        "-u",
        "LISTEN_PID",
        "-u",
        "LISTEN_FDS",
        "-u",
        "LISTEN_FDNAMES",
    ]);
    command.arg(program).args(arguments);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    Ok(command)
}

fn scope_token_args(unit: &str, token: &str) -> [String; 3] {
    [
        format!("--unit={unit}"),
        format!("--setenv=XDG_ACTIVATION_TOKEN={token}"),
        format!("--setenv=DESKTOP_STARTUP_ID={token}"),
    ]
}

fn application_available(program: &str, cwd: Option<&std::path::Path>) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &std::path::Path| {
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    };
    let base = cwd
        .map(std::path::Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    if program.contains('/') {
        let path = std::path::Path::new(program);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        };
        executable(&path)
    } else {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|directory| {
            let directory = if directory.is_absolute() {
                directory
            } else {
                base.join(directory)
            };
            executable(&directory.join(program))
        })
    }
}

pub fn launch_app_at_detached(argv: &[String], cwd: Option<&std::path::Path>) -> Result<()> {
    let mut command = scope_command_at(argv, cwd)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    restore_child_signals(&mut command);
    let mut child = command.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Start an application in its own transient user scope, inheriting configured IO.
pub fn launch_app(argv: &[String]) -> Result<std::process::Child> {
    launch_app_at(argv, None)
}

pub fn launch_app_at(
    argv: &[String],
    cwd: Option<&std::path::Path>,
) -> Result<std::process::Child> {
    let mut command = scope_command_at(argv, cwd)?;
    restore_child_signals(&mut command);
    Ok(command.spawn()?)
}

pub fn launch_app_detached(argv: &[String]) -> Result<()> {
    launch_app_at_detached(argv, None)
}

pub fn launch_app_quiet(argv: &[String]) -> Result<std::process::Child> {
    let mut command = scope_command(argv)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    restore_child_signals(&mut command);
    Ok(command.spawn()?)
}

#[allow(unsafe_code)]
fn spawn_detached_io(
    program: &str,
    arguments: &[String],
    quiet: bool,
) -> Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(program);
    command.args(arguments);
    if quiet {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }
    restore_child_signals(&mut command);
    // SAFETY: after fork the hook calls only the async-signal-safe setsid syscall.
    // It captures nothing and performs no allocation, locking or Rust callbacks.
    unsafe {
        command.pre_exec(|| {
            nix::unistd::setsid()
                .map(|_| ())
                .map_err(|error| std::io::Error::from_raw_os_error(error as i32))
        });
    }
    Ok(command.spawn()?)
}

// Selector signalfd handling blocks these signals in its own thread; child
// commands must retain the previous Python helper's unblocked signal behavior.
#[allow(unsafe_code)]
pub(crate) fn restore_child_signals(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe sigemptyset/sigaddset/pthread_sigmask calls,
    // with stack data, no heap allocation, locks or arbitrary user callbacks.
    unsafe {
        command.pre_exec(|| {
            use nix::sys::signal::{pthread_sigmask, SigSet, SigmaskHow, Signal};
            let mut signals = SigSet::empty();
            signals.add(Signal::SIGINT);
            signals.add(Signal::SIGTERM);
            pthread_sigmask(SigmaskHow::SIG_UNBLOCK, Some(&signals), None)
                .map_err(|error| std::io::Error::from_raw_os_error(error as i32))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_updated_executable_keeps_its_path() {
        let path = |p: &str| std::path::PathBuf::from(p);
        assert_eq!(
            live_path(path("/opt/nacre/nacre-helper (deleted)")),
            path("/opt/nacre/nacre-helper")
        );
        assert_eq!(
            live_path(path("/opt/nacre/nacre-helper")),
            path("/opt/nacre/nacre-helper")
        );
    }

    #[test]
    fn deadline_includes_a_child_that_never_reads_stdin() {
        let mut command = Command::new("sleep");
        command.arg("5");
        let start = std::time::Instant::now();
        let error = capture(
            command,
            Some(&vec![b'x'; 512 * 1024]),
            Duration::from_millis(20),
        )
        .unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    #[allow(unsafe_code)]
    fn app_launch_uses_a_transient_user_scope() {
        let _guard = SCOPE_TEST_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let root = tempfile::tempdir().unwrap();
        let runner = root.path().join("systemd-run");
        let log = root.path().join("argv");
        std::fs::write(
            &runner,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$NACRE_SCOPE_TEST_LOG\"\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o700)).unwrap();
        let old_path = std::env::var_os("PATH");
        let path = std::env::join_paths(
            std::iter::once(root.path().to_path_buf())
                .chain(std::env::split_paths(&old_path.clone().unwrap_or_default())),
        )
        .unwrap();
        std::env::set_var("PATH", path);
        std::env::set_var("NACRE_SCOPE_TEST_LOG", &log);
        let mut child =
            launch_app(&["kitty".into(), "--title".into(), "scope test".into()]).unwrap();
        assert!(child.wait().unwrap().success());
        if let Some(path) = old_path {
            std::env::set_var("PATH", path);
        }
        std::env::remove_var("NACRE_SCOPE_TEST_LOG");
        let argv = std::fs::read_to_string(log).unwrap();
        assert!(argv.lines().any(|arg| arg == "--user"));
        assert!(argv.lines().any(|arg| arg == "--scope"));
        assert!(argv.lines().any(|arg| arg == "--collect"));
        assert!(argv.lines().any(|arg| arg == "kitty"));
        assert!(argv.lines().any(|arg| arg == "scope test"));
    }

    #[test]
    fn scoped_app_launch_passes_activation_token_in_systemd_argv() {
        assert_eq!(
            scope_token_args("nacre-app-test.scope", "fresh-token"),
            [
                "--unit=nacre-app-test.scope",
                "--setenv=XDG_ACTIVATION_TOKEN=fresh-token",
                "--setenv=DESKTOP_STARTUP_ID=fresh-token",
            ]
        );
    }

    #[test]
    fn relative_app_paths_are_checked_against_the_selected_directory() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("launch-me");
        std::fs::write(&app, "#!/bin/sh\nexit 0\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(application_available("./launch-me", Some(root.path())));
        assert!(!application_available(
            "./launch-me",
            Some(&root.path().join("elsewhere"))
        ));
    }
}

/// The off-loaded job panicked or the daemon is shutting down.
#[derive(Debug)]
pub struct Offloaded;
impl std::fmt::Display for Offloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Off-loaded task did not finish")
    }
}
impl std::error::Error for Offloaded {}

/// Run blocking work that may wait on an external backend (a child process, a sysfs scan) on its
/// own short-lived thread instead of tokio's two-thread blocking pool. A hung backend can then
/// occupy at most `OFFLOAD_LIMIT` threads and never starves the pool that settings, files and
/// the compositor reader use, so daemon readiness cannot wait on it (N0053).
pub async fn offload<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, Offloaded> {
    const OFFLOAD_LIMIT: usize = 8;
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(OFFLOAD_LIMIT);
    let permit = SLOTS.acquire().await.map_err(|_| Offloaded)?;
    let (send, receive) = tokio::sync::oneshot::channel();
    run_offloaded(Box::new(move || {
        let _ = send.send(work());
    }))?;
    let result = receive.await.map_err(|_| Offloaded);
    drop(permit);
    result
}

type Job = Box<dyn FnOnce() + Send>;
/// Hand `job` to an idle offload thread, or start one. A thread stays for
/// `IDLE_FOR` after its job so periodic callers (control-centre polls) stop
/// paying a thread spawn and a fresh malloc arena per call.
fn run_offloaded(job: Job) -> std::result::Result<(), Offloaded> {
    use std::sync::{mpsc, Mutex};
    const IDLE_FOR: std::time::Duration = std::time::Duration::from_secs(30);
    static IDLE: Mutex<Vec<mpsc::SyncSender<Job>>> = Mutex::new(Vec::new());
    let mut job = job;
    while let Some(idle) = IDLE.lock().map_err(|_| Offloaded)?.pop() {
        // A rendezvous send succeeds only when that thread is waiting in recv.
        match idle.try_send(job) {
            Ok(()) => return Ok(()),
            Err(mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j)) => job = j,
        }
    }
    thread::Builder::new()
        .name("nacre-offload".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            job();
            loop {
                let (sender, receiver) = mpsc::sync_channel::<Job>(0);
                match IDLE.lock() {
                    Ok(mut idle) => idle.push(sender),
                    Err(_) => return,
                }
                match receiver.recv_timeout(IDLE_FOR) {
                    Ok(job) => job(),
                    Err(_) => return,
                }
            }
        })
        .map_err(|_| Offloaded)?;
    Ok(())
}

/// Paths with a firmware read in progress (`None`) or abandoned after its bound (`Some`: the child
/// still runs; a later call reaps it).
static FIRMWARE_READS: std::sync::Mutex<
    std::collections::BTreeMap<std::path::PathBuf, Option<std::process::Child>>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Reads a file that firmware serves on every read: ACPI `online` (_PSR) and `status` (_BST) of a
/// power supply, an asus-wmi LED's `brightness`. With a wedged embedded controller such a read
/// blocks in the kernel, uninterruptibly, and a thread stuck there keeps the whole process and its
/// files (the daemon's writer lease) alive past SIGKILL (owner 2026-12-10). So a child `cat` reads
/// it, holding none of our files: one child per path at a time (while one is stuck, reads of that
/// path fail at once), a read slower than `bound` fails, and its child is never waited on.
/// The trimmed contents; `None` when missing, unreadable, busy or late.
pub fn read_firmware_file(path: &std::path::Path, bound: Duration) -> Option<String> {
    let lock = || {
        FIRMWARE_READS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    {
        let mut reads = lock();
        reads.retain(|_, child| match child {
            Some(child) => !matches!(child.try_wait(), Ok(Some(_))),
            None => true,
        });
        if reads.contains_key(path) {
            return None;
        }
        reads.insert(path.to_path_buf(), None);
    }
    let child = Command::new("cat")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        lock().remove(path);
        return None;
    };
    match child.wait_timeout(bound) {
        Ok(Some(status)) => {
            lock().remove(path);
            let mut text = String::new();
            let read = child.stdout.take()?.read_to_string(&mut text);
            (status.success() && read.is_ok()).then(|| text.trim().to_owned())
        }
        _ => {
            lock().insert(path.to_path_buf(), Some(child));
            None
        }
    }
}

#[cfg(test)]
mod firmware_tests {
    use super::*;
    use std::time::Instant;

    /// Threads of this process blocked opening a FIFO: a firmware read done in-process would show here.
    fn threads_opening_a_fifo() -> usize {
        std::fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter(|task| {
                std::fs::read_to_string(task.path().join("wchan")).is_ok_and(|wchan| {
                    wchan.contains("wait_for_partner") || wchan.contains("fifo_open")
                })
            })
            .count()
    }

    #[test]
    fn a_stuck_firmware_read_fails_in_time_and_never_pins_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("online");
        std::fs::write(&plain, "1\n").unwrap();
        let bound = Duration::from_millis(300);
        assert_eq!(read_firmware_file(&plain, bound).as_deref(), Some("1"));
        assert_eq!(read_firmware_file(&dir.path().join("missing"), bound), None);
        // A FIFO stands in for _PSR on a wedged EC: the read fails within its bound...
        let stuck = dir.path().join("status");
        assert!(Command::new("mkfifo")
            .arg(&stuck)
            .status()
            .unwrap()
            .success());
        let asked = Instant::now();
        assert_eq!(read_firmware_file(&stuck, bound), None);
        assert!(asked.elapsed() < Duration::from_secs(2));
        // ...the waiting is the child's, not any thread of ours...
        assert_eq!(threads_opening_a_fifo(), 0);
        // ...and while that child is stuck, the path is not read again (no pile of children).
        let asked = Instant::now();
        assert_eq!(read_firmware_file(&stuck, bound), None);
        assert!(asked.elapsed() < Duration::from_millis(200));
        assert!(matches!(
            FIRMWARE_READS.lock().unwrap().get(&stuck),
            Some(Some(_))
        ));
        // Once the stuck child finishes, a later call reaps it.
        use std::os::unix::fs::OpenOptionsExt;
        let fifo = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(&stuck);
        drop(fifo.map(|mut fifo| fifo.write_all(b"Charging\n")));
        for _ in 0..200 {
            let _ = read_firmware_file(&plain, bound);
            if !FIRMWARE_READS.lock().unwrap().contains_key(&stuck) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!FIRMWARE_READS.lock().unwrap().contains_key(&stuck));
    }
}
