//! Read-only bounded update status worker. This helper never upgrades packages.
use crate::{paths::Paths, process, Result};
use nacre_protocol::core_services::UpdatePackage;
use serde_json::{json, Value};
use std::{
    fs,
    io::{IsTerminal, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wait_timeout::ChildExt;

fn available(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| {
        let candidate = directory.join(name);
        fs::metadata(candidate)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    })
}
pub fn needs_host_runtime(mapping: &str) -> bool {
    let fields = mapping.split_whitespace().collect::<Vec<_>>();
    fields != ["0", "0", "4294967295"]
}
fn package_command_for(command: &[String], namespaced: bool) -> Vec<String> {
    if namespaced {
        let mut c = vec![
            "systemd-run".into(),
            "--user".into(),
            "--wait".into(),
            "--pipe".into(),
            "--collect".into(),
            "--quiet".into(),
            "--".into(),
        ];
        c.extend_from_slice(command);
        c
    } else {
        command.to_vec()
    }
}
fn package_command(command: &[String]) -> Vec<String> {
    let namespaced = fs::read_to_string("/proc/self/uid_map")
        .ok()
        .is_some_and(|s| needs_host_runtime(&s));
    package_command_for(command, namespaced)
}
fn run_command(command: &[String], timeout: Duration, cause: &str) -> Result<std::process::Output> {
    eprintln!(
        "nacre-helper updates: starting {} for {}",
        command.first().map(String::as_str).unwrap_or("command"),
        cause
    );
    let wrapped = package_command(command);
    let (exe, args) = wrapped.split_first().ok_or("empty update command")?;
    process::run(exe, args, None, timeout)
}
fn preflight_timeout() -> Duration {
    let seconds = std::env::var("NACRE_UPDATES_PREFLIGHT_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|s| *s > 0)
        .unwrap_or(120);
    Duration::from_secs(seconds)
}
fn run_preflight_command(
    command: &[String],
    timeout: Duration,
    tty: bool,
    progress: &mut impl Write,
) -> Result<std::process::Output> {
    let wrapped = package_command(command);
    run_preflight_process(&wrapped, timeout, tty, progress)
}
fn run_preflight_process(
    wrapped: &[String],
    timeout: Duration,
    tty: bool,
    progress: &mut impl Write,
) -> Result<std::process::Output> {
    let (exe, args) = wrapped.split_first().ok_or("empty update command")?;
    let mut child_command = Command::new(exe);
    child_command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process::restore_child_signals(&mut child_command);
    let mut child = child_command.spawn()?;
    let mut stdout = child.stdout.take().ok_or("Missing child output")?;
    let mut stderr = child.stderr.take().ok_or("Missing child error output")?;
    let output = thread::spawn(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut bytes).map(|_| bytes)
    });
    let error = thread::spawn(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut stderr, &mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    let interval = if tty {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(5)
    };
    let mut next_progress = Duration::ZERO;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            child.kill()?;
            child.wait()?;
            output.join().map_err(|_| "Child output reader failed")??;
            error.join().map_err(|_| "Child error reader failed")??;
            if tty {
                writeln!(
                    progress,
                    "\r\x1b[2Knacre-helper updates: checking for updates timed out after {} s",
                    timeout.as_secs()
                )?;
            } else {
                writeln!(
                    progress,
                    "nacre-helper updates: checking for updates timed out after {} s",
                    timeout.as_secs()
                )?;
            }
            return Err(format!(
                "Update check timed out after {} seconds; mirror not responding",
                timeout.as_secs()
            )
            .into());
        }
        let elapsed_secs = elapsed.as_secs();
        let due = elapsed >= next_progress;
        if due {
            if tty {
                write!(
                    progress,
                    "\rnacre-helper updates: checking for updates… {elapsed_secs} s"
                )?;
            } else {
                writeln!(
                    progress,
                    "nacre-helper updates: checking for updates… {elapsed_secs} s"
                )?;
            }
            progress.flush()?;
            next_progress = elapsed + interval;
        }
        if let Some(status) = child.wait_timeout(Duration::from_millis(250))? {
            if tty {
                writeln!(progress)?;
            }
            return Ok(std::process::Output {
                status,
                stdout: output.join().map_err(|_| "Child output reader failed")??,
                stderr: error.join().map_err(|_| "Child error reader failed")??,
            });
        }
    }
}
const MAX_DASHBOARD_PACKAGES: usize = 500;

fn count_result(command: &str, code: i32, stdout: &str, stderr: &str) -> Result<usize> {
    let allowed = if command == "checkupdates" {
        [0, 2].contains(&code)
    } else {
        [0, 1].contains(&code)
    };
    if !allowed || (code == 1 && !stderr.trim().is_empty()) {
        return Err("Update check failed".into());
    }
    Ok(pending_rows(stdout).count())
}
/// Pending rows. `pacman -Qu` marks IgnorePkg rows with a localized "[ignored]" suffix;
/// skip them as checkupdates does.
fn pending_rows(stdout: &str) -> impl Iterator<Item = &str> {
    stdout
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_end().ends_with(']'))
}
fn parse_package_line(line: &str, aur: bool) -> Result<UpdatePackage> {
    let fields = line.split_whitespace().collect::<Vec<_>>();
    if fields.len() != 4 || fields[2] != "->" {
        return Err("Could not parse pending package update".into());
    }
    let (repo, name) = if aur {
        ("aur", fields[0].rsplit('/').next().unwrap_or(fields[0]))
    } else if let Some((repo, name)) = fields[0].split_once('/') {
        (repo, name)
    } else {
        ("", fields[0])
    };
    if name.is_empty() || fields[1].is_empty() || fields[3].is_empty() {
        return Err("Could not parse pending package update".into());
    }
    Ok(UpdatePackage {
        name: name.to_owned(),
        old: fields[1].to_owned(),
        new: fields[3].to_owned(),
        repo: repo.to_owned(),
    })
}
/// `yay`/`paru -Qua` asks the AUR and is ~90 % of a check's CPU, so its answer is kept for 6 h while no package is
/// installed, upgraded or removed (pacman's local database keeps its mtime); a refresh request asks again.
const AUR_KEEP: Duration = Duration::from_secs(6 * 3600);
fn aur_output(
    tool: &str,
    file: &Path,
    local: &Path,
    force: bool,
    query: impl FnOnce() -> Result<std::process::Output>,
) -> Result<std::process::Output> {
    // Read before the query: a package change while it runs makes the next check ask again.
    let stamp = fs::metadata(local)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|age| age.as_nanos().to_string());
    let kept = stamp.as_ref().filter(|_| !force).and_then(|stamp| {
        let fresh = fs::metadata(file).ok()?.modified().ok()?.elapsed().ok()? < AUR_KEEP;
        let text = fs::read_to_string(file).ok()?;
        let (at, stdout) = text.split_once('\n')?;
        (fresh && at == stamp).then(|| stdout.as_bytes().to_vec())
    });
    if let Some(stdout) = kept {
        return Ok(std::process::Output {
            status: Default::default(),
            stdout,
            stderr: Vec::new(),
        });
    }
    let out = query()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let code = out.status.code().unwrap_or(1);
    let ok = count_result(tool, code, &stdout, &String::from_utf8_lossy(&out.stderr)).is_ok();
    if let Some(stamp) = stamp.filter(|_| ok) {
        let _ = fs::write(file, format!("{stamp}\n{stdout}"));
    }
    Ok(out)
}
fn count_updates(p: &Paths, force_aur: bool) -> Result<Value> {
    let mut commands = Vec::<Vec<String>>::new();
    if available("checkupdates") {
        commands.push(vec!["checkupdates".into()]);
    } else {
        commands.push(vec!["pacman".into(), "-Qu".into()]);
    }
    for name in ["paru", "yay"] {
        if available(name) {
            commands.push(vec![name.into(), "-Qua".into()]);
            break;
        }
    }
    commands.retain(|cmd| available(&cmd[0]));
    let kept = p.cache.join("updates-aur");
    let local = Path::new("/var/lib/pacman/local");
    collect_counts(&commands, |cmd| {
        let query = || run_command(cmd, Duration::from_secs(90), "dashboard update count");
        match cmd {
            [tool, aur] if aur == "-Qua" => aur_output(tool, &kept, local, force_aur, query),
            _ => query(),
        }
    })
}
fn collect_counts(
    commands: &[Vec<String>],
    mut run: impl FnMut(&[String]) -> Result<std::process::Output>,
) -> Result<Value> {
    let mut packages = Vec::new();
    let mut count = 0usize;
    for cmd in commands {
        let out = run(cmd)?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        count += count_result(
            &cmd[0],
            out.status.code().unwrap_or(1),
            &stdout,
            &String::from_utf8_lossy(&out.stderr),
        )?;
        let aur = cmd.get(1).is_some_and(|arg| arg == "-Qua");
        for line in pending_rows(&stdout) {
            if packages.len() < MAX_DASHBOARD_PACKAGES {
                packages.push(parse_package_line(line, aur)?);
            }
        }
    }
    Ok(
        json!({"text":count.to_string(),"count":count,"checked":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64(),"truncated":count > MAX_DASHBOARD_PACKAGES,"packages":packages}),
    )
}
fn preflight() -> Result<()> {
    let cmd = if available("checkupdates") {
        vec!["checkupdates".into()]
    } else {
        vec!["pacman".into(), "-Qu".into()]
    };
    eprintln!(
        "nacre-helper updates: starting {} for update preflight",
        cmd[0]
    );
    let out = run_preflight_command(
        &cmd,
        preflight_timeout(),
        std::io::stderr().is_terminal(),
        &mut std::io::stderr().lock(),
    )?;
    let code = out.status.code().unwrap_or(1);
    if ![0, 2].contains(&code) && !(cmd[0] == "pacman" && code == 1 && out.stderr.is_empty()) {
        return Err(format!(
            "Update preflight failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(())
}
fn cache(p: &Paths) -> PathBuf {
    p.cache.join("updates.json")
}
fn cache_lock(p: &Paths) -> Result<Option<nix::fcntl::Flock<fs::File>>> {
    fs::create_dir_all(&p.cache)?;
    fs::set_permissions(&p.cache, fs::Permissions::from_mode(0o700))?;
    let target = cache(p);
    if target.exists() && fs::symlink_metadata(&target)?.file_type().is_symlink() {
        return Err("refusing linked update cache".into());
    }
    let lock = target.with_extension("lock");
    if lock.exists() && fs::symlink_metadata(&lock)?.file_type().is_symlink() {
        return Err("refusing linked update cache lock".into());
    }
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(lock)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    match nix::fcntl::Flock::lock(file, nix::fcntl::FlockArg::LockExclusiveNonblock) {
        Ok(lock) => Ok(Some(lock)),
        Err((_, nix::errno::Errno::EWOULDBLOCK)) => Ok(None),
        Err((_, error)) => Err(error.into()),
    }
}

pub(crate) fn dashboard_count(force_aur: bool) -> Result<Value> {
    // Linux priority is per thread: lower only this short-lived offload worker.
    // Children inherit it without adding another nice increment to an already
    // nice-10 daemon, as wrapping every command with `nice -n 10` would do.
    if rustix::process::getpriority_process(None)? < 10 {
        rustix::process::setpriority_process(None, 10)?;
    }
    let p = Paths::environment()?;
    let _guard = cache_lock(&p)?.ok_or("An update check is already running")?;
    count_updates(&p, force_aur)
}

fn refresh(p: &Paths) -> Result<()> {
    let Some(_guard) = cache_lock(p)? else {
        return Ok(());
    };
    let target = cache(p);
    let data = count_updates(p, false)?;
    let tmp = target.with_extension("next");
    if tmp.exists() && fs::symlink_metadata(&tmp)?.file_type().is_symlink() {
        return Err("refusing linked update cache temporary".into());
    }
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    use std::io::Write;
    file.write_all(serde_json::to_string(&data)?.as_bytes())?;
    file.sync_all()?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    fs::rename(tmp, target)?;
    Ok(())
}
pub fn run(args: &[String]) -> Result<i32> {
    let p = Paths::environment()?;
    if args.iter().any(|a| a == "--needs-host") {
        return Ok(
            if fs::read_to_string("/proc/self/uid_map")
                .ok()
                .is_some_and(|s| needs_host_runtime(&s))
            {
                0
            } else {
                1
            },
        );
    }
    if args.iter().any(|a| a == "--preflight") {
        preflight()?;
        return Ok(0);
    }
    if args.iter().any(|a| a == "--refresh") {
        refresh(&p)?;
        return Ok(0);
    }
    let data = fs::read_to_string(cache(&p))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(json!({"text":"0","count":0,"checked":0}));
    println!("{}", serde_json::to_string(&data)?);
    if SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64()
        - data["checked"].as_f64().unwrap_or(0.)
        > 1800.
    {
        let exe = crate::process::current_exe()?;
        let _ = Command::new(exe)
            .arg("updates")
            .arg("--refresh")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    Ok(0)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_and_error_status_contracts_are_explicit() {
        assert_eq!(count_result("paru", 1, "", "").unwrap(), 0);
        assert_eq!(count_result("paru", 0, "chrome 1 -> 2\n", "").unwrap(), 1);
        assert!(count_result("paru", 1, "", "error: network failure").is_err());
        assert_eq!(count_result("checkupdates", 2, "", "").unwrap(), 0);
    }
    #[test]
    fn upgrade_flow_remains_unchanged() {
        let script = include_str!("../../../nacre/shell-tools/updates.sh");
        assert!(script.contains("paru -Syu --skipreview"));
        assert!(script.contains("flatpak update"));
    }
}
#[cfg(test)]
mod package_command_tests {
    use super::*;
    #[test]
    fn runtime_wrapper_preserves_direct_and_namespaced_argv() {
        let command = vec!["checkupdates".to_owned()];
        assert_eq!(package_command_for(&command, false), command);
        assert_eq!(
            package_command_for(&["checkupdates".to_owned()], true),
            vec![
                "systemd-run",
                "--user",
                "--wait",
                "--pipe",
                "--collect",
                "--quiet",
                "--",
                "checkupdates"
            ]
        );
    }
}
#[cfg(test)]
mod script_contract_tests {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    fn executable(directory: &std::path::Path, name: &str, body: &str) -> crate::Result<()> {
        let path = directory.join(name);
        fs::write(&path, format!("#!/usr/bin/env bash\n{body}\n"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    #[test]
    fn explicit_upgrade_failure_keeps_step_exit_and_skipreview() -> crate::Result<()> {
        let root = tempfile::tempdir()?;
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755))?;
        executable(
            root.path(),
            "python3",
            "case \"$*\" in *--needs-host) exit 1;; *--preflight*) exit 0;; esac; exec /usr/bin/python3 \"$@\"",
        )?;
        executable(
            root.path(),
            "nacre-helper",
            "printf '{\"mode\":\"native\"}\\n'",
        )?;
        executable(root.path(), "gum", "exit 0")?;
        executable(root.path(), "paru", "printf '%s\\n' \"$*\"; exit 7")?;
        executable(
            root.path(),
            "pacman",
            "[[ \"$1\" == -Qq ]] && echo nacre || echo 'nacre 1.0'",
        )?;
        let script = root.path().join("updates.sh");
        fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../nacre/shell-tools/updates.sh"),
            &script,
        )?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o644))?;
        let uid = Command::new("id").arg("-u").output()?;
        let mut command = if String::from_utf8_lossy(&uid.stdout).trim() == "0" {
            let mut command = Command::new("setpriv");
            command.args(["--reuid=65534", "--regid=65534", "--clear-groups", "bash"]);
            command
        } else {
            Command::new("bash")
        };
        let output = command
            .arg(script)
            .env("PATH", format!("{}:/usr/bin:/bin", root.path().display()))
            .env("HOME", root.path())
            .env("NACRE_HELPER_BINARY", root.path().join("nacre-helper"))
            .stdin(std::process::Stdio::null())
            .output()?;
        assert_eq!(output.status.code(), Some(7));
        assert!(String::from_utf8_lossy(&output.stdout).contains("-Syu --skipreview"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("system package update (exit 7)"));
        Ok(())
    }

    #[test]
    fn namespaced_update_routes_before_confirmation() -> crate::Result<()> {
        let root = tempfile::tempdir()?;
        executable(
            root.path(),
            "python3",
            "case \"$*\" in *--needs-host) exit 0;; esac",
        )?;
        executable(root.path(), "gum", "echo unexpected-confirmation; exit 99")?;
        executable(root.path(), "systemd-run", "printf '%s\\n' \"$*\"; exit 7")?;
        let output = Command::new("bash")
            .arg(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../nacre/shell-tools/updates.sh"),
            )
            .env("PATH", format!("{}:/usr/bin:/bin", root.path().display()))
            .env("HOME", root.path())
            .stdin(std::process::Stdio::null())
            .output()?;
        assert_eq!(output.status.code(), Some(7));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("--user --wait --pipe --collect --quiet -- /usr/bin/bash"));
        assert!(!stdout.contains("unexpected-confirmation"));
        assert!(String::from_utf8_lossy(&output.stderr)
            .contains("starting the host update service (exit 7)"));
        Ok(())
    }
}

#[cfg(test)]
mod preflight_progress_tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn fake_checkupdates(dir: &std::path::Path, body: &str) -> Vec<String> {
        let path = dir.join("checkupdates");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        vec![path.to_string_lossy().into_owned()]
    }

    #[test]
    fn preflight_emits_progress_to_the_supplied_stderr_writer() {
        let root = tempfile::tempdir().unwrap();
        let cmd = fake_checkupdates(root.path(), "sleep 2.5; exit 0");
        let mut progress = Vec::new();
        let result = run_preflight_process(&cmd, Duration::from_secs(4), true, &mut progress);
        result.unwrap();
        let text = String::from_utf8(progress).unwrap();
        assert!(text.contains("checking for updates… 0 s"));
        assert!(text.contains("checking for updates… 1 s"));
        assert!(text.contains('\r'));
    }

    #[test]
    fn preflight_emits_periodic_plain_lines_without_a_tty() {
        let root = tempfile::tempdir().unwrap();
        let cmd = fake_checkupdates(root.path(), "sleep 7.5; exit 0");
        let mut progress = Vec::new();
        run_preflight_process(&cmd, Duration::from_secs(10), false, &mut progress).unwrap();
        let text = String::from_utf8(progress).unwrap();
        assert!(text.contains("checking for updates… 0 s\n"));
        assert!(text.contains("checking for updates… 5 s\n"));
        assert!(!text.contains('\r'));
    }

    #[test]
    fn preflight_timeout_reports_update_timeout_and_stops_command() {
        let root = tempfile::tempdir().unwrap();
        let cmd = fake_checkupdates(root.path(), "exec sleep 5");
        let mut progress = Vec::new();
        let result = run_preflight_process(&cmd, Duration::from_secs(1), false, &mut progress);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("mirror not responding"));
        assert!(String::from_utf8(progress)
            .unwrap()
            .contains("timed out after 1 s"));
    }
}

#[cfg(test)]
mod count_worker_tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn output(code: i32, stdout: &str, stderr: &str) -> std::process::Output {
        std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn parses_checkupdates_and_paru_rows_with_source_repositories() {
        let commands = vec![
            vec!["checkupdates".into()],
            vec!["paru".into(), "-Qua".into()],
        ];
        let mut rows = [
            output(
                0,
                "extra/firefox 128.0-1 -> 129.0-1\ncore/linux 6.1-1 -> 6.2-1\n",
                "",
            ),
            output(0, "ripgrep 14.1-1 -> 14.1-2\n", ""),
        ]
        .into_iter();
        let result = collect_counts(&commands, |_| Ok(rows.next().unwrap())).unwrap();
        assert_eq!(result["count"], 3);
        assert_eq!(
            result["packages"][0],
            json!({"name":"firefox","old":"128.0-1","new":"129.0-1","repo":"extra"})
        );
        assert_eq!(result["packages"][2]["repo"], "aur");
        assert_eq!(result["packages"][2]["name"], "ripgrep");
        assert_eq!(result["truncated"], false);
    }

    #[test]
    fn ignored_pacman_rows_are_skipped_like_checkupdates() {
        let command = vec![vec!["pacman".into(), "-Qu".into()]];
        let rows = "linux 1 -> 2 [ignored]\nfirefox 1 -> 2\nmesa 1 -> 2 [ignoriert]\n";
        let result = collect_counts(&command, |_| Ok(output(0, rows, ""))).unwrap();
        assert_eq!(result["count"], 1);
        assert_eq!(
            result["packages"],
            json!([{"name":"firefox","old":"1","new":"2","repo":""}])
        );
    }

    #[test]
    fn package_rows_are_capped_and_empty_or_invalid_results_are_safe() {
        let command = vec![vec!["checkupdates".into()]];
        let listing = (0..501)
            .map(|i| format!("extra/pkg{i} 1 -> 2\n"))
            .collect::<String>();
        let capped = collect_counts(&command, |_| Ok(output(0, &listing, ""))).unwrap();
        assert_eq!(capped["count"], 501);
        assert_eq!(capped["packages"].as_array().unwrap().len(), 500);
        assert_eq!(capped["truncated"], true);

        let empty = collect_counts(&command, |_| Ok(output(2, "", ""))).unwrap();
        assert_eq!(empty["count"], 0);
        assert_eq!(empty["packages"], json!([]));
        assert_eq!(empty["truncated"], false);

        assert!(collect_counts(&command, |_| Ok(output(1, "", "mirror failed"))).is_err());
        assert!(collect_counts(&command, |_| Ok(output(0, "broken package row\n", ""))).is_err());
    }

    #[test]
    fn the_aur_answer_is_kept_six_hours_until_a_refresh_or_a_package_change() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (file, local) = (root.path().join("updates-aur"), root.path().join("local"));
        fs::create_dir(&local)?;
        let rows = "ripgrep 14.1-1 -> 14.1-2\n";
        let asks = std::cell::Cell::new(0);
        let ask = |force: bool, answer: std::process::Output| -> Result<u32> {
            let out = aur_output("yay", &file, &local, force, || {
                asks.set(asks.get() + 1);
                Ok(answer)
            })?;
            assert_eq!(out.stdout, rows.as_bytes());
            Ok(asks.get())
        };
        let answer = || output(0, rows, "");
        assert_eq!(ask(false, answer())?, 1, "nothing kept yet");
        assert_eq!(ask(false, answer())?, 1, "kept");
        assert_eq!(ask(true, answer())?, 2, "a refresh asks again");
        fs::File::open(&local)?.set_modified(UNIX_EPOCH + Duration::from_secs(1))?;
        assert_eq!(ask(false, answer())?, 3, "the local db changed");
        fs::File::open(&file)?.set_modified(SystemTime::now() - AUR_KEEP - AUR_KEEP / 100)?;
        assert_eq!(ask(false, answer())?, 4, "older than six hours");
        assert_eq!(ask(false, answer())?, 4, "kept again");
        fs::write(&file, "corrupt")?;
        ask(false, output(1, rows, "AUR unreachable"))?;
        assert_eq!(ask(false, answer())?, 6, "a failed query is not kept");
        Ok(())
    }

    #[test]
    fn fake_checkupdates_zero_multiple_error_and_timeout() -> Result<()> {
        let root = tempfile::tempdir()?;
        let fake = root.path().join("checkupdates");
        let commands = vec![vec!["checkupdates".to_owned()]];
        for (body, expected) in [
            ("exit 2", Some(0)),
            ("printf 'one 1 -> 2\\n\\ntwo 3 -> 4\\n'", Some(2)),
            ("echo failure >&2; exit 1", None),
            ("exec /usr/bin/sleep 5", None),
        ] {
            fs::write(&fake, format!("#!/bin/sh\n{body}\n"))?;
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755))?;
            let result = collect_counts(&commands, |_| {
                process::run(
                    fake.to_str().unwrap(),
                    &[],
                    None,
                    Duration::from_millis(250),
                )
            });
            match expected {
                Some(count) => assert_eq!(result?["count"], count),
                None => assert!(result.is_err()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod shared_lock_tests {
    use super::*;
    #[test]
    fn daemon_and_standalone_share_the_cache_lock() -> Result<()> {
        let home = tempfile::tempdir()?;
        let paths = Paths::new(home.path());
        let guard = cache_lock(&paths)?.expect("first check owns the lock");
        assert!(cache_lock(&paths)?.is_none());
        // The legacy refresh must exit before attempting any package command.
        refresh(&paths)?;
        drop(guard);
        assert!(cache_lock(&paths)?.is_some());
        Ok(())
    }
}
